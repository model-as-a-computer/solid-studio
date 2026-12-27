"""Check the mold dossier against emitted member data, including PDF contents."""
import json
import math
import re
from pathlib import Path


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_report(file):
    try:
        import fitz
    except ImportError:
        import os
        if os.getenv("SOLID_STRICT"):
            raise RuntimeError("PyMuPDF is required for independent PDF inspection")
        print("SKIP rendered PDF verification (missing PyMuPDF)")
        # Read Studio's uncompressed PDF content even on Python installations
        # without MuPDF. Keep visual and bounds checks explicitly separate.
        data = file.read_bytes()
        require(data.startswith(b"%PDF-") and data.endswith(b"%%EOF\n"), "Invalid PDF framing")
        pages = []
        for stream in re.findall(rb"\nstream\n(.*?)endstream", data, flags=re.S):
            labels = []
            for line in stream.splitlines():
                match = re.search(rb"(?:<([A-F0-9]+)>|\((.*)\)) Tj ET", line)
                if match:
                    labels.append(bytes.fromhex(match[1].decode()).decode("utf-16-be")
                                  if match[1] else match[2].decode("latin-1"))
            pages.append("\n".join(labels))
        return pages, False
    with fitz.open(file) as pdf:
        pages = []
        for i, page in enumerate(pdf, 1):
            require(abs(page.rect.width - 595) < 1 and abs(page.rect.height - 842) < 1, "Expected A4")
            for x0, y0, x1, y1, *row in page.get_text("blocks"):
                require(x0 >= 18 and y0 >= 16 and x1 <= 578 and y1 <= 827,
                        f"Text outside page {i} margins in {file.name} ({row[0][:16]})")
            page.get_pixmap()
            pages.append(page.get_text())
        return pages, True


def check_pc345k_fill(job):
    """Reconstruct gate and cavity losses and the straight-channel price for gated.stl."""
    points,faces=job["vertices_mm"],job["triangles"]
    row=job["solutions"][1]
    m=row["metrics"]
    require(m["material_id"]=="pc_abs" and m["melt_c"]==235 and m["cavities"]==1,
            "Wrong PC-345K processing window")
    # This fixture is a 58 x 32 x 12 mm closed rectangular block. Each
    # refined surface triangle contributes by area, a third at each node.
    weights=[0.]*4
    for tri in faces:
        u,v,w=[points[i] for i in tri]
        ab=[b-a for a,b in zip(u,v)]
        ac=[c-a for a,c in zip(u,w)]
        area=math.sqrt(sum((ab[i]*ac[i-1]-ab[i-1]*ac[i])**2 for i in range(3)))/2
        for i in tri:
            weights[row["source_gate"][i]]+=area/3
    require(abs(sum(weights)-5872)<.01,"The gate study surface is incomplete")
    def viscosity(temp,shear):
        reduced=temp-125
        zero=2.8e11*math.exp(-26.8*reduced/(51.6+reduced))
        return zero/(1+(zero*shear/54000)**.715)
    total=max(s[0] for s in row["scalars"])
    volume=58*32*12
    gates=job["layout"]["gates"][1]
    drops=[]
    for gate,weight in zip(gates,weights):
        diameter=gate["diameter_mm"]
        q=volume*weight/(sum(weights)*(total-gate["delay_s"]))
        shear=32*q/(math.pi*diameter**3)
        distance=math.dist((29,16,12),gate["point_mm"])+2*diameter
        resistance=(diameter**-3+distance/(1.8*diameter)**4)
        drops.append(128*viscosity(235,shear)*q*resistance/(math.pi*1e6))
    h=2*volume/5872
    cavity=max(12*viscosity((235+temp)/2,6*180/h)*180**2*time/(h*h*1e6)
               for time,temp,_ in row["scalars"])
    pressure=cavity+max(drops)
    require(abs(pressure-m["pressure_mpa"])<.0001 and round(pressure,2)==2.63,
            f"Pressure and PC-345K loss calculation disagree ({pressure})")
    cycle=m["cycle_s"]
    rate=95+.12*58*32/100+.32*m["clamp_t"]
    price=volume*1.16*28.5/1e6+rate*cycle/3600
    require(abs(m["piece_cny"]-price)<.00001 and round(price,2)==5.63,
            "Piece cost differs from PC-345K volume and press time")
    return {"pressure_mpa":pressure, "piece_cny":price}


def front_review(job):
    """Check solver coordinates and integrate the last 10% of each field independently."""
    points = job["vertices_mm"]
    faces = job["triangles"]
    require(job["method"] == "surface_fast_marching_cross_wlf_v2" and not job["verified_volume_solve"],
            "Missing surface solve provenance")
    require(len(job["solutions"]) == 4, "Incomplete layout comparison")
    for i, row in enumerate(job["solutions"]):
        fronts = row["fronts"]
        t = [v[0] for v in row["scalars"]]
        cutoff = fronts["late_start_s"]
        require(len(t) == len(points) == len(row["source_gate"])
                and abs(max(t)*0.9 - cutoff) < max(t)*1e-6 and fronts["graph_speed_mm_s"] > 0,
                "Field does not match the part or terminal time")
        weld = 0
        for line in fronts["meetings"]:
            corners = faces[line["triangle"]]
            gates = {row["source_gate"][k] for k in corners}
            require(len(set(line["gates"])) == 2 and gates.issuperset(line["gates"]),
                    f"Missing gate identity on meeting line G{i}")
            weld += math.dist(*line["endpoints_mm"])
        require(math.isclose(weld, row["metrics"]["weld_length_mm"], rel_tol=1e-5, abs_tol=1e-6),
                f"Meeting line length differs from the recorded segments G{i}")
        late = 0
        for tri in faces:
            a, b, c = sorted(t[k] for k in tri)
            if c <= cutoff:
                continue
            # Clip the triangle against the time contour. Coordinates are in mm.
            x, y, z = (points[k] for k in tri)
            p, q, r = math.dist(x,y), math.dist(y,z), math.dist(z,x)
            s = 0.5 * (p+q+r)
            area = math.sqrt(max(0, s*(s-p)*(s-q)*(s-r)))
            if a >= cutoff:
                late += area
            elif b < cutoff:
                late += area * (c-cutoff)**2 / ((c-a)*(c-b))
            else:
                late += area * (1-(cutoff-a)**2 / ((b-a)*(c-a)))
        zones = fronts["vent_review"]
        require(zones and all(z["point_mm"] == points[z["last_vertex"]] and
                z["arrival_s"] == t[z["last_vertex"]] > cutoff and z["area_mm2"] > 0 for z in zones)
                and max(z["arrival_s"] for z in zones) == max(t)
                and math.isclose(late, sum(z["area_mm2"] for z in zones), rel_tol=2e-4, abs_tol=1e-4),
                f"Terminal areas or points do not follow the arrival field G{i}")
    result = job["solutions"][job["layout"]["selected"]]
    return {"meeting_length_mm": result["metrics"]["weld_length_mm"],
            "meeting_segments": len(result["fronts"]["meetings"]),
            "late_zones": result["fronts"]["vent_review"]}


def verify(path):
    path = Path(path)
    thermal = json.loads(path.read_text())
    source = thermal["source_step_sha256"]
    prefix = path.name[:-len("_thermal.json")]
    pages, rendered = read_report(path.with_name(prefix + "_mold_review.pdf"))
    gates = thermal["gate_selected"]
    suffix = 3 if gates else 1
    pins = thermal["ejection"]["ejector_pins"]
    require(len(pages) == suffix + max(1, (len(pins) + 8) // 9), "Wrong PDF page count")
    require(all("\ufffd" not in text and thermal["design_mesh_sha256"][:16] in text and
                thermal["part_id"][:40] in text for text in pages), "Missing PDF identity")
    packing, layout = thermal["packing"], thermal["cooling_layout"]
    require(packing["sink_layout"] == layout, "Inconsistent cooling selection")
    cycle = packing[layout]["total_cycle_s"]
    comparison = thermal["warpage"]
    for value in ["材料温度", "成型周期与质量评估", "横向收缩", f"{cycle:.2f} s",
                  f"{packing['max_sink_mark_mm']:.3f} mm", f"{comparison['max_warpage_mm']:.3f} mm",
                  "已核对源 STEP" if source else "网格重建"]:
        require(value in pages[0], f"Missing value on overview page ({value})")
    pin_table = "\n".join(pages[suffix:])
    for pin in pins:
        for value in [f"E{pin['pin_id']:02d}", f"{pin['load_n']:.2f}", f"{pin['stress_mpa']:.2f}"]:
            require(value in pin_table, f"Ejector table is missing {value}")
    if gates:
        job = json.loads(path.with_name(prefix + "_fill.json").read_text())
        front_review(job)
        fronts = job["solutions"][job["layout"]["selected"]]["fronts"]
        require("汇合线与排气位置复核" in pages[2] and "未求解气体压力" in pages[2],
                "Missing vent review or method limitation")
        for index, zone in enumerate(fronts["vent_review"][:12], 1):
            require(f"V{index}" in pages[2] and f"{zone['area_mm2']:.2f}" in pages[2]
                    and f"{zone['arrival_s']:.4f}" in pages[2]
                    and all(f"{p:.3f}" in pages[2] for p in zone["point_mm"]),
                    f"Vent candidate V{index} is missing from the review")
        require("立方厘米" in pages[1] and "焊接线" in pages[1], "Incomplete gate header")
        for row in job["solutions"]:
            m = row["metrics"]
            for value in [f"G{m['candidate']}", f"{m['arrival_max_s']:.3f}", f"{m['piece_cny']:.2f}"]:
                require(value in pages[1], f"Missing gate estimate ({value})")
        for point in thermal["mold_inputs"]["feed"]["gates"]:
            for component in point["point_mm"]:
                require(f"{component:.3f}" in pages[1], f"Missing gate position {component}")
        require(f"{job['amortized_unit_cny']:.2f}" in pages[0], "Wrong per-piece cost")
    return {"pages": len(pages), "rendered": rendered, "pins": len(pins), "source_step": bool(source)}


if __name__ == "__main__":
    import sys
    for item in sys.argv[1:]:
        print(verify(item))
