"""Check persisted designs against delivered files independently of Studio."""
from collections import Counter
import csv
from decimal import Decimal, ROUND_HALF_UP
from hashlib import sha256
import json
import math
import struct
import xml.etree.ElementTree as ET
import zipfile

from verify_robot import verify as read_robot, verify_copy, require


def one(items):
    result, = list(items)
    return result


def read(file):
    return json.loads(file.read_text())


def independent_price(rates, process, qty):
    rate, tool = (Decimal(str(n)) for n in rates[process])
    if process == "mold":
        capacity = rates["mold_capacity"]
        require(capacity > 0, "Unknown tool capacity")
        tool *= (qty + capacity - 1) // capacity
    else:
        rate *= Decimal("0.74" if qty >= 5000 else "0.84" if qty >= 1000 else "0.94" if qty >= 200 else "1")
    def cents(amount):
        return (amount + Decimal("0.0000000001")).quantize(Decimal(".01"), rounding=ROUND_HALF_UP)
    return cents(rate+cents(tool)/qty), cents(tool)


def verify_inventory(manifest):
    m = read(manifest)
    folder = manifest.parent
    require(m["batch_qty"] > 0 and m["revision"] == m["inputs"]["revision"]
            and m["source_sha256"] == m["inputs"]["source_sha256"], "Mismatched issue identity")
    part_processes = m["part_processes"]
    gates = m["release_gates"]
    require([g["id"] for g in gates] == [f"G{n}" for n in range(1, 9)] and
            m["release_gates_passed"] == sum(g["passed"] for g in gates), "Gate count mismatch")
    require(m["all_validated"] == all(g["passed"] for g in gates) ==
            bool(list(folder.parent.glob("studio-*.zip"))), "Release state disagrees with evidence")
    scope = "inspection_only" if m["inspection_only"] else "cost_estimate"
    csv_name = "inspection_only.csv" if m["inspection_only"] else "procurement_bom.csv"
    with (folder / "01_bom" / csv_name).open(encoding="utf-8-sig") as file:
        rows = list(csv.DictReader(file))
    units = {u["unit_id"]: u for u in m["units"]}
    require(len(rows) == len(m["units"]) == len(units) and
            set(row["unit_id"] for row in rows) == units.keys(), "Missing or duplicate BOM unit")
    seen = []
    total = Decimal(0)
    capex = Decimal(0)
    committed = m["inputs"]["committed"]
    rates = m["inputs"]["settings"]["quotes"]
    require(len(set(committed)) == len(committed) and set(committed) <= part_processes.keys() and
            m["pending_parts"] == len(part_processes)-len(committed) == gates[1]["pending_parts"] and
            gates[1]["passed"] == (m["pending_parts"] == 0), "Pending items or confirmation gate incorrect")
    unpriced = {k for k, v in m["geometry"].items() if v["volume_cm3"] is None}
    require(unpriced == set(m["unpriced_part_ids"]) and len(unpriced) == len(m["unpriced_part_ids"])
            and unpriced.isdisjoint(rates) and bool(unpriced) == m["inspection_only"],
            "An open mesh received a member quote")
    for r in rows:
        u = units[r["unit_id"]]
        price = Decimal(str(u["unit_cost_cny"]))
        setup_cost = Decimal(str(u["tooling_cost_cny"]))
        members = r["part_ids"].split("|")
        require(members == u["part_ids"] and r["unit_name"] == u["display_name"] and
                r["scope"] == scope and r["process"] == u["process"] and
                int(r["batch_qty"]) == m["batch_qty"] and
                len(members) == int(r["part_count"]) == u["total_count"] and
                r["indivisible_lock"] == str(u["locked_indivisible"]).lower() and
                all(part_processes[p] == r["process"] for p in members), f"Wrong quantities or quote {r}")
        if unpriced:
            require(all(not v for k, v in r.items() if k.endswith("_cny") or k == "lead_time_days"),
                    "Inspection sheet should have no commercial terms")
        else:
            require(price == Decimal(r["current_unit_cny"]) and setup_cost == Decimal(r["mold_capex_cny"]),
                    "Current price or setup differs from the unit")
        if not unpriced and f'qty_{m["batch_qty"]}_cny' in r:
            require(price == Decimal(r[f'qty_{m["batch_qty"]}_cny']), "Quantity column differs")
        confirmed = sum(p in committed for p in members)
        require(u["committed_count"] == confirmed and
                u["deliverable_ready"] == (not m["inspection_only"] and confirmed == len(members)),
                "Unit approval counts are stale")
        for qty in {50, 200, 1000, 5000, m["batch_qty"]}:
            prices = [independent_price(rates[p], r["process"], qty) for p in members if p not in unpriced]
            cost, setup = map(sum, zip(*prices)) if prices else (0, 0)
            key = f"qty_{qty}_cny"
            if not unpriced and key in r:
                require(Decimal(r[key]) == cost, f"{r['unit_id']} incorrect price at {qty} units")
            if qty == m["batch_qty"]:
                require(cost == price and setup == setup_cost, "Incorrect setup amortisation")
                capex += setup
        total += price
        seen.extend(members)
    require(Counter(seen) == Counter(part_processes.keys()), "Part count mismatch")
    require(set(m["geometry"]) == set(seen), "Missing geometry record")
    reports = []
    for name in ("member_static_load", "datum_measurements", "fit_and_motion"):
        report = read(folder / "07_assembly" / (name + ".json"))
        require(report["revision"] == m["revision"], f"Stale {name} report")
        if "source_sha256" in report:
            require(report["source_sha256"] == m["source_sha256"], f"Wrong {name} source")
        reports.append(report)
    sampling = reports[2]["sampling"]
    pct = sampling["pre_fix_yield_pct"] if sampling["trials"] else None
    require(m["batch_assembly_yield_pct"] == gates[3]["yield_pct"] == pct and
            gates[3]["trials"] == sampling["trials"] and gates[3]["passing_trials"] == sampling["passing_trials"],
            "Unmeasured assemblies cannot be reported as 0 or 100 percent yield")
    require(reports[2]["members"] == part_processes, "Fit used different parts")
    return m, reports, {"files": m["total_files"], "status": m["status"], "parts": part_processes,
                        "unit_cny": "" if unpriced else str(total),
                        "tooling_cny": "" if unpriced else str(capex),
                        "batch_cny": "" if unpriced else str(total*m["batch_qty"]), "passed": m["release_gates_passed"],
                        "failed": [g["id"] for g in gates if not g["passed"]]}


def project(workspace, name, adjusted=False):
    base = workspace / "projects" / (name + ".solidproj")
    version = read(base / "project.json")["workspace_revision"]
    choices = list(base.glob("04_ship/*/files/manifest.json"))
    if adjusted:
        require(len(choices) == 2, "Expected original and corrected draft")
        manifest = one(path for path in choices if read(path)["release_gates"][2]["passed"])
        before = read(one(path for path in choices if path != manifest))
        require(read(manifest)["revision"] != before["revision"] and
                read(manifest)["source_sha256"] == before["source_sha256"] and
                not before["release_gates"][2]["passed"], "Issue identity or original draft was lost")
    else:
        manifest = one(choices)
    m, reports, results = verify_inventory(manifest)
    state = version["engineering"]
    mapping = {"Fdm": "fdm", "SlsMjf": "sls_mjf", "Cnc": "cnc", "Mold": "mold", "Sla": "sla",
               "StandardHardware": "standard_hardware"}
    require(state["batch_qty"] == m["batch_qty"] == 200 and
            {p: mapping[k] for p, k, s in state["part_states"] if s == "Committed"} == m["part_processes"]
            and not m["pending_parts"] and set(m["inputs"]["committed"]) == set(m["part_processes"]),
            "Commit did not survive project save and delivery")
    require("G4" in results["failed"] and not m["all_validated"] and not m["inspection_only"],
            "The interference control should stay in draft")
    results.update(revision=m["revision"], trial_passes=reports[2]["sampling"]["passing_trials"],
                   yield_pct=m["batch_assembly_yield_pct"])
    if adjusted:
        expected = ({"bearing_part_02":-0.05,"bearing_part_03":0.05}
                    if name == "bearing" else {"part_004":0.12})
        plan = m["inputs"]["settings"]["geometry_changes"]
        datum = reports[1]
        require(datum["passed"] and not datum["errors"] and "G3" not in results["failed"],
                "Missing receipts after offset confirmation")
        for k in m["geometry"]:
            if k not in expected:
                require(before["geometry"][k] == m["geometry"][k], f"Offset changed a sibling {k}")
                continue
            receipt = plan[k]["allowance"]
            row = one(receipt["rules"])
            observations = datum["records"][k]["measurements"]
            evidence = one(e for e in observations if e.get("rule") == row["key"])
            require(abs(evidence["signed_displacement_mm"] - expected[k]) < 1e-5 and
                    evidence["expected_mm"] == row["after_mm"] and
                    receipt["input_sha256"] == before["geometry"][k]["slice_mesh_sha256"] and
                    receipt["output_sha256"] == m["geometry"][k]["slice_mesh_sha256"] and
                    any(s.get("observed_mm") == row["after_mm"] for s in observations)
                    and state["process_plans"][k]["allowance"] == receipt,
                    f"Saved adjustment and released dimensions disagree at {k}")
        results["applied_mm"] = expected
    return manifest.parent, state, m, reports, results


def mechanical(workspace, adjusted=False):
    folder, state, m, (_, datum, fit), results = project(workspace, "bearing", adjusted)
    u = one(m["units"])
    require(u["process"] == "sls_mjf" and u["committed_count"] == 3
            and u["locked_indivisible"] and state["unit_processes"] == [[u["unit_id"], "SlsMjf", True]],
            "Locked SLS group was split")
    bore = one(d for d in datum["nominal_features"] if d["feature_kind"] == "cylindrical_bearing_bore")
    require(abs(bore["nominal_diameter_mm"]-22) < 0.0001 and datum["measured"] == (7 if adjusted else 3)
            and datum["measured"] == sum(len(v["measurements"]) for v in datum["records"].values()),
            "Unexpected bore or measurement count")
    part_id = bore["part_id"]
    with zipfile.ZipFile(one(folder.glob("06_sls_mjf/*.3mf"))) as plate:
        profile = json.loads(plate.read("Metadata/print_profile.json"))
        model = ET.fromstring(plate.read("3D/3dmodel.model"))
    records = {r["part_id"]: r for r in profile["placements"]}
    ns = {"": "http://schemas.microsoft.com/3dmanufacturing/core/2015/02"}
    bodies = {obj.attrib["id"]: obj for obj in model.findall("resources/object", ns)}
    items = model.findall("build/item", ns)
    require(set(records) == set(u["part_ids"]) == {o.get("name") for o in bodies.values()}
            and len(bodies) == len(records) == len(profile["placements"]) == len(items) == 3
            and len({i.get("objectid") for i in items}) == 3, "Missing SLS part")
    boxes = []
    for item in items:
        body = bodies[item.attrib["objectid"]]
        identifier = body.attrib["name"]
        r = records[identifier]
        matrix = list(map(float, item.attrib["transform"].split()))
        require(matrix[:9] == [1,0,0,0,1,0,0,0,1] and matrix[9:] == r["translation_mm"]
                and r["material"] == profile["material"] == "PA12-GF" and r["powder_escape"]["status"] == "clear",
                "Unverified powder placement")
        v = [[float(p.get(k)) for k in "xyz"] for p in body.findall("mesh/vertices/vertex", ns)]
        dig = sha256()
        for tri in body.findall("mesh/triangles/triangle", ns):
            for index in ("v1", "v2", "v3"):
                dig.update(struct.pack("<3f", *v[int(tri.get(index))]))
        require(dig.hexdigest() == r["source_mesh_sha256"], "SLS geometry mismatch")
        if adjusted and identifier == "bearing_part_02":
            require(abs(max(p[2] for p in v)-23.95)<1e-5, "Hub allowance absent from powder mesh")
        if adjusted and identifier == "bearing_part_03":
            require(abs(min(p[0] for p in v)-60.15)<1e-5, "Block allowance absent from powder mesh")
        if identifier == part_id:
            center = bore["center_mm"]
            inner = [math.dist(p[:2], center[:2]) for p in v]
            require(min(inner) > 10.999 and sum(abs(radius-11) < 0.0002 for radius in inner) >= 40,
                    "Hole differs in the distributed 3MF")
        lo, hi = ([op(p[i] for p in v) + matrix[9+i] for i in range(3)] for op in (min, max))
        require(all(a >= 5-1e-4 and b <= 345+1e-4 for a,b in zip(lo,hi)) and
                all(any(b[i]+4.999 <= lo[i] or hi[i]+4.999 <= a[i] for i in range(3)) for a,b in boxes),
                "Powder objects overlap or leave the build chamber")
        boxes.append((lo,hi))
    results.update(bore_mm=22, powder_objects=len(boxes), locked=u["locked_indivisible"])
    return results


def electronics(workspace, adjusted=False):
    folder, state, m, (loads, datum, fit), results = project(workspace, "e04", adjusted)
    require(abs(loads["load_n"] - 0.3924) < 1e-7 and
            all(abs(p["result"]["load_n"]-0.3924) < 1e-7 for p in loads["members"].values())
            and abs(fit["disassembly"]["load_kg"]-0.04)<1e-7 and fit["sampling"]["trials"]==1000,
            "The light load did not reach the actual engineering studies")
    ids = [f"part_{i:03}" for i in range(1,5)]
    require(set(m["part_processes"]) == set(ids) and
            abs(m["inputs"]["load_kg"]-0.04) < 1e-7 and
            abs(state["goal"]["load_kg"]-0.04)<1e-7 and
            set(m["part_processes"].values()) == {"fdm"}, "Ignored load or lost STEP body")
    require(set(datum["records"]) == set(ids[2:]) and (("G3" in results["failed"]) != adjusted)
            and (adjusted or any(ids[-1] in err for err in datum["errors"]))
            and datum["measured"] == sum(len(v["measurements"]) for v in datum["records"].values()),
            "Board and module datum evidence is incomplete")
    g4 = m["release_gates"][3]
    windows = g4["snap_windows"]
    require(len(windows) == g4["snap_features"] == 2 and g4["force_curves"] == 0 and
            windows == datum["snap_windows"] and windows == fit["disassembly"]["snap_windows"]
            and g4["snap_problems"] and not g4["snap_comfort_pass"], "Missing square hook warning")
    for i,w in enumerate(windows):
        require([w["part_id"],w["receiver_id"]] == [ids[1],ids[0]] and w["stroke"] == [0,0,-1]
                and w["flex"] == [1-i*2,0,0] and
                math.dist(w["root_mm"], [3.15 if i==0 else 86.85,30.,20.6]) < 1e-5
                and math.dist([w[k+"_mm"] for k in ["width","length","gap","lip_height","thickness",
                            "lip_length","required_flex"]],[10.,9.6,0.3,1.2,1.7,2.,0.9]) < 1e-5
                and w["side_gaps_mm"] == w["end_gaps_mm"] == [1.,1.], "Incorrect hook or window")
    results.update(snap_windows=windows)
    settings = m["inputs"]["settings"]
    changes = settings["geometry_changes"]
    require(set(changes) == set(ids[:2] + (ids[-1:] if adjusted else [])), "A sibling changed")
    if adjusted:
        box = m["geometry"][ids[-1]]
        require(abs(box["bounds_mm"][0][2]-9.92)<1e-5 and abs(box["volume_cm3"]-3.8808)<1e-5,
                "Module allowance did not change the finished body")
    panels = {}
    for name, side, area in zip(ids, ("base_panel","cover_panel"), (4620.,4898.)):
        wall = one(changes[name]["walls"])
        g = m["geometry"][name]
        require(state["process_plans"][name]["walls"] == [wall] and
                wall["form"] == side and wall["original_sha256"] != wall["finished_sha256"] and
                wall["panel_probes"] >= 100 and wall["before_mm"] == 2
                and abs(wall["after_mm"]-wall["before_mm"]) > 0.001
                and abs(wall["finished_volume_mm3"]-wall["original_volume_mm3"]
                        - (wall["after_mm"]-wall["before_mm"])*area) < 0.01
                and g["is_watertight"] and abs(g["volume_cm3"]*1000-wall["finished_volume_mm3"]) < 0.01,
                f"Panel does not match the edited STEP member {name}")
        panels[name] = {"wall_mm": round(wall["after_mm"],3), "probes": wall["panel_probes"]}
    for identifier, kind in m["part_processes"].items():
        if kind == "fdm":
            raw = (folder / "02_fdm" / (identifier + ".sbd")).read_bytes()
            proof = settings["fdm_previews"][identifier]
            require(sha256(raw).hexdigest() == proof["sha256"] and
                    struct.unpack_from("<II",raw,8) == (proof["layers"], proof["moves"]), "Wrong FDM stream")
    results.update(panels=panels, trial_passes=fit["sampling"]["passing_trials"])
    return results


def confirm_edits(case, output, before, after):
    from verify_controls import view
    mechanical = case == "mechanical"
    checks = ([(608,609,"23.950"), (610,611,"60.150")] if mechanical
              else [(614,615,"9.920")])
    for a,b,dimension in checks:
        initial,changed = view(output,a),view(output,b)
        require(dimension in initial["allowance_text"] and dimension in changed["allowance_text"]
                and "移除" in changed["btn_allowance"] and "确认" in initial["btn_allowance"],
                "The allowance was not applied through Studio")
    n = 2 if mechanical else 1
    require(f"{n} 件待确认" in view(output,"612a-mach-reconfirm" if mechanical else "617a-module-review")["lbl_ship_sub"]
            and before["revision"] != after["revision"] and before["parts"] == after["parts"] and
            "G3" in before["failed"] and "G3" not in after["failed"] and
            "G4" in after["failed"] and after["status"] == "draft", "Stale assignment, fit or datum gate")
    if mechanical:
        require(before["trial_passes"] < after["trial_passes"] < 1000 and "G5" in after["failed"],
                "Unmeasured fit improvement or hidden structural risk")
    else:
        for frame,key in [(157,"lbl_snap_window"),(158,"lbl_fit_contact_detail"),(616,"lbl_fit_contact_detail")]:
            text = view(output,frame)[key]
            require("2 处直角卡扣" in text and "0.90 mm" in text and "压入力待复核" in text,
                    "Window evidence missing from Studio")
        require(after["trial_passes"] == before["trial_passes"] == 0 and after["failed"] == ["G4"],
                "Correcting one module cannot clear other interferences")
    after["original_draft"] = before


def robot(workspace):
    original = workspace / "refs/adora-nano/adora_nano/adora_nano.urdf"
    file = one((workspace / "out/deliverables").glob("*/draft-*/files/07_assembly/robot/kinematics.json"))
    manifest = file.parents[2] / "manifest.json"
    m, reports, result = verify_inventory(manifest)
    require(m["inspection_only"] and not m["all_validated"] and
            all(f["category"] in ("assembly", "bom") for f in m["files"])
            and not any(u["deliverable_ready"] for u in m["units"]), "Inspection produced a machine job")
    result.update(read_robot(original, manifest))
    result["simulation_files"] = verify_copy(manifest, one((workspace / "out/simulation").glob("inspection-*/handoff.json")))
    acceptance = result["acceptance"]
    require(result["shoulder_spacing_mm"] == 460 and acceptance["checks"] == 32 and acceptance["failed"] == 10
            and acceptance["unverified"] == 11 and acceptance["purchases"] ==
            {"M3×8":{"required":78, "assigned":0}, "M2×6":{"required":18, "assigned":0}},
            "Adora brief was not applied to this control")
    fit = reports[2]
    require(len(fit["joint_tests"]) + len(fit["untested"]) == result["motion"]
            and ("G4" in result["failed"] or not fit["untested"]), "Missing motion evidence")
    result.update(failed_solids=len(m["release_gates"][4]["invalid_solids"]),
                  joints_tested=len(fit["joint_tests"]), untested=fit["untested"])
    return result


def mixed(workspace):
    folder, state, m, (loads, datum, fit), results = project(workspace, "mixed")
    kinds = ("fdm", "mold", "cnc", "sla", "sls_mjf", "standard_hardware")
    dimensions = [(48,25,6),(28,22,2.8),(35,24,8),(32,20,6),(28,20,10),(6,6,3)]
    names = [f"part_{i:03}" for i in range(1,7)]
    require(m["part_processes"] == dict(zip(names,kinds)) and len(m["units"]) == 6 and
            all(u["committed_count"] == u["total_count"] == 1 for u in m["units"]),
            "A purchased component or manufacturing assignment changed")
    for i, (part,size) in enumerate(zip(names,dimensions)):
        g = m["geometry"][part]
        require(math.dist(g["bounds_mm"][0],(i*66,0,0)) < 1e-5 and
                math.dist(g["bounds_mm"][1],(i*66+size[0],*size[1:])) < 1e-5 and
                abs(g["volume_cm3"]*1000 - math.prod(size)) < 0.001, f"Wrong STEP solid {part}")
    require(set(loads["members"]) == set(names[:-1]) and all(
            loads["members"][p]["process"] == k for p,k in zip(names[:-1],kinds)) and
            abs(loads["load_n"] - 1.962) < 1e-5, "Static analysis or purchased member scope differs")
    by_kind = Counter((v["category"],v["format"]) for v in m["files"])
    required = {
        "assembly": ("PDF","FIT","STRUCTURAL","DATUM"),
        "bom": ("CSV",),
        "fdm": ("SBD1","BEADS","GCODE","GCODE_3MF"),
        "mold": ("FILL","THERMAL","STEP","STL","MESHBIN","JSON","PDF","MARKDOWN","HTML"),
        "cnc": ("FEATURES","PDF","STEP","MARKDOWN"),
        "sla": ("STL","SLD1","CTB","JSON","JSON"),
        "sls_mjf": ("MARKDOWN","3MF")
    }
    require(by_kind == Counter((k,f) for k,fs in required.items() for f in fs) and
            all(v["validated"] for v in m["files"]) and m["total_files"] == 29, "Process inventory differs")
    process = m["release_gates"][4]
    require(results["failed"] == ["G4","G5"] and one(process["sla_review"])["part_id"] == names[3] and
            not fit["sampling"]["trials"] and not fit["fit"]["pairs"] and not process["mold_review"]
            and not process["mold_missing_source_step"] and not process["mold_missing_gate"] and
            not process["preview_conflicts"] and not datum["errors"], "Wrong blockers or unexpected gate")
    settings = m["inputs"]["settings"]
    require(set(state["print_proofs"]) == {names[0],names[3]} and
            set(settings["fdm_previews"]) == {names[0]} and set(settings["sla_previews"]) == {names[3]} and
            set(settings["fill_jobs"]) == {names[1]}, "A process preview was lost or leaked to a sibling")
    for prefix,ext,proof in (("02_fdm","sbd","fdm_previews"), ("05_sla","sld","sla_previews")):
        part = one(settings[proof].keys())
        data = (folder / prefix / f"{part}.{ext}").read_bytes()
        require(sha256(data).hexdigest() == settings[proof][part]["sha256"] ==
                state["print_proofs"][part]["sha256"], f"Changed {prefix} job")
    with zipfile.ZipFile(folder / "02_fdm/part_001.gcode.3mf") as z:
        require(z.read("Metadata/plate_1.gcode") == (folder/"02_fdm/part_001.gcode").read_bytes(), "G-code changed")
    with zipfile.ZipFile(one(folder.glob("06_sls_mjf/*.3mf"))) as z:
        item = one(json.loads(z.read("Metadata/print_profile.json"))["placements"])
        require(item["part_id"] == names[4] and item["material"] == "PA12-GF", "Powder membership changed")
    g = read(folder / "03_mold/part_002_fill.json")
    cnc = read(folder / "04_cnc/part_003_features.json")
    require(g["part_id"] == names[1] and g["layout"]["selected"] == 1 and
            cnc["part_id"] == names[2] and cnc["step_matches_part"] and
            g["tooling_cny"] == Decimal(results["tooling_cny"]) and
            abs(g["amortized_unit_cny"] - one(u for u in m["units"] if u["process"]=="mold")["unit_cost_cny"]) < 1e-6,
            "Molded and milled parts or tooling costs disagree")
    with (folder / "01_bom/procurement_bom.csv").open(encoding="utf-8-sig") as file:
        order = {row["process"]:row for row in csv.DictReader(file)}
    require(order[kinds[-1]]["part_ids"] == names[-1] and
            order[kinds[-1]]["material"] == "Item part_006 · QA spacer 6x6x3 POM" and
            settings["purchase_specs"] == {names[-1]: "QA spacer 6x6x3 POM"} and
            float(order["mold"]["qty_5000_cny"]) > 1.9*g["tooling_cny"]/5000 and
            settings["quotes"][names[1]]["mold_capacity"] == 3000, "Purchase or mold replacement omitted")
    results.update(purchased=names[-1], prices={k:v["current_unit_cny"] for k,v in order.items()},
                   tool_sets_at_5000=2, gate=g["layout"]["selected"])
    return results


def beam(workspace, output):
    """Check picked boundaries, governing stress, geometry and plate orientation."""
    project_dir = workspace / "projects/beam.solidproj"
    state = read(project_dir / "project.json")["workspace_revision"]["engineering"]
    root = one(project_dir.glob("04_ship/*/files"))
    manifest, (study, _, _), results = verify_inventory(root / "manifest.json")
    require(results["passed"] == 8 and manifest["all_validated"] and
            manifest["part_processes"] == {"beam":"fdm"} and not manifest["pending_parts"], "Unverified beam")
    limit = state["boundaries"]["beam"]
    check = study["members"]["beam"]["result"]
    require(study["mechanical_by_part"]["beam"]["boundary"] == limit and
            limit["fdm_orientation_deg"] == 90 and limit["force_axis"] == check["load_axis"] == "-z" and
            check["load_n"] == 4.905 and check["deflection_limit_mm"] == limit["max_deflection_mm"] ==
            check["target_fos"] == 2 and check["max_disp_mm"] <= 2 and check["verdict"] == "PASS",
            "Wrong case or limit on the approved design")
    for role, key, end, indices in [("fixed","fixed_end",0,(10,11)),("loaded","load_face",80,(6,7))]:
        pick = limit[role]
        x, y, z = pick["point_mm"]
        require(pick["kind"] == "pick" and pick["face"] in indices and
                check[key] == "triangle:"+str(pick["face"]) and x == end and 0<y<14 and 0<z<5.401,
                f"{role} patch is off the approved beam")
    layer = check["layer_model"]
    sx, _, _, xy, _, zx = layer["stress_mpa"]
    traction = math.sqrt(sx*sx + 3*(xy*xy + zx*zx))
    fos = min(55./check["max_von_mises_mpa"], 55.*0.42/traction)
    require(check["material_id"]=="petg_cf" and check["yield_mpa"]==55 and
            layer["orientation_deg"]==90 and layer["build_axis"]==0 and layer["strength_ratio"]==0.42 and
            layer["modulus_ratio"]==layer["shear_ratio"]==0.58 and
            abs(layer["max_traction_mpa"]-traction)<1e-7 and fos>=2 and abs(fos-check["min_fos"])<1e-7 and
            check["pcg_residual"]<=1e-5 and check["fixed_node_count"]==check["loaded_node_count"]==12,
            "Layer strength, support nodes or governing stress does not agree")
    wall = one(state["process_plans"]["beam"]["walls"])
    geom = manifest["geometry"]["beam"]
    require(geom["is_watertight"] and geom["slice_mesh_sha256"]==wall["finished_sha256"]==check["geometry_sha256"]
            and wall["before_mm"]==4 and abs(wall["after_mm"]-5.4)<1e-5 and
            abs(geom["volume_cm3"]*1000-80*14*5.4)<0.001 and geom["bounds_mm"][1]==[80,14,wall["after_mm"]],
            "The approved thickness differs from the solver or slice")
    packet = root/"02_fdm"
    with zipfile.ZipFile(packet/"beam.gcode.3mf") as plate:
        bed = json.loads(plate.read("Metadata/plate_1.json"))
        code = plate.read("Metadata/plate_1.gcode")
    raw = (packet/"beam.sbd").read_bytes()
    proof = state["print_proofs"]["beam"]
    x1,y1,x2,y2 = bed["bbox_all"]
    require(abs((x2-x1)-5.4)<0.00001 and abs(y2-y1-14)<0.00001 and
            code == (packet/"beam.gcode").read_bytes() and sha256(raw).hexdigest()==proof["sha256"]
            and code.count(b"; CHANGE_LAYER")==proof["layers"]==400, "Wrong upright slice")
    def controls(frame):
        return {i["id"]:i for i in read(one(output.glob(str(frame)+"-*.ui.json")))}
    first, conflict, facing, recovered = map(controls, [202, "202a", "202b", 203])
    require(conflict["btn_wall_loaded"]["name"] == "施力 #2"
            and "固定面和受力面重叠" in conflict["lbl_status_left"]["name"]
            and conflict["btn_review_cta"]["name"] == conflict["btn_wall_apply"]["name"] == "复算当前实体"
            and "需要重新校核" in conflict["lbl_review_summary"]["name"],
            "An overlapping boundary kept the previous wall result")
    require(facing["btn_wall_loaded"]["name"] == "施力 点选中"
            and all(frame["btn_wall_fixed"]["name"] == "固定 #11" for frame in (first, conflict, facing, recovered))
            and recovered["btn_wall_loaded"]["name"] in ("施力 #6", "施力 #7"),
            "Reselecting the free end changed the fixed patch or missed the opposite surface")
    flat, rejected, upright = map(controls, [204,206,207])
    require(flat["btn_wall_angle"]["name"]=="FDM 0°" and upright["btn_wall_angle"]["name"]=="FDM 90°"
            and "禁止应用" in rejected["btn_wall_apply"]["name"] and "SLA" in rejected["lbl_review_summary"]["name"] and
            f'{check["max_disp_mm"]:.3f} mm' in upright["lbl_review_summary"]["name"] and
            f"{fos:.2f}×" in upright["lbl_review_summary"]["name"], "Unexpected wall verdict")
    used = "btn_ship_dispatch_print"
    require(controls(209)[used]["disabled"] and not controls(210)[used]["disabled"] and
            controls(212)[used]["disabled"] and "设计已更改" in controls(212)["lbl_ship_sub"]["name"],
            "An obsolete revision can still be dispatched")
    results.update(fos=fos, displacement_mm=check["max_disp_mm"], load_n=check["load_n"], layers=proof["layers"],
                   fixed=check["fixed_end"], loaded=check["load_face"], ticket_withdrawn=True,
                   orientation=layer["orientation_deg"], thickness_mm=wall["after_mm"], original_mm=wall["before_mm"])
    return results
