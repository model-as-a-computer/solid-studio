"""Validate persisted MCP responses against outcomes, including the exact issued plate."""

import json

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
    calls = data["exchanges"]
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
    return observations
