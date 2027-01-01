#!/usr/bin/env python3
"""Launch or test Solid Studio and the matching local engine via Relax JIT only."""

import argparse
import contextlib
import json
import os
from pathlib import Path
import shlex
import stat
import shutil
import subprocess
import sys
import tempfile
try:
    import pwd
except ImportError:
    pwd = None

sys.dont_write_bytecode = True
from jit_deps import draw_helper, executable, info, registry, sha256, step_helper, test_files
from studio_layout import jit_manifest, engine_manifest
from prepare_sources import verify_sources, LOCK

ROOT = Path(__file__).resolve().parents[1]
HOME = Path.home()
def _os_login_home() -> Path:
    if pwd is not None:
        try:
            d = Path(pwd.getpwuid(os.getuid()).pw_dir)
            if d.is_dir():
                return d
        except Exception:
            pass
    return HOME

OS_HOME = _os_login_home()
CARGO_HOME = Path(os.getenv("CARGO_HOME", HOME / ".cargo")).expanduser().resolve()
TESTED_MAKEPAD = json.loads(LOCK.read_bytes())["makepad"]["rev"][:7]


def locate(choice, options, marker, description):
    for path in ([Path(choice)] if choice else options):
        if path and (path.expanduser() / marker).is_file():
            return path.expanduser().resolve()
    raise RuntimeError(f"Set {description} to the installed source directory containing {marker}.")


def sources():
    checkouts = CARGO_HOME / "git/checkouts"
    trees = sorted(checkouts.glob(f"makepad-*/{TESTED_MAKEPAD}"))
    # Prefer a prepared checkout or an explicitly selected source tree.
    local = ROOT.parent / "makepad"
    mp = locate(os.getenv("MAKEPAD_ROOT"), [ROOT / "makepad", *trees, local],
                "libs/csg/csg_cad/Cargo.toml", "MAKEPAD_ROOT")
    fab = locate(os.getenv("FAB_ROOT"), [mp, ROOT / "makepad", local, HOME / "devhub/tree"],
                 "apps/apps/fab/slicer/Cargo.toml", "FAB_ROOT")
    return mp, fab


def overlay(folder, makepad, fab):
    # Derive the two Relax entry points from the same locked workspace.
    # Neither installed source tree is modified.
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
    for name in ("Cargo.lock", "Cargo.toml"):
        shutil.copyfile(ROOT / name, folder / name)
    (core / "Cargo.toml").write_text(engine_manifest((folder / "Cargo.toml").read_text()))
    shutil.copyfile(folder / "Cargo.lock", core / "Cargo.lock")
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


def normalize_load(studio):
    result = []
    args = iter(studio)
    for option in args:
        if option == "--load" or option.startswith("--load="):
            raw = next(args, None) if option == "--load" else option.partition("=")[2]
            if not raw or raw.startswith("--"):
                raise RuntimeError("--load needs a file or directory")
            result.extend(("--load", str(Path(raw).expanduser().absolute())))
        else:
            result.append(option)
    return result


def isolate_projects(studio, workspace):
    """Match every project spelling accepted by the desktop before it can autosave."""
    for i, option in enumerate(studio[:-1]):
        if option != "--load":
            continue
        src = Path(studio[i + 1])
        if src.is_symlink():
            raise RuntimeError("Choose a regular model or project instead of a link")
        if src.name.lower() == "project.json" and src.is_file():
            src = src.parent
        if not src.is_dir() or (src.suffix.lower() != ".solidproj" and not (src / "project.json").is_file()):
            continue
        if src.is_symlink() or workspace.resolve().is_relative_to(src.resolve()):
            raise RuntimeError("Invalid project copy location")
        # Keep links as links during copying so even a late change cannot
        # cause copytree to follow one. Neither tree may contain a link.
        def inspect(directory, names):
            for name in names:
                kind = (Path(directory) / name).lstat().st_mode
                if not (stat.S_ISREG(kind) or stat.S_ISDIR(kind)):
                    raise RuntimeError(f"Linked or special project entry {name}")
            return set()
        name = (src.stem if src.suffix.lower() == ".solidproj" else src.name) + ".solidproj"
        copy = workspace / "projects" / name
        shutil.copytree(src, copy, symlinks=True, ignore=inspect)
        studio[i + 1] = str(copy)


def copy_reference_files(args, workspace):
    """Use regular files from the selected references only. Never write into projects."""
    source = getattr(args, "reference_brief", None) or ROOT / "projects/AdoraNano_SO102.solidproj/01_brief"
    target = workspace / "refs/adora-nano"
    for name in ("主体模流分析-prt0001.pptx", "dz-gdb_2026-12-4.stp"):
        original = source / name
        if original.is_symlink() or not original.is_file():
            if getattr(args, "strict", False) or getattr(args, "reference_brief", None):
                raise RuntimeError(f"Use --reference-brief with the folder containing {name}")
            info(f"SKIP factory fixture {name} (no --reference-brief)")
            continue
        target.mkdir(exist_ok=True)
        shutil.copyfile(original, target / name)
        info(f"Testing factory fixture {name} SHA-256 {sha256(target / name)}")
    if getattr(args, "so102", None):
        shutil.copytree(args.so102, workspace / "refs/SO-ARM102")
        for name in ("机械臂-1031.stp", "机械臂底座塑胶3D-1202.stp", "jxbdz-wk-a_2026-12-4.stp",
                     "机械臂底座BOM-1202.xls", "源起之道（机械臂底座塑胶）产品排摸表  - .xls"):
            shutil.copyfile(source / name, target / name)
    else:
        info("Full historical SO-102 bundle unavailable. Testing the incomplete reference response.")


def check_strict(args):
    if not getattr(args, "strict", False):
        return
    if args.no_step or args.no_ccx:
        raise RuntimeError("--strict requires STEP and CalculiX")
    if (args.test in ("all", "integration", "engine", "studio") or args.walkthrough) and not args.robot:
        raise RuntimeError("--strict requires --robot for fixture coverage")
    if args.walkthrough:
        if not shutil.which("sips"):
            raise RuntimeError("--strict requires sips for viewport checks")
        try:
            import fitz
            if not hasattr(fitz, "open"):
                raise ImportError
        except ImportError as e:
            raise RuntimeError("--strict requires PyMuPDF for PDF rendering checks") from e


def filtered_empty(returncode, lines):
    """Relax uses status 87 and a final diagnostic on an unmatched filter."""
    errors = [line for line in lines if line.startswith(("error:", "error[", "relax: "))]
    results = [line for line in lines if line.startswith("test result:")]
    runs = [line for line in lines if line.startswith("running ")]
    return (returncode == 87 and runs == ["running 0 tests"] and len(errors) == len(results) == 1
            and errors[0].startswith("error: no test matched ") and lines[-1] == errors[0]
            and results[0].startswith("test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured;"))


def prepare(folder, args):
    check_strict(args)
    strict = getattr(args, "strict", False)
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
    if strict:
        verify_sources(makepad, fab)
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
    if args.test:
        # Integration fixtures live in this private session's TMPDIR.
        env["SOLID_MCP_ROOTS"] = folder / "tmp"
    if strict:
        env["SOLID_STRICT"] = "1"
    for key in (
        "SOLID_CCX_TIMEOUT_SECS", "SOLID_MCP_TIMEOUT_SECS",
        "SOLID_LIVE_TWIN_FILE",
        "SOLID_CODEX_CLI", "SOLID_CODEX_HOME", "SOLID_CODEX_CWD",
        "SOLID_AGY_CLI", "SOLID_AGY_HOME", "ANTIGRAVITY_HOME",
        "SOLID_OCTOS_CLI", "SOLID_OCTOS_HOME", "OCTOS_HOME", "OCTOS_DATA_DIR",
        "GEMINI_API_KEY", "GOOGLE_CLOUD_PROJECT", "GOOGLE_APPLICATION_CREDENTIALS",
    ):
        if key in os.environ:
            env[key] = os.environ[key]
    # Forward the user's local agent CLIs (Codex, Antigravity/AGY, Octos), real home, and repo root
    # for interactive sessions and automated desktop captures.
    if not (args.test or args.check or getattr(args, "mcp", False)):
        agent_homes = [HOME] if OS_HOME == HOME else [HOME, OS_HOME]
        real_agent_home = next(
            (h for h in agent_homes if any((h / d).is_dir() for d in (".codex", ".octos", ".gemini"))),
            HOME,
        )
        env.setdefault("SOLID_REAL_HOME", str(real_agent_home))
        env.setdefault("SOLID_CODEX_CWD", str(ROOT))
        env.setdefault("SOLID_CODEX_PATH", os.environ.get("PATH", "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"))
        for auth_key in ("CODEX_HOME", "OPENAI_API_KEY"):
            if os.environ.get(auth_key):
                env.setdefault(auth_key, os.environ[auth_key])
        if not args.headless:
            env.setdefault("SOLID_LIVE_TWIN_FILE", str(ROOT / "out" / "v2_cache" / "live_twin.json"))
        for env_key, bin_name, rel_dirs in (
            ("SOLID_CODEX_CLI", "codex", (".local/bin", ".cargo/bin")),
            ("SOLID_AGY_CLI", "agy", (".local/bin", ".cargo/bin")),
            ("SOLID_OCTOS_CLI", "octos", (".local/bin", ".octos/bin", ".cargo/bin")),
        ):
            if env_key not in env:
                found = shutil.which(bin_name)
                if not found:
                    for h in agent_homes:
                        for rel in rel_dirs:
                            cand = h / rel / bin_name
                            if cand.is_file():
                                found = str(cand)
                                break
                        if found:
                            break
                if found:
                    env[env_key] = found
        codex_candidates = (
            [Path(os.environ["CODEX_HOME"]).expanduser()] if os.environ.get("CODEX_HOME") else []
        ) + [h / ".codex" for h in agent_homes]
        for cand in codex_candidates:
            if cand.is_dir():
                env.setdefault("SOLID_CODEX_HOME", str(cand))
                break
        octos_candidates = (
            [Path(os.environ["OCTOS_HOME"]).expanduser()] if os.environ.get("OCTOS_HOME") else []
        ) + [h / ".octos" for h in agent_homes]
        for cand in octos_candidates:
            if cand.is_dir():
                env.setdefault("SOLID_OCTOS_HOME", str(cand))
                break
        agy_candidates = (
            [Path(os.environ["ANTIGRAVITY_HOME"]).expanduser()] if os.environ.get("ANTIGRAVITY_HOME") else []
        ) + [h / ".gemini/antigravity-cli" for h in agent_homes]
        for cand in agy_candidates:
            if cand.is_dir():
                env.setdefault("SOLID_AGY_HOME", str(cand))
                break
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
        elif strict:
            raise RuntimeError("--strict requires an installed CalculiX executable")
        else:
            info("SKIP CalculiX cross-check. Set SOLID_CCX to enable it.")
    if args.headless or args.capture or args.test or args.check:
        env.update(MAKEPAD_HIDE_WINDOWS="1", MAKEPAD_NO_FOCUS="1")
    if args.metal:
        env["MAKEPAD_HAL_BACKEND"] = "metal"
    if args.robot:
        if not (args.robot / "adora_nano.urdf").is_file():
            raise RuntimeError("Expected a directory containing adora_nano.urdf and its meshes")
        if strict:
            for name in ("left_finger_a.stl", "base_body.stl"):
                if not (args.robot / "meshes/visual" / name).is_file():
                    raise RuntimeError(f"--strict requires robot visual {name}")
        shutil.copytree(args.robot, workspace / "refs/adora-nano/adora_nano")
    elif args.test in ("all", "integration", "engine", "studio") or args.walkthrough:
        info("SKIP Adora robot coverage. Supply --robot to include it.")
    if args.test in ("all", "engine"):
        copy_reference_files(args, workspace)
    if args.capture or (args.headless and not args.workspace and not getattr(args, "cli", False)):
        env["SOLID_PRIVATE_PROJECTS_ONLY"] = "1"
        isolate_projects(args.studio, workspace)
    if not args.no_step:
        try:
            env["SOLID_OCCT_CLI"], env["SOLID_OCCT_RUNTIME_ID"] = step_helper(ROOT, folder, cache, args.offline, args.occt_libs, env)
            env.pop("SOLID_OCCT_DRAW", None)
            draw, key = draw_helper(ROOT, folder, cache, args.occt_libs, env)
            if draw:
                env.update(SOLID_OCCT_DRAW=draw)
                env["SOLID_OCCT_RUNTIME_ID"] += key
            elif strict:
                raise RuntimeError("--strict requires OCCT DRAW for exact STEP checks")
            else:
                info("SKIP exact STEP validation and projections. Set SOLID_DRAW_EXE.")
        except (OSError, RuntimeError, subprocess.SubprocessError) as e:
            if strict or args.test or args.check or any(a.lower().endswith((".step", ".stp")) for a in args.studio):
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
        lines = []
        with subprocess.Popen([relax, *command], cwd=directory, env=env,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              text=True, errors="replace") as proc:
            for line in proc.stdout:
                lines.append(line.rstrip())
                if not line.startswith("error: no test matched "):
                    sys.stdout.write(line)
                    sys.stdout.flush()
        if filtered_empty(proc.returncode, lines):
            return False
        if proc.returncode:
            raise subprocess.CalledProcessError(proc.returncode, proc.args)
        return True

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
                subprocess.run([sys.executable, "-B", "-m", "unittest", "-v", "test_reference", "test_launcher"],
                               cwd=core / "native/openfoam_crosswlf_tait", check=True,
                               env=dict(env, PYTHONPATH=str(folder / "inputs/tools")))
                matched += 1
            except subprocess.CalledProcessError:
                failed.append("OpenFOAM field I/O or launcher tests")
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
            if actions == "-":
                env["SOLID_CAPTURE_ACTIONS"] = "-"
            elif actions:
                env["SOLID_CAPTURE_ACTIONS"] = str(actions.expanduser().resolve(strict=True))
            jit(driver, "run", "--unattended", "solid-capture", "--", *map(str, studio))
            lines = (folder / "logs/studio.log").read_text(errors="replace").splitlines()
            events = [row.split()[1:] for row in lines if row.startswith("[studio-control] ")]
            interactions.append({"script": "interactive" if actions == "-" else (actions.stem if actions else "startup"), "events": events})
            (output / "interactions.json").write_text(json.dumps(interactions,indent=2)+"\n")
            if actions and actions != "-":
                from verify_controls import check_events
                check_events(actions, events)

        if args.walkthrough:
            # The verifiers run in the parent interpreter. A strict child
            # environment alone would leave their visual checks optional.
            if args.strict:
                os.environ["SOLID_STRICT"] = "1"
            from walkthrough import walkthrough
            walkthrough(capture, harness, Path(env["SOLIDWORKS_HOME"]), output, args.filter, env, assets=ROOT)
        else:
            actions = None
            if args.actions:
                if str(args.actions) == "-":
                    actions = "-"
                else:
                    actions = folder / "custom" / args.actions.name
                    actions.parent.mkdir()
                    shutil.copyfile(args.actions.expanduser().resolve(strict=True), actions)
                    info(f"Custom actions SHA-256 {sha256(actions)}")
            capture(args.studio, actions)
    elif args.mcp or args.cli:
        if args.cli:
            env["SOLID_CLI_CWD"] = str(Path.cwd())
        binary = "solid-mcp" if args.mcp else "solid-gen"
        jit(core, "run", "--unattended", "solid-cli", "--bin", binary, "--", *args.studio)
    else:
        remote = ["--remote"] if args.headless and "--remote" not in args.studio else []
        jit(app, "run", "--unattended", "solid-studio", "--", *remote, *args.studio)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="typecheck Studio and engine")
    mode.add_argument("--test", choices=["studio", "engine", "geometry", "fab", "integration", "all"])
    mode.add_argument("--cli", action="store_true", help="run solid-gen from the current sources")
    mode.add_argument("--mcp", action="store_true", help="start only the matching stdio server")
    mode.add_argument("--capture", type=Path, metavar="DIRECTORY", help="drive the running desktop and save screenshots")
    mode.add_argument("--walkthrough", type=Path, metavar="DIRECTORY",
                      help="exercise the running app on synthetic inputs and verify the saved documents and job")
    parser.add_argument("--strict", action="store_true", help="require all validation helpers and relevant reference fixtures")
    parser.add_argument("--metal", action="store_true", help="use the native Metal backend, keeping headless windows hidden")
    parser.add_argument("--actions", type=Path, help="input script for --capture")
    parser.add_argument("--headless", action="store_true", help="hide windows and enable Makepad Remote")
    parser.add_argument("--workspace", type=Path, help="set an explicit persistent document workspace for Studio, solid-gen or MCP")
    parser.add_argument("--keep", action="store_true", help="retain this private JIT session after exit")
    parser.add_argument("--filter", help="limit tests or walkthrough scenarios to names matching this substring")
    parser.add_argument("--reference-brief", type=Path, help="factory presentation and STEP inputs for engine tests")
    parser.add_argument("--so102", type=Path, help="enable the additional SO-102 bundle test with a complete --reference-brief")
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
    if (args.reference_brief or args.so102) and args.test not in ("all", "engine"):
        parser.error("--reference-brief and --so102 require --test engine or --test all")
    if args.so102 and not (args.robot and args.reference_brief):
        parser.error("--so102 requires --robot and --reference-brief")
    if args.filter and not (args.test or args.walkthrough):
        parser.error("--filter requires --test or --walkthrough")
    if args.filter is not None and not args.filter.strip():
        parser.error("Supply a nonempty --filter value")
    if args.robot and not (args.test or args.capture or args.headless):
        parser.error("--robot requires a private workspace")
    if args.studio and args.studio[0] == "--":
        args.studio.pop(0)
    if not (args.mcp or args.cli):
        args.studio = normalize_load(args.studio)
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
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as failure:
        info(f"JIT stopped. {failure}")
        sys.exit(1)
