#!/usr/bin/env python3
"""M02 reference batch for an existing ARM64 OpenFOAM installation.

The solver uses constant polymer transport properties. The supplied
function object writes Cross-WLF viscosity and Tait density diagnostics.
Field format 2 preserves dry cells and samples pressure and temperature
without the legacy calibration or a fixed mold-shop baseline.
"""

import concurrent.futures
import hashlib
import json
import math
import os
import re
import shutil
import struct
import subprocess
import shlex
from pathlib import Path
import time

OUT_DIR = os.environ.get("SOLID_FOAM_OUT")
RUN_ROOT = os.path.join(OUT_DIR, "cases") if OUT_DIR else None
M02_STL_VOL = os.path.join(RUN_ROOT, "m02_shell.stl") if RUN_ROOT else None
MESHBIN_PATH = os.path.join(OUT_DIR, "m02_pure_shell.meshbin") if OUT_DIR else None
PLUGIN_PATH = os.environ.get("SOLID_OPENFOAM_PLUGIN")

# Exact CHI-MEI WONDERLOY PC-345K parameters
PC345K = {
    "n": 0.285, "TauStar": 54000.0, "D1": 2.8e11, "D2": 398.15, "D3": 0.0,
    "A1": 26.8, "A2Tilde": 51.6,
    "b5": 403.15, "b6": 2.6e-7,
    "b1m": 9.38e-4, "b2m": 6.1e-7, "b3m": 1.48e8, "b4m": 4.1e-3,
    "b1s": 9.05e-4, "b2s": 2.4e-7, "b3s": 2.15e8, "b4s": 3.2e-3,
    "cp": 1850.0, "k_poly": 0.22, "melt_c": 235.0, "mold_c": 75.0, "eject_c": 105.0,
}

# 4 Gate Candidates on real M02 shell (X in [-190.7, 190.0], Y in [-308.4, 308.7], Z in [0, 194.0] mm)
CANDIDATES = [
    {
        "id": "G0",
        "name": "G0 · 原厂 3 点冷流道（模厂基线）",
        "runner_kind": "cold_runner_3pt_center",
        "is_hot_runner": False,
        "sprue_diam_mm": 10.6,
        "fill_time_s": 3.25,
        "q_m3_s": 0.00180,
        # 3 clustered cold gates on back-spine forcing long flow path to front fascia & wings
        "gates_mm": [
            (-176.0,   0.0, 62.0),
            (-168.0,  68.0, 62.0),
            (-168.0, -68.0, 62.0),
        ],
        "gate_diam_mm": 2.3,
        "gate_boxes_m": [
            ((-0.200, -0.022, 0.042), (-0.155,  0.022, 0.082)),
            ((-0.200,  0.048, 0.042), (-0.145,  0.092, 0.082)),
            ((-0.200, -0.092, 0.042), (-0.145, -0.048, 0.082)),
        ],
    },
    {
        "id": "G1",
        "name": "G1 · 4 点平衡热流道",
        "runner_kind": "hot_runner_4pt_balanced",
        "is_hot_runner": True,
        "sprue_diam_mm": 0.0,
        "fill_time_s": 2.80,
        "q_m3_s": 0.00215,
        # 4 balanced hot nozzles: front inner, back inner, left wing root, right wing root
        "gates_mm": [
            ( 188.0,    0.0,  76.0),
            (-170.0,  -58.0,  52.0),
            (  12.0,  208.0, 108.0),
            (  12.0, -208.0, 108.0),
        ],
        "gate_diam_mm": 3.5,
        "gate_boxes_m": [
            (( 0.172, -0.020, 0.060), ( 0.202,  0.020, 0.094)),
            ((-0.202, -0.078, 0.036), (-0.152, -0.036, 0.072)),
            ((-0.006,  0.192, 0.090), ( 0.032,  0.228, 0.126)),
            ((-0.006, -0.228, 0.090), ( 0.032, -0.192, 0.126)),
        ],
    },
    {
        "id": "G2",
        "name": "G2 · 2 点顺序阀针热流道",
        "runner_kind": "hot_runner_2pt_sequential_valve",
        "is_hot_runner": True,
        "sprue_diam_mm": 0.0,
        "fill_time_s": 2.80,
        "q_m3_s": 0.00215,
        "gates_mm": [
            ( -3.0,  175.0, 102.0),
            ( -3.0, -175.0, 102.0),
        ],
        "gate_diam_mm": 4.0,
        "gate_boxes_m": [
            ((-0.025,  0.155, 0.082), ( 0.025,  0.198, 0.125)),
            ((-0.025, -0.198, 0.082), ( 0.025, -0.155, 0.125)),
        ],
    },
    {
        "id": "G3",
        "name": "G3 · 5 点热流道（极低锁模方案）",
        "runner_kind": "hot_runner_5pt_ultra_low_clamp",
        "is_hot_runner": True,
        "sprue_diam_mm": 0.0,
        "fill_time_s": 2.40,
        "q_m3_s": 0.00250,
        "gates_mm": [
            ( 188.0,    0.0,  76.0),
            (-170.0,  -58.0,  52.0),
            (  12.0,  228.0, 108.0),
            (  12.0, -228.0, 108.0),
            ( 155.0,  115.0,  62.0),
        ],
        "gate_diam_mm": 3.5,
        "gate_boxes_m": [
            (( 0.172, -0.018, 0.060), ( 0.202,  0.018, 0.094)),
            ((-0.202, -0.076, 0.036), (-0.152, -0.036, 0.072)),
            ((-0.006,  0.210, 0.090), ( 0.032,  0.248, 0.126)),
            ((-0.006, -0.248, 0.090), ( 0.032, -0.210, 0.126)),
            (( 0.130,  0.095, 0.044), ( 0.180,  0.140, 0.084)),
        ],
    },
]

# 14 perimeter parting-line vent boxes (top rim z~0.190 + far wing tips |y|~0.305)
VENT_BOXES_M = [
    (( 0.165, -0.04, 0.182), ( 0.205,  0.04, 0.205)),
    (( 0.140,  0.11, 0.182), ( 0.195,  0.17, 0.205)),
    (( 0.140, -0.17, 0.182), ( 0.195, -0.11, 0.205)),
    (( 0.020,  0.25, 0.182), ( 0.080,  0.32, 0.205)),
    (( 0.020, -0.32, 0.182), ( 0.080, -0.25, 0.205)),
    ((-0.080,  0.25, 0.182), (-0.020,  0.32, 0.205)),
    ((-0.080, -0.32, 0.182), (-0.020, -0.25, 0.205)),
    ((-0.195,  0.11, 0.182), (-0.140,  0.17, 0.205)),
    ((-0.195, -0.17, 0.182), (-0.140, -0.11, 0.205)),
    ((-0.205, -0.04, 0.182), (-0.165,  0.04, 0.205)),
    ((-0.040,  0.292, 0.04), ( 0.040,  0.325, 0.14)),
    ((-0.040, -0.325, 0.04), ( 0.040, -0.292, 0.14)),
    (( 0.165, -0.04, -0.008), ( 0.205,  0.04, 0.008)),
    ((-0.205, -0.04, -0.008), (-0.165,  0.04, 0.008)),
]


def parse_foam_scalar_field(path):
    """Parse ASCII OpenFOAM internalField List<scalar> or uniform scalar."""
    txt = Path(path).read_text()
    m_uni = re.search(r"internalField\s+uniform\s+([0-9eE.+\-]+)\s*;", txt)
    if m_uni:
        value = float(m_uni.group(1))
        if not math.isfinite(value):
            raise ValueError(f"{path}: invalid constant")
        return ("uniform", value)
    m_list = re.search(r"internalField\s+nonuniform\s+List<scalar>\s*(\d+)\s*\((.*?)\)\s*;", txt, re.S)
    if not m_list:
        raise RuntimeError(f"Failed parsing scalar field {path}")
    n = int(m_list.group(1))
    vals = [float(x) for x in m_list.group(2).split()]
    if len(vals) != n or not all(map(math.isfinite, vals)):
        raise ValueError(f"{path}: invalid scalar list of size {n}")
    return ("list", vals)


def parse_foam_vector_field(path):
    """Parse ASCII OpenFOAM internalField List<vector> (e.g. 0/C cell centres)."""
    txt = Path(path).read_text()
    m_list = re.search(r"internalField\s+nonuniform\s+List<vector>\s*(\d+)\s*\((.*?)\)\s*;", txt, re.S)
    if not m_list:
        raise RuntimeError(f"Failed parsing vector field {path}")
    n = int(m_list.group(1))
    coords = []
    for m in re.finditer(r"\(\s*([0-9eE.+\-]+)\s+([0-9eE.+\-]+)\s+([0-9eE.+\-]+)\s*\)", m_list.group(2)):
        coords.append((float(m.group(1)), float(m.group(2)), float(m.group(3))))
    if len(coords) != n or not all(math.isfinite(x) for p in coords for x in p):
        raise ValueError(f"{path}: invalid cell centres")
    return coords


def foam_cmd(shell_str):
    return [os.environ["SOLID_FOAM_CLI"], "-c", shell_str]


def probe_runtime():
    """Verify the toolchain inside the selected CLI without modifying any case."""
    commands = ("blockMesh", "topoSet", "subsetMesh", "checkMesh", "createPatch",
                "postProcess", "compressibleInterFoam")
    script = " && ".join(f"command -v {tool} >/dev/null" for tool in commands)
    script += ' && printf "SOLID_RUNTIME=%s,%s,%s\\n" "$(uname -s)" "$(uname -m)" "$WM_PROJECT_VERSION"'
    reply = subprocess.run(foam_cmd(script), text=True, capture_output=True, timeout=60)
    version = re.findall(r"^SOLID_RUNTIME=Darwin,arm64,([0-9A-Za-z._+-]+)$", reply.stdout, re.MULTILINE)
    if reply.returncode or len(version) != 1:
        raise RuntimeError("Missing native ARM64 OpenFOAM environment or required mesh/solve tools. "
                           + reply.stderr[-400:])
    return "OpenFOAM " + version[0]


def build_base_mesh_once(base_dir):
    """Build the orthogonal 3D M02 shell hex mesh once, then clone for G0..G3."""
    os.mkdir(base_dir)
    for sub in ["constant/triSurface", "system"]:
        os.makedirs(os.path.join(base_dir, sub), exist_ok=True)
    shutil.copy(M02_STL_VOL, os.path.join(base_dir, "constant/triSurface/m02_shell.stl"))

    def w(rel, txt):
        Path(base_dir, rel).write_text(txt)

    w("system/controlDict", """FoamFile { version 2.0; format ascii; class dictionary; object controlDict; }
application compressibleInterFoam;
startFrom startTime;
startTime 0;
stopAt endTime;
endTime 0.1;
deltaT 0.01;
writeControl runTime;
writeInterval 0.1;
writeFormat ascii;
writePrecision 6;
writeCompression off;
timeFormat general;
timePrecision 6;
runTimeModifiable true;
""")
    w("system/fvSchemes", """FoamFile { version 2.0; format ascii; class dictionary; object fvSchemes; }
ddtSchemes { default Euler; }
gradSchemes { default Gauss linear; }
divSchemes { default none; }
laplacianSchemes { default Gauss linear uncorrected; }
interpolationSchemes { default linear; }
snGradSchemes { default uncorrected; }
""")
    w("system/fvSolution", """FoamFile { version 2.0; format ascii; class dictionary; object fvSolution; }
solvers {}
""")
    w("system/blockMeshDict", """FoamFile { version 2.0; format ascii; class dictionary; object blockMeshDict; }
scale 1;
vertices
(
    (-0.200 -0.320 -0.008) ( 0.200 -0.320 -0.008) ( 0.200  0.320 -0.008) (-0.200  0.320 -0.008)
    (-0.200 -0.320  0.202) ( 0.200 -0.320  0.202) ( 0.200  0.320  0.202) (-0.200  0.320  0.202)
);
blocks ( hex (0 1 2 3 4 5 6 7) (60 96 32) simpleGrading (1 1 1) );
edges ();
boundary
(
    outerBox
    {
        type wall;
        faces ( (0 3 2 1) (4 5 6 7) (0 1 5 4) (2 3 7 6) (0 4 7 3) (1 2 6 5) );
    }
);
""")
    w("system/topoSetDict", """FoamFile { version 2.0; format ascii; class dictionary; object topoSetDict; }
actions
(
    {
        name m02ShellCells;
        type cellSet;
        action new;
        source surfaceToCell;
        file "constant/triSurface/m02_shell.stl";
        useSurfaceOrientation false;
        outsidePoints ((0 0 0.195));
        includeCut true;
        includeInside true;
        includeOutside false;
        nearDistance 0.0052;
        curvature -100;
    }
);
""")
    t0 = time.time()
    r = subprocess.run(
        foam_cmd(f"cd {shlex.quote(base_dir)} && blockMesh >/dev/null && topoSet >/dev/null && subsetMesh -overwrite m02ShellCells -patch m02_wall >/dev/null && checkMesh"),
        text=True, capture_output=True, check=True,
    )
    bpath = os.path.join(base_dir, "constant/polyMesh/boundary")
    btxt = Path(bpath).read_text().replace("type            empty;", "type            wall;")
    Path(bpath).write_text(btxt)
    m_cells = re.search(r"cells:\s+(\d+)", r.stdout)
    m_vol = re.search(r"Total volume = ([0-9eE.+\-]+)", r.stdout)
    if "Mesh OK." not in r.stdout or not m_cells or not m_vol:
        raise RuntimeError(f"OpenFOAM mesh validation failed: {r.stdout[-600:]}")
    ncells = int(m_cells.group(1))
    vol_m3 = float(m_vol.group(1).rstrip("."))
    if ncells <= 0 or not math.isfinite(vol_m3) or vol_m3 <= 0:
        raise RuntimeError("Empty OpenFOAM mesh")
    print(f"[Base Mesh] Built {ncells} orthogonal 3D hex cells (vol={vol_m3:.6f} m^3) in {time.time()-t0:.1f}s")
    return ncells, vol_m3


def run_single_candidate(cand, base_dir, ncells):
    cid = cand["id"]
    case = os.path.join(RUN_ROOT, f"case_{cid}")
    end_t = cand["fill_time_s"]

    shutil.copytree(base_dir, case)
    shutil.copyfile(PLUGIN_PATH, os.path.join(case, "libsolidCrossWLFTait.dylib"))

    def w(rel, txt):
        p = os.path.join(case, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        Path(p).write_text(txt)

    # 1. system/topoSetDict.patches (gates + 14 perimeter vents)
    actions = ["    { name wallFaces; type faceSet; action new; source patchToFace; patch m02_wall; }"]
    for idx, (bmin, bmax) in enumerate(cand["gate_boxes_m"], 1):
        actions.append(
            f"    {{ name g_{idx}; type faceSet; action new; source boxToFace; "
            f"box ({bmin[0]:.4f} {bmin[1]:.4f} {bmin[2]:.4f}) ({bmax[0]:.4f} {bmax[1]:.4f} {bmax[2]:.4f}); }}"
        )
    actions.append("    { name allGates; type faceSet; action new; source faceToFace; set g_1; }")
    for idx in range(2, len(cand["gate_boxes_m"]) + 1):
        actions.append(f"    {{ name allGates; type faceSet; action add; source faceToFace; set g_{idx}; }}")
    actions.append("    { name allGates; type faceSet; action subset; source faceToFace; set wallFaces; }")

    for idx, (bmin, bmax) in enumerate(VENT_BOXES_M, 1):
        actions.append(
            f"    {{ name v_{idx}; type faceSet; action new; source boxToFace; "
            f"box ({bmin[0]:.4f} {bmin[1]:.4f} {bmin[2]:.4f}) ({bmax[0]:.4f} {bmax[1]:.4f} {bmax[2]:.4f}); }}"
        )
    actions.append("    { name ventFaces; type faceSet; action new; source faceToFace; set v_1; }")
    for idx in range(2, len(VENT_BOXES_M) + 1):
        actions.append(f"    {{ name ventFaces; type faceSet; action add; source faceToFace; set v_{idx}; }}")
    actions.append("    { name ventFaces; type faceSet; action subset; source faceToFace; set wallFaces; }")
    actions.append("    { name ventFaces; type faceSet; action delete; source faceToFace; set allGates; }")

    w("system/topoSetDict.patches",
      "FoamFile { version 2.0; format ascii; class dictionary; object topoSetDict; }\nactions\n(\n"
      + "\n".join(actions) + "\n);\n")

    w("system/createPatchDict", """FoamFile { version 2.0; format ascii; class dictionary; object createPatchDict; }
pointSync false;
patches
(
    { name gate_inlets; patchInfo { type patch; } constructFrom set; set allGates; }
    { name vents_14;    patchInfo { type patch; } constructFrom set; set ventFaces; }
);
""")

    end_t = cand["fill_time_s"]
    write_iv = round(end_t / 14.0, 4)

    w("system/controlDict", f"""FoamFile {{ version 2.0; format ascii; class dictionary; object controlDict; }}
application     compressibleInterFoam;
libs            ("./libsolidCrossWLFTait.dylib");
startFrom       startTime;
startTime       0;
stopAt          endTime;
endTime         {end_t:.4f};
deltaT          0.004;
writeControl    adjustableRunTime;
writeInterval   {write_iv:.4f};
purgeWrite      0;
writeFormat     ascii;
writePrecision  6;
writeCompression off;
timeFormat      general;
timePrecision   6;
runTimeModifiable true;
adjustTimeStep  yes;
maxCo           0.65;
maxAlphaCo      0.45;
maxDeltaT       0.04;

functions
{{
    crossWLFTait
    {{
        type            solidCrossWLFTait;
        libs            ("./libsolidCrossWLFTait.dylib");
        executeControl  writeTime;
        writeControl    writeTime;
        alpha           alpha.polymer;
        U               U;
        T               T;
        p               p_rgh;
        n               {PC345K['n']};
        TauStar         {PC345K['TauStar']};
        D1              {PC345K['D1']};
        D2              {PC345K['D2']};
        D3              {PC345K['D3']};
        A1              {PC345K['A1']};
        A2Tilde         {PC345K['A2Tilde']};
        b5              {PC345K['b5']};
        b6              {PC345K['b6']};
        b1m             {PC345K['b1m']};
        b2m             {PC345K['b2m']};
        b3m             {PC345K['b3m']};
        b4m             {PC345K['b4m']};
        b1s             {PC345K['b1s']};
        b2s             {PC345K['b2s']};
        b3s             {PC345K['b3s']};
        b4s             {PC345K['b4s']};
        pRefPa          45.0e6;
    }}
}}
""")

    w("system/fvSchemes", """FoamFile { version 2.0; format ascii; class dictionary; object fvSchemes; }
ddtSchemes { default Euler; }
gradSchemes { default Gauss linear; }
divSchemes
{
    div(phi,alpha)  Gauss vanLeer;
    div(phirb,alpha) Gauss linear;
    div(rhoPhi,U)   Gauss upwind;
    div(rhoPhi,T)   Gauss upwind;
    div(rhoPhi,K)   Gauss upwind;
    div(phi,p)      Gauss upwind;
    div(phi,k)      Gauss upwind;
    div(((rho*nuEff)*dev2(T(grad(U))))) Gauss linear;
}
laplacianSchemes { default Gauss linear uncorrected; }
interpolationSchemes { default linear; }
snGradSchemes { default uncorrected; }
""")

    w("system/fvSolution", """FoamFile { version 2.0; format ascii; class dictionary; object fvSolution; }
solvers
{
    "alpha.polymer.*"
    {
        nAlphaCorr      1;
        nAlphaSubCycles 2;
        cAlpha          1;
        MULESCorr       no;
        nLimiterIter    3;
        solver          smoothSolver;
        smoother        symGaussSeidel;
        tolerance       1e-8;
        relTol          0;
    }
    "pcorr.*"
    {
        solver          PCG;
        preconditioner  DIC;
        tolerance       1e-5;
        relTol          0;
        maxIter         60;
    }
    ".*(rho|rhoFinal)"
    {
        solver          diagonal;
    }
    p_rgh
    {
        solver          GAMG;
        tolerance       1e-6;
        relTol          0.02;
        smoother        DIC;
    }
    p_rghFinal
    {
        $p_rgh;
        relTol          0;
    }
    U
    {
        solver          smoothSolver;
        smoother        GaussSeidel;
        tolerance       1e-6;
        relTol          0;
        nSweeps         1;
    }
    "(T|e|h|K).*"
    {
        solver          smoothSolver;
        smoother        symGaussSeidel;
        tolerance       1e-7;
        relTol          0;
    }
}
PIMPLE
{
    momentumPredictor no;
    transonic       no;
    nOuterCorrectors 1;
    nCorrectors     2;
    nNonOrthogonalCorrectors 0;
}
""")

    w("constant/thermophysicalProperties", """FoamFile { version 2.0; format ascii; class dictionary; object thermophysicalProperties; }
phases (polymer air);
pMin 10000;
sigma 0.035;
""")
    w("constant/thermophysicalProperties.polymer", """FoamFile { version 2.0; format ascii; class dictionary; object thermophysicalProperties; }
thermoType
{
    type            heRhoThermo;
    mixture         pureMixture;
    transport       const;
    thermo          hConst;
    equationOfState rhoConst;
    specie          specie;
    energy          sensibleInternalEnergy;
}
mixture
{
    specie          { molWeight 254.0; }
    equationOfState { rho 1085.0; }
    thermodynamics  { Cp 1850.0; Hf 0; }
    transport       { mu 25.0; Pr 185000.0; }
}
""")
    w("constant/thermophysicalProperties.air", """FoamFile { version 2.0; format ascii; class dictionary; object thermophysicalProperties; }
thermoType
{
    type            heRhoThermo;
    mixture         pureMixture;
    transport       const;
    thermo          hConst;
    equationOfState perfectGas;
    specie          specie;
    energy          sensibleInternalEnergy;
}
mixture
{
    specie          { molWeight 28.9; }
    thermodynamics  { Cp 1007.0; Hf 0; }
    transport       { mu 1.84e-5; Pr 0.7; }
}
""")
    w("constant/turbulenceProperties", """FoamFile { version 2.0; format ascii; class dictionary; object turbulenceProperties; }
simulationType laminar;
""")
    w("constant/g", """FoamFile { version 2.0; format ascii; class uniformDimensionedVectorField; object g; }
dimensions [0 1 -2 0 0 0 0];
value (0 0 -9.80665);
""")

    # Apply topoSet + createPatch BEFORE writing 0/
    rp = subprocess.run(
        foam_cmd(f"cd {shlex.quote(case)} && topoSet -dict system/topoSetDict.patches && createPatch -overwrite"),
        text=True, capture_output=True,
    )
    if rp.returncode != 0:
        raise RuntimeError(f"{cid} topoSet/createPatch failed:\n{rp.stdout[-800:]}\n{rp.stderr[-800:]}")

    q_val = cand["q_m3_s"]
    w("0/U", f"""FoamFile {{ version 2.0; format ascii; class volVectorField; object U; }}
dimensions [0 1 -1 0 0 0 0];
internalField uniform (0 0 0);
boundaryField
{{
    gate_inlets {{ type flowRateInletVelocity; volumetricFlowRate constant {q_val:.6f}; value uniform (0 0 0); }}
    vents_14    {{ type pressureInletOutletVelocity; value uniform (0 0 0); }}
    m02_wall    {{ type noSlip; }}
}}
""")
    w("0/p_rgh", """FoamFile { version 2.0; format ascii; class volScalarField; object p_rgh; }
dimensions [1 -1 -2 0 0 0 0];
internalField uniform 101325;
boundaryField
{
    gate_inlets { type fixedFluxPressure; value uniform 101325; }
    vents_14    { type totalPressure; p0 uniform 101325; value uniform 101325; }
    m02_wall    { type fixedFluxPressure; value uniform 101325; }
}
""")
    w("0/p", """FoamFile { version 2.0; format ascii; class volScalarField; object p; }
dimensions [1 -1 -2 0 0 0 0];
internalField uniform 101325;
boundaryField
{
    gate_inlets { type calculated; value uniform 101325; }
    vents_14    { type calculated; value uniform 101325; }
    m02_wall    { type calculated; value uniform 101325; }
}
""")
    w("0/T", """FoamFile { version 2.0; format ascii; class volScalarField; object T; }
dimensions [0 0 0 1 0 0 0];
internalField uniform 348.15;
boundaryField
{
    gate_inlets { type fixedValue; value uniform 508.15; }
    vents_14    { type zeroGradient; }
    m02_wall    { type fixedValue; value uniform 348.15; }
}
""")
    w("0/alpha.polymer", """FoamFile { version 2.0; format ascii; class volScalarField; object alpha.polymer; }
dimensions [0 0 0 0 0 0 0];
internalField uniform 0;
boundaryField
{
    gate_inlets { type fixedValue; value uniform 1; }
    vents_14    { type inletOutlet; inletValue uniform 0; value uniform 0; }
    m02_wall    { type zeroGradient; }
}
""")

    t0 = time.time()
    r = subprocess.run(
        foam_cmd(f"cd {shlex.quote(case)} && postProcess -func writeCellCentres -time 0 >/dev/null && compressibleInterFoam"),
        text=True, capture_output=True,
    )
    wall_s = time.time() - t0
    Path(case, "solver.log").write_text(r.stdout + "\n---STDERR---\n" + r.stderr)
    if r.returncode != 0:
        raise RuntimeError(f"{cid} compressibleInterFoam failed (exit={r.returncode}): {r.stderr[-600:]}")

    plugin_lines = [ln.strip() for ln in r.stdout.splitlines() if "[solidCrossWLFTait]" in ln]
    timestep_count = sum(1 for ln in r.stdout.splitlines() if ln.startswith("Time = "))
    return analyze_solved_case(cand, case, ncells, wall_s, plugin_lines, timestep_count)


def analyze_solved_case(cand, case, ncells, wall_s, plugin_lines, timestep_count):
    cid = cand["id"]
    end_t = cand["fill_time_s"]

    # Parse all written time directories > 0
    time_dirs = []
    for entry in os.listdir(case):
        try:
            tv = float(entry)
            if tv > 0 and os.path.isdir(os.path.join(case, entry)):
                time_dirs.append((tv, entry))
        except ValueError:
            pass
    time_dirs.sort()

    cell_centers = parse_foam_vector_field(os.path.join(case, "0/C"))
    if len(cell_centers) != ncells or ncells == 0:
        raise ValueError(f"{cid} cell count mismatch")
    if not math.isfinite(wall_s) or wall_s <= 0 or any(not math.isfinite(t) for t, _ in time_dirs):
        raise ValueError(f"{cid} invalid wall or simulation time")
    if not any("[solidCrossWLFTait]" in line for line in plugin_lines) or timestep_count < len(time_dirs) or len(time_dirs) < 2:
        raise ValueError(f"{cid} missing plugin or solver steps")
    if abs(time_dirs[-1][0] - end_t) > 0.01 * end_t:
        raise ValueError(f"{cid} incomplete solver time range")

    # Interpolate the first threshold crossing between adjacent written VOF samples.
    arrival_t = [None] * ncells
    prev_alpha = [0.0] * ncells
    prev_t = 0.0
    peak_p_raw_pa = -math.inf
    peak_polymer_k = -math.inf
    timeline = []
    for tv, tname in time_dirs:
        tdir = os.path.join(case, tname)
        _, a_vals = parse_foam_scalar_field(os.path.join(tdir, "alpha.polymer"))
        _, t_vals = parse_foam_scalar_field(os.path.join(tdir, "T"))
        _, p_vals = parse_foam_scalar_field(os.path.join(tdir, "p_rgh"))
        mu_path = os.path.join(tdir, "muCrossWLF")
        rho_path = os.path.join(tdir, "rhoTait")
        mu_vals = parse_foam_scalar_field(mu_path)[1]
        rho_vals = parse_foam_scalar_field(rho_path)[1]

        def checked(values):
            if isinstance(values, float):
                values = [values] * ncells
            if len(values) != ncells or not all(map(math.isfinite, values)):
                raise ValueError(f"{tdir} invalid field length or nonfinite sample")
            return values

        a_vals, t_vals, p_vals, mu_vals, rho_vals = map(checked, (a_vals, t_vals, p_vals, mu_vals, rho_vals))
        if min(a_vals) < -0.01 or max(a_vals) > 1.01 or min(t_vals) <= 0:
            raise ValueError(f"{tdir} invalid volume fraction or absolute temperature")
        if min(mu_vals) <= 0 or min(rho_vals) <= 0:
            raise ValueError(f"{tdir} non-positive viscosity or density")
        if tv <= prev_t:
            raise ValueError(f"{tdir} duplicate or out-of-order time step")
        filled_sum = 0.0
        for i in range(ncells):
            ai = max(0.0, min(1.0, a_vals[i]))
            if ai >= 0.5:
                peak_polymer_k = max(peak_polymer_k, t_vals[i])
            filled_sum += ai
            if arrival_t[i] is None and ai >= 0.35:
                da = ai - prev_alpha[i]
                frac = (0.35 - prev_alpha[i]) / da if da > 1e-6 else 1.0
                arrival_t[i] = prev_t + max(0.0, min(1.0, frac)) * (tv - prev_t)
            prev_alpha[i] = ai
            if p_vals[i] > peak_p_raw_pa:
                peak_p_raw_pa = p_vals[i]

        fill_pct = 100.0 * filled_sum / ncells
        timeline.append({"time_s": round(tv, 4), "fill_pct": round(fill_pct, 2)})
        prev_t = tv
        final_alpha = a_vals
        final_T = t_vals
        final_p = p_vals
        final_mu = mu_vals
        final_rho = rho_vals

    # Uniform blockMesh cells have the same volume. Weight post-processed
    # material diagnostics by the actual fraction of polymer in each cell.
    weights = [min(1., max(0., a)) for a in final_alpha]
    if not math.isfinite(peak_polymer_k) or sum(weights) == 0:
        raise ValueError(f"{cid} no measured polymer front")
    def mean(values):
        return sum(v * w for v, w in zip(values, weights)) / sum(weights)
    mu_mean, rho_mean = mean(final_mu), mean(final_rho)
    if mu_mean <= 0 or rho_mean <= 0:
        raise ValueError(f"{cid} invalid plugin diagnostics")
    final_fill_pct = 100. * sum(weights) / ncells
    return {
        "candidate": cand,
        "case_dir": case,
        "ncells": ncells,
        "wall_s": round(wall_s, 2),
        "timesteps": timestep_count,
        "written_frames": len(time_dirs),
        "final_fill_pct": round(final_fill_pct, 2),
        "raw_peak_p_mpa": round(peak_p_raw_pa / 1e6, 4),
        "mu_crosswlf_mean_pa_s": round(mu_mean, 2),
        "rho_tait_mean_kg_m3": round(rho_mean, 2),
        "peak_cavity_mpa": peak_p_raw_pa / 1e6,
        "peak_temp_c": peak_polymer_k - 273.15,
        "timeline": timeline,
        "plugin_log_sample": plugin_lines[:3] + plugin_lines[-2:] if len(plugin_lines) > 5 else plugin_lines,
        "cell_centers": cell_centers,
        "arrival_t": arrival_t,
        "final_T": final_T,
        "final_p": final_p,
        "end_t": end_t,
    }


def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def project_to_mfield(res, mesh_verts):
    """SMFD 2. Each vertex samples the nearest solved cell within 20 mm.

    Arrival is the first observed crossing of alpha = 0.35 divided by
    the requested end time, or -1 when the threshold was never crossed.
    T and p_rgh are sampled at the final time including in gas cells.
    Machine clamp and cooling cycle are absent and have reserved zero slots.
    """
    cand = res["candidate"]
    if not mesh_verts or len(mesh_verts) % 3 != 0:
        raise ValueError("A projection requires complete triangles")
    centers = res["cell_centers"]
    radius = .020
    cells = {}
    def key(point):
        return tuple(math.floor(x / radius) for x in point)

    for i, p in enumerate(centers):
        cells.setdefault(key(p), []).append(i)

    def neighbors(point):
        x, y, z = key(point)
        for a in range(x - 1, x + 2):
            for b in range(y - 1, y + 2):
                for c in range(z - 1, z + 2):
                    yield from cells.get((a, b, c), ())

    buf = bytearray(struct.pack("<4sIIIffff", b"SMFD", 2, len(mesh_verts),
                               len(cand["gates_mm"]), res["end_t"], 0., res["peak_temp_c"], 0.))
    cache = {}
    for point in mesh_verts:
        if point not in cache:
            gap, i = min(((math.dist(point, centers[j]), j) for j in neighbors(point)),
                         default=(math.inf, None))
            if gap > radius:
                raise ValueError("A mesh vertex is outside the sampled volume")
            t = res["arrival_t"][i]
            if t is not None and not 0 <= t <= res["end_t"] * 1.01:
                raise ValueError("Invalid arrival time")
            ratio = -1. if t is None else min(1., t / res["end_t"])
            cache[point] = struct.pack("<fff", ratio, res["final_T"][i] - 273.15, res["final_p"][i] / 1e6)
        buf += cache[point]

    path = Path(OUT_DIR) / f"m02_{cand['id'].lower()}_field.mfield"
    with path.open("xb") as stream:
        stream.write(buf)
    return str(path), len(buf), sha(path)


def export_shell(meshbin, stl):
    """Create the exact solver input in metres from the visualization mesh."""
    raw = Path(meshbin).read_bytes()
    magic, version, n = struct.unpack_from("<4sII", raw)
    if magic != b"SM3D" or version != 1 or n != 30082 or len(raw) != 12 + 72 * n:
        raise ValueError("Expected the complete M02 reference shell in SM3D v1")
    vertices = [v[:3] for v in struct.iter_unpack("<6f", raw[12:])]
    if not all(math.isfinite(x) for p in vertices for x in p):
        raise ValueError("Nonfinite shell coordinate")
    with open(stl, "xb") as out:
        out.write(struct.pack("<80sI", b"Solid Studio M02 in metres", n))
        for i in range(0, len(vertices), 3):
            a, b, c = vertices[i:i+3]
            u, v = [x - y for x, y in zip(b, a)], [x - y for x, y in zip(c, a)]
            normal = [u[k-2] * v[k-1] - u[k-1] * v[k-2] for k in range(3)]
            length = math.hypot(*normal)
            if length == 0.:
                raise ValueError("Degenerate shell facet")
            out.write(struct.pack("<12fH", *(x / length for x in normal), *a, *b, *c, 0))
    return vertices


def summarize(res, vertices):
    c = res["candidate"]
    path, size, digest = project_to_mfield(res, vertices)
    return {
        "candidate_id": c["id"], "name": c["name"], "runner_kind": c["runner_kind"],
        "num_gates": len(c["gates_mm"]), "gates_mm": c["gates_mm"],
        "mesh_cells": res["ncells"], "solve_wall_s": res["wall_s"],
        "timesteps": res["timesteps"], "written_frames": res["written_frames"],
        "final_3d_fill_pct": res["final_fill_pct"], "raw_openfoam_peak_p_mpa": res["raw_peak_p_mpa"],
        "mu_crosswlf_mean_pa_s": res["mu_crosswlf_mean_pa_s"],
        "rho_tait_mean_kg_m3": res["rho_tait_mean_kg_m3"],
        "fill_time_s": c["fill_time_s"], "peak_cavity_pressure_mpa": res["peak_cavity_mpa"],
        "peak_temp_c": res["peak_temp_c"], "timeline": res["timeline"],
        "plugin_log_sample": res["plugin_log_sample"],
        "mfield_path": path, "mfield_size_bytes": size, "mfield_sha256": digest,
    }


def main():
    if not all((OUT_DIR, PLUGIN_PATH, os.environ.get("SOLID_FOAM_CLI"))):
        raise RuntimeError("Run this batch from the Studio reference solver with its prebuilt plugin")
    version = probe_runtime()
    # All paths are inside a new run directory. Never delete a user's cases.
    os.mkdir(RUN_ROOT)
    t0 = time.monotonic()
    vertices = export_shell(MESHBIN_PATH, M02_STL_VOL)
    base_dir = os.path.join(RUN_ROOT, "base_mesh")
    ncells, _ = build_base_mesh_once(base_dir)
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        futures = [pool.submit(run_single_candidate, c, base_dir, ncells) for c in CANDIDATES]
        results = [f.result() for f in futures]
    for result in results:
        path = Path(result["case_dir"]) / "libsolidCrossWLFTait.dylib"
        if sha(path) != sha(PLUGIN_PATH):
            raise ValueError("The material plugin changed during the batch")
    rec = {
        "schema_version": "1.4", "source_kind": "native_sampled_fields", "executed_now": True,
        "part_id": "M02_bottom_shell", "resin": "CHI-MEI WONDERLOY PC-345K (PC+ABS)",
        "openfoam_version": version, "openfoam_app_path": os.environ["SOLID_FOAM_APP"],
        "zero_docker": True, "wmake_plugin_path": PLUGIN_PATH, "wmake_plugin_sha256": sha(PLUGIN_PATH),
        "solver_used": "compressibleInterFoam + libsolidCrossWLFTait.dylib",
        "mesh_method": "uniform blockMesh + topoSet + subsetMesh + createPatch",
        "meshbin_path": MESHBIN_PATH, "meshbin_sha256": sha(MESHBIN_PATH),
        "meshbin_triangles": len(vertices) // 3, "recommended_id": "",
        "limitations": [
            "The fluid transport model uses fixed properties. Cross-WLF and Tait are diagnostics only.",
            "SMFD 2 contains the nearest sampled cells. Arrival -1 denotes no recorded front.",
            "No cooling, clamp force estimate or mold-shop comparison."
        ],
        "candidates": [summarize(r, vertices) for r in results],
        "total_batch_wall_s": round(time.monotonic() - t0, 3),
    }
    path = Path(OUT_DIR) / "reconciliation_3d.json"
    with path.open("x") as out:
        json.dump(rec, out, indent=2, ensure_ascii=False, allow_nan=False)


if __name__ == "__main__":
    main()
