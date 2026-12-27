"""Compare serial and default planning in fresh, real Studio JIT windows.

Time log observations from the emitted click through Studio's acceptance of
the path. The initial model load and engine handshake finish before the click.
Never use the launcher's persistent workspace or an existing preview cache.
"""

import argparse
import contextlib
import errno
import runpy
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shutil
from statistics import median
import struct
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools"))
from review_evidence import digest, require, run_hashes

DRIVER = Path(__file__).with_name("startup_audit.py")

ACTIONS = """until engine
until failure fdm
~420
!btn_fdm_alternative
until fdm
until presets
~500
!btn_fdm_fb
until fdm
~350
!btn_fdm_fc
until fdm
~350
!btn_fdm_fa
until fdm
~420
@recalled
"""
PROFILES = {0.20: ("F-A", 120, 84577), 0.28: ("F-B", 86, 45380), 0.16: ("F-C", 221, 107862)}


def read_paths(work, *, walkthrough=False):
    cache = work / "out/v2_cache"
    for part in ("left_wrist_pitch", "left_wrist_roll"):
        require(not list(cache.glob(f"*/*/{part}.beads")), f"Unexpected toolpath for {part}")
    results = {}
    seen = set()
    for path in cache.glob("*/*/left_finger_a.beads"):
        raw = path.read_bytes()
        magic, version, layers, moves, height = struct.unpack_from("<4sIIIf", raw)
        pitch = round(height, 2)
        require(pitch in PROFILES, f"Unknown preview pitch {pitch}")
        key, n, m = PROFILES[pitch]
        require((magic, version, layers, moves) == (b"SBD1", 1, n, m)
                and len(raw) == 48 + 40 * m, f"Unexpected preview data for {key}")
        # Only the full walkthrough also asks for a separate preview on
        # the main plate. Its copy must match the comparison byte for byte.
        source = (path.parents[1].name, key)
        row = {"layers": n, "moves": m, "pitch_mm": pitch, "sha256": sha256(raw).hexdigest()}
        require(source not in seen and (key not in results or (walkthrough and results[key] == row)),
                f"Duplicate or inconsistent {key} stream")
        seen.add(source)
        results[key] = row
    expected = {("beads", "F-A"), ("presets", "F-B"), ("presets", "F-C")}
    if walkthrough:
        expected.update({("presets", "F-A"), ("beads", "F-B")})
    require(seen == expected, f"Preview stream set changed {sorted(seen)}")
    return results


def measure(folder, robot, mode):
    script = folder / "profile.txt"
    script.write_text(ACTIONS)
    output = folder / "frames"
    # Use the same frozen input tree and isolated launch environment as the
    # startup matrix, including its actual Makepad Remote capture driver.
    output.mkdir()
    log = folder / "launcher.log"
    prepare = runpy.run_path(str(DRIVER))["prepare_driver"]
    with log.open("w") as stream, contextlib.redirect_stderr(stream), contextlib.redirect_stdout(stream):
        _, relax, env, driver = prepare(folder, output)
    require(Path(env["SOLIDWORKS_HOME"]) == folder / "workspace", "Expected an isolated workspace")
    local = folder / "workspace/refs/adora-nano/adora_nano"
    shutil.copytree(robot.parent, local)
    robot = local / robot.name
    require(digest(driver / "src/main.rs") == digest(folder / "inputs/tools/headless.rs"),
            "The capture driver changed")
    env.update(SOLID_NO_NATIVE_DIALOGS="1", SOLID_CAPTURE_ROOT=str(folder),
               SOLID_CAPTURE_DIR=str(output), SOLID_CAPTURE_ACTIONS=str(script))
    env.pop("RAYON_NUM_THREADS", None)
    if mode == "serial":
        env["RAYON_NUM_THREADS"] = "1"
    cmd = [relax, "run", "--unattended", "solid-capture", "--", "--load", str(robot),
           "--stage", "adapt", "--process", "fdm", "--part", "left_wrist_pitch", "--batch", "5000"]
    markers = []
    partial = ""
    session = folder / "logs/studio.log"
    require(not session.exists(), "Timing needs a new Studio session")
    with log.open("a") as stream, subprocess.Popen(cmd, cwd=driver, env=env, stdout=stream, stderr=stream) as proc:
        while not session.is_file() and proc.poll() is None:
            time.sleep(0.01)
        if session.is_file():
            # The capture driver creates this log immediately before spawning
            # Studio. Observe it and the markers with the same monotonic clock.
            opened = time.monotonic()
            with session.open(encoding="utf-8", errors="replace") as handle:
                while True:
                    stopped = proc.poll() is not None
                    chunk = partial + handle.read()
                    *lines, partial = chunk.split("\n")
                    for line in lines:
                        if line.startswith(("[studio-control] click ", "[studio-ready] ", "[studio-failed] ")):
                            markers.append((time.monotonic(), line))
                    if stopped:
                        break
                    time.sleep(0.01)
    if proc.returncode or not session.is_file():
        raise ValueError(log.read_text()[-1700:])
    root = session.parents[1]
    require(root == Path(re.search(r"^Workspace (.*)$", log.read_text(), re.M)[1]).parent, "Unexpected session")
    require((output / "recalled.png").is_file(), "No real final desktop capture")
    first = re.findall(r"^\[studio-first-frame\] ([0-9.]+) s$", log.read_text(), re.M)
    require(len(first) == 1 and float(first[0]) > 0, "Missing desktop first frame")
    hashes = run_hashes([log], __file__)
    hashes["driver_sha256"] = digest(DRIVER)
    start = next(i for i, (_, text) in enumerate(markers) if text == "[studio-control] click btn_fdm_alternative")
    before = markers[:start]
    refusal = [t for t, m in before if m.startswith("[studio-failed] fdm left_wrist_pitch")]
    engine = [t for t, m in before if m == "[studio-ready] engine"]
    require(refusal and engine and not any(m == "[studio-ready] fdm" for _, m in before),
            "Missing initial wrist refusal or engine handshake, or unexpected ready path")
    events = [(t, v) for t, v in markers[start:] if v != "[studio-ready] engine"]
    expected = ["[studio-control] click btn_fdm_alternative", "[studio-ready] fdm", "[studio-ready] presets"]
    for key in ("fb", "fc", "fa"):
        expected += ["[studio-control] click btn_fdm_" + key, "[studio-ready] fdm"]
    require([v for _,v in events] == expected, f"Unexpected Studio markers {events}")
    def ms(t):
        return round((t - opened) * 1000)
    # Store only the time and fixed control markers. Preserve repeated
    # cached-ready events so the offline check can recompute each interval.
    trace = [[ms(t), v] for t, v in events]
    def latency(i, j):
        return (trace[j][0] - trace[i][0]) / 1000
    times = {"mode": mode, "first_frame_s": float(first[0]),
             "wrist_refusal_s": ms(refusal[0]) / 1000, "engine_ready_s": ms(engine[0]) / 1000,
             "events_ms": trace, "first_preview_s": latency(0, 1), "all_profiles_s": latency(0, 2),
             "cached_s": {key: latency(i, i+1) for key, i in zip(("F-B", "F-C", "F-A"), (3, 5, 7))}}
    require(times["first_preview_s"] > 0, "No observed slicing interval")
    return times, read_paths(root / "workspace"), hashes


@contextlib.contextmanager
def scratch(parent=None):
    # A detached JIT cache writer can finish just after the desktop exits.
    # Retry removal of only this measurement's private directory.
    root = Path(tempfile.mkdtemp(dir=parent)).resolve()
    try:
        yield root
    finally:
        for attempt in range(20):
            try:
                shutil.rmtree(root)
                break
            except FileNotFoundError:
                if not root.exists():
                    break
                if attempt == 19:
                    raise
            except OSError as error:
                if error.errno != errno.ENOTEMPTY or attempt == 19:
                    raise
            time.sleep(.25)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("robot", type=Path, help="original Adora Nano URDF directory")
    parser.add_argument("out", type=Path)
    parser.add_argument("--pairs", default=3, type=int)
    args = parser.parse_args()
    require(args.pairs > 0 and not args.out.exists(), "Use positive pairs and a new output file")
    samples, profiles = [], None
    hashes = None
    with scratch() as work:
        copy = Path(work).resolve() / "robot"
        shutil.copytree(args.robot, copy)
        robot = copy / "adora_nano.urdf"
        fingerprint = digest(robot)
        for index in range(args.pairs):
            order = ("default", "serial") if index % 2 == 0 else ("serial", "default")
            for mode in order:
                with scratch(work) as temp:
                    timing, result, snapshot = measure(temp, robot, mode)
                    require(hashes is None or hashes == snapshot, "Sources changed during timing")
                    hashes = snapshot
                require(profiles is None or result == profiles, "Thread budget changed the computed paths")
                profiles = result
                samples.append(timing)
                print(json.dumps(timing), flush=True)
    summary = {mode: {key: median(r[key] for r in samples if r["mode"] == mode)
                      for key in ("first_frame_s", "wrist_refusal_s", "engine_ready_s", "first_preview_s", "all_profiles_s")} for mode in order}
    report = {"urdf_sha256": fingerprint, "part": "left_finger_a", "batch": 5000,
              **hashes,
              "cpu_budget_override": os.getenv("MAKEPAD_CPU_CORES"), "profiles": profiles, "samples": samples,
              "median_s": summary, "poll_interval_s": 0.01,
              "observer": "From first observation of the new Studio log before process launch. "
                          "Event logs sampled every 10 ms. First frame timed separately by the capture driver.",
              "measurement": "JIT Studio click to FDM acknowledgement, excluding application and model startup"}
    with args.out.open("x") as output:
        json.dump(report, output, indent=2, allow_nan=False)
        output.write("\n")


if __name__ == "__main__":
    main()
