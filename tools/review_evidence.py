#!/usr/bin/env python3
"""Collect local Studio verification results without modifying any project or original capture."""

from collections import Counter
import argparse
import csv
from io import BytesIO
from hashlib import sha256
import json
from pathlib import Path
from statistics import median
from math import isfinite
import re
import shlex
import runpy
import struct
import sys
import shutil
import tempfile
import zipfile


ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from local_artifacts import BASELINE
from jit_deps import test_files
from studio_layout import jit_manifest, engine_manifest, devhub_preview
from verify_handoff import relative, status
DOCS = ROOT / "docs/verification/studio-v3"
BASE = ROOT / "docs/review/studio-v3"
PRODUCT = ROOT / "docs/product/PRD_AND_ADR.md"
PAYLOADS = ("results", "inventory", "step-checks", "mold-reports", "coverage", "interactions")
DISPATCH_RUNS = ("dispatch", "dispatch-one")
RUN_RECORDS = (*PAYLOADS, "tests", "startup", "dimensions", "metal", "receipts", "materials",
               "mesh-audit", "fdm-timing", "layout", "regressions", "mcp", "quotations", "repriced", *DISPATCH_RUNS)
DERIVED_FILES = ("summary.json", "walkthrough.html", "index.html", "index.md", "release.json", "handoff.html",
                 "layout.html", "adr.html", "processes.html", "process-samples.zip", "process-members.csv", "engineering.html", "regressions.html", "mcp.html", "pending-files.csv", "input-delta.csv",
                 *(name + ".html" for name in DISPATCH_RUNS))
CASES = (("robot", "Adora Nano"), ("electronics", "Electronics STEP"), ("mechanical", "Mechanical bracket"),
         ("mixed", "Five processes and a purchase"), ("load", "Revised beam"), ("fdm", "Compensated bore"))


def require(ok, message):
    if not ok:
        raise ValueError(message)


def digest(p):
    return sha256(p.read_bytes()).hexdigest()


def read(p):
    return json.loads(p.read_text(encoding="utf-8"))


def write(p, value):
    p.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def rows(p):
    with p.open(encoding="utf-8-sig", newline="") as file:
        return list(csv.DictReader(file))


def evidence(log):
    text = log.read_text()
    grouped = {}
    for block in text.split("\nRelax test ")[1:]:
        target = block.splitlines()[0].split(" -- ")[0]
        result = re.findall(r"^test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;",
                            block, re.M)
        tests = re.findall(r"^test (\S+) \.\.\. ok$", block, re.M)
        require(len(result) == 1 and int(result[0]) == len(tests) and tests and target not in grouped,
                f"Missing or partial test results for {target}")
        grouped[target] = tests
    expected = {f"{p.name} --lib" for p in (ROOT / "engine/crates").glob("solid-*")}
    expected |= {"solid-geometry --lib", "solid-fab --lib", "solid-studio --lib"}
    expected |= {f"solid-cli --test {p.stem}" for p in (ROOT / "engine/crates/solid-cli/tests").glob("*.rs")}
    require(expected == grouped.keys(), f"Test targets differ by {expected ^ grouped.keys()}")
    python = re.search(r"Ran (\d+) tests in [^\n]+\n\nOK", text)
    require(python, "Missing reference reader tests")
    cases = []
    for method, group in re.findall(r"^(test_\w+) \(((?:test_reference|test_launcher)\.[\w.]+)\) \.\.\. ok$", text, re.M):
        cases.append(group if group.endswith("." + method) else group + "." + method)
    require(len(set(cases)) == len(cases) == int(python[1]) and
            {case.split(".")[0] for case in cases} == {"test_reference", "test_launcher"},
            "Missing or repeated Python test names")
    return {"relax_tests": sum(map(len, grouped.values())), "python_tests": len(cases),
            "python_cases": cases, "suites": grouped}


def source_tree():
    sources = {n: digest(ROOT / n) for n in ("Cargo.toml", "Cargo.lock")}
    for name in ("engine", "shared", "studio"):
        for p in sorted((ROOT / name).rglob("*")):
            if p.is_file() and (p.suffix in (".rs", ".py", ".step", ".C", ".H", ".cpp", ".sh")
                                or (p.suffix == ".json" and p.parent.name == "catalog")
                                or p.name in ("Cargo.toml", "Cargo.lock", "CMakeLists.txt")
                                or p.parent.name == "Make" and p.name in ("options", "files")):
                if {"build", "target", ".git", "lnInclude"}.isdisjoint(p.parts):
                    sources[p.relative_to(ROOT).as_posix()] = digest(p)
    return sources


def verify_overlay(parent, sources):
    """Check the exact Rust, native input and manifest bytes used by Relax."""
    require((parent / "engine/Cargo.toml").read_text() == engine_manifest((ROOT / "Cargo.toml").read_text()),
            "Unexpected JIT engine manifest")
    for lock in ["engine", "mp", "shared/solid-geometry", "shared/solid-fab"]:
        require(digest(parent / lock / "Cargo.lock") == sources["Cargo.lock"], f"Unexpected lock in {lock}")
    for key, expected in sources.items():
        p = parent / ("mp/apps/solid-studio/" + key[7:] if key.startswith("studio/") else key)
        if key == "studio/Cargo.toml":
            original = parent / "inputs" / key
            require(p.read_bytes() == jit_manifest(original.read_text()).encode(), "Unexpected JIT Studio manifest")
            p = original
        require(p.is_file() and digest(p) == expected, f"The tested source differs from {key}")


def checked_crates(log):
    """Check-only runs retain sources without copying the test harness."""
    text = log.read_text()
    match = re.search(r"^Workspace (.*)$", text, re.M)
    require(match and "JIT stopped." not in text, "Missing successful --check transcript")
    sources = source_tree()
    verify_overlay(Path(match[1]).parent, sources)
    targets = {}
    for block in text.split("\nRelax check ")[1:]:
        target = block.splitlines()[0]
        counts = re.findall(r"^relax check: (\d+) crates type- and borrow-checked in ", block, re.M)
        errors = re.findall(r"^relax check: .*?, (\d+) errors?$", block, re.M)
        require(target not in targets and len(counts) == 1 and int(counts[0]) > 0 and errors == ["0"],
                "Missing or failed check for " + target)
        targets[target] = {"crates": int(counts[0]), "errors": 0}
    require(targets.keys() == {"solid-cli", "solid-studio"}, "Wrong --check targets")
    return {"targets": targets, "implementation_sha256": fingerprint(sources)}


def test_references(log):
    text = log.read_text()
    fixtures = dict(re.findall(r"^Testing factory fixture (.+) SHA-256 ([0-9a-f]{64})$", text, re.M))
    require(len(fixtures) == 2 and "CalculiX cross-check enabled with " in text
            and "OCCT exact shape, intersection, projection and section checks passed" in text
            and "SKIP " not in text and "JIT stopped." not in text, "Missing strict test prerequisites")
    root = Path(re.search(r"^Workspace (.*)$", text, re.M)[1])
    for name, expected in fixtures.items():
        require(Path(name).name == name and digest(root / "refs/adora-nano" / name) == expected,
                "Fixture changed during test " + name)
    incomplete = "Full historical SO-102 bundle unavailable. Testing the incomplete reference response." in text
    require(incomplete != (root / "refs/SO-ARM102").exists(), "Ambiguous SO-102 test coverage")
    return {"factory_inputs_sha256": fixtures, "calculix": True, "occt_exact_shape": True,
            "so102": "incomplete_input_rejection" if incomplete else "bundle_supplied"}


def tested_sources(logs):
    """Compare the tested snapshots with the checkout while the JIT overlays exist."""
    sources = source_tree()
    additional = {p.relative_to(ROOT).as_posix(): digest(p) for p in test_files(ROOT)}
    for log in logs:
        workspace = re.search(r"^Workspace (.*)$", log.read_text(), re.M)
        require(workspace, "Use the JIT transcript with its Workspace line and keep the private overlay")
        parent = Path(workspace[1]).parent
        inputs = read(parent / "test-inputs.json")
        require(additional == inputs, f"Harness changed since {log.name}")
        for key, expected in inputs.items():
            require(digest(parent / "inputs" / key) == expected, f"Changed test input {key}")
            if key.startswith("engine/profiles/"):
                require(digest(parent / key) == expected, f"Changed criteria {key}")
        verify_overlay(parent, sources)
    require(logs, "Missing JIT transcripts")
    return {**sources, **additional}


def design_links():
    links = rows(DOCS / "design-links.csv")
    names = re.findall(r"\]\(\.\./ux/ld/(LD-[0-9]{2}[A-Z]?_[\w-]+\.png)\)", PRODUCT.read_text())
    require([row["reference"] for row in links] == names and len(set(names)) == len(names) == 31,
            "Review the linked design references against the PRD")
    return links


def review_files():
    designs = [ROOT / "docs/ux/ld" / row["reference"] for row in design_links()]
    return [*designs, DOCS / "clauses.csv", DOCS / "adr_template.html", DOCS / "design-links.csv", DOCS / "implementation.csv", DOCS / "input-history.json",
               DOCS / "tour.py", DOCS / "tour_zh.py", DOCS / "tour_template.html", DOCS / "process_template.html",
               DOCS / "process_viewer.js", DOCS / "process_guide.js", DOCS / "process_members.js", DOCS / "portable.py", DOCS / "samples.zh-CN.md",
               DOCS / "engineering.py", DOCS / "engineering_template.html",
               *(DOCS / (name + suffix) for name in DISPATCH_RUNS for suffix in (".urdf", ".txt")),
               DOCS / "dispatch_audit.py",
               DOCS / "dispatch_results.py", DOCS / "dispatch_template.html",
               DOCS / "quote_audit.py", DOCS / "quote_results.py", DOCS / "quote_reopen.py",
               DOCS / "mcp_audit.py", DOCS / "mcp_results.py", DOCS / "member_studies.py", DOCS / "mcp_template.html",
               DOCS / "regression_audit.py", DOCS / "regression_results.py", DOCS / "regression_template.html",
               DOCS / "REPAIRS.md", DOCS / "HANDOFF.zh-CN.md", DOCS / "target-audit.json", DOCS / "handoff_template.html", DOCS / "layout_template.html",
               DOCS / "fdm_timing.py", ROOT / "README.md", ROOT / ".gitignore", ROOT / "docs/mcp/solid-gen-SKILL.md", DOCS / "README.md", DOCS / "material_audit.py", DOCS / "check_viewer.cjs",
               DOCS / "check_guide.cjs", DOCS / "check_portable.cjs", DOCS / "startup_audit.py",
               BASE / "startup.json", BASE / "dimensions.json", BASE / "fixtures.py", DOCS / "dimension_audit.py",
               BASE / "artifacts.json", BASE / "checksums.json", DOCS / "mesh_audit.py", DOCS / "decisions.csv", DOCS / "trace.csv",
               ROOT / "tools/review_template.html", ROOT / "tools/review_bookmark.js", ROOT / "tools/review_evidence.py", PRODUCT,
               BASE / "findings.csv", BASE / "README.md", BASE / "actions.json"]


def source_hashes(logs):
    return {**tested_sources(logs),
            **{p.relative_to(ROOT).as_posix(): digest(p) for p in review_files()}}


def fingerprint(items):
    return sha256(json.dumps(items, sort_keys=True).encode()).hexdigest()


def run_hashes(logs, script):
    verified = tested_sources(logs)
    return {"implementation_sha256": fingerprint(source_tree()), "snapshot_sha256": fingerprint(verified),
            "producer_sha256": digest(Path(script))}


def step_runtime(logs):
    runs = []
    for log in logs:
        record = re.search(r"^Workspace (.*)$", log.read_text(), re.M)
        require(record, "Missing private workspace")
        session = Path(record[1]).parent
        details = read(session / "step-runtime.json")
        helper = session / "bin/solid-occt-cli-real"
        if not helper.exists():
            helper = session / "bin/solid-occt-cli"
        require(helper.is_file() and digest(helper) == details["converter_sha256"],
                "The STEP helper changed after preflight")
        runs.append(details)
    require(all(r == runs[0] for r in runs[1:]), "Different STEP runtimes used")
    runtime = runs[0]
    require(runtime["input_sha256"] == digest(ROOT / "shared/solid-geometry/tests/data/instances.step")
            and runtime["bodies"] == 4, "Missing STEP preflight")
    if runtime["archive_runtime"]:
        require(re.fullmatch("[0-9a-f]{64}", runtime["converter_sha256"])
                and runtime["loaded_libraries"] and not runtime["external_libraries"],
                "The private STEP runtime used an untracked dependency")
    return runtime


def snapshot_name(token, scenarios, results):
    names = [name for s in scenarios for name in results[s]["frames"]
             if name == token + ".png" or name.startswith(token + "-")]
    require(len(names) == 1, f"Ambiguous or missing capture {token} in {scenarios}")
    return names[0]


def implementation_links(tests):
    """Resolve each ADR to code in this snapshot and tests in this exact JIT run."""
    links = rows(DOCS / "implementation.csv")
    require([r["id"] for r in links] == [f"ADR-{n:02}" for n in range(1, 25)], "Incomplete ADR source map")
    supplied = {name for r in links for name in r["tests"].split()}
    runs = {name: [] for name in supplied}
    sites = {name: [] for name in supplied}
    for suite, names in tests["suites"].items():
        for name in names:
            key = name.split("::")[-1]
            if key in runs:
                runs[key].append((suite, name))
    entries = {key: [] for r in links for key in r["entrypoints"].split()}
    for path in source_tree():
        if not path.endswith(".rs"):
            continue
        for line, text in enumerate((ROOT / path).read_text().splitlines(), 1):
            for name in re.findall(r"\bfn\s+(\w+)\s*\(", text):
                key = f"{path}#{name}"
                item = dict(path=path, line=line, name=name)
                if key in entries:
                    entries[key].append(item)
                if name in sites:
                    sites[name].append(item)
    for key, hits in entries.items():
        require(len(hits) == 1, f"Missing or ambiguous ADR implementation {key}")
    for name in supplied:
        require(len(sites[name]) == len(runs[name]) == 1, f"Missing or ambiguous ADR regression {name}")
    mapped = {}
    for r in links:
        code, cases = r["entrypoints"].split(), r["tests"].split()
        require(code and cases and r["scope_zh"].strip()
                and len(set(code)) == len(code) and len(set(cases)) == len(cases), f"Incomplete map for {r['id']}")
        mapped[r["id"]] = dict(scope=r["scope_zh"], code=[entries[k][0] for k in code],
                               tests=[dict(sites[k][0], suite=runs[k][0][0], case=runs[k][0][1]) for k in cases])
    return mapped


def merge(results, tests):
    findings = rows(BASE / "findings.csv")
    updates = rows(DOCS / "trace.csv")
    expected = [f"SS-{i:02}" for i in range(1, 59)]
    for group in [findings, updates]:
        require([item["id"] for item in group] == expected, "Incomplete historical cross-reference")
    for issue, change in zip(findings, updates):
        prior = [f"{i}.png" for i in issue["frames"].split() if i != "control"]
        require(all((BASE / "frames" / p).is_file() for p in prior), "Missing historical capture")
        scenes = change["scenarios"].split()
        current = [snapshot_name(token, scenes, results) for token in change["frames"].split()]
        require(all((ROOT / path).is_file() for path in change["implementation"].split()), issue["id"])
        require(change["status"] in {"Partial", "Verified", "Contained"}, issue["id"])
        issue.update(change, prior=prior, current=current)
    decisions = rows(DOCS / "decisions.csv")
    require([d["id"] for d in decisions] == [f"ADR-{i:02}" for i in range(1, 25)], "Missing ADR")
    review = (BASE / "README.md").read_text()
    names = re.findall(r"\[(\d\d) · ([^\]]+)\]\(\.\./\.\./product/PRD_AND_ADR.md#L(\d+)\) \| \*\*(\w+)\*\*", review)
    require(len(names) == len(decisions), "The original ADR table has changed")
    comparisons = design_links()
    mapping = implementation_links(tests)
    product = PRODUCT.read_text().splitlines()
    for decision, (number, name, line, before) in zip(decisions, names):
        require(decision["id"] == f"ADR-{number}" and product[int(line)-1].startswith("### ADR-" + number),
                f"Wrong ADR link for {number}")
        require(set(decision["scenarios"].split()) <= results.keys(), "Missing scenario for " + name)
        table, = [s for s in product if s.startswith(f"| **ADR-{number}** |")]
        end = next((i for i in range(int(line), len(product)) if product[i].startswith(("### ", "## "))), len(product))
        specification = "\n".join(product[int(line)-1:end]).strip().removesuffix("---").strip()
        pairs = []
        for row in comparisons:
            reference = row["reference"]
            if not reference.startswith("LD-" + number):
                continue
            scene, frame = row["scenario"], row["frame"]
            require(f"(../ux/ld/{reference})" in table and all(row.values())
                    and scene in decision["scenarios"].split() and frame in results[scene]["frames"],
                    "Missing paired desktop evidence for " + reference)
            index = list(results[scene]["frames"]).index(frame) + 1
            pairs.append(dict(row, code=reference.split("_")[0], route=f"#run-{scene}/{index}",
                              adr=decision["id"], status=decision["status"]))
        require(pairs, "Missing design review for " + number)
        decision.update(title=name, line=line, before=before, comparisons=pairs, specification=specification,
                        implementation=mapping[decision["id"]])
    return findings, decisions


def verify_run(data, tests):
    results = data["results"]
    stats = data["coverage"]["summary"]
    require(len(data["interactions"]) == stats["scripts"] and
            sum(len(r["events"]) for r in data["interactions"]) == stats["actions"], "Incomplete event trace")
    for k in ["unexercised", "missing_original", "gestures_not_seen"]:
        require(not stats[k], f"{k} is nonempty")
    require(stats["buttons"] == stats["buttons_clicked"] and stats["text_fields"] == stats["text_fields_changed"]
            and stats["original_controls"] == stats["original_exercised"], "Incomplete desktop coverage")
    cnc = results["milling"]["checks"]["feature_audit"]
    require(cnc["sites"] == 104 and cnc["marker_changed"] and
            results["milling_bores"]["checks"]["different_poses"] == 4 and
            results["milling_holder"]["checks"]["holes"][0]["cause"] == "holder",
            "Missing tool-contact checks")
    study = results["study"]["checks"]["comparison"]
    mcp = study["mcp"]
    edits = mcp["edits"]
    require(mcp["desktop_layouts_reproduced"] == 4 and mcp["expected_rejections"] == 15 and
            mcp["queries"] == 32 and edits["vertices"] == 90246 and edits["geometry"] == "M02_reference_STL"
            and edits["unpriced"] and edits["unsigned_on_reopen"] and len(set(edits["peak_loads_t"])) == 3
            and study["rendered"] and study["temperature_recomputed"], "Missing field comparison controls")
    prices = [round(q["piece_cny"], 2) for q in results["mold"]["checks"]["layouts"]]
    require(len(prices) == 4 and prices[:2] == [5.70, 5.63] and
            round(results["mold"]["checks"]["pc345k"]["pressure_mpa"],2)==2.63 and
            results["gate_chat"]["checks"]["checked_unit_cny"] == 184.67 and
            "¥184.67 → ¥184.67" in results["gate_chat"]["checks"]["proposal"], "Wrong gate quote evidence")
    require(data["inventory"] and all(item["guide"]["rendered"] for item in data["inventory"]),
            "Incomplete guide rendering")
    for name, ops, pages in (("guide", 3, 7), ("document", 4, 11), ("robot", 14, 296)):
        plan = results[name]["checks"]["guide"]
        require(plan["operations"] == plan["distinct_views"] == ops and plan["pages"] == pages,
                f"Incomplete assembly coverage for {name}")
    for name, passed, adjustments in (("electronics",7,1), ("mechanical",6,2)):
        final = results[name]["checks"]
        first = final["original_draft"]
        require(first["passed"] + 1 == final["passed"] == passed and
                "G3" in first["failed"] and "G3" not in final["failed"] and "G4" in final["failed"]
                and final["revision"] != first["revision"] and len(final["applied_mm"]) == adjustments,
                f"Missing correction or release gate for {name}")
    require(results["fdm"]["checks"]["playback"]["pixel_check"], "Missing printed layer checks")
    wrist = results["wrist"]["checks"]
    limit = results["oversized"]["checks"]
    require(wrist["blocked"] == "left_wrist_pitch" and wrist["edge_errors"] == 9991
            and wrist["roll"] == {"id": "left_wrist_roll", "edge_errors": 7543}
            and wrist["preview"] == "left_finger_a" and wrist["layers"] == 86 and wrist["moves"] == 45380
            and wrist["detail"]["overlay_pixel_check"]
            and [wrist["detail"][k] for k in ("layers", "moves", "layer", "z_mm")] == [221, 107862, 146, 12.16]
            and limit == {"requested_mm": 300, "limit_mm": 256, "failed_attempts": 2},
            "Missing FDM mesh, retry or preview verification")
    require(all(o["exact_check"] for o in data["step-checks"]) and data["step-checks"], "Missing STEP checks")
    require(all(o["rendered"] for o in data["mold-reports"]) and data["mold-reports"], "Missing PDF readbacks")
    hub = results["hub"]["checks"]
    require(hub.get("distinct_projects") == hub.get("reopened_projects") == 7
            and hub.get("verified_branches") == 6 and hub.get("pages") == 2
            and hub.get("filtered_open") == "HubCopy4" and hub.get("input_home") is True,
            "Missing project pagination, filter or home-directory checks")
    names = {n for suite in tests["suites"].values() for n in suite}
    require({"v30_approved_fdm_revision_and_stale_control", "v30_assembly_slice_is_full_size_and_never_a_release"}
            <= names, "Missing plate controls")
    for key in ["v24_adapt_scope_toggle_and_ship_manifest_and_printer_queue",
                "study_opens_every_route_for_existing_members_and_never_redirects_missing_ids",
                "study_uses_the_selected_members_geometry_batch_rates_and_assignment",
                "study_preserves_purchases_and_pins_even_when_the_alternative_fits",
                "study_prices_open_surfaces_only_as_separate_stock_and_refuses_flat_stock",
                "member_study_prices_a_shared_tool_once_and_restores_independent_costs",
                "member_study_open_panel_never_receives_a_production_price",
                "launch_exact_member_names_take_precedence_over_small_part_shortcuts",
                "neutral_defaults_have_no_machine_constraints_or_study",
                "neutral_session_survives_reference_switch_cad_reload_and_close",
                "neutral_mcp_default_does_not_reserve_robot_names_as_member_ids",
                "solid_gen_neutral_models_and_named_example_are_independent",
                "blank_projects_and_repeated_gates_never_certify_a_release",
                "failed_audit_rolls_back_project_and_snapshot_and_keeps_changes_dirty",
                "closed_slabs_match_brute_force_at_min_max_and_finite_range",
                "full_bed_keeps_probe_resolution_and_finds_real_cavities",
                "slender_cantilever_recovers_bending_without_shear_locking",
                "review_routes_reject_oversize_pool_and_lock_bypasses_before_mutation",
                "output_input_and_nested_arguments_share_one_workspace_policy",
                "epoch_change_preempts_a_pending_call",
                "v30_unit_delivery_checks_every_member_and_rejects_stale_sources",
                "dual_cad_zero_hardcoding_end_to_end_synthetic_non_adora_stl_and_real_adora_urdf",
                "reference_preview_isolation_failed_commits_and_unsigned_budget_roundtrip",
                "integrated_square_hook_requires_a_through_window_with_actual_engagement",
                "failed_receipt_restores_existing_asset_and_removes_new_entries",
                "engineering_rejection_keeps_units_and_marks_shortened_messages",
                "project_pages_cover_the_last_partial_page_and_clamp_after_refresh",
                "project_filter_preserves_duplicate_titles_and_targets_the_named_folder",
                "hashed_mesh_snapshot_matches_solver_units_and_rejects_bad_sm3d",
                "fdm_cache_keeps_a_recalled_path_across_the_ninth_profile",
                "fdm_preview_cancellation_retry_and_cache_are_bound_to_the_active_request",
                "fdm_preview_reports_worker_failure_without_stale_playback",
                "fdm_worker_disconnect_finishes_wait_and_allows_a_real_retry",
                "fdm_cancelled_preview_never_publishes_partial_paths",
                "fdm_placement_keeps_full_scale_and_moves_normals_without_translation",
                "fdm_planner_respects_cpu_limits_and_explicit_serial_execution",
                "import_rejects_seams_hidden_or_created_by_single_precision_storage",
                "matching_triangles_do_not_override_conflicting_topology_or_volume",
                "coolant_receipts_reject_discontinuities_and_inconsistent_water_energy",
                "mold_evidence_matches_the_selected_grade_part_and_controls",
                "fdm_support_levels_use_real_extrusions_and_filtered_travels_keep_their_tip",
                "fdm_overlay_shares_path_coordinates_with_supports_and_quarter_turns",
                "fdm_variant_preview_archive_and_queue_agree_and_tampering_closes_release"]:
        require(any(t == key or t.endswith("::" + key) for t in names), f"Missing regression test {key}")
    return dict(scenarios=len(results), captures=sum(len(s["frames"]) for s in results.values()),
                step_checks=len(data["step-checks"]), reports=len(data["mold-reports"]), packages=len(data["inventory"]),
                **stats, relax_tests=tests["relax_tests"], python_tests=tests["python_tests"])


SCENARIOS = {
    "Projects": {
        "hub": "Home, sample chooser and project switching",
        "files": "Save, restore and branch a project",
        "quit": "Save or discard before exiting",
        "reconnect": "Reconnect a stopped engine",
        "migration": "Recover and migrate archived robot projects",
        "references": "Reference workbooks and linked documents",
        "intake": "Import formats, scale and body count",
        "folder": "Reopen an assembly of STL files",
        "association": "Match, replace and relocate a STEP reference",
    },
    "Design": {
        "goals": "Project intent, constraints and relinking",
        "prompts": "Preview, confirm and undo text commands",
        "document": "Protect a feature and inspect branches",
        "surface": "Select and annotate part surfaces",
        "annotation": "Replay a face edit after reopening",
        "inspection": "Focus, isolate and inspect components",
        "camera": "Navigate, pick through a bore and restore the view",
        "section": "Save and restore section planes",
        "compact": "Resize the desktop across layout breakpoints",
    },
    "Allocation": {
        "rows": "Navigate all units and edit the intended member",
        "group": "Keep group membership through edits and Save As",
        "trade": "Compare manufacturing mixes and budget limits",
        "quotes": "Compare five itemized quotations, change quantities and copy the table",
        "compare": "Compare five processes on one plate without changing the assignment",
        "explore": "Explore loads, materials and process scores",
        "oversize": "Reject an oversized part in a locked group",
        "oversized": "Keep an individual build volume failure visible after retry",
        "stages": "Switch processes, layers and stage actions",
    },
    "Engineering": {
        "mold": "Compare four mold gate layouts",
        "study": "Reconcile the M02 study and edit its gate",
        "gate_chat": "Review a proposed gate move and its costs",
        "morph": "Change the wall, opening and cavity geometry",
        "milling": "Keep sharp corners or machine a radius",
        "milling_bores": "Compare cutter access in three bores",
        "milling_holder": "Detect holder interference in a deep bore",
        "fit": "Apply a measured fit allowance",
        "overlap": "Block a release with intersecting parts",
        "motion_clip": "Measure latch insertion and withdrawal",
        "motion_joint": "Locate a collision between hinge poses",
        "load": "Revise a beam and recheck its load case",
        **{"tabs_" + key: f"{label} wall, datum and fit review" for key, label in
           (("fdm", "FDM"), ("mold", "Molding"), ("cnc", "CNC"), ("sla", "Resin"), ("sls", "Powder"))},
    },
    "Delivery": {
        "fdm": "Inspect filament paths and run the virtual queue",
        "wrist": "Inspect the blocked wrist, stop and replay a finger slice and check the fine layer height",
        "presets": "Compare print profiles and packaged settings",
        "powder": "Assign powder grades and inspect build trays",
        "sealed": "Identify trapped powder in a sealed body",
        "resin": "Read resin layers, exposure and peel area",
        "guide": "Follow assembly instructions and check the PDF",
        "mixed": "Issue a mixed-process draft and review its files",
        "robot": "Inspect the complete Adora Nano assembly",
        "mechanical": "Check the bearing bracket before and after offsets",
        "electronics": "Recheck the enclosure after a fit adjustment",
    },
}


def scenarios(payload):
    results = payload["results"]
    names = {k: (group, title) for group, labels in SCENARIOS.items() for k, title in labels.items()}
    require(names.keys() == results.keys(), f"Unexpected walkthrough scenarios {names.keys() ^ results.keys()}")
    scripts = {k: [] for k in results}
    frames = {f: k for k, v in results.items() for f in v["frames"]}
    ordered = {k: [] for k in results}
    for item in payload["interactions"]:
        stem = item["script"]
        tabs = stem.startswith("tabs_")
        file = ("tabs" if tabs else stem) + ".txt"
        lines = (ROOT / "tools/walk" / file).read_text()
        if tabs:
            lines = lines.replace("PROCESS", stem.split("_", 1)[1])
        sequence = [l[1:] + ".png" for l in lines.splitlines() if l.startswith("@")]
        owners = {frames[f] for f in sequence}
        require(len(owners) == 1, f"Unexpected frames for {stem}")
        scene = owners.pop()
        scripts[scene].append({"label": stem, "file": file, "events": item["events"]})
        ordered[scene].extend(sequence)
    out = []
    for key, detail in results.items():
        group, title = names[key]
        require(ordered[key] == list(detail["frames"]), f"Frame order differs for {key}")
        out.append(dict(id="run-" + key, key=key, title=title, group=group,
                        events=sum(len(s["events"]) for s in scripts[key]), scripts=scripts[key],
                        frames=detail["frames"], checks=detail["checks"]))
    return out


START_RESULTS = {
    "D01": "Opened the project Hub without selecting or modifying a model.",
    "D02": "The missing file stayed on the Hub. No approval, export or dispatch request followed.",
    "D03": "Loaded 750 units and opened the section at 99.55 mm. The receipt reports the three imported bodies.",
    "D04": "At 1.50 kg the strength factor passed. The flagged part deflected 1.206 mm against a 1.00 mm limit.",
    "D05": "The first load and optimizer request both used 5,000. The result shows all three components met the requested static load.",
    "D06": "The smallest member was m03_part_03. Its local FDM preview contained 60 layers.",
    "D07": "Studio selected m03_part_02 and ran the three-axis CNC check for that member. Fixture review remains open.",
    "D08": "The inverted MSLA preview opened at layer 377 of 784. The support and drainage warnings remain visible.",
    "D09": "The powder view identified PA12-GF, a single bin and the selected item.",
    "D10": "Packing, warpage and ejection used PA66-GF30 and straight channels. The cycle estimate was 124.5 s. CalculiX checked displacements on the same 1,275 nodes.",
    "D11": "At 196.20 N one of five candidates passed. The CNC candidate reported 0.296 mm and a 2.61 safety factor.",
    "D12": "Studio placed Bore_22_H7 on the first member. The annotation leaves machining allowances as proposals.",
    "D13": "The parts overlap by 10.000 mm initially and an estimated 9.896 mm after deformation. No safe correction was applied.",
    "D14": "The missing mesh nowhere.stl prevented loading the assembly. No approval, export or print request reached the engine.",
    "D15": "One component remained unconfirmed. The 750-unit package was a draft with G2 and G5 open. Dispatch was disabled.",
    "D16": "Confirm All left G5 open on the 320 mm bar. Studio produced a draft and kept dispatch disabled.",
    "D17": "The explicit millimetre scale preserved 3 × 2 × 1 mm. The first engine request used 1 mm per unit.",
    "D18": "Choosing centimetres changed the same source to 30 × 20 × 10 mm. Studio sent 10 mm per unit.",
    "D19": "An unsupported unit stopped the command before loading or exporting.",
    "D20": "Studio rejected missing_id before it could put a note on the default component.",
    "D21": "The hint m03 matched several components. Studio asked for a unique ID and placed no note.",
    "D22": "The invalid quantity three stopped the launch. No default quantity was sent for optimization.",
    "D23": "Studio rejected the unrecognized process and made no toolpath.",
    "D24": "The unique hint 02 placed datum_label on m03_part_02.",
    "D25": "The invalid cooling choice stopped the command before any analysis.",
    "D26": "A non-finite force input stopped the command before any analysis.",
    "D27": "The non-finite layer value returned to the Hub with a validation error.",
    "D28": "STEP conversion succeeded. Studio rejected the partial ID before pinning, confirming, exporting or dispatching any member.",
    "D29": "The selected body shows part_003 even though all four products are named placement. The launch attached CheckFace at the requested batch of 550.",
    "D30": "A truncated STEP file stopped at conversion. No component was selected and no draft was produced.",
    "E05": "Opening Octos and requesting another plan kept the same quantity of 5,000. The low-tooling estimate was ¥45.44 per unit.",
    "E13": "After Wall and Fit were recalculated, motion paused on the starting collision. Resume advanced the animation without removing the warning.",
    "E14": "The rejected URDF stayed on the Hub. The earlier export button was absent in both captures.",
    "E16": "A pointer click inside the disabled dispatch button left the job unsent. There was no dispatch request.",
}


def launches(out, originals=None):
    """Recheck request order, labels, approval and actual disabled controls."""
    records = read(out / "startup.json")
    require(records.keys() == START_RESULTS.keys(), "Incomplete launch matrix")
    verify = runpy.run_path(str(DOCS / "startup_audit.py"))["verify"]
    original = read(BASE / "startup.json")
    old = {e["label"]: e for group in ("D", "E") for e in original[group]["launches"]}
    items = []
    dest = out / "startup"
    if originals:
        dest.mkdir()
    for code, sentence in START_RESULTS.items():
        result = records[code]
        verify(code, result)
        prior = []
        if code in old:
            intro = old[code]["actions"][0]["action"].split()[2:]
            require(result["arguments"] == intro, "Different launch options for " + code)
            prior = [a["action"][1:] + ".png" for a in old[code]["actions"] if a["action"].startswith("@")]
            require(prior and all((BASE / "frames" / n).is_file() for n in prior), "Missing originals for " + code)
        for frame, checks in result["screens"].items():
            require(re.fullmatch(code + r"[a-z]*", frame), "Invalid launch frame")
            name = frame + ".png"
            if originals:
                shutil.copyfile(originals / name, dest / name)
            require(checks["sha256"] == digest(dest / name), "Launch checksum mismatch for " + frame)
        group = "Repeated action" if code.startswith("E") else "Original launch" if prior else "Additional control"
        items.append(dict(id=code, title=result["case"], group=group, verification=sentence, prior=prior,
                          current=[f + ".png" for f in result["screens"]], command=shlex.join(result["arguments"]), launch=result))
    names = [n for item in items for n in item["current"]]
    require(len(names)==40 and set(names)=={p.name for p in dest.glob("*.png")}, "Incorrect launch frames")
    return items


def plate_coordinates(log, records):
    """Cross-check centred bed placement from the visible projects, 3MF, SBD1 and G-code."""
    root = Path(re.search(r"^Workspace (.*)$", log.read_text(), re.M)[1])
    # F07 and G01 deliberately repeat the same input in different workspaces.
    # Byte-identical manifests still refer to independent copies of the plate.
    receipts = {}
    for home in ("F", "G", "P", "Q"):
        for pattern in ("out/deliverables/*/*/files/manifest.json", "projects/*/04_ship/*/files/manifest.json"):
            for path in (root / home).glob(pattern):
                if not path.parents[1].name.startswith("."):
                    receipts.setdefault((home, digest(path)), []).append(path)
    for key, row in records.items():
        if "job" not in row:
            continue
        matches = receipts.get((key[0], row["manifest_sha256"]), [])
        require(len(matches) == 1, f"Expected one manifest in the workspace for {key}, found {len(matches)}")
        receipt, = matches
        require(receipt.resolve().is_relative_to(root.resolve() / key[0]), "Wrong project root " + key)
        path, = receipt.parent.glob("02_fdm/*.gcode")
        job = row["job"]
        with zipfile.ZipFile(path.with_suffix(".gcode.3mf")) as plate:
            info = json.loads(plate.read("Metadata/plate_1.json"))
        bbox = info["bbox_all"]
        require(len(info["bbox_objects"]) == 1 and info["bbox_objects"][0]["bbox"] == bbox
                and digest(path) == job["sha256"], "Changed plate after publication " + key)
        sbd = path.with_suffix(".sbd").read_bytes()
        require(sha256(sbd).hexdigest() == job["preview"]["sha256"], "Changed preview " + key)
        x0, y0, z0, x1, y1, z1 = struct.unpack_from("<6f", sbd, 24)
        require(abs(z0-0.2) < 0.0001 and abs(z1-row["dimensions_mm"][2]) < 0.0001, "Incorrect plate Z")
        # These jobs use absolute millimetres, relative extrusion and straight
        # outer wall segments. Explicitly reject a change to that convention.
        walls = {}
        layer = 0
        absolute = relative_e = outer = False
        for line in path.read_text().splitlines():
            if line.startswith("; CHANGE_LAYER"):
                layer += 1
            if line.startswith("; FEATURE:"):
                outer = line == "; FEATURE: Outer wall"
            if line.startswith(("G90", "G91")):
                absolute = line.startswith("G90")
            if line.startswith(("M82", "M83")):
                relative_e = line.startswith("M83")
            if not outer or not line.startswith(("G1 ", "G2 ", "G3 ")) or " E" not in line:
                continue
            fields = {v[0]:float(v[1:]) for v in line.split(";")[0].split() if v[0] in "XYE"}
            if fields.get("E", 0) > 0 and ("X" in fields or "Y" in fields):
                require(absolute and relative_e and line.startswith("G1 "), key + " unsupported wall motion")
                walls.setdefault(layer, []).append((fields["X"], fields["Y"]))
        require(set(walls) == set(range(1, job["layers"] + 1)), key + " incomplete G-code walls")
        spans = []
        for pairs in walls.values():
            x, y = zip(*pairs)
            spans.append([min(x), min(y), max(x), max(y)])
        require(all(b == spans[0] for b in spans), key + " layer placement changed")
        job["placement_mm"] = {"nominal_3mf": bbox, "sbd1": [round(v,4) for v in (x0,y0,x1,y1)],
                               "outer_wall_gcode": spans[0]}


def verify_placement(records):
    for key, row in records.items():
        if "job" not in row:
            continue
        x, y, _ = row["dimensions_mm"]
        bounds = [128-x/2, 128-y/2, 128+x/2, 128+y/2]
        extrusion = [a+d for a,d in zip(bounds, [0.21, 0.21, -0.21, -0.21])]
        numbers = row["job"]["placement_mm"]
        for mode, target in (("nominal_3mf", bounds), ("sbd1", extrusion), ("outer_wall_gcode", extrusion)):
            require(len(numbers[mode]) == 4 and all(abs(a-b)<0.001 for a,b in zip(numbers[mode], target)),
                    key + " incorrect plate coordinates in " + mode)


def dimensions(out, originals=None):
    """Bind screen comparisons to the same input bytes and to the recorded private runs."""
    sys.path.insert(0, str(DOCS))
    try:
        from dimension_audit import verify
    finally:
        sys.path.pop(0)
    records = read(out / "dimensions.json")
    verify(records)
    verify_placement(records)
    for left, right in (("G02", "P03"), ("F06", "P06"), ("F07", "P07"), ("G01", "Q01")):
        a, b = records[left]["job"], records[right]["job"]
        require(all(a[k] == b[k] for k in ("sha256", "preview", "layers", "positive_xy_moves", "span_xy_mm", "z_mm")),
                f"FDM program or preview differs between {left} and {right}")
    dest = out / "dimensions"
    if originals:
        dest.mkdir()
    names = set()
    for key, result in records.items():
        for name, fingerprint in result["screens"].items():
            require(name not in names and re.fullmatch(r"[FGPQ]\d\d[ab]?\.png", name), "Bad dimension capture")
            names.add(name)
            if originals:
                shutil.copyfile(originals / name, dest / name)
            with (dest / name).open("rb") as image:
                header = image.read(24)
            require(header.startswith(b"\x89PNG\r\n\x1a\n") and struct.unpack_from(">II", header, 16) == (1440, 900)
                    and digest(dest / name) == fingerprint, "Changed dimension capture " + name)
    require(len(names) == 33 and names == {p.name for p in dest.glob("*.png")}, "Incomplete dimension screens")
    return records


def measurements(records, findings):
    old = read(BASE / "dimensions.json")
    rows = []

    def display(job):
        x, y = job["span_xy_mm"]
        return f"{x} × {y} · {job['layers']} layers"

    for key, row in records.items():
        if key[0] in "PQ":
            continue
        group = old[key[0]]
        pkgs = group["packages"]
        old_key = key if key in ("F06", "F07") else Path(row["source"]).name.replace(".", "_")
        if key == "G02":
            prior = " → ".join(display(x) for x in group["changes"][:2])
        else:
            prior = display(pkgs[old_key]["gcode"])
        explicit = "G02" if key in ("F08", "G02") else (("P" if key[0] == "F" else "Q") + key[1:])
        member = next(iter(row["part_processes"].values()))
        current = display(row["job"]) if "job" in row else member + " · no G-code"
        job = records[explicit]["job"]
        label = " × ".join(map(str, row["dimensions_mm"]))
        rows.append(dict(code=key, name=row["source"], dimensions=label, prior=prior,
                         current=current, status=row["status"], explicit=explicit, fdm=display(job),
                         hashes=[s["sha256"][:14] for s in (pkgs[old_key]["gcode"], row["job"], job)]
                         if key in ("F06", "F07", "G01") else [],
                         decision=records[explicit]["status"]))
    for issue in findings:
        if issue["id"] in ("SS-57", "SS-58"):
            related = [r for r in rows if (r["name"].endswith("/part.stl")) == (issue["id"] == "SS-58")]
            paired = [s for r in related for s in records[r["code"]]["screens"]]
            extra = [s for r in related if r["explicit"][0] in "PQ" for s in records[r["explicit"]]["screens"]]
            for p in paired:
                require(digest(BASE / "frames" / p) == old[p[0]]["frames"][p[:-4]]["sha256"],
                        "Changed original dimension frame " + p)
            issue.update(prior=paired, controls=extra, measurements=related)
    return rows


def collect_receipts(workspace, out):
    """Copy original manifests verbatim. Keep the actual jobs in the private test session."""
    folder = out / "receipts"
    folder.mkdir()
    hashes = {}
    for pattern in ("projects/*/04_ship/*/files/manifest.json", "out/deliverables/*/*/files/manifest.json"):
        for path in sorted(workspace.glob(pattern)):
            require(not path.parents[1].name.startswith("."), "Unpublished staging directory in final inventory")
            raw = path.read_bytes()
            require(not any(t in raw for t in (b"/Users/", b"/tmp/", b"/private/")), "Private paths in receipt")
            receipt = json.loads(raw)
            revision = receipt["revision"]
            require(re.fullmatch("[0-9a-f]{64}", revision) and revision not in hashes, "Invalid or repeated revision")
            for entry in receipt["files"]:
                child = path.parent / entry["relative_path"]
                require(path.parent.resolve() in child.resolve().parents
                        and child.stat().st_size == entry["size_bytes"] and digest(child) == entry["sha256"],
                        "Changed deliverable " + entry["relative_path"])
            hashes[revision] = sha256(raw).hexdigest()
            (folder / (revision + ".json")).write_bytes(raw)
    write(out / "receipts.json", hashes)


def check_receipts(out, inventory):
    hashes = read(out / "receipts.json")
    folder = out / "receipts"
    require(len(hashes) == len(inventory) == 20 and
            {p.name for p in folder.glob("*.json")} == {k+".json" for k in hashes}, "Missing package receipts")
    groups = {}
    remaining = inventory.copy()
    gate_names = ["bom_closed_sum", "parts_committed", "datum_locks_verified", "fit_motion_and_yield",
                  "process_outputs_complete", "assembly_guide_pdf_valid", "all_deliverables_validated",
                  "manifest_100pct_indexed"]
    for revision, fingerprint in hashes.items():
        p = folder / (revision + ".json")
        require(re.fullmatch("[0-9a-f]{64}", revision) and digest(p) == fingerprint, "Changed receipt")
        row = read(p)
        gates = row["release_gates"]
        passed = row["release_gates_passed"]
        key = (row["assembly_name"], passed)
        require(key not in groups and row["revision"] == revision and
                [g["id"] for g in gates] == [f"G{i}" for i in range(1,9)] and
                [g["name"] for g in gates] == gate_names and
                all(type(g["passed"]) is bool for g in gates) and len(gates) == row["release_gates_total"] and
                sum(g["passed"] for g in gates) == passed and
                (passed == 8) == row["all_validated"] and row["status"] == ("validated" if passed == 8 else "draft")
                and row["total_files"] == len(row["files"]) == len({e["relative_path"] for e in row["files"]}),
                "Inconsistent gates or files in " + revision)
        comparison = dict(passed=passed, status=row["status"], parts=row["part_processes"], files=row["total_files"],
                          failed=[g["id"] for g in gates if not g["passed"]])
        matched = [r for r in remaining if all(r[k] == v for k,v in comparison.items())]
        require(len(matched) == 1, "Unmatched manifest for " + key[0])
        remaining.remove(matched[0])
        groups[key] = row
    require(not remaining, "Unchecked inventory entry")
    return groups


def receipt_link(row):
    return "receipts/" + row["revision"] + ".json"


def check_materials(materials):
    measured = materials["measured"]
    pairs = [grade[k] for grade in measured.values() for k in ("straight", "conformal")]
    require(materials["catalog_sha256"] == digest(ROOT / "engine/crates/solid-domain/src/resins.rs")
            and len(pairs) == 76 and len(materials["insufficient_injection_data"]) == 12
            and materials["implementation_sha256"] == sha256(json.dumps(source_tree(), sort_keys=True).encode()).hexdigest()
            and materials["requests_including_initialize"] == 174 and
            all(0 <= result["reported_energy_residual"] < 1e-7 and result["pcg_residual"] <= 1e-5 and
                result["calculix"]["nodes_checked"] == 765 and
                result["calculix"]["scope"] == "same_discretization_nodal_displacements" and
                0 <= result["calculix"]["max_vector_error_mm"] < 0.00001 and
                result["calculix"]["max_vector_error_mm"] < result["calculix"]["comparison_limit_mm"]
                for result in pairs), "Missing material sweep or CalculiX comparison")
    water = materials["water_boundary"]
    require(not water["native_cht"] and not water["measured_calibration"]
            and set(water["cases"]) == {"baseline", "cool", "warm", "slow", "fast"}
            and water["refused"] == {"coolant_inlet_c": 91, "coolant_flow_lpm": 0,
                                     "packing_pressure_mpa": 161, "run_openfoam": True},
            "Missing water boundary controls")
    channels = [row["water"] for row in pairs] + [v[layout] for v in water["cases"].values()
                                                 for layout in ("straight", "conformal")]
    require(len(channels) == 86 and all(abs(row["heat_j"] - row["recomputed_heat_j"])
                                        <= row["roundoff_bound_j"] for row in channels),
            "Incomplete cooling water energy comparison")
    compared = [report["calculix"] for report in pairs]
    return {"measured": len(measured), "insufficient": len(materials["insufficient_injection_data"]),
            "layouts": len(compared), "nodes": sum(job["nodes_checked"] for job in compared),
            "max_error_mm": max(job["max_vector_error_mm"] for job in compared),
            "water": water, "requests": materials["requests_including_initialize"]}


def check_timing(data, mesh, wrist):
    profiles = data["profiles"]
    require(data["driver_sha256"] == digest(DOCS / "startup_audit.py"), "Timing driver changed")
    require(data["urdf_sha256"] == mesh["urdf_sha256"] and data["part"] == wrist["preview"]
            and data["batch"] == 5000 and data["poll_interval_s"] == .01, "Different timing model")
    require(data["walkthrough_profiles"] == profiles, "Walkthrough and timing streams disagree")
    require(set(profiles) == {"F-A", "F-B", "F-C"}
            and profiles["F-B"]["sha256"] == wrist["sha256"]
            and profiles["F-C"]["sha256"] == wrist["detail"]["sha256"], "Timing and interactive paths differ")
    for key, pitch, layers, moves in [("F-A", .20, 120, 84577), ("F-B", .28, 86, 45380), ("F-C", .16, 221, 107862)]:
        result = profiles[key]
        require([result["pitch_mm"],result["layers"],result["moves"]] == [pitch,layers,moves]
                and re.fullmatch("[a-f0-9]{64}", result["sha256"]), f"Unverified profile {key}")
    samples = data["samples"]
    require(len(samples) >= 6 and len(samples) % 2 == 0 and
            all({r["mode"] for r in samples[i:i+2]} == {"default","serial"}
                for i in range(0,len(samples),2)), "Missing paired timings")
    expected = ["[studio-control] click btn_fdm_alternative", "[studio-ready] fdm", "[studio-ready] presets"]
    for key in ("fb", "fc", "fa"):
        expected.extend(["[studio-control] click btn_fdm_" + key, "[studio-ready] fdm"])
    for index, sample in enumerate(samples):
        require(sample["mode"] == ("default", "serial", "serial", "default")[index % 4],
                "Serial and default sessions did not alternate by pair")
        trace = sample["events_ms"]
        require([v for _, v in trace] == expected
                and all(type(t) is int and t >= 0 for t, _ in trace), "Unexpected timing controls")
        times = [t for t, _ in trace]
        require(times == sorted(times)
                and all(0 < sample[k] <= times[0] / 1000 for k in ("wrist_refusal_s", "engine_ready_s"))
                and sample["first_preview_s"] == (times[1] - times[0]) / 1000
                and sample["all_profiles_s"] == (times[2] - times[0]) / 1000
                and all(sample["cached_s"][key] == (times[i+1] - times[i]) / 1000
                        for key, i in zip(("F-B", "F-C", "F-A"), (3, 5, 7))), "Timing markers and elapsed times differ")
        require(isfinite(sample["first_frame_s"]) and sample["first_frame_s"] > 0
                and 0 < sample["first_preview_s"] <= sample["all_profiles_s"] and isfinite(sample["all_profiles_s"])
                and set(sample["cached_s"]) == set(profiles)
                and all(isfinite(v) and v >= 0 for v in sample["cached_s"].values()), "Invalid timing")
    for mode in ("default", "serial"):
        for key in ("first_frame_s", "wrist_refusal_s", "engine_ready_s", "first_preview_s", "all_profiles_s"):
            values = [row[key] for row in samples if row["mode"] == mode]
            require(data["median_s"][mode][key] == median(values), "Different measured median")


# The remote observation is historical. It must not acquire a new
# implementation digest when a local build changes or files are moved.
HISTORICAL_TARGET = "ec877836a8d2e9b112fcfa0999921078c02eb3849230a01f55b566e9fbc8795f"


def comparison_sheet(out, snapshot, target):
    """Compare current local paths to the last observation, including gaps."""
    prior = target.pop("prior_files")
    require(digest(DOCS / "target-audit.json") == HISTORICAL_TARGET
            and fingerprint(prior) == target["prior_sha256"] and len(prior) == target["total_targets"],
            "Historical device inventory changed")
    additions = (ROOT / "README.md", ROOT / ".gitignore", ROOT / "docs/mcp/solid-gen-SKILL.md",
                 PRODUCT, ROOT / "tools/review_template.html", ROOT / "tools/review_bookmark.js", Path(__file__).resolve())
    canonical = {**snapshot, **{p.relative_to(ROOT).as_posix(): digest(p) for p in additions}}
    inputs = {k: (ROOT / k).read_bytes() for k in canonical
              if k == "Cargo.toml" or k.endswith("/Cargo.toml") or k.startswith("studio/src/")}
    # Rebase paths for comparison only. Do not attach locks from another
    # implementation or present the projection as a rehearsed install plan.
    preview = {k: sha256(value).hexdigest() for k, value in devhub_preview(inputs).items()}
    source = {"solidworks/" + k: v for k, v in canonical.items()}
    for row in target["locks"]:
        require(row["prior"] == prior[row["file"]], "Different historical lock " + row["file"])

    def relation(key, value):
        if not value:
            return "本次无此文件"
        if key not in prior:
            return "未核对"
        return {"新增": "当时缺失", "待比对": "内容不同", "相同": "相同"}[status(prior[key], value)]

    candidate = {"implementation_sha256": fingerprint(source_tree()),
                 "projection_sha256": fingerprint(preview), "rehearsed": False}
    with (out / "pending-files.csv").open("w", encoding="utf-8-sig", newline="") as file:
        writer = csv.writer(file)
        writer.writerow(["相对路径", "本机源码对照", "本机路径预览对照", "M3 历史 SHA-256", "本机源码 SHA-256", "本机路径预览 SHA-256"])
        for key in sorted(prior.keys() | source.keys() | preview.keys()):
            relative(key)
            values = [group.get(key) for group in (prior, source, preview)]
            require(key.startswith(("solidworks/", "devhub/tree/"))
                    and all(v is None or re.fullmatch("[0-9a-f]{64}", v) for v in values),
                    "Invalid comparison record")
            writer.writerow([key, relation(key, values[1]), relation(key, values[2]), *values])
    mirror = {k: v for k, v in preview.items() if k.startswith("devhub/tree/apps/solid_studio/")}
    for label, group in (("canonical", source), ("mirror", mirror)):
        counts = Counter(relation(k, v) for k, v in group.items())
        candidate[label] = dict(total=len(group), same=counts["相同"], different=counts["内容不同"],
                                absent=counts["当时缺失"], unknown=counts["未核对"])
    target["candidate"] = candidate


def reported_counts(text):
    """The explanatory coverage paragraph must agree with its accompanying run."""
    match = re.search(r"It covers (\d+) scenarios, (\d+) (?:recorded scripts|script runs from \d+ files), "
                      r"(\d+) captures and (\d+) package inventories\..*?matches (\d+) original controls "
                      r"and observes (\d+) button IDs and (\d+) edited fields\.", text)
    require(match, "Missing desktop coverage statement in verification README")
    fields = ("scenarios", "scripts", "captures", "packages", "original_controls", "buttons", "text_fields")
    return dict(zip(fields, map(int, match.groups())))


def check_coverage_statement(stats):
    text = (DOCS / "README.md").read_text()
    counts = reported_counts(text)
    require(all(stats[key] == value for key, value in counts.items())
            and f"script runs from {len(list((ROOT / 'tools/walk').glob('*.txt')))} files" in text
            and f"each of the {stats['relax_tests']} JIT tests" in text
            and f"{stats['python_tests']} separate Python tests" in text,
            f"Coverage in the README does not match this run. Observed { {k:stats[k] for k in counts} } "
            f"and {stats['relax_tests']} JIT tests")


def input_history(out, snapshot):
    """Compare the previous report, the partial pre-fix backup and this full verification."""
    h = read(DOCS / "input-history.json")
    prior, observed, times = h["previous"], h["observed"], h["modified_times_local"]
    for kind in ("captures", "summary"):
        saved = (json.dumps(h["last_" + kind], ensure_ascii=False, indent=2) + "\n").encode()
        require(sha256(saved).hexdigest() == h["last_checksums"][kind + ".json"], "Old report changed " + kind)
    old = h["last_summary"]["stats"]
    require(old["captures"] == len(h["last_captures"]) and
            old["scenarios"] == len({o["scenario"] for o in h["last_captures"].values()}), "Old capture inventory differs")
    updated = h["interim_readme"]
    require(sha256(updated.encode()).hexdigest() == observed["docs/verification/studio-v3/README.md"],
            "Interim documentation does not match the backup")
    claims = reported_counts(updated)
    raw = (json.dumps(prior, ensure_ascii=False, indent=2) + "\n").encode()
    require(sha256(raw).hexdigest() == h["previous_sha256"] and
            all(re.fullmatch(r"[0-9a-f]{64}", key) for key in [*observed.values(), *prior.values(), h["archive_sha256"]]),
            "Invalid verification history")
    require(len(prior) == 332 and len(observed) == 180 and len(prior.keys() & observed.keys()) == 177
            and times.keys() == {k for k in observed if prior.get(k) != observed[k]} and len(times) == 26,
            "Check the coverage of the pre-fix archive")
    current = {**snapshot, **{p.relative_to(ROOT).as_posix(): digest(p) for p in review_files()}}
    initial, final = Counter(), Counter()
    with (out / "input-delta.csv").open("w", newline="", encoding="utf-8") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("path", "backup_vs_previous", "verified_vs_previous", "backup_mtime_local",
                         "previous_sha256", "backup_sha256", "verified_sha256"))
        for k in sorted(prior.keys() | observed.keys() | current.keys()):
            def compare(source, missing):
                if k not in source:
                    return missing
                if k not in prior:
                    return "added"
                return "unchanged" if prior[k] == source[k] else "changed"
            first, now = compare(observed, "not_sampled"), compare(current, "removed")
            initial[first] += 1
            final[now] += 1
            writer.writerow((k, first, now, times.get(k), prior.get(k), observed.get(k), current.get(k)))
    return dict(previous=len(prior), verified=len(current), sampled=len(prior.keys() & observed.keys()),
                overlap=dict(initial), changes=dict(final), paths=sorted(times),
                additions=sorted(observed.keys() - prior.keys()),
                previous_run={k:old[k] for k in claims}, interim_documentation=claims)


def release_report(out, summary, wrist, decisions, gate_records):
    materials = read(out / "materials.json")
    timing = read(out / "fdm-timing.json")
    mesh = read(out / "mesh-audit.json")
    target = read(DOCS / "target-audit.json")
    sources = source_tree()
    snapshot = {**sources, **{p.relative_to(ROOT).as_posix():digest(p) for p in test_files(ROOT)}}
    implementation = fingerprint(sources)
    history = input_history(out, snapshot)
    comparison_sheet(out, snapshot, target)
    for data, script in ((materials, "material_audit.py"), (timing, "fdm_timing.py")):
        require(data["implementation_sha256"] == implementation and data["snapshot_sha256"] == fingerprint(snapshot)
                and data["producer_sha256"] == digest(DOCS / script), f"Run or inputs changed for {script}")
    require(target["candidate"]["implementation_sha256"] == implementation and target["mode"] == "read-only"
            and not any(target[k] for k in ("target_writes", "remote_app_run", "native_build", "deployed"))
            and target["baseline_changes"] == 0 and target["total_targets"] == target["existing"] + target["absent"]
            and len(target["missing_sources"]) + target["registry_installed"] == target["registry_required"]
            and target["widget_assets"] == 43 and all(v > 0 for v in target["locked_metadata"].values()),
            "Invalid target audit")
    grid_changes = {part: [row["engine_grid_errors"],row["packed_grid_errors"]]
                    for part,row in mesh["parts"].items() if row["engine_grid_errors"] != row["packed_grid_errors"]}
    require(grid_changes == {"left_wrist_roll":[7543,7546], "right_wrist_roll":[7543,7546]}
            and mesh["parts"][wrist["blocked"]]["engine_grid_errors"] == wrist["edge_errors"]
            and mesh["parts"][wrist["roll"]["id"]]["engine_grid_errors"] == wrist["roll"]["edge_errors"]
            and mesh["parts"][wrist["preview"]]["closed"] and mesh["closed"] == 4
            and mesh["failed"] == 24, "Unexpected wrist topology or preview")
    check_timing(timing, mesh, wrist)
    partial = [row["id"] for row in decisions if row["status"] == "Partial"]
    require(partial == ["ADR-13","ADR-14","ADR-19","ADR-24"], "Update the outstanding decision list")
    comparisons = [pair for d in decisions for pair in d["comparisons"]]
    drawings = {pair["reference"]: digest(ROOT / "docs/ux/ld" / pair["reference"]) for pair in comparisons}
    require(len(drawings) == target["design_files"] and fingerprint(drawings) == target["design_sha256"],
            "Design references differ from the read-only comparison")
    report = dict(summary, history=history, gate_records=gate_records, timing=timing, materials=check_materials(materials), target=target, comparisons=comparisons,
                  implementation={d["id"]: d["implementation"] for d in decisions},
                  grid_changes=grid_changes, wrist=wrist, partial=partial,
                  wrist_frames=list(read(out/"results.json")["wrist"]["frames"]),
                  mesh={k:mesh[k] for k in ("members","faces","closed","failed","max_error_mm","reversed_faces")})
    write(out / "release.json", report)
    catalog = ROOT / "engine/crates/solid-domain/src/resins.rs"
    # Additional studies can move a frame without changing the number of working links.
    robot, = [r for r in gate_records if r["revision"] == mesh["revision"]]
    require(robot["screen"].startswith("#run-robot/"), "Unexpected robot receipt")
    engineering = frame_template(DOCS / "engineering_template.html")
    for token, destination in {
        "@ROBOT_SCREEN@": robot["screen"].removeprefix("#run-"),
        "@SECTION@": report["wrist_frames"].index("621-wrist-cut.png") + 1,
        "@FINGER@": report["wrist_frames"].index("625-finger-ready.png") + 1,
    }.items():
        require(engineering.count(token) == 1, "Missing engineering link " + token)
        engineering = engineering.replace(token, str(destination))
    runpy.run_path(str(DOCS / "engineering.py"))["render"](
        out, engineering, catalog.read_text(), materials, mesh)
    template = frame_template(DOCS / "handoff_template.html")
    value = json.dumps(report, ensure_ascii=False, separators=(",", ":"), allow_nan=False).replace("<", r"\u003c")
    require(template.count("/*RELEASE*/") == 1, "Missing handoff template marker")
    (out / "handoff.html").write_text(template.replace("/*RELEASE*/", value))


# Keep only fixed fixture messages. Typed text, project paths and the full
# destination of a publication must never enter the searchable layout data.
DISPLAY_CHECKS = {
    "150-enclosure-overload.png": ("lbl_receipt_1", "2.652 / 上限 1.000 mm"),
    "84-cnc-check.png": ("lbl_cnc_tool", "夹具待核"),
    "166-mach-fit.png": ("lbl_review_summary", "88.1%"),
    "612-mach-adjusted-fit.png": ("lbl_review_summary", "99.4%"),
    "202a-beam-conflict.png": ("lbl_receipt_1", "固定面和受力面重叠"),
    "203-beam-faces.png": ("btn_wall_loaded", "施力 #7"),
    "652-quote-200.png": ("q_mold_lot", "31,958.00"),
    "653-quote-20.png": ("q_mold_unit", "1,530.31"),
    "654-quote-2000.png": ("q_mold_unit", "22.74"),
    "655-quote-5000.png": ("q_mold_tool", "60,912.00"),
    "656-quote-copied.png": ("lbl_quote_copy", "已复制 5 条"),
    "657-quote-invalid.png": ("lbl_quote_basis", "检查数量"),
    "659-quote-compact.png": ("q_sls_unit", "25.85"),
    "197i-purchase-quote.png": ("lbl_quote_basis", "外购件试算"),
    "661-wrist-quote.png": ("lbl_quote_basis", "方坯参考"),
    "665-quote-surface.png": ("lbl_quote_basis", "缺少厚度"),
    "643-compare.png": ("lbl_compare_heading", "本件预估 · 200 件"),
    "644-compare-mold.png": ("lbl_compare_budget", "已含模费 ¥30456.00"),
    "645-compare-cnc.png": ("btn_compare_cnc", "¥60.13"),
    "646-compare-sla.png": ("btn_compare_sla", "¥30.08"),
    "647-compare-sls.png": ("btn_compare_sls", "¥25.85"),
    "629a-over-compare.png": ("btn_compare_fdm", "超尺寸"),
    "623a-wrist-mold.png": ("lbl_compare_budget", "方坯参考"),
    "197f-purchase-cnc.png": ("btn_compare_cnc", "外购中"),
    "619-wrist-blocked.png": ("lbl_fdm_reason", "9991 条边"),
    "619a-wrist-roll.png": ("lbl_fdm_reason", "7543 条边"),
    "620-wrist-docked.png": ("btn_fdm_alternative", "left_finger_a"),
    "624-finger-request.png": ("lbl_fdm_layers", "切片中"),
    "624a-finger-cancelled.png": ("lbl_fdm_layers", "未切片"),
    "625-finger-ready.png": ("lbl_fdm_layers", "86 层"),
    "628-finger-cache.png": ("lbl_fdm_layers", "86 层"),
    "628a-finger-detail.png": ("lbl_fdm_layers", "221 层"),
    "629-over-failed.png": ("lbl_fdm_reason", "超出 256 mm"),
    "630-over-retry.png": ("lbl_fdm_reason", "超出 256 mm"),
}
GATE_LABELS = ("清单", "工艺", "基准", "试装", "制造", "图册", "文件", "索引")
GATE_MESSAGES = {"lbl_receipt_1", "lbl_ship_yield_cost", *(f"gate_{i}" for i in range(8))}


def issue_frames(script):
    return re.findall(r"^until issued$[\s\S]*?^@([^\n]+)", script.read_text(), re.M)


def issued_version(nodes):
    labels = [r["name"] for r in nodes if r["id"] == "lbl_ship_export_detail"]
    matches = re.findall(r"/(draft|verified)-([0-9a-f]{16})-", labels[0]) if len(labels) == 1 else []
    require(len(matches) == 1, "Missing or ambiguous revision in the desktop delivery panel")
    kind, revision = matches[0]
    return dict(kind=kind, prefix=revision)


def compare_desktop_receipt(record, groups, frame):
    """Join on the desktop's revision prefix, independent of test order or pass count."""
    published = record["publication"]
    prefix = published["prefix"]
    matches = [k for k, row in groups.items() if row["revision"].startswith(prefix)]
    require(re.fullmatch("[a-f0-9]{16}", prefix) and len(matches) == 1, f"Wrong revision at {frame}")
    ident = matches[0]
    row = groups[ident]
    received = [n for n in record["nodes"] if n["id"] in GATE_MESSAGES]
    text = {n["id"]: n["message"] for n in received}
    require(len(received) == len(text) and text.keys() == GATE_MESSAGES, f"Incomplete gate display at {frame}")
    failed = []
    for i, gate in enumerate(row["release_gates"]):
        mark = "✓" if gate["passed"] else "×"
        expected = f"{mark} {gate['id']} {GATE_LABELS[i]}"
        require(text[f"gate_{i}"] == expected, f"Gate differs at {frame} {gate['id']}")
        if not gate["passed"]:
            failed.append(gate["id"])
    summary = (f"草稿 · {8-len(failed)}/8 通过 · 未通过 " + "、".join(failed) if failed
               else "8/8 工程检查通过 · 仅支持虚拟队列")
    require(published["kind"] == ("draft" if failed else "verified") and text["lbl_receipt_1"] == summary,
            f"Published status or gate totals differ at {frame}")
    fit = row["release_gates"][3]
    trials = fit["trials"]
    if trials:
        count = fit["passing_trials"]
        require(0 <= count <= trials and round(fit["yield_pct"], 1) == round(100 * count / trials, 1),
                f"Inconsistent fit trials at {frame}")
        value = f"{fit['yield_pct']:.1f}% · {count}/{trials} ·"
    else:
        value = "试装不适用" if fit["not_applicable"] else "未估算良率"
    caption = text["lbl_ship_yield_cost"]
    require(value in caption, f"Displayed yield differs at {frame}")
    if row.get("inspection_only"):
        require("修复后核价" in caption and "¥" not in caption, f"Inspection priced as a product at {frame}")
    return ident


def layout_frames(out, results):
    """Makepad returns logical coordinates, including on the 2x Metal desktop."""
    names = {}
    for group, records in (("frames", results), ("startup", read(out/"startup.json")),
                           ("dimensions", read(out/"dimensions.json")), ("metal", {"gpu": read(out/"metal.json")})):
        for run in records.values():
            for name in run.get("frames", run.get("screens", {})):
                if group == "startup":
                    name += ".png"
                key = f"{group}/{name}"
                require(name == Path(name).name and name.endswith(".png") and key not in names, "Bad UI frame " + key)
                if group == "frames":
                    size = run["frames"][name]
                elif group == "metal":
                    size = [v / 2 for v in run["frames"][name]]
                else:
                    with (out / key).open("rb") as stream:
                        size = struct.unpack_from(">II", stream.read(24), 16)
                names[key] = size
    return names


def collect_layout(args, out):
    records = {}
    roots = {"frames": args.captures, "startup": args.startup_captures, "dimensions": args.dimensions_captures,
             "metal": args.metal_captures}
    issues = {name + ".png" for script in (ROOT / "tools/walk").glob("*.txt") for name in issue_frames(script)}
    for key in layout_frames(out, read(out / "results.json")):
        group, frame = key.split("/")
        original = (roots[group] / frame).with_suffix(".ui.json")
        published = group == "frames" and frame in issues
        tree = read(original)
        nodes = []
        for item in tree:
            require(not any(prefix in item.get("name", "") for prefix in ("/Users/", "/private/", "/tmp/", "/home/", "solid-jit-")),
                    f"Local path in captured control {key} {item['id']}")
            node = {"id": item["id"], "bounds": item["bounds"]}
            if item["interactive"]:
                node["interactive"] = True
            if item["disabled"]:
                node["disabled"] = True
            if "unclipped" in item:
                node["unclipped"] = item["unclipped"]
            if (group == "frames" and frame in DISPLAY_CHECKS and node["id"] == DISPLAY_CHECKS[frame][0]) or (
                    published and node["id"] in GATE_MESSAGES):
                node["message"] = item["name"]
            nodes.append(node)
        records[key] = {"ui_sha256": digest(original), "nodes": nodes}
        if published:
            records[key]["publication"] = issued_version(tree)
    encoded = json.dumps(records, ensure_ascii=False, allow_nan=False, separators=(",", ":"))
    require(not any(x in encoded for x in ["/Users/", "/private/tmp/", "/tmp/"]), "Machine paths in layout check")
    (out / "layout.json").write_text(encoded + "\n", encoding="utf-8")


def check_layout(out, results):
    records = read(out / "layout.json")
    expected = layout_frames(out, results)
    require(records.keys() == expected.keys(), "Screen and layout inventories disagree")
    clipped = []
    observations = interactive = 0
    widths = set()
    for frame, record in records.items():
        w, h = expected[frame]
        widths.add(w)
        require(record["nodes"] and re.fullmatch("[0-9a-f]{64}", record["ui_sha256"]),
                "Missing desktop control tree " + frame)
        for row in record["nodes"]:
            key, bounds = row["id"], row["bounds"]
            x, y, width, height = bounds
            observations += 1
            interactive += int(row.get("interactive", False))
            require(all(map(isfinite, bounds)) and min(width, height) > 0 and min(x, y) >= -.5
                    and x+width <= w+.5 and y+height <= h+.5, f"Invalid visible rectangle {frame} {key}")
            if "unclipped" in row:
                clipped.append((frame, key))
            if re.fullmatch(r"btn_(?:sim_s|mv_)\d+", key):
                require(min(width, height) >= 15.95, f"Reduced playback target {frame} {key}")
    require(not clipped, f"Clipped widgets on the desktop {clipped[:12]}")

    def node(frame, key):
        matched = [r for r in records["frames/" + frame]["nodes"] if r["id"] == key]
        require(len(matched) == 1, f"Missing or ambiguous widget {frame} {key}")
        return matched[0]

    for frame, (control, word) in DISPLAY_CHECKS.items():
        require(word in node(frame, control)["message"], f"Unexpected desktop message at {frame}/{control}")
    base = "443-default.png"
    require(list(expected["frames/" + base]) == [1440, 900] and
            node(base, "viewport_3d")["bounds"][2:] == [1132, 586] and
            node(base, "top_bar")["bounds"][3] == 40 and node(base, "status_bar")["bounds"][3] == 22,
            "Reassess the reported ADR-01 proportions")
    message = node("150-enclosure-overload.png", "lbl_receipt_1")
    cnc = node("84-cnc-check.png", "lbl_cnc_tool")
    notice = message["message"]
    require("工艺组合" in notice and "变形" in notice and "2.652 / 上限 1.000 mm" in notice
            and message["bounds"][3] > 60 and notice.endswith("mm"),
            "Incomplete rejected manufacturing alternatives")
    require("夹具待核" in cnc["message"] and cnc["bounds"][3] > 16, "CNC fixture warning lost its second line")
    require(node("387-study-arrival.png", "study_query")["bounds"][3] >= 30 and
            node("32-reviewed.png", "trade_next")["bounds"][2] >= 21, "Clipped study or frontier controls")
    by_group = Counter(key.split("/")[0] for key in records)
    return dict(frames=len(records), by_group=dict(by_group), observations=observations, interactive=interactive,
                clipped=len(clipped),
                widths=sorted(widths), warning_characters=len(notice))


def frame_template(file):
    """Keep pages self-contained and share the frame navigation behavior."""
    html = file.read_text()
    require(html.count("/*BOOKMARK*/") == 1, "Missing frame navigation in " + file.name)
    return html.replace("/*BOOKMARK*/", (ROOT / "tools/review_bookmark.js").read_text())


def render_layout(out, results, stats):
    sizes = layout_frames(out, results)
    records = read(out / "layout.json")
    items = []
    labels = {k: title for group in SCENARIOS.values() for k, title in group.items()}

    def include(group, name, topic, route):
        key = group + "/" + name
        items.append(dict(group=group, file=key, topic=topic, size=sizes[key], route=route,
                          nodes=records[key]["nodes"]))

    for scene, run in results.items():
        for i, name in enumerate(run["frames"], 1):
            include("frames", name, labels[scene], f"walkthrough.html#run-{scene}/{i}")
    for code, start in read(out/"startup.json").items():
        for title in start["screens"]:
            include("startup", title + ".png", code + " · " + start["case"], "walkthrough.html#" + code)
    for key, item in read(out/"dimensions.json").items():
        for name in item["screens"]:
            include("dimensions", name, "切片尺寸与比例复核 · " + key, "index.md#toolpath-measurements")
    for name in read(out/"metal.json")["frames"]:
        include("metal", name, "高分屏文件夹导入与恢复", "metal.json")
    require(len(items) == len(records) == stats["frames"] and {i["file"] for i in items} == records.keys(),
            "Widget inspector is missing screens")
    template = frame_template(DOCS / "layout_template.html")
    require(template.count("/*LAYOUT*/") == 1, "Missing layout marker")
    data = json.dumps(dict(frames=items, stats=stats), ensure_ascii=False,
                      separators=(",", ":"), allow_nan=False).replace("<", r"\u003c")
    (out / "layout.html").write_text(template.replace("/*LAYOUT*/", data))


def check_clause_totals(items):
    """Keep the two handoff summaries consistent with the underlying decisions."""
    frames = {c["frame"] for row in items for c in row["captures"]}
    counts = Counter(row["assessment"] for row in items)
    en = (DOCS / "README.md").read_text()
    zh = (DOCS / "HANDOFF.zh-CN.md").read_text()
    require(f"{len(items)} numbered items" in en and f"{len(frames)} distinct desktop captures" in en
            and f"{len(items)} 条正文" in zh and f"{len(frames)} 张不同的实机截图" in zh,
            "ADR sample totals disagree with the handoff summaries")
    for label, wording in [("范围受限", "with limited coverage"), ("对照通过", "items directly demonstrated"),
                           ("实现差异", "concrete differences"), ("待补证", "needing additional evidence"),
                           ("后续修订", "revised by later decisions")]:
        require(f" {counts[label]} {wording}" in en and re.search(rf"(?<!\d){counts[label]} 条{label}", zh),
                f"ADR tally for {label} disagrees with the handoff summaries")
    links = sum(len(row["captures"]) for row in items)
    require(f"{links} control links" in en and f"{links} 处控件定位" in zh,
            "Control link totals disagree with the handoff summaries")
    return dict(clauses=len(items), assessments=dict(counts), captures=len(frames), links=links)


def render_clauses(out, decisions, results, layouts, publications):
    """Each numbered item and nested bullet maps to an exact source line and captured context."""
    product = PRODUCT.read_text().splitlines()
    expected = []
    groups = {}
    for decision in decisions:
        key, line = decision["id"], int(decision["line"])
        groups[key] = dict(title=decision["title"], design=decision["comparisons"][0]["code"],
                           scope=decision["implementation"]["scope"])
        inside = False
        for i in range(line, len(product)):
            text = product[i]
            if text.startswith("- **决策"):
                inside = True
            elif text.startswith(("#", "- **", "---")):
                if inside or text.startswith("#"):
                    break
            elif inside and re.match(r"^\s+(?:\d+\.|[-*]) ", text):
                expected.append((key, i + 1))
    catalog = rows(DOCS / "clauses.csv")
    require([(r["id"], int(r["line"])) for r in catalog] == expected, "Unmapped, repeated or misplaced ADR clause")
    labels = ["实现差异", "待补证", "范围受限", "后续修订", "对照通过"]
    comparisons = []
    for r in catalog:
        line = int(r["line"])
        keys = r["frames"].split()
        require(r["assessment"] in labels and r["subject"].strip() and r["observation"].strip()
                and keys and len(keys) == len(set(keys)), f"Incomplete or ambiguous assessment at line {line}")
        captures = []
        controls = r["controls"].split()
        require(len(controls) == len(keys), f"Missing control link at line {line}")
        for key, control in zip(keys, controls):
            name = snapshot_name(key, results, results)
            nodes = layouts["frames/" + name]["nodes"]
            require(re.fullmatch("[a-zA-Z][a-zA-Z0-9_]*", control)
                    and sum(n["id"] == control for n in nodes) == 1, f"Ambiguous control at L{line} {name}/{control}")
            scene, = [k for k, v in results.items() if name in v["frames"]]
            position = list(results[scene]["frames"]).index(name) + 1
            capture = dict(frame=name, route=f"#run-{scene}/{position}", scene=scene, control=control)
            if name in publications:
                receipt = publications[name]
                capture.update(revision=receipt["revision"], passed=receipt["release_gates_passed"])
            captures.append(capture)
        comparisons.append(dict(r, original=product[line - 1].strip(), captures=captures))
    data = dict(groups=groups, items=comparisons, labels=labels)
    template = frame_template(DOCS / "adr_template.html")
    require(template.count("/*CLAUSES*/") == 1, "Missing ADR template marker")
    payload = json.dumps(data, ensure_ascii=False, separators=(",", ":"), allow_nan=False).replace("<", r"\u003c")
    (out / "adr.html").write_text(template.replace("/*CLAUSES*/", payload))
    return check_clause_totals(comparisons)


def regressions(out, original=None):
    """Pin all replays to the source snapshot and rerun their assertions offline."""
    cases = read(ROOT / "tools/fixtures/regressions/cases.json")
    producer = {name: digest(DOCS / name) for name in ("regression_audit.py", "regression_results.py")}
    check = runpy.run_path(str(DOCS / "regression_results.py"))["check"]
    media = out / "regressions"
    if original:
        results = read(original / "results.json")
        require(read(original / "producer.json") == producer, "Regression driver changed since capture")
        check(results, original, cases)
        media.mkdir()
        for name, result in results.items():
            for key in result["screens"]:
                shutil.copyfile(original / name / (key + ".png"), media / f"{name}--{key}.png")
        write(out / "regressions.json", {"producer": producer, "launches": results})
        return
    evidence = read(out / "regressions.json")
    results = evidence["launches"]
    require(evidence["producer"] == producer, "Stale regression driver")
    snapshot = {**source_tree(), **{p.relative_to(ROOT).as_posix(): digest(p) for p in test_files(ROOT)}}
    require({row["snapshot"] for row in results.values()} == {fingerprint(snapshot)}, "Stale regression captures")
    check(results, media, cases, flat=True)
    template = frame_template(DOCS / "regression_template.html")
    raw = json.dumps(dict(results=results, cases=cases), ensure_ascii=False, allow_nan=False,
                     separators=(",", ":")).replace("<", r"\u003c")
    require(not any(x in raw for x in ("/Users/", "/private/", "/tmp/")), "Private path in regression report")
    require(template.count("/*DATA*/") == 1, "Missing regression template marker")
    (out / "regressions.html").write_text(template.replace("/*DATA*/", raw))
    return {"regression_launches": len(results),
            "regression_screens": sum(len(row["screens"]) for row in results.values())}


def dispatch_report(out, original=None):
    """Cross-check the shared clip with and without a second printable member."""
    source = original or out
    snapshot = {**source_tree(), **{p.relative_to(ROOT).as_posix(): digest(p) for p in test_files(ROOT)}}
    signature, implementation = fingerprint(snapshot), fingerprint(source_tree())
    check = runpy.run_path(str(DOCS / "dispatch_results.py"))["check"]
    template = (DOCS / "dispatch_template.html").read_text()
    require(template.count("/*DISPATCH*/") == 1, "Missing dispatch template marker")
    results = []
    for name in DISPATCH_RUNS:
        filename = name + ".json"
        result = read(source / filename)
        require(result["implementation_sha256"] == implementation and result["snapshot_sha256"] == signature,
                "Different source for multi-part dispatch")
        manifest = check(result, source / name, DOCS)
        results.append(result)
        if original:
            write(out / filename, result)
            shutil.copytree(source / name, out / name, ignore=shutil.ignore_patterns(".DS_Store"))
        else:
            data = dict(result, fit=manifest["release_gates"][3])
            raw = json.dumps(data, ensure_ascii=False, allow_nan=False, separators=(",", ":")).replace("<", r"\u003c")
            (out / (name + ".html")).write_text(template.replace("/*DISPATCH*/", raw))
    require(len({r["queue"][0]["file_sha256"] for r in results}) == 1 and
            len({r["package"]["revision"] for r in results}) == len(results),
            "The shared print or the identities of the two releases changed")
    return dict(dispatch_jobs=sum(len(r["queue"]) for r in results), dispatch_launches=len(results),
                dispatch_screens=sum(len(r["screens"]) for r in results),
                dispatch_events=sum(len(r["events"]) for r in results))


def mcp_report(out, bore):
    record = read(out / "mcp.json")
    snapshot = {**source_tree(), **{p.relative_to(ROOT).as_posix(): digest(p) for p in test_files(ROOT)}}
    require(record["snapshot_sha256"] == fingerprint(snapshot)
            and record["implementation_sha256"] == fingerprint(source_tree())
            and record["producer_sha256"] == digest(DOCS / "mcp_audit.py")
            and record["studies_sha256"] == digest(DOCS / "member_studies.py"), "Stale MCP walkthrough")
    check = runpy.run_path(str(DOCS / "mcp_results.py"))["check"]
    observations = check(record, bore, digest(out / receipt_link(bore)))
    require(len(observations) == len(record["exchanges"]), "Missing MCP response validation")
    comparison = read(out/"mesh-audit.json")["parts"]
    imported = record["exchanges"][record["studies_begin"]]["result"]["assembly"]["parts"]
    require({p["part_id"]:(p["metrics"]["mesh_sha256"],p["metrics"]["boundary_edges"]) for p in imported}
            == {key:(v["output_sha256"],v["engine_grid_errors"]) for key,v in comparison.items()},
            "Robot estimates and independently checked visual meshes differ")
    template = (DOCS / "mcp_template.html").read_text()
    raw = json.dumps(dict(record, observations=observations), ensure_ascii=False, allow_nan=False,
                     separators=(",", ":")).replace("<", r"\u003c")
    require(not any(t in raw for t in ["/Users/", "/private/", "/tmp/"]), "Machine path in MCP report")
    require(template.count("/*MCP*/") == 1, "Missing MCP template marker")
    (out / "mcp.html").write_text(template.replace("/*MCP*/", raw))
    return dict(mcp_tools=len(record["tools"]), mcp_calls=len(record["exchanges"]),
                mcp_refusals=sum(item["rejected"] for item in record["exchanges"]))


def copy_quotations(out, source, reopened):
    """Accept only the two reports and named images from the isolated quotation runs."""
    dest = out / "quotations"
    dest.mkdir()
    for folder, report, pattern in [
            (source,"quotations.json",r"(robot|electronics|mixed|mechanical|sample[1-8])-[0-9]{2}\.png"),
            (reopened,"repriced.json",r"saved-(purchase|return|(fdm|sla)-(200|5000))\.png")]:
        require(not folder.is_symlink() and folder.is_dir(), "Missing desktop quotation evidence")
        for item in folder.iterdir():
            require(item.is_file() and not item.is_symlink(), "Unexpected quote file")
            if item.name == report:
                shutil.copyfile(item,out/item.name)
            else:
                require(re.fullmatch(pattern,item.name), "Unexpected quotation image "+item.name)
                shutil.copyfile(item,dest/item.name)


def write_member_prices(out, assemblies):
    """Keep actual estimates separate from rectangular stock comparisons, including in a spreadsheet."""
    labels = {"fdm":"FDM", "mold":"注塑", "cnc":"CNC", "sla":"SLA", "sls_mjf":"SLS/MJF"}
    with (out/"process-members.csv").open("w", encoding="utf-8-sig", newline="") as f:
        writer = csv.writer(f)
        writer.writerow(["装配","导入文件","零件 ID","X (mm)","Y (mm)","Z (mm)","初始分配","批量",
                         "比较工艺","核价依据","问题边数","几何初筛","零件试算 (元/件)","方坯参考 (元/件)",
                         "整批估算 (元)","其中模费 (元)","较当前 (元/件)","复核建议","网格 SHA-256","MCP 调用编号"])
        for group in assemblies:
            for member in group["members"]:
                study = member["study"]
                prices = {r["process"]:r for r in study["processes"]}
                block = study["budget_basis"] == "solid_stock"
                flat = study["budget_basis"] == "unavailable"
                purchased = study["assigned"] == "standard_hardware"
                for key, name in labels.items():
                    r = prices[key]
                    note = "修复网格后重新核价" if block else "待复核工艺"
                    if flat:
                        note = "缺少厚度，待补全几何"
                    if purchased:
                        note = "外购中，先核对采购规格"
                    rate = r["unit_cost_cny"]
                    cells = [group["title"],group["file"],study["part_id"],
                             *(round(x,4) for x in member["size_mm"]),
                             "外购" if purchased else labels[study["assigned"]],study["batch_qty"],name,
                             "缺少厚度" if flat else "同尺寸实心方坯" if block else "零件实体", member["edges"],note,
                             None if block else rate,rate if block else None,r["batch_cost_cny"],
                             r["tooling_included_cny"],r["difference_per_piece_cny"],r["next_check"],member["mesh_sha256"],member["rpc"]]
                    require(not any(isinstance(v,str) and v.lstrip().startswith(("=","+","-","@")) for v in cells),
                            "Unexpected formula in example export")
                    writer.writerow(cells)


def sample_archive(files):
    """Build one deterministic set of CAD inputs for the desktop checks and user download."""
    require(files["slides.urdf"] == (ROOT/"tools/fixtures/guide.urdf").read_bytes()
            and files["array.step"] == (ROOT/"shared/solid-geometry/tests/data/instances.step").read_bytes(),
            "Demo models no longer match source fixtures")
    data = BytesIO()
    with zipfile.ZipFile(data, "w", compression=zipfile.ZIP_STORED) as archive:
        files = {**files, "README.zh-CN.md": (DOCS/"samples.zh-CN.md").read_bytes()}
        for name,content in sorted(files.items()):
            entry = zipfile.ZipInfo("Solid-Studio-Samples/" + name)
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            archive.writestr(entry,content)
    return data.getvalue()


def render_processes(out, results, mcp, mixed):
    """Use the selected desktop frames and the independent engine record without recomputing prices."""
    checks = results["compare"]["checks"]
    validator = runpy.run_path(str(DOCS / "mcp_results.py"))
    _, designs = validator["check_trials"](mcp)
    files = validator["trial_files"](mcp)
    (out/"process-samples.zip").write_bytes(sample_archive(files))
    study = designs[0]["trials"][1]["study"]
    require(study == checks["study"] and checks["approved"] is False and checks["batch"] == 200
            and checks["unit_cost_cny"] == {"fdm":10.72,"mold":159.79,"cnc":60.13,"sla":30.08,"sls":25.85}
            and study["assigned"] == "fdm" and study["part_id"] == "coupling",
            "The desktop trial and separate CLI and MCP sessions must agree")
    _, assemblies = validator["assembly_studies"](mcp)
    snapshot = {**source_tree(), **{p.relative_to(ROOT).as_posix(): digest(p) for p in test_files(ROOT)}}
    quotation = runpy.run_path(str(DOCS / "quote_results.py"))
    basis = quotation["plate_basis"](designs[0]["trials"], mcp)
    check = quotation["check"]
    names, samples = check(read(out/"quotations.json"), out/"quotations", assemblies, designs, mcp,
                           fingerprint(snapshot), digest(out/"process-samples.zip"))
    sample_screens = len(samples)
    reopened = read(out/"repriced.json")
    graph, = [r["result"]["assembly"] for r in mcp["exchanges"][mcp["studies_begin"]:]
              if r["tool"]=="cad_load_assembly" and r["result"]["assembly"]["loaded_source_sha256"]==mixed["source_sha256"]]
    confirm = runpy.run_path(str(DOCS / "quote_reopen.py"))["check"]
    after = confirm(reopened,out/"quotations",graph,fingerprint(snapshot),mixed)
    for group in assemblies:
        if group["scene"] == "mixed":
            for item in group["members"]:
                if item["study"]["part_id"] in after:
                    item["reopened"] = after[item["study"]["part_id"]]
    write_member_prices(out, assemblies)
    for samples in [*(d["trials"] for d in designs), *(a["members"] for a in assemblies)]:
        for sample in samples:
            index = sample["rpc"] - 3
            item = mcp["exchanges"][index]
            require(item["result"]["study"] == sample["study"], "Mismatched trial receipt")
            pos = sum(c["tool"] == item["tool"] for c in mcp["exchanges"][:index+1])
            sample["record"] = f"mcp.html#{item['tool']}/{pos}"

    def screen(key, name):
        frames = list(results[key]["frames"])
        file = name + ".png"
        require(file in frames and results[key]["frames"][file] == [1440,900], "Missing desktop image " + file)
        return dict(src="frames/"+file, run=f"walkthrough.html#run-{key}/{frames.index(file)+1}")

    prices = results["quotes"]["checks"]
    require(prices["project_quantity"] == 200 and prices["part"] == study["part_id"]
            and prices["copied_rows"] == 5 and prices["columns"] ==
            ["unit_cny","batch_cny","tooling_cny","delta_cny"], "Unexpected quotation columns")
    shots = {}
    require(len(designs[0]["trials"]) == 4, "Missing quotation sample")
    for sample, marker in zip(designs[0]["trials"], (653,652,654,655)):
        raw = sample["study"]
        n = str(raw["batch_qty"])
        expected = {row["process"].removesuffix("_mjf"):
                    [row[k] for k in ("unit_cost_cny","batch_cost_cny","tooling_included_cny",
                                      "difference_per_piece_cny")] for row in raw["processes"]}
        require(prices["prices"][n] == expected, "Desktop and MCP quotations differ for quantity " + n)
        shots[n] = screen("quotes", f"{marker}-quote-{n}")
    gallery = {k:screen("compare", f) for k,f in [
        ("fdm","643-compare"), ("mold","644-compare-mold"), ("cnc","645-compare-cnc"),
        ("sla","646-compare-sla"), ("sls_mjf","647-compare-sls")]}
    cases = {k:screen(run, f) for k,run,f in [
        ("size","oversized","629a-over-compare"), ("group","oversize","69a-lock-sla-study"),
        ("purchase","mixed","197f-purchase-cnc"), ("repair","wrist","623a-wrist-mold")]}
    template = (DOCS/"process_template.html").read_text()
    walk = runpy.run_path(str(DOCS / "tour_zh.py"))["stops"](results, SCENARIOS)
    data = json.dumps({"designs":designs, "costBasis":basis, "gallery":gallery, "priceShots":shots, "cases":cases, "walk":walk,
                       "assemblies":assemblies, "meshes":mcp["trial_meshes"]},
                      ensure_ascii=False, allow_nan=False, separators=(",",":")).replace("<", r"\u003c")
    require(template.count("/*TRIALS*/") == template.count("/*GEOMETRY*/") == template.count("/*GUIDE*/") == template.count("/*MEMBERS*/") == 1,
            "Missing process gallery or tour")
    template = template.replace("/*GEOMETRY*/", (DOCS / "process_viewer.js").read_text())
    template = template.replace("/*MEMBERS*/", (DOCS / "process_members.js").read_text())
    template = template.replace("/*GUIDE*/", (DOCS / "process_guide.js").read_text())
    (out/"processes.html").write_text(template.replace("/*TRIALS*/",data))
    return {"quotation_launches":len(assemblies), "quotation_screens":len(names),
            "sample_launches":len(designs), "sample_screens":sample_screens, "sample_rows":len(gallery)*sample_screens,
            "quotation_rows":len(gallery)*len(names), "repriced_screens":len(reopened["screens"])}


def render(out):
    payload = {name: read(out / (name + ".json")) for name in PAYLOADS}
    tests = read(out / "tests.json")
    require(len(set(tests["python_cases"])) == len(tests["python_cases"]) == tests["python_tests"]
            and any(case.endswith(".test_zip_instructions_link_to_the_reviewed_files_from_archive_root")
                    for case in tests["python_cases"]), "Incomplete Python test record")
    require(tests["check"]["implementation_sha256"] == fingerprint(source_tree())
            and tests["check"]["targets"].keys() == {"solid-cli", "solid-studio"}
            and all(v["crates"] > 0 and v["errors"] == 0 for v in tests["check"]["targets"].values())
            and tests["references"]["calculix"] and tests["references"]["occt_exact_shape"]
            and tests["references"]["so102"] in ("incomplete_input_rejection", "bundle_supplied"),
            "Missing type or fixture evidence")
    results = payload["results"]
    stats = verify_run(payload, tests)
    check_coverage_statement(stats)
    stats["layout"] = check_layout(out, results)
    render_layout(out, results, stats["layout"])
    findings, decisions = merge(results, tests)
    layouts = read(out / "layout.json")
    publications = {}
    runs = scenarios(payload)
    groups = check_receipts(out, payload["inventory"])
    assemblies = dict(robot="adora_nano", electronics="e04", mechanical="bearing", mixed="mixed", load="beam",
                      fdm="hole22", document="arm", overlap="overlap", mold="gated", powder="air", presets="plain",
                      resin="vat", milling="angle", milling_bores="bores", milling_holder="deepbore", morph="housing",
                      association="linked", guide="导轨与双滑块")
    # Use the first screen after the desktop acknowledges each publication.
    # The revision displayed at that time identifies the manifest for the screenshot.
    targets = {}
    for scenario in runs:
        key = scenario["key"]
        if key not in assemblies:
            continue
        name = assemblies[key]
        group = sorted(k for k in groups if k[0] == name)
        frames = list(scenario["frames"])
        snapshots = []
        for script in scenario["scripts"]:
            snapshots.extend(issue_frames(ROOT / "tools/walk" / script["file"]))
        require(group and len(group) == len(snapshots), "Missing handoff screens " + key)
        scenario["manifests"] = []
        for shot in snapshots:
            frame = shot + ".png"
            record = layouts["frames/" + frame]
            ident = compare_desktop_receipt(record, groups, frame)
            require(ident in group and ident not in targets, f"Unknown or repeated delivery for {frame}")
            target = f"#run-{key}/{frames.index(frame)+1}"
            targets[ident] = target
            row = groups[ident]
            publications[frame] = row
            scenario["manifests"].append(dict(screen=target, receipt=receipt_link(row), passed=ident[1],
                                              files=row["total_files"], status=row["status"]))
    require(groups.keys() == targets.keys() and len(groups) == sum("publication" in x for x in layouts.values()),
            "Unlinked manifests")
    stats["requirements"] = render_clauses(out, decisions, results, layouts, publications)
    cases = []
    for key, title in CASES:
        d = results[key]["checks"]
        failed = d.get("failed", [])
        passed = d.get("passed", d.get("gates"))
        status = d.get("status", "validated" if d.get("gates") == 8 else "unknown")
        require(set(failed) <= {f"G{i}" for i in range(1,9)} and len(set(failed)) + passed == 8 and
                status == ("draft" if failed else "validated"), "Inconsistent gate count for " + key)
        case = {"name": title, "status": status, "files": d["files"], "passed": passed, "failed": failed,
                "cost": d.get("unit_cny", ""), "screen": targets[(assemblies[key],passed)]}
        receipt = groups[(assemblies[key], passed)]
        require(receipt["status"] == status and receipt["total_files"] == d["files"] and failed ==
                [g["id"] for g in receipt["release_gates"] if not g["passed"]], "Wrong manifest for " + key)
        case.update(receipt=receipt_link(receipt))
        if key in ("mechanical", "electronics"):
            prior = d["original_draft"]
            old = groups[(assemblies[key], prior["passed"])]
            fit = receipt["release_gates"][3]
            require(all(q["release_gates"][3]["trials"] == 1000 and
                        q["release_gates"][3]["passing_trials"] == r["trial_passes"] and q["revision"] == r["revision"]
                        for q,r in [(receipt,d), (old, prior)]), "Incorrect trial or revision for " + key)
            case.update(prior_receipt=receipt_link(old), drift=round(fit["estimated_tip_drift_mm"],2),
                        limit=fit["tip_drift_limit_mm"], risk_members=receipt["release_gates"][4]["structural_risks"],
                        contact=fit.get("contact_pair") or [])
            require(set(prior["failed"]) == set(failed) | {"G3"}, "Unexpected prior gates for " + key)
            require(case["drift"] > case["limit"] and
                    (case["contact"] == ["part_001", "part_003"] if key == "electronics"
                     else case["risk_members"] == ["bearing_part_03"]), "Changed release reason " + key)
            case.update(before=targets[(assemblies[key], prior["passed"])], previous=prior["passed"],
                        samples=[prior["trial_passes"], d["trial_passes"]])
        cases.append(case)
    starts = launches(out)
    replays = dimensions(out)
    scale = measurements(replays, findings)
    supplementary_counts = {"dimension_launches": len(replays), "dimension_screens": sum(len(r["screens"]) for r in replays.values()),
                            "dimension_jobs": sum("job" in r for r in replays.values()),
                            "dimension_layers": sum(r["job"]["layers"] for r in replays.values() if "job" in r),
                            "launches": len(starts), "launch_screens": sum(len(x["current"]) for x in starts),
                            "launch_tool_calls": sum(len(x["launch"]["requests"])-3 for x in starts),
                            "metal_screens": len(read(out / "metal.json")["frames"])}
    supplementary_counts.update(regressions(out))
    supplementary_counts.update(dispatch_report(out))
    supplementary_counts.update(mcp_report(out, groups[("hole22", 8)]))
    supplementary_counts.update(render_processes(out, results, read(out / "mcp.json"),groups[("mixed",6)]))
    stats.update(checked_files=sum(m["total_files"] for m in groups.values()),
                 validated_packages=sum(m["all_validated"] for m in groups.values()),
                 draft_packages=sum(not m["all_validated"] for m in groups.values()))
    summary = {"stats": stats, "supplementary": supplementary_counts, "cases": cases, "findings": dict(Counter(i["status"] for i in findings)),
               "decisions": dict(Counter(d["status"] for d in decisions))}
    write(out / "summary.json", summary)
    by_revision = {row["revision"]: frame for frame, row in publications.items()}
    gate_records = [
        dict(assembly=row["assembly_name"], revision=row["revision"], batch=row["batch_qty"],
             receipt=receipt_link(row), screen=targets[key], capture=by_revision[row["revision"]], files=row["total_files"],
             passed=row["release_gates_passed"], gates=row["release_gates"])
        for key, row in sorted(groups.items())
    ]
    release_report(out, summary, results["wrist"]["checks"], decisions, gate_records)
    runpy.run_path(str(DOCS / "tour.py"))["render"](
        out, runs, summary, gate_records, DOCS, tests, source_tree(), frame_template(DOCS / "tour_template.html"))
    content = dict(summary, findings=findings, decisions=decisions, runs=runs, starts=starts)
    template = frame_template(ROOT / "tools/review_template.html")
    value = json.dumps(content, ensure_ascii=False, separators=(",", ":")).replace("<", r"\u003c")
    (out / "walkthrough.html").write_text(template.replace("/*DATA*/", value))
    lines = ["# Verification index", "", "[Guided tour](index.html) · [五工艺对比](processes.html) · [中文功能走查](processes.html#tour/hub) · [Release checks](index.html#release) · [Engineering evidence](engineering.html) · [Multi-part print queue](dispatch.html) · [Test index](index.html#tests) · [Repair log](REPAIRS.md) · [Replay 11 findings](regressions.html) · [65 MCP tools](mcp.html) · [本机验收](handoff.html) · [逐条核对 ADR](adr.html) · [逐文件差异](pending-files.csv) · [Compare screens](walkthrough.html) · [Review scope and limits](README.md) · [Independent mesh comparisons](mesh-audit.json)",
             "", f"{stats['scenarios']} scenarios produced {stats['captures']} captures and {stats['actions']:,} "
             f"observed events. The complete run exercised {stats['buttons_clicked']} buttons, "
             f"{stats['text_fields_changed']} text fields and all {stats['original_exercised']} original controls. "
             f"{stats['relax_tests']} JIT tests and {stats['python_tests']} Python tests passed.", "",
             "[Toolpath measurements](#toolpath-measurements) · [Launch checks](#launch-checks) · [Request trace](startup.json) · [FDM timing](fdm-timing.json) · [Material sweep](materials.json) · [STEP runtime](step-runtime.json) · "
             "[High-DPI folder check](metal.json) · [Unchanged input fingerprints](preserved.json)", "",
             f"The [line-by-line review](adr.html) connects {stats['requirements']['clauses']} decision items "
             f"to {stats['requirements']['captures']} distinct desktop captures. The [assessment table](clauses.csv) "
             "records functional differences, superseding decisions and areas without sufficient evidence.", "",
             f"[Inspect controls on the real desktop](layout.html). The [visible widget bounds](layout.json) cover {stats['layout']['frames']} desktop frames and "
             f"{stats['layout']['observations']:,} widget observations. The renderer reported zero clipped bounds. "
             "These checks do not detect every glyph overflow, occlusion or disabled action.", "",
             "The [input comparison](input-delta.csv) lists the previous verification, a partial pre-fix snapshot and "
             "the current run. A missing backup entry means the file was outside the sample. "
             "The [history](input-history.json) preserves both sets of earlier hashes.", "",
             "## Package results", "", "| Fixture | State | Files | Gates | Unresolved | Estimated CNY per unit |",
             "|---|---|---:|---:|---|---:|"]
    for case in cases:
        current = f"[{case['name']}](walkthrough.html{case['screen']})"
        before = f"[{case['previous']}/8](walkthrough.html{case['before']}) → " if "before" in case else ""
        lines.append(f"| {current} | [{case['status']}]({case['receipt']}) | {case['files']} | {before}{case['passed']}/8 | "
                     f"{', '.join(case['failed']) or 'None'} | {case['cost'] or '—'} |")
    lines += ["", "### All package manifests", "",
              f"The collector verified the size and SHA-256 of {stats['checked_files']} files against these original manifests. "
              f"It found {stats['draft_packages']} drafts and {stats['validated_packages']} local passes. "
              "A manifest describes a specific revision. Later edits can withdraw approval. "
              "The report contains no executable manufacturing package.",
              "", "| Assembly | Revision | Gates | Open | Files | Result |", "|---|---|---|---|---:|---|"]
    for (name, passed), r in sorted(groups.items()):
        open_ids = ", ".join(g["id"] for g in r["release_gates"] if not g["passed"]) or "None"
        lines.append(f"| [{name}](walkthrough.html{targets[(name,passed)]}) | [{r['revision'][:14]}]({receipt_link(r)}) | {passed}/8 | {open_ids} | "
                     f"{r['total_files']} | {r['status']} |")
    lines += ["", "## Decisions", "", "| ADR | Original | Current evidence | Scope |", "|---|---|---|---|"]
    for d in decisions:
        link = f"[{d['id']} · {d['title']}](../../product/PRD_AND_ADR.md#L{d['line']})"
        lines.append(f"| {link} | {d['before']} | **{d['status']}** · {d['verified']} | {d['remaining']} |")
    lines += ["", "## Implementation and regression tests", "",
              "These links locate tested behavior in the current snapshot. A passing test covers its own assertions. "
              "The assessment above and the scope notes below identify the remaining gaps.",
              "", "| Decision | 评审边界 | Source locations | Passing tests |", "|---|---|---|---|"]
    for d in decisions:
        mapping = d["implementation"]
        def anchors(items):
            return "<br>".join(f"[{s['name']} · L{s['line']}](../../../{s['path']}#L{s['line']})" for s in items)
        lines.append(f"| [{d['id']}](walkthrough.html#{d['id']}) | {mapping['scope']} | "
                     f"{anchors(mapping['code'])} | {anchors(mapping['tests'])} |")
    lines += ["", "## Design comparisons", "",
              "The reference images illustrate intended interactions. The JIT screens record the tested behaviour. "
              "The selected models and viewport sizes can differ. Open the session to inspect earlier and later steps.",
              "", "| Decision | Design | JIT desktop | Implementation review |", "|---|---|---|---|"]
    for d in decisions:
        for pair in d["comparisons"]:
            lines.append(f"| [{d['id']}](walkthrough.html#{d['id']}) | "
                         f"[{pair['code']}](../../ux/ld/{pair['reference']}) | "
                         f"[{pair['frame']}](walkthrough.html{pair['route']}) | {pair['review']} |")
    lines += ["", "## Findings", "", "| Finding | Outcome | Evidence and implementation |", "|---|---|---|"]
    for i in findings:
        link = f"[{i['id']}](walkthrough.html#{i['id']}) · {i['priority']} · {i['title']}"
        screens = " · ".join(f"[{Path(f).stem}](frames/{f})" for f in i["current"])
        sources = " · ".join(f"[{Path(f).name}](../../../{f})" for f in i["implementation"].split())
        lines.append(f"| {link} | **{i['status']}** · {i['verification']} {i['remaining']} | {screens}<br>{sources} |")
    lines += ["", "## Walkthrough by task", "", "| Scenario | Screens | Recorded events | Scripts |",
              "|---|---:|---:|---|"]
    for item in runs:
        link = f"[{item['title']}](walkthrough.html#{item['id']})"
        scripts = " · ".join(f"[{s['label']}](../../../tools/walk/{s['file']})" for s in item["scripts"])
        lines.append(f"| {link} | {len(item['frames'])} | {item['events']} | {scripts} |")
    lines += ["", "## Launch checks", "", "Each launch uses a fresh Studio process, workspace and engine. "
              "These 40 images are separate from the scenario count. The [replay](startup_audit.py) records only "
              "selected request fields and labels. The abbreviated paths in the trace use `%APP%` for the test workspace.",
              "", "| Launch | Result | Updated desktop |", "|---|---|---|"]
    for item in starts:
        link = f"[{item['id']}](walkthrough.html#{item['id']}) · {item['title']}"
        pictures = " · ".join(f"[{p[:-4]}](startup/{p})" for p in item["current"])
        lines.append(f"| {link} | {item['verification']} | {pictures} |")
    lines += ["", "## Toolpath measurements", "",
              "The [dimension replay](dimension_audit.py) used SHA-256 matches for the [original fixtures](../../review/studio-v3/dimensions.json). "
              "F and G repeat the original launches. P and Q explicitly confirm the filament process in Adapt. "
              "A process recommendation can change, so the last column shows the FDM control for the same geometry. "
              "The X and Y spans measure positive extrusion endpoints in mm. A 0.42 mm line places the centre of the outer wall 0.21 mm inside each edge. "
              "The updated jobs use 0.20 mm layers. No physical part was measured.", "",
              "| Input in mm | Original path | Original launch repeated | With FDM confirmed |",
              "|---|---|---|---|"]
    for item in scale:
        key = item["code"]
        exp = item["explicit"]
        before = f"[{key}](../../review/studio-v3/frames/{key}.png)"
        screens = " ".join(f"[{n[:-4]}](dimensions/{n})" for n in replays[key]["screens"])
        companion = " ".join(f"[{n[:-4]}](dimensions/{n})" for n in replays[exp]["screens"])
        lines.append(f"| {item['name']}<br>{item['dimensions']} | {before} · {item['prior']} | "
                     f"{screens}<br>{item['current']} · {item['status']} | "
                     f"{companion}<br>{item['fdm']} · {item['decision']} |")
    lines += ["", "F06 and F07 run consecutively in one workspace. G01 repeats the second input in a clean workspace. "
              "Both runs of the second part agree on G-code and preview hashes. P06, P07 and Q01 repeat that experiment with an explicit preview.",
              "", "The original G02 project exposed two different sizes at one path. In this run the preview, program and embedded 3MF plate agreed. "
              "The observer sampled public files at approximately 10 ms intervals, excluding private staging directories. "
              "The [recorded results](dimensions.json) retain hashes for the manifest, program, 3MF, preview and images. The 3MF extent, SBD1 bounds and outer wall coordinates in each G-code layer were checked relative to the 128 × 128 mm bed centre. "
              "A draft is available for inspection only."]
    (out / "index.md").write_text("\n".join(lines) + "\n")
    return {name for item in runs for name in item["frames"]}


def supplementary(args, out):
    require((args.dimensions_captures / "audit.sha256").read_text() == digest(DOCS / "dimension_audit.py")
            and "Verified 18 launches and 33 screens" in args.dimensions_log.read_text(), "Missing dimension replay")
    scale = args.dimensions_captures / "dimensions.json"
    require(not any(t in scale.read_text() for t in ["/Users/", "/private/tmp/", "/tmp/"]), "Local paths in dimension replay")
    dimensions_record = read(scale)
    plate_coordinates(args.dimensions_log, dimensions_record)
    write(out / scale.name, dimensions_record)
    dimensions(out, args.dimensions_captures)
    require((args.startup_captures / "audit.sha256").read_text() == digest(DOCS / "startup_audit.py")
            and "Verified 34 launches and 40 screens" in args.startup_log.read_text(),
            "Missing or stale startup run")
    source = args.startup_captures / "startup.json"
    require(not any(t in source.read_text() for t in ["/Users/", "/private/tmp/", "/tmp/"]), "Local paths in startup trace")
    shutil.copyfile(source, out / source.name)
    launches(out, args.startup_captures)
    materials = read(args.materials)
    write(out / "materials.json", materials)
    folder = read(args.metal_captures / "results.json")["folder"]
    reference = read(out / "results.json")["folder"]
    for key in ("bodies", "batch", "mm_per_unit", "dimensions_mm", "engine_sessions", "mcp_calls"):
        require(folder["checks"][key] == reference["checks"][key], "Metal mismatch in " + key)
    require(folder["frames"].keys() == reference["frames"].keys() and len(folder["frames"]) == 6,
            "Missing high-DPI folder test")
    target = out / "metal"
    target.mkdir()
    folder["sha256"] = {}
    for name, size in folder["frames"].items():
        original = args.metal_captures / name
        with original.open("rb") as file:
            header = file.read(24)
        require(Path(name).name == name and header.startswith(b"\x89PNG\r\n\x1a\n")
                and list(struct.unpack_from(">II", header, 16)) == size
                and size[0] > reference["frames"][name][0], "Wrong Metal frame " + name)
        folder["sha256"][name] = digest(original)
        shutil.copyfile(original, target / name)
    write(out / "metal.json", folder)
    baseline = read(BASE / "artifacts.json")
    preserved = {}
    for key in ("original_project_files_sha256", "reviewed_sha256", "additional_references_sha256"):
        records = baseline[key]
        for name, fingerprint in records.items():
            group = name.split("/", 1)[0]
            if group not in ("projects", "bin", "out"):
                continue
            # Historical executables and reports belong to the archived release.
            # Their identities must never pin the binaries of a new release.
            original = (ROOT if group == "projects" else BASELINE) / name
            if group != "projects" and not BASELINE.exists():
                print(f"Historical archive unavailable. Recording only the existing review digest for {name}.")
                continue
            require(digest(original) == fingerprint, f"Changed original input {name}")
            preserved[name] = fingerprint
    write(out / "preserved.json", preserved)


def collect(args, out):
    for name in PAYLOADS:
        p = args.captures / f"{name}.json"
        require(not any(x in p.read_text() for x in ["/Users/", "/private/tmp/", "/tmp/"]), f"Private path in {name}")
        shutil.copyfile(p, out / p.name)
    tests = evidence(args.tests)
    tests.update(check=checked_crates(args.check_log), references=test_references(args.tests))
    write(out / "tests.json", tests)
    logs = [args.tests, args.walk_log, args.metal_log, args.startup_log, args.dimensions_log]
    write(out / "sources.json", source_hashes(logs))
    write(out / "step-runtime.json", step_runtime([args.check_log, *logs]))
    supplementary(args, out)
    regressions(out, args.regressions)
    dispatch_report(out, args.dispatch)
    copy_quotations(out, args.quotations, args.repriced)
    write(out / "mcp.json", read(args.mcp))
    workspace = Path(re.search(r"^Workspace (.*)$", args.walk_log.read_text(), re.M)[1])
    collect_receipts(workspace, out)
    timing = read(args.timing)
    read_paths = runpy.run_path(str(DOCS / "fdm_timing.py"))["read_paths"]
    timing["walkthrough_profiles"] = read_paths(workspace, walkthrough=True)
    write(out / "fdm-timing.json", timing)
    audit = runpy.run_path(str(DOCS / "mesh_audit.py"))["audit"](workspace)
    require(audit["members"] == 28 and audit["faces"] == 1343189 and audit["closed"] == 4
            and audit["failed"] == 24 and audit["reversed_faces"] == 1708
            and audit["max_error_mm"] < 0.00002, "Robot visual audit differs")
    write(out / "mesh-audit.json", audit)
    collect_layout(args, out)
    chosen = render(out)
    (out / "frames").mkdir()
    frames = {}
    for scene, detail in read(out / "results.json").items():
        for name, dims in detail["frames"].items():
            require(Path(name).name == name and name not in frames, f"Bad frame key {name}")
            p = args.captures / name
            with p.open("rb") as file:
                header = file.read(24)
            require(header.startswith(b"\x89PNG\r\n\x1a\n") and list(struct.unpack_from(">II", header, 16)) == dims,
                    f"Unexpected PNG {name}")
            require(name in chosen, "Missing scenario frame " + name)
            frames[name] = {"scenario": scene, "sha256": digest(p)}
            shutil.copyfile(p, out / "frames" / name)
    write(out / "captures.json", frames)


def check_links(out):
    """Check Markdown destinations and the record IDs in offline deep links."""
    html = (out / "walkthrough.html").read_text()
    data = json.loads(html.split('<script id="data" type="application/json">', 1)[1].split("</script>", 1)[0])
    records = {row["id"]: row for key in ("findings", "decisions", "runs", "starts") for row in data[key]}
    clauses = {"L" + row["line"] for row in rows(DOCS / "clauses.csv")}
    clauses.update(d["id"] for d in data["decisions"])
    handoff = set(re.findall(r'\bid="([\w-]+)"', (out / "handoff.html").read_text()))
    handoff.update(pair["code"] for d in data["decisions"] for pair in d["comparisons"])
    engineering = read(out / "materials.json")
    material_links = {"materials/" + name for name in
                      [*engineering["measured"], *engineering["insufficient_injection_data"]]}
    mesh_links = {"mesh/" + name for name in read(out / "mesh-audit.json")["parts"]}
    gate_links = {f"release/{row['screen'].removeprefix('#run-')}/{gate['id']}"
                  for row in read(out / "release.json")["gate_records"] for gate in row["gates"]}
    records_by_page = {
        "index.html": {"tests": 22, **{key: len(run["frames"]) for key, run in read(out / "results.json").items()},
                       **{key: 0 for key in ("release", "review", *(f"review-{i}" for i in range(1, 23))) }},
        **{run + ".html": {name: 0 for name in read(out / (run + ".json"))["screens"]} for run in DISPATCH_RUNS},
        "mcp.html": Counter(item["tool"] for item in read(out / "mcp.json")["exchanges"]),
        "regressions.html": {k: len(v["screens"]) for k, v in read(out / "regressions.json")["launches"].items()},
    }
    page = (out / "processes.html").read_text()
    trials = json.loads(page.split('id="data">', 1)[1].split("</script>", 1)[0])
    study_links = {"compare", "designs", "limits", "tour", "parts"} | {"case/" + k for k in trials["cases"]}
    study_links.update("part/" + assembly["scene"] + "/" + m["study"]["part_id"]
                       for assembly in trials["assemblies"] for m in assembly["members"])
    study_links.update("tour/" + row["key"] for row in trials["walk"])
    study_links.update("quote/" + n for n in trials["priceShots"])
    study_links.update(f"{k}/{t['study']['batch_qty']}" for t in trials["designs"][0]["trials"]
                       for k in trials["gallery"])
    study_links.update(f"design/{i}/{n}" for i,d in enumerate(trials["designs"])
                       for n,_ in enumerate(t for t in d["trials"] if t["study"]["batch_qty"]==200))
    walkthrough = read(out / "results.json")
    verification_text = (out / "README.md").read_text()
    for name in ("619b-shoulder","619a-wrist-roll","628a-finger-detail","628b-finger-exposed"):
        position = list(walkthrough["wrist"]["frames"]).index(name+".png")+1
        require(f"(walkthrough.html#run-wrist/{position})" in verification_text, "Stale caption for "+name)
    links = set()
    for doc in (ROOT / "README.md", PRODUCT, ROOT / "docs/mcp/solid-gen-SKILL.md", out / "README.md", out / "index.md", out / "HANDOFF.zh-CN.md", out / "REPAIRS.md"):
        for destination in re.findall(r"\[[^\]\n]*\]\(([^)\n]+)\)",doc.read_text()):
            file, _, anchor = destination.partition("#")
            target = (doc.parent / file).resolve() if file else doc
            if target.is_relative_to(DOCS):
                target = out / target.relative_to(DOCS)
            require(target.exists(), f"Missing link {destination} in {doc}")
            if target == (out / "walkthrough.html").resolve() and anchor:
                item, _, number = anchor.partition("/")
                require(item in records, "Unknown walkthrough record " + anchor)
                if number:
                    require(number.isdecimal() and 1 <= int(number) <= len(records[item].get("frames",{})),
                            "Unknown scenario frame " + anchor)
            elif target.name == "processes.html" and anchor:
                require(anchor in study_links, "Unknown process example " + destination)
            elif target.name == "engineering.html" and anchor:
                require(anchor in material_links | mesh_links, "Unknown engineering record " + destination)
            elif target.name == "index.html" and anchor.startswith("release/"):
                require(anchor in gate_links, "Unknown package gate " + destination)
            elif target.name in records_by_page and anchor:
                item, _, number = anchor.partition("/")
                items = records_by_page[target.name]
                require(item in items and (not number or number.isdecimal() and 1 <= int(number) <= items[item]),
                        "Unknown replay link " + destination)
            elif target == (out / "adr.html").resolve() and anchor:
                require(anchor in clauses, "Unknown ADR or decision line " + anchor)
            elif target == (out / "handoff.html").resolve() and anchor:
                require(anchor in handoff, "Unknown handoff section " + anchor)
            elif target.suffix == ".md" and anchor and not anchor.startswith("L"):
                headings = [title.lower().replace(" ","-") for title in
                            re.findall(r"^#+ +(.+)$",target.read_text(),re.M)]
                require(anchor in headings, "Missing section " + destination)
            links.add((target,anchor))
    return len(links)


def verify_outputs(out):
    """Check the complete published set, including the screenshot groups and manifests."""
    index = read(out / "checksums.json")
    expected = {name + ".json" for name in (*RUN_RECORDS, "captures", "preserved", "step-runtime", "sources")}
    expected.update(DERIVED_FILES)
    require(index.keys() == expected, f"Different checksum inventory {sorted(index.keys() ^ expected)}")
    for name, value in index.items():
        f = out / name
        require(f.is_file() and not f.is_symlink() and digest(f) == value, f"Changed evidence {name}")
    media = indexed_media(out)
    allowed = expected | set(media) | {"checksums.json", ".DS_Store", "__pycache__"}
    allowed.update(f.name for f in review_files() if f.parent == DOCS)
    for path in out.iterdir():
        require(path.name in allowed and not path.is_symlink(), f"Unindexed report entry {path.name}")
    for folder, records in media.items():
        root = out / folder
        require(root.is_dir() and not root.is_symlink(), f"Missing media folder {folder}")
        names = {p.name for p in root.iterdir() if p.name != ".DS_Store"}
        require(names == records.keys(), f"Unindexed or missing files in {folder}: {sorted(names ^ records.keys())}")
        for name, value in records.items():
            path = root / name
            require(path.is_file() and not path.is_symlink() and digest(path) == value,
                    f"Changed evidence {folder}/{name}")


def check(out):
    recorded = read(out / "sources.json")
    active = source_tree()
    for file in [*test_files(ROOT), *review_files()]:
        if file.is_file():
            active[file.relative_to(ROOT).as_posix()] = digest(file)
    changes = []
    for name in sorted(recorded.keys() | active.keys()):
        if name not in recorded:
            changes.append("Added source " + name)
        elif name not in active:
            changes.append("Removed source " + name)
        elif active[name] != recorded[name]:
            changes.append("Changed source " + name)
    require(not changes, f"{len(changes)} verification inputs differ. Rerun the affected verification before publishing.\n"
            + "\n".join(changes))
    verify_outputs(out)
    with tempfile.TemporaryDirectory() as tmp:
        dest = Path(tmp)
        shutil.copytree(out / "startup", dest / "startup")
        shutil.copytree(out / "dimensions", dest / "dimensions")
        shutil.copytree(out / "receipts", dest / "receipts")
        shutil.copytree(out / "regressions", dest / "regressions")
        shutil.copytree(out / "quotations", dest / "quotations")
        for run in DISPATCH_RUNS:
            shutil.copytree(out / run, dest / run)
        for name in RUN_RECORDS:
            shutil.copyfile(out / f"{name}.json", dest / f"{name}.json")
        chosen = render(dest)
        require(chosen == read(out / "captures.json").keys(), "Missing capture hashes")
        for name in DERIVED_FILES:
            require(digest(dest / name) == digest(out / name), "Refresh " + name)
    print(f"Checked {check_links(out)} distinct Markdown links and walkthrough destinations")


def indexed_media(root):
    """Identify previously generated files by their recorded hashes."""
    data = read(root/"regressions.json")["launches"] if (root/"regressions.json").exists() else {}
    extra = {}
    if (root/"quotations.json").is_file():
        launches = read(root/"quotations.json")["launches"]
        extra["quotations"] = {k+".png":v["sha256"] for run in launches.values() for k,v in run["screens"].items()}
    if (root/"repriced.json").is_file():
        extra["quotations"].update({k+".png":v["sha256"] for k,v in read(root/"repriced.json")["screens"].items()})
    for run in DISPATCH_RUNS:
        if not (root / (run + ".json")).is_file():
            continue
        dispatch = read(root / (run + ".json"))
        extra[run] = {**{k + ".png": v["sha256"] for k, v in dispatch["screens"].items()},
                             "manifest.json": dispatch["package"]["manifest_sha256"]}
    return {
        **extra,
        **({"regressions": {f"{name}--{key}.png": row["sha256"] for name, result in data.items()
                           for key, row in result["screens"].items()}} if data else {}),
        "receipts": {k+".json": v for k,v in read(root / "receipts.json").items()},
        "frames": {k: v["sha256"] for k,v in read(root / "captures.json").items()},
        "startup": {k+".png": v["sha256"] for run in read(root / "startup.json").values()
                    for k,v in run["screens"].items()},
        "dimensions": {k:v for run in read(root / "dimensions.json").values() for k,v in run["screens"].items()},
        "metal": read(root / "metal.json")["sha256"],
    }


def replace_generated(candidate, names, target):
    """Swap only generated outputs. Roll back the set if any rename fails."""
    if (target / "checksums.json").is_file():
        previous_index = read(target / "checksums.json")
        for name in names:
            file = target / name
            if file.is_file() and name != "checksums.json":
                require(name in previous_index and digest(file) == previous_index[name],
                        f"Unrecognized or changed evidence {file}")
        for folder, records in indexed_media(target).items():
            root = target / folder
            require(not root.is_symlink(), f"Unexpected link at {folder}")
            if root.is_dir():
                for file in root.iterdir():
                    if file.name == ".DS_Store" and file.is_file() and not file.is_symlink():
                        shutil.copyfile(file, candidate / folder / file.name)
                        continue
                    require(file.name in records and not file.is_symlink() and file.is_file()
                            and digest(file) == records[file.name], f"Unrecognized or changed evidence {file}")
    else:
        require(all(not (target / name).exists() for name in names), "Existing unindexed evidence")
    previous = candidate / ".previous"
    previous.mkdir()
    moved, installed = [], []
    try:
        for name in names:
            current = target / name
            require(not current.is_symlink(), f"Unexpected link at {name}")
            if current.exists():
                require(current.is_dir() == (candidate / name).is_dir(), f"Wrong entry type at {name}")
                current.replace(previous / name)
                moved.append(name)
            (candidate / name).replace(current)
            installed.append(name)
    except BaseException:
        for name in reversed(installed):
            (target / name).replace(candidate / name)
        for name in reversed(moved):
            (previous / name).replace(target / name)
        raise


def refresh(args):
    # Sibling staging keeps relative links intact. Old revision IDs must not
    # accumulate in receipts/ when new packages get different fingerprints.
    with tempfile.TemporaryDirectory(prefix=".studio-review-", dir=DOCS.parent) as tmp:
        out = Path(tmp)
        collect(args, out)
        hashes = {p.name:digest(p) for p in sorted(out.iterdir()) if p.is_file()}
        write(out / "checksums.json", hashes)
        names = sorted(p.name for p in out.iterdir() if p.name != "checksums.json") + ["checksums.json"]
        for source in review_files():
            if source.parent == DOCS:
                shutil.copyfile(source, out / source.name)
        check(out)
        replace_generated(out, names, DOCS)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--captures", type=Path)
    parser.add_argument("--regressions", type=Path)
    parser.add_argument("--mcp", type=Path)
    parser.add_argument("--dispatch", type=Path)
    parser.add_argument("--quotations", type=Path)
    parser.add_argument("--repriced", type=Path)
    parser.add_argument("--tests", type=Path)
    parser.add_argument("--check-log", type=Path)
    parser.add_argument("--walk-log", type=Path)
    parser.add_argument("--metal-log", type=Path)
    parser.add_argument("--metal-captures", type=Path)
    parser.add_argument("--materials", type=Path)
    parser.add_argument("--timing", type=Path)
    parser.add_argument("--startup-log", type=Path)
    parser.add_argument("--startup-captures", type=Path)
    parser.add_argument("--dimensions-log", type=Path)
    parser.add_argument("--dimensions-captures", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if not args.check:
        if not all([args.captures, args.regressions, args.mcp, args.dispatch, args.quotations, args.repriced, args.tests, args.check_log, args.walk_log, args.metal_log, args.metal_captures, args.materials, args.timing,
                    args.startup_log, args.startup_captures, args.dimensions_log, args.dimensions_captures]):
            parser.error("Supply kept check, test, walkthrough, launch, dimension, MCP, quotation, reprice, multi-part dispatch, regression and Metal runs and the material and FDM timing sweeps or use --check")
        refresh(args)
    check(DOCS)
    print("Evidence matches captured results, implementation, tests and decision records")
