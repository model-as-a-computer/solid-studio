"""Compare Studio with a separate JIT MCP process on the same read-only study."""
from pathlib import Path
import hashlib
import json
import math
import struct
import subprocess

from verify_robot import require


def edit_requests(qa):
    fast, drag = "moldflow_run_fast", "moldflow_drag_gate"
    gate = dict(id="prototype", label="probe", pos_mm=[0, 0, 12], diameter_mm=2.5, valve_delay_s=0.)
    custom = dict(candidate_id="Custom", gates=[gate])
    offset = dict(candidate_id="G3", gate_index=2, delta_mm=[0., 18., 0.])
    # The leading ! indicates required rejections.
    return {
        "custom": (fast, custom),
        "renamed": (fast, dict(custom, candidate_id="G1")),
        "!overlap": (fast, dict(custom, gates=[gate, dict(gate, id="second")])),
        "!unpriced": (fast, dict(custom, apply_decision=True)),
        "!move": (drag, dict(offset, pos_mm=[1., 2.])),
        "!boolean": (drag, dict(offset, apply_decision="yes")),
        "!runner": (drag, dict(offset, candidate_id=2)),
        "!surface": (drag, dict(offset, diameter_mm=3.)),
        "!view": ("viewport_control", dict(camera_preset="top", playback_ratio="end")),
        "!ratio": ("viewport_control", dict(camera_preset="top", section_ratio=1.25)),
        "preview": (drag, offset),
        "view": ("viewport_control", dict(section_axis="x", section_ratio=0.25)),
        "commit": (drag, dict(offset, apply_decision=True)),
        "save": ("project_save", {}),
        "close": ("project_close", {}),
        "load": ("project_load", {"project_path": str(qa/"flow-check/FlowCheck.solidproj")}),
        "second": (drag, dict(offset, gate_index=1, delta_mm=[0., 32., 0.], apply_decision=True)),
        "final": ("project_save", {}),
    }


def inspect_edits(c):
    for key in ["custom", "renamed"]:
        result = c[key]["moldflow"]
        require(result["price_basis"] == "custom_layout_unpriced" and
                all(result[k] is None for k in ["m02_piece_cost_cny", "m02_piece_delta_cny",
                    "robot_tco_cny", "alu_7075_expected_shots"]), "Custom gate was given a reference price")
    require(c["view"]["viewport"]["camera_preset"] == "iso", "Rejected camera edit leaked into the project")
    before, first, second = (c[k]["drag_result"] for k in ["preview", "commit", "second"])
    p = Path(second["mfield_path"])
    require(before["mfield_path"] != first["mfield_path"] == second["mfield_path"]
            and before["snapped_pos_mm"] == first["snapped_pos_mm"] == second["candidate"]["gates"][1]["pos_mm"]
            and first["after_clamping_ton"] == second["before_clamping_ton"], "Lost reference edits on reopen")
    saved = c["load"]["project"]
    require(saved["reference_viewport"]["section_axis"] == "x" and saved["m02_runner_budget"] == "G3"
            and not next(g for g in saved["studio_state"]["gates"] if g["id"] == "G7")["passed"]
            and c["load"]["status"]["unit_tco_cny"] == c["final"]["status"]["unit_tco_cny"] == 1665,
            "Reference budget, section or unsigned gate lost across sessions")
    data = p.read_bytes()
    sha = hashlib.sha256(data).hexdigest()
    require(data != Path(before["mfield_path"]).read_bytes() and any(
        e["sha256"] == sha and e["size_bytes"] == len(data)
        for e in c["final"]["project"]["manifest_entries"]), "Unchanged or untracked field output")
    tag, version, n, gates, fill, clamp, temp, cycle = struct.unpack_from("<4sIII4f", data)
    m = second["candidate"]
    require(tag == b"SMFD" and version == 1 and n == m["mesh_triangles"] * 3 and gates == 5
            and len(data) == 32 + n*12 == second["mfield_size_bytes"]
            and all(abs(x - m[k]) < 0.001 for x, k in zip([fill, clamp, temp, cycle],
                ["fill_time_s", "peak_clamping_force_ton", "peak_melt_temp_c", "estimated_cycle_time_s"])),
            "Mismatched reference field header")
    rows = list(struct.iter_unpack("<3f", memoryview(data)[32:]))
    require(all(0 <= t <= 1 and 0 < temp < 1000 and math.isfinite(p) and p >= 0 for t,temp,p in rows)
            and min(row[0] for row in rows) == 0 and max(row[0] for row in rows) == 1
            and abs(max(row[2] for row in rows) - m["peak_cavity_pressure_mpa"]) < 0.01,
            "Bad temperature, pressure or time range in the committed field")
    return dict(field_sha256=sha, vertices=n, geometry=m["geometry_source"], unpriced=True, unsigned_on_reopen=True,
                positions=[first["snapped_pos_mm"], second["snapped_pos_mm"]],
                peak_loads_t=[first["before_clamping_ton"], first["after_clamping_ton"], second["after_clamping_ton"]])


def inspect(qa, env, desktop):
    reference = {"recording_path": str(qa/"reference/reconciliation_3d.json"),
                 "factory_pptx": str(qa/"factory.pptx"), "tool_step": str(qa/"tool.step")}
    batch = "moldflow_verify_3d_batch"
    read = "moldflow_solve_native_3d"
    archive = {"out_dir": str(qa/"reference"), "candidates": ["G1"]}
    queries = [
        ("project_new", {"name": "FlowCheck", "root_dir": str(qa/"flow-check"), "template": "adora_nano"}),
        (read, archive),
        (batch, reference),
        (batch, dict(reference, gate_candidates=["G2","G2"])),
        (batch, dict(reference, part_id="shaft")),
        (batch, dict(reference, resin_id="unlisted")),
        (batch, dict(reference, factory_pptx=str(qa/"no-settings.pptx"))),
        (batch, dict(reference, tool_step=str(qa/"wrong.step"))),
        (batch, {"recording_path": reference["recording_path"], "gate_candidates": ["G3","G1"]}),
        (read, {"out_dir": str(qa/"no-runtime"), "force_rerun": True}),
        (read, archive),
        ("moldflow_run_fast", {"candidate_id":"G1", "gates":[{"invalid":True}]}),
        ("moldflow_run_fast", {"candidate_id":"G3", "apply_decision":True}),
        (batch, {"gate_candidates":["G2"], "openfoam_out_dir":str(qa/"review-only")}),
    ]
    edits = edit_requests(qa)
    extra = dict(zip(edits, range(len(queries) + 1, len(queries) + 1 + len(edits))))
    queries.extend(edits.values())
    messages=[dict(jsonrpc="2.0", id=0, method="initialize",
                   params={"protocolVersion":"2024-11-05","capabilities":{},
                           "clientInfo":{"name":"Studio validation","version":"1"}})]
    for i,(name,args) in enumerate(queries,1):
        messages.append(dict(jsonrpc="2.0", id=i, method="tools/call",
                             params={"name":name,"arguments":args}))
    config=dict(env)
    # Explicitly unavailable runtime exercises the negative path even on a
    # workstation with OpenFOAM installed. No real native calculation here.
    config.update(SOLID_FOAM_APP=str(qa/"Absent.app"),SOLID_FOAM_CLI=str(qa/"absent-openfoam"))
    inp="".join(json.dumps(q, ensure_ascii=False)+"\n" for q in messages)
    proc=subprocess.run([config["SOLID_MCP_CLI"]], text=True, encoding="utf-8", input=inp,
                        stdout=subprocess.PIPE, check=True, env=config, cwd=qa, timeout=180)
    rows=[json.loads(s) for s in proc.stdout.splitlines() if s.strip()]
    require([q["id"] for q in rows] == list(range(len(messages))), "Reference MCP response order differs")
    rejected = {4,5,6,7,8,10,12} | {i for k,i in extra.items() if k.startswith("!")}
    content = {}
    for i,r in enumerate(rows[1:],1):
        result=r["result"]
        require(bool(result.get("isError"))==(i in rejected),f"Wrong reference disposition for request {i}")
        if i not in rejected:
            content[i]=result["structuredContent"]
    require(content[2]["project_status"]==content[11]["project_status"] and
            content[2]["openfoam_env"]["detection"]=="missing_openfoam_app"
            and not content[2]["openfoam_env"]["available"] and not (qa/"no-runtime").exists(),
            "Inspection changed the active project or started a substitute solver")
    require(not content[3]["can_approve"] and not content[3]["volume_solver_executed"],"Preview granted approval")
    c = content[3]["comparison"]
    settings = c["factory_report"]
    chart_data = {r["key"]:[r["slide_number"],r["label"]] for r in settings["chart_readings"]}
    require(settings["sha256"]==desktop["report_sha256"]==c["tooling"]["report_settings_sha256"]
            and c["tooling"]["step_sha256"]==desktop["step_sha256"]
            and chart_data=={"pressure":[12,"113.901"],"temperature":[13,"312.186"],
                             "shear_rate":[16,"8.826E+04"],"cooling":[19,"105.432"],
                             "sprue_pressure":[23,"149.663"],"clamp":[24,"401.752"]},
            "MCP source identification or chart provenance differs")
    require(len(c["layouts"])==4,"Missing surface solutions")
    for evidence, row in zip(desktop["surface_solutions"], c["layouts"]):
        surface=row["surface"]
        m=surface["metrics"]
        require(evidence["id"]==row["candidate_id"] and
                [round(x,2) for x in surface["offsets_mm"]]==evidence["offsets_mm"] and
                surface["review_projection"]==(evidence["id"]!="G1") and
                abs(m["arrival_max_s"]-evidence["seconds"])<.00006 and
                abs(m["pressure_mpa"]-evidence["estimated_inlet_mpa"])<.0051 and
                abs(m["clamp_t"]-evidence["estimated_clamp_t"])<.0051 and
                abs(m["piece_cny"]-evidence["estimated_piece_cny"])<.0051,
                f"Studio and MCP differ at {row['candidate_id']}")
    subset=content[9]["comparison"]
    require(subset["tooling"] is None and [c["candidate_id"] for c in subset["layouts"]]==["G1","G3"]
            and all(c["surface"] is None for c in subset["layouts"]), "Wrong layout or phantom estimate")
    g3=content[13]
    require(g3["bom_unit_tco_cny"]==g3["moldflow"]["robot_tco_cny"], "Scenario and ledger disagree")
    require(not content[14]["volume_solver_executed"] and
            [c["candidate_id"] for c in content[14]["reconciliation"]["candidates"]]==["G2"] and
            (qa/"review-only/G2/REVIEW.md").is_file() and not (qa/"review-only/G2/Allrun").exists(),
            "Unrequested layout or executable template")
    checked_edits = inspect_edits({k:content[i] for k,i in extra.items() if i not in rejected})
    if (qa.parent/"refs/adora-nano/adora_nano/meshes/visual/base_body.stl").is_file():
        require(checked_edits["geometry"] == "M02_reference_STL" and checked_edits["vertices"] == 30_082*3,
                "The supplied robot mesh was ignored")
    return {"edits":checked_edits, "queries":len(queries),"expected_rejections":len(rejected),
            "desktop_layouts_reproduced":4,"charts":chart_data, "preserved_project":True,
            "g3_reference_unit_cny": g3["bom_unit_tco_cny"], "registration":c["tooling"]["registration"]}
