"""Checks on the painted interface, the events it emitted and its on-disk results."""
from collections import Counter
from hashlib import sha256
from decimal import Decimal
from pathlib import Path
import json
import re
import struct
import zipfile

from verify_robot import require


def intake_models(qa, make):
    for name, scale in (("metric",1000),("centi",10),("inches",25.4)):
        size = [40/scale,20/scale,10/scale]
        make["write_mesh"](qa/(name+".stl"), make["box"](0,0,0,*size))
    make["write_mesh"](qa / "offline.stl", make["box"](0,0,0,62,33,11))
    make["write_mesh"](qa / "archive.stl", make["box"](0,0,0,43,23,12))
    make["write_mesh"](qa / "surface.stl", make["box"](0,0,0,58,32,12))
    make["write_mesh"](qa / "intake.stl", make["box"](0,0,0,58,32,12))
    make["write_mesh"](qa / "annotated.stl", make["box"](0,0,0,58,32,12))
    # A ramp on a thin ledge against a separate stop. Release requires
    # evidence of a flexing clip. A static overlap alone cannot supply it.
    contour=[(-4,-4),(0,-4),(0,0),(24,0),(24,2.5),(23.5,2.5),(20.5,4),(19.5,4),(18,2.5),(-4,2.5)]
    base=[(*p,0) for p in contour]
    top=[(*p,19) for p in contour]
    spring=[]
    for i in range(len(contour)):
        j=(i+1)%len(contour)
        spring+=make["quad"](base[i],base[j],top[j],top[i])
    for a,b,c in [(0,1,2),(0,2,9),(9,2,8),(2,3,8),(8,3,5),(3,4,5),(8,5,6),(8,6,7)]:
        spring+=[(top[a],top[b],top[c]),(base[c],base[b],base[a])]
    make["write_mesh"](qa/"clip.stl",spring, make["box"](14,2.75,-1,3.7,4,21))
    # A 90 mm radius obstacle halfway through a 90 degree turn.
    (qa/"sweep.urdf").write_text("""<robot name="sweep">
    <link name="pin"><visual><origin xyz="0.06363961 0.06363961 0"/>
    <geometry><box size="0.0004 0.0004 0.012"/></geometry></visual></link>
    <link name="arm"><visual><origin xyz="0.05 0 0"/>
    <geometry><box size="0.1 0.001 0.012"/></geometry></visual></link>
    <joint name="J1" type="revolute"><parent link="pin"/><child link="arm"/>
    <axis xyz="0 0 1"/><limit lower="0" upper="1.5707963267948966"/></joint></robot>""")
    points, triangles = {}, []
    for tri in make["box"](0,0,0,4,2,1):
        triangles.append([points.setdefault(x,len(points)) for x in tri])
    vertices = "".join(f'<vertex x="{x}" y="{y}" z="{z}"/>' for x,y,z in points)
    faces = "".join(f'<triangle v1="{i}" v2="{j}" v3="{k}"/>' for i,j,k in triangles)
    with zipfile.ZipFile(qa / "instances.3mf", "x", compression=zipfile.ZIP_DEFLATED) as file:
        file.writestr("[Content_Types].xml", '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
             '<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>'
             '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/></Types>')
        file.writestr("_rels/.rels",'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
             '<Relationship Target="/3D/plate.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>')
        file.writestr("3D/plate.model",
             '<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xml:lang="en-US" unit="centimeter">'
             '<resources><object id="1" type="model" name="fixture"><mesh>'
             f'<vertices>{vertices}</vertices><triangles>{faces}</triangles></mesh></object>'
             '<object id="2" type="model"><components><component objectid="1" transform="1 0 0 0 1 0 0 0 1 0 1 0"/>'
             '</components></object></resources><build><item objectid="2"/>'
             '<item objectid="2" transform="0 1 0 -1 0 0 0 0 1 9 0 0"/></build></model>')


def read(path):
    return json.loads(path.read_text())


def virtual_print(output, job):
    frames = {i: view(output, i) for i in range(529, 543)}
    detail = {i: f["lbl_print_detail"] for i, f in frames.items()}
    for i in (529, 532, 537):
        require("打印中" in detail[i] and "PETG-CF" in detail[i] and "245 °C" in detail[i]
                and frames[i]["btn_virtual_pause"] == "暂停", f"Printer did not advance at {i}")
    for i in (530, 531, 536):
        require("已暂停" in detail[i] and frames[i]["btn_virtual_pause"] == "继续",
                f"Missing pause feedback at {i}")
    def percent(i):
        return float(re.search(r"([0-9.]+)%", detail[i])[1])
    require(detail[530] == detail[531] and percent(532) > percent(531) > 0
            and percent(537) > percent(536), "Pause or resume changed the wrong interval")
    require("已停止" in detail[533] and detail[533] == detail[534] == detail[535]
            and "proposal_detail" not in frames[534] and job["job_id"] in frames[535]["proposal_detail"],
            "Review or negative request bypassed consent")
    n = job["layer_count"]
    require("已完成" in detail[538] and percent(538) == 100 and f"{n}/{n} 层" in detail[538]
            and "喷嘴 0 °C" in detail[538] and "热床 0 °C" in detail[538]
            and "btn_virtual_pause" not in frames[538], "Final printer state disagrees with receipt")
    def current(i):
        text = re.search(r"(\d+)/(\d+) 层", detail[i])
        require(text and text[0] in frames[i]["lbl_canvas_crumb"] and int(text[2]) == n,
                f"Viewport and virtual link disagree at {i}")
        return int(text[1])
    require(current(530) == current(531) == current(540) < current(532)
            and current(538) == current(542) == n
            and "A4" in frames[539]["lbl_canvas_crumb"] and "sheet_index" in frames[541],
            "Layer view interrupted by drawing or playback controls")
    models = crop_hashes(output, [530,531,540,532,538,542])
    if models:
        require(models[530] == models[531] == models[540] and models[538] == models[542]
                and len(set(models.values())) == 3, "Unexpected change in layer rendering")
    return {"paused": True, "resumed": True, "cancelled": True, "restart_confirmed": True,
            "layer_view": [current(530),current(532),current(538)], "pixel_check": bool(models),
            "finished_layers": n, "source_sha256": job["file_sha256"]}


def controls(output, frame):
    matches = list(output.glob(f"{frame}-*.ui.json" if isinstance(frame,int) else f"{frame}.ui.json"))
    require(len(matches)==1, f"Missing or ambiguous frame {frame}")
    return {row["id"]:row for row in read(matches[0])}


def view(output, frame):
    return {key:row["name"] for key, row in controls(output, frame).items()}


def no_fdm_paths(screen, running=False):
    hidden = {"btn_beads_play", "btn_mv_1", "lbl_move_counter", "lbl_move_pct",
              "btn_bcol_role", "btn_flay_outer", "lbl_nozzle_tag"}
    require(not hidden.intersection(screen), "Playback or toolpath controls appeared without a preview")
    require(("btn_fdm_stop" in screen) == running, "Stop is not bound to a running request")
    if not running:
        for field in ("lbl_stage_sub_pill", "lbl_review_summary", "btn_rollup_pill", "lbl_fdm_layers"):
            require(not any(label in screen.get(field, "") for label in ("切片中", "正在切片", "计算中")),
                    f"False slicing indicator in {field}")


ROUTES = ("fdm", "mold", "cnc", "sla", "sls")


def browsable(output, frame):
    buttons = controls(output, frame)
    require(all(not buttons["btn_proc_"+route]["disabled"] for route in ROUTES),
            f"Lost a simulation tab at {frame}")
    return {key:row["name"] for key,row in buttons.items()}


def quotations(workspace, output):
    """Read every price from the live dialog, including grouped thousands and clipboard output."""
    panels = {}
    names = ("FDM", "注塑", "CNC", "SLA", "SLS/MJF")
    for frame,qty in ((652,200), (653,20), (654,2000), (655,5000), (656,5000), (658,125), (659,200)):
        ctrl = controls(output, frame)
        panel = view(output, frame)
        require("btn_document" not in ctrl and panel["lbl_quote_title"].endswith("coupling")
                and panel["lbl_quote_basis"] == "零件估价" and panel["quote_quantity"] == str(qty)
                and "项目批量 200" in panel["lbl_quote_size"] and not ctrl["quote_copy"]["disabled"]
                and all(ctrl["quote_"+way]["disabled"] for way in ("prev","next"))
                and not any("unclipped" in r for r in ctrl.values()), f"Incomplete quote panel at {frame}")
        def amount(key):
            return Decimal(panel[key].replace(",", ""))
        items = {}
        for route, label in zip(ROUTES, names):
            prefix = "q_"+route+"_"
            unit = amount(prefix+"unit")
            lot = amount(prefix+"lot")
            delta = amount(prefix+"delta")
            tooling = amount(prefix+"tool") if route == "mold" else Decimal(0)
            require(panel[prefix+"proc"] == label and unit > 0 and lot == qty * unit and
                    delta == unit - amount("q_fdm_unit") and panel[prefix+"state"] == "待复核" and
                    (tooling == (60912 if qty == 5000 else 30456) if route == "mold" else
                     panel[prefix+"tool"] == "—"), f"Incorrect {route} costs at {qty} pieces")
            items[route] = [float(v) for v in (unit,lot,tooling,delta)]
        require(items == panels.setdefault(str(qty),items), "A copy or resize changed the quote")
    require("已复制 5 条" in view(output,656)["lbl_quote_copy"], "Missing copy receipt")
    lines = (workspace.parent/"clipboard.txt").read_text().splitlines()
    require(len(lines) == 6 and len(lines[0].split("\t")) == 10, "Incomplete TSV")
    for line,route,name in zip(lines[1:], ROUTES, names):
        require(line.split("\t") == ["coupling","零件估价","5000","FDM",name,
                *(f"{v:.2f}" for v in panels["5000"][route]), "待复核"], f"Incorrect {name} clipboard fields")
    invalid = view(output,657)
    require(invalid["lbl_quote_basis"] == "检查数量" and controls(output,657)["quote_copy"]["disabled"]
            and all(invalid["q_"+p+"_"+k] == "待估" for p in ROUTES for k in ("unit","lot")),
            "Invalid quantity left a value on screen or available to copy")
    entry,back = view(output,651),view(output,660)
    require(entry["btn_quote"] == back["btn_quote"] == "工艺报价" and
            entry["btn_document"] == back["btn_document"] and "quote_copy" not in back,
            "Escape failed to return to the original assembly")
    return {"part":"coupling", "project_quantity":200, "prices":panels, "copied_rows":5,
            "columns":["unit_cny","batch_cny","tooling_cny","delta_cny"]}


def process_comparison(workspace, output, study):
    """Compare displayed quotes with both engines, then inspect the saved assignment."""
    quotes = {row["process"].removesuffix("_mjf"):row for row in study["processes"]}
    require(quotes.keys() == set(ROUTES), "A process was missing or repeated")
    baseline = None
    for frame, route in zip(range(643,649), (*ROUTES,"fdm")):
        screen = browsable(output, frame)
        require(screen["lbl_adapt_part_name"] == "coupling" and
                screen["lbl_compare_heading"] == "本件预估 · 200 件 · 元/件" and
                "未改变分配" in screen["lbl_review_summary"] and
                screen["btn_review_cta"] == "返回工艺仿真", f"Lost trial mode at {frame}")
        rows = {key:screen["btn_compare_"+key] for key in ROUTES}
        require([key for key,row in rows.items() if row.startswith("▸ ")] == [route] and
                [key for key,row in rows.items() if "已选" in row] == ["fdm"],
                f"Trial and assigned processes were confused at {frame}")
        amounts = {key:float(re.search(r"¥([\d.]+)",row)[1]) for key,row in rows.items()}
        if baseline is None:
            baseline = amounts
        require(amounts == baseline and all(v > 0 for v in amounts.values()), "Quotes changed while browsing")
        batch = screen["lbl_compare_budget"]
        total = float(re.search(r"整批 ¥([\d.]+)", batch)[1])
        require(abs(total - 200*amounts[route]) <= 1.01 and
                ("已含模费" in batch) == (route == "mold") and
                ("相对已选 FDM" in batch) == (route != "fdm") and
                screen["lbl_compare_guidance"] and "开模费" in screen["lbl_compare_basis"],
                f"Inconsistent unit cost, tooling or guidance for {route}")
        quote = quotes[route]
        tool = float(re.search(r"已含模费 ¥([\d.]+)", batch)[1]) if route == "mold" else 0.
        require(quote["geometry_block"] is None and quote["assigned"] == (route == "fdm")
                and quote["unit_cost_cny"] == amounts[route] and quote["batch_cost_cny"] == total
                and quote["tooling_included_cny"] == tool
                and quote["next_check"] in screen["lbl_compare_guidance"],
                f"Desktop and engine trial disagree for {route}")
        if route != "fdm":
            delta = float(re.search(r"FDM\s+([+-][\d.]+)",batch)[1])
            require(abs(delta - (amounts[route]-amounts["fdm"])) < 0.011 and
                    delta == quote["difference_per_piece_cny"], "Wrong delta vs assignment")
    for frame in (642,649,650):
        screen = browsable(output, frame)
        require("btn_compare_mold" not in screen and "btn_beads_play" in screen
                and screen["lbl_adapt_part_name"] == "coupling", "Comparison lost the real FDM preview")
    data = read(workspace/"projects/coupling.solidproj/project.json")
    saved = data["workspace_revision"]
    engineering = saved["engineering"]
    require(saved["process"] == "Fdm" and engineering["part_states"] == [["coupling","Fdm","Pending"]]
            and not engineering.get("print_proofs") and not data.get("signed_off"),
            "Comparison applied an assignment, proof or approval")
    return {"processes":list(ROUTES), "unit_cost_cny":baseline, "batch":200, "approved":False,
            "study":study}


def fdm_limit(workspace, output):
    for frame in ("629-over-failed", "630-over-retry"):
        screen = browsable(output, frame)
        require(controls(output, frame)["btn_fdm_fb"]["disabled"]
                and "300.0" in screen["lbl_process_unavailable"]
                and "拆分" in screen["lbl_process_unavailable"], "Missing build restriction or remedy")
        no_fdm_paths(screen)
        require(screen["lbl_review_pill"] == "切片失败" and "256 mm" in screen["lbl_fdm_reason"]
                and "300.00" in screen["lbl_fdm_reason"] and screen["btn_review_cta"] == "重新切片",
                "A worker error was hidden, scaled away or presented as a running request")
    trial = browsable(output, "629a-over-compare")
    require("超尺寸" in trial["btn_compare_fdm"] and "¥" in trial["btn_compare_fdm"]
            and "可试算" in trial["btn_compare_sls"] and "未计改造" in trial["lbl_compare_basis"]
            and trial["btn_review_cta"] == "返回工艺仿真", "The estimate concealed the FDM size limit")
    require(not list((workspace / "out/v2_cache").glob("*/*/oversized.beads")), "Oversized preview leaked")
    return {"requested_mm": 300, "limit_mm": 256, "failed_attempts": 2}


def fdm_wrist(workspace, output):
    for index in (619, 620, 621, 622, 623, 627):
        screen = browsable(output, index)
        buttons = controls(output, index)
        require(buttons["btn_fdm_fb"]["disabled"] and "网格" in screen["lbl_process_unavailable"]
                and not buttons["btn_review_cta"]["disabled"],
                "An open surface enabled manufacturing or lost section inspection")
        no_fdm_paths(screen)
        require(screen["lbl_review_pill"] == "未切片" and "修复" in screen["lbl_fdm_reason"]
                and screen["btn_review_cta"] == ("返回 FDM" if index in (621,622) else "检查截面"),
                "An invalid mesh lost the diagnostic or offered another futile retry")
        if index != 627:
            require(screen["lbl_adapt_part_name"] == "left_wrist_pitch" and "9991" in screen["lbl_fdm_reason"]
                    and "left_finger_a" in screen["btn_fdm_alternative"], "Unexpected wrist or alternate selection")
    for step in ("623a-wrist-mold","623b-wrist-cnc","623c-wrist-section","623d-wrist-sla","623e-wrist-powder"):
        trial = browsable(output, step)
        require("left_wrist_pitch" == trial["lbl_adapt_part_name"] and
                "9991" in trial["lbl_process_unavailable"] and
                not {"btn_sim_play", "btn_sls_commit", "btn_beads_play"}.intersection(trial),
                f"A blocked trial changed the member or offered a toolpath in {step}")
        if step.startswith(("623a","623b","623c")):
            require(all("需修复" in trial["btn_compare_"+key] for key in ROUTES)
                    and "方坯参考" in trial["lbl_compare_budget"] and
                    trial["btn_review_cta"] == ("返回预览" if "section" in step else "检查截面"),
                    "Unreliable volume treated as a quote or failed to open a section")
        else:
            require("检查截面" == trial["btn_review_cta"] and "原模型" in trial["lbl_review_summary"],
                    "Missing read-only source display for a damaged print mesh")
    shoulder = view(output, "619b-shoulder")
    no_fdm_paths(shoulder)
    require(shoulder["lbl_adapt_part_name"] == "right_shoulder" and "839" in shoulder["lbl_fdm_reason"]
            and shoulder["lbl_review_pill"] == "未切片",
            "Next part lost the shoulder warning or inherited a wrist toolpath")
    roll = view(output, "619a-wrist-roll")
    no_fdm_paths(roll)
    require(roll["lbl_adapt_part_name"] == "left_wrist_roll" and "7543" in roll["lbl_fdm_reason"]
            and roll["lbl_review_pill"] == "未切片",
            "Precision or topology warning changed when selecting the wrist roll")
    for frame,part in ((661,"left_wrist_roll"), (662,"left_wrist_pitch"), (663,"left_wrist_roll")):
        quote = view(output,frame)
        require(quote["lbl_quote_title"].endswith(part) and quote["quote_quantity"] == "5000"
                and quote["lbl_quote_basis"] == "方坯参考" and "不能作为零件" in quote["lbl_quote_note"]
                and all(quote["q_"+p+"_state"] == "需修复" and quote["q_"+p+"_unit"] != "待估"
                        and quote["q_"+p+"_delta"] == "—" for p in ROUTES),
                f"Unqualified stock prices for {part}")
    require(view(output,664)["lbl_adapt_part_name"] == "left_wrist_roll",
            "Changing the quoted part changed the active part")
    for frame in (665,667):
        panel = view(output,frame)
        require(panel["lbl_quote_title"].endswith("screen_surface") and panel["lbl_quote_basis"] == "缺少厚度"
                and controls(output,frame)["quote_copy"]["disabled"]
                and all(panel["q_"+p+"_"+k] == "待估" for p in ROUTES for k in ("unit","lot")),
                "Found a price for the zero-thickness screen")
    require(view(output,666)["lbl_quote_title"].endswith("base_link")
            and view(output,668)["lbl_adapt_part_name"] == "screen_surface",
            "The quote selector failed to wrap independently from the part under inspection")
    # These positions are in assembly coordinates. A peeled offset must not
    # shift the inspection plane or move the selected part off screen.
    for index, center in ((621, 98.48), (622, 230.005)):
        mm = float(view(output, index)["lbl_section_offset"].split()[-2])
        require(abs(mm - center) < 0.02, f"Wrist section moved away from its center at {mm}")
    running = view(output, 624)
    no_fdm_paths(running, running=True)
    require("秒" in running["lbl_review_summary"] and "btn_review_cta" not in running,
            "No elapsed time or a conflicting confirmation during slicing")
    stopped = view(output, "624a-finger-cancelled")
    no_fdm_paths(stopped)
    require(stopped["btn_review_cta"] == "开始切片", "Stop did not return to idle")
    ready, playing, cached = [view(output, index) for index in (625, 626, 628)]
    for frame in (625, 626, 628):
        buttons = controls(output, frame)
        require(not buttons["btn_proc_fdm"]["disabled"] and not buttons["btn_fdm_fb"]["disabled"]
                and "lbl_process_unavailable" not in buttons, "The alternate part retained unavailable routes")
    for screen in (ready, playing, cached):
        require(screen["lbl_adapt_part_name"] == "left_finger_a" and screen["lbl_fdm_layers"].startswith("86 层")
                and "lbl_fdm_reason" not in screen and "btn_beads_play" in screen
                and "btn_fdm_stop" not in screen, "The selected closed part inherited stale slicing state")
    require(ready["lbl_move_counter"] != playing["lbl_move_counter"] and cached["btn_beads_play"] == "▶",
            "Playback failed to advance or carried over to a different part")
    require(all("¥" in ready["btn_fdm_f"+v] for v in "abc"), "Incomplete preset comparison")
    cache = workspace / "out/v2_cache"
    require(not list(cache.glob("*/*/left_wrist_pitch.beads")), "Produced a toolpath for the open shell")
    require(not list(cache.glob("*/*/left_wrist_roll.beads")), "Produced a toolpath for a second open shell")
    require(not list(cache.glob("*/*/right_shoulder.beads")), "Produced a toolpath for an open shoulder")
    streams = list(cache.glob("beads/*/left_finger_a.beads"))
    require(len(streams) == 1, "Expected one completed quick preview")
    data = streams[0].read_bytes()
    magic, version, layers, moves, pitch = struct.unpack_from("<4sIIIf", data)
    require((magic, version, layers) == (b"SBD1", 1, 86) and abs(pitch - 0.28) < 1e-6
            and moves == 45380 and len(data) == 48 + moves*40, "Invalid finger path data")
    frames = ("628a-finger-detail", "628b-finger-exposed")
    detail, exposed = (view(output, name) for name in frames)
    require(detail["lbl_fdm_layers"].startswith("221 层") and detail["lbl_move_counter"].startswith("第146层")
            and detail["lbl_fdm_layers"] == exposed["lbl_fdm_layers"]
            and detail["lbl_move_counter"] == exposed["lbl_move_counter"]
            and detail["btn_flay_ghost"].endswith("✓") and exposed["btn_flay_ghost"].endswith("✕"),
            "Fine slice or remaining model visibility did not match the request")
    crops = crop_hashes(output, frames, x=370, y=185, w=594, h=453)
    require(not crops or len(set(crops.values())) == 2, "Toggling the remaining part left the view unchanged")
    alternatives = (p.read_bytes() for p in cache.glob("presets/*/left_finger_a.beads"))
    fine, = (raw for raw in alternatives if abs(struct.unpack_from("<f", raw, 16)[0] - 0.16) < 1e-6)
    require(struct.unpack_from("<4sIII", fine) == (b"SBD1", 1, 221, 107862)
            and len(fine) == 48 + 107862*40, "Missing real fine path")
    # The slicer interleaves supports with the part. Multiplying by nominal
    # pitch puts layer 146 at 23.36 mm and clips the remaining part away.
    heights = {round(seg[5], 2) for seg in struct.iter_unpack("<8fHHBBH", fine[48:])
               if seg[8] == 145 and seg[11] == 0}
    require(heights == {12.16}, f"Wrong fine layer Z values {heights}")
    return {"blocked": "left_wrist_pitch", "edge_errors": 9991, "preview": "left_finger_a",
            "roll": {"id": roll["lbl_adapt_part_name"], "edge_errors": 7543},
            "layers": layers, "moves": moves, "sha256": sha256(data).hexdigest(),
            "detail": {"layers": 221, "moves": 107862, "layer": 146, "z_mm": heights.pop(),
                       "sha256": sha256(fine).hexdigest(), "overlay_pixel_check": bool(crops)}}


def portable(workspace, name):
    folder = workspace / "projects" / f"{name}.solidproj"
    document = read(folder / "project.json")
    archive = document["source_archive"]
    require(archive["portable"] and all(sha256((folder / member["path"]).read_bytes()).hexdigest()==member["sha256"]
                                        for member in archive["files"]), f"Incomplete saved design {name}")
    return document


def hub(workspace, output):
    home = view(output,236)
    require("0 " in home["lbl_hub_proj_count"], "Recent projects are not isolated")
    require(view(output,239)["hub_cad_input"] == "$SOLIDWORKS_HOME/qa/not-present.stl"
            and "$SOLIDWORKS_HOME/qa/not-present.stl" in view(output,239)["lbl_hub_status"] and
            not (workspace/"projects/not-present.solidproj").exists(), "A failed New request substituted a file")
    for frame, expected in [(242,200),(245,200),(247,5000)]:
        require(view(output,frame)["lbl_alloc_batch"].startswith(str(expected)+" "), "Wrong quantity after close")
    frame = view(output,249)
    names = ["plain"]+[f"HubCopy{i}" for i in range(1,6)]
    projects = [portable(workspace,n) for n in names]
    require(len(set(d["project_id"] for d in projects))==6, "Save As reused an open identity")
    for i, document in enumerate(projects):
        revision=document["workspace_revision"]
        require(revision["engineering"]["batch_qty"]==5000 and
                revision["revision"]==projects[0]["workspace_revision"]["revision"], "Wrong design after Save As")
        if i:
            parent=workspace/"projects"/(names[i-1]+".solidproj")/"project.json"
            require(document["parent_revision"]==sha256(parent.read_bytes()).hexdigest() and
                    document["parent_project_id"]==projects[i-1]["project_id"], "Branch lost its exact parent")
        selected = next(x for x in names if x in frame["btn_hub_proj_"+str(i)])
        reopened = view(output,"250-project-"+str(i))
        require(reopened["btn_document"].startswith(selected+" ") and
                reopened["lbl_alloc_batch"].startswith("5000 "), "Hub row opened another project")
    require("projects/" in home["lbl_hub_directory"] and "选择工程" in home["lbl_hub_empty"]
            and "btn_units_mm" in view(output,240), "Project location or interactive tilde expansion missing")
    first, second, back = [view(output, n) for n in (632, 633, 635)]
    extra = portable(workspace, "zBench")
    require(extra["parent_project_id"] == projects[0]["project_id"]
            and extra["project_id"] not in {p["project_id"] for p in projects}
            and view(output,631)["btn_document"].startswith("zBench "), "Seventh branch did not save independently")
    require(first["lbl_hub_proj_count"] == "7 个设计工程" and first["lbl_hub_page"] == "第 1 / 2 页"
            and second["lbl_hub_page"] == "第 2 / 2 页" and back["lbl_hub_page"] == first["lbl_hub_page"]
            and "zBench" in second["btn_hub_proj_0"] and "btn_hub_proj_1" not in second
            and view(output,634)["btn_document"].startswith("zBench "), "Hub did not open the seventh project")
    for n, boundary in ((632, "prev"), (633, "next")):
        record = read(next(output.glob(f"{n}-*.ui.json")))
        buttons = {r["id"]:r for r in record}
        require(buttons["btn_hub_"+boundary]["disabled"] and
                all("unclipped" not in buttons["btn_hub_"+k] for k in ("prev", "next")),
                "Project paging boundary was not visible and disabled")
    none, selected, reset = [view(output,n) for n in (636,637,639)]
    require("没有匹配" in none["lbl_hub_empty"] and "btn_hub_proj_0" not in none
            and "btn_hub_next" not in selected and selected["lbl_hub_proj_count"] == "匹配 1 / 7"
            and "HubCopy4" in selected["btn_hub_proj_0"] and "btn_hub_proj_1" not in selected
            and view(output,638)["btn_document"].startswith("HubCopy4 "), "Filtered row opened a different branch")
    require(reset["lbl_hub_proj_count"] == first["lbl_hub_proj_count"]
            and all(first[f"btn_hub_proj_{i}"] == reset[f"btn_hub_proj_{i}"] for i in range(6))
            and reset["lbl_hub_page"] == first["lbl_hub_page"], "Clear and refresh did not restore the list")
    for n, label in ((640, "HubCopy1"), (641, "zBench")):
        nodes = {p["id"]:p for p in read(next(output.glob(f"{n}-*.ui.json")))}
        require(nodes["top_bar"]["bounds"][2] == 800 and label in nodes["btn_hub_proj_0"]["name"]
                and {"btn_hub_browse_proj","btn_hub_new_proj","btn_hub_prev","btn_hub_next",
                     "hub_project_search","btn_hub_refresh"} <= nodes.keys()
                and not any(p["interactive"] and "unclipped" in p for p in nodes.values()),
                f"Project controls were clipped or unreachable at {n}")
    for i in range(8):
        label=view(output,251)["btn_hub_cad_"+str(i)]
        filename=label.split("  ")[1].strip()
        title=view(output,"252-cad-"+str(i))["btn_document"]
        require(title.startswith(filename[:14]), f"Expected {filename} in {title}")
    require("3 件" in view(output,253)["btn_document"],"Sample did not load three bodies")
    sample=workspace/"out/samples/universal_gimbal_3part.stl"
    require(sample.read_bytes()==(workspace/"qa/plain.stl").read_bytes() and
            sample.with_name(sample.stem+"_1.stl").is_file(), "A modified sample was overwritten")
    return {"saved":5000, "discard_restored":200, "distinct_projects":7, "verified_branches":6,
            "reopened_projects":7, "pages":2, "filtered_open":"HubCopy4", "input_home":True, "opened_models":8, "existing_sample_preserved":True}


def intake(workspace, output):
    # Read the persisted assembly graph written by the separate worker.
    results={}
    for name, count, scale, dims, frames in [
        ("small",1,1,[3,2,1],[290]),("metric",1,1000,[40,20,10],[293,302]),
        ("centi",1,10,[40,20,10],[294,314]),("inches",1,25.4,[40,20,10],[295,315]),
        ("instances",2,None,[80,40,10],[]),("forty",40,1,[115,70,6],[]),
        ("part",1,1,[30,20,2],[300]),("part_v2",1,1,[18,44,18],[301])
    ]:
        record=portable(workspace,name)["workspace_revision"]
        folder=workspace/"out/v2_cache/engine"/record["geometry"]
        files=list(folder.glob("session-*/assembly_graph.json"))
        require(files and len(record["engineering"]["part_states"])==count and
                record["stl_unit_mm"]==scale, f"Wrong import {name}")
        for file in files:
            graph=read(file)
            require(len(graph["parts"])==count and graph["bbox_min_mm"]==[0,0,0] and graph["bbox_max_mm"]==dims,
                    f"Mismatch between worker bounds and source {name}")
            if name=="instances":
                positions=[(p["metrics"]["bbox_min_mm"],p["metrics"]["bbox_max_mm"]) for p in graph["parts"]]
                require(positions==[([0,10,0],[40,30,10]),([60,0,0],[80,40,10])],
                        "Wrong component transform or build transform")
        for frame in frames:
            label=view(output,frame)["imp_selection"]
            require(" × ".join(f"{x:.2f}" for x in dims)+" mm" in label, f"Scale mismatch on {frame} {label}")
        results[name]={"bodies":count,"dimensions_mm":dims,"mm_per_unit":scale,"source":record["source_sha256"][:12]}
    for i in [296,297]:
        require("instances.3mf · 2 件" in view(output,i)["btn_document"], "3MF build count")
    require("partial.urdf" in view(output,291)["lbl_hub_status"] and
            not (workspace/"projects/partial.solidproj").exists(), "Partial robot was promoted")
    last=view(output,299)
    require(last["lbl_parts_page"]=="33-40/40" and "forty_part_40" in last["part_btn_7"], "Lost part on page 5")
    require(results["part"]["source"]!=results["part_v2"]["source"], "Different files at one cache key")
    return results


def rows(workspace, output):
    first, last = view(output,257),view(output,258)
    labels=[screen["unit_btn_"+str(i)] for screen in (first,last) for i in range(5)]
    require(all(f"rows_part_{i+1:02}" in text for i,text in enumerate(labels)), "Wrong assembly tree page")
    require(view(output,361)["part_filter_input"]=="f" and "octos_title" in view(output,361),
            "An F key pressed in the filter triggered the fullscreen command")
    require("rows_part_07" in view(output,261)["part_btn_0"] and view(output,261)["lbl_parts_page"]=="1-1/1",
            "Part filtering or keyboard focus changed")
    require("rows_part_09" in view(output,260)["part_btn_0"], "Wrong second page")
    def table(frame, count=6):
        painted=view(output,frame)
        return {painted["alloc_name_"+str(i)].split()[-1]:
                (painted["btn_alloc_proc_"+str(i)],painted["alloc_cost_"+str(i)]) for i in range(count)}
    initial=table(264)
    require(len(initial)==6 and all(value[0]=="FDM" for value in initial.values()), "Expected six visible FDM members")
    changes=[]
    for i,target in enumerate(initial):
        selected=view(output,"265-named-"+str(i))["lbl_alloc_safety"]
        require(target in selected, f"Selected the wrong unit {selected}, expected {target}")
        changed=table("266-change-"+str(i))
        undo=table("267-undo-"+str(i))
        require(set(changed)==set(initial) and changed[target][0]=="SLA" and
                [key for key in changed if changed[key]!=initial[key]]==[target] and
                next(iter(changed))==target and list(undo.items())==list(initial.items()),
                f"Rank {i+1} changed the wrong group or undo left a different ordering")
        changes.append(target)
    second=table(268,4)
    final=table(270)
    require(len(set(initial)|set(second))==10 and next(iter(final))=="rows_part_10" and
            final["rows_part_10"][0]=="SLA", "The last group did not move onto the first page")
    saved=portable(workspace,"rows")["workspace_revision"]["engineering"]
    require(len(saved["unit_members"])==10 and
            [s for s in saved["part_states"] if s[1]!="Fdm"]==[["rows_part_10","Sla","Exploring"]],
            "Saved a different assignment")
    return {"units":10,"cycled_and_undone":changes,"last_group_now_first":"rows_part_10"}


def prompts(workspace,output):
    review=view(output,272)["lbl_review_summary"]
    for n in range(273,278):
        screen=view(output,n)
        require(screen["lbl_alloc_batch"].startswith("200 ") and screen["lbl_review_summary"]==review,
                f"Command applied without acceptance on {n}")
        require(("proposal_detail" in screen)==(n in (275,277)), f"Unexpected proposal on {n}")
    require(view(output,275)["proposal_detail"]==view(output,277)["proposal_detail"] and
            "200 → 5000" in view(output,275)["proposal_detail"], "Translations disagree")
    require(view(output,278)["lbl_alloc_batch"].startswith("5000 ") and
            view(output,279)["lbl_alloc_batch"].startswith("200 "), "Confirm or Undo failed")
    before=view(output,282)
    require(before["lbl_alloc_batch"].startswith("1000 ") and "1000 台" in before["lbl_opt_plans_hdr"],
            "Wrong initial batch")
    for n, plan in enumerate("ABC",283):
        require(view(output,n)["lbl_review_summary"].startswith(plan+" · "), "Plan selection changed")
    require(portable(workspace,"prompts")["workspace_revision"]["engineering"]["batch_qty"]==1000, "Wrong saved batch")
    other=view(output,288)
    require(other["btn_document"].startswith("plain.stl") and "opt_plans_card" not in other and
            not any("5000" in value or "寻优" in value for k,value in other.items() if k.startswith("chat_txt")),
            "Previous design entered the next conversation")
    return {"initial_batch":200,"confirmed_batch":5000,"undo":200,"optimizer_batch":1000,"plans":3}


def stages(workspace,output):
    for prefix,a,b in [("mlay",213,214),("cl",220,221),("clay",224,225),("slay",226,227),
                       ("sls",229,230),("flay",231,232)]:
        screen=view(output,a)
        layers=[k for k,v in screen.items() if k.startswith("btn_"+prefix+"_") and "✓" in v]
        if prefix=="sls":
            layers=["btn_sls_laser","btn_sls_nest"]
        after=view(output,b)
        require(layers and all("✓" not in after[k] for k in layers), f"{prefix} toggles did not work")
    require([view(output,n)["lbl_sim_pct"] for n in (214,215,216)]==["15%","95%","100%"], "Wrong simulation phase")
    require(all("G3" in view(output,n)["lbl_review_summary"] for n in (219,220,222)) and
            "当前 Ø4" in view(output,220)["btn_cool_fix_pins"] and
            "当前 Ø6" in view(output,222)["btn_cool_fix_pins"], "Gate or ejector drift")
    return {"processes":5,"last_gate":"G3","pin_sizes_mm":[4,6],"timeline_pct":[15,95,100]}


def event_counts(output, script):
    records = [rec for rec in read(output / "interactions.json") if rec["script"] == script]
    require(len(records) == 1, f"Missing event recording for {script}")
    return Counter((kind, name) for kind, name in records[0]["events"])


def crop_hashes(output, frames, x=321, y=146, w=768, h=512):
    """Read just the model, excluding variable connection status and panels."""
    import shutil
    import subprocess
    import tempfile
    reader=shutil.which("sips")
    if not reader:
        import os
        if os.getenv("SOLID_STRICT"):
            raise RuntimeError("sips is required to verify the viewport crops")
        print("SKIP viewport comparison (missing sips)")
        return {}
    hashes={}
    with tempfile.TemporaryDirectory() as tmp:
        for i in frames:
            (png,)=output.glob(f"{i}-*.png" if isinstance(i, int) else f"{i}.png")
            dest=Path(tmp)/"region.png"
            subprocess.run([reader,"-c",str(h),str(w),"--cropOffset",str(y),str(x),str(png),"--out",str(dest)],
                           stdout=subprocess.DEVNULL,check=True)
            hashes[i]=sha256(dest.read_bytes()).hexdigest()
    return hashes


def gate_chat(workspace,output):
    ui={i:view(output,i) for i in range(517,529)}
    design=portable(workspace,"gatechat")["workspace_revision"]["engineering"]
    plan=design["flow_plans"]["gatechat"]
    # Independently price the 58 x 32 x 12 mm fixture with its aluminium
    # slider tool, conformal channels, four heated feeds and one cavity.
    base=round(16000+95*58+12*2*(58*32+58*12+32*12)/100)+2800
    piece,runner=plan["quote"]
    require(plan["material_id"]=="pc_abs" and plan["cavities"]==1 and
            design["batch_qty"]==200 and plan["thermal"]["tool"]=="Alu7075" and
            plan["thermal"]["conformal"]["piece_cny"]==piece and runner==4*1200,
            "Saved runner or material does not match the reviewed job")
    price=piece+(base+round(base*.24)+runner)/design["batch_qty"]
    proposals={i:s["proposal_detail"] for i,s in ui.items() if "btn_accept_proposal" in s}
    detail=proposals.get(520,"")
    require(set(proposals)=={520,522} and detail==proposals[522] and
            all(part in detail for part in ("G1 · 浇口 1", "(15.08, 8.32, 12) → (8, 18, 12)",
                "0.218 → 0.222 s", "锁模", "单件估算", f"¥{price:.2f} → ¥{price:.2f}")),
            "Missing, inconsistent or unsolicited gate review")
    field={i:s["lbl_fill_detail"] for i,s in ui.items()}
    require(all(field[i]==field[517] for i in [518,519,520,521,522,524]) and
            field[523]==field[525] and "2.50 MPa" in field[517] and "2.63 MPa" in field[523],
            "Moving or undoing the gate changed other review states")
    require("240.42 mm" in field[526] and "583 段" in field[526] and
            "184.81 mm²" in field[527] and field[527]==field[528] and "未求解气体压力" in field[527],
            "Review layers did not follow the accepted layout")
    gates=plan["layout"]["gates"]
    g=gates[1][0]
    require(plan["layout"]["selected"]==1 and list(map(len,gates))==[3,4,2,5] and
            g["point_mm"]==[8,18,12] and g["face"]==3 and plan["thermal"],
            "Persisted gate differs from the accepted study")
    return {"proposal":detail,"gate":g,"checked_unit_cny":round(price,2),"weld_lines":field[526],"late":field[527],
            "languages":["en","zh"],"undo_redo":True}


def camera(workspace, output):
    import math
    screens={i:view(output,i) for i in range(507,517)}
    events=event_counts(output,"camera")
    for action, count in [("viewcube",2),("projection",1),("pick",1),("reset",1),("open",0)]:
        require(events[action,"viewport_3d"]==count, f"Wrong event count for {action}")
    require(all("surface_anchor" not in s for i,s in screens.items() if i!=511) and
            "@camera" in screens[511]["surface_anchor"], "Ray through an open bore selected a part")
    point=list(map(float,re.findall(r"-?\d+\.\d+",screens[511]["surface_position"])))
    # At 1440x900 the projected center is (874, 435). From the 60 mm
    # fixture and the documented 36 degree vertical lens, this click
    # should land 10.87 mm from the left, directly on the top surface.
    require(len(point)==3 and abs(point[0]-10.87)<0.02 and point[1:]==[26.,12.],
            f"Orthographic pick missed the manufactured face at {point}")
    view_state=read(workspace/"projects/camera.solidproj/studio_ui.json")
    require(view_state["orthographic"] and abs(view_state["cam_yaw"]-math.pi/2)<1e-6 and
            view_state["cam_pitch"]==0 and view_state["cam_pan"]==[0,0],
            "Failed to restore the right-side orthographic view")
    hashes=crop_hashes(output,screens,x=380,y=244,w=698,h=381)
    if hashes:
        require(hashes[507]==hashes[513] and hashes[509]==hashes[510] and
                hashes[514]==hashes[515]==hashes[516] and
                len({hashes[i] for i in (507,508,509,512,514)})==5,
                f"Incorrect projection, reset, through-hole pick or persistence: {hashes}")
    return {"picked_face_mm":point,"through_hole_selected":False,"restored":"orthographic right",
            "viewport_sha256":hashes}


def section(workspace, output):
    screens = {i:view(output,i) for i in range(493,507)}
    require(all("section_bar" not in screens[i] for i in [493,500]),
            "Section controls opened on a solid view")
    planes = {494:(50,30), 495:(50,26), 496:(50,6)}
    planes.update({i:(75,9) for i in range(497,500)})
    planes.update({i:(25,3) for i in range(501,504)})
    planes.update({i:(40,24) for i in range(504,507)})
    for i,(fraction,mm) in planes.items():
        require(screens[i].get("lbl_section_offset")==f"{fraction}% · {mm:.2f} mm",
                f"Wrong cut at {i}. Expected {mm} mm")
    require("btn_accept_proposal" in screens[503] and screens[503]["btn_ai_follow"]=="Follow"
            and "btn_accept_proposal" not in screens[504],"Unconfirmed section or stale proposal")
    moves = event_counts(output,"section")["section","section_offset"]
    require(moves >= 4, "Drag never emitted a live update")
    project = workspace/"projects/crosscut.solidproj"
    saved = read(project/"studio_ui.json")
    require(saved["section"] == {"axis":{"X":[]},"ratio":0.4,"reverse":False} and
            "Section" in saved["view_mode"] and not saved["ai_follow"],
            "Reopened section has drifted")
    return {"axis_midpoints_mm":[30,26,6], "slider_z_mm":9, "moves":moves,
            "reopened_x_mm":24, "confirmed":True}


def inspection(output):
    screens = {i:view(output,i) for i in range(484,493)}
    for i in (484, 487, 489, 490, 492):
        require(screens[i]["imp_selection"].startswith("base ") and "inspection_name" not in screens[i],
                f"Camera/selection did not return or waited for no consent at {i}")
    require("btn_accept_proposal" in screens[490] and screens[490]["btn_ai_follow"] == "Follow",
            "Follow off did not request a decision")
    for i, name, section in ((485,"elbow",True), (486,"elbow",False), (488,"upper",False), (491,"elbow",True)):
        require(screens[i]["imp_selection"].startswith(name+" ") and
                "@"+name in screens[i]["inspection_name"] and
                (screens[i]["inspection_cut"] == "看完整件") == section,
                f"Wrong inspection in frame {i}")
    receipt = {"focused": ["elbow","upper"], "section":True, "follow_off":"confirmed"}
    samples=crop_hashes(output,screens)
    if samples:
        require(len({samples[i] for i in (484,487,489,490,492)})==1 and samples[485]==samples[491]
                and len(set(samples.values()))==4, "Section, full focus or restored camera did not paint the expected change")
        receipt["viewport_sha256"]=samples
    return receipt


def surface(workspace, output):
    screens = {i:view(output, i) for i in range(473, 484)}
    require(screens[473]["imp_pins"] == screens[481]["imp_pins"] == screens[475]["imp_pins"]
            and "0 个标注" in screens[475]["imp_pins"] and "surface_anchor" not in screens[481]
            and "@surface" in screens[474]["surface_anchor"] and screens[475]["surface_note"] == "F3 left",
            "Opening or cancelling the prompt created an edit or stole a text shortcut")
    require("1 个冻结面" in screens[476]["imp_pins"] and "5 个标注" in screens[482]["imp_pins"]
            and "assembly datum" in screens[483]["zone_last"], "Surface edits did not reach the zone list")
    require(all(label in screens[i]["lbl_wb_title"] for i,label in
                ((477,"工艺分配"),(478,"Adapt"),(479,"Ship"),(480,"空间约束")))
            and "btn_ai_follow" in screens[480], "Stage and chat shortcuts did not switch views")
    state = portable(workspace, "surface")["workspace_revision"]["engineering"]
    pins = state["pins"]
    kinds = [p["region"]["kind"] for p in pins]
    require(kinds == ["Interface", "Preserve", "Avoid", "Grow", "Note"] and
            pins[0]["note"] == "F3 left" and pins[-1]["note"] == "assembly datum", "Incorrect surface commands")
    for pin in pins:
        x, y, z = pin["world_pos"]
        require(pin["part_id"] == "surface" and pin["face_id"] == 5 and abs(y) < 0.001
                and 0 <= x <= 58 and 0 <= z <= 12 and pin["region"]["xyz"] == pin["world_pos"]
                and all(abs(pt[1]) < 0.001 for pt in pin["region"]["face"]), "Anchor is off the picked surface")
    positions=([17.99,0,5.01],[8.55,0,6.26],[24.58,0,7.60],[32.41,0,8.00],[22.61,0,6.45])
    # Integer pixel samples lie within one half pixel of each target.
    require(max(abs(a-b) for pin,target in zip(pins,positions)
                for a,b in zip(pin["world_pos"], target)) < 0.08,
            "Saved position differs from the projected surface")
    return {"regions":kinds, "face":pins[0]["face_id"], "xyz_mm":pins[0]["world_pos"],
            "stage_shortcuts":4, "dismissed":2}


def goals(workspace, output):
    frames = {key: view(output, key) for key in range(463, 471)}
    def targets(frame):
        return tuple(frames[frame][key] for key in
                     ("imp_kg", "imp_fos", "imp_batch", "imp_scale", "imp_price"))
    initial = ("1", "2.5", "200", "2000", "")
    parsed = ("0.75", "2", "300", "5000", "160")
    require(targets(463) == targets(464) == targets(469) == initial and
            "未提取" in frames[464]["imp_hint"], "Negation or Undo changed a field")
    for frame in (465, 466, 467, 468, 470):
        require(targets(frame) == parsed, f"Fields changed in frame {frame}")
    for frame in (465, 467):
        require("待锁" in frames[frame]["imp_form"] and "0 个标注" in frames[frame]["imp_pins"],
                "Preview applied a lock")
    require(frames[466]["imp_form"] == frames[469]["imp_form"] == "锁定外形" and
            frames[468]["imp_form"] == frames[470]["imp_form"] == "解锁外形",
            "Cancel or Undo left an unwanted lock")
    revision = portable(workspace, "intake")["workspace_revision"]
    state = revision["engineering"]
    goal = state["goal"]
    require(goal["first_batch"] == state["batch_qty"] == 300 and goal["scale_batch"] == 5000
            and goal["budget_cap_cny"] == 160 and goal["load_kg"] == 0.75 and goal["target_safety"] == 2
            and state["intent"]["pool"] == ["Fdm", "Cnc"] and state["intent"]["purpose"] == frames[467]["imp_purpose"]
            and len(state["pins"]) == 1 and state["pins"][0]["part_id"] == "intake"
            and state["pins"][0]["region"]["kind"] == "Preserve", "Saved goals/locks differ from review")
    doc = view(output, 471)
    confirmed = view(output, 472)
    require("工程内核对通过的副本" in doc["doc_caption"] and
            doc["doc_input"].startswith("$SOLIDWORKS_HOME/projects/") and "01_brief" in doc["doc_input"] and revision["source_sha256"] in doc["doc_input"] and
            confirmed["imp_purpose"] == frames[467]["imp_purpose"] and
            confirmed["imp_form"] == "解锁外形" and confirmed["imp_batch"] == "300"
            and "58.00 × 32.00 × 12.00 mm" in confirmed["imp_selection"],
            "Wrong source revision after supplier replaced the model")
    return {"confirmed": parsed, "relink": "verified archived source", "pool": state["intent"]["pool"], "revision": revision["revision"],
            "languages": ["zh", "en"], "protected_part": state["pins"][0]["part_id"]}


def annotation(workspace, output):
    require(view(output,335)["imp_form"] == "解锁外形" and
            view(output,336)["imp_lock"] == "解锁工艺", "Lock controls did not change")
    design = portable(workspace,"annotated")["workspace_revision"]
    state = design["engineering"]
    goal = state["goal"]
    require(state["batch_qty"] == goal["first_batch"] == 300 and goal["scale_batch"] == 3000
            and goal["budget_cap_cny"] == 60 and goal["target_safety"] == 2
            and goal["locked_part_ids"] == [] and set(state["intent"]["pool"]) == {"Fdm","SlsMjf","Sla","Mold"},
            "The confirmed goals differ from the values on screen")
    note, locked = state["pins"]
    position = note["world_pos"]
    move = note["offset"]
    require(event_counts(output,"annotation")["pin","viewport_3d"] == 1 and
            note["part_id"] == locked["part_id"] == "annotated" and note["face_id"] == 2
            and note["note"] == "Height reference" and note["region"]["radius_mm"] == 2
            and note["region"]["xyz"] == position == move["at"] and position[2] == 12
            and 0 < position[1] / 32 < position[0] / 58 < 1, "3D ray missed the requested triangle")
    require(note["applied"] and move["axis"] == 2 and move["moved_faces"] == 2
            and move["before_mm"] == 12 and abs(move["after_mm"] - 12.4) < 1e-5 and
            abs(move["delta_mm"] - .4) < 1e-5 and not locked["applied"] and
            locked["region"]["kind"] == "Interface" and
            all(abs(v[2] - 12.4) < 1e-5 for v in locked["region"]["face"]),
            "The frozen face moved or the part failed to change height")
    labels = [view(output, i)["lbl_datum_pins_list"] for i in [341,342,343,344]]
    require(len(set(labels)) == 1 and "12.000 → 12.400 mm" in labels[0] and "冻结接口" in labels[0] and
            any("偏移会违反" in s for s in view(output,342).values()), "Lost or modified a protected face")
    return {"height_mm": [12,12.4], "face": note["face_id"], "coordinates_mm": position,
            "unchanged_interface": locked["face_id"], "batch": state["batch_qty"]}


def motion_clip(workspace, output):
    counts = event_counts(output, "motion_clip")
    forces = []
    for i in range(345,350):
        frame = view(output,i)
        label = frame["lbl_fit_contact_detail"]
        forces.append([float(v) for v in re.findall(r"(?:压入|拔出) ([0-9.]+) N", label)])
        require("阻挡" in label and "26 帧" in label and "12–25 N" in label
                and "+0.250" in frame["lbl_fit_clash_detail"], "Wrong clip clearance or snap path")
    require(all(v == [22.15,44.15] for v in forces) and counts["clip","viewport_3d"] >= 6,
            "Expected force history, direct clip manipulation and repeatable results")
    return {"insertion_n":forces[0][0], "withdrawal_n":forces[0][1],
            "direct_events":counts["clip","viewport_3d"], "rigid_path_clear": False}


def motion_joint(workspace, output):
    counts = event_counts(output, "motion_joint")
    require(counts["joint","viewport_3d"] >= 8, "Joint drag moved the camera")
    for i in (350,356):
        require("拆装路径" in view(output,i)["lbl_fit_joint"], "Failed to restore disassembly")
    for i,angle in ((355,0),(352,36),(353,72),(354,72)):
        screen = view(output,i)
        detail = screen["lbl_fit_contact_detail"]
        require(f"J1 · {angle}.0°" in screen["lbl_fit_joint"] and "26 帧" in detail and
                "50.00% 穿透" in detail and "帧间检查" in detail and "阻挡" in detail
                and "> 0.5" in detail, f"Lost joint or mid-arc collision at {i}")
    return {"joint":"J1", "degrees":[0,36,72], "collision_degrees":45,
            "direct_events":counts["joint","viewport_3d"], "path_clear": False}


def explore(workspace, output):
    right_only, full = view(output,317),view(output,318)
    require("lbl_wb_title" not in right_only and "octos_title" in right_only and
            "lbl_wb_title" not in full and "octos_title" not in full, "Side panes still painted")
    part = view(output,323)
    require("1 件" in part["zoom_sum"] and "¥0.05" in part["zoom_sum"] and
            "L3" in part["lbl_receipt_0"] and "explore_part_02 · 核对采购规格或改为自制" in part["lbl_receipt_1"],
            "Small hardware jump selected the wrong part or price")
    rows, codes = [], set()
    for i,kg in enumerate([.5,1.,2.,2.]):
        screen=view(output,325+i)
        fos,code=screen["lbl_fea_fos"].split(" · ")
        weakest=screen["lbl_fea_weakest"]
        safety=float(fos.split("/")[0])
        deflection=float(weakest.split(" · ")[1].split("/")[0])
        passed=safety>=2.5 and deflection<=1
        require("explore_part_01" in weakest and "/2.50×" in fos and "/1.00" in weakest and
                f"{kg:.2f} kg" in screen["lbl_status_left"] and code in screen["lbl_review_summary"]
                and (screen["lbl_review_pill"]=="静载达标") == passed == (i==3),
                f"Strength or deflection status disagrees at {kg} kg")
        rows.append({"load_kg":kg,"safety":safety,"deflection_mm":deflection,"passes":passed})
        codes.add(code)
    for b in rows[1:3]:
        ratio=b["load_kg"]/rows[0]["load_kg"]
        require(abs(b["safety"]*ratio-rows[0]["safety"])<.03 and
                abs(b["deflection_mm"]-rows[0]["deflection_mm"]*ratio)<.005,
                "The force changed but the beam response did not scale")
    preview=view(output,"330a-budget-feasible")
    floor=float(re.search(r"最低成本 · ¥(\d+\.\d+)",preview["lbl_adv_elim_0"])[1])
    require(10 < floor < 23 and "23.00" in preview["lbl_alloc_budget"]
            and preview["btn_review_sec"]=="取消预览" and "待确认" in preview["lbl_review_summary"],
            "A feasible quote must remain a preview pending explicit confirmation")
    goal=view(output,331)
    require(len(codes)==4 and "固定 1 件" in view(output,330)["lbl_alloc_safety"]
            and "固定 0 件" in goal["lbl_alloc_safety"] and "4000" in goal["lbl_alloc_batch"]
            and "10.00" in goal["lbl_alloc_budget"] and "待复核" in goal["lbl_alloc_budget"]
            and "预算不足" in goal["lbl_adv_elim_0"] and f"{floor:.2f}" in goal["lbl_adv_elim_0"]
            and "保留当前分配" in goal["lbl_adv_elim_1"] and "2 件待确认" in view(output,332)["lbl_ship_sub"],
            "Constraint, selection, or draft approval lost on transition")
    return {"static_tests":rows, "purchase_candidate":"explore_part_02", "preview_budget_cny":23, "minimum_cny":floor, "budget_cny":10, "mix_applied":False}


def files(workspace, output):
    for frame,expected in ((359,200),(367,200),(370,5000),(371,200),(372,200),(374,5000)):
        require(view(output,frame)["lbl_alloc_batch"].startswith(f"{expected} "),
                f"Wrong batch on restore, undo, redo, branch or reopen at {frame}")
    require("已核对" in view(output,360)["doc_f0"] and
            "Baseline 200" in view(output,366)["doc_f1"] and
            "已核对" in view(output,366)["doc_f1"] and
            "可撤销" in view(output,367)["lbl_receipt_1"], "A snapshot is missing or unusable")
    require((workspace.parent/"clipboard.txt").read_text() == str(workspace/"qa/archive.stl"),
            "Copy selected another document")
    parent = portable(workspace, "archive")
    branch = portable(workspace, "SnapshotCopy")
    (snapshot,) = parent["snapshots"]
    for name in ("archive","SnapshotCopy"):
        file = workspace/"projects"/(name+".solidproj")/"snapshots"/snapshot["file_name"]
        require(sha256(file.read_bytes()).hexdigest() == snapshot["sha256"] and
                read(file)["workspace_revision"]["revision"] == snapshot["revision"],
                "The verified snapshot did not survive branching")
    require(parent["project_id"] == branch["parent_project_id"] != branch["project_id"] and
            branch["workspace_revision"]["revision"] == snapshot["revision"] and
            branch["workspace_revision"]["engineering"]["batch_qty"] == 200 and
            parent["workspace_revision"]["engineering"]["batch_qty"] == 5000,
            "The branch replaced the parent or lost its restored state")
    return {"restore":200, "undo":5000, "redo":200, "parent":5000, "branch":200,
            "verified_snapshot":snapshot["sha256"][:12]}


def reconnect(workspace, output):
    for frame, batch in ((376,1000),(377,5000)):
        before = view(output,frame)
        require("引擎离线" in before["lbl_status_right"] and "未验证" in before["lbl_status_left"]
                and "btn_mcp_retry" in before and before["lbl_alloc_batch"].startswith(f"{batch} "),
                "Disconnected process showed a live engine or lost the offline edit")
    require("保存失败，修改已保留" in view(output,377)["lbl_status_left"]
            and not (workspace/"projects/offline_v2.solidproj").exists(), "Offline save was ambiguous")
    narrow = view(output, "377a-offline-compact")
    require("btn_mcp_retry" in narrow and "保存失败，修改已保留" in narrow["lbl_status_left"]
            and "ai_input" not in narrow, "Reconnect is inaccessible without Chat on a narrow screen")
    after, saved = view(output,378), view(output,379)
    require("btn_mcp_retry" not in after and "已重连并核对" in after["lbl_status_left"] and
            "MCP 65" in after["lbl_status_right"] and "已保存" in saved["lbl_status_left"],
            "Retry failed to load the model or confirm saving")
    design = portable(workspace,"offline")["workspace_revision"]
    (file,) = (workspace/"out/v2_cache/engine"/design["geometry"]).glob("session-*/assembly_graph.json")
    graph = read(file)
    require(graph["batch_qty"] == design["engineering"]["batch_qty"] == 5000 and
            graph["bbox_max_mm"] == [62,33,11] and
            not (workspace/"projects/offline_v2.solidproj").exists(), "The worker loaded stale model settings")
    return {"unavailable":True, "verified_on_retry":True, "worker_batch":5000, "saved_batch":5000}


def mixed_controls(output):
    for i,part in enumerate((2,3,5,1,4,6)):
        screen = view(output,"303-member-"+str(i))
        require(screen["ship_row_"+str(i)].startswith("▸") and
                f"-{part:03}-" in screen["lbl_receipt_1"], "Ship list selected the wrong component")
    for frame, printer in ((307,"Form 4"), (308,"联泰"), (309,"Bambu X1C")):
        screen = view(output,frame)
        require("重新生成并校验" in screen["lbl_ship_sub"] and printer in screen["lbl_receipt_1"],
                "The active package survived an incompatible printer change")


def check_events(script, events):
    """Reject a nominally successful pointer operation that another widget absorbed."""
    remaining = iter(events)
    for line in script.read_text().splitlines():
        if line.startswith("!"):
            control = line[1:].strip()
            require(any(key == control and kind in {"click","focus","change"}
                        for kind,key in remaining), f"{script.stem}: no ordered event from {control}")


def layout_widgets(source):
    """Inventory literal widgets and repeated IDs from the exact sources under test."""
    definitions = {}
    parents = {}
    for path in [source/"ui_dsl.rs", *sorted((source/"ui_dsl").glob("*.rs"))]:
        dsl = path.read_text()
        parents.update(re.findall(r"\blet\s+(\w+)\s*=\s*(\w+)\s*\{", dsl))
        # The panel macros bind one list to each $slot in the script.
        # Reject incomplete expansion instead of silently dropping controls.
        slots = dict(re.findall(r"\$(\w+)\s*:=\s*(\w+)", dsl))
        groups = re.findall(r"studio_\w+_panel!\s*\{([^{}]*)\}", dsl)
        fields = re.findall(r"(\w+):\s*\[([\w,\s]+)\]", "\n".join(groups))
        require(len(slots) == len(fields) and slots.keys() == {k for k, _ in fields},
                f"Unresolved repeated controls in {path.name}")
        widgets = re.findall(r"(?<!\$)\b(\w+)\s*:=\s*(\w+)", dsl)
        for key, ids in fields:
            widgets.extend((name, slots[key]) for name in re.findall(r"\w+", ids))
        for name, kind in widgets:
            require(name not in definitions, f"Duplicate widget ID {name} in {path.name}")
            definitions[name] = kind
    return definitions, parents


def coverage(root, output, complete=False, studio=None):
    """Build coverage from emitted Makepad events and the review's original control IDs."""
    records = read(output/"interactions.json")
    original = set(read(root/"docs/review/studio-v3/actions.json")["controls"])
    # Check the exact source snapshot used by the running JIT session.
    source = (studio or root/"studio")/"src"
    definitions, parents = layout_widgets(source)
    # The DSL can give a button any name. Follow aliases such as
    # SProcessTab -> STabBtn -> SBtn -> ButtonFlat before counting controls.

    def derived_from(prefix):
        types = {t for t in (*definitions.values(), *parents.values()) if t.startswith(prefix)}
        while additions := {child for child, base in parents.items() if base in types} - types:
            types.update(additions)
        return {name for name, kind in definitions.items() if kind in types}

    inputs = derived_from("TextInput")
    buttons = derived_from("Button")
    covered, kinds, commands, actions = set(), Counter(), {}, {}
    for record in records:
        script = record["script"]
        for event,key in record["events"]:
            kinds[event] += 1
            if key in buttons and event == "click" or key in inputs and event == "change":
                covered.add(key)
            row = commands.setdefault(key, {})
            row.setdefault(script,Counter())[event]+=1
            actions.setdefault(script,Counter())[event]+=1
    expected = inputs | buttons
    missing = sorted(expected - covered)
    other = set(commands) - expected
    prior_missing = sorted(original - covered - other)
    viewport = {"pick","open","pin","camera","viewcube","projection","reset","section","fdm","resin","joint","clip","gate","load"}
    plots = {"quantity","frontier"}
    missing_gestures = sorted((viewport | plots) - set(kinds))
    stats = {
        "scripts":len(records), "actions":sum(kinds.values()),
        "original_controls":len(original), "original_exercised":len(original)-len(prior_missing),
        "buttons":len(buttons), "buttons_clicked":len(covered & buttons),
        "text_fields":len(inputs), "text_fields_changed":len(covered & inputs),
        "extra_widgets":sorted(other), "unexercised":missing,
        "missing_original":prior_missing,"gestures_not_seen":missing_gestures, "counts":kinds,
    }
    result = {"summary":stats,"scripts":actions,"controls":commands}
    (output/"coverage.json").write_text(json.dumps(result,indent=2,sort_keys=True)+"\n")
    if complete:
        require(not missing and not prior_missing and not missing_gestures,
                f"Incomplete interactive coverage: {missing}, {prior_missing}, {missing_gestures}")
    return stats


def layer_endpoints(output, name):
    fdm = name == "presets"
    start, last, kind = (380,60,"fdm") if fdm else (383,564,"resin")
    count = event_counts(output, name)[kind,"viewport_3d"]
    require(count >= 5, f"The {kind} drag was not picked up")
    for offset, layer in enumerate((last,1,2)):
        values = view(output, start+offset)
        require(values["lbl_move_counter"].startswith(f"第{layer}层 · ") if fdm else
                values["lbl_sla_total_layers"] == f"{layer}/{last} 层",
                f"The {kind} slider did not reach layer {layer}")
    return [last,1,2]


def study_inputs(qa, source, projects):
    """Copy only the study fixture. Never follow baked-in machine paths."""
    (qa/"study.stl").write_bytes((qa/"stages.stl").read_bytes())
    shell = projects / "AdoraNano_5k_Steel.solidproj"
    pptx = shell / "01_brief/主体模流分析-prt0001.pptx"
    (qa/"factory.pptx").write_bytes(pptx.read_bytes())
    (qa/"tool.step").write_bytes((shell/"03_tune/m02_occt_mold_ready_shrink055.step").read_bytes())
    (qa/"wrong.step").write_bytes((projects/"SO-102_Shoulder_Proto.solidproj/03_tune/arm_shoulder_upper_links_6061.step").read_bytes())
    # Preserve every chart pixel. Only exchange the pressure links, so a
    # reader which substitutes constants or trusts image numbers fails.
    for output in ["swapped","no-settings","warmer","wrong-grade"]:
        swap = output == "swapped"
        with zipfile.ZipFile(pptx) as data, zipfile.ZipFile(qa/(output+".pptx"),"w",zipfile.ZIP_DEFLATED) as target:
            for name in data.namelist():
                body=data.read(name)
                if swap and name=="ppt/slides/_rels/slide12.xml.rels":
                    body=body.replace(b"image29.png",b"image40.png")
                if swap and name=="ppt/slides/_rels/slide23.xml.rels":
                    body=body.replace(b"image40.png",b"image29.png")
                if output=="no-settings" and name=="ppt/slides/slide6.xml":
                    body=body.replace(b"Filling time",b"Unsupported")
                if output=="warmer" and name=="ppt/slides/slide6.xml":
                    body=body.replace(b"235.000",b"240.000")
                if output=="wrong-grade" and name=="ppt/slides/slide5.xml":
                    body=body.replace(b"PC-345K",b"PC-unknown")
                target.writestr(name,body)
    names = ["reconciliation_3d.json", "m02_pure_shell.meshbin"] + [
        f"m02_g{i}_field.mfield" for i in range(4)]
    for output in [qa/"reference",qa/"invalid-field"]:
        output.mkdir()
        for name in names:
            data = (source/name).read_bytes()
            if name == "m02_g2_field.mfield" and output.name=="invalid-field":
                data = data[:-1] + bytes([data[-1]^1])
            (output/name).write_bytes(data)


def covered_at_seek(field, candidate, clock, seconds):
    """Independently clip each painted triangle at the requested arrival time."""
    import math

    def area(a, b, c):
        ux, uy, uz = (b[i] - a[i] for i in range(3))
        vx, vy, vz = (c[i] - a[i] for i in range(3))
        return 0.5 * math.hypot(uy*vz-uz*vy, uz*vx-ux*vz, ux*vy-uy*vx)

    points = [(x, y, z, ts[candidate]) for x, y, z, *ts in struct.iter_unpack("<7f", field.read_bytes())]
    require(len(points) == 54316 * 3 and all(math.isfinite(x) for p in points for x in p),
            "Missing or invalid STEP arrival field")
    duration = max(p[3] for p in points)
    phase = min(range(101), key=lambda k: abs(k * duration / 100 - seconds))
    cutoff = duration * phase / 100
    require(f"预演 {phase}%" in clock and f"{cutoff:.4f} s" in clock,
            "Seek did not select the closest elapsed time")
    total = wet = 0.0
    for i in range(0, len(points), 3):
        face = points[i:i+3]
        total += area(*face)
        polygon = []
        for a, b in zip(face, face[1:]+face[:1]):
            if a[3] <= cutoff:
                polygon.append(a)
            if (a[3] <= cutoff) != (b[3] <= cutoff):
                w = (cutoff - a[3]) / (b[3] - a[3])
                polygon.append([x + w * (y-x) for x, y in zip(a,b)])
        for j in range(2, len(polygon)):
            wet += area(polygon[0], polygon[j-1], polygon[j])
    covered = wet / total * 100
    reported = float(re.search(r"表面覆盖 ([0-9.]+) %",clock)[1])
    require(0 < covered < 100 and abs(covered-reported) < .0051,
            f"Expected {covered:.3f}% surface coverage, read {reported}")
    return dict(request_s=seconds, time_s=cutoff, elapsed_pct=phase, covered_pct=covered)


def check_comparison(qa,output):
    ui={i:view(output,i) for i in range(543,568)}
    clock=lambda i:ui[i]["study_clock"]
    reply=lambda i:ui[i]["study_reply"]
    def source(name):
        return sha256((qa/name).read_bytes()).hexdigest()
    require("G2" in clock(543) and "第 6 / 14" in clock(543) and "°C" in ui[543]["study_range"]
            and clock(544)==clock(543) and "只选一个" in reply(544),"Rejected prompt mutated playback")
    require(all(s in reply(545) for s in ("重复三角形","非流形边 188","绕序冲突 6332")) and
            "输入文件路径" in reply(546),"Missing archive mesh audit or entry point")
    require("4/6" in reply(547) and reply(547).count("未识别")==2,"Swapped pressure images accepted")
    require(all(s in reply(548) for s in ("6/6","539936","113.901 MPa","149.663 MPa","235 °C","9.55 s"))
            and "401.752 t" in ui[548]["study_comparison"],"PPTX chart or table incorrectly read")
    require("Filling time" in reply(549) and "未替换数据" in reply(550) and
            ui[548]["study_comparison"]==ui[549]["study_comparison"]==ui[550]["study_comparison"],
            "Unusable report or unrelated part replaced the review")
    trials=[]
    for j in range(4):
        i=552+j
        info=ui[i]
        data=info["study_raw"]
        layout=info["study_mapping"]
        cost=info[f"study_g{j}"]
        record=info["study_comparison"]
        require("54316 面" in info["study_title"] and "表面覆盖 100.00 %" in clock(i) and
                "未执行体积求解" in info["study_status"] and "不能用于签核" in info["study_status"]
                and "235 °C" in data and "模具 75 °C" in data and "顶出 105 °C" in data and
                f"G{j} 历史档案值" in record and "401.752 t" in record and "无法给出吻合度" in record,
                f"Missing source, model or temperature provenance for G{j}")
        require(("位置待复核" in layout)==(j!=1) and "STEP 实体保持原尺寸" in layout,
                "Gate projection concerns were hidden")
        offsets=list(map(float,re.findall(r"[0-9]+\.[0-9]+",reply(i).split("假设")[0])))
        require(len(offsets)==[3,4,2,5][j] and abs(max(offsets)-[22.25,.51,9.58,27.69][j])<.02,
                f"Gate offsets for G{j} disagree")
        trials.append(dict(id=f"G{j}",offsets_mm=offsets,
             seconds=float(re.search(r"([.0-9]+) s",clock(i))[1]),
             estimated_inlet_mpa=float(re.search(r"([.0-9]+) MPa",data)[1]),
             estimated_clamp_t=float(re.search(r"本机表面估算\s+([0-9.]+) t",record)[1]),
             estimated_piece_cny=float(re.search(r"¥([0-9.]+)",cost)[1])))
    require(len(set(r["estimated_inlet_mpa"] for r in trials))==4 and
            len(set(r["estimated_piece_cny"] for r in trials))>1,"Stale surface calculation")
    seek = covered_at_seek(qa.parents[1]/"tmp/study-arrival.f32", 1, clock(556), 1.0)
    require("G1" in clock(556) and "压力口径不同" in reply(556), "Missing study pressure warning")
    require(0<int(re.search(r"预演 (\d+)%",clock(557))[1])<100 and "337592" in reply(558)
            and "体积填充 85.49 %" in clock(559) and "表面覆盖" in clock(561),"Wrong source or paused view")
    for name in ("tool.step","factory.pptx"):
        require(source(name)[:12] in reply(560),f"Missing origin of {name}")
    require("240 °C" in ui[563]["study_raw"] and ui[563]["study_comparison"]!=ui[562]["study_comparison"]
            and "未替换数据" in reply(564) and source("warmer.pptx")[:12] in reply(565)
            and source("warmer.pptx")[:12] in reply(566)
            and ui[562]["study_raw"]==ui[567]["study_raw"] and
            ui[562]["study_comparison"]==ui[567]["study_comparison"],"Report edit did not recompute or restore")
    images=crop_hashes(output,[552,553,554,555,556,559,561,567],145,186,765,460)
    if images:
        require(len(set(images.values()))==6 and images[553]==images[561]==images[567],
                "Surface field did not change or restore in the viewport")
    return {"seek":seek,"surface_solutions":trials,"report_sha256":source("factory.pptx"),"step_sha256":source("tool.step"),
            "pressure_legend_mpa":113.901,"sprue_axis_mpa":149.663,"clamp_axis_t":401.752,
            "nonmanifold_edges":188,"winding_conflicts":6332,"repeated_faces":18,
            "step_faces_after_cleanup":54316,"bidirectional_samples":337592,
            "temperature_recomputed":True,"rendered":bool(images),"fresh_openfoam":False}


def recording(workspace, output, study, env):
    import verify_study
    qa = workspace/"qa"
    for source in (qa/"reference").iterdir():
        require((study / source.name).read_bytes()==source.read_bytes(),"Archive playback rewrote a file")
    require("未打开档案" in view(output,398)["study_status"] and "m02_g2_field" in view(output,398)["study_status"],
            "A modified field was accepted")
    for i in [386,397,399]:
        require(view(output,i)["lbl_alloc_batch"].startswith("5000 ") and "study_close" not in view(output,i),
                "Playback changed the current design")
    require(not (workspace/"projects/study.solidproj/project.json").exists(), "Save inside playback changed the document")
    report=read(qa/"reference/reconciliation_3d.json")
    final=[]
    for i, frame in enumerate([387,388,389,394]):
        ui=view(output,frame)
        data=report["candidates"][i]
        history=data["timeline"]
        last=history[-1]
        require(f'G{i}' in ui["study_clock"] and "末帧未充满" in ui["study_raw"] and
                f'{last["time_s"]:.4f} s' in ui["study_clock"] and
                f'{last["fill_pct"]:.2f} %' in ui["study_clock"] and
                f'{data["raw_openfoam_peak_p_mpa"]:.4f} MPa' in ui["study_raw"] and
                "不能用于签核" in ui["study_status"] and "401.75 t" in ui["study_comparison"] and
                "284.80 t" in ui["study_comparison"] and
                data["mfield_sha256"][:12] in ui["study_origin"], "Wrong playback data")
        final.append(dict(id=data["candidate_id"],fill=last["fill_pct"],seconds=last["time_s"],
                          cells=data["mesh_cells"],frames=len(history),raw_peak_mpa=data["raw_openfoam_peak_p_mpa"]))
    require("°C" in view(output,388)["study_range"] and "MPa" in view(output,389)["study_range"],"Field switch ignored")
    pause=view(output,390)["study_clock"]
    frame=int(re.search(r"第 (\d+) /",pause)[1])
    require(1<frame<14 and f"第 {frame-1} /" in view(output,391)["study_clock"] and
            view(output,392)["study_clock"]==pause and "第 13 /" in view(output,395)["study_clock"] and
            "第 14 /" not in view(output,396)["study_clock"],"Pause, single step or keyboard failed")
    comparison=check_comparison(qa,output)
    comparison["mcp"]=verify_study.inspect(qa,env,comparison)
    return {"archive":report["part_id"],"triangles":report["meshbin_triangles"],"history":final,"executed_now":False,
            "comparison":comparison}


def compact(output, frames):
    """Check painted rectangles, including overflow hidden by an ancestor."""
    widths = {443:1440, 15:1440, 444:1392, 445:1391, 449:1280, 450:1180,
              446:1168, 447:1167, 451:1152, 22:1920}
    widths.update(dict.fromkeys([16,17,18,19,20,21,452,453,454,455,456], 1024))
    widths.update(dict.fromkeys(range(457,462),800))
    stage_widths = {}
    for frame, width in widths.items():
        (png,) = [name for name in frames if name.startswith(f"{frame}-")]
        w, h = frames[png]
        items = read(output / (png[:-4]+".ui.json"))
        nodes = {node["id"]:node for node in items}
        require(w == width, f"Resize stopped before reaching {width}")
        left = "left_workbench" in nodes
        right = "ai_dock" in nodes
        require((left, right) == (frame not in (17, 445, 461), frame in (15, 17, 22, 444, 445, 461)),
                f"Panel preference changed during resize at {frame}")
        stage = nodes["stage_col"]["bounds"]
        stage_widths[frame] = stage[2]
        dock_width = 336 if w >= 1028 else 332
        if right:
            require(nodes["ai_dock"]["bounds"][2] == dock_width, f"Incorrect Octos width at {frame}")
        require(stage[0] == 308*left and stage[0]+stage[2] == w-dock_width*right,
                f"Docks obscure stage at {frame}")
        if frame == 443:
            require(nodes["viewport_3d"]["bounds"][2] >= .68*w, "Default viewport too narrow")
        controls = ["btn_document","btn_left_toggle","btn_ai_toggle","btn_deliver_top","btn_fullscreen",
                    "stage_btn_import","stage_btn_allocate","stage_btn_adapt","stage_btn_ship",
                    "btn_review_cta","btn_review_sec","lbl_status_left"]
        if frame in (20,21,22,456,457,458,459):
            controls.extend(["btn_ship_view_bom","btn_ship_view_dual","btn_ship_view_guide",
                             "btn_ship_export","btn_ship_commit_all"])
        elif frame in (19,452,453,454):
            controls.extend(["btn_subtab_sim","btn_subtab_fit","btn_subtab_wall","btn_subtab_datum"])
        elif frame == 455:
            controls.extend(["imp_solve","imp_purpose","imp_assets"])
        else:
            controls.append("tco_chart")
            if left:
                controls += ["btn_adv_apply_mix", "btn_batch_5000"]
            require(nodes["tco_chart"]["bounds"][2] >= 196, f"No space for chart label at {frame}")
        for control in controls:
            node = nodes.get(control)
            require(node and "unclipped" not in node, f"Clipped or missing {control} in {png}")
            x,y,r,s = node["bounds"]
            require(x >= 0 and y >= 0 and x+r <= w+.5 and y+s <= h+.5 and r > 1 and s > 1,
                    f"Out of bounds {control} in {png}")
        if frame in (16,18):
            require("1000 台" in nodes["lbl_status_left"]["name"] and
                    "1000 台" in nodes["lbl_status_right"]["name"] and
                    nodes["lbl_alloc_batch"]["name"].startswith("1000 "), "Stale batch in the status bar")
    menu = view(output,448)
    require("doc_close" in menu and "stage_btn_ship" not in menu, "Compact menu does not trap input")
    return {"window_widths": sorted(set(widths.values())), "frames": len(frames),
            "initial_stage_px": stage_widths[443], "minimum_stage_px": min(stage_widths.values()),
            "narrowest_full_workflow_px": 1024, "quantity_from_chart": 1000}
