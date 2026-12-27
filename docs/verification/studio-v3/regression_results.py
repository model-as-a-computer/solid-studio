"""Offline assertions for the project review replays. All screen names are local."""

from hashlib import sha256
from pathlib import Path
import re
from decimal import Decimal, ROUND_HALF_UP


def rail_quote():
    """Reconstruct the pre-slice PETG-CF quote for the 200 × 12 × 4 mm rail."""
    d = Decimal
    length, width, height = map(d, ("20", "1.2", ".4"))
    volume = length * width * height
    area = 2 * (length * width + width * height + length * height)
    grams = max(2, volume * d(".42") * d("1.27"))
    minutes = max(8, volume * d("1.28") + area * d(".14"))
    cost = grams * d(".165") + minutes * d(".24")
    # This geometric estimate uses tenths of a yuan, after cent rounding.
    cents = cost.quantize(d(".01"), rounding=ROUND_HALF_UP)
    return f"¥{cents.quantize(d('.1'), rounding=ROUND_HALF_UP):.2f}"


def require(test, message):
    if not test:
        raise ValueError(message)


def check(data, out, cases, complete=True, flat=False):
    if complete:
        require(set(data) == set(cases), "Missing or unexpected regression launch")
    require(data and len({v["snapshot"] for v in data.values()}) == 1, "Source snapshots differ")
    screens = 0
    for name, result in data.items():
        frames = result["screens"]
        wanted = [c[1:] for c in cases[name]["actions"] if c.startswith("@")]
        require(list(frames) == wanted and len(set(wanted)) == len(wanted), f"{name} frame mismatch")
        if not flat:
            require(not (out / name).is_symlink() and
                    set(wanted) == {p.stem for p in (out / name).glob("*.png")}, f"{name} extra frames")
        for key, row in frames.items():
            require(re.fullmatch(r"[\w-]+", key), f"Invalid frame name {key}")
            path = out / f"{name}--{key}.png" if flat else out / name / (key + ".png")
            require(not path.is_symlink() and sha256(path.read_bytes()).hexdigest() == row["sha256"],
                    f"{name}/{key} changed")
            screens += 1

        def controls(frame):
            return frames[frame]["controls"]

        def label(frame, field="lbl_status_left"):
            return controls(frame)[field]["label"]

        def saved(title=None):
            if title:
                return result["projects"][title + ".solidproj"]
            only, = result["projects"].values()
            return only

        def require_case(test, text):
            require(test, f"{name} · {text}")

        def status(frame, text):
            require_case(text in label(frame), f"{text} absent from {frame}")

        require_case(result["jobs"] == 0, "Unexpected queue entry")
        issued = name in {"direct", "lot", "branch", "custom"}
        require_case(len(result["packages"]) == int(issued), "Unexpected package count")
        if issued:
            package, = result["packages"]
            pair = name in {"direct", "lot"}
            ids = ["Base", "Arm"] if pair else ["sturdy" if name == "branch" else "custom"]
            index = package["inventory"]
            require_case(package["part_processes"] == {part: "fdm" for part in ids}
                         and set(package["geometry"]) == set(ids)
                         and all(part["triangles"] == 12 and part["is_watertight"]
                                 for part in package["geometry"].values()),
                         "Incorrect geometry or process")
            require_case(package["pending_parts"] == 0 and package["batch_qty"] == 200 and
                         index["failed"] == (["G3", "G4"] if pair else []) and
                         index["passed"] == (6 if pair else 8) and package["archives"] == int(not pair) and
                         package["status"] == ("draft" if pair else "validated") and
                         package["all_validated"] == (not pair), "Unexpected release decision")
            require_case(package["fdm_formats"] == sorted(["GCODE", "SBD1", "BEADS", "GCODE_3MF"] * len(ids)),
                         "Missing filament file")
        if name in {"direct", "lot"}:
            status("lot-issued", "6/8")
            status("lot-issued", "G3、G4")
            require_case(controls("lot-issued")["btn_ship_dispatch_print"]["disabled"], "Draft is printable")
        elif name == "missing":
            require_case(not result["projects"], "Truncated input was saved")
            problem = label("missing-refused", "lbl_hub_status")
            require_case("STL" in problem and "missing.stl" in problem and "启动命令已取消" in problem,
                         "Incomplete second solid did not stop the launch")
        elif name in {"filename", "clean"}:
            status(name+"-saved", "已保存")
            require_case(label(name+"-reopen", "btn_document").startswith("sample_plate_01")
                         and "1000" in label(name+"-reopen", "lbl_status_right")
                         and saved()["batch_qty"] == 1000
                         and all(u["name"].strip() == u["name"] for u in saved()["unit_members"]),
                         "Saved project did not round trip")
        elif name == "branch":
            p, child = saved("sturdy"), saved("Child")
            status("parent-issued", "8/8")
            require_case(p["id"] != child["id"] and p["revision"] == child["revision"] == package["revision"]
                         and p["shipped"] > 0 and not child["shipped"] and not child["signed_off"] and child["stale"]
                         and controls("child-saved")["btn_ship_dispatch_print"]["disabled"]
                         and label("child-saved","btn_document").startswith("Child"), "Parent release leaked")
        elif name == "custom":
            status("small-issued", "8/8")
            status("small-buy", "已确认采购规格 QA spacer 8x8x8 POM")
            status("small-back", "已改为自制 FDM")
        elif name in {"isolation", "aliasjson", "aliasfolder", "stalelock", "moldcli", "moldui"}:
            disk = result["supplied"]
            before = disk["project"]
            require_case(disk["before"] == disk["after"] and before["batch_qty"] == 200,
                         "Supplied project changed")
            if name == "stalelock":
                require_case(disk["marker"] and saved("oversize")["batch_qty"] == saved("Rescue")["batch_qty"] == 1000
                             and saved("Rescue")["id"] != saved("oversize")["id"], "Stale marker blocked writes")
                status("recovered-save", "已保存")
                status("recovered-branch", "Rescue")
            elif name.startswith("mold"):
                require_case(before["part_states"] == [["plate", "Mold", "Committed"]]
                             and before["resin"] == "pc_abs" and saved()["resin"] == "pom_500p"
                             and saved()["part_states"] == [["plate", "Mold", "Exploring"]]
                             and saved()["stale"] and not saved()["signed_off"]
                             and before["revision"] != saved()["revision"], "Material retained the old approval")
            else:
                require_case(saved()["batch_qty"] == 5000 and saved()["sha256"] != before["sha256"],
                             "Private copy did not receive the new quantity")
                status("project-after", "已保存")
        elif name in {"prices", "mix", "batch"}:
            qty = 50 if name == "mix" else 10
            require_case(saved()["batch_qty"] == qty and saved()["part_states"][0][1] == "Fdm",
                         "Process not selected at the requested quantity")
            for frame in frames:
                if frame != "rail-default":
                    require_case(label(frame, "lbl_kpi_tco_val") == rail_quote(), f"Unexpected price in {frame}")
        elif name == "resinfit":
            status("resin-advice", "超出 SLA 成形范围")
            require_case("btn_accept_proposal" not in controls("resin-advice")
                         and saved()["part_states"][0][1] != "Sla", "Oversized SLA approved")
        elif name == "oversize":
            frame = controls("oversize-proposal")
            require_case("btn_accept_proposal" not in frame and
                         any("超出设备成形范围" in v["label"] for k, v in frame.items() if k.startswith("chat_txt_"))
                         and saved()["part_states"][0][1] == "Mold", "Chat accepted oversized FDM")
        elif name == "zeroplan":
            require_case(saved()["part_states"][0][1] in {"Cnc", "SlsMjf"}, "Invalid zero-tooling route")
        elif name == "mold":
            require_case(saved()["part_states"] == [["plate","Mold","Committed"]]
                         and saved()["resin"] == "pc_abs", "Missing committed resin control")
        else:
            raise ValueError(f"Unknown case {name}")
    if {"direct", "lot"} <= data.keys():
        require(data["direct"]["packages"][0]["geometry"] == data["lot"]["packages"][0]["geometry"],
                "File and folder imports differ")
    if {"mold", "moldcli", "moldui"} <= data.keys():
        def cost(key, frame):
            return data[key]["screens"][frame]["controls"]["lbl_ship_yield_cost"]["label"]
        require(cost("moldcli", "cli-saved") == cost("moldui", "ui-saved") != cost("mold", "mold-committed"),
                "Launch-time resin change not repriced like UI")
    print("Verified", len(data), "launches and", screens, "screens")
