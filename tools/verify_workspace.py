"""Give a moved Studio project to the actual standalone MCP and back."""
from hashlib import sha256
import json
import subprocess
import tempfile

from verify_controls import portable, view
from verify_robot import require


def requests(env, commands):
    calls = [("initialize", {"protocolVersion": "2024-11-05", "capabilities": {},
                            "clientInfo": {"name": "Studio verification", "version": "1"}})]
    calls.extend(("tools/call", {"name": name, "arguments": args}) for name, args in commands)
    payload = "".join(json.dumps(dict(jsonrpc="2.0", id=i, method=m, params=p)) + "\n"
                      for i, (m, p) in enumerate(calls))
    proc = subprocess.run([env["SOLID_MCP_CLI"]], input=payload, env=env, text=True,
                          stdout=subprocess.PIPE, timeout=180, check=True)
    result = []
    for i, line in enumerate(proc.stdout.splitlines()):
        reply = json.loads(line)
        require(reply["id"] == i and "error" not in reply, f"MCP protocol mismatch on {i}")
        data = reply["result"]
        if i:
            require(not data.get("isError"), f"MCP rejected {commands[i-1][0]}: {str(data)[:240]}")
            result.append(data["structuredContent"])
    require(len(result) == len(commands), "Missing MCP response")
    return result


def independent_study(workspace, env):
    """Use two new engine sessions, with no access to a restored desktop assignment."""
    source = str(workspace/"qa/coupling.stl")
    cli = subprocess.run([env["SOLID_GEN_CLI"], "assembly", "compare", "--path", source,
                          "--stl-unit", "mm", "--batch", "200", "--json"], text=True, env=env,
                         stdout=subprocess.PIPE, timeout=180, check=True)
    study = json.loads(cli.stdout)
    with tempfile.TemporaryDirectory(dir=workspace/"qa") as scratch:
        project, loaded, inquiry = requests(env, [
            ("project_new", {"name": "Fixture", "root_dir": scratch}),
            ("cad_load_assembly", {"path": source, "batch_qty": 200, "out_dir": scratch+"/meshes"}),
            ("node_explore_options", {"part_id": "coupling", "batch_qty": 200})
        ])
        require(project["project"]["template"] == "blank" and not project["project"]["signed_off"]
                and [part["part_id"] for part in loaded["assembly"]["parts"]] == ["coupling"],
                "A new project picked up a sample or an unrelated component")
        require(study == inquiry["study"] and study["part_id"] == "coupling"
                and study["assignment_members"] == ["coupling"] and study["assigned"] == "fdm"
                and study["budget_basis"] == "member" and study["batch_qty"] == 200
                and len(study["processes"]) == 5, "The CLI and MCP disagree on the selected member")
        return study


def exchange(workspace, env):
    parent = workspace/"projects/assemblylot.solidproj"
    branch = workspace/"projects/Transferred.solidproj"
    design = portable(workspace, "assemblylot")["workspace_revision"]
    (workspace/"qa/assemblylot").rename(workspace/"qa/retired-models")
    first, edit, saved, forked, closed = requests(env, [
        ("project_load", {"project_path": str(parent)}),
        ("fs_write", {"rel_path": "01_brief/customer/project.json", "content": "{}"}),
        ("project_save", {"snapshot_label": "From standalone"}),
        ("project_save_as", {"dest_path": str(branch), "new_name": "Shared lot"}),
        ("project_close", {"save_before_close": False})
    ])
    require(edit["status"]["dirty"] and not closed.get("status", {}).get("open"), "Incorrect lifecycle")
    for result in (first, saved, forked):
        doc = result["project"]
        summary = result["status"]
        state = doc["studio_state"]
        require(doc["workspace_revision"]["revision"] == design["revision"] and
                state["batch_volume"] == state["bom"]["batch_volume"] == summary["batch_volume"] == 5000
                and state["active_stage"] == summary["active_stage"] == "explore"
                and summary["unit_tco_cny"] is None and not summary["dirty"]
                and not state["brief"]["constraints"]["servo_model"] and not state["gates"],
                "MCP replaced the Studio revision with a different stage, brief, price or quantity")
    require(saved["project"]["project_id"] == forked["project"]["parent_project_id"] !=
            forked["project"]["project_id"], "MCP branch identity is invalid")
    parent.rename(workspace/"qa/retired-parent.solidproj")
    return branch


def verify(workspace, output):
    path = workspace/"projects/Transferred.solidproj"
    doc = portable(workspace, "Transferred")
    revision = doc["workspace_revision"]
    files = doc["source_archive"]["files"]
    require({item["path"].split("/")[-1] for item in files} == {"cap.STL", "tray.stl"}
            and len(files) == 2 and (path/"01_brief/customer/project.json").read_text() == "{}"
            and not (path/"04_ship/signoff_8gates.json").exists(), "Missing customer data or extra private files")
    require(doc["source_path"] == revision["source_path"] == doc["source_archive"]["path"]
            and (path / doc["source_path"]).is_dir(), "Branch still refers to the parent model")
    (snapshot,) = doc["snapshots"]
    file = path/"snapshots"/snapshot["file_name"]
    require(snapshot["sha256"] == sha256(file.read_bytes()).hexdigest()
            and snapshot["revision"] == revision["revision"], "MCP checkpoint lacks integrity proof")
    require(revision["stl_unit_mm"] == 10 and view(output, 439)["lbl_alloc_batch"].startswith("5000 ")
            and "From standalone" in " ".join(view(output, 440).values()),
            "Unable to reopen the new branch with the saved units, batch and snapshot")
    for i in (437, 441):
        screen = view(output, i)
        require("cap" in screen["part_btn_0"] and "tray" in screen["part_btn_1"], "Directory member order changed")
    sessions = list((workspace/"out/v2_cache/engine"/revision["geometry"]).glob("session-*/assembly_graph.json"))
    require(len(sessions) >= 2, "The moved assembly did not reach the worker")
    for file in sessions:
        geometry = json.loads(file.read_bytes())
        require(geometry["bbox_min_mm"] == [0,0,0] and geometry["bbox_max_mm"] == [40,20,10],
                "STL directory units were lost in transit")
    return {"bodies": 2, "batch": 5000, "engine_sessions": len(sessions), "mm_per_unit": 10,
            "dimensions_mm": [40,20,10], "snapshot": snapshot["sha256"], "mcp_calls": 5}
