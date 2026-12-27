"""Independent geometry checks for the machining screen and its setup sheet."""
import json
import math
from verify_controls import crop_hashes, require, view


def bore_inputs(qa, make):
    # Stitch three extrusions with identical edges, dropping both internal walls.
    # The repeated radii cannot be told apart by diameter alone.
    triangles = []
    for i, d in enumerate((10, 4, 10)):
        for face in make["bore"](w=30, h=36, d=12, diameter=d):
            tri = tuple((round(x + 30*i, 5), round(y, 5), z) for x, y, z in face)
            if any(all(p[0] == split for p in tri) for split in (30, 60)):
                continue
            triangles.append(tri)
    make["write_mesh"](qa / "bores.stl", triangles)
    make["write_mesh"](qa / "deepbore.stl", make["bore"](w=36, h=36, d=80, diameter=10))


def corner_checks(output, path, q, mesh, arc):
    for i in (568, 569, 570):
        ui = view(output, i)
        require(ui["btn_cnc_feature"] == "返回总览", "Feature navigation did not engage")
        if i != 570:
            require("内尖角" in ui["lbl_cnc_feature"] and "刀具半径过大" in ui["lbl_cnc_reach"]
                    and "2 面 · 4 处受阻" in ui["lbl_cnc_reach"] and "覆盖 1/1 段" in ui["lbl_cnc_coverage"]
                    and "禁止直发" in ui["lbl_cnc_tool"], "A sharp corner cannot accept the Ø6 tool")
        else:
            require("R3.00" in ui["lbl_cnc_feature"] and "26 面 · 0 处受阻" in ui["lbl_cnc_reach"]
                    and "覆盖 13/13 段" in ui["lbl_cnc_coverage"], "Wrong corner reach on screen")
    pixels = crop_hashes(output, (85, 568, 86, 569, 87, 570))
    require(not pixels or all(pixels[i] != pixels[i+483] for i in (85,86,87)), "Feature camera marker missing")
    feature, = q["features"]
    faces = [i for i, face in enumerate(mesh) if all((x, y) in arc for x, y, z in face)
             and len({v[2] for v in face}) == 2]
    require(q["planar_section"] and feature["kind"] == "fillet" and feature["status"] == "sampled_clear"
            and feature["radius_samples"] == len(arc) == 14 and abs(feature["radius_mm"] - 3) < 0.001
            and math.dist(feature["reference_mm"], (23, 18, 0)) < 0.001
            and feature["covered_segments"] == feature["required_segments"] == 13
            and feature["setup_sites"] == [4*len(faces), 0] and feature["contact"]["face"] in faces
            and feature["faces"] == faces and len(faces) == 26, "Wrong machining method or local coverage")
    sheet = (path.parent / "cnc_setup_sheet.md").read_text()
    require(q["mesh_sha256"] in sheet and "R3.00 | 23.000, 18.000, 0.000 | 13/13 | 26 | 104 / 0" in sheet
            and "夹具、余料" in sheet, "Missing feature or scope in the setup sheet")
    return {"feature": feature["kind"], "sides": len(faces), "reference_mm": feature["reference_mm"],
            "sites": sum(feature["setup_sites"]), "marker_changed": bool(pixels)}


def bore_checks(ws, output, stem, machining):
    (measurement, mesh), = machining(ws, stem, "cnc")
    path, = (ws / "out/deliverables").glob(f"*/*/files/04_cnc/{stem}_features.json")
    data = json.loads(path.read_bytes())
    q = data["clearance"]
    deep = stem == "deepbore"
    start, count = (577, 1) if deep else (571, 3)
    require(q["method"] == "three_axis_preserve" and measurement["original_sha256"] == q["mesh_sha256"]
            and measurement["finished_sha256"] == q["mesh_sha256"] and not data["geometry_screen_passed"]
            and q["planar_section"] and len(q["features"]) == count, "Unexpected bore method")
    manifest = json.loads((path.parent.parent / "manifest.json").read_bytes())
    require(manifest["status"] == "draft", "Blocked cutter or holder passed the machining screen")
    seen, notes, occupied = set(), [], set()
    sheet = (path.parent / "cnc_setup_sheet.md").read_text()
    for i, f in enumerate(q["features"]):
        ui = view(output, start+i+1)
        x, y, z = f["reference_mm"]
        x0 = round(x)
        require(x0 in ([18] if deep else [15,45,75]) and x0 not in seen and math.dist((x, y, z), (x0,18,0)) < 0.002,
                "Hole linked to an incorrect origin")
        seen.add(x0)
        r = 2 if x0 == 45 else 5
        label = f"孔 #{i+1} Ø{2*r:.2f}"
        faces = [i for i, face in enumerate(mesh)
                 if all(abs(math.hypot(a-x0, b-18)-r) < 0.002 for a,b,c in face)]
        require(f["kind"] == "hole" and f["index"] == i and abs(f["radius_mm"]-r) < 0.002
                and f["radius_samples"] == f["covered_segments"] == f["required_segments"] == 64
                and len(faces) == 128 and f["faces"] == faces and not occupied.intersection(faces)
                and sum(f["setup_sites"]) == 512 and f["contact"]["face"] in faces, "Incomplete or shared bore")
        occupied.update(faces)
        status, title, cause = ("blocked", "刀柄受阻", "holder") if deep else (
            ("too_small", "刀具半径过大", "cutter") if r == 2 else ("sampled_clear", "采样净空通过", None))
        blocked = sum(f[k+"_blocked"] for k in ("cutter", "holder", "axis"))
        require(f["status"] == status and f["contact"]["obstruction"] == cause and blocked == (
            128 if deep else 512 if r == 2 else 0), "Different constraint at the reviewed bore")
        require(label in ui["lbl_cnc_feature"] and title in ui["lbl_cnc_reach"]
                and f"{blocked} 处受阻" in ui["lbl_cnc_reach"] and "64/64" in ui["lbl_cnc_coverage"]
                and any(label in line and title in line for line in sheet.splitlines()), "Inconsistent bore receipt")
        notes.append(dict(x=x0, diameter_mm=2*r, faces=len(faces), blocked=blocked, cause=cause, sites=512))
    views = crop_hashes(output, range(start, start+count+1))
    require(not views or len(set(views.values())) == count+1, "Camera reused the previous hole")
    require(view(output,start)["lbl_cnc_feature"] == view(output,start+count+1)["lbl_cnc_feature"],
            "Could not return from feature navigation")
    return {"holes": notes, "draft": True, "different_poses": len(set(views.values()))}
