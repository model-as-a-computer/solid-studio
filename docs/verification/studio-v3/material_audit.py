"""Repeat the 50-grade cooling and warpage checks over the local JIT MCP transport."""
import argparse
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[3]
CATALOG = ROOT / "engine/crates/solid-domain/src/resins.rs"
LAYOUTS = ("straight", "conformal")
sys.path.insert(0, str(ROOT / "tools"))
from review_evidence import run_hashes


def require(ok, text):
    if not ok:
        raise ValueError(text)


def water_balance(cycle, layout, inlet, flow):
    """Read the channels directly, independently of the reported residual."""
    variant = cycle[layout]
    loops = variant["channels"]
    diameter = 8.0 if layout == "straight" else 6.5
    require(len(loops) == 2 and all(loop["diameter_mm"] == diameter for loop in loops), "Water circuit size")
    top, bottom = (loop["points"] for loop in loops)
    require(variant["coolant_inlet_c"] == inlet and cycle["coolant_flow_lpm"] == flow
            and abs(top[0]["temp_c"] - inlet) < 1e-4
            and top[-1]["temp_c"] == bottom[0]["temp_c"], "Discontinuous water circuit")
    outlet = bottom[-1]["temp_c"]
    require(abs(variant["coolant_outlet_c"] - outlet) <= 0.00052, "Reported outlet disagrees with channel")
    mass_flow = 0.996 * flow / 60
    re_water = 4 * mass_flow / (math.pi * 0.00085 * diameter / 1000)
    require(abs(variant["coolant_reynolds"] - re_water) <= 0.005001
            and variant["turbulent_flow"] == (re_water >= 4000), "Hydraulic regime")
    seconds = variant["cooling_time_s"]
    heat = variant["thermal"]["heat_to_water_j"]
    observed = mass_flow * 4182 * (outlet - inlet) * seconds
    # Public durations are rounded to 0.01 seconds, channel temperatures to f32.
    tolerance = mass_flow * 4182 * (abs(outlet - inlet) * 0.005001 + 0.00003 * (seconds + 0.005001))
    require(math.isfinite(observed) and abs(heat - observed) <= tolerance, "Water energy does not match outlet")
    return {"inlet_c": inlet, "flow_lpm": flow, "diameter_mm": diameter, "outlet_c": outlet,
            "reynolds": variant["coolant_reynolds"], "cooling_s": seconds, "heat_j": heat,
            "recomputed_heat_j": observed, "roundoff_bound_j": tolerance}


def boundary_cases(tool, call):
    probes = {}
    for name, inlet, flow in (("baseline", 22, 6), ("cool", 12, 6), ("warm", 38, 6),
                              ("slow", 22, 1), ("fast", 22, 12)):
        cycle = tool("mold_simulate_packing_cooling", "pc_abs", batch_qty=247,
                     coolant_inlet_c=inlet, coolant_flow_lpm=flow, packing_pressure_mpa=65)
        require(not cycle["openfoam_native_ran"] and cycle["solver_backend"] == "rust_fvm_3d_tool_paths",
                "Incorrect attribution of thermal model")
        probes[name] = {layout: water_balance(cycle, layout, inlet, flow) for layout in LAYOUTS}
    for layout in LAYOUTS:
        duration = lambda k: probes[k][layout]["cooling_s"]
        require(duration("cool") < duration("baseline") < duration("warm")
                and duration("fast") < duration("baseline") < duration("slow"),
                f"Unexpected water response for {layout}")
    rejected = {}
    for key, value, expected in (("coolant_inlet_c", 91, "Coolant inlet"),
                                 ("coolant_flow_lpm", 0, "Coolant flow"),
                                 ("packing_pressure_mpa", 161, "Packing pressure"),
                                 ("run_openfoam", True, "Native OpenFOAM CHT execution is unavailable")):
        error = call(key, value)
        require(expected in error, f"Missing refusal of invalid or unavailable control {key}")
        rejected[key] = value
    return {"material": "pc_abs", "cases": probes, "refused": rejected,
            "native_cht": False, "measured_calibration": False}


def inspect_layout(grade, layout, cycle, warp):
    variant, thermal = cycle[layout], warp["thermal"]
    name = grade + " " + layout
    require(warp["material_id"] == grade and warp["cooling_layout"] == layout, name)
    require(variant["thermal"] == thermal, f"{name} used a different temperature field")
    require(math.isclose(thermal["volume_mm3"], 51200) and math.isclose(thermal["mesh_volume_mm3"], 51200),
            f"{name} changed the 160 × 80 × 4 mm test plate")
    require(variant["center_temperature_c"] <= variant["ejection_temperature_c"], f"{name} still hot")
    total = variant["after_pack_s"] + sum(cycle[k] for k in ("gate_freeze_time_s", "fill_time_s", "open_close_s"))
    require(abs(total - variant["total_cycle_s"]) < 1e-6, f"{name} cycle accounting")
    a, b, c = (thermal[k] for k in ("heat_from_polymer_j", "heat_from_tool_j", "heat_to_water_j"))
    residual = abs(a + b - c) / max(abs(a), abs(c), 1e-10)
    require(a > 0 and c > 0 and residual < 1e-7 and thermal["relative_energy_error"] < 1e-7,
            f"{name} thermal energy balance")
    ccx = warp["calculix_comparison"]
    require(warp["pcg_residual"] <= 1e-5 and ccx and
            ccx["nodes_checked"] == warp["node_count"] > 0 and
            0 <= ccx["max_vector_error_mm"] <= ccx["comparison_limit_mm"], f"{name} finite element cross-check")
    return {
        "water": water_balance(cycle, layout, 22, 6),
        "cycle_s": variant["total_cycle_s"], "wall_delta_c": variant["mold_wall_delta_c"],
        "warpage_mm": warp["max_warpage_mm"], "flatness_error_mm": warp["flatness_error_mm"],
        "within_limit": warp["pass"], "reported_energy_residual": thermal["relative_energy_error"],
        "heat_j": {"polymer": a, "tool": b, "water": c}, "cells": thermal["active_cells"],
        "pcg_residual": warp["pcg_residual"], "calculix": ccx,
    }


def experiment(proc, transcript, fixtures):
    serial = 0

    def call(method, params):
        nonlocal serial
        serial += 1
        record = dict(jsonrpc="2.0", id=serial, method=method, params=params)
        print(json.dumps(record), file=proc.stdin, flush=True)
        response = json.loads(proc.stdout.readline())
        require(response.get("id") == serial and "result" in response, str(response)[:200])
        return response["result"]

    def tool(name, grade, **options):
        args = dict(mesh_path=str(mesh), part_id="plate", material_id=grade, **options)
        reply = call("tools/call", {"name": name, "arguments": args})
        if reply.get("isError"):
            error = reply["content"][0]["text"]
            if name == "mold_simulate_packing_cooling" and grade + " lacks suitable injection thermal" in error:
                return None
            raise ValueError(error)
        return reply["structuredContent"]

    call("initialize", {"protocolVersion": "2024-11-05", "capabilities": {},
                        "clientInfo": {"name": "Studio material audit", "version": "1"}})
    workspace = re.search(r"^Workspace (.*)$", transcript.read_text(), re.M)
    require(workspace, "No isolated MCP workspace")
    root = Path(workspace[1]).resolve()
    require(root.is_relative_to(transcript.parent.resolve()) and root.name == "workspace",
            "Unexpected material audit workspace")
    mesh = root / "qa/plate.stl"
    mesh.parent.mkdir(exist_ok=True)
    fixtures["write_mesh"](mesh, fixtures["box"](0, 0, 0, 160, 80, 4))
    names = re.findall(r'ResinMaterialSpec\s*\{\s*id:\s*"([^"]+)"', CATALOG.read_text())
    require(len(names) == len(set(names)) == 50, "Unexpected material catalog")
    results, unknown = {}, []
    for i, grade in enumerate(names, 1):
        cycle = tool("mold_simulate_packing_cooling", grade, batch_qty=247)
        if cycle is None:
            unknown.append(grade)
            print(i, grade, "insufficient injection data", flush=True)
            continue
        require(cycle["batch_qty"] == 247 and cycle["material_id"] == grade and not cycle["openfoam_native_ran"]
                and abs(cycle["wall_mean_mm"] - 4) < 1e-7, grade)
        result = {"gate_freeze_s": cycle["gate_freeze_time_s"]}
        for layout in LAYOUTS:
            warp = tool("mold_simulate_warpage_fea", grade, cooling_layout=layout, run_calculix=True)
            result[layout] = inspect_layout(grade, layout, cycle, warp)
        pin = tool("mold_verify_undercut_ejector", grade, pin_diameter_mm=6.)
        require(pin["material_id"] == grade, f"{grade} mismatched ejection model")
        result.update(ejection_pass=pin["ejection_pass"], whitening_risks=pin["whitening_risk_count"])
        results[grade] = result
        print(i, grade, "checked", flush=True)
    require(len(results) == 38 and len(unknown) == 12, "Unexpected thermal coverage")
    def refusal(key, value):
        args = {"mesh_path": str(mesh), "part_id": "plate", "material_id": "pc_abs", key: value}
        answer = call("tools/call", {"name": "mold_simulate_packing_cooling", "arguments": args})
        require(answer.get("isError"), "Missing error for " + key)
        return answer["content"][0]["text"]

    boundary = boundary_cases(tool, refusal)
    for layout in LAYOUTS:
        require(boundary["cases"]["baseline"][layout] == results["pc_abs"][layout]["water"],
                "Explicit cooling controls and defaults disagree")
    return {
        "water_boundary": boundary,
        "fixture": {"size_mm": [160,80,4], "sha256": sha256(mesh.read_bytes()).hexdigest(), "batch":247},
        "catalog_sha256": sha256(CATALOG.read_bytes()).hexdigest(), "requests_including_initialize": serial,
        "insufficient_injection_data": unknown, "measured": results,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    fixtures = runpy.run_path(str(ROOT / "docs/review/studio-v3/fixtures.py"))
    with tempfile.TemporaryDirectory() as folder:
        cmd = [sys.executable, "-B", str(ROOT / "tools/solid-jit.py"), "--headless", "--mcp",
               "--offline", "--strict", "--keep"]
        transcript = Path(folder) / "mcp.log"
        with transcript.open("w") as log:
            with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log,
                                  env={**os.environ, "TMPDIR": folder}, text=True, encoding="utf-8") as proc:
                try:
                    data = experiment(proc, transcript, fixtures)
                finally:
                    proc.stdin.close()
                    code = proc.wait(timeout=180)
                    log.flush()
                    if code:
                        print(transcript.read_text()[-1500:], file=sys.stderr)
                require(code == 0, f"JIT driver exited with code {code}")
        data.update(run_hashes([transcript], __file__))
    with args.out.open("x", encoding="utf-8") as dest:
        json.dump(data, dest, indent=2, allow_nan=False)
        dest.write("\n")


if __name__ == "__main__":
    main()
