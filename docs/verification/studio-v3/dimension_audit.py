"""Repeat the two original scale and cache experiments in private Studio workspaces."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import struct
import zipfile
import runpy
import shlex
import shutil
import subprocess
import tempfile

from startup_audit import BASE, load, require, prepare_driver

BARS = (140, 141, 200, 250, 251)
CASES = {f"F{i+1:02}": (f"bar{length}.stl", (length, 16, 4)) for i, length in enumerate(BARS)}
CASES.update(F06=("rev1/part.stl", (30, 20, 2)), F07=("rev2/part.stl", (18, 44, 18)),
             F08=("ui200.stl", (200, 16, 4)), G01=("rev2/part.stl", (18, 44, 18)),
             G02=("ui200.stl", (200, 16, 4)))

# The old auto-routes may now recommend a different process. Always repeat
# the physical size controls with an explicit FDM preview and confirmation.
REPLAYS = dict(CASES)
for k in ("F01", "F02", "F03", "F04", "F05", "F06", "F07", "G01"):
    CASES[("P" if k[0] == "F" else "Q") + k[1:]] = REPLAYS[k]


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def setup(home, original):
    for child in ("projects", "out", "refs"):
        (home / child).mkdir(parents=True)
    fixture = runpy.run_path(str(BASE / "fixtures.py"))
    dest = home / "qa"
    fixture["generate"](dest)
    for length in BARS:
        fixture["write_mesh"](dest / f"bar{length}.stl", fixture["box"](0, 0, 0, length, 16, 4))
    shutil.copyfile(dest / "bar200.stl", dest / "ui200.stl")
    for name, _ in CASES.values():
        require(digest(dest / name) == original["inputs"][name]["sha256"], "Input differs from review " + name)


def actions(code):
    if code[0] in "PQ":
        return ["until engine", "until fdm", "~620", "@" + code + "a", "!btn_review_cta", "~1000",
                "!stage_btn_ship", "~2200",
                "!btn_ship_export", "until issued", "~650", "@" + code + "b"]
    if code not in ("F08", "G02"):
        return ["until engine", "until issued", "~580", "@" + code]
    commands = ["~730", "!hub_cad_input", "type %APP%/qa/ui200.stl"]
    if code == "F08":
        commands += ["!btn_hub_load", "until engine", "~550", "@F08"]
    else:
        commands += ["!btn_hub_new_proj", "until engine", "until saved", "~540", "@G02",
                     "!stage_btn_adapt", "~460", "!btn_proc_fdm", "until fdm", "~610", "@G03",
                     "!btn_review_cta", "~880", "@G04"]
    commands += ["!stage_btn_ship", "~2900", "@F09" if code == "F08" else "@G05"]
    # G04 explicitly commits the only component. In G05 the obsolete
    # commit-all step is hidden, so go directly to the active export button.
    if code == "F08":
        commands += ["!btn_ship_commit_all", "~750"]
    commands += ["!btn_ship_export", "until issued", "~750"]
    return commands + (["@F10"] if code == "F08" else ["@G06", "!btn_ship_view_bom", "~430", "@G07"])


def measure(path):
    """Read the actual extrusion endpoints, independent of the planner and its bounds."""
    lines = path.read_text().splitlines()
    require(lines[1].startswith("; Solid Studio ") and "Makepad Fab" in lines[1], "Unknown program")
    xyz = [0., 0., 0.]
    extrusion = 0.
    lo, hi = [float("inf")] * 3, [float("-inf")] * 3
    relative = relative_e = False
    layer = count = 0
    feature = ""
    heights = set()
    for line in lines:
        if line.startswith("; CHANGE_LAYER"):
            layer += 1
        if line.startswith("; FEATURE:"):
            feature = line.split(":", 1)[1].strip()
        words = line.split(";", 1)[0].split()
        if not words:
            continue
        op = words[0]
        if op in ("G90", "G91"):
            relative = op == "G91"
        if op in ("M82", "M83"):
            relative_e = op == "M83"
        if op not in ("G0", "G1", "G2", "G3", "G92"):
            continue
        fields = {w[0]: float(w[1:]) for w in words[1:] if w[0] in "XYZE"}
        for i, axis in enumerate("XYZ"):
            if axis in fields:
                xyz[i] = fields[axis] + (xyz[i] if relative and op != "G92" else 0.)
        if "E" not in fields:
            continue
        if op == "G92":
            extrusion = fields["E"]
            continue
        de = fields["E"] - (0. if relative_e else extrusion)
        extrusion += de
        if de > 0 and layer and feature not in ("Skirt", "Custom") and ("X" in fields or "Y" in fields):
            for i, position in enumerate(xyz):
                lo[i] = min(lo[i], position)
                hi[i] = max(hi[i], position)
            count += 1
            heights.add(round(xyz[2], 4))
    require(count and layer == len(heights) and heights == {round((i+1)*0.2, 4) for i in range(layer)},
            "Deposited layers disagree with 0.2 mm pitch")
    return {"sha256": digest(path), "layers": layer, "positive_xy_moves": count,
            "span_xy_mm": [round(hi[i]-lo[i], 4) for i in (0, 1)], "z_mm": [min(heights), max(heights)]}


def manifests(home):
    return set((home / "out/deliverables").glob("*/*/files/manifest.json")) | \
        set((home / "projects").glob("*/04_ship/*/files/manifest.json"))


def public_jobs(home):
    for base in (home / "out/deliverables", home / "projects"):
        for p in base.glob(("*/*/" if base.name == "deliverables" else "*/04_ship/*/") + "files/02_fdm/*.gcode"):
            if not p.parents[2].name.startswith("."):
                yield p


def observe(home, result, seen):
    # Match the old review's sampling interval. Ignore private staging
    # directories. Hash each changed public program before reading it again.
    for path in public_jobs(home):
        try:
            st = path.stat()
            signature = st.st_ino, st.st_size, st.st_mtime_ns
            if seen.get(path) != signature:
                raw = path.read_bytes()
                if len(raw) == st.st_size:
                    seen[path] = signature
                    result.append((path, sha256(raw).hexdigest()))
        except FileNotFoundError:
            continue


def check_job(receipt, home, manifest, output, code):
    member, = receipt["part_processes"]
    root = manifest.parent
    program, = root.glob("02_fdm/*.gcode")
    data = measure(program)
    archive = program.with_suffix(".gcode.3mf")
    with zipfile.ZipFile(archive) as plate:
        require(plate.read("Metadata/plate_1.gcode") == program.read_bytes(), code + " changed plate")
    sbd = program.with_suffix(".sbd")
    beads = sbd.read_bytes()
    require(beads == program.with_suffix(".beads").read_bytes(), code + " changed beads")
    magic, version, layers, moves, pitch = struct.unpack_from("<4sIIIf", beads)
    preview = {"layers": layers, "moves": moves, "sha256": digest(sbd)}
    require(magic == b"SBD1" and version == 1 and len(beads) == 48 + moves*40
            and layers == data["layers"] and abs(pitch-0.2) < 1e-6
            and receipt["inputs"]["settings"]["fdm_previews"][member] == preview, code + " invalid SBD")
    # Independently measure the outer walls of every extruded layer.
    walls = {}
    for row in struct.iter_unpack("<8fHHBBH", memoryview(beads)[48:]):
        if row[10] == row[11] == 0:
            walls.setdefault(row[8], []).extend([row[:3], row[3:6]])
    require(set(walls) == set(range(layers)), code + " missing walls")
    for index, points in walls.items():
        x, y, z = zip(*points)
        require(abs(min(z)-0.2*(index+1)) < 1e-4 and abs(max(z)-min(z)) < 1e-4
                and all(abs(max(axis)-min(axis)-width) < 0.001 for axis, width in zip((x,y), data["span_xy_mm"])),
                f"{code} layer {index+1} changed outline")
    if code[0] in "PQ" or code == "G02":
        require(any(p.read_bytes() == beads for p in (home / "out/v2_cache/beads").glob("*/*.beads")),
                code + " lost preview")
    require(output and all(p == program and h == data["sha256"] for p, h in output), code + " conflicting writes")
    return dict(data, preview=preview, program_revisions=len(output), walls_checked=layers, plate_sha256=digest(archive))


def launch(folder, target, relax, env, driver, home, code, original):
    name, expected = CASES[code]
    if code in REPLAYS:
        command = next(row["action"] for row in original["actions"] if row["action"].startswith("start " + code + " "))
    else:
        command = f"start {code} --load %APP%/qa/{name} --stl-unit mm --stage adapt --process fdm"
    app = [s.replace("%APP%", str(home)) for s in shlex.split(command)[2:]]
    replay = home / "actions.txt"
    before = manifests(home)
    script = actions(code)
    replay.write_text("\n".join(script) + "\n")
    isolated = dict(env, SOLIDWORKS_HOME=str(home), SOLID_WORKSPACE=str(home),
                    SOLID_PROJECTS_ROOT=str(home / "projects"), SOLID_CAPTURE_ROOT=str(folder),
                    SOLID_CAPTURE_DIR=str(target), SOLID_CAPTURE_ACTIONS=str(replay),
                    SOLID_NO_NATIVE_DIALOGS="1")
    print("Starting", code, name, flush=True)
    output, seen = [], {}
    observe(home, [], seen)
    with subprocess.Popen([relax, "run", "--unattended", "solid-capture", "--", *app],
                          cwd=driver, env=isolated) as process:
        while process.poll() is None:
            observe(home, output, seen)
            try:
                process.wait(timeout=0.01)
            except subprocess.TimeoutExpired:
                pass
    observe(home, output, seen)
    shutil.copyfile(folder / "logs/studio.log", target / (code + ".log"))
    require(process.returncode == 0, "Capture failed for " + code)
    changed = manifests(home) - before
    require(len(changed) == 1, f"{code} expected one new manifest, got {changed}")
    manifest = changed.pop()
    receipt = load(manifest)
    record = {key: receipt[key] for key in ("status", "part_processes", "source_sha256", "release_gates_passed")}
    record.update(source=name, dimensions_mm=list(expected), command=command, actions=script,
                  screens={s[1:]+".png": digest(target / (s[1:]+".png")) for s in script if s.startswith("@")},
                  failed=[g["id"] for g in receipt["release_gates"] if not g["passed"]],
                  manifest_sha256=digest(manifest))
    require(digest(home / "qa" / name) == receipt["source_sha256"], code + " wrong input")
    verified = record["status"] == "validated"
    archives = list(manifest.parent.parent.glob("*.zip"))
    require(len(archives) == int(verified) and verified == (record["release_gates_passed"] == 8),
            code + " inconsistent release")
    for entry in receipt["files"]:
        item = manifest.parent / entry["relative_path"]
        require(item.stat().st_size == entry["size_bytes"] and digest(item) == entry["sha256"],
                code + " changed file " + item.name)
    if archives:
        with zipfile.ZipFile(archives[0]) as archive:
            for entry in receipt["files"]:
                value = archive.read(entry["relative_path"])
                require(sha256(value).hexdigest() == entry["sha256"], code + " changed ZIP file")
    if list(record["part_processes"].values()) == ["fdm"]:
        record["job"] = check_job(receipt, home, manifest, output, code)
    else:
        require(not output and code in REPLAYS, code + " unexpected route")
    print(code, record["part_processes"], record["status"], record.get("job", {}).get("span_xy_mm"), flush=True)
    return record


def verify(records, full=True):
    if full:
        require(records.keys() == CASES.keys(), "Missing dimension replays")
    original = load(BASE / "dimensions.json")
    for code, row in records.items():
        name, expected = CASES[code]
        group = original["F" if code[0] in "FP" else "G"]
        require(row["source"] == name and tuple(row["dimensions_mm"]) == expected and
                row["source_sha256"] == group["inputs"][name]["sha256"], code + " wrong source")
        if code in REPLAYS:
            require(row["command"] in [a["action"] for a in group["actions"]], code + " changed launch")
        require(row["actions"] == actions(code)
                and set(row["screens"]) == {s[1:]+".png" for s in actions(code) if s.startswith("@")},
                code + " incomplete screens")
        require(row["release_gates_passed"] == 8 - len(row["failed"]) and
                row["status"] == ("draft" if row["failed"] else "validated"), code + " inconsistent status")
        route, = row["part_processes"].values()
        if route != "fdm":
            require(code in ("F01","F02","F03","F04","F05","F08") and "job" not in row, code + " unexpected route")
            continue
        job = row["job"]
        require(job["layers"] == job["walls_checked"] == job["preview"]["layers"] == expected[2]*5
                and job["span_xy_mm"] == [round(x-0.42, 2) for x in expected[:2]]
                and job["z_mm"] == [0.2, expected[2]] and job["positive_xy_moves"] > 0
                and job["program_revisions"] == 1, code + " changed toolpath")
    for a,b in (("F07","G01"), ("P07","Q01")):
        if a in records and b in records:
            # The 3MF envelope carries a date. Compare the actual programs and previews.
            require(all(records[a]["job"][k] == records[b]["job"][k] for k in ("sha256", "preview")),
                    a + " depends on the prior part")
    for a,b in (("F06","F07"), ("P06","P07")):
        if a in records and b in records:
            require(records[a]["job"]["sha256"] != records[b]["job"]["sha256"], a + " reused a program")
    if "G02" in records and "P03" in records:
        for k in ("span_xy_mm", "z_mm", "layers", "preview"):
            require(records["G02"]["job"][k] == records["P03"]["job"][k], "Changed 200 mm Hub preview")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--only", nargs="+", choices=list(CASES), default=[])
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    target = args.out.resolve()
    target.mkdir(parents=True, exist_ok=False)
    folder = Path(tempfile.mkdtemp(prefix="solid-dimensions-")).resolve()
    print("Dimensions overlay", folder, flush=True)
    try:
        (target / "audit.sha256").write_text(digest(Path(__file__)))
        _, relax, env, driver = prepare_driver(folder, target)
        original = load(BASE / "dimensions.json")
        results = {}
        for key in ("F", "G", "P", "Q"):
            previous = {"P":"F", "Q":"G"}.get(key, key)
            home = folder / "workspace" / key
            setup(home, original[previous])
            for code in CASES:
                if code.startswith(key) and (not args.only or code in args.only):
                    results[code] = launch(folder, target, relax, env, driver, home, code, original[previous])
                    (target / "dimensions.json").write_text(json.dumps(results, indent=2) + "\n")
        verify(results, full=not args.only)
        print(f"Verified {len(results)} launches and {sum(len(r['screens']) for r in results.values())} screens")
    finally:
        if not args.keep:
            shutil.rmtree(folder)


if __name__ == "__main__":
    main()
