"""Check the queued members against the original names and the reviewed manifest."""
from hashlib import sha256
import json
import re


def digest(file):
    return sha256(file.read_bytes()).hexdigest()


def require(ok, description):
    if not ok:
        raise ValueError("Multi-part dispatch. " + description)


def producers(here):
    return {file: digest(here / file) for file in
            ("dispatch.urdf", "dispatch.txt", "dispatch-one.urdf", "dispatch-one.txt",
             "regression_audit.py", "dispatch_audit.py", "dispatch_results.py")}


def check(data, media, here):
    require(data["producers"] == producers(here) and data["producer_sha256"] == digest(here / "dispatch_audit.py"),
            "Different input or capture scripts")
    require(media.name in ("dispatch", "dispatch-one") and data["scenario"] == media.name,
            "Wrong dispatch scenario")
    one = media.name == "dispatch-one"
    steps = (here / (media.name + ".txt")).read_text().splitlines()
    require([["click", line[1:]] for line in steps if line.startswith("!")] == data["events"], "Unexpected UI events")
    frames = data["screens"]
    expected = [line[1:] for line in steps if line.startswith("@")]
    require(list(frames) == expected and len(set(expected)) == (7 if one else 9), "Missing step or duplicate screen")
    files = {name + ".png": row["sha256"] for name, row in frames.items()}
    package = data["package"]
    files["manifest.json"] = package["manifest_sha256"]
    require(not media.is_symlink() and {f.name for f in media.iterdir() if f.name != ".DS_Store"} == files.keys(),
            "Unexpected files")
    for name, target in files.items():
        file = media / name
        require(not file.is_symlink() and file.is_file() and target == digest(file), "Changed artifact " + name)
    raw = (media / "manifest.json").read_text()
    public = raw + json.dumps(data, ensure_ascii=False, allow_nan=False)
    require(not any(s in public for s in ("/Users/", "/private/", "/tmp/", "/home/", "solid-jit-")),
            "Machine-specific path in report")
    manifest = json.loads(raw)
    require(all(manifest[k] == v for k, v in package.items() if k in manifest), "Package summary changed")
    require(package["archives"] == 1 and re.fullmatch(r"[0-9a-f]{64}", data["archive_sha256"])
            and manifest["status"] == "validated" and manifest["all_validated"] and manifest["pending_parts"] == 0
            and manifest["total_files"] == package["inventory"]["files"] == len(manifest["files"]) == (15 if one else 19)
            and all(f["validated"] and f["size_bytes"] > 0 for f in manifest["files"]), "Incomplete package")
    parts = {"Spacer": "cnc", "Clip_Alpha": "fdm"}
    expected_links = {"Spacer": ["Spacer"], "..Clip.Alpha!": ["Clip_Alpha"]}
    if not one:
        parts["part_03"] = "fdm"
        expected_links["夹片"] = ["part_03"]
    settings = manifest["inputs"]
    require(manifest["part_processes"] == parts == package["inventory"]["parts"]
            and set(settings["committed"]) == parts.keys() and manifest["batch_qty"] == 50
            and abs(settings["load_kg"] - 0.05) < 1e-6
            and settings["revision"] == package["revision"] and settings["source_sha256"] == package["source_sha256"],
            "Wrong model, revision or process settings")
    gates = manifest["release_gates"]
    require([g["id"] for g in gates] == [f"G{i}" for i in range(1, 9)] and all(g["passed"] for g in gates)
            and package["inventory"]["passed"] == manifest["release_gates_passed"] == 8, "Release was blocked")
    fit = gates[3]
    require(fit["trials"] == 1000 and 980 <= fit["passing_trials"] <= fit["trials"]
            and fit["predicted_path_clear"] and fit["estimated_tip_drift_mm"] <= fit["tip_drift_limit_mm"] == .5,
            "Fit gate lacks supporting measurements")
    links = {node["link"]: node["members"] for stage in gates[5]["sequence"]["operations"] for node in stage}
    require(links == expected_links,
            "Original name no longer matches the package member")

    def label(key, field):
        return frames[key]["controls"][field]["label"]

    def shipping(key, selected):
        require(label(key, "lbl_canvas_crumb").endswith(" · " + selected)
                and "8/8" in label(key, "lbl_ship_sub") and "虚拟" in label(key, "lbl_ship_sub"),
                f"{key} changed the selection or release state")

    require(label("cnc", "lbl_adapt_part_name") == "Spacer" and "8/8" not in label("prepared", "lbl_ship_sub"),
            "Wrong root or premature approval")
    shipping("receipt", "..Clip.Alpha!" if one else "夹片")
    require(not frames["receipt"]["controls"]["btn_ship_dispatch_print"]["disabled"]
            and "待下发" in label("receipt", "lbl_print_detail")
            and f'{fit["passing_trials"]}/1000' in label("receipt", "lbl_ship_yield_cost"), "Wrong initial print state")
    shipping("blocked", "Spacer")
    require(label("blocked", "lbl_print_status") == "未下发"
            and "请先选中要下发的打印件" in label("blocked", "lbl_print_detail")
            and "btn_virtual_run" not in frames["blocked"]["controls"], "CNC member accepted for printing")

    jobs = data["queue"]
    instructions = [f for f in manifest["files"] if f["format"] == "GCODE"]
    by_path = {f["relative_path"]: f for f in instructions}
    require(len(jobs) == len({j["job_id"] for j in jobs}) == len({j["file_sha256"] for j in jobs})
            == len(instructions) == len(by_path) == (1 if one else 2), "Incorrect number of distinct queued prints")
    expected_jobs = [("clip", "alpha", "..Clip.Alpha!", "clip_alpha.gcode", 40),
                     ("clip2", "unicode", "夹片", "part_03.gcode", 30)]
    for position, (preview, key, name, file, layers) in enumerate(expected_jobs[:len(jobs)], 1):
        shipping(key, name)
        job = jobs[position - 1]
        require(job["file_path"] == "02_fdm/" + file and job["status"] == "queued" and job["progress_pct"] == 0
                and job["printer_profile"] == "bambu_x1c" and job["effective_mode"] == "virtual_queue",
                f"{name} has the wrong file or queue")
        instruction = by_path[job["file_path"]]
        require(instruction["sha256"] == job["file_sha256"] and instruction["size_bytes"] == job["file_size_bytes"]
                and instruction["category"] == "fdm" and job["layer_count"] == layers
                and instruction["validation_note"].startswith(str(layers) + " layers,"), f"Wrong G-code for {name}")
        detail = label(key, "lbl_print_detail")
        require(label(preview, "lbl_adapt_part_name") == name and name in label("components", f"part_btn_{position}")
                and detail.startswith(f"{file} · {layers} 层") and detail.endswith(job["job_id"])
                and label(key, "lbl_print_status") == f"虚拟队列 · #{position}"
                and not frames[key]["controls"]["btn_virtual_run"]["disabled"], f"Wrong queued member on screen {key}")
    return manifest
