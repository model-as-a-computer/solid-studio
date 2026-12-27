#!/usr/bin/env python3
"""Bundle locally verified sources and a separate offline report. No target writes."""

import argparse
import csv
import hashlib
import json
from pathlib import Path
import re
import stat
import sys
import tempfile
import zipfile

from studio_layout import devhub_preview, widget_assets
from verify_handoff import check_folder, comparison_rows, evidence_guide, relative, safe_file, sha256

ROOT = Path(__file__).resolve().parents[1]
VERIFY = "docs/verification/studio-v3"
REVIEW = "docs/review/studio-v3"
LOCKS = ("solidworks/Cargo.lock", "devhub/tree/Cargo.lock")


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def encode(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True) + "\n").encode()


def source_files():
    pinned = read(ROOT / VERIFY / "sources.json")
    items = {}
    for name, expected in pinned.items():
        if not name.startswith(("tools/", "engine/", "shared/", "studio/", "docs/product/", "docs/mcp/")) and name not in ("README.md", "Cargo.toml", "Cargo.lock", ".gitignore"):
            continue
        file = ROOT / relative(name)
        if file.is_symlink() or sha256(file) != expected:
            raise ValueError(f"Source drift at {name}")
        items[name] = file.read_bytes()
    for name in ("actions.json", "fixtures.py", "electronics.py"):
        file = REVIEW + "/" + name
        if sha256(ROOT / file) != pinned[file]:
            raise ValueError(f"Fixture drift at {file}")
        items[file] = (ROOT / file).read_bytes()
    return items


def archive_sources(lock, requested, cache):
    records = re.findall(
        r'name = "([\w-]+)"\nversion = "([0-9.\w+-]+)"\nsource = "registry\+[^"]+"\nchecksum = "([a-f0-9]+)"',
        lock.decode())
    selected = {digest: f"{crate}-{version}" for crate, version, digest in records
                if f"{crate}-{version}" in requested}
    if set(selected.values()) != set(requested):
        raise ValueError("Unknown source archive requested")
    payload = {}
    for key in selected:
        file = cache / key
        if not re.fullmatch("[a-f0-9]{64}", key) or sha256(file) != key:
            raise ValueError(f"Archive disagrees with engine lock for {selected[key]}")
        payload["offline/archives/" + key] = file
    return selected, payload


def preview_files(files, rehearsal):
    preview = devhub_preview(files)
    for key, value in preview.items():
        if safe_file(rehearsal, key).read_bytes() != value:
            raise ValueError(f"Preview changed since layout rehearsal at {key}")
    for key in LOCKS:
        preview[key] = safe_file(rehearsal, key).read_bytes()
    for key in widget_assets(files):
        if not (rehearsal / "devhub/tree" / key).is_file():
            raise ValueError(f"Unresolved widget asset {key}")
    return {"release-preview/" + k: v for k, v in preview.items()}


def pack(target, payload, plan, guide):
    if plan["kind"] == "evidence":
        guide = evidence_guide(guide)
    payload.update({"verify.py": Path(__file__).with_name("verify_handoff.py"),
                    "README.zh-CN.md": guide, "PLAN.json": encode(plan)})
    sums = {}
    with zipfile.ZipFile(target, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=5) as out:
        for name, value in sorted(payload.items()):
            relative(name)
            if isinstance(value, Path):
                if value.is_symlink():
                    raise ValueError(f"Unexpected link {name}")
                raw = value.read_bytes()
            else:
                raw = value
            sums[name] = hashlib.sha256(raw).hexdigest()
            entry = zipfile.ZipInfo(name)
            entry.create_system = 3
            mode = 0o755 if name.endswith((".sh", ".py")) else 0o644
            entry.external_attr = (stat.S_IFREG | mode) << 16
            compression = zipfile.ZIP_STORED if name.endswith((".png", ".pdf")) else zipfile.ZIP_DEFLATED
            out.writestr(entry, raw, compress_type=compression, compresslevel=5)
        index = zipfile.ZipInfo("SHA256SUMS")
        index.create_system = 3
        index.external_attr = (stat.S_IFREG | 0o644) << 16
        out.writestr(index, "".join(f"{v}  {k}\n" for k,v in sums.items()))
    with tempfile.TemporaryDirectory() as tmp, zipfile.ZipFile(target) as archive:
        archive.extractall(tmp)
        check_folder(Path(tmp))
    return sha256(target)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="new local output directory")
    parser.add_argument("--evidence-only", action="store_true", help="package the verified sources and media locally, without a deployment preview")
    parser.add_argument("--inventory", type=Path, help="relative paths and digests from read-only comparison")
    parser.add_argument("--rehearsal", type=Path, help="separate layout verified with locked metadata")
    parser.add_argument("--cache", type=Path, default=Path.home() / ".cache/solid-studio-jit/archives")
    args = parser.parse_args()
    if args.evidence_only:
        if args.inventory or args.rehearsal:
            parser.error("A local evidence package does not use --inventory or --rehearsal")
    elif not (args.inventory and args.rehearsal):
        parser.error("Supply both --inventory and --rehearsal, or select --evidence-only")
    if args.out.exists() or args.out.is_symlink():
        raise ValueError("Expected a new package directory")
    with tempfile.TemporaryDirectory(dir=args.out.parent, prefix=".solid-handoff-") as working:
        stage = Path(working) / "packages"
        stage.mkdir()
        build(args, stage)
        if args.out.exists() or args.out.is_symlink():
            raise ValueError("Destination appeared during packaging")
        stage.rename(args.out)
    print((args.out / "SHA256SUMS").read_text(), end="")


def build_sources(args, stage, files, payload, info, guide):
    """Require an explicit read-only path inventory for this exact layout.

    Never reuse the old machine's observation as an approval for a newer tree.
    The comparison record is local input to the reviewer, not an attestation.
    """
    inventory = read(args.inventory)
    selected, archives = archive_sources(files["Cargo.lock"], inventory["missing_sources"], args.cache)
    preview = preview_files(files, args.rehearsal)
    identity = read(ROOT / VERIFY / "release.json")["target"]["candidate"]["implementation_sha256"]
    source_hashes = {k: hashlib.sha256(v).hexdigest() for k, v in payload.items()}
    layout_hashes = {k.removeprefix("release-preview/"): hashlib.sha256(v).hexdigest() for k, v in preview.items()}
    prior = inventory["prior_sha256"]
    if inventory["mode"] != "read-only" or inventory["implementation_sha256"] != identity:
        raise ValueError("Read-only inventory required for the current implementation")
    if set(prior) != set(source_hashes) | set(layout_hashes):
        raise ValueError("The comparison plan does not match the scanned destinations")
    if inventory["release_preview_sha256"] != hashlib.sha256(encode(layout_hashes)).hexdigest():
        raise ValueError("Release preview changed after the private metadata check")
    audit = {"prior_files": prior,
             "prior_sha256": hashlib.sha256(json.dumps(prior, sort_keys=True).encode()).hexdigest(),
             **{k: inventory[k] for k in ("mode", "checked_utc", "implementation_sha256",
                                         "release_preview_sha256", "missing_sources")}}
    table = stage / "pending-files.csv"
    with table.open("w", encoding="utf-8-sig", newline="") as f:
        csv.writer(f).writerows(comparison_rows(prior, source_hashes, layout_hashes))
    plan = dict(info, kind="sources", prior_sha256=prior, cached_sources=selected,
                comparison_sha256=hashlib.sha256(encode(audit)).hexdigest())
    name = "solid-studio-pending.zip"
    digest = pack(stage / name, {**payload, **preview, **archives, "verification-sources.json": ROOT / VERIFY / "sources.json",
        "local-checks.json": ROOT / VERIFY / "summary.json", "comparison.json": encode(audit),
        table.name: table}, plan, guide)
    return {name: digest, table.name: sha256(table)}


def build(args, stage):
    from review_evidence import check
    check(ROOT / VERIFY)
    files = source_files()
    info = {"schema": 1, "mode": "review-only", "verified_sources_sha256": sha256(ROOT / VERIFY / "sources.json")}
    payload = {"solidworks/" + k: v for k,v in files.items()}
    guide = (ROOT / VERIFY / "HANDOFF.zh-CN.md").read_bytes()
    results = {} if args.evidence_only else build_sources(args, stage, files, payload, info, guide)
    # Linked design references belong to the offline evidence, not the sync plan.
    for name in read(ROOT / VERIFY / "sources.json"):
        if name.startswith("docs/ux/ld/"):
            payload["solidworks/" + name] = ROOT / relative(name)
    # Include historical captures kept outside the source tree. Enumerate
    # the named media roots explicitly without following arbitrary symlinks.
    for folder in (VERIFY, REVIEW, REVIEW+"/frames", *(VERIFY+"/"+k for k in ("frames","startup","dimensions","metal","regressions"))):
        for file in (ROOT / folder).rglob("*"):
            if file.is_file() and file.name != ".DS_Store" and "__pycache__" not in file.parts:
                payload["solidworks/" + file.relative_to(ROOT).as_posix()] = file
    report = dict(info, kind="evidence", prior_sha256={}, cached_sources={})
    results["solid-studio-evidence.zip"] = pack(stage / "solid-studio-evidence.zip", payload, report, guide)
    sums = "".join(f"{key}  {name}\n" for name, key in results.items())
    (stage / "SHA256SUMS").write_text(sums)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, OSError) as error:
        sys.exit(str(error))
