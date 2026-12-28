"""Live Studio checks. A screenshot alone never satisfies a file assertion."""
from collections import Counter
from hashlib import sha256
from datetime import datetime, timezone
import csv
import math
import subprocess
import json
import xml.etree.ElementTree as ET
import runpy
from pathlib import Path
import struct
import zipfile


def expect(condition, message):
    if not condition:
        raise RuntimeError(f"Desktop walkthrough failed. {message}")


def one(paths, description):
    found = list(paths)
    expect(len(found) == 1, f"Expected one {description}, found {len(found)}")
    return found[0]


def inputs(root, qa):
    make = runpy.run_path(str(root / "docs/review/studio-v3/fixtures.py"))
    make["generate"](qa)
    from verify_milling import bore_inputs
    bore_inputs(qa,make)
    (qa/"guide.urdf").write_bytes((root/"tools/fixtures/guide.urdf").read_bytes())
    from verify_controls import intake_models
    intake_models(qa, make)
    (qa / "bearing.stl").write_bytes((qa / "m03.stl").read_bytes())
    write = make["write_mesh"]
    write(qa/"coupling.stl", make["bore"](52,44,11,16))
    group = qa/"assemblylot"
    group.mkdir()
    write(group/"tray.stl", make["box"](0,0,0,1,2,1))
    write(group/"cap.STL", make["box"](2,0,0,2,2,1))
    (group/"private.txt").write_text("excluded")
    write(qa / "stages.stl", make["box"](0,0,0,42,25,6))
    write(qa / "beam.stl", make["box"](0,0,0,80,14,4))
    write(qa / "hole22.stl", make["bore"](d=12))
    (qa / "crosscut.stl").write_bytes((qa / "hole22.stl").read_bytes())
    (qa / "camera.stl").write_bytes((qa / "hole22.stl").read_bytes())
    write(qa / "oversize-pair.stl", make["box"](0, 0, 0, 200, 12, 4), make["box"](225, 0, 0, 270, 12, 4))
    write(qa / "oversized.stl", make["box"](0, 0, 0, 300, 25, 8))
    write(qa / "close.stl",make["box"](0,0,0,47,26,8))
    write(qa / "explore.stl", make["box"](0,0,0,80,14,4), make["box"](110,0,0,6,6,3))
    write(qa / "prompts.stl",make["box"](0,0,0,58,32,12))
    write(qa / "rows.stl", *(make["box"]((i%5)*48,(i//5)*36,0,40-i,22,5) for i in range(10)))
    write(qa / "lot.stl",*(make["box"](i*36,0,0,30,18,4) for i in range(8)))
    write(qa / "vat.stl", make["box"](0, 0, 0, 58, 32, 12))
    from contextlib import redirect_stdout
    import io
    solids = runpy.run_path(str(root / "docs/review/studio-v3/electronics.py"))
    shape = lambda x, y, z, size: solids["orthogonal_solid"](
        [(x,y,z,x+size[0],y+size[1],z+size[2])], [])
    write(qa / "linked.stl", make["box"](0, 0, 0, 24, 24, 2.8))
    with redirect_stdout(io.StringIO()):
        solids["write_step"](qa / "e04.step", solids["enclosure"]())
        solids["write_step"](qa / "mixed.step", [shape(66*i,0,0,dims) for i,dims in enumerate(
            [(48,25,6),(28,22,2.8),(35,24,8),(32,20,6),(28,20,10),(6,6,3)])])
        solids["write_step"](qa / "different.step", [shape(0, 0, 0, (24,24,3))])
        solids["write_step"](qa / "pair.step", [shape(100, 0, 0, (27,20,5)), shape(0, 0, 0, (24,24,2.8))])
    write(qa / "housing.stl", make["box"](0, 0, 0, 58, 32, 12))
    xy = [(0, 0), (50, 0), (50, 15), (20, 15), (20, 40), (0, 40)]
    base = [(*point, 0) for point in xy]
    top = [(*point, 8) for point in xy]
    angle = []
    for i, j, k in [(0, 1, 2), (0, 2, 3), (0, 3, 5), (3, 4, 5)]:
        angle.extend([(top[i], top[j], top[k]), (base[i], base[k], base[j])])
    for i in range(6):
        j = (i + 1) % 6
        angle += make["quad"](base[i], base[j], top[j], top[i])
    write(qa / "angle.stl", angle)
    shell = make["box"](0, 0, 0, 32, 24, 18)
    void = [tuple(reversed(t)) for t in make["box"](5, 5, 5, 22, 14, 8)]
    write(qa / "sealed.stl", shell + void)
    write(qa / "gated.stl", make["box"](0, 0, 0, 58, 32, 12))
    (qa/"gatechat.stl").write_bytes((qa/"gated.stl").read_bytes())
    write(qa / "stack.stl", make["box"](0, 0, 0, 40, 21, 12), make["box"](40.1, 0, 0, 30, 21, 12))
    write(qa / "chain/part.stl", make["box"](0, 0, 0, 30, 10, 7))
    doc = ['<robot name="arm">']
    parent = None
    for link in ("base", "upper", "elbow", "tip"):
        doc.append(f'<link name="{link}"><visual><geometry><mesh filename="part.stl" '
                   'scale=".001 .001 .001"/></geometry></visual></link>')
        if parent:
            doc.append(f'<joint type="fixed" name="{link}_j"><parent link="{parent}"/>'
                       f'<child link="{link}"/><origin xyz=".0301 0 0"/></joint>')
        parent = link
    (qa / "chain/semantic.urdf").write_text("".join(doc) + "</robot>")


def validate_project(workspace):
    def read(name):
        package = workspace / "projects" / (name + ".solidproj")
        doc = json.loads((package / "project.json").read_text())
        expect(doc["source_archive"]["portable"], "Assembly is missing its mesh archive")
        one(package.glob("01_brief/*/part.stl"), "archived part")
        return doc

    original, copy = read("semantic"), read("CncBranch")
    expect(original["project_id"] != copy["project_id"], "Save As reused the project ID")
    before = original["workspace_revision"]
    after = copy["workspace_revision"]
    expect(before["selected_part"] == "tip", "Zoomed member was lost on save")
    pins = before["engineering"]["pins"]
    expect(pins == after["engineering"]["pins"], "Saved regions changed on reopen or Save As")
    counts = Counter(pin["region"]["kind"] for pin in pins)
    expect(counts == {"Interface": 6, "Note": 1, "Avoid": 1, "Grow": 1, "Preserve": 1},
           f"Missing frozen faces or edited regions ({dict(counts)})")
    expect(not any(p["applied"] for p in pins), "The forbidden offset was applied")
    assignments = after["engineering"]["part_states"]
    expect(len(assignments) == 4 and all(row[1] == "Cnc" for row in assignments),
           f"Process constraints were ignored ({assignments})")
    datum = one((workspace / "projects/CncBranch.solidproj/04_ship").glob("*/files/07_assembly/datum_measurements.json"),
                "delivered constraint audit")
    audit = json.loads(datum.read_text())
    kept = [(key,m["zone"]) for key,row in audit["records"].items() for m in row["measurements"] if "zone" in m]
    expect(audit["passed"] and len(kept) == 9 and all(r["artifact"].endswith(".step") for r in audit["records"].values()),
           "Missing independent reinspection of frozen faces on the CNC files")
    for pin in pins:
        z = pin["region"]
        if z["kind"] != "Note":
            found = one((r for key,r in kept if key == pin["part_id"] and r["kind"] == z["kind"] and
                         abs(r["radius_mm"]-z["radius_mm"]) < 0.001 and math.dist(r["anchor_mm"],z["xyz"]) < 0.001),
                        f"issued region #{pin['pin_num']}")
            if z["kind"] == "Interface":
                expect(abs(found["covered_fraction"]-1) < 1e-4, "Contact patch lost area in the issued STEP")
    return {"selected": before["selected_part"], "regions": dict(counts), "assignments": assignments,
            "zones_verified_in_step": len(kept)}


def validate_job(workspace, output):
    from verify_controls import virtual_print
    delivery = workspace / "out/deliverables"
    archive = one(delivery.glob("*/verified-*/studio-*.zip"), "verified ZIP")
    root = archive.parent / "files"
    data = json.loads((root / "manifest.json").read_text())
    expect(data["all_validated"] and data["pending_parts"] == 0, "No verified release")
    expect(data["part_processes"] == {"hole22": "fdm"}, "Export and assigned component disagree")
    gates = data["release_gates"]
    expect([g["id"] for g in gates] == [f"G{i}" for i in range(1, 9)]
           and all(g["passed"] for g in gates), "Invalid release checks")
    rows = data["files"]
    with zipfile.ZipFile(archive) as export:
        names = [e["relative_path"] for e in rows] + ["manifest.json"]
        expect(sorted(export.namelist()) == sorted(names), "ZIP inventory mismatch")
        expect(export.read("manifest.json") == (root / "manifest.json").read_bytes(), "ZIP manifest mismatch")
        for entry in rows:
            name = entry["relative_path"]
            body = export.read(name)
            expect(entry["validated"] and body == (root / name).read_bytes()
                   and len(body) == entry["size_bytes"] and sha256(body).hexdigest() == entry["sha256"],
                   f"Invalid delivery entry {name}")
    drawing = one((workspace / "out/drawings").glob("*/fdm-*.pdf"), "selected A3 drawing")
    a3 = drawing.read_bytes()
    guide = one(root.glob("07_assembly/*guide*.pdf"), "A4 guide").read_bytes()
    expect(b"(hole22)" in a3 and b"22.20 BORE" in a3 and b"N=200" in a3 and b"H7" not in a3,
           "The selected drawing missed the compensated bore or quantity")
    expect(b"4x detail" in guide and b"Diameter 22.200 mm" in guide and b"hole22" in guide,
           "The assembly guide lost the compensated feature")
    expect(b"fdm_inner_hole_compensation" not in guide, "Guide proposes a second bore allowance")
    code = guide.split(b"Mesh ", 1)[-1][:12]
    expect(len(code) == 12 and code in a3, "A3 and A4 sheets refer to different meshes")
    gcode = one(root.glob("02_fdm/*.gcode"), "FDM job")
    with zipfile.ZipFile(one(root.glob("02_fdm/*.gcode.3mf"), "Fab archive")) as plate:
        program = gcode.read_bytes()
        expect(plate.read("Metadata/plate_1.gcode") == program, "Plate and G-code differ")
        profile = json.loads(plate.read("Metadata/project_settings.config"))
        expect(profile["printer_model"] == "Bambu Lab X1 Carbon"
               and profile["nozzle_temperature_range_low"] == "245"
               and profile["nozzle_temperature_range_high"] == "245",
               "PETG-CF temperature and plate profile disagree")
        speeds = [float(field[1:]) for line in program.splitlines() if line.startswith(b"M204 ")
                  for field in line.split(b";")[0].split()[1:] if field[:1] in b"PSRT"]
        expect(speeds and 0 < min(speeds) <= max(speeds) <= 1500, "Acceleration exceeds the Fab profile")
    sbd = one(root.glob("02_fdm/*.sbd"), "beads stream").read_bytes()
    magic, version, layers, moves = struct.unpack_from("<4sIII", sbd)
    expect((magic, version) == (b"SBD1", 1) and len(sbd) == 48 + 40 * moves, "Invalid SBD1")
    expect(layers == program.count(b"; CHANGE_LAYER"), "Layer counters differ")
    proof = data["inputs"]["settings"]["fdm_previews"]["hole22"]
    expect(proof == {"sha256": sha256(sbd).hexdigest(), "layers": layers, "moves": moves},
           "No matching preview was carried into the approval")
    preview = list((workspace / "out/v2_cache/beads").glob("*/*.beads"))
    expect(any(path.read_bytes() == sbd for path in preview), "Export disagrees with the displayed preview")
    jobs = json.loads((workspace / "out/print_bay/jobs.json").read_text())
    job = one(jobs, "virtual job")
    expect(job["status"] == "queued" and job["effective_mode"] == "virtual_queue"
           and job["printer_profile"] == "bambu_x1c" and Path(job["file_path"]) == gcode,
           "Wrong printer, queue state or G-code")
    expect(job["layer_count"] == layers and job["file_size_bytes"] == len(program)
           and job["file_sha256"] == sha256(program).hexdigest(), "Queue receipt changed the payload")
    return {"gates": len(gates), "files": len(rows), "layers": layers, "moves": moves,
            "playback": virtual_print(output, job), "max_acceleration_mm_s2": max(speeds),
            "minutes": job["estimated_duration_min"], "grams": job["estimated_material_g"],
            "model": data["part_processes"], "job": job["status"], "mode": job["effective_mode"],
            "sheet_mesh": code.decode(), "bore_mm": 22.2}


def validate_draft(workspace):
    manifest = one((workspace / "out/deliverables").glob("*/draft-*/files/manifest.json"), "draft")
    data = json.loads(manifest.read_text())
    checks = {g["id"]: g for g in data["release_gates"]}
    expect(not data["all_validated"] and data["status"] == "draft", "Clashing pair was released")
    expect(not checks["G4"]["passed"] and checks["G4"]["clashes"] > 0
           and not checks["G4"]["motion_clear"], "The initial pose passed the motion gate")
    expect(not list(manifest.parent.parent.glob("*.zip")), "A draft ZIP was issued")
    return {"status": data["status"], "clashes": checks["G4"]["clashes"],
            "failed": [key for key, gate in checks.items() if not gate["passed"]]}


def validate_trade(workspace):
    doc = json.loads((workspace / "projects/m03.solidproj/project.json").read_text())
    eng = doc["workspace_revision"]["engineering"]
    kinds = {row[0]: row[1] for row in eng["part_states"]}
    expect(Counter(kinds.values()) == {"Cnc": 1, "Fdm": 2}, f"Wrong stiffness allocation {kinds}")
    expect(kinds.get("m03_part_03") == "Cnc", "Stiffening was applied to another member")
    return {"processes": kinds}


def validate_fit(workspace):
    doc = json.loads((workspace / "projects/stack.solidproj/project.json").read_text())
    eng = doc["workspace_revision"]["engineering"]
    plan = eng["process_plans"]["stack_part_02"]["allowance"]
    expect(len(plan["rules"]) == 1 and plan["process"] == "fdm", "Missing measured end allowance")
    rule = plan["rules"][0]
    expect(rule["axis"] == 0 and abs(rule["before_mm"] - 40.1) < 0.0001
           and abs(rule["after_mm"] - 40.22) < 0.0001, "Wrong end geometry")
    expect(plan["input_sha256"] != plan["output_sha256"], "Unchanged allowance surface")
    expect(any(r[0] == "stack_part_02" and r[2] == "Pending" for r in eng["part_states"]),
           "Correction incorrectly approved the part")
    return {"before_mm": rule["before_mm"], "after_mm": rule["after_mm"],
            "output_sha256": plan["output_sha256"]}


def validate_mold(workspace):
    path = one((workspace / "out/deliverables").glob("*/draft-*/files/03_mold/gated_fill.json"), "gate study")
    root = path.parent.parent
    data = json.loads((root / "manifest.json").read_text())
    fill = json.loads(path.read_text())
    thermal = json.loads((path.parent / "gated_thermal.json").read_text())
    gates = {g["id"]: g for g in data["release_gates"]}
    expect(data["status"] == "draft" and not gates["G5"]["passed"] and "gated" in gates["G5"]["mold_review"],
           "The sink warning did not prevent release")
    expect(not list(root.parent.glob("*.zip")) and data["part_processes"] == {"gated": "mold"},
           "The draft contained a release ZIP or the wrong process")
    expect(fill["batch_qty"] == 200 and fill["layout"]["selected"] == 1, "Wrong batch or gate layout")
    feed = fill["mold_inputs"]["feed"]
    point = feed["gates"][0]["point_mm"]
    expect(6.5 < point[0] < 9 and 17.5 < point[1] < 20 and abs(point[2] - 12) < 0.01,
           f"The drag did not land on the intended surface ({point})")
    expect(feed["gates"] == fill["layout"]["gates"][1]
           and fill["mold_inputs"] == thermal["mold_inputs"], "Gate edits did not reach thermal analysis")
    expect(len(fill["solutions"]) == 4 and not fill["verified_volume_solve"], "Invalid comparison method")
    for i, result in enumerate(fill["solutions"]):
        expect(len(result["scalars"]) == len(fill["vertices_mm"]) and result["metrics"]["candidate"] == i,
               f"G{i} is missing computed scalar values")
    metrics = fill["solutions"][1]["metrics"]
    packing = thermal["packing"]
    cycle = packing["straight"]
    warp = thermal["warpage"]
    expect(packing["sink_layout"] == warp["cooling_layout"] == "straight"
           and not packing["sink_mark_pass"] and packing["max_sink_mark_mm"] > 0.08
           and not thermal["passed"], "Wrong cooling decision")
    expect(packing["fill_time_s"] == metrics["arrival_max_s"] and cycle["total_cycle_s"] == metrics["cycle_s"]
           and cycle["thermal"] == warp["thermal"]
           and cycle["thermal"]["start"]["mold_inputs"] == thermal["mold_inputs"],
           "The filling, cooling and structural loads differ")
    expect(cycle["thermal"]["relative_energy_error"] <= 1e-7 and warp["pcg_residual"] <= 1e-5,
           "The thermal or structural result did not converge")
    quote = data["inputs"]["settings"]["quotes"]["gated"]["mold"]
    expect(quote == [metrics["piece_cny"], fill["tooling_cny"]]
           and abs(sum([quote[0], quote[1] / 200]) - fill["amortized_unit_cny"]) <= 0.005,
           "The member quote did not use the selected runner and cycle")
    from verify_mold import front_review, check_pc345k_fill
    comparing = [{key:run["metrics"][key] for key in
                  ("candidate","arrival_max_s","piece_cny","cycle_s")} for run in fill["solutions"]]
    expect([m["candidate"] for m in comparing] == [0,1,2,3] and
           len({round(m["piece_cny"],2) for m in comparing}) > 1 and
           all(m["piece_cny"] > 0 and m["cycle_s"] >= m["arrival_max_s"] > 0 for m in comparing),
           "Gate cost comparison is missing or invariant")
    return {"layouts":comparing, "pc345k":check_pc345k_fill(fill), "fronts":front_review(fill), "gate_1_mm": point, "fill_s": metrics["arrival_max_s"], "layout": "straight",
            "cycle_s": metrics["cycle_s"], "unit_cny": fill["amortized_unit_cny"],
            "solver": warp["solver_backend"], "warp_mm": warp["max_warpage_mm"],
            "sink_mm": packing["max_sink_mark_mm"], "status": data["status"]}


def validate_powder(workspace):
    path = one((workspace / "out/deliverables").glob("*/*/files/06_sls_mjf/sls_powder_escape_checklist.md"),
               "powder checklist")
    root = path.parent.parent
    data = json.loads((root / "manifest.json").read_text())
    prices = {"air_part_01": ("PA12", 21.62), "air_part_02": ("PA12-GF", 25.10)}
    expect(data["part_processes"] == {key: "sls_mjf" for key in prices}, "Wrong powder assignments")
    with (root / "01_bom/procurement_bom.csv").open(encoding="utf-8-sig") as file:
        rows = list(csv.DictReader(file))
    expect(len(rows) == 2 and all(r["indivisible_lock"] == "false" and r["batch_qty"] == "200"
                                  and r["process"] == "sls_mjf" for r in rows)
           and {r["part_ids"]: (r["material"], float(r["current_unit_cny"])) for r in rows} == prices,
           f"Mixed grades were grouped or priced incorrectly ({rows})")
    trays = {}
    ns = {"": "http://schemas.microsoft.com/3dmanufacturing/core/2015/02"}
    for filename in sorted(path.parent.glob("*.3mf")):
        with zipfile.ZipFile(filename) as plate:
            record = json.loads(plate.read("Metadata/print_profile.json"))
            model = ET.fromstring(plate.read("3D/3dmodel.model"))
        expect(model.get("unit") == "millimeter" and record["bed_mm"] == [350] * 3
               and record["min_spacing_mm"] == record["margin_mm"] == 5
               and record["process"] == "sls_mjf", "Powder chamber or units changed")
        part = one(record["placements"], "member per powder grade")
        name = part["part_id"]
        expect(name in prices and name not in trays, f"Unexpected placement {name}")
        body = one(model.findall("resources/object", ns), "object")
        item = one(model.findall("build/item", ns), "build placement")
        palette = one(model.findall("resources/basematerials", ns), "material group")
        material = one(palette.findall("base", ns), "material")
        expect(name == body.get("name") and item.get("objectid") == body.get("id")
               and body.get("pid") == palette.get("id") and body.get("pindex") == "0"
               and material.get("name") == record["material"] == part["material"] == prices[name][0],
               f"Material links differ for {name}")
        matrix = [float(x) for x in item.get("transform").split()]
        expect(matrix[:9] == [1, 0, 0, 0, 1, 0, 0, 0, 1] and matrix[9:] == part["translation_mm"],
               f"Unexpected transform for {name}")
        vertices = [[float(v.get(k)) for k in "xyz"] for v in body.findall("mesh/vertices/vertex", ns)]
        tris = body.findall("mesh/triangles/triangle", ns)
        digest = sha256()
        for tri in tris:
            for index in ("v1", "v2", "v3"):
                digest.update(struct.pack("<3f", *vertices[int(tri.get(index))]))
        expect(len(tris) == 12 and digest.hexdigest() == part["source_mesh_sha256"],
               f"Wrong geometry in {filename.name}")
        world = [[v[i] + matrix[9+i] for i in range(3)] for v in vertices]
        expect(list(map(min, zip(*world))) == part["bounds_min_mm"] == [5, 5, 5]
               and list(map(max, zip(*world))) == part["bounds_max_mm"] == [63, 37, 17]
               and part["volume_mm3"] == 22272 and part["spacing_checked"], "Incorrect placement")
        escape = part["powder_escape"]
        expect(escape["minimum_channel_mm"] == 3 and escape["status"] == "clear" and escape["trapped_mm3"] == 0,
               f"Unexpected powder escape result for {name}")
        trays[name] = {"tray": record["tray"], "grade": part["material"], "shift_mm": matrix[9:],
                       "unit_cny": prices[name][1]}
    expect(trays.keys() == prices.keys() and {p["tray"] for p in trays.values()} == {1, 2},
           "Missing or repeated powder tray")
    return {"trays": trays, "status": data["status"]}


def validate_sealed(workspace, output):
    from verify_controls import controls
    for frame in (59, 60):
        buttons = controls(output, frame)
        expect(not buttons["btn_proc_sls"]["disabled"]
               and buttons["btn_sls_commit"]["disabled"] and buttons["btn_review_cta"]["disabled"],
               "A trapped powder build must remain inspectable but cannot be confirmed")
    saved = json.loads((workspace / "projects/sealed.solidproj/project.json").read_text())["workspace_revision"]
    states = saved["engineering"]["part_states"]
    expect(saved["process"] == "Sls" and saved["stage"] == "Adapt"
           and states == [["sealed", "Fdm", "Pending"]], "A sealed void accepted the powder assignment")
    return {"preview": saved["process"], "part_states": states}


def validate_presets(workspace):
    path = one((workspace / "out/deliverables").glob("*/verified-*/files/02_fdm/plain.gcode.3mf"), "fine plate")
    root = path.parent.parent
    manifest = json.loads((root / "manifest.json").read_text())
    data = manifest["inputs"]["settings"]
    with zipfile.ZipFile(path) as archive:
        settings = json.loads(archive.read("Metadata/project_settings.config"))
        bed = json.loads(archive.read("Metadata/plate_1.json"))
        code = archive.read("Metadata/plate_1.gcode")
        meta = ET.fromstring(archive.read("3D/3dmodel.model"))
    date = meta.find("{*}metadata[@name='CreationDate']").text
    created = datetime.fromtimestamp(path.stat().st_mtime, timezone.utc)
    expect(abs((created.date() - datetime.fromisoformat(date).date()).days) <= 1, "Wrong package date")
    wanted = {"layer_height": "0.16", "initial_layer_print_height": "0.16", "filament_type": "PLA+",
              "wall_loops": "3", "enable_support": "1", "sparse_infill_density": "20%",
              "sparse_infill_pattern": "gyroid", "nozzle_diameter": ["0.60"], "filament_cost": ["88"],
              "filament_settings_id": ["PLA+"], "printer_variant": "0.60", "printer_model": "Bambu Lab X1 Carbon"}
    for k, value in wanted.items():
        expect(settings[k] == value, f"Expected {k}={value} on the fine plate, got {settings[k]}")
    expect(bed["bbox_all"] == [99, 112, 157, 144] and bed["nozzle_diameter"] == 0.6,
           "The build moved or scaled the selected member")
    expect(code == (path.parent / "plain.gcode").read_bytes() and code.count(b"; CHANGE_LAYER") == 75,
           "Wrong fine-layer count")
    raw = (path.parent / "plain.sbd").read_bytes()
    magic, version, layers, moves, pitch, nozzle = struct.unpack_from("<4sIIIff", raw)
    expect((magic, version, layers) == (b"SBD1", 1, 75) and abs(pitch - 0.16) < 1e-6
           and abs(nozzle - 0.6) < 1e-6 and len(raw) == 48 + moves * 40, "Preview dimensions changed")
    expect(any(f.read_bytes() == raw for f in (workspace / "out/v2_cache/presets").glob("*/*.beads")),
           "No alternative generated this toolpath")
    proof = data["print_proofs"]["plain"]
    expect(proof["sha256"] == sha256(raw).hexdigest() and proof["layers"] == layers
           and proof["moves"] == moves and proof["process"] == "Fdm", "Stored approval differs")
    usage = proof["usage"]
    expect(abs(usage["material_cny"] - usage["filament_g"] * 0.088) < 0.0051, "Wrong material cost")
    base = round(max(3.5, usage["material_cny"] + usage["minutes"] * 0.24), 2)
    with (root / "01_bom/procurement_bom.csv").open(encoding="utf-8-sig") as file:
        row = one(csv.DictReader(file), "fine profile quote")
    expect(data["quotes"]["plain"]["fdm"] == [base, 0] and row["material"] == "PLA+"
           and row["batch_qty"] == "200" and abs(float(row["current_unit_cny"]) - base * 0.94) < 0.0051,
           f"Fine profile BOM price does not use the measured slice ({row})")
    return {"settings": wanted, "layers": layers, "moves": moves, "usage": usage,
            "unit_cny": float(row["current_unit_cny"]), "sha256": proof["sha256"]}


def validate_oversize(workspace, output):
    import verify_controls as live
    for frame, route in [(69,"FDM"), ("69a-lock-sla-study","SLA"), (70,"FDM"),
                         (71,"SLA"), ("71a-lock-fdm-study","FDM"), (72,"SLA")]:
        screen = live.browsable(output, frame)
        controls = live.controls(output, frame)
        expect(controls["btn_review_cta"]["disabled"] and "组内" in screen["lbl_process_unavailable"]
               and screen["lbl_review_pill"] == "仅预览" and route in screen["lbl_review_summary"]
               and "定型" in screen["btn_review_cta"],
               f"Locked group lost its preview or enabled a blocked assignment in {frame}")
    save = workspace / "projects/oversize-pair.solidproj/project.json"
    record = json.loads(save.read_text())["workspace_revision"]
    states = record["engineering"]["part_states"]
    expect(record["process"] == "Sla" and record["engineering"]["sla_variant"] == "Flat0Solid"
           and len(states) == 2 and all(row[1:] == ["Mold", "Pending"] for row in states)
           and not record["engineering"].get("print_proofs"), "Partial approval of a locked print group")
    return {"part_states": states, "rejected_width_mm": 270}


def validate_resin(workspace):
    from verify_sla import verify
    ctb = one((workspace / "out/deliverables").glob("*/draft-*/files/05_sla/vat.ctb"), "MSLA masks")
    directory = ctb.parent
    root = directory.parent
    manifest = json.loads((root / "manifest.json").read_text())
    active = manifest["inputs"]["settings"]
    gate = manifest["release_gates"][4]
    expect(formal_draft(root, manifest) and gate["id"] == "G5" and not gate["passed"]
           and gate["sla_review"][0]["part_id"] == "vat" and not gate["preview_conflicts"],
           "Missing operator review or wrong profile")
    spec = one(json.loads((directory / "sla_exposure_spec.json").read_text())["parts"], "exposure profile")
    audit = one(json.loads((directory / "sla_dfm_audit.json").read_text())["parts"], "resin audit")
    result = verify(directory, spec, audit)
    expect(result["part"] == "vat" and result["layers"] == 240 and result["mode"] == "msla"
           and result["peak"] == 1 and abs(result["area_cm2"] - 18.56) < 0.02, "Flat resin job changed")
    proof = active["print_proofs"]["vat"]
    pixels = sum(audit[k] for k in ("wall_tile_count", "lattice_tile_count", "support_pixels"))
    resin = math.floor(pixels * audit["tile_pitch_mm"]**2 * audit["layer_height_mm"] + .5) / 1000.
    expect(resin == audit["cured_resin_cm3"] == proof["usage"]["resin_cm3"], "Incomplete exposed volume")
    expect(proof["sha256"] == audit["sld_sha256"] == active["sla_previews"]["vat"]["sha256"]
           and proof["layers"] == spec["total_layers"] and proof["usage"]["resin_cm3"] == audit["hollow_volume_cm3"]
           and audit["tilt_deg"] == 0 and audit["suction_cups_after_drain"] == audit["island_count"] == 0,
           "Confirmed layers or resin usage changed")
    with (root / "01_bom/procurement_bom.csv").open(encoding="utf-8-sig") as file:
        row = one(csv.DictReader(file), "resin quote")
    rate = round(10 + audit["hollow_volume_cm3"] * 0.78 + 58.72 * 0.06, 2)
    expect(abs(float(row["current_unit_cny"]) - rate * 0.94) < 0.0051, f"Wrong resin total {row}")
    result.update({"status": manifest["status"], "unit_cny": float(row["current_unit_cny"]),
                   "resin_cm3": audit["hollow_volume_cm3"]})
    return result


def formal_draft(root, manifest):
    return (manifest["status"] == "draft" and not manifest["all_validated"]
            and not list(root.parent.glob("*.zip")))


def read_machining(workspace, stem, process):
    measurements = []
    for record in (workspace / "out/dfm_exports").glob(f"*/000_{stem}_{process}.json"):
        result = json.loads(record.read_text())
        raw = record.with_suffix(".stl").read_bytes()
        triangles, = struct.unpack_from("<I", raw, 80)
        expect(triangles > 0 and len(raw) == 84 + 50 * triangles, f"STL length {stem}")
        digest = sha256()
        mesh = []
        volume = 0.
        for start in range(96, len(raw), 50):
            digest.update(raw[start:start+36])
            face = [struct.unpack_from("<3f", raw, start + i*12) for i in range(3)]
            (x, y, z), (i, j, k), (u, v, w) = face
            volume += (x*(j*w-k*v) + y*(k*u-i*w) + z*(i*v-j*u)) / 6
            mesh.append(face)
        expect(digest.hexdigest() == result["finished_sha256"] and abs(volume - result["volume_after_mm3"]) < 0.01,
               f"STL digest or volume disagrees with the operation for {stem}")
        measurements.append((result, mesh))
    expect(len({r["original_sha256"] for r, _ in measurements}) == 1, "Source geometry changed between alternatives")
    return measurements


def inspect_step(workspace, file, expected_mm3):
    converter = workspace.parent / "bin/solid-occt-cli"
    output = subprocess.run([converter, "inspect", file], capture_output=True, text=True, check=True, timeout=60)
    report = json.loads(output.stdout.splitlines()[-1])
    expect(report["brep_valid"] and report["solid_count"] == 1 and report["shell_count"] == 1
           and report["edge_count"] > 0 and abs(report["volume_cm3"] * 1000 - expected_mm3) < 0.5,
           f"STEP failed OCCT readback {report}")
    return {key: report[key] for key in ("solid_count", "face_count", "edge_count", "dims_mm", "volume_cm3")}


def validate_milling(workspace, output):
    from verify_milling import corner_checks
    measurements = read_machining(workspace, "angle", "cnc")
    methods = {m["recipe"]["method"]: (m, mesh) for m, mesh in measurements}
    expect(len(measurements) == 3 and set(methods) == {"five_axis", "three_axis_preserve", "three_axis_r3"},
           "A CNC option did not complete")
    for name, setups in [("five_axis", 1), ("three_axis_preserve", 2)]:
        m, mesh = methods[name]
        expect(not m["radii"] and m["sharp_internal_edges"] == 1 and m["setups"] == setups
               and m["original_sha256"] == m["finished_sha256"]
               and (20., 15., 0.) in {p for f in mesh for p in f}, f"{name} changed a preserved corner")
    m, mesh = methods["three_axis_r3"]
    arc = {(x, y) for face in mesh for x, y, z in face if z == 0 and 19.99 <= x <= 23.01 and 14.99 <= y <= 18.01}
    expect(len(arc) >= 12 and all(abs(math.hypot(x - 23, y - 18) - 3) < 0.001 for x, y in arc)
           and m["setups"] == 2 and not m["sharp_internal_edges"] and 10015 < m["volume_after_mm3"] < 10016,
           "R3 was not measured on the emitted metal profile")
    path = one((workspace / "out/deliverables").glob("*/*/files/04_cnc/angle_features.json"), "corner measurements")
    data = json.loads(path.read_text())
    step = path.parent / "angle.step"
    expect(data["step_matches_part"] and data["geometry_screen_passed"]
           and data["measurements"]["finished_sha256"] == m["finished_sha256"]
           and sha256(step.read_bytes()).hexdigest() == data["step_sha256"], "Different CNC geometry issued")
    expect((path.parent / "angle_iso_drawing.pdf").read_bytes().startswith(b"%PDF-")
           and not list(path.parent.glob("*.nc")), "Missing drawing or unrequested roughing program")
    q = data["clearance"]
    expect(not data["fixture_and_toolholder_collision_verified"] and q["mesh_sha256"] == m["finished_sha256"]
           and q["method"] == "three_axis_r3" and q["checked_faces"] == len(mesh) and q["sites"] == 4*len(mesh)
           and q["diameter_mm"] == 6 and q["stickout_mm"] == 25 and q["holder_diameter_mm"] == 20
           and not q["blocked_faces"] and not any(q[field + "_blocked"] for field in ("axis", "cutter", "holder"))
           and sum(q["setup_sites"]) == q["sites"] and min(q["setup_sites"]) > 0
           and {s["setup"] for s in q["preview"]} == {1, 2}, "Invalid tool and holder clearance evidence")
    for sample in q["preview"]:
        face, site, ball = mesh[sample["face"]], sample["surface_mm"], sample["ball_center_mm"]
        centre = tuple(sum(c)/3 for c in zip(*face))
        probes = [centre] + [tuple(0.15*m + 0.85*v for m, v in zip(centre, p)) for p in face]
        sign = 1 if sample["setup"] == 1 else -1
        retract = sample["retract_center_mm"]
        expect(min(math.dist(p, site) for p in probes) < 0.001 and abs(math.dist(site, ball)-3) < 0.001
               and sample["approach"] == [0, 0, sign] and sample["a_deg"] == sample["c_deg"] == 0
               and retract[:2] == ball[:2] and sign*(retract[2]-ball[2]) >= 5.999
               and sign*retract[2] >= (16.999 if sign > 0 else 8.999)
               and sample["obstruction"] is sample["hit_face"] is None, f"Invalid approach on {sample}")
    return {"setups": {k: v["setups"] for k, (v, _) in methods.items()}, "arc_samples": len(arc),
            "feature_audit": corner_checks(output, path, q, mesh, arc),
            "setup_sites": q["setup_sites"], "preview_strokes": len(q["preview"]),
            "step": inspect_step(workspace, step, m["volume_after_mm3"]), "radius_mm": 3,
            "fixture_verified": data["fixture_and_toolholder_collision_verified"]}


def vertical_hits(mesh, x, y):
    hits = set()
    for (a, b, c), (i, j, k), (u, v, w) in mesh:
        d = (j-v)*(a-u) + (u-i)*(b-v)
        if abs(d) < 1e-8:
            continue
        alpha = ((j-v)*(x-u) + (u-i)*(y-v)) / d
        beta = ((v-b)*(x-u) + (a-u)*(y-v)) / d
        if min(alpha, beta, 1-alpha-beta) >= -1e-7:
            hits.add(round(alpha*c + beta*k + (1-alpha-beta)*w, 4))
    return sorted(hits)


def validate_morph(workspace):
    meshes = sorted(read_machining(workspace, "housing", "mold"),
                    key=lambda v: tuple(v[0]["recipe"][k] for k in ["shell_mm", "through", "draft_deg"]))
    expect(len(meshes) == len({m["finished_sha256"] for m, _ in meshes}) == 4, "Missing mold edit")
    volumes = [round(m["volume_after_mm3"], 3) for m, _ in meshes]
    expect(volumes[:3] == [22272, 7152, 7116] and 7232 < volumes[3] < 7233, f"Wrong volumes {volumes}")
    expect([vertical_hits(mesh, 11.5, 14.5) for _, mesh in meshes[:3]] == [[0, 12], [0, 2], [0, 2]],
           "The selected mold wall did not thin to 2 mm")
    expect(not vertical_hits(meshes[2][1], 29.1, 16.1) and not vertical_hits(meshes[3][1], 29.1, 16.1)
           and vertical_hits(meshes[1][1], 29.1, 16.1) == [0, 2], "Slot did not pass through the wall")
    final = meshes[-1][0]
    expect(len(final["radii"]) == 4 and all(abs(r["radius_mm"] - 2.5) < 0.001 for r in final["radii"])
           and abs(final["draft_deg"] - 1.5) < 0.001, "Missing fillet or draft")
    body = one((workspace / "out/deliverables").glob("*/*/files/03_mold/housing_mold_dfm.step"), "mold STEP")
    data = json.loads((body.parent.parent / "manifest.json").read_text())
    selected = data["inputs"]["settings"]["geometry_changes"]["housing"]["adaptation"]
    expect(selected["finished_sha256"] == final["finished_sha256"], "Mold revision changed")
    gate = data["release_gates"][4]
    expect(formal_draft(body.parent.parent, data) and gate["mold_missing_source_step"] == ["housing"]
           and gate["mold_missing_gate"] == ["housing"], "A reconstructed cavity was treated as a production STEP")
    return {"volumes_mm3": volumes, "wall_mm": final["wall_after_mm"], "through": final["through_open"],
            "cavity": inspect_step(workspace, body, volumes[-1] * 1.0055 ** 3), "status": data["status"]}


def check_link(workspace, name):
    directory = workspace / "projects" / f"{name}.solidproj"
    project = json.loads((directory/"project.json").read_text())
    settings = project["workspace_revision"]["engineering"]
    link = settings["step_links"]["linked"]
    expect(settings["part_states"] == [["linked","Mold","Committed"]], "Linked reference lost the chosen process")
    file = one((directory/"01_brief/linked").glob("*.step"), "selected STEP")
    expect(sha256(file.read_bytes()).hexdigest() == link["step_sha256"] == file.stem,
           "Stored body does not match the linked reference")
    inspect_step(workspace, file, 24*24*2.8)
    return link


def relocate_link(workspace):
    # All paths refer to generated samples under the private test root.
    link = check_link(workspace, "linked")
    src = workspace/"qa"
    expect(sha256((src/"pair.step").read_bytes()).hexdigest() == link["document_sha256"],
           "Origin of the selected body was lost")
    for path in (src/"pair.step", src/"linked.stl",
                 workspace/"out/step_cache/links"/(link["step_sha256"]+".step")):
        path.rename(path.with_suffix(".held"))
    project = workspace/"projects"/"linked.solidproj"
    moved = project.with_name("relocated.solidproj")
    project.rename(moved)
    return moved


def confirm_relocation(workspace):
    link = check_link(workspace, "LinkedCopy")
    expect(check_link(workspace, "relocated") == link, "Save As changed the linked body")
    root = one((workspace/"projects/LinkedCopy.solidproj/04_ship").glob("*/files"), "cavity package")
    thermal = json.loads((root/"03_mold/linked_thermal.json").read_text())
    expect(thermal["geometry_basis"] == "source_step" and thermal["source_step_sha256"] == link["step_sha256"]
           and thermal["gate_selected"] and thermal["cost_basis"] == "selected_gate_and_cycle",
           "Export did not use the approved source and selected gates")
    body = one((root/"03_mold").rglob("*.step"), "cavity shape")
    readback = inspect_step(workspace, body, 24*24*2.8*1.0055**3)
    manifest = json.loads((root/"manifest.json").read_text())
    gate = manifest["release_gates"][4]
    expect(not gate["mold_missing_gate"] and not gate["mold_missing_source_step"], "Missing linked inputs")
    expect(thermal["passed"] and thermal["mold_requirements_met"] and manifest["all_validated"]
           and manifest["release_gates_passed"] == 8 and len(list(root.parent.glob("*.zip"))) == 1,
           "Reopened reference did not pass the release checks")
    return {"shape":readback,"entity":link["entity"],"thermal":thermal["passed"],"status":manifest["status"]}


def validate_group(workspace):
    read = lambda name: json.loads((workspace / "projects" / (name + ".solidproj/project.json")).read_text())
    a, b = read("lot"), read("TrayBranch")
    expect(a["project_id"] != b["project_id"], "The grouped design did not branch")
    before, after = (p["workspace_revision"]["engineering"] for p in (a, b))
    expect(before["unit_members"] == after["unit_members"], "Custom membership changed across save or reload")
    group = one((u for u in after["unit_members"] if u["name"]=="TraySet"), "custom group")
    expect(group["parts"] == ["lot_part_01","lot_part_03","lot_part_08"], "The selected IDs changed")
    for unit in (before,after):
        expect(any(uid == group["id"] and locked for uid,kind,locked in unit["unit_processes"]), "Lost lock")
    expect(len(before["part_states"])==8 and all(k=="Fdm" for _,k,_ in before["part_states"]), "Initial lot changed")
    for name,kind,state in after["part_states"]:
        expect((kind,state) == (("SlsMjf","Committed") if name in group["parts"] else ("Fdm","Pending")),
               f"Unexpected group assignment for {name} ({kind}, {state})")
    return {"unit":group,"assignments":after["part_states"]}


def validate_exit(workspace):
    path = workspace/"projects/close.solidproj/project.json"
    read = lambda: json.loads(path.read_text())["workspace_revision"]
    expect(read()["engineering"]["batch_qty"] == 1000, "Exit saved the wrong batch")
    return {"saved_batch":1000,"quit":"acknowledged"}


def control(output, frame, key):
    nodes = json.loads((output / (frame + ".ui.json")).read_text())
    return one((r["name"] for r in nodes if r["id"] == key), f"{key} on {frame}")


def validate_tabs(workspace, output, proc):
    start = f"tabs-{proc}-"
    for step, label in (("limit", "壁厚反算"), ("edit", "壁厚反算"), ("reference", "基准公差"),
                        ("datum", "基准公差"), ("trial", "物理试装"), ("fit", "物理试装")):
        text = control(output, start + step, "lbl_review_pill")
        expect(label in text, f"{proc} / {step} opened {text}")
    for step, action in [("limit", "应用"), ("reference", "检查基准与标注"), ("trial", "复核装配间隙与干涉")]:
        expect(action in control(output, start + step, "btn_review_cta"), f"{proc} / {step} wrong action")
    part = "tabs_" + proc
    data = json.loads((workspace / "projects" / (part + ".solidproj") / "project.json").read_text())
    saved = data["workspace_revision"]
    state = saved["engineering"]
    plan = state["process_plans"][part]
    wall = one(plan["walls"], "single wall edit")
    expect(saved["stage"] == "Ship" and saved["tab"] == "PhysicalFit" and saved["process"].lower() == proc
           and state["part_states"] == [[part,"Fdm","Exploring"]] and not plan["applied"]
           and wall["before_mm"] == 12 and abs(wall["after_mm"]-1.6) < 0.001
           and wall["original_sha256"] != wall["finished_sha256"] and not state["fit_compensated"],
           f"{proc} hidden process was committed or engineering result was lost")
    return {"review_buttons": 6,"wall_mm": wall["after_mm"], "process":saved["process"], "state": "Exploring"}


def check_frame_names(directory):
    """All scripts share an output directory, even when each runs in its own app."""
    names, prefixes = {}, {}
    for script in sorted(directory.glob("*.txt")):
        for line in script.read_text().splitlines():
            if not line.startswith("@"):
                continue
            name = line[1:]
            previous = names.get(name)
            expect(name and previous is None,
                   f"Duplicate or empty capture {line} in {previous} and {script.name}")
            names[name] = script.name
            # Some single scripts capture a list under one number using distinct suffixes.
            # view(output, number) must never pick up another script's files.
            prefix = name.partition("-")[0]
            if prefix.isdecimal():
                owner = prefixes.setdefault(prefix, script.name)
                expect(owner == script.name, f"Capture prefix {prefix} shared by {owner} and {script.name}")


def walkthrough(capture, root, workspace, output, scenario=None, env=None, assets=None):
    check_frame_names(root / "tools/walk")
    assets = assets or root
    import verify_workspace as checkpoints
    qa = workspace / "qa"
    inputs(root, qa)
    results = {}
    import verify_domains as domains
    import verify_controls as live
    from verify_milling import bore_checks
    import verify_references as inputs_check
    robot = workspace / "refs/adora-nano/adora_nano/adora_nano.urdf"
    study = assets / "projects/AdoraNano_5k_Steel.solidproj/03_tune/moldflow_3d_fields"
    for name, model, options, verify in [
        ("hub", None, "", lambda ws: live.hub(ws,output)),
        ("references", "module.stl", "--stage import --batch 200 --stl-unit mm", lambda ws: inputs_check.verify(ws,output)),
        ("study", "study.stl", "--stage allocate --batch 200 --stl-unit mm", lambda ws: live.recording(ws,output,study,env)),
        ("inspection", "chain/semantic.urdf", "--stage import", lambda ws: live.inspection(output)),
        ("section", "crosscut.stl", "--stage import --stl-unit mm", lambda ws: live.section(ws,output)),
        ("camera", "camera.stl", "--stage import --stl-unit mm", lambda ws: live.camera(ws,output)),
        ("document", "chain/semantic.urdf", "--stage import", validate_project),
        ("quotes", "coupling.stl", "--stage allocate --batch 200 --stl-unit mm",
         lambda ws: live.quotations(ws, output)),
        ("compare", "coupling.stl", "--stage adapt --process fdm --batch 200 --stl-unit mm",
         lambda ws: live.process_comparison(ws, output, checkpoints.independent_study(ws, env))),
        ("fdm", "hole22.stl", "--stage adapt --process fdm --stl-unit mm", lambda ws: validate_job(ws,output)),
        ("compact", "plain.stl", "--stage allocate --stl-unit mm", None),
        ("overlap", "overlap.stl", "--stage adapt --subtab fit --stl-unit mm", validate_draft),
        ("trade", "m03.stl", "--stage allocate --stl-unit mm", validate_trade),
        ("fit", "stack.stl", "--stage adapt --process fdm --stl-unit mm", validate_fit),
        ("gate_chat", "gatechat.stl", "--stage adapt --process mold --submode moldflow --material pc_abs --batch 200 --stl-unit mm", lambda ws: live.gate_chat(ws,output)),
        ("mold", "gated.stl", "--stage adapt --process mold --submode moldflow --material pc_abs --batch 200 --stl-unit mm", validate_mold),
        ("powder", "air.stl", "--stage adapt --process sls --batch 200 --stl-unit mm", validate_powder),
        ("sealed", "sealed.stl", "--stage adapt --process sls --batch 200 --stl-unit mm", lambda ws: validate_sealed(ws, output)),
        ("presets", "plain.stl", "--stage adapt --process fdm --batch 200 --stl-unit mm", validate_presets),
        ("oversize", "oversize-pair.stl", "--stage adapt --process fdm --batch 200 --stl-unit mm", lambda ws: validate_oversize(ws, output)),
        ("oversized", "oversized.stl", "--stage adapt --process fdm --stl-unit mm", lambda ws: live.fdm_limit(ws, output)),
        ("resin", "vat.stl", "--stage adapt --process sla --batch 200 --stl-unit mm", validate_resin),
        ("milling", "angle.stl", "--stage adapt --process cnc --batch 200 --stl-unit mm", lambda ws: validate_milling(ws,output)),
        ("milling_bores", "bores.stl", "--stage adapt --process cnc --batch 200 --stl-unit mm",
         lambda ws: bore_checks(ws, output, "bores", read_machining)),
        ("milling_holder", "deepbore.stl", "--stage adapt --process cnc --batch 200 --stl-unit mm",
         lambda ws: bore_checks(ws, output, "deepbore", read_machining)),
        ("morph", "housing.stl", "--stage adapt --process mold --submode morph --batch 5000 --stl-unit mm", validate_morph),
        ("group", "lot.stl", "--stage adapt --process fdm --stl-unit mm",validate_group),
        ("quit", "close.stl", "--stage allocate --stl-unit mm",validate_exit),
        ("association", "linked.stl", "--stage adapt --process mold --submode moldflow --batch 200 --stl-unit mm", confirm_relocation),
        ("mechanical", "bearing.stl", "--stage allocate --process sls --batch 200 --stl-unit mm", domains.mechanical),
        ("electronics", "e04.step", "--stage allocate --batch 200", domains.electronics),
        ("reconnect", "offline.stl", "--stage allocate --batch 1000 --stl-unit mm", lambda ws: live.reconnect(ws,output)),
        ("files", "archive.stl", "--stage allocate --stl-unit mm", lambda ws: live.files(ws,output)),
        ("intake", "small.stl", "", lambda ws: live.intake(ws,output)),
        ("folder", "assemblylot", "", lambda ws: checkpoints.verify(ws,output)),
        ("surface", "surface.stl", "--stage import --stl-unit mm", lambda ws: live.surface(ws,output)),
        ("goals", "intake.stl", "--stage import --stl-unit mm", lambda ws: live.goals(ws,output)),
        ("annotation", "annotated.stl", "--stage import --stl-unit mm", lambda ws: live.annotation(ws,output)),
        ("motion_clip", "clip.stl", "--stage adapt --process fdm --stl-unit mm", lambda ws: live.motion_clip(ws,output)),
        ("motion_joint", "sweep.urdf", "--stage adapt --process fdm", lambda ws: live.motion_joint(ws,output)),
        ("explore", "explore.stl", "--stage import --stl-unit mm", lambda ws: live.explore(ws,output)),
        ("prompts", "prompts.stl", "--stage allocate --load-kg 0.2 --stl-unit mm", lambda ws: live.prompts(ws,output)),
        ("rows", "rows.stl", "--stage adapt --process fdm --stl-unit mm", lambda ws: live.rows(ws,output)),
        ("stages", "stages.stl", "--stage adapt --process mold --stl-unit mm", lambda ws: live.stages(ws,output)),
        ("load", "beam.stl", "--stage adapt --subtab wall --process fdm --stl-unit mm", lambda ws: domains.beam(ws,output)),
        ("mixed", "mixed.step", "--stage import --batch 200 --load-kg 0.2", domains.mixed),
        ("robot", robot, "--stage allocate --batch 200", domains.robot),
        ("wrist", robot, "--stage adapt --process fdm --part left_wrist_pitch --batch 5000",
         lambda ws: live.fdm_wrist(ws, output)),
        ("guide", "guide.urdf", "--stage import --batch 200", None),
        *(("tabs_"+proc, "tabs_"+proc+".stl", "--stage adapt --process "+proc+" --stl-unit mm", None)
          for proc in ("fdm","mold","cnc","sla","sls")),
    ]:
        if model == robot and not robot.is_file():
            if (env or {}).get("SOLID_STRICT") or (scenario and scenario in name):
                raise RuntimeError("Use --robot with a local Adora Nano snapshot for the robot scenario")
            continue
        if scenario and scenario not in name:
            continue
        script = root / "tools/walk" / (name + ".txt")
        if name == "references":
            inputs_check.inputs(root,qa)
        if name == "study":
            live.study_inputs(qa, study, assets / "projects")
        if name.startswith("tabs_"):
            proc = name.split("_")[1]
            (qa / model).write_bytes((qa / "plain.stl").read_bytes())
            script = qa / (name+".txt")
            script.write_text((root / "tools/walk/tabs.txt").read_text().replace("PROCESS",proc))
            verify = lambda path: validate_tabs(path,output,proc)
        if name == "hub":
            for i in range(8):
                path = workspace / "samples" / f"candidate{i}.stl"
                path.parent.mkdir(exist_ok=True)
                path.write_bytes((qa/("plain.stl" if i%2 else "beam.stl")).read_bytes())
            library=workspace / "out/samples"
            library.mkdir(exist_ok=True)
            (library/"universal_gimbal_3part.stl").write_bytes((qa/"plain.stl").read_bytes())
            # Model an interactive user's path entry without giving the
            # isolated session access to the real home via tilde expansion.
            previous = env.get("SOLID_INPUT_HOME")
            env["SOLID_INPUT_HOME"] = str(qa)
            try:
                capture([], script)
            finally:
                if previous is None:
                    env.pop("SOLID_INPUT_HOME", None)
                else:
                    env["SOLID_INPUT_HOME"] = previous
        else:
            capture(["--load", qa / model, *options.split()], script)
        actions = script.read_text().splitlines()
        if name == "wrist":
            for case, member in (("wrist_roll", "left_wrist_roll"), ("quote_surface", "screen_surface")):
                script = root / "tools/walk" / f"{case}.txt"
                capture(["--load", qa / model, *options.replace("left_wrist_pitch", member).split()], script)
                actions.extend(script.read_text().splitlines())
        if name in ("camera","section"):
            script = root / "tools/walk" / f"{name}_reopen.txt"
            path = workspace / "projects" / (Path(model).stem+".solidproj")
            before = json.loads((path/"project.json").read_bytes())["workspace_revision"]
            capture(["--load", path],script)
            after = json.loads((path/"project.json").read_bytes())["workspace_revision"]
            expect(before == after, "Restoring a view changed the engineering revision")
            actions.extend(script.read_text().splitlines())
        if name == "folder":
            script = root / "tools/walk/folder_reopen.txt"
            capture(["--load", checkpoints.exchange(workspace, env)],script)
            actions.extend(script.read_text().splitlines())
        if name == "quit":
            path = workspace / "projects/close.solidproj"
            before = (path / "project.json").read_bytes()
            script = root / "tools/walk/discard.txt"
            capture(["--load", path],script)
            expect((path/"project.json").read_bytes() == before,"Discard wrote the transient changes")
            actions.extend(script.read_text().splitlines())
        if name == "references":
            script = root / "tools/walk/references_reopen.txt"
            capture(["--load", inputs_check.relocate(workspace)],script)
            actions.extend(script.read_text().splitlines())
        if name == "goals":
            # An upstream file at the original path was replaced. Opening
            # the matching archive needs a decision and must be read-only.
            (qa/model).write_bytes((qa/"beam.stl").read_bytes())
            parent=workspace/"projects/intake.solidproj"
            old=(parent/"project.json").read_bytes()
            script=root/"tools/walk/goals_relink.txt"
            capture(["--load",parent],script)
            expect(old==(parent/"project.json").read_bytes(),"Relink rewrote the saved design")
            actions.extend(script.read_text().splitlines())
        if name == "association":
            script = root / "tools/walk/relocate.txt"
            capture(["--load", relocate_link(workspace)], script)
            actions.extend(script.read_text().splitlines())
        previous = None
        if name in ("mechanical", "electronics"):
            previous = verify(workspace)
            subject = "bearing" if name == "mechanical" else "e04"
            path = workspace / "projects" / (subject+".solidproj")
            script = root / "tools/walk" / (name+"_offsets.txt")
            capture(["--load", path],script)
            actions.extend(script.read_text().splitlines())
        frames = {}
        for line in actions:
            if not line.startswith("@"):
                continue
            file = output / (line[1:] + ".png")
            with file.open("rb") as png:
                png.seek(16)
                frames[file.name] = struct.unpack(">II", png.read(8))
        if name == "document":
            expect("冻结接口" in control(output,"03-protected-face","zone_result"), "Frozen interface not enforced")
        if name == "compact":
            expect(frames["16-compact.png"] == (1024, 680) and frames["22-large.png"] == (1920, 1080),
                   "Window resize did not reach the requested dimensions")
        if previous:
            checked = verify(workspace, adjusted=True)
            domains.confirm_edits(name, output, previous, checked)
        else:
            checked = verify(workspace) if verify else {}
        results[name] = {"frames": frames, "checks": checked}
        if name=="compact":
            results[name]["checks"] = live.compact(output,frames)
        if name=="association":
            removed=live.view(output,369)
            expect("已取消 STEP 关联" in removed["lbl_receipt_1"] and "重新生成" in removed["lbl_ship_sub"],
                   "Detached source left an active receipt")
        if name=="mechanical":
            expect([live.view(output,i)["sheet_index"] for i in (305,313)]==["零件 2/3","零件 1/3"],
                   "The drawing did not follow the selected bearing member")
        if name=="robot":
            copy=one((workspace/"out/simulation").glob("inspection-*/robot/*.urdf"), "copied robot")
            expect("检查页 2/2" in live.view(output,306)["sheet_index"] and
                   str(copy)==(workspace.parent/"clipboard.txt").read_text(), "Wrong guide page or robot handoff")
        if name in ("presets", "resin"):
            results[name]["layer_navigation"] = live.layer_endpoints(output,name)
        if name == "mixed":
            live.mixed_controls(output)
            checked = results[name]["checks"]
            frame = "200-mixed-inventory"
            label = control(output, frame, "lbl_ship_yield_cost")
            expect("¥"+checked["unit_cny"] in label and "无配合对" in label, "Yield or price disagrees with receipt")
            for key in ("197e-purchase-study","197f-purchase-cnc","197g-purchase-inspect"):
                preview = live.browsable(output,key)
                expect(all("外购中" in preview["btn_compare_"+p] and "¥" in preview["btn_compare_"+p]
                           for p in live.ROUTES) and preview["btn_review_sec"] == "核对采购与自制"
                       and "未改变分配" in preview["lbl_review_summary"], f"Purchase mutated at {key}")
            purchase = live.view(output, "197i-purchase-quote")
            expect(purchase["lbl_quote_basis"] == "外购件试算" and "part_006" in purchase["lbl_quote_title"]
                   and all(purchase["q_"+p+"_state"] == "外购中" and purchase["q_"+p+"_unit"] != "待估"
                           for p in live.ROUTES), "The quote dialog obscured a purchase commitment")
            expect("采购规格已确认" in control(output,"197h-purchase-return","imp_sourcing_hint"),
                   "Returning from trial lost the purchase specification")
            expect("尚有 1 件待确认" in control(output, "197a-mixed-unconfirmed", "lbl_ship_sub") and
                   "小件候选" in control(output, "197b-purchase-pending", "imp_sourcing_hint") and
                   "自制件" in control(output, "197c-purchase-make", "imp_sourcing_hint") and
                   "采购规格已确认" in control(output, "197d-purchase-confirmed", "imp_sourcing_hint") and
                   "已确认工艺" in control(output, "198-mixed-ship", "lbl_ship_sub") and
                   "G4、G5" in control(output,frame,"lbl_ship_sub"), "Wrong approval count or release status")
            for i, process in enumerate(("mold","cnc","sls_mjf","fdm","sla","standard_hardware")):
                row = control(output,frame,"ship_row_"+str(i))
                expect(row.endswith("[1件] ¥"+checked["prices"][process]), f"Incorrect on-screen quote {row}")
        (output / "results.json").write_text(json.dumps(results, indent=2, ensure_ascii=False) + "\n")
    if not scenario or scenario in "migration":
        if robot.is_file():
            from verify_migration import run as migrate
            results["migration"] = migrate(capture, root, workspace, output, assets)
            (output / "results.json").write_text(json.dumps(results, indent=2, ensure_ascii=False) + "\n")
        elif scenario == "migration":
            raise RuntimeError("Use --robot to test legacy project migration")
    expect(results, f"No matching walkthrough scenario for {scenario!r}")
    from verify_mold import verify
    from verify_guide import examine
    verified = []
    packages = [workspace/"out/deliverables", workspace/"projects"]
    inventories = []
    shapes = []
    for base in packages:
        for manifest in sorted(base.rglob("files/manifest.json")):
            data = json.loads(manifest.read_text())
            folder = manifest.parent
            item = domains.verify_inventory(manifest)[2]
            item["guide"] = examine(folder, data, output)
            if item["guide"]["operations"]:
                key = {3:"guide",4:"document",14:"robot"}[item["guide"]["operations"]]
                results[key]["checks"]["guide"] = item["guide"]
            inventories.append(item)
            entries = {r["relative_path"]: r for r in data["files"]}
            actual = {p.relative_to(folder).as_posix() for p in folder.rglob("*") if p.is_file() and p != manifest}
            expect(actual == set(entries) and len(entries) == data["total_files"], "A member file escaped the manifest")
            for path in sorted(folder.rglob("*.step")):
                if "04_cnc" in path.parts:
                    features = json.loads(path.with_name(path.stem+"_features.json").read_text())
                    proof = features["kernel_check"]
                    lines = features["projection"]
                    pdf = path.with_name(path.stem+"_iso_drawing.pdf").read_bytes()
                    expect(lines["step_sha256"] == proof["step_sha256"] and
                           all(lines[k]>0 for k in ("section","visible_front","visible_top")) and
                           lines["linework_sha256"][:16].encode() in pdf and
                           proof["step_sha256"][:16].encode() in pdf, "Drawing disconnected from its STEP")
                    if path.stem=="angle":
                        expect(b"R3.000 INTERNAL" in pdf, "The verified tool radius is absent from the drawing")
                else:
                    digest=sha256(path.read_bytes()).hexdigest()
                    proofs=[json.loads(f.read_text())["cavity_kernel"] for f in folder.rglob("*_thermal.json")]
                    proof=one((v for v in proofs if v["step_sha256"]==digest),"cavity validation")
                expect(proof["topology_valid"] and proof["exact_check"] and proof["self_intersection_free"] and
                       proof["step_sha256"]==sha256(path.read_bytes()).hexdigest() and
                       0<=proof["max_kernel_tolerance_mm"]<=.01 and proof["solids"]==1,
                       f"Independent STEP validation failed for {path.name}")
                body=inspect_step(workspace,path,proof["volume_mm3"])
                expect(body["face_count"]==proof["faces"] and body["edge_count"]==proof["edges"],
                       f"Kernel topology mismatch at {path.name}")
                shapes.append(dict(proof,file=path.relative_to(folder).as_posix()))
            for path in [manifest] + [folder / key for key in sorted(actual)]:
                encoded = path.read_bytes()
                if path != manifest:
                    row = entries[path.relative_to(folder).as_posix()]
                    expect(sha256(encoded).hexdigest() == row["sha256"], "Artifact differs from manifest")
                if path.suffix in {".json", ".md", ".html", ".csv", ".step", ".stp", ".txt", ".gcode", ".pdf"}:
                    expect(str(workspace.parent).encode() not in encoded and b"/Users/" not in encoded,
                           f"Private machine path in {path.name}")
                if path.name.endswith("_thermal.json"):
                    verified.append(verify(path))
    (output / "results.json").write_text(json.dumps(results, indent=2, ensure_ascii=False) + "\n")
    (output / "inventory.json").write_text(json.dumps(inventories, indent=2, ensure_ascii=False) + "\n")
    (output / "mold-reports.json").write_text(json.dumps(verified, indent=2) + "\n")

    (output/"step-checks.json").write_text(json.dumps(shapes,indent=2)+"\n")
    live.coverage(root, output, complete=bool(robot.is_file() and not scenario),
                  studio=workspace.parent / "mp/apps/solid-studio")
