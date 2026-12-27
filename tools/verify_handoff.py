#!/usr/bin/env python3
"""Read-only verification of an unpacked Solid Studio handoff. No install mode."""

import argparse
import csv
from collections import Counter
import hashlib
import json
import posixpath
from pathlib import Path
import re
import sys
import unicodedata


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def relative(name):
    path = Path(name)
    if (not path.parts or path.is_absolute() or path.as_posix() != name
            or any(part.endswith((" ", ".")) for part in path.parts) or "\\" in name or ":" in name
            or any(ord(c) < 32 for c in name)):
        raise ValueError(f"Unsafe relative path {name!r}")
    return path


def safe_file(root, name):
    path = root
    for part in relative(name).parts:
        path /= part
        if path.is_symlink():
            raise ValueError(f"Link at {name}")
        if path.exists() and path != root / name and not path.is_dir():
            raise ValueError(f"Parent blocked at {name}")
    if path.exists() and not path.is_file():
        raise ValueError(f"Expected a regular file at {name}")
    return path


def status(old, candidate):
    if not candidate:
        return "无单独文件"
    return "新增" if old is None else "相同" if old == candidate else "待比对"


def comparison_rows(prior, source, preview):
    """Keep both layouts separate even when a destination occurs in both."""
    yield ["目标相对路径", "主源码对照", "发布预览对照", "M3 基线 SHA-256", "主源码 SHA-256", "发布预览 SHA-256"]
    for key, old in sorted(prior.items()):
        main, release = source.get(key), preview.get(key)
        yield [key, status(old, main), status(old, release), old or "", main or "", release or ""]


def check_layout(folder, entries, prior, audit):
    source = {k:v for k,v in entries.items() if k.startswith("solidworks/")}
    preview = {k.removeprefix("release-preview/"):v for k,v in entries.items() if k.startswith("release-preview/")}
    snapshot = (json.dumps(preview, ensure_ascii=False, indent=2, sort_keys=True) + "\n").encode()
    if hashlib.sha256(snapshot).hexdigest() != audit["release_preview_sha256"]:
        raise ValueError("Release layout differs from the checked preview")
    with safe_file(folder, "pending-files.csv").open(encoding="utf-8-sig", newline="") as table:
        if list(csv.reader(table)) != list(comparison_rows(prior, source, preview)):
            raise ValueError("Comparison table differs from the candidate layouts")


GUIDE = "solidworks/docs/verification/studio-v3/HANDOFF.zh-CN.md"


def evidence_guide(source: bytes) -> bytes:
    """Keep the archive's top-level Markdown usable from its new location."""
    def rebase(match):
        target, marker, anchor = match[1].partition("#")
        if target and (target.startswith("/") or ":" in target or "\\" in target):
            raise ValueError("Only local links may appear in the review guide")
        dest = posixpath.normpath(posixpath.join(posixpath.dirname(GUIDE), target)) if target else GUIDE
        if not dest.startswith("solidworks/"):
            raise ValueError("Guide link is outside the evidence tree")
        return "](" + relative(dest).as_posix() + marker + anchor + ")"
    return re.sub(r"\]\(([^)\n]+)\)", rebase, source.decode("utf-8")).encode("utf-8")


def check_folder(folder):
    index = safe_file(folder, "SHA256SUMS")
    entries = {}
    seen = set()
    for line in index.read_text(encoding="utf-8").splitlines():
        digest, sep, name = line.partition("  ")
        key = unicodedata.normalize("NFC", name).casefold()
        if not sep or not re.fullmatch("[0-9a-f]{64}", digest) or key in seen:
            raise ValueError(f"Invalid or repeated checksum row for {name}")
        seen.add(key)
        path = safe_file(folder, name)
        if not path.is_file() or sha256(path) != digest:
            raise ValueError(f"Missing or changed payload {name}")
        entries[name] = digest
    for file in folder.rglob("*"):
        name = file.relative_to(folder).as_posix()
        if file.is_symlink() or (not file.is_dir() and file.name != ".DS_Store"
                                and name != "SHA256SUMS" and name not in entries):
            raise ValueError(f"Unexpected entry {name}")
    if not {"PLAN.json", "README.zh-CN.md", "verify.py"} <= entries.keys():
        raise ValueError("Incomplete package index")
    plan = json.loads((folder / "PLAN.json").read_text(encoding="utf-8"))
    if plan.get("schema") != 1 or plan.get("mode") != "review-only":
        raise ValueError("Unknown handoff format")
    for key, old in plan["prior_sha256"].items():
        relative(key)
        if not key.startswith(("solidworks/", "devhub/tree/apps/solid_studio/")) and key != "devhub/tree/Cargo.lock":
            raise ValueError(f"Unexpected review target {key}")
        if old is not None and not re.fullmatch("[0-9a-f]{64}", old):
            raise ValueError(f"Unknown prior digest for {key}")
        if key not in entries and "release-preview/" + key not in entries:
            raise ValueError(f"Target missing from package {key}")
    if plan.get("kind") == "sources":
        actual = {name.removeprefix("release-preview/") for name in entries
                  if name.startswith(("solidworks/", "release-preview/"))}
        if actual != set(plan["prior_sha256"]):
            raise ValueError("Incomplete source comparison plan")
    elif plan.get("kind") != "evidence" or plan["prior_sha256"]:
        raise ValueError("Unexpected verification plan")
    evidence = plan["kind"] == "evidence"
    prefix = "solidworks/docs/verification/studio-v3/"
    index = prefix + "sources.json" if evidence else "verification-sources.json"
    if index not in entries or entries[index] != plan.get("verified_sources_sha256"):
        raise ValueError("Source index disagrees with the verification plan")
    sources = json.loads((folder / index).read_text(encoding="utf-8"))
    for name, digest in sources.items():
        relative(name)
        if not isinstance(digest, str) or not re.fullmatch("[0-9a-f]{64}", digest):
            raise ValueError(f"Invalid source digest for {name}")
    if entries["verify.py"] != sources.get("tools/verify_handoff.py"):
        raise ValueError("Verifier changed since the review")
    if evidence:
        if GUIDE not in entries:
            raise ValueError("Missing original review guide")
        top = evidence_guide((folder / GUIDE).read_bytes())
        if entries["README.zh-CN.md"] != hashlib.sha256(top).hexdigest():
            raise ValueError("Review instructions changed")
        for target in re.findall(r"\]\(([^)\n]+)\)", top.decode("utf-8")):
            if target.partition("#")[0] not in entries:
                raise ValueError("Missing guide destination " + target)
        if plan["cached_sources"]:
            raise ValueError("Evidence cannot specify deployment archives")
        if any(entries.get("solidworks/" + key) != digest for key, digest in sources.items()):
            raise ValueError("Evidence does not contain the verified sources")
        for name in entries:
            if name in ("verify.py", "README.zh-CN.md", "PLAN.json"):
                continue
            if not (name.startswith((prefix, "solidworks/docs/review/studio-v3/"))
                    or name.startswith("solidworks/") and name[len("solidworks/"):] in sources):
                raise ValueError(f"Unverified evidence payload {name}")
    else:
        if entries["README.zh-CN.md"] != sources.get(GUIDE.removeprefix("solidworks/")):
            raise ValueError("Source handoff instructions changed")
        for name, digest in entries.items():
            if name.startswith("solidworks/") and sources.get(name[len("solidworks/"):]) != digest:
                raise ValueError(f"Unverified source {name}")
        if "comparison.json" not in entries or entries["comparison.json"] != plan.get("comparison_sha256"):
            raise ValueError("Missing or changed target comparison")
        audit = json.loads((folder / "comparison.json").read_text(encoding="utf-8"))
        if audit.get("mode") != "read-only" or not audit.get("checked_utc"):
            raise ValueError("Supply a dated read-only inventory")
        baseline = json.dumps(plan["prior_sha256"], sort_keys=True).encode()
        if (hashlib.sha256(baseline).hexdigest() != audit["prior_sha256"]
                or plan["prior_sha256"] != audit["prior_files"]
                or sorted(plan["cached_sources"].values()) != sorted(audit["missing_sources"])):
            raise ValueError("Comparison plan differs from the read-only inventory")
        check_layout(folder, entries, plan["prior_sha256"], audit)
    for key in plan["cached_sources"]:
        if entries.get("offline/archives/" + key) != key:
            raise ValueError("Incorrect cached source archive")
    return entries, plan


def compare(home, entries, plan):
    if not home.is_dir() or not (home / "solidworks").is_dir() or not (home / "devhub/tree").is_dir():
        raise ValueError("Expected the parent of solidworks and devhub/tree")
    result = Counter()
    for key, old in sorted(plan["prior_sha256"].items()):
        path = safe_file(home, key)
        value = sha256(path) if path.is_file() else None
        # The canonical source and release preview are different alternatives.
        if value is not None and value == entries.get(key):
            status = "matches_source"
        elif value is not None and value == entries.get("release-preview/" + key):
            status = "matches_preview"
        elif old == value:
            status = "absent" if old is None else "matches_baseline"
        else:
            status = "conflict"
            print(f"Review required for {key}", file=sys.stderr)
        result[status] += 1
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compare-home", type=Path, help="read both source locations under this directory")
    args = parser.parse_args()
    entries, plan = check_folder(Path(__file__).resolve().parent)
    print(f"Checked {len(entries)} files. No project, release or target was modified.")
    if args.compare_home:
        if not plan["prior_sha256"]:
            raise ValueError("Use the sources package for a target comparison")
        result = compare(args.compare_home.resolve(strict=True), entries, plan)
        print(json.dumps(result, sort_keys=True))
        if result["conflict"]:
            return 2
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, KeyError, TypeError, ValueError) as error:
        sys.exit(str(error))
