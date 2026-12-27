"""Read back each A4 page against the accepted component index and the original joint tree."""
from collections import defaultdict
from hashlib import sha256
import json
import math
from pathlib import Path
import re
import xml.etree.ElementTree as xml

from verify_robot import mul, pose, require


def member_rows(plan):
    return [name for page in plan["operations"] for entry in page for name in entry["members"]]


def hierarchy(package, root, visual, raw_pages):
    gate = package["release_gates"][5]
    ops = gate["sequence"]["operations"]
    names = {node.get("name") for node in root.findall("link")}
    by_link = {j.find("child").get("link"): j for j in root.findall("joint")}
    seen, frames, pivots, crops, count = {}, {}, 0, 0, 0
    for i, page in enumerate(ops, 1):
        content = raw_pages[i-1]
        require(1 <= len(page) <= 3 and len({e["depth"] for e in page}) == 1,
                "Operation contains a dependency or misses its entries")
        require(f"ASSEMBLY ORDER   /   {i:02} of {len(ops):02}".encode() in content, "Missing operation page")
        views = 0
        for entry in page:
            name = entry["link"]
            require(name in names and name not in seen and entry["members"] == visual[name], "Incorrect visual assignment")
            seen[name] = i
            count += not entry["members"]
            if name not in by_link:
                require(entry["joint"] is None and entry["parent_operation"] is None, "Wrong root")
                frames[name] = pose(None)
                views += int(bool(visual[name]))
                continue
            actual = by_link[name]
            parent = actual.find("parent").get("link")
            joint = entry["joint"]
            require(parent in seen and seen[parent] == entry["parent_operation"] < i, "Child came before parent")
            require(joint["parent_members"] == visual[parent] and joint["parent"] == parent
                    and joint["kind"] == actual.get("type") and joint["name"] == actual.get("name"),
                    "Wrong parent or joint identity")
            frame = frames[name] = mul(frames[parent], pose(actual.find("origin")))
            require(math.dist(joint["pivot_mm"], [v[3] for v in frame[:3]]) < .0001, "Guide pivot moved")
            pivots += 1
            if joint["kind"] in ("prismatic", "revolute", "continuous"):
                direction = actual.find("axis")
                xyz = [float(x) for x in (direction.get("xyz") if direction is not None else "1 0 0").split()]
                world = [sum(row[k] * xyz[k] for k in range(3)) for row in frame[:3]]
                require(math.dist(joint["axis_world"], [v/math.hypot(*world) for v in world]) < .00001,
                        "Guide axis does not match the link")
                if joint["kind"] != "continuous":
                    linear = joint["kind"] == "prismatic"
                    travel = [float(actual.find("limit").get(k)) * (1000. if linear else 180./math.pi)
                              for k in ["lower", "upper"]]
                    require(joint["units"] == ("mm" if linear else "deg") and math.dist(travel, joint["travel"]) < 1e-6,
                            "Guide motion limits changed")
            views += int(bool(visual[parent])) + int(bool(visual[name]))
        # Each form is drawn once at context scale and once at four times that scale.
        for scale in (1, 4):
            need = re.findall(fr" {scale} 0 0 {scale} [0-9.-]+ [0-9.-]+ cm /V(\d+) Do Q".encode(), content)
            require(len(set(need)) == views == len(need), "Missing component view")
            if scale == 1:
                left = need
            else:
                require(need == left, "Unrelated enlargement")
        crops += content.count(b"   /   4x   /")
    require(names == seen.keys() and pivots == len(by_link), "Incomplete joint tree")
    return dict(links=len(seen), joints=pivots, frames_only=count, panels=crops)


def examine(folder, package, output):
    from verify_controls import view, crop_hashes
    path = folder / "07_assembly/assembly_guide_a4.pdf"
    raw = path.read_bytes()
    gate = package["release_gates"][5]
    plan = gate["sequence"]
    n = gate["operations"]
    require(gate["passed"] and n == (len(plan["operations"]) if plan["from_urdf"] else 0), "Guide gate")
    members = member_rows(plan)
    chosen = package["part_processes"]
    require(len(members) == len(chosen) and set(members) == set(chosen), "Missing or duplicated component")
    tags = re.findall(rb"^%SS-A4 part (\S+) (\S+) (\S+)$", raw, re.M)
    require(tags == [(sha256(name.encode()).hexdigest().encode(), chosen[name].encode(),
                     package["geometry"][name]["slice_mesh_sha256"].encode()) for name in members],
            "A4 ordering, process, or geometry disagrees with package")
    streams = re.findall(rb"\nstream\n(.+?)endstream", raw, re.S)
    sheets = [s for s in streams if s.startswith(b"1 ") or b" Tj ET\n" in s]
    require(len(sheets) >= n+len(members), "Wrong guide page count")
    report = dict(operations=n, members=len(members), pages=len(sheets), rendered=False)
    if n:
        robot = path.parent / "robot"
        kin = json.loads((robot / "kinematics.json").read_bytes())["robot"]
        tree = xml.parse(robot / kin["urdf"]).getroot()
        visual = defaultdict(list)
        for part in kin["parts"]:
            visual[part["link"]].append(part["id"])
        report.update(hierarchy(package, tree, visual, sheets))
        first = {"adora_nano":581, "导轨与双滑块":598, "arm":603}[tree.get("name")]
        if first == 581:
            require(n == 14 and report["frames_only"] == 2 and report["panels"] == 30, "Robot sequence")
            require(view(output,595)["sheet_index"] == view(output,581)["sheet_index"]
                    and view(output,596)["sheet_index"] == view(output,594)["sheet_index"]
                    and view(output,597)["sheet_index"] == view(output,306)["sheet_index"], "Guide navigation")
        elif first == 603:
            require(n == 4 and member_rows(plan)==["base","upper","elbow","tip"] and report["frames_only"]==0,
                    "Incorrect fixed link chain")
            require(view(output,607)["sheet_operations"] == "装配顺序", "Wrong member after fixed chain")
        else:
            require(n == 3 and report["frames_only"] == 1 and set(visual["slide.01"]) == {"slide_01"}
                    and set(visual["slide 01"]) == {"slide_01_2"}, "Sibling identity")
            require(view(output,601)["sheet_operations"] == "装配顺序", "No return to member view")
        for i, rows in enumerate(plan["operations"]):
            expected = f"装配顺序 {i+1}/{n} · {len(rows)} 项 · {gate['sequence_sha256'][:8]}"
            require(view(output, first+i)["sheet_index"] == expected, "Different desktop operation")
        images = crop_hashes(output, range(first, first+n))
        require(not images or len(set(images.values())) == n, "Repeated assembly page in Studio")
        report["distinct_views"] = len(set(images.values()))
    try:
        import fitz
    except ImportError:
        import os
        if os.getenv("SOLID_STRICT"):
            raise RuntimeError("PyMuPDF is required for independent PDF inspection")
        print("SKIP rendered PDF verification (missing PyMuPDF)")
        return report
    with fitz.open(path) as pdf:
        require(len(pdf) == len(sheets), "Independent PDF page count")
        for i, page in enumerate(pdf):
            require(abs(page.rect.width - 595) < 1 and abs(page.rect.height - 842) < 1, "Expected A4")
            for x0,y0,x1,y1,*row in page.get_text("blocks"):
                require(x0 >= 18 and y0 >= 16 and x1 <= 578 and y1 <= 827,
                        f"Text outside guide page {i+1} at {x0,y0,x1,y1} ({row[0][:36]})")
            pix = page.get_pixmap(matrix=fitz.Matrix(.65,.65), colorspace=fitz.csGRAY)
            require(min(pix.samples) < 150 and pix.samples.count(255) < len(pix.samples)*0.995, "Blank guide page")
            if i < n:
                text = page.get_text()
                for entry in plan["operations"][i]:
                    require(entry["link"] in text and (not entry["joint"] or entry["joint"]["name"] in text),
                            f"Missing printed joint/label on page {i+1} for {entry['link']}")
    report["rendered"] = True
    return report
