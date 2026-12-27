"""Prepare source dependencies and the supplied STEP helper in an isolated JIT session."""

import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile


def info(message):
    print(message, file=sys.stderr, flush=True)


def sha256(path):
    check = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            check.update(chunk)
    return check.hexdigest()


def test_files(root):
    """Inputs shared by the private JIT runs and the evidence collector."""
    files = [root / "shared/solid-geometry/tests/data/instances.step"]
    for folder_name in ("tools", "engine/profiles"):
        files.extend(p for p in (root / folder_name).rglob("*") if p.is_file()
                     and p.suffix in (".py", ".rs", ".txt", ".json", ".tcl", ".xls", ".urdf")
                     and p.name != "review_evidence.py")
    for name in ("fixtures.py", "electronics.py", "actions.json"):
        files.append(root / "docs/review/studio-v3" / name)
    return sorted(files)


def resource(cache, offline, url, digest, size=None):
    """Return a verified archive. No install scripts or build tools are used."""
    if not re.fullmatch("[a-f0-9]{64}", digest):
        raise ValueError("Invalid archive digest")
    path = cache / digest
    if path.is_file() and sha256(path) == digest:
        return path
    if offline:
        raise RuntimeError(f"Missing offline dependency {url}. Populate --cache once with network access.")
    info(f"Fetching locked dependency {url}")
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as tmp:
        dest = Path(tmp) / "download"
        options = ["--disable", "--proto", "=https", "--fail", "--show-error", "--silent",
                   "--location", "--retry", "2", "--max-time", "180"]
        if url.startswith("https://ghcr.io/v2/homebrew/core/"):
            # Homebrew's public container registry uses an anonymous bearer.
            options += ["-H", "Authorization: Bearer QQ=="]
        subprocess.run(["curl", *options, "-o", str(dest), url], check=True)
        if (size is not None and dest.stat().st_size != size) or sha256(dest) != digest:
            raise RuntimeError(f"Archive verification failed for {url}")
        dest.replace(path)
    return path


def private_sources(directory):
    if directory.is_symlink():
        source = directory.resolve(strict=True)
        directory.unlink()
        shutil.copytree(source, directory, ignore=shutil.ignore_patterns("target", ".git"))

def literal_deprecations(directory):
    """Relax needs literal deprecated attributes, including in generated views."""
    private_sources(directory)
    for name in ("alias_slice", "matrix_view"):
        file = directory / "src/base" / (name + ".rs")

        def literal(match):
            target = match[1]
            if target.startswith("$"):
                return '#[deprecated = "Use the corresponding matrix view API."]'
            return f'#[deprecated = "Use {target} instead. See nalgebra issue 1076."]'

        original = file.read_text()
        updated = re.sub(r'#\[deprecated = slice_deprecation_note!\((\$?\w+)\)\]', literal, original)
        if updated == original or "deprecated = slice_deprecation_note!" in updated:
            raise RuntimeError(f"Unexpected nalgebra deprecation syntax in {file.name}")
        file.write_text(updated)
    info("Using literal nalgebra 0.35 deprecation messages for Relax")


def select_portable_vector_ops(directory):
    """Use wide's own scalar branches for intrinsics absent from the arm64 JIT."""
    private_sources(directory)
    for module, symbol in (("i8x16", "vmull_s8"), ("i16x8", "vuzpq_s16"),
                           ("i32x4", "vuzpq_s32"), ("u8x16", "vmull_u8"),
                           ("f64x2", "vcvtnq_s64_f64")):
        file = directory / "src" / f"{module}_.rs"
        source = file.read_text()
        pos = source.index(symbol + "(")
        gates = list(re.finditer(r'target_feature\s*=\s*"neon"', source[:pos]))
        if not gates or pos - gates[-1].end() > 650 or "#[cfg(" in source[gates[-1].end():pos]:
            raise RuntimeError(f"Unexpected {module} intrinsic guard in {file.name}")
        gate = gates[-1]
        file.write_text(source[:gate.start()] + "any()" + source[gate.end():])
    info("Using the portable wide 1.5.0 implementations of four saturating multiplies and one conversion")


def registry(lock, cargo_home, session, cache, offline):
    # The runner resolves the newest matching version it finds on disk. Limit
    # the private source registry to exactly the versions in the project lock.
    roots = sorted((cargo_home / "registry/src").glob("index.crates.io-*"))
    index = roots[0].name if roots else "index.crates.io-1949cf8c6b5b557f"
    out = session / "home/.cargo/registry/src" / index
    out.mkdir(parents=True)
    packages = re.findall(
        r'name = "([\w-]+)"\nversion = "([0-9.\w+-]+)"\nsource = "registry\+[^"]+"\nchecksum = "([a-f0-9]+)"',
        lock.read_text())
    if not packages:
        raise RuntimeError("No pinned registry packages in engine/Cargo.lock")

    def prepare(row):
        crate, version, digest = row
        name = f"{crate}-{version}"
        directory = out / name
        for root in roots:
            if (root / name / "Cargo.toml").is_file():
                directory.symlink_to(root / name, target_is_directory=True)
                return
        url = f"https://static.crates.io/crates/{crate}/{name}.crate"
        package = resource(cache, offline, url, digest)
        with tarfile.open(package) as source:
            for member in source:
                file = Path(member.name)
                if member.isdir():
                    continue
                if not member.isfile() or not file.parts or file.parts[0] != name or ".." in file.parts:
                    raise RuntimeError(f"Invalid source member in {name}")
                dest = out / file
                dest.parent.mkdir(parents=True, exist_ok=True)
                with source.extractfile(member) as src, dest.open("xb") as dst:
                    shutil.copyfileobj(src, dst)

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        list(pool.map(prepare, packages))
    if (out / "nalgebra-0.35.0").is_dir():
        literal_deprecations(out / "nalgebra-0.35.0")
    if platform.machine() in {"arm64", "aarch64"} and (out / "wide-1.5.0").is_dir():
        # Touch only a session-local copy. The global registry is read-only.
        select_portable_vector_ops(out / "wide-1.5.0")


def mac_libraries(session, cache, offline):
    """Extract only the prebuilt dylibs referenced by the tested arm64 helper."""
    metadata = json.loads(Path(__file__).with_name("occt-macos-arm64.json").read_text())
    folder = session / "occt-libs"
    folder.mkdir()
    links = []
    for name, spec in metadata.items():
        if spec["url"] != f'https://ghcr.io/v2/homebrew/core/{name}/blobs/sha256:{spec["sha256"]}':
            raise RuntimeError("Invalid STEP library manifest")
        archive = resource(cache, offline, spec["url"], spec["sha256"], spec["size"])
        with tarfile.open(archive) as source:
            for member in source:
                file = Path(member.name)
                if file.parent.name != "lib" or file.suffix != ".dylib":
                    continue
                if member.isfile():
                    dest = folder / file.name
                    with source.extractfile(member) as src, dest.open("xb") as dst:
                        shutil.copyfileobj(src, dst)
                    dest.chmod(0o755)
                elif member.issym() or member.islnk():
                    links.append((file.name, Path(member.linkname).name))
    for name, target in links:
        if target not in ("", ".", "..") and not os.path.lexists(folder / name):
            (folder / name).symlink_to(target)
    return folder


def executable(file, script):
    file.write_text("#!/bin/sh\nset -eu\n" + script + "\n")
    file.chmod(0o700)


def preflight_step(root, session, helper, env, private_libs):
    """Use the same clean environment and positional arguments as the two callers."""
    def run(args, setup, cwd):
        result = subprocess.run(args, cwd=cwd, env=setup, capture_output=True, timeout=30)
        if result.returncode != 0:
            detail = (result.stderr or result.stdout).decode(errors="replace")[-480:]
            raise RuntimeError(f"STEP {args[1]} failed ({result.returncode}). {detail}")
        return result

    def check(ok, message):
        if not ok:
            raise RuntimeError(f"STEP preflight failed. {message}")

    with tempfile.TemporaryDirectory(prefix="check STEP ", dir=session) as name:
        work = Path(name)
        source = work / "four bodies.stp"
        shutil.copyfile(root / "shared/solid-geometry/tests/data/instances.step", source)
        out = work / "converted"
        out.mkdir()
        inspection = run([helper, "inspect", source], env, work)
        run([helper, "tessellate", source, out, "0.1000"], env, work)
        try:
            report = json.loads(inspection.stdout.splitlines()[-1])
            data = json.loads((out / "step_assembly.json").read_bytes())
            check(report["brep_valid"] is True and report["solid_count"] == 4
                  and report["dims_mm"] == [92, 107, 31] and abs(report["volume_cm3"] - 49.152) < .001,
                  "Unexpected body count, dimensions or volume.")
            check(data["part_count"] == len(data["parts"]) == 4 and data["deflection_mm"] == .1
                  and data["bbox_mm"] == report["dims_mm"], "Inconsistent assembly or deflection.")
            meshes = set()
            for part in data["parts"]:
                path = out / "stl" / Path(part["stl_path"]).name
                content = path.read_bytes()
                triangles = int.from_bytes(content[80:84], "little")
                check(part["brep_valid"] is True and path not in meshes and triangles > 0
                      and len(content) == 84 + 50*triangles and triangles == part["triangle_count"]
                      and abs(part["volume_cm3"] - 12.288) < .001, "Invalid or repeated occurrence.")
                meshes.add(path)
            origins = sorted(p["bbox_min_mm"] for p in data["parts"])
            check(origins == [[18,10,5], [18,85,20], [86,10,5], [86,85,20]], "Lost placement.")
        except (IndexError, KeyError, TypeError, ValueError, OSError) as exc:
            raise RuntimeError(f"STEP converter returned an incompatible assembly. {exc}") from exc
        exe = helper.with_name("solid-occt-cli-real")
        ledger = dict(converter_sha256=sha256(exe if exe.is_file() else helper),
                      input_sha256=sha256(source), occt=report.get("occt_version"),
                      origins_mm=origins, bodies=len(meshes), dims_mm=report["dims_mm"],
                      volume_cm3=report["volume_cm3"], isolated_home=True, archive_runtime=private_libs)
        if private_libs and sys.platform == "darwin":
            # macOS strips DYLD_* on the way through /bin/sh. Run the same
            # converter a second time with the wrapper's explicit library path.
            libs = (session / "occt-libs").resolve()
            traced = run([exe, "inspect", source],
                         dict(env, DYLD_PRINT_LIBRARIES="1", DYLD_LIBRARY_PATH=str(libs)), work)
            files = re.findall(r"^dyld\[\d+\]: <[^>]+> (/.*)$", traced.stderr.decode(errors="replace"), re.M)
            local = set()
            other = set()
            for file in files:
                if file.startswith(("/usr/lib/", "/System/Library/")):
                    continue
                path = Path(file).resolve()
                if path.parent == libs:
                    local.add(path.name)
                elif path != exe.resolve():
                    other.add(path.name)
            ledger.update(loaded_libraries=sorted(local), external_libraries=sorted(other))
        (session / "step-runtime.json").write_text(json.dumps(ledger, indent=2) + "\n")


def step_helper(root, session, cache, offline, libraries, env):
    """Preflight the exact positional CLI that both Studio and the engine use."""
    override = os.environ.get("SOLID_OCCT_CLI")
    helper = Path(override).resolve() if override else root / "bin/solid-occt-cli"
    if not override and not helper.exists():
        # Historical out/bin also contains old Studio and engine binaries.
        # Reuse only the matching STEP helper and still run the shape preflight.
        legacy = root / "out/bin/solid-occt-cli"
        if legacy.is_file() and sha256(legacy) == "1427872d2082750f70fedd5885a27a8769ff41939086ee58d2232cd170005832":
            helper = legacy
    if not helper.is_file() or not os.access(helper, os.X_OK):
        raise RuntimeError(f"Missing STEP converter {helper}. Set SOLID_OCCT_CLI.")
    arm = sys.platform == "darwin" and platform.machine() == "arm64"
    if not override and not arm:
        raise RuntimeError("For STEP set SOLID_OCCT_CLI to the converter for this platform.")
    private = not libraries and not override and not Path("/opt/homebrew/opt/opencascade/lib/libTKDESTEP.8.0.dylib").is_file()
    if private:
        libraries = mac_libraries(session, cache, offline)
    identity = hashlib.sha256()
    if libraries:
        library_path = Path(libraries).expanduser().resolve(strict=True)
        native = session / "bin/solid-occt-cli-real"
        native.symlink_to(helper)
        variable = "DYLD_LIBRARY_PATH" if sys.platform == "darwin" else "LD_LIBRARY_PATH"
        helper = session / "bin/solid-occt-cli"
        (helper.parent / "occt-runtime").symlink_to(library_path, target_is_directory=True)
        # Stable wrapper bytes let separate JIT sessions share verified conversions.
        executable(helper, 'base="$(cd "$(dirname "$0")" && pwd -P)"\n'
                   f'export {variable}="$base/occt-runtime"\nexec "$base/solid-occt-cli-real" "$@"')
    elif not override and arm:
        library_path = Path("/opt/homebrew/opt/opencascade/lib")
    else:
        library_path = None
    if library_path:
        files = set()
        for lib in sorted(library_path.iterdir()):
            if not lib.is_file() or not (lib.name.endswith(".dylib") or ".so" in lib.name):
                continue
            identity.update(lib.name.encode())
            target = lib.resolve()
            identity.update(target.name.encode())
            if target not in files:
                files.add(target)
                identity.update(sha256(target).encode())
    identity.update(os.getenv("SOLID_OCCT_RUNTIME_ID", "").encode())
    if helper != session / "bin/solid-occt-cli":
        (session / "bin/solid-occt-cli").symlink_to(helper)
        helper = session / "bin/solid-occt-cli"
    preflight_step(root, session, helper, env, private)
    info(f"STEP converter preflight passed for four placed bodies ({helper})")
    return helper, identity.hexdigest()


def draw_helper(root, session, cache, libraries, env):
    """Reuse OCCT DRAW from the installed library tree or the verified runtime archive."""
    binary = os.getenv("SOLID_DRAW_EXE")
    resources = os.getenv("CSF_OCCTResourcePath") if binary else None
    if not binary:
        library = Path(libraries).expanduser() if libraries else Path("/opt/homebrew/opt/opencascade/lib")
        local = library.resolve().parent
        candidate = local / "libexec/DRAWEXE"
        if candidate.is_file() and (local / "share/opencascade/resources").is_dir():
            binary, resources = candidate, local / "share/opencascade/resources"
        elif platform.machine() == "arm64" and sys.platform == "darwin":
            spec = json.loads(Path(__file__).with_name("occt-macos-arm64.json").read_text())["opencascade"]
            if not (cache / spec["sha256"]).is_file():
                return None, ""
            # This is part of the same package as the converter libraries.
            archive = resource(cache, True, spec["url"], spec["sha256"], spec["size"])
            prefix = ("opencascade", spec["version"])
            binary = session / "bin/draw-batch"
            resources = session / "occt-resources"
            with tarfile.open(archive) as source:
                for member in source:
                    parts = Path(member.name).parts
                    if parts[:2] != prefix or not member.isfile() or ".." in parts:
                        continue
                    if parts[2:] == ("libexec", "DRAWEXE-" + spec["version"]):
                        dest = binary
                    elif parts[2:5] == ("share","opencascade","resources"):
                        dest = resources.joinpath(*parts[5:])
                    else:
                        continue
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    with source.extractfile(member) as src, dest.open("xb") as dst:
                        shutil.copyfileobj(src,dst)
            binary.chmod(0o700)
        else:
            return None, ""
    binary = Path(binary).expanduser().resolve(strict=True)
    runner = session / "bin/solid-occt-draw"
    script = session / "bin/inspect.tcl"
    shutil.copyfile(root / "tools/occt-draw.tcl",script)
    (runner.parent / "draw-program").symlink_to(binary)
    lines = ['base="$(cd "$(dirname "$0")" && pwd -P)"']
    if (runner.parent / "occt-runtime").is_dir():
        var = "DYLD_LIBRARY_PATH" if sys.platform == "darwin" else "LD_LIBRARY_PATH"
        lines.append(f'export {var}="$base/occt-runtime"')
    if resources:
        (runner.parent / "draw-data").symlink_to(Path(resources).resolve(),target_is_directory=True)
        lines.extend([
            'export CSF_OCCTResourcePath="$base/draw-data"',
            'export DRAWDEFAULT="$CSF_OCCTResourcePath/DrawResources/DrawDefault"',
            'export CSF_DrawPluginDefaults="$CSF_OCCTResourcePath/DrawResources"',
            'export CSF_StandardDefaults="$CSF_OCCTResourcePath/StdResource"',
            'export CSF_XSMessage="$CSF_OCCTResourcePath/XSMessage"',
            'export CSF_SHMessage="$CSF_OCCTResourcePath/SHMessage"',
        ])
    lines.append('exec "$base/draw-program" -b -f "$base/inspect.tcl"')
    executable(runner,"\n".join(lines))
    with tempfile.TemporaryDirectory(dir=session) as dest:
        probe = subprocess.run([runner], cwd=dest, timeout=25, capture_output=True,
                               env=dict(env, HOME=dest, SOLID_DRAW_JOB="probe"))
        file = Path(dest)/"draw.txt"
        if probe.returncode or not file.is_file():
            raise RuntimeError("Could not run OCCT DRAW. " +
                               (probe.stderr + probe.stdout).decode(errors="replace")[-380:])
        result = file.read_text().splitlines()
        if (result[:2] != ["topology 1 1 6 6 12 8","checks 1 1 1"] or result[-1]!="complete"
                or any(sum(line.startswith(view+" ") for line in result)!=4 for view in ("top","front","section"))):
            raise RuntimeError("OCCT DRAW did not return a valid 2 × 3 × 4 mm box")
    info("OCCT exact shape, intersection, projection and section checks passed")
    return runner, sha256(binary) + sha256(script)
