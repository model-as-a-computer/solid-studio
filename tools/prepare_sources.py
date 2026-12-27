#!/usr/bin/env python3
"""Prepare the installed Makepad and Fab sources and a verified offline Cargo mirror.

No binaries are built. Upstream checkouts and the global Cargo home are read-only.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile

from jit_deps import info, registry_packages, resource, sha256

ROOT = Path(__file__).resolve().parents[1]
HOME = Path.home()
CACHE = HOME / ".cache/solid-studio-jit"
CARGO = Path(os.environ.get("CARGO_HOME", HOME / ".cargo")).expanduser().resolve()
LOCK = Path(__file__).with_name("source-lock.json")
COMPONENTS = ("widgets", "draw", "libs", "tools", "platform", "code_editor")
FAB = Path("apps/apps/fab")


def fab_inventory(folder, spec):
    result = {}
    for name in spec["files"]:
        source = folder / name
        if not source.exists():
            raise ValueError(f"Missing Fab source {name}. Set FAB_ROOT to the installed workspace.")
        for f in sorted(source.rglob("*")) if source.is_dir() else [source]:
            rel = f.relative_to(folder)
            if any(p in (".git", "target", ".DS_Store", "build", "__pycache__") for p in rel.parts):
                continue
            if f.is_symlink() or not (f.is_dir() or f.is_file()):
                raise ValueError(f"Unexpected linked or special file in Fab sources {rel}")
            if f.is_file():
                result[rel.as_posix()] = sha256(f)
    return result


def fingerprint(entries):
    return hashlib.sha256(json.dumps(entries, sort_keys=True).encode()).hexdigest()


def makepad_source(source, spec):
    candidates = ([source] if source else
                  sorted((CARGO / "git/checkouts").glob(f'makepad-*/{spec["rev"][:7]}')) +
                  [ROOT.parent / "makepad"])
    for p in candidates:
        p = Path(p).expanduser().resolve()
        if not (p / "Cargo.toml").is_file() or sha256(p / "Cargo.toml") != spec["manifest_sha256"]:
            continue
        if (p / ".git").exists():
            git = ["git", "--no-optional-locks", "-C", str(p)]
            if subprocess.check_output(git + ["rev-parse", "HEAD"], text=True).strip() != spec["rev"]:
                continue
            subprocess.run(git + ["diff", "--quiet", "HEAD", "--", *COMPONENTS], check=True)
        return p
    raise ValueError(f'Set MAKEPAD_ROOT to the installed Makepad checkout at {spec["rev"]}.')


def install_fab(path, mp, fab, spec):
    target = path / "apps/apps"
    choices = [fab] if fab else [mp, ROOT / "makepad", ROOT.parent / "makepad", HOME / "devhub/tree"]
    for p in choices:
        base = Path(p).expanduser().resolve() / "apps/apps"
        if (base / "fab/slicer/Cargo.toml").is_file():
            entries = fab_inventory(base, spec)
            if fingerprint(entries) == spec["sha256"]:
                for name in entries:
                    (target / name).parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(base / name, target / name)
                return
    raise ValueError(f'Set FAB_ROOT to the installed workspace with apps/apps at {spec["rev"]}.')


def install_registry(target, packages, offline, cache):
    for crate, version, digest in packages:
        name = f"{crate}-{version}"
        arc = next((CARGO / "registry/cache").glob(f"index.*/{name}.crate"), None)
        if arc is None or sha256(arc) != digest:
            arc = resource(cache, offline, f"https://static.crates.io/crates/{crate}/{name}.crate", digest)
        hashes = {}
        with tarfile.open(arc) as source:
            for member in source:
                rel = Path(member.name)
                if member.isdir():
                    continue
                if not member.isfile() or len(rel.parts) < 2 or rel.parts[0] != name or ".." in rel.parts:
                    raise ValueError(f"Bad source path in {name}")
                dest = target / rel
                dest.parent.mkdir(parents=True, exist_ok=True)
                with source.extractfile(member) as src, dest.open("xb") as out:
                    shutil.copyfileobj(src, out)
                hashes[rel.relative_to(name).as_posix()] = sha256(dest)
        (target / name / ".cargo-checksum.json").write_text(json.dumps({"files": hashes, "package": digest}))


def verify_sources(mp, fab):
    spec = json.loads(LOCK.read_bytes())
    if sha256(mp / "Cargo.toml") != spec["makepad"]["manifest_sha256"]:
        raise ValueError("Unexpected Makepad manifest. Run tools/prepare_sources.py for the pinned sources.")
    if fingerprint(fab_inventory(fab / "apps/apps", spec["fab"])) != spec["fab"]["sha256"]:
        raise ValueError("Fab sources differ from tools/source-lock.json")


def prepare(args):
    spec = json.loads(LOCK.read_bytes())
    packages = registry_packages(ROOT / "Cargo.lock")
    sources = CACHE / "sources"
    sources.mkdir(parents=True, exist_ok=True)
    key = fingerprint([spec, packages])
    result = sources / key
    if not result.exists():
        mp = makepad_source(args.makepad_root, spec["makepad"])
        with tempfile.TemporaryDirectory(dir=sources) as tmp:
            path = Path(tmp) / "prepared"
            path.mkdir()
            install_fab(path, mp, args.fab_root, spec["fab"])
            for name in COMPONENTS:
                (path / name).symlink_to(mp / name, target_is_directory=True)
            shutil.copyfile(mp / "Cargo.toml", path / "Cargo.toml")
            shutil.copyfile(mp / "LICENSE", path / "LICENSE")
            install_registry(path / "registry", packages, args.offline, args.cache)
            verify_sources(path, path)
            path.rename(result)
    verify_sources(result, result)
    local = ROOT / "makepad"
    if local.is_symlink() and local.resolve().parent == sources:
        if local.resolve() != result:
            with tempfile.TemporaryDirectory(dir=ROOT) as tmp:
                update = Path(tmp) / "next"
                update.symlink_to(result, target_is_directory=True)
                update.replace(local)
    elif not os.path.lexists(local):
        local.symlink_to(result, target_is_directory=True)
    else:
        raise ValueError("The existing makepad directory is not managed by this tool. It was preserved.")
    config = ROOT / ".cargo/config.toml"
    config.parent.mkdir(exist_ok=True)
    text = ('# Local Solid Studio dependencies prepared by tools/prepare_sources.py\n'
            '[source.crates-io]\nreplace-with = "solid-installed"\n'
            '[source.solid-installed]\ndirectory = "makepad/registry"\n')
    if not os.path.lexists(config):
        with config.open("x") as dest:
            dest.write(text)
    elif config.is_symlink() or config.read_text() != text:
        raise ValueError(f"Existing {config} was preserved. Use the prepared makepad/registry directory.")
    data = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--offline", "--locked", "--format-version", "1"], cwd=ROOT))
    info(f'Offline metadata verified for {len(data["workspace_members"])} workspace members, '
         f'{len(data["packages"])} packages and {len(packages)} registry sources.')


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", type=Path, default=CACHE / "archives")
    parser.add_argument("--offline", action="store_true", help="Require previously downloaded crate archives.")
    parser.add_argument("--makepad-root", type=Path, default=os.getenv("MAKEPAD_ROOT"))
    parser.add_argument("--fab-root", type=Path, default=os.getenv("FAB_ROOT"))
    try:
        prepare(parser.parse_args())
    except (ValueError, RuntimeError, OSError, subprocess.SubprocessError) as error:
        sys.exit(f"Dependency preparation failed. {error}")
