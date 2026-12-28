#!/usr/bin/env python3
"""Open the quotation dialog on every part of four assemblies and the six downloaded designs."""

import argparse
from hashlib import sha256
from io import BytesIO
import zipfile
from pathlib import Path
import tempfile

import mcp_audit
import mcp_results
import member_studies
import regression_audit as desktop
from review_evidence import digest, fingerprint, read, require, sample_archive, tested_sources


FIELDS = {"lbl_quote_basis", "lbl_quote_title", "lbl_quote_size", "quote_quantity",
          "quote_copy", "lbl_quote_note", "quote_next", "quote_prev"}
FIELDS.update("q_"+route+"_"+column for route in ("fdm","mold","cnc","sla","sls")
              for column in ("proc","unit","lot","tool","delta","state"))
START = dict(robot="base_link", electronics="part_001", mixed="part_001", mechanical="bearing_part_01")


def sequence(scene, count):
    commands = ["until engine", "~540", "!btn_quote"]
    for index in range(count):
        if index:
            commands.append("!quote_next")
        commands.extend(["~350", f"@{scene}-{index+1:02}"])
    return commands + ["!quote_close", "~360"]


def input_hash(path):
    return desktop.tree(path) if path.is_dir() else digest(path)


def capture(scene, source, count, first, expected, units, dest):
    require(source.exists() and source.resolve() == source, "Unexpected test source")
    before = input_hash(source)
    args = ["--load", str(source), "--stage", "allocate", "--batch", "200", "--part", first]
    if units:
        args.extend(["--stl-unit", units])
    steps = sequence(scene, count)
    print("Opening", source.name, count, "parts", flush=True)
    with tempfile.TemporaryDirectory(prefix="solid-quote-") as tmp:
        workspace, frames, transcript = desktop.capture(Path(tmp).resolve(), args, steps)
        graphs = [read(p) for p in workspace.glob("out/v2_cache/engine/*/*/assembly_graph.json")]
        require(len(graphs) == 1 and graphs[0]["loaded_source_sha256"] == expected
                and len(graphs[0]["parts"]) == count and before == input_hash(source),
                "Different source, import or part count for "+scene)
        graph = graphs[0]
        member_studies.check_vertices(workspace, graph)
        events, = read(frames/"interactions.json")
        require([key for kind,key in events["events"] if kind=="click"] ==
                [s[1:] for s in steps if s.startswith("!")], "Wrong click sequence for "+scene)
        controls = desktop.capture_screens(frames, steps, dest, FIELDS)
        for key,screen in controls.items():
            nodes = read(frames/(key+".ui.json"))
            require(screen["controls"].keys() == FIELDS and not any(n.get("unclipped") for n in nodes),
                    "Missing or clipped quotation field at "+key)
        result = {
            "snapshot":fingerprint(tested_sources([transcript])),
            "source_sha256":expected,
            "meshes":member_studies.signature(graph),
            "events":events["events"],
            "steps":steps,
            "screens":controls,
        }
        print("Read", scene, len(controls), "desktop tables", flush=True)
    return result


def run(walk, mcp, dest, archive=None):
    original = mcp_audit.session(walk)
    dest.mkdir()
    launches = {}
    data = read(mcp)
    _, designs = mcp_results.check_trials(data)
    package = sample_archive(mcp_results.trial_files(data))
    if archive:
        require(not archive.is_symlink() and archive.is_file() and archive.stat().st_size == len(package),
                "Unexpected sample archive")
        external = archive.read_bytes()
        require(external == package, "The supplied sample ZIP differs from the recorded models")
        package = external
    trials = [r["result"]["assembly"] for r in data["exchanges"][data["trials_begin"]:data["studies_begin"]]
              if r["tool"] == "cad_load_assembly"]
    require(len(trials) == len(designs) == 8, "Incomplete sample cases")
    with tempfile.TemporaryDirectory(prefix="solid-samples-") as tmp:
        root = Path(tmp).resolve() / "Solid-Studio-Samples"
        # Only names and bytes produced by the checked model list are unpacked.
        with zipfile.ZipFile(BytesIO(package)) as z:
            z.extractall(root.parent)
        baseline = desktop.tree(root)
        for pos, (design,graph) in enumerate(zip(designs,trials),1):
            scene = "sample"+str(pos)
            unit = ("cm" if pos == 7 else "mm") if design["source_format"].startswith("stl") else None
            parts = graph["parts"]
            launches[scene] = capture(scene, root / design["file"], len(parts), parts[0]["part_id"],
                                      graph["loaded_source_sha256"], unit, dest)
            launches[scene]["stl_unit"] = unit
            require(launches[scene]["meshes"] == member_studies.signature(graph),
                    "Desktop and stdio assembly meshes differ for "+scene)
        require(baseline == desktop.tree(root), "A sample changed while quoting")
    for scene, _, name, kind, count, expected in member_studies.ASSEMBLIES:
        source = original / ("refs/adora-nano/adora_nano" if scene == "robot" else "qa") / name
        if scene == "robot":
            mcp_audit.ordinary_tree(source.parent/"meshes")
        launches[scene] = capture(scene, source, count, START[scene], expected,
                                  "mm" if kind == "stl" else None, dest)
    desktop.record(dest/"quotations.json", {
        "audit_sha256": digest(Path(__file__)),
        "capture_sha256":digest(Path(desktop.__file__)),
        "studies_sha256":digest(Path(member_studies.__file__)),
        "launches":launches,
        "samples_sha256":sha256(package).hexdigest(),
    })


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("walk_log", type=Path)
    parser.add_argument("mcp", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--archive", type=Path, help="Require an existing sample download to match byte for byte")
    args = parser.parse_args()
    run(args.walk_log, args.mcp, args.output, args.archive)
