#!/usr/bin/env python3
"""Launch or test Solid Studio and the matching local engine via Relax JIT only."""

import argparse
import contextlib
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from jit_deps import draw_helper, executable, info, registry, sha256, step_helper, test_files
from studio_layout import jit_manifest

ROOT = Path(__file__).resolve().parents[1]
HOME = Path.home()
CARGO_HOME = Path(os.getenv("CARGO_HOME", HOME / ".cargo")).expanduser().resolve()
TESTED_MAKEPAD = "0a20972"


def locate(choice, options, marker, description):
    for path in ([Path(choice)] if choice else options):
        if path and (path.expanduser() / marker).is_file():
            return path.expanduser().resolve()
    raise RuntimeError(f"Set {description} to the installed source directory containing {marker}.")


def sources():
    checkouts = CARGO_HOME / "git/checkouts"
    trees = sorted(checkouts.glob(f"makepad-*/{TESTED_MAKEPAD}"))
    installed = HOME / ".local/bin/makepad-motion3d"
    # Some workspaces ship Fab separately from the base Makepad revision.
    local = ROOT.parent / "makepad"
    parent = installed.resolve().parents[2] if installed.is_file() else None
    mp = locate(os.getenv("MAKEPAD_ROOT"), [*trees, local, ROOT / "makepad", parent],
                "libs/csg/csg_cad/Cargo.toml", "MAKEPAD_ROOT")
    fab = locate(os.getenv("FAB_ROOT"), [mp, parent, local, ROOT / "makepad", HOME / "devhub/tree"],
                 "apps/apps/fab/slicer/Cargo.toml", "FAB_ROOT")
    return mp, fab


def overlay(folder, makepad, fab):
    # Studio is an application in the Makepad workspace. Engine crates
    # maintain their own workspace. Nothing is inserted into either checkout.
    mp = folder / "mp"
    app = mp / "apps/solid-studio"
    core = folder / "engine"
    shared = folder / "shared"
    (mp / "apps/makepad/apps").mkdir(parents=True)
    for name in ("libs", "widgets", "draw", "platform", "tools", "code_editor", "os", "xr"):
        if (makepad / name).is_dir():
            (mp / name).symlink_to(makepad / name, target_is_directory=True)
    for relative, source in [
        ("makepad", mp), ("mp/apps/apps", fab / "apps/apps"),
        ("mp/apps/engine", core), ("mp/apps/shared", shared),
        ("mp/apps/makepad/apps/apps", mp / "apps/apps"), ("mp/apps/makepad/libs", mp / "libs"),
        ("mp/apps/makepad/platform", mp / "platform"),
        ("mp/apps/makepad/widgets", mp / "widgets"),
    ]:
        (folder / relative).symlink_to(source, target_is_directory=True)
    ignore = shutil.ignore_patterns("target", ".git", ".DS_Store", "build", "__pycache__")
    for original, copy in [(ROOT / "engine", core), (ROOT / "shared", shared), (ROOT / "studio", app)]:
        shutil.copytree(original, copy, ignore=ignore)
    canonical = folder / "inputs/studio/Cargo.toml"
    canonical.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(app / "Cargo.toml", canonical)
    (app / "Cargo.toml").write_text(jit_manifest(canonical.read_text()))
    makefile = (makepad / "Cargo.toml").read_text()
    deps = makefile.split("[workspace.dependencies]", 1)[1].split("\n[", 1)[0]
    engine = (core / "Cargo.toml").read_text()
    package = engine.split("[workspace.package]", 1)[1].split("\n[", 1)[0]
    required = engine.split("[workspace.dependencies]", 1)[1].split("\n[", 1)[0]
    aliases = []
    for line in required.splitlines():
        if line and line.partition("=")[0].strip() in {
            "serde", "serde_json", "thiserror", "zip", "sha2", "solid-domain", "solid-ingest"
        }:
            aliases.append(line.replace('path = "crates/', 'path = "apps/engine/crates/'))
    (mp / "Cargo.toml").write_text(
        'workspace.members = ["apps/solid-studio"]\nworkspace.resolver = "2"\n'
        '[workspace.dependencies]\n' + deps + '\n' + '\n'.join(aliases) +
        '\n[workspace.package]\n' + package + '\n')
    for path in (mp, shared / "solid-geometry", shared / "solid-fab"):
        shutil.copyfile(core / "Cargo.lock", path / "Cargo.lock")
    return app, core


def relax_std(relax):
    """Accept a standalone installation or the standard library next to its runner."""
    if "RELAX_STD" in os.environ:
        return Path(os.environ["RELAX_STD"]).expanduser().resolve()
    installed = HOME / ".local/share/relax-std"
    exe = relax.resolve()
    if not installed.is_dir() and exe.parent.parent.name == "target":
        bundled = exe.parent.parent.parent / "libs/relax/compiler/std"
        if all((bundled / name).is_file() for name in ("core/lib.rs", "std/lib.rs", "stability.tsv")):
            return bundled
    return installed.resolve()


def prepare(folder, args):
    relax = Path(os.environ.get("RELAX", shutil.which("relax") or HOME / ".local/bin/relax")).expanduser().absolute()
    std = relax_std(relax)
    if not relax.is_file() or not std.is_dir():
        raise RuntimeError("Set RELAX and RELAX_STD to the matching installed JIT runner and standard library.")
    if args.test or args.capture or args.walkthrough or (args.headless and getattr(args, "mcp", False)):
        # A long desktop run must not switch scripts halfway through an edit.
        inputs = folder / "inputs"
        recorded = {}
        for original in test_files(ROOT):
            key = original.relative_to(ROOT).as_posix()
            copy = inputs / key
            copy.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(original, copy)
            recorded[key] = sha256(copy)
        (folder / "test-inputs.json").write_text(json.dumps(recorded, indent=2))
    makepad, fab = sources()
    info(f"Using Relax {relax}, Makepad {makepad} and Fab {fab}")
    app, core = overlay(folder, makepad, fab)
    cache = args.cache.expanduser().resolve()
    registry(core / "Cargo.lock", CARGO_HOME, folder, cache, args.offline)
    for child in ("bin", "logs", "tmp", "rt", "remote", "relax"):
        (folder / child).mkdir()
    if args.workspace:
        workspace = args.workspace.expanduser().resolve()
    elif args.check or args.test or args.headless or args.capture:
        workspace = folder / "workspace"
    else:
        workspace = HOME / ".local/share/solid-studio-jit/workspace"
    info(f"Workspace {workspace}")
    for d in ("out", "projects", "refs"):
        (workspace / d).mkdir(parents=True, exist_ok=True)
    for name, path, cmd in (("solid-studio", app, "solid-studio"),
                            ("solid-mcp", core, "solid-cli --bin solid-mcp"),
                            ("solid-gen", core, "solid-cli --bin solid-gen")):
        executable(folder / "bin" / name, f'cd {shlex.quote(str(path))}\n'
                   f'exec {shlex.quote(str(relax))} run --unattended {cmd} -- "$@"')
    env = {
        "HOME": folder / "home", "TMPDIR": str(folder / "tmp") + "/",
        "RELAX_HOME": folder / "relax", "RELAX_STD": std, "RUSTUP_HOME": os.getenv("RUSTUP_HOME", HOME / ".rustup"),
        "XDG_RUNTIME_DIR": folder / "rt", "MAKEPAD_REMOTE_REGISTRY": folder / "remote",
        "CARGO_HOME": folder / "home/.cargo", "CARGO_NET_OFFLINE": "true",
        "SOLIDWORKS_HOME": workspace, "SOLID_WORKSPACE": workspace, "SOLID_PROJECTS_ROOT": workspace / "projects",
        "SOLID_CRITERIA_DIR": core / "profiles",
        "SOLID_FOAM_ASSETS": ROOT / "engine/native/openfoam_crosswlf_tait",
        "SOLID_MCP_CLI": folder / "bin/solid-mcp", "SOLID_GEN_CLI": folder / "bin/solid-gen",
        "CARGO_BIN_EXE_solid-mcp": folder / "bin/solid-mcp", "CARGO_BIN_EXE_solid-gen": folder / "bin/solid-gen",
        "PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "LANG": "en_US.UTF-8",
    }
    # Keep HOME private for the runner. Only explicit paths entered in an
    # interactive Studio window expand "~/" against the launching user's home.
    if not (args.test or args.check or args.headless or args.capture or getattr(args, "mcp", False)):
        env["SOLID_INPUT_HOME"] = HOME
    if workspace == folder / "workspace":
        env["SOLID_ISOLATED_WORKSPACE"] = "1"
    # The private HOME and PATH intentionally exclude other workspaces.
    # Pass only the selected native runtime paths. The explicit path wins
    # even when it is invalid, so a different installation cannot take over.
    for name in ("SOLID_FOAM_APP","SOLID_FOAM_CLI","SOLID_OPENFOAM_PLUGIN"):
        if name in os.environ:
            env[name] = Path(os.environ[name]).expanduser().absolute()
    if "SOLID_FOAM_APP" not in env:
        bundles = sorted((HOME / "Applications").glob("OpenFOAM*.app"))
        if bundles:
            env["SOLID_FOAM_APP"] = bundles[-1]
    if "SOLID_FOAM_CLI" not in env and (foam := shutil.which("openfoam")):
        env["SOLID_FOAM_CLI"] = Path(foam).absolute()
    # Both the isolated desktop and its local engine honor the CPU budget.
    for name in ("MAKEPAD_CPU_CORES", "RAYON_NUM_THREADS"):
        value = os.environ.get(name, "").strip()
        if value.isascii() and value.isdecimal() and int(value) > 0:
            env[name] = value
    if not args.no_ccx:
        ccx = os.getenv("SOLID_CCX") or shutil.which("ccx")
        if ccx:
            helper = Path(ccx).expanduser().resolve(strict=True)
            if not helper.is_file() or not os.access(helper, os.X_OK):
                raise RuntimeError(f"Cannot execute CalculiX at {helper}")
            env["SOLID_CCX"] = helper
            info(f"CalculiX cross-check enabled with {helper}")
    if args.headless or args.capture or args.test or args.check:
        env.update(MAKEPAD_HIDE_WINDOWS="1", MAKEPAD_NO_FOCUS="1")
    if args.metal:
        env["MAKEPAD_HAL_BACKEND"] = "metal"
    if args.robot:
        if not (args.robot / "adora_nano.urdf").is_file():
            raise RuntimeError("Expected a directory containing adora_nano.urdf and its meshes")
        shutil.copytree(args.robot, workspace / "refs/adora-nano/adora_nano")
    if args.capture or (args.headless and not args.workspace):
        # Opening a project can replay recovery records and write its autosave.
        # Never operate on an original project in a private walkthrough.
        for i, option in enumerate(args.studio[:-1]):
            if option != "--load":
                continue
            src = Path(args.studio[i + 1])
            if src.is_dir() and src.suffix.lower() == ".solidproj":
                copy = workspace / "projects" / src.name
                shutil.copytree(src, copy)
                args.studio[i + 1] = str(copy)
    if not args.no_step:
        try:
            env["SOLID_OCCT_CLI"], env["SOLID_OCCT_RUNTIME_ID"] = step_helper(ROOT, folder, cache, args.offline, args.occt_libs, env)
            env.pop("SOLID_OCCT_DRAW", None)
            draw, key = draw_helper(ROOT, folder, cache, args.occt_libs, env)
            if draw:
                env.update(SOLID_OCCT_DRAW=draw)
                env["SOLID_OCCT_RUNTIME_ID"] += key
            else:
                info("Set SOLID_DRAW_EXE for exact STEP validation and engineering projections.")
        except (OSError, RuntimeError, subprocess.SubprocessError) as e:
            if args.test or args.check or any(a.lower().endswith((".step", ".stp")) for a in args.studio):
                raise
            info(f"STEP unavailable. {e}")
    return relax, {k: str(v) for k, v in env.items()}, app, core


def run(folder, args):
    relax, env, app, core = prepare(folder, args)

    def jit(directory, *command):
        info("Relax " + " ".join(command))
        if command[0] != "test" or not args.filter:
            subprocess.run([relax, *command], cwd=directory, env=env, check=True)
            return True
        # Relax exits nonzero when a test filter selects nothing. A filter
        # can legitimately select some test targets and skip others.
        empty = False
        with subprocess.Popen([relax, *command], cwd=directory, env=env,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              text=True, errors="replace") as proc:
            for line in proc.stdout:
                if line.strip()=="running 0 tests":
                    empty = True
                if line.startswith("error: no test matched "):
                    empty = True
                    continue
                sys.stdout.write(line)
                sys.stdout.flush()
        if proc.returncode and not empty:
            raise subprocess.CalledProcessError(proc.returncode, proc.args)
        return not empty

    if args.headless or args.capture:
        env["SOLID_NO_NATIVE_DIALOGS"]="1"
    if args.check:
        jit(core, "check", "solid-cli")
        jit(app, "check", "solid-studio")
    elif args.test:
        tests = []
        if args.test in ("geometry", "all"):
            tests += [(folder / "shared/solid-geometry", "solid-geometry", "--lib")]
        if args.test in ("fab", "all"):
            tests += [(folder / "shared/solid-fab", "solid-fab", "--lib")]
        if args.test in ("engine", "all"):
            tests += [(core, c.name, "--lib") for c in sorted((core / "crates").glob("solid-*"))]
        if args.test in ("studio", "all"):
            tests += [(app, "solid-studio", "--lib")]
        if args.test in ("integration", "all"):
            tests += [(core, "solid-cli", "--test", test.stem)
                      for test in sorted((core / "crates/solid-cli/tests").glob("*.rs"))]
        failed = []
        matched = 0
        if args.test in ("engine", "all") and not args.filter:
            try:
                subprocess.run([sys.executable, "-B", "-m", "unittest", "test_reference"],
                               cwd=core / "native/openfoam_crosswlf_tait", check=True, env=env)
                matched += 1
            except subprocess.CalledProcessError:
                failed.append("OpenFOAM field I/O")
        for directory, crate, *target in tests:
            try:
                matched += int(jit(directory, "test", crate, *target, "--", "--test-threads=1", *([args.filter] if args.filter else [])))
            except subprocess.CalledProcessError:
                failed.append(" ".join([crate, *target]))
        if failed:
            raise RuntimeError("Failed test targets " + ", ".join(failed))
        if not matched:
            raise RuntimeError(f"No matching tests for {args.filter!r}")
    elif args.capture:
        driver = folder / "capture"
        (driver / "src").mkdir(parents=True)
        (driver / "Cargo.toml").write_text(
            '[package]\nname="solid-capture"\nversion="0.1.0"\nedition="2021"\n'
            '[dependencies]\nmakepad-remote={path="../mp/libs/remote"}\nserde_json="1.0"\n')
        shutil.copyfile(core / "Cargo.lock",driver / "Cargo.lock")
        harness = folder / "inputs"
        sys.path.insert(0, str(harness / "tools"))
        shutil.copyfile(harness / "tools/headless.rs", driver / "src/main.rs")
        output = args.capture.expanduser().resolve()
        output.mkdir(parents=True, exist_ok=True)
        env.update(SOLID_CAPTURE_ROOT=str(folder), SOLID_CAPTURE_DIR=str(output))
        interactions = []
        def capture(studio, actions):
            if actions:
                env["SOLID_CAPTURE_ACTIONS"] = str(actions.expanduser().resolve(strict=True))
            jit(driver, "run", "--unattended", "solid-capture", "--", *map(str, studio))
            lines = (folder / "logs/studio.log").read_text(errors="replace").splitlines()
            events = [row.split()[1:] for row in lines if row.startswith("[studio-control] ")]
            interactions.append({"script": actions.stem if actions else "startup", "events": events})
            (output / "interactions.json").write_text(json.dumps(interactions,indent=2)+"\n")
            if actions:
                from verify_controls import check_events
                check_events(actions, events)

        if args.walkthrough:
            from walkthrough import walkthrough
            walkthrough(capture, harness, Path(env["SOLIDWORKS_HOME"]), output, args.filter, env, assets=ROOT)
        else:
            actions = None
            if args.actions:
                actions = folder / "custom" / args.actions.name
                actions.parent.mkdir()
                shutil.copyfile(args.actions.expanduser().resolve(strict=True), actions)
                info(f"Custom actions SHA-256 {sha256(actions)}")
            capture(args.studio, actions)
    elif args.mcp:
        jit(core, "run", "--unattended", "solid-cli", "--bin", "solid-mcp", "--", *args.studio)
    else:
        remote = ["--remote"] if args.headless and "--remote" not in args.studio else []
        jit(app, "run", "--unattended", "solid-studio", "--", *remote, *args.studio)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="typecheck Studio and engine")
    mode.add_argument("--test", choices=["studio", "engine", "geometry", "fab", "integration", "all"])
    mode.add_argument("--mcp", action="store_true", help="start only the matching stdio server")
    mode.add_argument("--capture", type=Path, metavar="DIRECTORY", help="drive the running desktop and save screenshots")
    mode.add_argument("--walkthrough", type=Path, metavar="DIRECTORY",
                      help="exercise the running app on synthetic inputs and verify the saved documents and job")
    parser.add_argument("--metal", action="store_true", help="use the native Metal backend, keeping headless windows hidden")
    parser.add_argument("--actions", type=Path, help="input script for --capture")
    parser.add_argument("--headless", action="store_true", help="hide windows and enable Makepad Remote")
    parser.add_argument("--workspace", type=Path, help="set an explicit persistent document workspace for Studio or MCP")
    parser.add_argument("--keep", action="store_true", help="retain this private JIT session after exit")
    parser.add_argument("--filter", help="limit tests or walkthrough scenarios to names matching this substring")
    parser.add_argument("--robot", type=Path, help="copy an optional Adora Nano fixture folder into a test workspace")
    parser.add_argument("--cache", type=Path, default=HOME / ".cache/solid-studio-jit/archives")
    parser.add_argument("--offline", action="store_true", help="read from the installed registry and verified archive cache only")
    parser.add_argument("--occt-libs", type=Path, default=os.getenv("SOLID_OCCT_LIBS"), help="reuse preinstalled OCCT dynamic libraries")
    parser.add_argument("--no-ccx", action="store_true", help="disable the independent CalculiX displacement check")
    parser.add_argument("--no-step", action="store_true", help="skip preflight and provisioning of STEP support")
    parser.add_argument("studio", nargs=argparse.REMAINDER, help="pass application arguments after --")
    args = parser.parse_args()
    if args.walkthrough:
        if args.actions or args.studio:
            parser.error("--walkthrough provides its own actions and application arguments")
        args.capture = args.walkthrough
    if args.actions and not args.capture:
        parser.error("--actions requires --capture")
    if args.workspace and (args.test or args.check or args.capture or args.robot):
        parser.error("test, capture, check and fixture runs always use an isolated workspace")
    if args.robot and not (args.test or args.capture or args.headless):
        parser.error("--robot requires a private workspace")
    if args.studio and args.studio[0] == "--":
        args.studio.pop(0)
    for i, flag in enumerate(args.studio[:-1]):
        if flag == "--load":
            args.studio[i + 1] = str(Path(args.studio[i + 1]).expanduser().absolute())
    if args.keep:
        session = contextlib.nullcontext(tempfile.mkdtemp(prefix="solid-jit-"))
    else:
        session = tempfile.TemporaryDirectory(prefix="solid-jit-")
    with session as path:
        work = Path(path).resolve()
        info(f"Private JIT session {work}")
        run(work, args)


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, subprocess.SubprocessError) as failure:
        info(f"JIT stopped. {failure}")
        sys.exit(1)
