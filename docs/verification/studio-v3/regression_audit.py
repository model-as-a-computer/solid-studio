#!/usr/bin/env python3
"""Replay the eleven review findings with strict isolated Studio launches."""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from hashlib import sha256

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from review_evidence import digest, fingerprint, read, require, tested_sources
from verify_domains import verify_inventory

FIXTURES = ROOT / "tools/fixtures/regressions"
CASES = read(FIXTURES / "cases.json")
SEEDS = {**dict.fromkeys(("moldcli", "moldui"), ("mold", "plate")),
         **dict.fromkeys(("isolation", "aliasjson", "aliasfolder", "stalelock"), ("zeroplan", "oversize"))}
WIDGETS = {"lbl_hub_status", "btn_document", "lbl_kpi_tco_val", "lbl_ship_yield_cost", "lbl_status_left",
           "lbl_status_right", "btn_ship_dispatch_print", "btn_accept_proposal", "imp_make", "imp_buy",
           "imp_sku", "lbl_review_summary", *(f"chat_txt_{i}" for i in range(5))}


def record(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n")


def tree(root):
    require(root.is_dir() and not root.is_symlink(), f"Missing directory {root}")
    entries = {}
    for p in sorted(root.rglob("*")):
        require(not p.is_symlink(), f"Linked evidence {p}")
        if p.is_file():
            entries[p.relative_to(root).as_posix()] = digest(p)
    return entries


def snapshot(project):
    path = project / "project.json"
    state = read(path)
    rev = state["workspace_revision"]
    saved = rev["engineering"]
    return {"sha256": digest(path), "revision": rev["revision"], "id": state["project_id"],
            "signed_off": state["signed_off"], "stale": state["delivery_stale"],
            "shipped": sum(p.is_file() for p in (project / "04_ship").rglob("*")),
            **{key: saved[key] for key in ("batch_qty", "part_states", "resin", "unit_members")}}


def package(path):
    m = read(path)
    inventory = verify_inventory(path)[2]
    files = {f["relative_path"]: f["sha256"] for f in m["files"]}
    files["manifest.json"] = digest(path)
    require(len(files) == len(m["files"]) + 1 and tree(path.parent) == files,
            f"Package changed at {path}")
    archives = list(path.parent.parent.glob("studio-*.zip"))
    require(len(archives) == int(m["all_validated"]), "Inconsistent ZIP release")
    if archives:
        with zipfile.ZipFile(archives[0]) as archive:
            require(len(archive.infolist()) == len(files) and
                    {entry.filename: sha256(archive.read(entry)).hexdigest() for entry in archive.infolist()}
                    == files, "ZIP differs from indexed files")
    return {"inventory": inventory, "archives": len(archives), "manifest_sha256": digest(path),
            "fdm_formats": sorted(f["format"] for f in m["files"] if f["category"] == "fdm"),
            **{key: m[key] for key in ("batch_qty", "revision", "source_sha256", "part_processes",
                                        "pending_parts", "geometry", "status", "all_validated")}}


def capture(tmp, args, steps):
    """Launch an isolated Studio and verify the exact control script in strict mode."""
    actions = tmp / "actions.txt"
    actions.write_text("\n".join(steps) + "\n")
    frames = tmp / "frames"
    command = [sys.executable, "-B", str(ROOT/"tools/solid-jit.py"), "--offline", "--strict", "--keep",
               "--capture", str(frames), "--actions", str(actions), "--", *args]
    transcript = tmp / "run.log"
    with transcript.open("w") as log:
        status = subprocess.run(command, cwd=ROOT, env=dict(os.environ, TMPDIR=str(tmp)),
                                stdout=log, stderr=subprocess.STDOUT)
    if status.returncode:
        print(transcript.read_text()[-2000:], file=sys.stderr)
    status.check_returncode()
    workspace = Path(re.search(r"^Workspace (.*)$", transcript.read_text(), re.M)[1])
    require(workspace.resolve().is_relative_to(tmp), "Unexpected JIT state directory")
    return workspace, frames, transcript


def capture_screens(frames, steps, out, widgets):
    screens = {}
    names = [cmd[1:] for cmd in steps if cmd.startswith("@")]
    require(set(names) == {p.stem for p in frames.glob("*.png")}, f"Incomplete capture {names}")
    for name in names:
        nodes = read(frames / (name + ".ui.json"))
        source = frames / (name + ".png")
        require(source.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n", "Missing pixels")
        shutil.copyfile(source, out / source.name)
        controls = {v["id"]: {"label": v["name"], "disabled": v["disabled"]}
                    for v in nodes if v.get("id") in widgets}
        for node in nodes:
            require(not any(p in node.get("name", "") for p in ["/Users/", "/private/", "/tmp/", "/home/", "solid-jit-"]),
                    f"Local path in {name} {node['id']}")
        screens[name] = {"sha256": digest(source), "controls": controls}
    return screens


def collect(workspace, frames, spec, out):
    result = {"projects": {p.name: snapshot(p) for p in sorted((workspace/"projects").glob("*.solidproj"))},
              "packages": [package(p) for p in workspace.rglob("files/manifest.json")],
              "jobs": len(list(workspace.rglob("jobs.json")))}
    result["screens"] = capture_screens(frames, spec["actions"], out, WIDGETS)
    return result


def launch(name, out, models, seeds):
    """Run the public launcher as an external user would, including --load= spellings."""
    spec = CASES[name]
    dest = out / name
    dest.mkdir()
    with tempfile.TemporaryDirectory(prefix="solid-regression-") as tmp:
        tmp = Path(tmp).resolve()
        supplied = tmp / "input"
        if name in SEEDS:
            original, stem = SEEDS[name]
            supplied = tmp / ("bare" if name == "aliasfolder" else stem + ".solidproj")
            shutil.copytree(seeds/original, supplied)
            if name == "stalelock":
                (supplied / ".studio-saving").write_bytes(b"")
            before = tree(supplied)
        args = [arg.replace("%MODELS%", str(models)).replace("%PROJECT%", str(supplied))
                for arg in spec["arguments"]]
        print("Starting", name, flush=True)
        workspace, frames, transcript = capture(tmp, args, spec["actions"])
        result = collect(workspace, frames, spec, dest)
        result["snapshot"] = fingerprint(tested_sources([transcript]))
        if name in SEEDS:
            after = tree(supplied)
            require(before == after, f"Supplied project changed during {name}")
            result["supplied"] = {"before": fingerprint(before), "after": fingerprint(after),
                                  "project": snapshot(supplied),
                                  "marker": (supplied/".studio-saving").is_file()}
        for original, stem in set(SEEDS.values()):
            if name == original:
                shutil.copytree(workspace/"projects"/(stem+".solidproj"), seeds/name)
        print("Captured", name, len(result["screens"]), "screens", flush=True)
        return result


def run(out, names):
    out.mkdir(parents=True, exist_ok=False)
    record(out / "producer.json", {name: digest(HERE / name)
           for name in ("regression_audit.py", "regression_results.py")})
    results = {}
    with tempfile.TemporaryDirectory(prefix="solid-models-") as work:
        work = Path(work).resolve()
        models = work / "models"
        shutil.copytree(FIXTURES, models)
        (models / "lot").mkdir()
        shutil.copyfile(models/"complete.stl", models/"lot/complete.stl")
        shutil.copyfile(models/"sample plate 01.stl", models/"sample_plate_01.stl")
        full = (models/"complete.stl").read_bytes()
        partial = (models/"missing.stl").read_bytes()
        require(full.startswith(partial) and b"solid Arm\n" in partial and
                not partial.endswith(b"endsolid Arm\n"), "Truncated fixture is not a partial second body")
        before = tree(models)
        seeds = work/"seeds"
        seeds.mkdir()
        if names:
            names = set(names) | {SEEDS[n][0] for n in names if n in SEEDS}
        for name in CASES:
            if not names or name in names:
                results[name] = launch(name, out, models, seeds)
                record(out / "results.json", results)
        require(before == tree(models), "Input models changed")
    require(len({r["snapshot"] for r in results.values()}) == 1, "Implementation changed between launches")
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--only", nargs="+", choices=list(CASES))
    parser.add_argument("--check", action="store_true", help="Verify saved observations without launching Studio")
    args = parser.parse_args()
    if args.check and args.only:
        parser.error("Offline verification requires a complete run")
    data = read(args.out / "results.json") if args.check else run(args.out, args.only)
    from regression_results import check
    check(data, args.out, CASES, complete=not args.only)
