#!/usr/bin/env python3
"""Exercise all advertised stdio tools in one private, offline JIT session."""
import argparse
import base64
import struct
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import zipfile
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools"))
from review_evidence import digest, fingerprint, require, run_hashes


def session(log):
    match = re.search(r"^Workspace (.*)$", log.read_text(), re.M)
    require(match, "Missing isolated workspace")
    path = Path(match[1]).resolve(strict=True)
    require(path.name == "workspace" and path.parent.name.startswith("solid-jit-"), "Use a retained walkthrough")
    return path


def ordinary_tree(path):
    require(path.is_dir() and not path.is_symlink() and all(
        not item.is_symlink() and (item.is_file() or item.is_dir())
        for item in path.rglob("*")), "Unexpected file in local review package")


def snapshot(root):
    """Only used on fresh, disposable audit fixtures."""
    ordinary_tree(root)
    return {p.relative_to(root).as_posix(): digest(p) if p.is_file() else None
            for p in sorted(root.rglob("*"))}


def check_protection(tool, sample, outside):
    """A denied request must not write a file, create a directory or advance project history."""
    outside.mkdir()
    (outside / "note.txt").write_text("private fixture")
    (outside / "Separate.solidproj").mkdir()
    before = [snapshot(folder) for folder in (sample, outside)]
    for path in ("Project.json", "Agent_Log/review.jsonl", ".Trash/review.txt", "Snapshots/review.txt",
                 ".Studio-Saving", "Chat_History.json", "Studio_UI.json", "04_Ship/Signoff_8gates.json"):
        tool("fs_write", rel_path=path, content="guard check", rejected=True)
    tool("fs_import_asset", stage="brief", source_abs_path=outside / "note.txt", rejected=True)
    tool("deliver_export_pack", output_dir=outside / "output", rejected=True)
    tool("project_lifecycle_op", action="list", project_dir=outside, rejected=True)
    tool("project_lifecycle_op", action="append_chat", project_dir=outside / "Separate.solidproj",
         role="user", content="guard check", rejected=True)
    tool("project_save_as", dest_path=sample / "Nested.solidproj", new_name="Nested", rejected=True)
    link = sample / "01_brief" / "missing.txt"
    link.symlink_to("../absent.txt")
    try:
        tool("fs_write", rel_path="01_brief/missing.txt", content="guard check", rejected=True)
        require(link.is_symlink() and os.readlink(link) == "../absent.txt" and not link.exists(),
                "A rejected request changed the dangling link")
    finally:
        if link.is_symlink():
            link.unlink()
    after = [snapshot(folder) for folder in (sample, outside)]
    require(before == after, "A rejected request modified the test project or the ungranted folder")
    return {"checked_paths": sum(len(row) for row in before),
            "before": fingerprint(before), "after": fingerprint(after)}


def translated_pair(path, triangles):
    """Write two placed instances that deliberately share a display name."""
    index = dict.fromkeys(xyz for face in triangles for xyz in face)
    indices = {xyz: i for i, xyz in enumerate(index)}
    vertices = "".join(f'<vertex x="{x}" y="{y}" z="{z}"/>' for x, y, z in indices)
    faces = "".join(f'<triangle v1="{indices[a]}" v2="{indices[b]}" v3="{indices[c]}"/>'
                    for a, b, c in triangles)
    model = ('<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">'
             '<resources><object id="1" type="model" name="导套"><mesh>'
             f'<vertices>{vertices}</vertices><triangles>{faces}</triangles></mesh></object></resources>'
             '<build><item objectid="1"/><item objectid="1" transform="1 0 0 0 1 0 0 0 1 70 0 0"/></build></model>')
    with zipfile.ZipFile(path, "x") as z:
        def put(name, text):
            # Fixed ZIP member time keeps identical geometric inputs byte-identical.
            info = zipfile.ZipInfo(name)
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            z.writestr(info, text, compress_type=zipfile.ZIP_DEFLATED)

        put("[Content_Types].xml", '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                   '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
                   '<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>')
        put("_rels/.rels", '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   '<Relationship Target="/3D/3dmodel.model" Id="r1" '
                   'Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>')
        put("3D/3dmodel.model", model)


def trial_meshes(exchanges, base):
    """Keep the exact little-endian coordinates used to price these small examples."""
    meshes = {}
    for call in exchanges:
        if call["tool"] != "cad_load_assembly" or call["rejected"]:
            continue
        for part in call["result"]["assembly"]["parts"]:
            source = Path(part["meshbin_path"])
            require(source.resolve().is_relative_to(base.resolve()) and not source.is_symlink()
                    and source.is_file() and 12 < source.stat().st_size <= 12 + 4096 * 72,
                    "Unexpected example mesh")
            blob = source.read_bytes()
            tag, version, count = struct.unpack_from("<4sII", blob)
            require(tag == b"SM3D" and version == 2 and len(blob) == 12 + count * 72
                    and count == part["metrics"]["tri_count"], "Invalid example mesh header")
            coordinates = b"".join(blob[i:i+12] for i in range(12, len(blob), 24))
            sha = hashlib.sha256(coordinates).hexdigest()
            require(sha == part["metrics"]["mesh_sha256"], "Trial and mesh refer to different geometry")
            meshes[sha] = base64.b64encode(coordinates).decode("ascii")
    return meshes


def trial_inputs(root):
    """Only retain generated examples and the two public test fixtures."""
    files = {}
    for name in ("coupling.stl", "sleeves.3mf", "slides.urdf", "array.step",
                 "spacers/left_shoulder.stl", "spacers/m02.stl", "visor.stl"):
        path = root / name
        require(path.resolve().is_relative_to(root.resolve()) and not path.is_symlink()
                and path.is_file() and 0 < path.stat().st_size < 100_000, "Invalid example input")
        files[name] = base64.b64encode(path.read_bytes()).decode("ascii")
    return files


def change_designs(tool, base):
    """Reuse one running engine and inspect every member, including broken geometry."""
    make = runpy.run_path(str(ROOT/"docs/review/studio-v3/fixtures.py"))
    source = base/"designs"
    source.mkdir()
    plate = make["bore"](52, 44, 11, 16)
    make["write_mesh"](source/"coupling.stl", plate)
    translated_pair(source/"sleeves.3mf", plate)
    shutil.copy(ROOT/"tools/fixtures/guide.urdf", source/"slides.urdf")
    shutil.copy(base/"four.step", source/"array.step")
    for part, span in [("left_shoulder", 300), ("m02", 40)]:
        make["write_mesh"](source/"spacers"/(part+".stl"), make["box"](0, 0, 0, span, 21, 6))
    # Drop one triangle from a closed body and update the count in the binary STL.
    panel = source/"visor.stl"
    make["write_mesh"](panel, make["box"](0, 0, 0, 40, 30, 10))
    data = panel.read_bytes()
    panel.write_bytes(data[:80] + (11).to_bytes(4, "little") + data[84:-50])
    tool("project_new", name="Workshop", root_dir=base/"projects")
    tool("printer_slice_plate", out_dir=base/"empty", rejected=True)
    tool("zones_update", anchor="@interface", zone_kind="avoid", rejected=True)
    names = [("coupling.stl", 1), ("sleeves.3mf", 1), ("slides.urdf", 1), ("array.step", 1),
             ("spacers", 1), ("visor.stl", 1), ("coupling.stl", 10), ("coupling.stl", 1)]
    for n, (name, scale) in enumerate(names):
        loaded = tool("cad_load_assembly", path=source/name, out_dir=base/f"case{n}", batch_qty=200,
                      stl_unit_mm=scale)["assembly"]
        for p in loaded["parts"]:
            member = p["part_id"]
            for qty in ([20, 200, 2000, 5000] if n == 0 else [200]):
                tool("node_explore_options", part_id=member, batch_qty=qty)
        if name == "spacers":
            tool("moldflow_run_fast", part_id="m02", rejected=True)
            tool("moldflow_drag_gate", part_id="m02", gate_index=1, candidate_id="G1")
        if name == "sleeves.3mf":
            tool("node_explore_options", part_id="coupling", rejected=True)
        tool("zones_update", part_ids=[loaded["parts"][-1]["part_id"]], zone_kind="grow",
             anchor=f"@fixture{n}", rule_text="检查实际定位")
        tool("project_status")


def exercise(proc, log, released, desktop):
    serial = 0

    def rpc(method, params):
        nonlocal serial
        serial += 1
        request = dict(jsonrpc="2.0", id=serial, method=method, params=params)
        print(json.dumps(request, default=str), file=proc.stdin, flush=True)
        reply = json.loads(proc.stdout.readline())
        require(reply.get("jsonrpc") == "2.0" and reply.get("id") == serial and "result" in reply,
                f"Unexpected reply to {method} at {serial}")
        return reply["result"]

    server = rpc("initialize", {"protocolVersion": "2024-11-05", "capabilities": {},
                                "clientInfo": {"name": "Local tool replay", "version": "1"}})
    print(json.dumps(dict(jsonrpc="2.0", method="notifications/initialized")), file=proc.stdin, flush=True)
    tools = rpc("tools/list", {})["tools"]
    workspace = session(log)
    require(workspace.is_relative_to(log.parent.resolve()), "MCP workspace outside the replay folder")
    base = workspace / "out" / "check"
    base.mkdir()
    exchanges = []

    def tool(name, /, *, rejected=False, **kw):
        answer = rpc("tools/call", {"name": name, "arguments": kw})
        message = answer["content"][0]
        value = answer.get("structuredContent")
        require(message["type"] == "text" and answer.get("isError") is rejected,
                f"{name} unexpected result {str(message['text'])[:350]}")
        if value is not None:
            require(json.loads(message["text"]) == value, f"Structured output differs from text for {name}")
        else:
            require(rejected, "Missing structured output from " + name)
        exchanges.append(dict(id=serial, tool=name, arguments=kw,
                              rejected=rejected, result=value if value is not None else message["text"]))
        print(serial, name, "rejected as expected" if rejected else "ok", flush=True)
        return value

    step = base / 'four.step'
    pair = base / 'complete.stl'
    sheet = base / 'baseline.xls'
    shutil.copy(ROOT / 'shared/solid-geometry/tests/data/instances.step', step)
    shutil.copy(ROOT / 'tools/fixtures/regressions' / pair.name, pair)
    shutil.copy(ROOT / 'tools/fixtures/baseline.xls', sheet)
    tool('brief_ingest', reference_paths=[sheet], intent_text='review')

    docs = base / 'projects'
    docs.mkdir()
    tool('project_new', name='Sample', root_dir=docs, template='adora_nano')
    tool('zones_update', zone_kind='preserve', anchor='@left_shoulder_mount')
    tool('explore_pareto', batch_volume=500)
    tool('proposal_review', action='preview_ghost')
    tool('dfm_inspect')
    tool('dfm_apply_decision', finding_id='m04_draft', option_id='auto_draft_2deg')
    tool('bom_switch_process', part_group_id='fdm_internal_brackets', process='steel_718h')
    tool('zoom_navigate', level='L3', target_id='shoulder_upper_arm_cnc', fullscreen=True, variant_id='P2')
    tool('moldflow_run_fast', resin_id='pc_abs_pc345k', candidate_id='G1')
    tool('moldflow_verify_3d_batch', openfoam_out_dir=base / 'foam', gate_candidates=['G1'])
    tool('moldflow_solve_native_3d', force_rerun=False, candidates=['G1'], out_dir=base / 'study')
    tool('viewport_control', camera_preset='front', projection='ortho', field_mode='temp', section_axis='z',
         section_ratio=0.35)
    tool('deliver_export_pack', output_dir=base / 'reference')
    tool('project_status', projects_root=docs, include_workspace_list=True)

    text = '说明 · 1'
    note = '01_brief/review.txt'
    moved = '01_brief/moved.txt'
    tool('fs_write', rel_path=note, content=text)
    tool('fs_read', rel_path=note, max_bytes=64)
    tool('fs_move_or_copy', src_rel_path=note, dst_rel_path=moved, mode='move')
    tool('fs_delete', rel_path=moved)
    tool('fs_import_asset', source_abs_path=sheet, stage='brief')
    tool('fs_list', stage='brief')
    tool('fs_read', rel_path='01_brief/baseline.xls', max_bytes=63, rejected=True)

    tool('project_save', snapshot_label='first')
    tool('project_save', snapshot_label='second')
    original = next(docs.glob('*.solidproj'))
    outside = log.parent.resolve() / "ungranted"
    protection = check_protection(tool, original, outside)
    target = docs / 'Copy.solidproj'
    tool('project_save_as', dest_path=target, new_name='Copy')
    # This legacy template always writes a fresh, empty gate record on save.
    tracker = target / '04_ship' / 'signoff_8gates.json'
    require(list(tracker.parent.rglob('*')) == [tracker]
            and json.loads(tracker.read_text()) == {'all_gates_passed': False, 'gates': [], 'last_delivery': None}
            and digest(tracker) != digest(original / '04_ship' / tracker.name),
            'Branch inherited approvals or other outputs')
    saved = digest(target / 'project.json')
    tool('project_close')
    tool('project_load', project_path=original)
    tool('project_close')
    tool('project_lifecycle_op', action='append_chat', project_dir=target, role='user', content=text)
    history = target / "chat_history.json"
    good = history.read_bytes()
    history.write_text('{"incomplete":', encoding="utf-8")
    damaged = digest(history)
    tool("project_lifecycle_op", action="append_chat", project_dir=target, role="user",
         content="guard check", rejected=True)
    require(digest(history) == damaged, "Append replaced malformed chat history")
    protection["corrupt_history_unchanged"] = True
    history.write_bytes(good)
    tool('project_lifecycle_op', action='read_chat', project_dir=target)
    require(digest(target / 'project.json') == saved, 'Chat changed the manifest')

    tool('cad_import_step', path=step, out_dir=base / 'step')

    key = 'part_001'
    tool('occt_apply_dfm_edit', step_path=step, part_id=key, op='shrinkage', params={'shrinkage_pct': 0.4},
         output_step_path=base / 'shrink.step')
    tool('cad_apply_dfm_brep', input_path=step, part_id=key, process='mold', shrinkage_pct=0.4, fillet_mm=0,
         draft_deg=0, out_dir=base / 'brep')

    tool('cad_load_assembly', path=pair, batch_qty=50, out_dir=base / 'pair')
    tool('assembly_peel_explode', view_mode='peel', peel_factor=0.6, peeled_node_ids=['Arm'])
    tool('assembly_set_color_code', mode='progress')
    tool('node_explore_options', part_id='Arm')
    tool('assembly_group_atomic', action='group', unit_id='fixture', unit_name='Fixture',
         part_ids=['Base', 'Arm'], locked_indivisible=True, process='fdm')
    tool('node_commit_decision', unit_id='fixture', process='fdm', state='committed')

    tool('printer_list_devices')
    tool('printer_slice_plate', part_ids=['Base', 'Arm'], out_dir=base / 'preview')
    tool('fab_slice_beads', part_id='Arm', out_dir=base / 'beads')
    tool('deliver_by_atomic_units', out_dir=base / 'draft')
    tool('export_process_deliverables', batch_qty=50, out_dir=base / 'full')

    for name in ['assembly_optimize_process_mix', 'assembly_evaluate_dfm_delta', 'octos_optimize_design',
         'mdo_recommend_process_mix', 'datum_lock_and_offset', 'assembly_verify_deformed_fit',
         'assembly_monte_carlo_yield', 'assembly_simulate_contact_fit']:
        tool(name, batch_qty=50)
    tool('drawing_export_iso_2d_pdf', part_id='Arm', out_pdf_path=base / 'arm.pdf')

    tool('moldflow_drag_gate', part_id='Base', gate_index=0, candidate_id='G1', rejected=True)
    tool('moldflow_drag_gate', part_id='Base', gate_index=1, candidate_id='G1', face=0, pos_mm=[32, 18, 0])
    tool('mold_material_library', action='get', material_id='pc_abs')
    for name in ['mold_analyze_demold', 'mold_simulate_dfm_morph', 'cnc_analyze_toolpath',
         'sla_analyze_orientation', 'mold_simulate_packing_cooling', 'mold_simulate_warpage_fea',
         'mold_verify_undercut_ejector', 'fea_analyze_load', 'fea_compare_materials', 'fea_size_wall_anisotropic']:
        tool(name, part_id='Arm')
    tool('sla_slice_tiles', part_id='Arm', out_sld_path=base / 'arm.sld')

    release = base / 'issued'
    ordinary_tree(released)
    shutil.copytree(released, release)
    manifest = release / 'manifest.json'
    obj = json.loads(manifest.read_bytes())
    job = release / '02_fdm/hole22.gcode'
    receipt = dict(manifest_sha256=hashlib.sha256(manifest.read_bytes()).hexdigest(), revision=obj['revision'])
    db = base / 'queue.json'
    tool('printer_dispatch_job', file_path=job, jobs_db_path=db, rejected=True)
    tool('printer_dispatch_job', file_path=job, manifest_path=manifest, printer_profile='formlabs_form4',
         jobs_db_path=db, rejected=True, **receipt)
    require(not db.exists(), 'Rejected requests created a queue')
    queued = tool('printer_dispatch_job', file_path=job, manifest_path=manifest, printer_profile='bambu_x1c',
         jobs_db_path=db, **receipt)
    require([x['job_id'] for x in json.loads(db.read_text())] == [queued['job_id']], 'Incorrect virtual queue')

    printer = 'bambu_x1c_virtual'
    tool('printer_send_and_start', printer_id=printer, plate_job_path=job.with_suffix('.gcode.3mf'),
         ams_tray_index=3, confirmed=False, rejected=True, **receipt)
    tool('printer_send_and_start', printer_id=printer, plate_job_path=job.with_suffix('.gcode.3mf'),
         ams_tray_index=3, confirmed=True, **receipt)
    for order in ['pause', 'resume', 'advance_sim', 'status']:
        tool('printer_control_status', printer_id=printer, action=order)

    trials_begin = len(exchanges)
    change_designs(tool, base)
    studies_begin = len(exchanges)
    studies = runpy.run_path(str(Path(__file__).with_name("member_studies.py")))
    desktop_meshes = studies["replay"](tool, base, desktop)
    report = dict(server=server, tools=tools, exchanges=exchanges, protection=protection,
                  studies_begin=studies_begin, desktop_meshes=desktop_meshes,
                  trials_begin=trials_begin, trial_meshes=trial_meshes(exchanges[trials_begin:studies_begin], base),
                  trial_inputs=trial_inputs(base / "designs"))
    raw = json.dumps(report, default=str, ensure_ascii=False, allow_nan=False)
    raw = raw.replace(str(workspace), "$WORKSPACE").replace(str(workspace.parent), "$SESSION")
    raw = raw.replace(str(ROOT), "$SOURCE").replace(str(outside), "$UNGRANTED")
    require(not any(t in raw for t in ["/Users/", "/private/", "/tmp/"]), "Unexpected machine path in report")
    return json.loads(raw)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("walk_log", type=Path, help="Transcript of the complete --keep walkthrough")
    parser.add_argument("out", type=Path, help="New evidence file")
    args = parser.parse_args()
    desktop = session(args.walk_log)
    bore, = desktop.glob("out/deliverables/*/verified-*/files/02_fdm/hole22.gcode")
    with tempfile.TemporaryDirectory() as folder:
        log = Path(folder) / "mcp.log"
        cmd = [sys.executable, "-B", str(ROOT / "tools/solid-jit.py"), "--headless", "--mcp",
               "--offline", "--strict", "--keep"]
        with log.open("w") as dest, subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                stderr=dest, env={**os.environ, "TMPDIR": folder}, text=True, encoding="utf-8") as proc:
            try:
                data = exercise(proc, log, bore.parents[1], desktop)
            finally:
                proc.stdin.close()
                code = proc.wait(timeout=180)
                dest.flush()
                if code:
                    print(log.read_text()[-1500:], file=sys.stderr)
            require(code == 0, f"MCP exited with code {code}")
        data.update(run_hashes([log], __file__))
        data["studies_sha256"] = digest(Path(__file__).with_name("member_studies.py"))
    with args.out.open("x", encoding="utf-8") as dest:
        json.dump(data, dest, ensure_ascii=False, allow_nan=False, indent=2)
        dest.write("\n")


if __name__ == "__main__":
    main()
