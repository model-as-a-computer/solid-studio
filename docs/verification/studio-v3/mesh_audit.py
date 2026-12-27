"""Check every original Adora Nano visual against both JIT caches and the issue.

Run with the retained walkthrough's workspace as the sole argument. Requires
NumPy for the independent STL and coordinate checks. No Rust imports or builds.
"""
import hashlib
import json
import math
import struct
from pathlib import Path
import sys
import xml.etree.ElementTree as ET

import numpy as np


def require(test, text):
    if not test:
        raise ValueError(text)


def read(path):
    return json.loads(path.read_bytes())


def coordinates(origin):
    out = np.eye(4)
    if origin is None:
        return out
    out[:3, 3] = np.fromstring(origin.get("xyz", "0 0 0"), sep=" ") * 1000
    for axis, angle in enumerate(np.fromstring(origin.get("rpy", "0 0 0"), sep=" ")):
        c, s = math.cos(angle), math.sin(angle)
        j, k = (axis+1) % 3, (axis+2) % 3
        out[[j, k], :3] = np.array([[c, -s], [s, c]]) @ out[[j, k], :3]
    return out


def frames(root):
    parent = {j.find('child').get('link'): (j.find('parent').get('link'), coordinates(j.find('origin')))
              for j in root.findall("joint")}
    poses = {link.get("name"): np.eye(4) for link in root.findall("link") if link.get("name") not in parent}
    require(len(poses) == 1, "Ambiguous root")
    while parent:
        ready = {k: poses[p] @ m for k, (p, m) in parent.items() if p in poses}
        require(ready, "Disconnected or cyclic joint tree")
        poses.update(ready)
        for k in ready:
            parent.pop(k)
    return poses


def stl(path):
    raw = path.read_bytes()
    n, = struct.unpack_from("<I", raw, 80)
    require(len(raw) == 84 + 50*n, "Invalid binary STL length")
    records = np.frombuffer(raw, dtype=[("normal","<3f"), ("points","<f4",(3,3)), ("attribute","<u2")],
                            offset=84)
    return records["points"].copy(), hashlib.sha256(raw).hexdigest()


def mesh(path, kind):
    blob = path.read_bytes()
    tag, a, b = struct.unpack_from("<4sII", blob)
    require(tag == kind, "Unexpected mesh format")
    if tag == b"SM3D":
        require(a == 2 and len(blob) == 12 + b*72, "Unexpected SM3D geometry")
        points = np.frombuffer(blob, "<f4", offset=12).reshape(-1, 6)[:, :3]
    else:
        require(len(blob) == 12 + a*24 + b*4 and b%3 == 0, "Unexpected MSH1 geometry")
        vertices = np.frombuffer(blob, "<f4", count=6*a, offset=12).reshape(-1, 6)
        indices = np.frombuffer(blob, "<u4", offset=12 + a*24)
        points = vertices[indices, :3]
    require(np.isfinite(points).all(), "Non-finite coordinates")
    return np.ascontiguousarray(points.reshape(-1,3,3))


def edges(points, detail=None):
    # Bitwise vertex identity after canonicalizing the two representations of zero.
    # The engine uses a separate 0.0001 mm grid for its edge warning count.
    data = np.array(points, copy=True, order="C")
    data[data == 0] = 0
    vertices = data.reshape(-1,3).view("V"+str(3*data.itemsize))
    _, inverse = np.unique(vertices, return_inverse=True)
    grid = inverse.reshape(-1,3)
    a, b = grid.ravel(), grid[:, [1,2,0]].ravel()
    keys = (np.minimum(a,b) << 32) | np.maximum(a,b)
    _, inv, count = np.unique(keys, return_inverse=True, return_counts=True)
    signed = np.bincount(inv.ravel(), weights=np.where(a < b, 1, -1))
    flags = [count == 1, count > 2, (count == 2) & (signed != 0)]
    if detail is not None:
        equal = (a == b)
        detail["zero_length_singletons"] = int((equal & (count[inv.ravel()] == 1)).sum())
        detail["triangles_with_repeated_vertex"] = int(equal.reshape(-1, 3).any(axis=1).sum())
    return dict(zip(["open", "shared_by_more_than_two", "same_direction"], map(lambda v:int(v.sum()),flags)))


def examine(source, pose, info, part, desktop, engine):
    name = part["id"]
    raw, digest = stl(source)
    left = mesh(desktop / (name+".meshbin"), b"MSH1")
    right = mesh(engine / (name+".meshbin"), b"SM3D")
    require(len(raw) == len(left) == len(right) == info["triangles"] == part["triangles"],
            f"Triangle count mismatch at {name}")
    require(np.array_equal(left,right) and hashlib.sha256(right.tobytes()).hexdigest() == info["slice_mesh_sha256"],
            f"Studio, engine or issue geometry differs at {name}")
    mapped = raw.astype(np.float64) @ pose[:3,:3].T + pose[:3,3]
    error = lambda a: np.max(np.abs(a-mapped), axis=(1,2))
    same, flipped = error(right), error(right[:, [0,2,1]])
    max_mm = float(np.minimum(same,flipped).max())
    require(max_mm < 0.0001, f"Moved or missing vertices at {name}")
    source_detail, grid_detail = {}, {}
    source_edges, issued_edges = edges(raw, source_detail), edges(right)
    # Inspect the source transform before single-precision storage. The importer
    # can reverse individual faces when the winding can be repaired unambiguously.
    ordered = mapped.copy()
    reverse = flipped < same
    ordered[reverse] = mapped[reverse][:, [0,2,1]]
    def count_grid(xyz, detail=None):
        m = xyz.astype(np.float64) * 10000
        return edges(np.copysign(np.floor(np.abs(m)+0.5), m).astype(np.int64), detail)
    grid_edges = count_grid(ordered, grid_detail)
    packed_edges = count_grid(right)
    require(sum(grid_edges.values()) == info["unpaired_or_inconsistent_edges"],
            f"Engine grid edge count differs at {name} {grid_edges} vs {info['unpaired_or_inconsistent_edges']}")
    closed = not any(issued_edges.values())
    require(closed == (not any(packed_edges.values())) == (not any(grid_edges.values())),
            f"Closure changed during mesh packing at {name}")
    require(closed == info["is_watertight"], f"Different closure result at {name}")
    return dict(source_sha256=digest, output_sha256=info["slice_mesh_sha256"], faces=len(raw),
                max_error_mm=max_mm, reversed_faces=int((flipped < same).sum()),
                source_edges=source_edges, stored_edges=issued_edges, closed=closed,
                engine_grid_errors=sum(grid_edges.values()), engine_grid_edges=grid_edges,
                packed_grid_errors=sum(packed_edges.values()), packed_grid_edges=packed_edges,
                source_detail=source_detail, engine_grid_detail=grid_detail)


def audit(workspace):
    doc = workspace / "refs/adora-nano/adora_nano/adora_nano.urdf"
    xml = ET.parse(doc)
    poses = frames(xml)
    by_link = {n.get('name'): n.findall('visual') for n in xml.findall('link')}
    packages = []
    for receipt in (workspace/"out/deliverables").glob("*/*/files/manifest.json"):
        data = read(receipt)
        if len(data["geometry"]) == 28:
            packages.append((data,read(receipt.parent/"07_assembly/robot/kinematics.json")["robot"]))
    require(len(packages) == 1, "Expected one robot inspection")
    manifest, robot = packages[0]
    cache = workspace / "out/v2_cache"
    first = robot["parts"][0]["id"] + ".meshbin"
    def pick(folder, pattern, magic):
        for test in sorted(folder.glob(pattern+first)):
            if hashlib.sha256(mesh(test, magic).tobytes()).hexdigest() == manifest["geometry"][test.stem]["slice_mesh_sha256"]:
                return test.parent
        raise ValueError("Mesh cache did not identify the issued geometry")
    desktop = pick(cache, "*/meshes/", b"MSH1")
    engine = pick(cache/"engine", "*/*/meshes/", b"SM3D")
    graph = read(engine.parent / "assembly_graph.json")
    imported = {p["part_id"]: p["metrics"] for p in graph["parts"]}
    require(len(imported) == len(graph["parts"]) == len(robot["parts"]), "Ambiguous engine parts")
    rows = {}
    for part in robot["parts"]:
        name, link = part["id"], part["link"]
        visual = by_link[link][part["visual"]-1]
        body = visual.find("geometry/mesh")
        path = (doc.parent / body.get("filename")).resolve(strict=True)
        require(path.is_relative_to(doc.parent.resolve()), "Unexpected external mesh")
        scale = np.fromstring(body.get("scale","1 1 1"), sep=" ") * 1000
        placement = poses[link] @ coordinates(visual.find("origin"))
        placement[:3,:3] *= scale
        rows[name] = examine(path, placement, manifest["geometry"][name], part, desktop, engine)
        require(imported[name]["boundary_edges"] == rows[name]["engine_grid_errors"]
                and imported[name]["is_watertight"] == rows[name]["closed"]
                and imported[name]["mesh_sha256"] == rows[name]["output_sha256"],
                f"Imported properties differ from the final handoff for {name}")
        require(rows[name]["source_sha256"] == robot["assets"][part["asset"]], "Source does not match the archive")
    require(set(rows) == set(manifest["geometry"]), "Incomplete comparison")
    failed = {name for name, item in rows.items() if not item["closed"]}
    require(failed == set(manifest["release_gates"][4]["invalid_solids"]), "Different G5 list")
    return dict(urdf_sha256=hashlib.sha256(doc.read_bytes()).hexdigest(),
                revision=manifest["revision"], members=len(rows), faces=sum(v["faces"] for v in rows.values()),
                closed=len(rows)-len(failed), failed=len(failed), max_error_mm=max(v["max_error_mm"] for v in rows.values()),
                reversed_faces=sum(v["reversed_faces"] for v in rows.values()), parts=rows)


if __name__ == "__main__":
    print(json.dumps(audit(Path(sys.argv[1])), indent=2))
