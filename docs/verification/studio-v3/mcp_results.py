"""Validate persisted MCP responses against outcomes, including the exact issued plate."""

import base64
import hashlib
import json
import math
from pathlib import Path
import runpy
import struct

# Each expression is a path into structuredContent. A trailing # means collection size.
EXPECT = {
    "brief_ingest": ("inspection_only", True),
    "project_new": ("project.signed_off", False),
    "zones_update": ("preserved_mount_locked", True),
    "explore_pareto": ("candidates.#", 4),
    "proposal_review": ("proposal.ghost_enabled", True),
    "dfm_inspect": ("dfm.action_required.#", 2),
    "dfm_apply_decision": ("dfm.action_required.#", 1),
    "bom_switch_process": ("bom.total_inserts", 96),
    "zoom_navigate": ("zoom.current_level", "l3_part"),
    "moldflow_run_fast": ("moldflow.candidate_id", "G1"),
    "moldflow_verify_3d_batch": ("case_status", "review_templates_only"),
    "moldflow_solve_native_3d": ("reconciliation_3d.executed_now", False),
    "viewport_control": ("viewport.projection", "ortho"),
    "deliver_export_pack": ("manifest.reference_only", True),
    "project_status": ("status.delivery_stale", True),
    "fs_write": ("entry.size_bytes", 11),
    "fs_read": ("file.content", "说明 · 1"),
    "fs_move_or_copy": ("entry.path", "01_brief/moved.txt"),
    "fs_delete": ("result.recoverable", True),
    "fs_import_asset": ("entry.stage", "brief"),
    "fs_list": ("count", 2),
    "project_save": ("project.dirty", False),
    "project_save_as": ("project.signed_off", False),
    "project_close": ("closed.closed_project_name", ["Copy", "Sample"]),
    "project_load": ("integrity.all_verified", True),
    "project_lifecycle_op": ("chat_turn_count", 1),
    "cad_import_step": ("part_count", 4),
    "occt_apply_dfm_edit": ("occt_result.brep_check_passed", True),
    "cad_apply_dfm_brep": ("roundtrip_reread_ok", True),
    "cad_load_assembly": ("assembly.parts.#", 2),
    "assembly_peel_explode": ("peeled_part_ids.0", "Arm"),
    "assembly_set_color_code": ("mode", "progress"),
    "node_explore_options": ("part.metrics.tri_count", 12),
    "assembly_group_atomic": ("unit.locked_indivisible", True),
    "node_commit_decision": ("units.0.committed_count", 2),
    "printer_list_devices": ("count", 1),
    "printer_slice_plate": ("plate_manifest.review_only", True),
    "fab_slice_beads": ("beads_size_bytes", "positive"),
    "deliver_by_atomic_units": ("status", "draft"),
    "export_process_deliverables": ("all_validated", False),
    "assembly_optimize_process_mix": ("batch_qty", 50),
    "assembly_evaluate_dfm_delta": ("applied_count", 0),
    "octos_optimize_design": ("plans.#", 3),
    "mdo_recommend_process_mix": ("dim_labels.#", 6),
    "datum_lock_and_offset": ("datum_count", 1),
    "assembly_verify_deformed_fit": ("pair_count", 1),
    "assembly_monte_carlo_yield": ("trials", 1000),
    "assembly_simulate_contact_fit": ("frame_count", 26),
    "drawing_export_iso_2d_pdf": ("valid_pdf_header", True),
    "moldflow_drag_gate": ("candidate_metrics.#", 4),
    "mold_material_library": ("total_catalog_count", 50),
    "mold_analyze_demold": ("tri_count", 12),
    "mold_simulate_dfm_morph": ("geometry_verified", True),
    "cnc_analyze_toolpath": ("toolpath_preview_only", True),
    "sla_analyze_orientation": ("options.#", 3),
    "mold_simulate_packing_cooling": ("solver_backend", "rust_fvm_3d_tool_paths"),
    "mold_simulate_warpage_fea": ("node_count", "positive"),
    "mold_verify_undercut_ejector": ("bvh_node_count", "positive"),
    "fea_analyze_load": ("loaded_node_count", "positive"),
    "fea_compare_materials": ("rows.#", 5),
    "fea_size_wall_anisotropic": ("dial_gauge_deflection_mm", "positive"),
    "sla_slice_tiles": ("sliced_layer_count", "positive"),
    "printer_dispatch_job": ("effective_mode", "virtual_queue"),
    "printer_send_and_start": ("job_status.state", "Printing"),
    "printer_control_status": ("job_status.state", ["Paused", "Printing", "Completed", "Completed"]),
}


def require(test, text):
    if not test:
        raise ValueError(text)


def check(data, manifest, manifest_digest):
    """Check both the retained session and the offline copy."""
    calls = data["exchanges"][:data["trials_begin"]]
    names = [t["name"] for t in data["tools"]]
    require(data["server"]["serverInfo"] == {"name": "solid-mcp", "version": "3.0.0"}
            and len(names) == len(EXPECT) == 65 and set(names) == EXPECT.keys(), "Unexpected MCP registry")
    accepted, refused, observations = {}, {}, []
    for i, item in enumerate(calls, 3):
        tool = item["tool"]
        value = item["result"]
        require(tool in names and item["id"] == i, f"Wrong RPC record at {i}")
        if item["rejected"]:
            refused.setdefault(tool, []).append(value)
            reason = value["error_code"] if isinstance(value, dict) else value
            observations.append(["Reason", reason])
            continue
        path, expected = EXPECT[tool]
        prior = accepted.setdefault(tool, [])
        if isinstance(expected, list):
            expected = expected[len(prior)]
        prior.append(item)
        for key in path.split("."):
            value = len(value) if key == "#" else value[int(key) if key.isnumeric() else key]
        if expected == "positive":
            require(type(value) in (float, int) and value > 0, f"{tool} returned no {path}")
        else:
            require(type(value) is type(expected) and value == expected, f"{tool} returned {path} = {value}")
        observations.append([path, value])
    require(accepted.keys() == EXPECT.keys(), "Missing successful MCP exercise")
    require({k: len(rows) for k, rows in accepted.items() if len(rows) != 1} == {
        "project_save": 2, "project_close": 2, "project_lifecycle_op": 2, "printer_control_status": 4},
        "Unexpected tool count")
    require({k: len(rows) for k, rows in refused.items()} == {
        "fs_read": 1, "moldflow_drag_gate": 1, "printer_dispatch_job": 2, "printer_send_and_start": 1,
        "fs_write": 9, "fs_import_asset": 1, "deliver_export_pack": 1, "project_lifecycle_op": 3,
        "project_save_as": 1}, "Missing refusal checks")
    protection = data["protection"]
    require(protection["checked_paths"] > 0 and protection["before"] == protection["after"]
            and len(protection["before"]) == 64 and protection["corrupt_history_unchanged"] is True,
            "The denied calls changed the isolated project or adjacent directory")
    protected = ["Project.json", "Agent_Log/review.jsonl", ".Trash/review.txt", "Snapshots/review.txt",
                 ".Studio-Saving", "Chat_History.json", "Studio_UI.json", "04_Ship/Signoff_8gates.json"]
    writes = [item["arguments"]["rel_path"] for item in calls if item["tool"] == "fs_write" and item["rejected"]]
    require(writes == protected + ["01_brief/missing.txt"], "Missing managed names or dangling link")
    for path, result in zip(protected, refused["fs_write"]):
        require(result["error_code"] == "sandbox_violation" and "internal control path" in result["message"]
                and path in result["message"], f"Wrong refusal for {path}")
    require("Linked or special entry" in refused["fs_write"][-1]["message"]
            and "files inside a project" in refused["project_save_as"][0]["message"]
            and "Cannot parse chat history" in refused["project_lifecycle_op"][-1], "Wrong project error")
    ungranted = [item for item in calls if item["rejected"] and any(
        isinstance(arg, str) and arg.startswith("$UNGRANTED") for arg in item["arguments"].values())]
    require([item["tool"] for item in ungranted] ==
            ["fs_import_asset", "deliver_export_pack", "project_lifecycle_op", "project_lifecycle_op"]
            and all(item["result"]["error_code"] == "sandbox_violation" and
                    "outside the configured workspace" in item["result"]["message"] for item in ungranted),
            "The read, output or lifecycle request reached an unapproved folder")

    require("max_bytes" in refused["fs_read"][0] and "gate_index" in refused["moldflow_drag_gate"][0]
            and "Missing package manifest" in refused["printer_dispatch_job"][0]
            and "plate profile" in refused["printer_dispatch_job"][1]
            and refused["printer_send_and_start"][0]["error_code"] == "confirmation_required",
            "Unexpected reason for refusing an MCP request")

    def result(name, index=0):
        return accepted[name][index]["result"]

    study = result("node_explore_options")["study"]
    require(study["part_id"] == "Arm" and study["batch_qty"] == 50 and study["budget_basis"] == "member"
            and len(study["processes"]) == 5 and {p["process"] for p in study["processes"]}
            == {"fdm", "mold", "cnc", "sla", "sls_mjf"}
            and all(p["unit_cost_cny"] > 0 and p["next_check"] for p in study["processes"]),
            "Expected a five-process trial on the selected Arm member")
    first, last = (result("project_save", i)["project"] for i in (0, 1))
    branch = result("project_save_as")["project"]
    require([s["label"] for s in last["snapshots"]] == ["first", "second"]
            and last["snapshots"][:1] == first["snapshots"]
            and last["project_id"] == first["project_id"] != branch["project_id"] and branch["delivery_stale"],
            "Branch or snapshot identity lost")
    require(result("project_lifecycle_op", 1)["chat_turns"] == result("project_lifecycle_op")["chat_turns"]
            and result("project_lifecycle_op")["chat_turns"][0]["content"] == result("fs_read")["file"]["content"],
            "Saved chat differs from the note")
    require(result("explore_pareto")["batch_volume"] == 500 and result("dfm_inspect")["dfm"]["batch_volume"] == 200
            and not result("deliver_export_pack")["manifest"]["all_gates_passed"], "Unexpected reference approval")
    step = result("cad_apply_dfm_brep")
    require(step["valid_solid"] and step["after_volume_cm3"] > step["before_volume_cm3"], "STEP edit missing")
    require(result("export_process_deliverables")["fdm_gcode_count"] == 2
            and result("printer_slice_plate")["plate_manifest"]["part_count"] == 2
            and result("node_commit_decision")["updated_part_ids"] == ["Base", "Arm"], "Incomplete group")
    gate = result("moldflow_drag_gate")["layout"]["gates"][1][0]
    require(gate["face"] == 0 and gate["point_mm"] == [32, 18, 0], "Surface gate moved to the wrong face")
    require(not result("moldflow_drag_gate")["verified_volume_solve"]
            and not result("mold_simulate_packing_cooling")["openfoam_native_ran"]
            and result("mold_simulate_warpage_fea")["pcg_residual"] <= 1e-5, "Solver checks disagree")
    masks = result("sla_slice_tiles")
    require(masks["sliced_layer_count"] == masks["physical_layer_count"], "Incomplete layer stack")
    for name in ("printer_dispatch_job", "printer_send_and_start"):
        args = accepted[name][0]["arguments"]
        require(args["revision"] == manifest["revision"] and args["manifest_sha256"] == manifest_digest,
                "The job does not reference the desktop receipt")
    job = result("printer_dispatch_job")
    completed = result("printer_control_status", -1)["job_status"]
    gcode, = [item for item in manifest["files"] if item["format"] == "GCODE"]
    require(manifest["all_validated"] and manifest["release_gates_passed"] == 8
            and not job["endpoint_reachable"] and job["file_sha256"] == gcode["sha256"]
            and completed["current_layer"] == completed["total_layers"] == job["layer_count"] == 60,
            "Virtual printer did not finish the reviewed bore")
    extra, _ = check_trials(data)
    other, _ = assembly_studies(data)
    return observations + extra + other


def assembly_studies(data):
    return runpy.run_path(str(Path(__file__).with_name("member_studies.py")))["check"](data)


def trial_files(data):
    """Recompute imported file, STL set and URDF identities for the downloadable inputs."""
    expected = ["coupling.stl", "sleeves.3mf", "slides.urdf", "array.step", "spacers", "visor.stl",
                "coupling.stl", "coupling.stl"]
    paths = set(expected) - {"spacers"} | {"spacers/left_shoulder.stl", "spacers/m02.stl"}
    raw = data["trial_inputs"]
    require(set(raw) == paths, "Unexpected trial file names")
    files = {k:base64.b64decode(raw[k], validate=True) for k in sorted(paths)}
    require(all(0 < len(b) < 100_000 for b in files.values()), "Unexpected trial file size")
    ids = {k:hashlib.sha256(v).hexdigest() for k,v in files.items()}
    ids["slides.urdf"] = hashlib.sha256(b"solid-urdf-visuals-v1" + ids["slides.urdf"].encode()).hexdigest()
    folder = hashlib.sha256(b"solid-stl-dir-v1")
    for name in ["left_shoulder.stl", "m02.stl"]:
        folder.update(struct.pack("<Q",len(name)) + name.encode() + ids["spacers/" + name].encode())
    ids["spacers"] = folder.hexdigest()
    loaded = [row["result"]["assembly"] for row in data["exchanges"][data["trials_begin"]:data["studies_begin"]]
              if row["tool"] == "cad_load_assembly"]
    require(len(loaded) == len(expected)
            and all(model["loaded_source_sha256"] == ids[name] and model["source_path"].endswith("/" + name)
                    for name,model in zip(expected,loaded)), "Downloaded file differs from recorded import")
    return files


def check_trials(data):
    """Reconstruct inlet geometry, prices, constraints and assignment from retained replies."""
    trial_files(data)
    index = data["trials_begin"]
    observations, designs, digests = [], [], set()
    routes = {"fdm", "mold", "cnc", "sla", "sls_mjf"}

    def read_call(name, field=None, refusal=None):
        nonlocal index
        call = data["exchanges"][index]
        require(call["id"] == index + 3 and call["tool"] == name and call["rejected"] is bool(refusal),
                f"Unexpected trial call #{index + 3} for {name}")
        index += 1
        output = call["result"]
        if refusal:
            reason = output["message"] if isinstance(output, dict) else output
            require(refusal in reason, f"{name} failed for a different reason")
            observations.append(["Reason", reason])
            return
        value = output
        for term in field.split("."):
            value = value[term]
        observations.append([field, value])
        return output

    fresh = read_call("project_new", "project.template")["project"]
    st = fresh["studio_state"]
    require(fresh["template"] == "blank" and not fresh["signed_off"] and not st["gates"]
            and not st["zones"] and not st["candidates"] and not st["brief"]["intent_text"]
            and len(fresh["manifest_entries"]) == 4 and not any(
                text in entry["display_title"] + entry["display_sub"]
                for entry in fresh["manifest_entries"] for text in ["460 mm", "双臂", "热熔螺母", "签核证书"]),
            "A new project inherited reference state")
    read_call("printer_slice_plate", refusal="Load a CAD design")
    read_call("zones_update", refusal="cad_load_assembly")
    specimens = [("stl", 1, [26,22,5.5]), ("3mf", 2, [96,22,5.5]), ("urdf", 3, [0,0,0]),
                 ("step", 4, [98,101,28]), ("stl_dir", 2, [20,10.5,3]), ("stl", 1, [20,15,5]),
                 ("stl", 1, [260,220,55]), ("stl", 1, [26,22,5.5])]
    for n, (fmt, count, center) in enumerate(specimens):
        model = read_call("cad_load_assembly", "assembly.assembly_name")["assembly"]
        parts, summary = model["parts"], model["rollup"]
        ids = [p["part_id"] for p in parts]
        require(model["source_format"] == fmt and len(set(ids)) == len(parts) == count
                and model["batch_qty"] == 200 and summary["pending_parts"] == count
                and summary["committed_parts"] == 0, "The model or its initial state is wrong")
        samples = []
        for part in parts:
            member = part["part_id"]
            metrics = part["metrics"]
            digest = metrics["mesh_sha256"]
            digests.add(digest)
            points = base64.b64decode(data["trial_meshes"][digest], validate=True)
            require(0 < len(points) == metrics["tri_count"] * 36 <= 4096 * 36
                    and hashlib.sha256(points).hexdigest() == digest, f"Trial geometry mismatch for {member}")
            axes = list(zip(*struct.iter_unpack("<3f", points)))
            require(all(math.isfinite(v) for axis in axes for v in axis)
                    and [min(axis) for axis in axes] == metrics["bbox_min_mm"]
                    and [max(axis) for axis in axes] == metrics["bbox_max_mm"]
                    and [max(axis)-min(axis) for axis in axes] == metrics["bbox_size_mm"],
                    f"Instance bounds mismatch for {member}")
            center_mm = [(min(axis)+max(axis))/2 for axis in axes]
            for qty in ([20, 200, 2000, 5000] if n == 0 else [200]):
                result = read_call("node_explore_options", "part.part_id")
                study = result["study"]
                rows = {p["process"]: p for p in study["processes"]}
                raw = result["part"]
                require(study["batch_qty"] == qty and study["part_id"] == member == raw["part_id"]
                        and study["assignment_members"] == [member] and not study["shared_tooling"]
                        and raw["decision_state"] == "pending" and raw["metrics"] == metrics
                        and raw["assigned_process"] == study["assigned"] == part["assigned_process"]
                        and len(study["processes"]) == 5 and rows.keys() == routes, "A trial lost its member")
                reasons = {k for k, v in rows.items() if v["geometry_block"]}
                expected = {"fdm","sla"} if member=="left_shoulder" else (
                    routes if n==5 else {"fdm","sla","sls_mjf"} if n==6 else set())
                require(reasons == expected, f"Unexpected geometry limits on {member} in {fmt}")
                if n == 5:
                    require(study["budget_basis"] == "solid_stock" and study["estimated_volume_cm3"] == 12
                            and not raw["options"] and not part["options"] and summary["unpriced_part_ids"] == [member]
                            and summary["total_unit_cost_cny"] == 0, "The open visor received a production price")
                else:
                    require(study["budget_basis"] == "member" and not summary.get("unpriced_part_ids")
                            and metrics["is_watertight"] and study["estimated_volume_cm3"] == metrics["volume_cm3"],
                            "The imported solid was replaced with a proxy")
                for k, row in rows.items():
                    cost = row["unit_cost_cny"]
                    delta = row["difference_per_piece_cny"]
                    require(cost > 0 and round(cost*qty,2)==row["batch_cost_cny"] and row["next_check"]
                            and row["assigned"] == (k == study["assigned"])
                            and (row["tooling_included_cny"] > 0) == (k=="mold")
                            and (delta is None if n==5 else
                                 delta == round(cost-rows[study["assigned"]]["unit_cost_cny"],2)),
                            f"Bad trial price on {member} at {qty}")
                samples.append(dict(study=study, size_mm=metrics["bbox_size_mm"],
                                    mesh_sha256=digest, center_mm=center_mm,
                                    rpc=data["exchanges"][index-1]["id"]))
        require(samples[-1]["center_mm"] == center, "An anchor was not on the selected instance")
        if n == 1:
            read_call("node_explore_options", refusal="Part 'coupling' not found")
            require([p["display_name"] for p in parts] == ["导套","导套"] and
                    [p["metrics"]["bbox_min_mm"][0] for p in parts] == [0,70],
                    "Lost repeated 3MF identity or placement")
        if n == 4:
            read_call("moldflow_run_fast", refusal="Select an M02 example explicitly")
            flow = read_call("moldflow_drag_gate", "part_id")
            require(flow["part_id"] == "m02" and not flow["verified_volume_solve"] and "drag_result" not in flow
                    and flow["mesh_sha256"] == parts[ids.index("m02")]["metrics"]["mesh_sha256"],
                    "The geometry named m02 was shadowed by the historical study")
        zone = read_call("zones_update", "anchor")
        current = zone["zones"]
        require(len(current) == 1 and current[0]["world_pos_mm"] == center
                and current[0]["part_ids"] == [ids[-1]] and current[0]["anchor"] == f"@fixture{n}"
                and not zone["locked"] and "preserved_mount_locked" not in zone, "Cross-design zone leakage")
        state = read_call("project_status", "status.batch_volume")["status"]
        require(state["open"] and state["delivery_stale"] and state["batch_volume"] == 200
                and state["unit_tco_cny"] == (None if n==5 else summary["total_unit_cost_cny"]),
                "A what-if trial changed the project batch, price or release status")
        designs.append(dict(name=model["assembly_name"], source_format=fmt, trials=samples,
                            file=model["source_path"].rsplit("/", 1)[-1],
                            center_mm=center, unit_cny=state["unit_tco_cny"]))

    require(index == data["studies_begin"] and designs[0]["trials"][1]["study"] == designs[-1]["trials"][0]["study"],
            "Failure to restore the same millimetre-scale quote after a scale change")
    require(digests == set(data["trial_meshes"]), "Unexpected mesh in trial data")
    prices = designs[0]["trials"]
    tools = [next(q["tooling_included_cny"] for q in item["study"]["processes"]
                  if q["process"]=="mold") for item in prices]
    require(tools == [30456,30456,30456,60912] and prices[1]["size_mm"] == [52,44,11]
            and designs[-2]["trials"][0]["size_mm"] == [520,440,110], "Unexpected physical size or mold sets")
    return observations, designs
