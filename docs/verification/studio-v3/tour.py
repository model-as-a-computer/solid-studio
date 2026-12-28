"""Choose one actual desktop frame per task and link it to the full session."""

import html
import json
from pathlib import Path
import re


# Every marker must match exactly one frame in the named scenario.
STOPS = {
    "hub": ("236", "Start at the project Hub. Open the sample, save a copy and find a seventh project on the second page. Search accepts its folder name too."),
    "intake": ("298", "Confirm the input scale for STL, then page through all 40 separate bodies. Replacing a file at the same path must change the displayed revision."),
    "folder": ("441", "Load an STL folder using centimetres, save it and reopen the 5,000-unit branch. Both bodies retain the original physical scale."),
    "references": ("404", "Inspect workbook quantities and the linked STEP evidence. Detach and undo a reference, then reopen it from the saved project."),
    "association": ("98", "Compare the selected STEP body with the mesh. Reject the unrelated solid before using the matching body for cavity work."),
    "files": ("366", "Open a named snapshot, restore it and try undo and redo. Save a separate branch, then return to the original project."),
    "quit": ("113", "Edit the batch and request an exit. The first prompt allows cancellation. The second tests discarding the unsaved edit."),
    "reconnect": ("378", "Disconnect the engineering worker. Retry after restoring it and check that the saved quantity matches the active document."),
    "migration": ("421", "Resolve conflicting fields before saving a legacy robot project into a new branch. Keep the original for comparison."),
    "goals": ("468", "Read the project intent in both languages. Confirm the allowed processes and protected part, then undo and restore the choice."),
    "camera": ("510", "Use the view cube and orthographic projection. Pick through the bore, change sides and check that reopening restores the camera."),
    "inspection": ("486", "Focus on the selected component, inspect a section and return to the assembly. Compare manual focus with following an engineering review."),
    "section": ("506", "Check the three section axes and move the cut plane. The restored project shows the saved X position."),
    "surface": ("483", "Choose a face, place an annotation and inspect spatial constraints. The stage shortcuts retain the same selected region."),
    "annotation": ("344", "Review the allowance and the protected interface. Reopen the part to see the note and edited feature at their saved locations."),
    "document": ("09b", "Protect a feature and assign manufacturing routes. Check the branch drawings and verify that the protected region survives the geometry edit."),
    "prompts": ("275", "Try a negation and a question before asking for a change. Inspect the proposed action, decline or accept it, then undo the result."),
    "compact": ("444", "Compare both side panels with the expanded viewport. Resize across the layout thresholds and inspect the engineering controls and chart."),
    "rows": ("261", "Page through units, filter the members and change their ranking. The selection follows component identity when a row changes position."),
    "group": ("105", "Lock a group, undo and redo the operation, then choose a shared powder route. Check the same membership after Save As."),
    "quotes": ("652", "Open Process quotes from the toolbar. Compare unit costs, totals and included tooling at four quantities. Copy the five rows, reject zero and restore the project quantity."),
    "compare": ("643", "Compare cost, tooling and next steps across five processes on one through-bore plate. Return to the filament preview and verify that the saved assignment still awaits approval."),
    "trade": ("28", "Compare the lower-cost option with the stiffness plan. Check the load and target budget before applying the proposed mix."),
    "explore": ("330a", "Vary the load and review material and budget constraints. The purchase candidate and the feasible manufacturing mix are separate decisions."),
    "oversize": ("72", "A 270 mm peer blocks the group on the filament and resin beds. Unlocking the 200 mm part restores the options it can use independently."),
    "oversized": ("630", "Retry a 300 mm part on the 256 mm filament bed. The warning must retain both dimensions after the second attempt."),
    "stages": ("218", "Change the active manufacturing process. Compare the mold overlay, cutter setup, resin stack, powder tray and layer playback."),
    "mold": ("46a", "Compare four gate layouts, move one gate and inspect flow fronts and pressure. Switch the cooling layout and check the sink warning."),
    "study": ("388", "Play the archived M02 temperature and pressure fields. Compare the topology report and incoming references before relying on the estimate."),
    "gate_chat": ("523", "Preview a proposed gate move and inspect the selected face. Undo and redo it, then review weld lines, vents and estimated price."),
    "morph": ("94", "Compare the original part with its shell and opening. Measure the draft and fillet on the edited geometry before reviewing the revised cavity."),
    "milling": ("570", "Compare three-axis and five-axis access. Preserve the corner first, then choose a radius and inspect its feature and setup sheet."),
    "milling_bores": ("573", "Inspect each bore separately. Different approach directions can change which faces the cutter and holder reach."),
    "milling_holder": ("579", "Look at the deep bore. A cutter can reach a surface while the holder collides. The machine setup stays in review."),
    "load": ("208", "Select distinct fixture and load faces, rotate the beam and change its thickness to 5.4 mm. A later input change withdraws the local pass."),
    "fit": ("39", "Compare the nominal and manufactured surfaces, apply the measured adjustment and verify undo, redo and save."),
    "overlap": ("25", "Review a package with overlapping geometry. The interface and motion evidence shows why this assembly cannot be issued."),
    "motion_clip": ("346", "Step through insertion and withdrawal. Compare the modeled force curve with the interference visible on the rigid path."),
    "motion_joint": ("352", "Sweep the hinge through intermediate angles. The contact check catches an obstruction between the endpoint poses."),
    "tabs_fdm": ("tabs-fdm-limit", "Inspect the filament wall limit. Change the sizing controls, inspect the datum and compare the trial and fit views before saving."),
    "tabs_mold": ("tabs-mold-edit", "Review a molded wall edit and the reference shape. Follow the selected member into datum, fit and delivery review."),
    "tabs_cnc": ("tabs-cnc-datum", "Check the machining wall and datum choices. Confirm that the fit review still refers to the selected CNC component."),
    "tabs_sla": ("tabs-sla-reference", "Compare the resin wall proposal with the source, then switch between datum, fit and delivery without changing members."),
    "tabs_sls": ("tabs-sls-fit", "Review a powder part through wall, datum and fit, then inspect the saved process choice."),
    "presets": ("65", "Compare quick and fine filament presets and inspect the nozzle setting. Check the chosen profile again inside the exported plate."),
    "fdm": ("529", "Follow the compensated bore from verified filament paths to a 60-layer virtual job. Pause, inspect the guide, resume and stop the simulation."),
    "wrist": ("628a", "Section the blocked wrist, then switch to a closed finger. Stop a preview and check the fine layer height using the actual extrusion Z coordinate."),
    "resin": ("75", "Read the highest-area layer and inspect drainage. Compare the tilted and flat poses and switch between laser hatches and mask exposure."),
    "powder": ("54", "Choose PA12 and glass-filled powder on separate members. Review tray placement and the refusal to lock members with incompatible grades."),
    "sealed": ("60", "A sealed cavity traps powder. Inspect the tray and confirm that neither confirmation control changes the saved decision."),
    "guide": ("600", "Start at the guide base, check the common origin and select sibling members. Compare their assembly sequence with the generated PDF."),
    "mixed": ("201b", "Trace five manufacturing routes and one purchased component. Confirm the purchase specification, then read the BOM and the remaining G4 and G5 failures."),
    "robot": ("173", "Inspect Adora Nano at assembly and component level. Only four of its 28 visual members passed the solid check. The package remains a draft."),
    "mechanical": ("612", "Compare the bracket before and after the 0.05 mm offsets. The estimated fit count improved, but drift and one structural check still block release."),
    "electronics": ("617", "Compare the enclosure before and after the 0.12 mm interface adjustment. The remaining snap-fit and drift checks keep the package in review."),
}


# Related tests give the scope of the regression check. A match alone cannot
# establish production readiness. Match by symbol, never by order in a run.
RELATED = {
    1: (
        "controls_links_and_damaged_chat_are_never_overwritten",
        "file_mutations_refuse_stale_sessions_overwrites_and_private_paths",
        "studio_ui_prefs_never_overwrite_project_json",
    ),
    2: (
        "assembly_dependencies_and_restored_graphs_use_the_same_grant",
        "only_release_staging_can_enter_a_project_output_tree",
        "output_input_and_nested_arguments_share_one_workspace_policy",
        "fabricated_paths_and_missing_approval_cannot_start_a_job",
        "printer_dispatch_validates_gcode_and_persists_virtual_queue",
        "unissued_file_is_limited_to_preview",
    ),
    3: (
        "controls_links_and_damaged_chat_are_never_overwritten",
        "sandbox_security_rejects_traversal_abs_path_symlink_escape_and_no_active_project",
        "urdf_has_local_meshes_filters_orphans_and_supports_all_mesh_formats",
    ),
    4: (
        "inactive_markers_are_reusable_active_locks_and_stale_sessions_are_exclusive",
        "review_filename_reopens_and_branch_drops_issuer_state",
        "linked_files_named_snapshot_restore_branch_and_archive_relocation",
    ),
    5: (
        "plate_counts_expanded_bytes_and_rejects_disagreeing_or_forged_headers",
        "capped_input_rejects_a_valid_prefix_with_extra_data",
        "limited_xml_and_shared_graph_cost_are_checked_before_expanding",
        "reject_cyclic_or_missing_geometry",
        "quantities_are_validated_and_sheet_row_numbers_are_preserved",
    ),
    6: (
        "bvh_dual_raycast_zero_undercuts_on_clean_box_and_detects_real_overhang_pocket",
        "closed_slabs_match_brute_force_at_min_max_and_finite_range",
    ),
    7: (
        "probe_and_connected_labels_match_dense_reference_cell_for_cell",
        "distance_matches_brute_force",
        "full_bed_keeps_probe_resolution_and_finds_real_cavities",
        "powder_void_probe_distinguishes_open_small_and_sealed",
    ),
    8: (
        "fast_flow_four_gate_candidates_and_openfoam_cases_portable",
        "test_reject_unproven_or_truncated_run",
        "test_runtime_probe_requires_real_version_and_every_command",
    ),
    9: (
        "checks_ids_load_and_complete_vectors",
        "slender_cantilever_recovers_bending_without_shear_locking",
        "finite_volume_conduction_converges_to_the_slab_solution",
        "both_hex8_solutions_converge_and_separate_peak_motion_from_flatness",
        "rigid_rotation_translation_and_strain_are_separable",
        "thin_brick_reproduces_pure_bending_without_spurious_transverse_shear",
        "v24_adapt_scope_toggle_and_ship_manifest_and_printer_queue",
    ),
    10: (
        "only_continuous_bore_is_moved_and_wall_or_frozen_edge_blocks_it",
        "inward_shell_must_be_strictly_separated_on_all_sides",
        "rotated_draft_and_fillet_across_pi_are_measured_on_the_surface",
        "alternative_diagonals_have_the_same_outline_but_reversed_faces_and_holes_do_not",
    ),
    11: (
        "quotation_quantity_changes_are_local_and_tooling_is_included_once",
        "quotations_separate_purchases_locked_groups_stock_and_missing_thickness",
        "filament_presets_match_structural_estimates",
        "reference_flow_and_packing_share_the_pressure_and_shear_laws",
        "same_record_across_engineering_views_and_legacy_aliases",
        "charge_for_the_next_tool_only_on_the_first_excess_shot",
        "member_prices_count_each_charge_once",
        "member_study_prices_a_shared_tool_once_and_restores_independent_costs",
        "member_study_open_panel_never_receives_a_production_price",
        "study_prices_open_surfaces_only_as_separate_stock_and_refuses_flat_stock",
        "allocation_and_sizing_use_the_same_default_grade_and_quantity_schedule",
        "partial_obstruction_off_the_triangle_centroid_is_area_weighted",
        "suction_cup_detector_flags_enclosed_cup_and_clears_with_drain_holes",
        "integrated_square_hook_requires_a_through_window_with_actual_engagement",
        "load_templates_conserve_their_resultant_and_bind_the_solved_field",
        "group_requires_one_shared_sla_pose",
        "process_availability_checks_the_real_oriented_vertices_on_import_and_edit",
        "v30_cost_guardrails_and_dfm_use_the_same_member_load_studies",
    ),
    12: (
        "blank_project_cannot_inherit_example_signoff_or_artifacts",
        "neutral_defaults_have_no_machine_constraints_or_study",
        "neutral_session_survives_reference_switch_cad_reload_and_close",
        "neutral_mcp_default_does_not_reserve_robot_names_as_member_ids",
        "solid_gen_neutral_models_and_named_example_are_independent",
        "eight_labels_cannot_replace_process_or_assembly_evidence",
        "index_rejects_missing_or_inconsistent_approval_evidence",
        "blank_projects_and_repeated_gates_never_certify_a_release",
    ),
    13: (
        "quotation_never_copies_stale_values_or_executable_spreadsheet_names",
        "print_request_remains_bound_to_selected_member_even_with_one_gcode_file",
        "assembly_previews_and_invalid_assignments_leave_live_prices_and_approvals_intact",
        "fabricated_paths_and_missing_approval_cannot_start_a_job",
        "export_all_five_processes_indexes_outputs_but_unsigned_parts_cannot_release",
        "eight_labels_cannot_replace_process_or_assembly_evidence",
        "index_rejects_missing_or_inconsistent_approval_evidence",
        "review_launch_material_and_cooling_reprice_and_reopen_commitments",
        "review_routes_reject_oversize_pool_and_lock_bypasses_before_mutation",
        "study_opens_every_route_for_existing_members_and_never_redirects_missing_ids",
        "study_uses_the_selected_members_geometry_batch_rates_and_assignment",
        "study_preserves_purchases_and_pins_even_when_the_alternative_fits",
        "launch_exact_member_names_take_precedence_over_small_part_shortcuts",
        "wall_infeasible_and_stale_options_cannot_mutate_the_model",
        "p1_16_release_gate_blocks_uncommitted_pack_until_signed_off",
        "v30_approved_fdm_revision_and_stale_control",
        "v30_unit_delivery_checks_every_member_and_rejects_stale_sources",
    ),
    14: (
        "independent_virtual_writers_preserve_each_others_receipts",
        "upgrades_old_arrays_preserves_metadata_and_rejects_unclear_records",
        "failed_audit_rolls_back_project_and_snapshot_and_keeps_changes_dirty",
        "file_mutations_refuse_stale_sessions_overwrites_and_private_paths",
        "inactive_markers_are_reusable_active_locks_and_stale_sessions_are_exclusive",
        "interrupted_moves_trash_and_restores_leave_both_file_and_manifest_intact",
        "previews_stream_hash_all_bytes_and_truncate_at_text_boundaries",
        "project_publication_is_exclusive_and_preserves_the_active_session_on_failure",
        "failed_receipt_restores_existing_asset_and_removes_new_entries",
        "standalone_and_studio_share_checkpoints_and_never_publish_an_outdated_base",
        "review_chat_retains_external_and_older_turns_across_window_and_save_conflict",
        "p1_16_failed_save_preserves_open_project_dirty_and_pending_action",
    ),
    15: (
        "print_request_remains_bound_to_selected_member_even_with_one_gcode_file",
        "fdm_variant_preview_archive_and_queue_agree_and_tampering_closes_release",
        "v30_approved_fdm_revision_and_stale_control",
        "v30_unit_delivery_checks_every_member_and_rejects_stale_sources",
    ),
    16: (
        "launch_lost_worker_clears_creation_and_quantity_for_wait_and_poll",
        "offline_model_fails_export_and_analysis_without_waiting_and_can_reconnect",
    ),
    17: (
        "fdm_worker_disconnect_finishes_wait_and_allows_a_real_retry",
        "epoch_change_preempts_a_pending_call",
        "stuck_pipe_and_incomplete_reply_do_not_claim_a_receipt",
        "epoch_guard_drops_stale_mcp_and_llm_events_on_project_switch",
        "live_tool_contract_matches_the_whole_response",
        "sla_adapter_rejects_invalid_indices",
        "sla_worker_disconnect_and_spawn_failure_end_pending_preview_and_allow_retry",
        "fdm_preview_reports_worker_failure_without_stale_playback",
    ),
    18: (
        "snap_view_refines_only_the_beam_and_preserves_face_area",
        "draft_facets_keep_their_own_surface_normals",
        "pin_visuals_follow_the_physical_contacts_and_stresses",
    ),
    19: (
        "invalid_slice_inputs_fail_before_planning",
        "id_labels_handle_empty_short_and_multibyte_input",
        "full_mask_stack_rejects_equal_area_translation_and_bad_exposures",
        "rle7_boundaries_and_truncated_or_empty_runs",
        "numeric_masks_are_data_dependent_and_fail_closed",
        "oversized_layer_or_segment_counts_are_rejected_before_allocation",
        "playback_progress_remains_finite_for_empty_or_invalid_timelines",
        "sla_adapter_rejects_invalid_indices",
        "launch_rejects_typos_missing_values_duplicates_and_nonfinite_numbers",
        "meeting_pair_does_not_consume_the_next_cell",
    ),
    20: (
        "malformed_typed_inputs_are_not_coerced_or_applied",
        "index_checks_disk_names_lengths_and_bytes",
        "lifecycle_and_project_manager_create_the_same_tracked_source_and_hub_records",
        "standalone_and_studio_share_checkpoints_and_never_publish_an_outdated_base",
        "live_tool_contract_matches_the_whole_response",
        "solid_mcp_stdio_jsonrpc_v20_39_tools_subprocess_roundtrip",
        "test_coverage_includes_repeated_controls_and_rejects_incomplete_lists",
    ),
    21: (
        "test_known_converter_override_selects_the_same_runtime_as_bin",
        "adora_reference_geometry_and_incomplete_handoff",
        "portable_paths_never_hardcode_builder_username",
        "test_runtime_probe_requires_real_version_and_every_command",
        "test_dependency_records_need_unique_checksums",
        "test_every_load_spelling_writes_to_a_copy",
        "test_linked_input_or_missing_path_fails_before_capture",
        "test_offline_review_round_trip_and_rejection",
        "test_only_clean_empty_filter_is_skippable",
        "test_strict_mode_has_no_fixture_or_helper_fallback",
    ),
    22: (
        "test_dependency_records_need_unique_checksums",
        "test_engine_layout_uses_workspace_members_and_aliases",
        "test_strict_mode_has_no_fixture_or_helper_fallback",
        "test_unsafe_review_paths_are_not_file_names",
        "test_zip_instructions_link_to_the_reviewed_files_from_archive_root",
    ),
}


def test_index(tests, docs, paths):
    """Match executed names to a unique definition in the reviewed sources."""
    cases = {}
    for suite, names in [*tests["suites"].items(), ("Python", tests["python_cases"])]:
        for name in names:
            key = name.rsplit("." if suite == "Python" else "::", 1)[-1]
            if key in cases:
                raise ValueError("Ambiguous test name " + key)
            cases[key] = dict(suite=suite, name=name, findings=[])
    if sorted(RELATED) != list(range(1, 23)):
        raise ValueError("Review numbers have changed")
    for n, names in RELATED.items():
        if not names or len(set(names)) != len(names):
            raise ValueError(f"Check the tests for finding {n}")
        for name in names:
            if name not in cases:
                raise ValueError(f"Missing test for finding {n}: {name}")
            cases[name]["findings"].append(n)
    root = docs.parents[2]
    matcher = re.compile(r"\bfn\s+(\w+)\s*\(")
    for path in [*(p for p in paths if p.endswith(".rs")),
                 "engine/native/openfoam_crosswlf_tait/test_reference.py", "tools/test_launcher.py"]:
        for i, line in enumerate((root / path).read_text().splitlines(), 1):
            names = re.findall(r"^\s*def (test_\w+)\(", line) if path.endswith(".py") else matcher.findall(line)
            for name in names:
                if name in cases:
                    row = cases[name]
                    if "path" in row:
                        raise ValueError("Multiple test sites for " + name)
                    row.update(path=path, line=i)
    unresolved = [name for name, row in cases.items() if "path" not in row]
    if unresolved:
        raise ValueError(f"Find the source for {unresolved}")
    return list(cases.values())


def notes(docs):
    """Render the numbered section of the local repair record, retaining source links."""
    def inline(text):
        def token(match):
            code, label, url = match.groups()
            if code:
                return f"<code>{code}</code>"
            if not re.fullmatch(r"(?:\.\./)*[\w./-]+(?:#[\w/-]+)?", url):
                raise ValueError(f"Expected an internal source or evidence link, got {url}")
            return f'<a href="{url}">{label}</a>'
        return re.sub(r"`([^`]+)`|\[([^\]\n]+)\]\(([^)\n]+)\)", token, html.escape(text))

    text = (docs / "REPAIRS.md").read_text().split("\n## Interpretation", 1)[0]
    sections = re.split(r"^### (\d+)\. (.+)\n", text, flags=re.MULTILINE)[1:]
    if sections[::3] != list(map(str, range(1, 23))):
        raise ValueError("Expected 22 ordered review findings")
    for n, title, body in zip(sections[::3], sections[1::3], sections[2::3]):
        yield (f'<details id="review-{n}"><summary><b>{int(n):02}</b> {html.escape(title)}</summary>'
               f'<div><a class="permalink" href="#review-{n}">Link to finding {n}</a> · '
               f'<a class="testsLink" href="#tests/{n}">See {len(RELATED[int(n)])} related tests</a>')
        for para in body.strip().split("\n\n"):
            if para.startswith("- "):
                yield "<ul>" + "".join(f"<li>{inline(row[2:])}</li>" for row in para.splitlines()) + "</ul>"
            else:
                yield f"<p>{inline(para)}</p>"
        yield "</div></details>"


def render(out: Path, runs, summary, gate_records, docs: Path, tests, paths, template):
    index = {run["key"]: run for run in runs}
    if index.keys() != STOPS.keys() or len(index) != len(runs):
        raise ValueError("Each walkthrough scenario must have one guide entry")
    stops = []
    for key, (marker, caption) in STOPS.items():
        run = index[key]
        frames = list(run["frames"])
        chosen = [i for i, name in enumerate(frames, 1) if name == marker + ".png" or name.startswith(marker + "-")]
        if len(chosen) != 1 or run["id"] != "run-" + key:
            raise ValueError(f"Check the selected frame and destination for {key}")
        stops.append(dict(key=key, title=run["title"], group=run["group"], caption=caption,
                          frame=chosen[0], frames=frames, events=run["events"]))
    gates = [{k: row[k] for k in ("assembly", "revision", "receipt", "screen", "files", "passed", "gates")}
             for row in gate_records]
    cases = test_index(tests, docs, paths)
    data = dict(stops=stops, gates=gates, stats=summary["stats"], cases=cases,
                references=tests["references"], targets=tests["check"]["targets"])
    raw = json.dumps(data, ensure_ascii=False, allow_nan=False, separators=(",", ":")).replace("<", r"\u003c")
    if template.count("/*TOUR*/") != 1 or template.count("<!--NOTES-->") != 1:
        raise ValueError("Check guide template markers")
    (out / "index.html").write_text(template.replace("<!--NOTES-->", "\n".join(notes(docs))).replace("/*TOUR*/", raw))
