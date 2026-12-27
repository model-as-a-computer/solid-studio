#!/usr/bin/env python3
"""Follow both FDM members of a released assembly into the isolated virtual queue."""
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


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    media = output / "dispatch"
    media.mkdir()
    proof = producers(HERE)
    with tempfile.TemporaryDirectory(prefix="solid-dispatch-") as tmp:
        root = Path(tmp).resolve()
        model = root / "pair.urdf"
        shutil.copyfile(HERE / "dispatch.urdf", model)
        steps = (HERE / "dispatch.txt").read_text().splitlines()
        workspace, frames, transcript = capture(root, ["--load", str(model), *ARGUMENTS], steps)
        require(digest(model) == proof["dispatch.urdf"], "Source assembly changed during dispatch")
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
        data = dict(run_hashes([transcript], __file__), producers=proof, arguments=ARGUMENTS, package=report,
                    queue=queue, archive_sha256=digest(archive), events=interactions["events"],
                    screens=capture_screens(frames, steps, media, WIDGETS))
    require(proof == producers(HERE), "Capture scripts changed during dispatch")
    check(data, media, HERE)
    record(output / "dispatch.json", data)
    print("Verified one CNC refusal and both selected G-code files in a single virtual queue")
    for item in queue:
        print(item["file_path"], item["layer_count"], "layers", item["file_sha256"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    run(parser.parse_args().output.resolve())

