#!/usr/bin/env python3
"""Inventory or restore pre-repair generated files. Nothing is uploaded or deleted."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys

ROOT = Path(__file__).resolve().parents[1]
STORE = ROOT.parent / (ROOT.name + "-artifacts") / "2026-12-27"
BASELINE = STORE / "baseline"
MEDIA = ("docs/review/studio-v3/frames", "docs/ux/ld", "docs/verify/makepad_live")
PENDING = ("dist/pending-20261226", "dist/pending-process-tabs-20261226", "dist/pending-sla-20261226")
LEGACY = ("bin/solid-gen", "bin/solid-mcp", "bin/solid-studio")
COPIES = ("bin/solid-occt-cli", "docs/verification/studio-v3")
PREVIOUS = "out/review-2026-12-27"


def digest(path):
    with path.open("rb") as stream:
        h = hashlib.sha256()
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(block)
        return h.hexdigest()


def inventory(root, items):
    records = {}
    for key in items:
        item = root / key
        if item.is_symlink() or not item.exists():
            raise ValueError(f"Expected a local file or directory at {item}")
        for path in (sorted(item.rglob("*")) if item.is_dir() else [item]):
            if path.is_symlink() or (not path.is_dir() and not path.is_file()):
                raise ValueError(f"Linked or special entry at {path}")
            if path.is_file():
                records[path.relative_to(root).as_posix()] = digest(path)
    return records


def copy(source, dest):
    dest.parent.mkdir(exist_ok=True, parents=True)
    if dest.is_symlink() or dest.exists():
        raise ValueError(f"Occupied destination {dest}")
    if source.is_dir():
        shutil.copytree(source, dest)
    else:
        shutil.copy2(source, dest)


def link(key):
    path = ROOT / key
    path.parent.mkdir(exist_ok=True, parents=True)
    path.symlink_to(os.path.relpath(BASELINE / key, path.parent), target_is_directory=True)


def archive():
    # One-time migration. Pin the original tree before any rename and keep the
    # only native dependency used by the JIT mode at its current location.
    if STORE.is_symlink() or STORE.parent.is_symlink() or BASELINE.exists():
        raise ValueError(f"Expected a fresh local archive at {BASELINE}")
    original = json.loads((ROOT / "docs/review/studio-v3/artifacts.json").read_text())
    items = [*LEGACY, *PENDING, *MEDIA, *("out/" + p.name for p in sorted((ROOT/"out").iterdir()))]
    records = inventory(ROOT, items + list(COPIES))
    for group in ["reviewed_sha256", "additional_references_sha256"]:
        for name, sha in original[group].items():
            if name.startswith(("bin/", "out/")) and records.get(name) != sha:
                raise ValueError(f"Live file does not match the historical release at {name}")
    BASELINE.mkdir(mode=0o700, parents=True)
    moved, linked = [], []
    (BASELINE/"inventory.json").write_text(json.dumps({"moved": items,"sha256": records},
                                                      indent=2, ensure_ascii=False) + "\n")
    try:
        for key in COPIES:
            copy(ROOT/key, BASELINE/key)
        for key in items:
            dest = BASELINE/key
            dest.parent.mkdir(exist_ok=True, parents=True)
            (ROOT/key).rename(dest)
            moved.append(key)
        for key in (*MEDIA, PREVIOUS):
            link(key)
            linked.append(key)
        verify()
    except BaseException:
        for key in reversed(linked):
            (ROOT/key).unlink()
        for key in reversed(moved):
            (BASELINE/key).rename(ROOT/key)
        raise


def verify():
    data = json.loads((BASELINE/"inventory.json").read_text())
    fixed = set(LEGACY + PENDING + MEDIA)
    keys = data["moved"]
    if not fixed.issubset(keys) or len(set(keys)) != len(keys):
        raise ValueError("Unexpected baseline inventory")
    for key in keys:
        path = Path(key)
        if key not in fixed and (len(path.parts) != 2 or path.parent != Path("out")
                                 or path.name in (".", "..") or path.as_posix() != key):
            raise ValueError(f"Invalid archive path {key}")
    actual = inventory(BASELINE, keys + list(COPIES))
    if actual != data["sha256"]:
        bad = [k for k in actual.keys() | data["sha256"].keys() if actual.get(k) != data["sha256"].get(k)]
        raise ValueError(f"Unexpected file changes in archive {bad[:4]}")
    count = sum((BASELINE/k).stat().st_size for k in actual)
    print(f"Verified {len(actual)} files ({count:,} bytes) in {BASELINE}")
    return keys


def restore():
    keys = verify()
    for key in keys:
        path = ROOT/key
        if path.is_symlink():
            if key not in (*MEDIA, PREVIOUS) or path.resolve() != BASELINE/key:
                raise ValueError(f"Unrecognized link {path}")
        elif path.exists():
            raise ValueError(f"Restore refuses to overwrite {path}")
    for key in keys:
        path = ROOT/key
        if path.is_symlink():
            path.unlink()
            try:
                copy(BASELINE/key, path)
            except BaseException:
                if not path.exists():
                    link(key)
                raise
        else:
            copy(BASELINE/key, path)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--archive", action="store_true", help="Move the original local 2026-12-27 outputs once")
    action.add_argument("--restore", action="store_true", help="Copy archived files back into unoccupied paths")
    action.add_argument("--verify", action="store_true", help="Verify every archived checksum (default)")
    options = parser.parse_args()
    try:
        (archive if options.archive else restore if options.restore else verify)()
    except (OSError, ValueError) as e:
        sys.exit(str(e))
