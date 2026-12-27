"""Resolve local Cargo dependencies without editing either installed checkout.

The canonical project has studio, shared, engine and makepad as siblings.
A JIT workspace places the app under mp/apps. A DevHub checkout already has
a Makepad tree and uses a separate project for the engine and shared crates.
Use lexical relative paths so a preview never follows links on the host.
"""

from pathlib import Path
import os
import re


PATH = re.compile(r'(?P<prefix>\bpath\s*=\s*")(?P<path>[^"]+)"')
APP = Path("studio/Cargo.toml")
MIRROR = Path("devhub/tree/apps/solid_studio")
PROJECT = Path("solidworks")
TREE = Path("devhub/tree")


def relocate(text, source, dest, project, makepad):
    """Rebase every local path, including source paths, within known roots."""
    def replace(match):
        path = Path(os.path.normpath(source.parent / match["path"]))
        if path.is_absolute() or not path.parts or path.parts[0] not in ("studio", "engine", "shared", "makepad"):
            raise ValueError(f"Unmapped local dependency in {source} ({match['path']})")
        if path.is_relative_to(source.parent):
            target = dest.parent / path.relative_to(source.parent)
        elif path.parts[0] == "makepad":
            target = makepad / path.relative_to("makepad")
        else:
            target = project / path
        return match["prefix"] + Path(os.path.relpath(target, dest.parent)).as_posix() + '"'

    return PATH.sub(replace, text)


def engine_manifest(text):
    """Give Relax a core-only view of the repository workspace."""
    lines = [line for line in text.splitlines(keepends=True)
             if not line.strip().startswith(('"shared/', '"studio"', 'exclude = '))]
    if not any('"engine/crates/solid-cli"' in line for line in lines):
        raise ValueError("Unexpected workspace members")
    return "".join(lines).replace('"engine/crates/', '"crates/')


def jit_manifest(text):
    # Relax matches preinstalled procedural macros by their Makepad paths.
    # Loading widgets a second time via apps/makepad can break that match.
    return relocate(text, APP, Path("mp/apps/solid-studio/Cargo.toml"), Path("mp/apps"), Path("mp"))


def devhub_manifests(files):
    """Derive a release preview separately from the byte-identical JIT sources.

    'files' maps project-relative paths to bytes. The results are relative to
    the parent of solidworks and devhub. No links or machine paths are needed.
    """
    manifests = {}
    for name, content in files.items():
        source = Path(name)
        if source.name != "Cargo.toml" or source.parts[0] not in {"studio", "shared", "engine"}:
            continue
        destinations = [PROJECT / source]
        if source == APP:
            destinations.append(MIRROR / "Cargo.toml")
        for dest in destinations:
            manifest = content.decode()
            if dest.parent == MIRROR:
                # Standalone preview resides in the target Makepad workspace.
                # Preserve the tested dependency versions in that workspace.
                root = files["Cargo.toml"].decode()
                for dep in ["version", "edition", "sha2", "serde", "serde_json", "zip"]:
                    declared = re.search(r"^" + dep + r" = .+$", root, re.M)
                    if not declared:
                        raise ValueError(f"Missing {dep} in workspace manifest")
                    manifest = manifest.replace(f"{dep}.workspace = true", declared[0])
            result = relocate(manifest, source, dest, PROJECT, TREE).encode()
            if result != content or dest.parent == MIRROR:
                manifests[dest.as_posix()] = result
    if (MIRROR / "Cargo.toml").as_posix() not in manifests:
        raise ValueError("Missing Studio manifest")
    return manifests

RESOURCE_ROOT = "../../makepad/widgets/resources/"
RESOURCES = Path("studio/src/paths.rs")


def widget_assets(files):
    text = files[RESOURCES.as_posix()].decode()
    names = re.findall(r'widget_resource!\("([a-zA-Z0-9_./-]+)"\)', text)
    if not names or len(names) != len(set(names)) or text.count(RESOURCE_ROOT) != 1:
        raise ValueError("Inconsistent list of embedded Makepad resources")
    if any(Path(n).is_absolute() or ".." in Path(n).parts for n in names):
        raise ValueError("Invalid resource name")
    return [f"widgets/resources/{name}" for name in names]


def devhub_preview(files):
    """Project inputs take precedence. Generate a distinct, inert preview."""
    widget_assets(files)
    preview = {(MIRROR / Path(k).relative_to("studio")).as_posix(): v
               for k, v in files.items() if k.startswith("studio/src/")}
    preview.update(devhub_manifests(files))
    for dest in (PROJECT / RESOURCES, MIRROR / "src/paths.rs"):
        root = Path(os.path.relpath(TREE / "widgets/resources", dest.parent)).as_posix() + "/"
        preview[dest.as_posix()] = files[RESOURCES.as_posix()].replace(RESOURCE_ROOT.encode(), root.encode())
    return preview
