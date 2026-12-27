"""Independent readback for an unedited robot walkthrough.

The control keeps every visual, inertia, collision and kinematic parameter.
Edited visuals have separate round trips in solid-deliver.
"""
import argparse
import json
import math
import xml.etree.ElementTree as ET
from hashlib import sha256
from pathlib import Path


def require(test, message):
    if not test:
        raise ValueError(message)


def child(base, name):
    p = base / name
    require(not Path(name).is_absolute() and p.resolve().is_relative_to(base.resolve())
            and p.is_file() and not p.is_symlink(), f"Unresolved local member {name}")
    return p


def check_xml(file):
    assets = {}

    def walk(element):
        attrs = dict(element.attrib)
        if "filename" in attrs:
            name = attrs["filename"]
            content = sha256(child(file.parent, name).read_bytes()).hexdigest()
            assets[name] = content
            attrs["filename"] = content
        return (element.tag, attrs, (element.text or "").strip(), [walk(x) for x in element])

    root = ET.parse(file).getroot()
    require(root.tag == "robot", "Expected a robot")
    return root, walk(root), assets


def mul(a, b):
    return [[sum(i*j for i, j in zip(r, c)) for c in zip(*b)] for r in a]


def pose(node):
    get = lambda name: [float(v) for v in (node.get(name, "0 0 0") if node is not None else "0 0 0").split()]
    x, y, z = get("xyz")
    a, b, c = get("rpy")
    sa, sb, sc = map(math.sin, (a, b, c))
    ca, cb, cc = map(math.cos, (a, b, c))
    return [[cc*cb, cc*sb*sa-sc*ca, cc*sb*ca+sc*sa, x*1000],
            [sc*cb, sc*sb*sa+cc*ca, sc*sb*ca-cc*sa, y*1000],
            [-sb, cb*sa, cb*ca, z*1000], [0, 0, 0, 1]]


def joint_readback(root, report):
    links = {x.attrib["name"] for x in root.findall("link")}
    joints = {x.attrib["name"]: x for x in root.findall("joint")}
    children = {j.find("child").attrib["link"]: name for name, j in joints.items()}
    positions = report["joint_positions_mm"]
    require(len(children) == len(joints) and set(positions) == set(joints), "Joint set differs")
    world = {link: pose(None) for link in links - children.keys()}
    available = {q["name"]: q for q in report["motion"]["available"]}
    require(available.keys() == {k for k, j in joints.items() if j.get("type") != "fixed"}
            and not report["motion"]["unresolved"], "Movable joints are missing")
    spans = {}
    while children:
        previous = len(children)
        for link, key in list(children.items()):
            joint = joints[key]
            parent = joint.find("parent").attrib["link"]
            if parent not in world:
                continue
            frame = world[link] = mul(world[parent], pose(joint.find("origin")))
            point = [row[3] for row in frame[:3]]
            require(math.dist(point, positions[key]) < 0.0001, f"Joint pivot changed at {key}")
            if key in available:
                m = available[key]
                axis = [float(v) for v in joint.find("axis").attrib["xyz"].split()]
                rotated = [sum(row[i]*axis[i] for i in range(3)) for row in frame[:3]]
                rotated = [v / math.hypot(*rotated) for v in rotated]
                require(m["kind"] == joint.get("type") and m["parent"] == parent and m["child"] == link
                        and math.dist(m["pivot_mm"], point) < 0.0001
                        and math.dist(m["axis"], rotated) < 0.00001, f"Axis changed at {key}")
                if joint.get("type") == "revolute":
                    lower, upper = [float(joint.find("limit").attrib[k]) for k in ("lower", "upper")]
                    require(abs(upper-m["upper"]) < 1e-8 and abs(lower-m["lower"]) < 1e-8,
                            f"Range changed at {key}")
                    spans[key] = round(math.degrees(upper-lower), 3)
            del children[link]
        require(len(children) < previous, "Unresolved joint hierarchy")
    return spans


def replay_frame(root, joint_name, angles):
    # Start with the original XML origins. Apply each local rotation on
    # the way down the tree independently of the Rust space-axis solver.
    joints = {j.attrib["name"]: j for j in root.findall("joint")}
    back = {j.find("child").attrib["link"]: j for j in joints.values()}
    joint = joints[joint_name]
    path = []
    while joint is not None:
        path.append(joint)
        joint = back.get(joint.find("parent").attrib["link"])
        require(len(path) <= len(joints), "Cycle while replaying a reach pose")
    frame = pose(None)
    for joint in reversed(path):
        frame = mul(frame, pose(joint.find("origin")))
        if joint.get("name") not in angles:
            continue
        q = angles[joint.attrib["name"]]
        if joint.get("type") == "revolute":
            low, high = (float(joint.find("limit").attrib[n]) for n in ("lower", "upper"))
            require(low-1e-12 <= q <= high+1e-12, f"Joint example exceeded a stop at {joint.attrib}")
        axis = [float(v) for v in joint.find("axis").get("xyz").split()]
        x, y, z = (v / math.hypot(*axis) for v in axis)
        c, s, v = math.cos(q), math.sin(q), 1-math.cos(q)
        frame = mul(frame, [[c+x*x*v, x*y*v-z*s, x*z*v+y*s, 0],
                            [x*y*v+z*s, c+y*y*v, y*z*v-x*s, 0],
                            [x*z*v-y*s, y*z*v+x*s, c+z*z*v, 0], [0, 0, 0, 1]])
    return [r[3] for r in frame[:3]]


def verify_criteria(root, path, package, report, spans):
    record = json.loads(path.read_bytes())
    profile = record["profile"]
    fingerprint = sha256(json.dumps(profile, ensure_ascii=False, separators=(",", ":")).encode()).hexdigest()
    require(profile == package["inputs"]["settings"]["criteria"] and fingerprint == record["profile_sha256"]
            and profile["source_sha256"] == package["source_sha256"]
            and record["revision"] == package["revision"], "Unbound robot brief")
    gate = package["release_gates"][4]
    rows = {(r["kind"], r["target"]): r for r in record["checks"]}
    require(len(rows) == len(record["checks"]), "Duplicate robot check")
    failures = sum(r["status"] == "failed" for r in rows.values())
    missing = sum(r["status"] == "unverified" for r in rows.values())
    passed = all(r["status"] == "passed" for r in rows.values())
    require(len(rows) and passed == record["passed"] and failures == record["failed"]
            and missing == record["unverified"] and (passed or not gate["passed"])
            and gate["acceptance"] == {"profile_sha256":fingerprint, "checks":len(rows), "failed":failures,
                                       "unverified":missing, "passed":passed}, "Acceptance gate disagrees")
    summary = {"checks":len(rows), "failed":failures, "unverified":missing}
    if profile["mount"]:
        row = rows.pop(("mount", "pivot_span"))
        required = profile["mount"]
        span = math.dist(*(replay_frame(root, key, {}) for key in required["pivots"]))
        require(abs(row["evidence"]["measured_mm"] - span) < 1e-6
                and (abs(required["span_mm"] - span)*1000 <= required["tolerance_um"] + 1e-7)
                == (row["status"] == "passed"), "Incorrect mount span")
    for name in profile["protected_links"]:
        row = rows.pop(("preserve_visual", name))
        count = sum(p["link"] == name for p in report["parts"])
        require(count and row["status"] == "passed" and not row["evidence"]["changed"] and
                count == row["evidence"]["issued_visuals"] == row["evidence"]["baseline_visuals"],
                f"Incorrect preserved member {name}")
    radii = []
    for arm in profile["arms"]:
        for key in arm["joints"]:
            row = rows.pop(("joint_sweep", key))
            e = row["evidence"]
            require(abs(spans[key]-e["available_deg"]) < 0.001 and e["required_deg"] == arm["min_travel_deg"]
                    and (spans[key] >= e["required_deg"] or row["status"] == "failed")
                    and (e["tested_poses"] or e["nominal_and_deformed_clear"] is None),
                    f"Invalid range or sweep claim for {key}")
        row = rows.pop(("kinematic_reach", arm["tool"]))
        e = row["evidence"]
        require(e["axes"] == arm["joints"] and e["base"] == arm["joints"][0]
                and len(e["axes"]) == len(e["example_rad"]), "Truncated arm")
        angles = dict(zip(e["axes"], e["example_rad"]))
        at = replay_frame(root, arm["tool"], angles)
        pivots = [replay_frame(root, j, {}) for j in arm["joints"] + [arm["tool"]]]
        radius = math.dist(pivots[0], at)
        bound = sum(math.dist(a,b) for a,b in zip(pivots, pivots[1:]))
        require(math.dist(at, e["example_tool_mm"]) < 1e-5 and abs(radius-e["example_radius_mm"]) < 1e-5
                and abs(bound-e["upper_bound_mm"]) < 1e-5 and radius <= bound+1e-7
                and (arm["min_reach_um"] is not None or row["status"] == "unverified"),
                f"Claimed reach did not replay for {arm['tool']}")
        radii.append(round(radius, 4))
        if profile["full_extension"]:
            row = rows.pop(("loaded_extension", arm["tool"]))
            require(row["status"] == "unverified" and row["evidence"]["measured_loaded_deflection_mm"] is None
                    and row["evidence"]["required_g"] == profile["full_extension"]["min_payload_g"]
                    and row["evidence"]["max_deflection_um"] == profile["full_extension"]["max_deflection_um"],
                    "Generic test counted as a loaded extension test")
    purchases = {}
    for p in profile["purchases"]:
        row = rows.pop(("purchase", p["spec"]))
        assigned = sum(package["part_processes"][key] == "standard_hardware" for key in p["members"])
        require(row["evidence"]["assigned"] == assigned and row["evidence"]["required"] == p["quantity"]
                and (row["status"] != "passed" or assigned == p["quantity"]), "Inconsistent purchases")
        purchases[p["spec"]] = {"required": p["quantity"], "assigned": assigned}
    for k in profile["required_reviews"]:
        require(rows.pop(("external", k))["status"] == "unverified", "External review falsely confirmed")
    require(not rows, "Extra checks outside declared profile")
    return dict(summary, example_radii_mm=radii, purchases=purchases)


def verify_copy(manifest, handoff):
    base = handoff.parent
    doc = json.loads(handoff.read_text())
    issued = json.loads(manifest.read_text())
    require(doc["manifest_sha256"] == sha256(manifest.read_bytes()).hexdigest() and
            doc["mode"] == "local_simulation_only" and doc["inspection_only"] and
            doc["release_status"] == "draft" == issued["status"] and
            all(doc[k] == issued[k] for k in ("source_sha256", "revision", "release_gates")),
            "Simulation handoff lost review scope")
    expected = {Path(f["relative_path"]).relative_to("07_assembly").as_posix(): f["sha256"]
                for f in issued["files"] if f["format"] in ("URDF", "URDF_ASSET", "KINEMATICS", "ACCEPTANCE")}
    files = {p.relative_to(base).as_posix(): sha256(p.read_bytes()).hexdigest() for p in base.rglob("*")
             if p.is_file() and p != handoff}
    require(doc["files"] == files == expected and not any(p.is_symlink() for p in base.rglob("*")),
            "Incomplete or unexpected local simulation file")
    _, tree, assets = check_xml(child(base, doc["model"]))
    _, reference, originals = check_xml(child(manifest.parent / "07_assembly", doc["model"]))
    require(tree == reference and assets == originals, "Simulation copy does not reopen")
    return len(files)


def verify(source, manifest):
    package = json.loads(manifest.read_text())
    folder = manifest.parent / "07_assembly/robot"
    k = json.loads((folder / "kinematics.json").read_text())
    report = k["robot"]
    for key in ("revision", "source_sha256"):
        require(k[key] == package[key] == package["inputs"][key], f"Different {key}")
    require(k["members"] == package["part_processes"], "Stale manufacturing assignments")
    old, tree, old_assets = check_xml(source)
    root, sent_tree, assets = check_xml(child(folder, report["urdf"]))
    require(tree == sent_tree and assets == report["assets"], "XML properties or mesh contents changed")
    require(set(old_assets.values()) == set(assets.values()), "Lost referenced assets")
    require({p.relative_to(folder).as_posix() for p in folder.rglob("*") if p.is_file()} ==
            set(assets) | {report["urdf"], "kinematics.json"}, "Unindexed files in robot directory")
    counts = {k: len(root.findall(path)) for k, path in (
        ("links", "link"), ("joints", "joint"), ("collision_shapes", "link/collision"),
        ("inertial_links", "link/inertial"))}
    require(all(report[k] == n for k, n in counts.items()), "Inconsistent robot counts")
    members = {(link.attrib["name"], i+1): v.find("geometry/mesh")
               for link in old.findall("link") for i, v in enumerate(link.findall("visual"))}
    require(len(members) == len(k["members"]) == len(report["parts"])
            and {p["id"] for p in report["parts"]} == k["members"].keys(), "Visual inventory differs")
    for p in report["parts"]:
        mesh = members.pop((p["link"], p["visual"]))
        if mesh is not None:
            require(old_assets[mesh.attrib["filename"]] == assets[p["asset"]], "Reassigned mesh")
        require(not p["revised"] and p["max_vertex_error_mm"] < 0.001, "Unrequested geometry edit")
    spans = joint_readback(root, report)
    result = {**counts, "assets": len(assets), "visuals": len(report["parts"]),
              "motion": len(report["motion"]["available"]), "revolute_travel_degrees": spans}
    mounts = ("left_shoulder_fixed", "right_shoulder_fixed")
    if all(key in report["joint_positions_mm"] for key in mounts):
        result["shoulder_spacing_mm"] = math.dist(*(report["joint_positions_mm"][key] for key in mounts))
    if package["inputs"]["settings"].get("criteria"):
        result["acceptance"] = verify_criteria(root, folder.parent / "acceptance.json", package, report, spans)
    return result


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("original", type=Path)
    cli.add_argument("manifest", type=Path)
    args = cli.parse_args()
    print(json.dumps(verify(args.original, args.manifest), indent=2))
