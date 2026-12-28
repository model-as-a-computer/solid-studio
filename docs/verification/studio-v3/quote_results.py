"""Check the actual desktop text and pixels against a separate stdio session."""
from hashlib import sha256
import json
from pathlib import Path
import runpy
import struct


LABELS = {"fdm":"FDM", "mold":"注塑", "cnc":"CNC", "sla":"SLA", "sls_mjf":"SLS/MJF"}


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def number(value):
    return "待估" if value is None else f"{value:,.2f}"


def difference(value):
    if value is None:
        return "—"
    if value == 0:
        return "0.00"
    return ("+" if value > 0 else "−") + number(abs(value))


def check_table(ctrl, member, index, count):
    study = member["study"]
    part = study["part_id"]
    current = study["assigned"]
    role = study["budget_basis"]
    flat = role == "unavailable"
    if flat:
        basis, status = "缺少厚度", "缺少厚度"
    elif role == "solid_stock":
        basis, status = "方坯参考", "需修复"
    elif current == "standard_hardware":
        basis, status = "外购件试算", "外购中"
    else:
        basis, status = "零件估价", "待复核"
    text = {k:v["label"] for k,v in ctrl.items()}
    require(text["lbl_quote_title"] == f"{index} / {count}    {part}"
            and text["quote_quantity"] == str(study["batch_qty"]) == "200"
            and text["lbl_quote_basis"] == basis and bool(text["lbl_quote_note"])
            and ctrl["quote_copy"]["disabled"] == flat
            and ctrl["quote_next"]["disabled"] == (count == 1)
            and ctrl["quote_prev"]["disabled"] == (count == 1),
            "Incorrect part, quantity, basis or copy permission for " + part)
    dims, assignment = text["lbl_quote_size"].split(" mm   ·   当前 ")
    sizes = [float(x) for x in dims.split(" × ")]
    require(len(sizes) == 3 and all(abs(a-b) <= .006 for a,b in zip(sizes,member["size_mm"]))
            and assignment == LABELS.get(current,"外购")+"   ·   项目批量 200",
            "Incorrect dimensions or allocation for " + part)
    rows = {r["process"]:r for r in study["processes"]}
    require(rows.keys() == LABELS.keys(), "Incomplete engine study")
    for key,label in LABELS.items():
        trial = rows[key]
        prefix = "q_"+key.removesuffix("_mjf")+"_"
        state = status
        if status == "待复核" and trial["geometry_block"]:
            require("超出" in trial["geometry_block"], "Unexpected geometry refusal for " + part)
            state = "超尺寸"
        expected = dict(proc=label, unit=number(trial["unit_cost_cny"]), lot=number(trial["batch_cost_cny"]),
                        tool=number(trial["tooling_included_cny"]) if key=="mold" else "—",
                        delta=difference(trial["difference_per_piece_cny"]), state=state)
        for field, value in expected.items():
            require(text[prefix+field] == value,
                    f"{part} {key} {field} displayed {text[prefix+field]!r}, expected {value!r}")



def plate_basis(trials, mcp):
    """Audit the plate example with decimal arithmetic, independent of the production pricing code.

    These assumptions are specific to the initial, unsliced 52 x 44 x 11 mm fixture. Do not
    price arbitrary CAD with this check. The displayed prices always come from recorded trials.
    """
    from decimal import Decimal as D, ROUND_HALF_UP

    def rounded(value, places=2):
        return value.quantize(D(1).scaleb(-places), rounding=ROUND_HALF_UP)

    def money(amount):
        return f"¥{amount:,.2f}"

    def number(key):
        return D(str(metrics[key]))

    part = mcp["exchanges"][trials[0]["rpc"] - 3]["result"]["part"]
    metrics = part["metrics"]
    require(part["part_id"] == "coupling" and metrics["bbox_size_mm"] == [52, 44, 11]
            and len(trials) == 4 and all(t["mesh_sha256"] == metrics["mesh_sha256"] for t in trials),
            "Expected the unmodified millimetre plate for the quotation audit")
    volume = number("volume_cm3")
    area = number("surface_area_cm2")
    x, y, z = map(D, metrics["bbox_size_mm"])

    # Print usage before confirmation. The saved FDM/SLA proofs use separate measured quantities.
    grams = volume * D(".42") * D("1.27")
    minutes = volume * D("1.28") + area * D(".14")
    filament = grams * D(".165")
    base_fdm = rounded(rounded(filament + minutes * D(".24")), 1)
    base_sla = rounded(rounded(10 + volume * D(".78") + area * D(".06")), 1)
    base_sls = rounded(14 + volume * D(".44") + area * D(".05"), 1)

    # Five-axis aluminium estimate. Add 3 mm on every side and allow one setup.
    stock = (x + 6) * (y + 6) * (z + 6) / 1000
    elapsed = (6 + (stock - volume) * D(".11") + area * D(".045")) * D(".88") + D("2.5")
    base_cnc = rounded(stock * D(".14") + elapsed * D("3.15") + 16)
    bases = dict(fdm=base_fdm, sla=base_sla, sls_mjf=base_sls, cnc=base_cnc)
    assumptions = {
        "fdm": ("PETG-CF", f"按实体体积的 42% 估算用料，约 {grams:.2f} g。耗材 ¥165/kg，机时约 {minutes:.2f} 分钟，按 ¥0.24/分钟计。确认切片后再按实际用量核价。"),
        "sla": ("光敏树脂", f"按实体 {volume:.2f} cm³ 和表面积 {area:.2f} cm² 估算。起算 ¥10，加 ¥0.78/cm³ 和 ¥0.06/cm²。确认分层后再核对树脂用量。"),
        "sls_mjf": ("PA12-GF", f"按实体 {volume:.2f} cm³ 和表面积 {area:.2f} cm² 估算。起算 ¥14，加 ¥0.44/cm³ 和 ¥0.05/cm²。"),
        "cnc": ("6061-T6 · 五轴", f"各面留 3 mm，毛坯 {stock:.2f} cm³，按 ¥0.14/cm³ 计。机时约 {elapsed:.2f} 分钟，按 ¥3.15/分钟计。一次装夹 ¥16。"),
    }

    # A single cavity with sliders and conformal cooling. The life is an estimating assumption.
    tool_core = rounded(16000 + max(x,y,z) * 95 + area * 12, 0)
    cooled = tool_core + 2800
    slide = rounded(cooled * D(".24"), 0)
    tool = cooled + slide
    material = volume * D("1.16") * D(".0285")
    process = 4 + volume * D(".12")
    piece = rounded(material + process, 6)
    basis = {}
    for t in trials:
        study = t["study"]
        n = study["batch_qty"]
        factor = D({20:"1.00", 200:"0.94", 2000:"0.84", 5000:"0.74"}[n])
        sets = (n + 2999) // 3000
        details = {}
        for row in study["processes"]:
            key = row["process"]
            if key == "mold":
                paid = tool * sets
                unit = rounded(piece + paid / n)
                label = "PC/ABS · 7075 铝模"
                note = (f"单腔模按每套 3,000 件估算，本批需 {sets} 套。每套包括模体 ¥{tool_core:,}、"
                        f"随形冷却 ¥2,800 和滑块 ¥{slide:,}。材料与成形费合计约 ¥{piece:.4f}/件。")
                calculation = f"¥{piece:.4f} + {money(paid)} ÷ {n:,} ≈ {money(unit)}/件"
            else:
                paid = D(0)
                unit = rounded(bases[key] * factor)
                label, note = assumptions[key]
                calculation = f"{money(bases[key])} × {factor:.0%} ≈ {money(unit)}/件"
            total = unit * n
            require((unit, total, paid) == tuple(D(str(row[f])) for f in
                    ("unit_cost_cny", "batch_cost_cny", "tooling_included_cny")),
                    f"Independent plate estimate differs for {key} at {n} pieces")
            details[key] = dict(label=label, note=note, calculation=calculation,
                                batch=f"{money(unit)} × {n:,} 件 = {money(total)}")
        basis[str(n)] = details
    require(set(basis)=={"20","200","2000","5000"}, "Missing volume tier")
    return basis


def check(data, folder, groups, designs, mcp, snapshot, zip_sha):
    """Attach a checked desktop capture to each assembly member by ordinal, ID and mesh."""
    launches = data["launches"]
    main = {g["scene"] for g in groups}
    extra = {f"sample{i}" for i in range(1,9)}
    require(launches.keys() == main | extra and len(main) == len(groups) == 4
            and len(designs) == 8 and zip_sha == data["samples_sha256"], "Incomplete desktop quotes or changed samples")
    require(not any(token in json.dumps(data) for token in ("/Users/", "/private/", "/tmp/", "solid-jit-")),
            "Private path in quotation evidence")
    for field, name in [("audit","quote_audit"), ("capture","regression_audit"), ("studies","member_studies")]:
        script = Path(__file__).with_name(name+".py")
        require(data[field+"_sha256"] == sha256(script.read_bytes()).hexdigest(), "Changed script " + name)
    signature = runpy.run_path(str(Path(__file__).with_name("member_studies.py")))["signature"]
    graphs = [r["result"]["assembly"] for r in mcp["exchanges"][mcp["studies_begin"]:]
              if r["tool"]=="cad_load_assembly"]
    require(len(graphs) == len(groups), "Missing imported assemblies")
    def verify(scene, members, graph):
        run = launches[scene]
        names = set()
        files = run["screens"]
        count = len(members)
        require([m["study"]["part_id"] for m in members] == [p["part_id"] for p in graph["parts"]]
                and [m["mesh_sha256"] for m in members] == [p["metrics"]["mesh_sha256"] for p in graph["parts"]],
                "Changed selection or geometry for " + scene)
        require(run["source_sha256"] == graph["loaded_source_sha256"]
                and run["snapshot"] == snapshot and run["meshes"] == signature(graph)
                and len(files) == count and [key for kind,key in run["events"] if kind=="click"] ==
                ["btn_quote"]+["quote_next"]*(count-1)+["quote_close"],
                "Stale or incomplete launch for "+scene)
        expected_steps = ["until engine","~540","!btn_quote"]
        for i,member in enumerate(members,1):
            key = f"{scene}-{i:02}"
            if i>1:
                expected_steps.append("!quote_next")
            expected_steps.extend(["~350", "@"+key])
            path = folder/(key+".png")
            require(not path.is_symlink() and path.is_file(), "Missing "+key)
            png = path.read_bytes()
            require(png.startswith(b"\x89PNG\r\n\x1a\n") and struct.unpack_from(">II",png,16)==(1440,900)
                    and sha256(png).hexdigest()==files[key]["sha256"], "Wrong quotation image "+key)
            check_table(files[key]["controls"],member,i,count)
            member["desktop"] = {"src":"quotations/"+path.name}
            names.add(path.name)
        require(run["steps"] == expected_steps+["!quote_close","~360"], "Unexpected steps for "+scene)
        return names

    ids, names = set(), set()
    for group, graph in zip(groups,graphs):
        scene = group["scene"]
        ids.add(launches[scene]["source_sha256"])
        require(launches[scene]["meshes"] == mcp["desktop_meshes"][scene], "Changed desktop mesh for " + scene)
        names.update(verify(scene, group["members"], graph))
    require(len(names) == 41 and len(ids)==4, "Missing assembly quote or changed input")
    trials = [r["result"]["assembly"] for r in mcp["exchanges"][mcp["trials_begin"]:mcp["studies_begin"]]
              if r["tool"] == "cad_load_assembly"]
    require(len(trials) == len(designs), "Missing sample import")
    samples = set()
    for i, (design, graph) in enumerate(zip(designs,trials),1):
        scene = f"sample{i}"
        unit = ("cm" if i == 7 else "mm") if design["source_format"].startswith("stl") else None
        require(launches[scene]["stl_unit"] == unit, "Wrong import scale for " + scene)
        members = [m for m in design["trials"] if m["study"]["batch_qty"] == 200]
        samples.update(verify(scene, members, graph))
    require(len(samples) == 15, "Missing example price")
    return names, samples
