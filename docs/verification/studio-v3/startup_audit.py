"""Exercise the original startup matrix with real Studio, real MCP and a read-only request trace."""
import argparse
from hashlib import sha256
import re
import struct
import json
import os
from pathlib import Path
import runpy
import shlex
import shutil
import subprocess
import sys
import tempfile
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parents[3]
BASE = ROOT / "docs/review/studio-v3"


def require(ok, text):
    if not ok:
        raise ValueError(text)


def trace():
    # Forward JSON-RPC frames unmodified. Studio sends a single request at
    # a time. Keep only selected fields needed to compare the UI and engine.
    with subprocess.Popen([os.environ["AUDIT_MCP"]], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        with Path(os.environ["AUDIT_TRACE"]).open("a", encoding="utf-8") as handle:
            for line in sys.stdin.buffer:
                msg = json.loads(line)
                params = msg.get("params") or {}
                tool = params["name"] if msg["method"] == "tools/call" else msg["method"]
                args = params.get("arguments", {})
                fields = {k: args[k] for k in ("part_id", "batch_qty", "material_id", "mode",
                          "initial_batch", "scale_batch", "load_n", "target_fos", "load_kg", "min_load_kg", "payload_kg", "cooling_layout", "stl_unit_mm") if k in args}
                child.stdin.write(line)
                child.stdin.flush()
                reply = None
                if "id" in msg:
                    raw = child.stdout.readline()
                    require(raw, f"No response for {tool}")
                    reply = json.loads(raw)
                    require(reply.get("id") == msg["id"], f"Mismatched response for {tool}")
                    data = reply.get("result", {}).get("structuredContent") or {}
                    if tool == "octos_optimize_design":
                        fields["prices"] = {p["plan_id"]: p["unit_tco_cny"] for p in data["plans"]}
                    elif tool == "mold_simulate_packing_cooling":
                        fields["cycle_s"] = data["selected_cycle_s"]
                        fields["layout"] = data["selected_layout"]
                    elif tool == "mold_simulate_warpage_fea":
                        fields["comparison"] = data["calculix_comparison"]
                        fields["nodes"] = data["node_count"]
                        fields["warp_mm"] = data["max_warpage_mm"]
                print(json.dumps(dict(tool=tool, **fields)), file=handle, flush=True)
                if reply is not None:
                    sys.stdout.buffer.write(raw)
                    sys.stdout.buffer.flush()
                if tool == "tools/list":
                    Path(os.environ["AUDIT_TRACE"]).with_name("tools.listed").touch()
        child.stdin.close()
        return child.wait()


def load(path):
    return json.loads(path.read_bytes())


def dispatch_click(out):
    # D16 and E16 launch the same file with the same flags. Aim at the
    # observed button on this build. E16a/b must independently confirm the hit.
    controls = load(out / "D16.ui.json")
    button, = [r for r in controls if r["id"] == "btn_ship_dispatch_print"]
    require(button["disabled"], "D16 exposed live dispatch for a draft")
    x, y, w, h = button["bounds"]
    require(x >= 0 and y >= 0 and w > 1 and h > 1, "No visible dispatch control")
    return f"click x={round(x + w / 2)} y={round(y + h / 2)} wait=1"


def launch(folder, out, driver, relax, env, entry, observer):
    code = entry["label"]
    home = folder / "workspace" / code
    for name in ("projects", "out", "refs"):
        (home / name).mkdir(parents=True)
    generate = runpy.run_path(str(BASE / "fixtures.py"))["generate"]
    generate(home / "qa")
    if code in ("D28", "D29"):
        shutil.copyfile(ROOT / "shared/solid-geometry/tests/data/instances.step", home / "qa/repeated items.step")
    if code == "D30":
        (home / "qa/broken.step").write_text("ISO-10303-21;\n")
    old_args = shlex.split(entry["actions"][0]["action"])[2:]
    app = [s.replace("%APP%", str(home)) for s in old_args]
    replay = home / "actions.txt"
    commands = ["await tools.listed"]
    if code == "D18":
        commands.append("!btn_units_cm")
    if code not in ("D01", "D02", "D14", "D19", "D20", "D21", "D22", "D23", "D25", "D26", "D27", "D28", "D30", "E14"):
        commands.append("until engine")
    final = {
        "D04":"fea_analyze_load", "D05":"octos_optimize_design", "D06":"fdm", "D07":"cnc_analyze_toolpath",
        "D08":"sla", "D09":"powder", "D10":"cooling", "D11":"fea_size_wall_anisotropic",
        "D12":"datum_lock_and_offset", "D13":"assembly_verify_deformed_fit", "D15":"issued",
        "D16":"issued", "D24":"datum_lock_and_offset", "D29":"datum_lock_and_offset",
    }.get(code.replace("E","D"))
    if code in ("D13", "E13"):
        commands.append("until assembly_simulate_contact_fit")
    if final:
        commands.append("until " + final)
    commands.append("~900" if final else "~2400")
    if code.startswith("E"):
        commands.append("@" + code + "a")
        # Quick actions now live in the Octos panel. The invalid URDF
        # stays on the Hub, where there is no export action. Re-test
        # the disabled dispatch surface with a real pointer event.
        commands += {
            "E05":["!btn_ai_toggle","~380","!btn_chip_2","until octos_optimize_design"],
            "E13":["!btn_subtab_wall","until fea_size_wall_anisotropic","~450","@E13wall","!btn_subtab_fit",
                   "until assembly_verify_deformed_fit","until assembly_simulate_contact_fit","~480","!btn_fit_try_sweep"],
            "E14":[],
            "E16":[dispatch_click(out)] if code == "E16" else [],
        }[code]
        commands += ["~1400", "@" + code + "b"]
        if code=="E13":
            commands += ["!btn_fit_try_sweep","~3100","@E13resume"]
    else:
        commands.append("@" + code)
    replay.write_text("\n".join(commands) + "\n")
    requests = home / "trace.jsonl"
    isolated = dict(env, SOLIDWORKS_HOME=str(home), SOLID_WORKSPACE=str(home),
                    SOLID_PROJECTS_ROOT=str(home / "projects"), SOLID_CAPTURE_ROOT=str(folder),
                    SOLID_CAPTURE_DIR=str(out), SOLID_CAPTURE_ACTIONS=str(replay),
                    SOLID_NO_NATIVE_DIALOGS="1", AUDIT_MCP=env["SOLID_MCP_CLI"],
                    SOLID_MCP_CLI=str(observer), AUDIT_TRACE=str(requests))
    print("Starting", code, entry["case"], flush=True)
    result = subprocess.run([relax, "run", "--unattended", "solid-capture", "--", *app],
                            cwd=driver, env=isolated)
    log = (folder / "logs/studio.log").read_text(errors="replace")
    (out / (code + ".log")).write_text(log)
    result.check_returncode()
    calls = [json.loads(line) for line in requests.read_text().splitlines()] if requests.exists() else []
    stages = [s.split("] ",1)[1] for s in log.splitlines() if s.startswith(("[studio-ready]", "[studio-failed]"))]
    packages = []
    for path in sorted((home / "out/deliverables").glob("*/*/files/manifest.json")):
        m = load(path)
        receipt = {k: m[k] for k in ("batch_qty", "status", "pending_parts", "total_files",
                                      "inspection_only", "all_validated", "release_gates_passed", "release_gates_total")}
        receipt["failed_gates"] = [g["id"] for g in m["release_gates"] if not g["passed"]]
        receipt["manifest_sha256"] = sha256(path.read_bytes()).hexdigest()
        packages.append(receipt)
    print(code, [c["tool"] for c in calls], stages, packages, flush=True)
    return {"case": entry["case"], "arguments": old_args,
            "replay": commands, "requests":calls, "markers": stages, "packages":packages,
            "screens": screens(commands, out, home)}


def screens(commands, out, home):
    keep = {
        "btn_hub_new_proj", "lbl_hub_status", "lbl_status_left", "lbl_status_right",
        "lbl_review_summary", "lbl_review_pill", "imp_selection", "lbl_section_offset",
        "btn_view_peel", "lbl_alloc_batch", "lbl_canvas_crumb", "btn_opt_plan_0", "btn_opt_plan_1",
        "lbl_adapt_part_name", "lbl_sla_total_layers", "lbl_sla_spec3", "lbl_cool_cycle",
        "lbl_cool_warp", "lbl_wall_constraints", "lbl_wall_orig_note", "lbl_datum_pins_list",
        "lbl_fit_clash_detail", "lbl_fit_contact_detail", "lbl_fit_proposal", "btn_fit_try_sweep",
        "lbl_ship_hdr", "lbl_ship_sub", "lbl_print_status", "lbl_print_detail", "btn_ship_export",
        "btn_ship_dispatch_print",
    }
    frames = {}
    for cmd in commands:
        if not cmd.startswith("@"):
            continue
        key = cmd[1:]
        data = load(out / (key + ".ui.json"))
        png = (out / (key + ".png")).read_bytes()
        require(png.startswith(b"\x89PNG\r\n\x1a\n") and struct.unpack_from(">II", png, 16) == (1440, 900),
                f"Unexpected PNG in {key}")
        fields = {r["id"]: r["name"].replace(str(home), "%APP%") for r in data if r["id"] in keep}
        frame = {"sha256": sha256(png).hexdigest(), "labels": fields}
        if "btn_ship_dispatch_print" in fields:
            button = next(r for r in data if r["id"] == "btn_ship_dispatch_print")
            frame["dispatch_disabled"] = button["disabled"]
            frame["dispatch_bounds"] = button["bounds"]
        frames[key] = frame
    return frames


def verify(code, result):
    requests = result["requests"]
    tools = [r["tool"] for r in requests]
    frames = result["screens"]
    names = [cmd[1:] for cmd in result["replay"] if cmd.startswith("@")]
    marks = result["markers"]
    packages = result["packages"]
    kind = code.replace("E", "D")
    first = frames[names[0]]["labels"]

    def check(ok, msg):
        require(ok, f"{code} {msg}")

    def labels(fields, key, *terms):
        value = fields.get(key, "")
        check(all(t in value for t in terms), f"{key} expected {terms}, saw {value}")

    def request(tool, **expected):
        selected = [r for r in requests if r["tool"] == tool]
        check(selected, f"no request for {tool}")
        for name, value in expected.items():
            for record in selected:
                observed = record.get(name)
                ok = (abs(observed-value) < 1e-6 if isinstance(value,float) and isinstance(observed,(int,float))
                      else observed == value)
                check(ok, f"{tool} {name} expected {value}, saw {observed}")
        return len(selected)

    check(names == list(frames), "missing captures")
    check(tools[:3] == ["initialize", "notifications/initialized", "tools/list"], "handshake missing")
    check(not any(re.search("print|dispatch|queue", t) for t in tools[3:]), "draft reached dispatch")
    rejects = {
        "D01": (), "D02": ("找不到模型","not-found.stl"), "D14": ("partial.urdf", "nowhere.stl"),
        "D19": ("stl-unit", "inch"), "D20": ("part missing_id", "找不到匹配零件"),
        "D21": ("part m03", "匹配多个零件"), "D22": ("batch", "three"), "D23": ("process", "fake"),
        "D25": ("cooling", "bad"), "D26": ("load-kg", "NaN"), "D27": ("sla-layer", "NaN"),
        "D28": ("part part_00", "匹配多个零件"), "D30": ("STEP 解析失败", "broken.step", "第 3 行", "文件意外结束"),
    }
    if kind in rejects:
        check(len(tools) == 3 and not marks and not packages, "unexpected tool request, work or package")
        for frame in frames.values():
            ui = frame["labels"]
            check("btn_hub_new_proj" in ui and "btn_ship_export" not in ui, "not on the Hub")
            if kind != "D01":
                labels(ui, "lbl_hub_status", *rejects[kind], "启动命令已取消")
                check(ui["lbl_hub_status"].count("%APP%") <= 1, "repeated path")
                if kind == "D30":
                    check(all(c.isprintable() for c in ui["lbl_hub_status"]) and len(ui["lbl_hub_status"]) < 120,
                          "raw converter diagnostics in the Hub")
                if kind == "D28":
                    check("解析失败" not in ui["lbl_hub_status"], "selection error blamed on the STEP file")
        return
    qty = {"D03":750, "D05":5000, "D15":750, "D29":550}.get(kind, 200)
    check(request("cad_load_assembly", batch_qty=qty, stl_unit_mm=10.0 if kind=="D18" else 1.0) == 1,
          "unexpected duplicate load")
    check("engine" in marks and tools[4] == "cad_load_assembly", "missing load before analysis")
    labels(first, "lbl_status_right", str(qty), "MCP 65")
    check(bool(packages) == (kind in ("D15","D16")), "unexpected package state")
    if kind == "D03":
        labels(first, "lbl_section_offset", "99.55 mm")
        labels(first, "lbl_review_summary", "750 台")
        check("5 色" not in first["lbl_status_left"], "wrong import colors")
    elif kind == "D04":
        request("fea_analyze_load", load_n=14.715, target_fos=2.5)
        labels(first,"btn_view_peel","75%")
        labels(first,"lbl_review_pill","未达标")
        labels(first,"lbl_status_left","1.50 kg", "挠度超限","1.206/1.00 mm")
    elif kind == "D05":
        check(request("octos_optimize_design", batch_qty=5000, scale_batch=5000) == len(frames),
              "optimizer not replayed once per action")
        for item in frames.values():
            ui = item["labels"]
            for key in ("lbl_status_left","lbl_status_right","lbl_alloc_batch","lbl_review_summary"):
                labels(ui, key, "5000")
        prices = [r["prices"]["plan_a_cost_min"] for r in requests if r["tool"] == "octos_optimize_design"]
        check(all(abs(p - 45.44) < 1e-6 for p in prices), "unexpected low-tooling price")
        if code == "E05":
            labels(frames["E05b"]["labels"], "btn_opt_plan_0", f"¥{prices[-1]:.2f}")
    elif kind == "D06":
        labels(first,"lbl_adapt_part_name","m03_part_03")
        labels(first,"lbl_review_pill","FDM")
        labels(first,"lbl_status_left","60 层")
    elif kind == "D07":
        request("cnc_analyze_toolpath", part_id="m03_part_02")
        labels(first,"lbl_review_pill","三轴 CNC")
        labels(first,"lbl_adapt_part_name","m03_part_02")
    elif kind == "D08":
        labels(first,"lbl_sla_total_layers","377/784")
        labels(first,"lbl_review_pill","光敏 SLA")
        labels(first,"lbl_status_left","MSLA","405nm")
        labels(first,"lbl_review_summary","m03_part_01","784 层","4 个未通气截面","调整朝向或排液")
    elif kind == "D09":
        labels(first,"lbl_review_summary","粉箱 1/1","PA12-GF")
    elif kind == "D10":
        for tool in ("mold_simulate_packing_cooling","mold_simulate_warpage_fea","mold_verify_undercut_ejector"):
            request(tool, material_id="pa66_gf30", cooling_layout="straight")
        cooling, = (r for r in requests if r["tool"] == "mold_simulate_packing_cooling")
        warp, = (r for r in requests if r["tool"] == "mold_simulate_warpage_fea")
        proof = warp["comparison"]
        check(cooling["layout"] == "straight" and abs(cooling["cycle_s"] - 124.46) < 1e-6,
              "unexpected drilled cycle for Zytel 70G30")
        check(proof["scope"] == "same_discretization_nodal_displacements"
              and proof["nodes_checked"] == warp["nodes"] == 1275
              and 0 <= proof["max_vector_error_mm"] <= min(1e-6, proof["comparison_limit_mm"]),
              "CalculiX comparison missing or outside tolerance")
        check(abs(warp["warp_mm"] - 0.138456) < 1e-5, "unexpected warpage")
        labels(first,"lbl_review_summary","PA66+GF30",f"{cooling['cycle_s']:.1f}s", f"{warp['warp_mm']:.3f}mm")
        labels(first,"lbl_cool_warp",f"{warp['nodes']} 节点","CalculiX 已复核")
    elif kind == "D11":
        request("fea_size_wall_anisotropic", load_n=196.2, target_fos=2.5)
        labels(first,"lbl_wall_constraints","20 kg")
        labels(first,"lbl_status_left","1/5","196.20 N")
        labels(first,"lbl_review_summary","CNC","0.296 mm","2.61×")
    elif kind in ("D12","D24"):
        request("datum_lock_and_offset")
        labels(first,"lbl_adapt_part_name","m03_part_02" if kind == "D24" else "m03_part_01")
        labels(first,"lbl_datum_pins_list","datum_label" if kind == "D24" else "Bore_22_H7")
    elif kind == "D29":
        request("datum_lock_and_offset", batch_qty=550)
        labels(first,"lbl_adapt_part_name","part_003")
        labels(first,"lbl_datum_pins_list","CheckFace")
    elif kind == "D13":
        for tool in ("assembly_simulate_contact_fit", "assembly_verify_deformed_fit"):
            check(request(tool) == (2 if code=="E13" else 1), "unexpected number of fit analyses")
        labels(first,"lbl_fit_contact_detail","起点已穿透","阻挡")
        labels(first,"lbl_review_summary","-10.000","-9.896 mm","0.0%")
        labels(first,"lbl_status_left","未修改模型")
        if code=="E13":
            request("fea_size_wall_anisotropic",load_n=9.81)
            labels(frames["E13wall"]["labels"],"lbl_status_left","9.81 N")
            labels(frames["E13b"]["labels"],"lbl_status_left","起点检出穿透","-9.896 mm")
            labels(frames["E13b"]["labels"],"btn_fit_try_sweep","继续回放")
            labels(frames["E13resume"]["labels"],"btn_fit_try_sweep","回放拆装")
    elif kind in ("D15","D16"):
        request("export_process_deliverables",batch_qty=qty)
        check(len(packages)==1, "package count")
        m = packages[0]
        missing = ["G2","G5"] if kind=="D15" else ["G5"]
        check(m["batch_qty"]==qty and m["pending_parts"]==int(kind=="D15") and m["status"]=="draft" and
              m["all_validated"] is False and m["release_gates_total"]==8 and
              m["release_gates_passed"]==8-len(missing) and m["failed_gates"]==missing, "draft gates")
        for frame in frames.values():
            labels(frame["labels"],"lbl_print_status","未下发")
            labels(frame["labels"],"lbl_ship_sub","草稿",*missing)
            check(frame["dispatch_disabled"], "draft dispatch enabled")
            if code=="E16":
                replay = result["replay"]
                hit = replay[replay.index("@E16a") + 1]
                point = re.fullmatch(r"click x=(\d+) y=(\d+) wait=1", hit)
                check(point and "@E16b" in replay[replay.index(hit) + 1:], "missing pointer event")
                px, py = map(int, point.groups())
                x,y,w,h = frame["dispatch_bounds"]
                check(x < px < x+w and y < py < y+h and abs(px-x-w/2) <= .5 and abs(py-y-h/2) <= .5,
                      "click outside disabled dispatch center")
    elif kind in ("D17","D18"):
        labels(first,"imp_selection","3.00 × 2.00 × 1.00 mm" if kind=="D17" else "30.00 × 20.00 × 10.00 mm")
    else:
        raise ValueError("unknown launch " + kind)


def prepare_driver(folder, target):
    sys.path.insert(0, str(ROOT / "tools"))
    jit = runpy.run_path(str(ROOT / "tools/solid-jit.py"))
    options = SimpleNamespace(test=None, walkthrough=None, strict=True, cache=Path.home() / ".cache/solid-studio-jit/archives",
                             workspace=None, check=False, capture=target, headless=True, no_ccx=False, metal=False,
                             robot=None, studio=[], no_step=False, offline=True, occt_libs=os.getenv("SOLID_OCCT_LIBS"))
    relax, env, _, core = jit["prepare"](folder, options)
    driver = folder / "capture"
    (driver / "src").mkdir(parents=True)
    (driver / "Cargo.toml").write_text(
        '[package]\nname="solid-capture"\nversion="0.1.0"\nedition="2021"\n'
        '[dependencies]\nmakepad-remote={path="../mp/libs/remote"}\nserde_json="1.0"\n')
    shutil.copyfile(core / "Cargo.lock", driver / "Cargo.lock")
    shutil.copyfile(folder / "inputs/tools/headless.rs", driver / "src/main.rs")
    return jit, relax, env, driver


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--only", nargs="+", default=[])
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    target = args.out.resolve()
    target.mkdir(parents=True, exist_ok=False)
    folder = Path(tempfile.mkdtemp(prefix="solid-startup-")).resolve()
    print("Startup overlay", folder, flush=True)
    try:
        (target / "audit.sha256").write_text(sha256(Path(__file__).read_bytes()).hexdigest())
        jit, relax, env, driver = prepare_driver(folder, target)
        observer = folder / "bin/observe-mcp"
        jit["executable"](observer, "exec " + shlex.join([sys.executable, "-B", str(Path(__file__).resolve()), "--trace"]))
        entries = load(BASE / "startup.json")["D"]["launches"]
        for label, case, flags in [
                ("D17", "Explicit millimetres on the 3 mm body", "--stl-unit mm"),
                ("D18", "Choose centimetres for an ambiguous STL", ""),
                ("D19", "Reject an invalid scale", "--stl-unit yards --stage ship --export-units")]:
            entries.append({"label": label, "case": case, "actions": [
                {"action": f"start {label} --load %APP%/qa/small.stl {flags}"}]})
        for label, case, flags in [
           ("D20","Unknown component","--part missing_id --stage adapt --process cnc --subtab datum --pin Bore_22_H7"),
           ("D21","Ambiguous hint","--part m03 --stage adapt --process fdm --subtab datum --pin Ambiguous"),
           ("D22","Invalid quantity","--batch three --stage allocate --optimize"),
           ("D23","Unknown route","--stage adapt --part 02 --process fake --submode 5axis"),
           ("D24","Place the note on the requested member","--stage adapt --process sls --part 02 --subtab datum --pin datum_label"),
           ("D25","Unknown cooling","--stage adapt --process mold --submode cooling --cooling bad"),
           ("D26","NaN load","--stage adapt --process cnc --subtab wall --load-kg NaN"),
           ("D27","Non-finite SLA layer","--stage adapt --process sla --submode msla --sla-layer NaN"),
        ]:
            entries.append({"label": label, "case": case, "actions": [
                {"action": f"start {label} --load %APP%/qa/m03.stl {flags}"}]})
        for label, case, source, flags in [
            ("D28", "Ambiguous member after STEP conversion", "repeated items.step",
             "--part part_00 --pin Wrong --stage ship --batch 550 --commit-all --export-units --dispatch-print"),
            ("D29", "Exact STEP member with a repeated display name", "repeated items.step",
             "--part part_003 --pin CheckFace --stage adapt --process sls --subtab datum --batch 550"),
            ("D30", "A truncated STEP file with an export request", "broken.step",
             "--stage ship --commit-all --export-units"),
        ]:
            entries.append({"label": label, "case": case, "actions": [
                {"action": f"start {label} --load '%APP%/qa/{source}' {flags}"}]})
        entries.extend(load(BASE / "startup.json")["E"]["launches"])
        if "E16" in args.only and "D16" not in args.only:
            args.only.append("D16")
        captures = {}
        for entry in entries:
            code = entry["label"]
            if args.only and code not in args.only:
                continue
            captures[code] = launch(folder, target, driver, relax, env, entry, observer)
            (target / "startup.json").write_text(json.dumps(captures, ensure_ascii=False, indent=2)+"\n")
        require(captures, "No matching cases")
        for code, record in captures.items():
            verify(code, record)
        print("Verified", len(captures), "launches and", sum(len(r["screens"]) for r in captures.values()), "screens")
    finally:
        if not args.keep:
            shutil.rmtree(folder)


if __name__ == "__main__":
    if sys.argv[1:] == ["--trace"]:
        sys.exit(trace())
    main()
