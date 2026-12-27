#!/usr/bin/env python3
"""Test one and two printable members using separate, isolated virtual queues."""
import argparse
from pathlib import Path
import shutil
import tempfile
import zipfile

from regression_audit import HERE, capture, capture_screens, package, record
from review_evidence import digest, read, require, run_hashes
from dispatch_results import check, producers

WIDGETS = {
    "part_btn_0", "part_btn_1", "part_btn_2", "lbl_adapt_part_name", "lbl_review_summary",
    "lbl_ship_hdr", "lbl_ship_sub", "lbl_ship_yield_cost", "lbl_canvas_crumb",
    "btn_ship_dispatch_print", "lbl_print_status", "lbl_print_detail", "btn_virtual_run",
}
ARGUMENTS = ["--batch", "50", "--load-kg", "0.05", "--part", "Spacer", "--stage", "adapt", "--process", "cnc"]


def capture_package(output, scenario):
    media = output / scenario
    media.mkdir()
    proof = producers(HERE)
    with tempfile.TemporaryDirectory(prefix="solid-dispatch-") as tmp:
        root = Path(tmp).resolve()
        model = root / ("one clip.urdf" if scenario == "dispatch-one" else "pair.urdf")
        source = HERE / (scenario + ".urdf")
        shutil.copyfile(source, model)
        steps = (HERE / (scenario + ".txt")).read_text().splitlines()
        load = [f"--load={model}"] if scenario == "dispatch-one" else ["--load", str(model)]
        print("Starting", scenario, flush=True)
        workspace, frames, transcript = capture(root, [*load, *ARGUMENTS], steps)
        require(digest(model) == proof[source.name], "Source assembly changed during dispatch")
        manifest, = workspace.rglob("files/manifest.json")
        archive, = manifest.parent.parent.glob("studio-*.zip")
        report = package(manifest)
        jobs, = workspace.rglob("jobs.json")
        queue = read(jobs)
        with zipfile.ZipFile(archive) as released:
            for row in queue:
                job = Path(row["file_path"])
                path = job.relative_to(manifest.parent).as_posix()
                data = job.read_bytes()
                require(not job.is_symlink() and data == released.read(path)
                        and digest(job) == row["file_sha256"] and len(data) == row["file_size_bytes"],
                        f"Queue does not match the verified ZIP for {path}")
                row["file_path"] = path
        shutil.copyfile(manifest, media / "manifest.json")
        interactions, = read(frames / "interactions.json")
        data = dict(run_hashes([transcript], __file__), producers=proof,
                    scenario=scenario, arguments=ARGUMENTS, package=report,
                    queue=queue, archive_sha256=digest(archive), events=interactions["events"],
                    screens=capture_screens(frames, steps, media, WIDGETS))
    require(proof == producers(HERE), "Capture scripts changed during dispatch")
    check(data, media, HERE)
    record(output / (scenario + ".json"), data)
    print("Verified one CNC refusal and", len(queue), "selected G-code files", flush=True)
    for item in queue:
        print(item["file_path"], item["layer_count"], "layers", item["file_sha256"])

    return data


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    runs = [capture_package(output, scenario) for scenario in ("dispatch", "dispatch-one")]
    require(runs[0]["queue"][0]["file_sha256"] == runs[1]["queue"][0]["file_sha256"],
            "Shared clip changed between assemblies")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    run(parser.parse_args().output.resolve())
