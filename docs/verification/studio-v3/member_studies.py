"""Replay the initial geometry of each desktop assembly without saving any private CAD to the report."""
from hashlib import sha256
import json
import math
from pathlib import Path
import shutil
import struct


# Keep the adjacent STEP loads. The four IDs in the first STEP also exist in the next one.
ASSEMBLIES = [
    ("robot", "Adora Nano", "adora_nano.urdf", "urdf", 28, "f33f1c2908d40f06377b1de23ac08a485fee9d7ea5a46e5dde95b1c503feae3e"),
    ("electronics", "电子外壳", "e04.step", "step", 4, "609a7a815e7615b3d3eeba1088997578045ea47b62b6f5d5676cd3d8fc594822"),
    ("mixed", "混合工艺装配", "mixed.step", "step", 6, "03969a4d4975fb96a235fa7c94ef972a96584a649a4ddf576b7a0b2b0fd52c96"),
    ("mechanical", "机械支架", "bearing.stl", "stl", 3, "5f7f0aa92ced88ed184afcee9ded9a5b648f97745269a133235d574e682b5865"),
]
ROUTES = ["fdm", "mold", "cnc", "sla", "sls_mjf"]


def require(ok, text):
    if not ok:
        raise ValueError(text)


def mesh_identities(graph):
    parts = graph["parts"]
    ids = {p["part_id"]:p["metrics"]["mesh_sha256"] for p in parts}
    require(len(ids) == len(parts) and all(ids.values()), "Repeated ID or missing mesh")
    return ids


def signature(graph):
    rows = mesh_identities(graph)
    return sha256(json.dumps(rows, sort_keys=True, separators=(",",":")).encode()).hexdigest()


def check_vertices(folder, graph):
    """Validate imported positions, count and identity without retaining the raw coordinates."""
    for part in graph["parts"]:
        path = Path(part["meshbin_path"])
        count = part["metrics"]["tri_count"]
        require(0 < count <= 2_000_000 and path.resolve().is_relative_to(folder.resolve())
                and not path.is_symlink() and path.is_file() and path.stat().st_size == 12 + count * 72,
                "Unexpected assembly mesh")
        with path.open("rb") as stream:
            require(struct.unpack("<4sII",stream.read(12)) == (b"SM3D",2,count), "Invalid assembly cache")
            h = sha256()
            for chunk in iter(lambda: stream.read(4096 * 72), b""):
                h.update(b"".join(chunk[i:i+12] for i in range(0,len(chunk),24)))
            require(h.hexdigest() == part["metrics"]["mesh_sha256"], "Stored vertices differ from import")


def replay(tool, base, original):
    """Use ordinary files in this run's workspace. Compare against a separate desktop import."""
    folder = base / "assemblies"
    folder.mkdir()
    reference = original / "refs/adora-nano/adora_nano"
    assets = reference / "meshes"
    require(assets.resolve().is_relative_to(original.resolve()) and assets.is_dir()
            and not assets.is_symlink() and all(not p.is_symlink() and (p.is_dir() or p.is_file())
            for p in assets.rglob("*")), "Unexpected robot fixture tree")
    shutil.copytree(assets,folder/"meshes",symlinks=True)
    cache = {}
    for name in (original / "out/v2_cache/engine").glob("*/*/assembly_graph.json"):
        if name.resolve().is_relative_to(original.resolve()) and name.is_file() and not name.is_symlink():
            graph = json.loads(name.read_bytes())
            key = graph["loaded_source_sha256"]
            if any(key == row[-1] and Path(graph["source_path"]).name == row[2] for row in ASSEMBLIES):
                cache.setdefault(key,set()).add(signature(graph))

    matched = {}
    for key, _, name, _, count, expected in ASSEMBLIES:
        source = (reference if key == "robot" else original/"qa") / name
        require(source.resolve().is_relative_to(original.resolve()) and source.is_file() and not source.is_symlink(),
                "Unexpected reference input " + name)
        dest = folder/name
        shutil.copyfile(source,dest)
        output = folder/key
        loaded = tool("cad_load_assembly", path=dest, out_dir=output, batch_qty=200, stl_unit_mm=1)["assembly"]
        require(loaded["loaded_source_sha256"] == expected and len(loaded["parts"]) == count
                and signature(loaded) in cache.get(expected, ()), "Different desktop and MCP imports for " + name)
        check_vertices(output, loaded)
        matched[key] = signature(loaded)
        tool("project_status")
        for part in loaded["parts"]:
            tool("node_explore_options", part_id=part["part_id"], batch_qty=200)
        tool("project_status")
    return matched


def check_member(part, resp, call):
    member = part["part_id"]
    trial, raw = resp["study"], resp["part"]
    metrics = part["metrics"]
    options = {o["process"]:o for o in part["options"]}
    routes = {r["process"]:r for r in trial["processes"]}
    require(call["arguments"] == {"part_id":member, "batch_qty":200}
            and trial["batch_qty"] == resp["batch_qty"] == 200
            and raw["part_id"] == trial["part_id"] == member
            and trial["assignment_members"] == [member] and not trial["shared_tooling"]
            and raw["assigned_process"] == trial["assigned"] == part["assigned_process"]
            and raw["decision_state"] == part["decision_state"] == "pending"
            and raw["metrics"] == metrics and raw["options"] == part["options"]
            and trial["display_name"] == part["display_name"]
            and len(trial["processes"]) == 5 and set(routes) == set(ROUTES), "Changed selected member " + member)
    dims = metrics["bbox_size_mm"]
    closed = metrics["is_watertight"]
    flat = member == "screen_surface"
    require(all(math.isfinite(v) and 0 <= v < 10000 for v in dims)
            and (dims[2] == 0 if flat else all(v > 0 for v in dims)), "Invalid size")
    if closed:
        require(trial["budget_basis"] == "member" and not metrics["boundary_edges"]
                and 0 < metrics["volume_cm3"] == trial["estimated_volume_cm3"]
                and options[trial["assigned"]]["unit_cost_cny"] > 0, "Invalid part estimate " + member)
    elif flat:
        require([round(n,2) for n in dims] == [144.7,256,0] and metrics["boundary_edges"] == 4
                and trial["budget_basis"] == "unavailable" and trial["estimated_volume_cm3"] is None
                and not options and "厚度" in trial["note"], "A flat display surface cannot be priced")
    else:
        require(trial["budget_basis"] == "solid_stock" and metrics["boundary_edges"] > 0
                and not options and math.isclose(trial["estimated_volume_cm3"], math.prod(dims)/1000, rel_tol=1e-12)
                and "方坯" in trial["note"], "Open mesh priced as solid " + member)
    for kind, row in routes.items():
        price = row["unit_cost_cny"]
        tool = row["tooling_included_cny"]
        delta = row["difference_per_piece_cny"]
        require(row["next_check"] and row["assigned"] == (kind==trial["assigned"]), "Incomplete study " + member)
        if flat:
            require(price is None and tool is None and row["batch_cost_cny"] is None,
                    "Missing thickness must leave prices blank for " + kind)
        else:
            require(price > 0 and (tool > 0 if kind=="mold" else tool==0)
                    and row["batch_cost_cny"] == round(price*200,2), "Incomplete price " + member + " " + kind)
        if closed:
            base = options[trial["assigned"]]["unit_cost_cny"]
            require(price == options[kind]["unit_cost_cny"] and tool == options[kind]["tooling_cost_cny"]
                    and delta == round(price-base,2) and row["geometry_block"] is None,
                    "Unexpected price or capacity issue for " + member + " " + kind)
        else:
            require(delta is None and row["geometry_block"] == member+": expected a closed solid",
                    "Unqualified mesh could enter manufacturing " + member)
    return dict(study=trial, size_mm=dims, mesh_sha256=metrics["mesh_sha256"],
                edges=metrics["boundary_edges"], rpc=call["id"])


def check(data):
    """Verify each route on every member and verify that the what-if reads left the project unchanged."""
    observations, groups = [], []
    calls = data["exchanges"]
    index = data["studies_begin"]

    def take(name, dotted):
        nonlocal index
        record = calls[index]
        require(record["id"] == index+3 and record["tool"] == name and record["rejected"] is False,
                "Unexpected assembly call at " + str(index+3))
        index += 1
        item = record["result"]
        value = item
        for key in dotted.split("."):
            value = value[key]
        observations.append([dotted,value])
        return item, record

    require(set(data["desktop_meshes"]) == {d[0] for d in ASSEMBLIES}, "Missing desktop reference")
    for scene, title, name, kind, count, digest in ASSEMBLIES:
        response, call = take("cad_load_assembly", "assembly.assembly_name")
        graph = response["assembly"]
        require(call["arguments"]["path"].endswith("/"+name)
                and call["arguments"]["batch_qty"] == graph["batch_qty"] == 200
                and call["arguments"]["stl_unit_mm"] == 1 and graph["source_format"] == kind
                and graph["source_path"] == call["arguments"]["path"]
                and graph["loaded_source_sha256"] == digest
                and signature(graph) == data["desktop_meshes"][scene]
                and len(graph["parts"]) == count == graph["rollup"]["pending_parts"],
                "Unexpected assembly " + name)
        before = take("project_status","status.batch_volume")[0]["status"]
        members = []
        for part in graph["parts"]:
            result, entry = take("node_explore_options","part.part_id")
            members.append(check_member(part, result, entry))
        after = take("project_status","status.delivery_stale")[0]["status"]
        open_ids = {p["study"]["part_id"] for p in members if p["edges"]}
        require(before == after and after["open"] and after["batch_volume"] == 200 and after["delivery_stale"]
                and after["unit_tco_cny"] == (None if open_ids else graph["rollup"]["total_unit_cost_cny"])
                and open_ids == set(graph["rollup"].get("unpriced_part_ids",[])),
                "Changed project, batch or incomplete quote for " + name)
        if scene == "robot":
            require(len(open_ids)==24 and {p["study"]["part_id"] for p in members if not p["edges"]} ==
                    {s+"_finger_"+f for s in ("left","right") for f in ("a","b")}, "Unexpected robot mesh list")
        else:
            require(not open_ids, "Unexpected reference geometry issue")
        purchases = [m["study"]["part_id"] for m in members if m["study"]["assigned"]=="standard_hardware"]
        require(purchases == (["part_006"] if scene=="mixed" else []), "Lost procurement state in " + name)
        groups.append(dict(scene=scene, title=title, file=name, members=members))

    def by_id(group):
        return {m["study"]["part_id"]:m for m in group["members"]}

    shell = by_id(groups[1])
    mixed = by_id(groups[2])
    require(len(shell.keys() & mixed.keys()) == 4 and all(
        shell[p]["mesh_sha256"] != mixed[p]["mesh_sha256"]
        and shell[p]["study"]["processes"] != mixed[p]["study"]["processes"] for p in shell),
        "A repeated STEP ID shadowed a member")
    require(index == len(calls), "Unexpected calls after the member comparison")
    return observations, groups
