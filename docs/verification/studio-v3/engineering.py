"""Join the recorded material experiments and robot checks to the inputs they used."""
import json
from math import isfinite
import re


def require(ok, reason):
    if not ok:
        raise ValueError("Engineering review. " + reason)


def catalog(source, audit):
    fields = re.findall(r'ResinMaterialSpec\s*\{\s*id:\s*"([^"]+)",\s*short_tag:\s*"([^"]+)",'
                        r'\s*grade_code:\s*"([^"]+)",', source)
    grades = {key: {"label": label, "grade": code} for key, label, code in fields}
    available = audit["measured"]
    missing = audit["insufficient_injection_data"]
    require(len(grades) == len(fields) == 50 and list(available) == [k for k in grades if k not in missing]
            and missing == [k for k in grades if k not in available], "Grade identity or coverage changed")
    require(audit["fixture"]["size_mm"] == [160, 80, 4] and audit["fixture"]["batch"] == 247,
            "Wrong plate model")
    for name, pair in available.items():
        require(pair["gate_freeze_s"] > 0 and type(pair["ejection_pass"]) is bool
                and pair["whitening_risks"] >= 0, f"Incomplete ejection result for {name}")
        for layout in ("straight", "conformal"):
            row = pair[layout]
            heat, water = row["heat_j"], row["water"]
            require(water["inlet_c"] == 22 and water["flow_lpm"] == 6 and water["outlet_c"] > 22
                    and row["cycle_s"] > water["cooling_s"] > 0 and type(row["within_limit"]) is bool
                    and row["warpage_mm"] >= 0 and row["flatness_error_mm"] >= 0 and row["cells"] > 0
                    and heat["water"] == water["heat_j"]
                    and abs(heat["polymer"] + heat["tool"] - heat["water"]) < 1e-7 * heat["water"],
                    f"Invalid thermal result for {name} {layout}")
    controls = audit["water_boundary"]
    require(controls["material"] == "pc_abs" and all(
        controls["cases"]["baseline"][layout] == available["pc_abs"][layout]["water"]
        for layout in ("straight", "conformal")), "Water controls differ from the grade comparison")
    return grades


def check_geometry(audit, receipt):
    parts = audit["parts"]
    failed = {name for name, row in parts.items() if not row["closed"]}
    require(audit["revision"] == receipt["revision"] and parts.keys() == receipt["geometry"].keys()
            and failed == set(receipt["release_gates"][4]["invalid_solids"]),
            "Mesh inventory disagrees with robot gate G5")
    require(audit["members"] == len(parts) == 28 and audit["failed"] == len(failed) == 24
            and audit["closed"] == len(parts)-len(failed)
            and audit["faces"] == sum(v["faces"] for v in parts.values())
            and audit["reversed_faces"] == sum(v["reversed_faces"] for v in parts.values())
            and audit["max_error_mm"] == max(v["max_error_mm"] for v in parts.values()),
            "Inconsistent mesh totals")
    for name, row in parts.items():
        part = receipt["geometry"][name]
        require(part["triangles"] == row["faces"] and part["slice_mesh_sha256"] == row["output_sha256"]
                and part["is_watertight"] == row["closed"]
                and part["unpaired_or_inconsistent_edges"] == row["engine_grid_errors"]
                and 0 <= row["reversed_faces"] <= row["faces"]
                and isfinite(row["max_error_mm"]) and 0 <= row["max_error_mm"] < .0001,
                f"Geometry disagrees with the manifest for {name}")
        for key in ("source", "stored", "engine_grid", "packed_grid"):
            edges = row[key + "_edges"]
            require(set(edges) == {"open", "same_direction", "shared_by_more_than_two"}
                    and all(type(n) is int and n >= 0 for n in edges.values()),
                    f"Invalid edge observations for {name}")
            count = sum(edges.values())
            if key != "source":
                require(row["closed"] == (count == 0), f"Closure changed for {name}")
            if key.endswith("_grid"):
                require(row[key + "_errors"] == count, f"Edge total changed for {name}")


def render(out, template, source, materials, mesh):
    grades = catalog(source, materials)
    revision = mesh["revision"]
    require(re.fullmatch("[a-f0-9]{64}", revision), "Missing robot revision")
    check_geometry(mesh, json.loads((out / "receipts" / (revision + ".json")).read_text()))
    payload = json.dumps(dict(grades=grades, materials=materials, mesh=mesh),
                         ensure_ascii=False, separators=(",", ":"), allow_nan=False).replace("<", r"\u003c")
    require(template.count("/*ENGINEERING*/") == 1, "Missing page marker")
    (out / "engineering.html").write_text(template.replace("/*ENGINEERING*/", payload))
