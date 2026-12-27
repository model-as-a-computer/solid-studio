"""Replay the supplied v1.2 projects using a disposable copy of each file."""
from hashlib import sha256
import json
import shutil
import struct

from verify_controls import view
from verify_robot import require


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def tree(path):
    return {p.relative_to(path): digest(p) for p in path.rglob("*") if p.is_file()}


def run(capture, root, workspace, output, assets):
    # The launcher forbids a user workspace in walkthrough mode.
    library = workspace / "refs/adora-nano/adora_nano"
    manual = workspace / "qa/manual-robot"
    bundles = workspace / "projects"
    steel, shoulder, signed = names = ["AdoraNano_5k_Steel", "SO-102_Shoulder_Proto", "AdoraNano_SO102"]
    docs = {}
    frames = {}
    checks = {}
    for name in names:
        src = assets / "projects" / (name + ".solidproj")
        doc = bundles / src.name
        shutil.copytree(src, doc)
        docs[name] = (doc, tree(src))

    def launch(project, script):
        actions = root / "tools/walk" / ("migrate_" + script + ".txt")
        capture(["--load", project], actions)
        for line in actions.read_text().splitlines():
            if line.startswith("@"):
                path = output / (line[1:] + ".png")
                with path.open("rb") as png:
                    png.seek(16)
                    frames[path.name] = struct.unpack(">II", png.read(8))

    before = set(bundles.glob("*.solidproj"))
    library.rename(manual)
    try:
        launch(docs[steel][0], "missing")
        require("缺少 adora_nano.urdf" in view(output, 424)["doc_caption"] and
                "与原版本不符" in view(output, 425)["doc_problem"] and
                "doc_submit" not in view(output, 426), "Unrelated or incomplete CAD accepted")
        require(before == set(bundles.glob("*.solidproj")) and
                tree(docs[steel][0]) == docs[steel][1], "A failed relink wrote to the project")
        launch(docs[steel][0], "relink")
    finally:
        manual.rename(library)
    launch(docs[shoulder][0], "shoulder")
    launch(docs[signed][0], "signed")
    require("记录不一致" in view(output, 421)["doc_caption"] and
            "20 台" in view(output, 421)["doc_caption"] and "200 台" in view(output, 421)["doc_caption"] and
            "请输入本次批量" in view(output, 422)["doc_problem"], "The quantity conflict was silently accepted")
    for frame in (432, 433, 434):
        data = view(output, frame)
        require("记录不一致" in data["doc_caption"] and not data["doc_input"],
                "Save bypassed the legacy quantity prompt")
    require("btn_guard_save_proceed" in view(output, 435) and "btn_hub_load" in view(output, 423),
            "Save and Continue lost its guard or failed to close after confirmation")
    require(view(output, 427)["doc_input"] == "5000" and
            "原已签核" in view(output, 429)["doc_caption"] and
            "m02_bottom_shell 无对应零件" in view(output, 429)["doc_caption"], "Legacy scope or sign-off lost")
    branches = set(bundles.glob("*.solidproj")) - before
    require(len(branches) == 3, "Every migration should leave one branch")
    for name, qty in zip(names, [5000, 20, 200]):
        parent, original = docs[name]
        prior = parent / "project.json"
        previous = json.loads(prior.read_bytes())["project_id"]
        (branch,) = [p for p in branches if json.loads((p / "project.json").read_bytes())["parent_project_id"] == previous]
        saved = json.loads((branch / "project.json").read_bytes())
        design = saved["workspace_revision"]
        project = design["engineering"]
        history = saved["migration"]
        require(saved["parent_revision"] == history["sha256"] == digest(prior) and
                (branch / history["manifest"]).read_bytes() == prior.read_bytes(), "Legacy snapshot lost")
        require(saved["project_id"] != previous and not saved["signed_off"] and saved["delivery_stale"] and
                not history["signoff_imported"] and project["batch_qty"] == qty and
                len(project["part_states"]) == 28 and all(row[2] == "Pending" for row in project["part_states"]),
                "Restored an unverified assignment, approval or stale quantity")
        archive = saved["source_archive"]
        require(archive["portable"] and len(archive["files"]) > 100 and
                archive["source_sha256"] == design["source_sha256"] and
                all(digest(branch / row["path"]) == row["sha256"] for row in archive["files"]),
                "Robot dependencies not preserved")
        require(not tree(branch / "04_ship"), "An old release leaked into the fresh branch")
        require(tree(parent) == original, f"Migration mutated {name}")
        checks[name] = dict(batch=qty, files=len(archive["files"]), pending=28, preserved=len(original),
                            stage=design["stage"], history=history["sha256"], signed_off=False)
        if name == steel:
            # Neither the manually selected path nor the library is available.
            library.rename(workspace / "qa/retired-robot")
            try:
                launch(branch, "reopen")
            finally:
                (workspace / "qa/retired-robot").rename(library)
            data = view(output, 431)
            require("doc_title" not in data and "5000" in data["lbl_alloc_batch"].replace(",", ""),
                    "Branch still depends on a matching asset outside the archive")
    events = (workspace / "out/studio_sessions/agent_log/audit.jsonl").read_text().splitlines()
    require(sum(json.loads(line)["op"] == "project_load" for line in events) >= 4, "Lost local load audit")
    return {"frames": frames, "checks": checks}
