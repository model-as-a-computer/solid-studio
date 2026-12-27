use clap::{Parser, Subcommand};
use solid_cli::{seed::seed_three_workspace_projects, EngineSession};
use solid_domain::{OcctDfmEditRequest, ZoomLevel};
use solid_project::{default_projects_root, list_projects_in_workspace};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "solid-gen",
    version = "3.0.0",
    about = "Solid Studio assembly analysis, process planning and project tools. Adora examples are for review only."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Parse real Adora Nano URDF/STEP/XLS and SO-ARM102 assets
    Ingest {
        #[arg(long)]
        adora_dir: Option<String>,
        #[arg(long)]
        so102_dir: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Explore Pareto candidate plans (A/B/C/D) across batch volumes (20..10000)
    Explore {
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long, default_value_t = 300.0)]
        payload: f64,
        #[arg(long, default_value_t = 3.5)]
        max_deflection: f64,
        #[arg(long)]
        json: bool,
    },
    /// ADR-09 Multi-level Semantic Zoom (L0 System -> L1 Module -> L2 Sub-assembly -> L3 Part)
    Zoom {
        #[arg(long, default_value = "L2")]
        level: String,
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        fullscreen: bool,
        #[arg(long)]
        variant: Option<String>,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        json: bool,
    },
    /// ADR-10 Part A Real Open CASCADE (OCCT) B-Rep inspection & DFM editing
    Occt {
        #[command(subcommand)]
        action: OcctSubcommand,
    },
    /// ADR-10 / ADR-13 Dual-Layer & Zero-Docker Native ARM64 OpenFOAM 3D Moldflow
    Moldflow {
        #[command(subcommand)]
        action: Option<MoldflowSubcommand>,
        #[arg(long, default_value = "pc_abs_pc345k")]
        resin: String,
        /// Candidate to evaluate: G0 | G1 | G2 | G3 | all
        #[arg(long, default_value = "all")]
        candidate: String,
        /// Optional gate decision to apply back to TCO ledger (G0|G1|G2|G3)
        #[arg(long)]
        apply_gate: Option<String>,
        /// Optional directory to generate OpenFOAM 3D cases
        #[arg(long)]
        openfoam_dir: Option<String>,
        #[arg(long)]
        pptx: Option<String>,
        #[arg(long)]
        stl: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// ADR-11 `.solidproj/` Project Hub Lifecycle (new, load, save, save-as, close, status, list, seed)
    Project {
        #[command(subcommand)]
        action: ProjectSubcommand,
    },
    /// ADR-11 Sandboxed Agent File-Ops strictly inside `<ActiveProject>.solidproj/`
    Fs {
        #[command(subcommand)]
        action: FsSubcommand,
    },
    /// ADR-14 Direct 3D Print Bay (devices, 14-part 256x256 slice, confirmed start, status)
    Print {
        #[command(subcommand)]
        action: PrintSubcommand,
    },
    /// ADR-15 Universal Zero-Hardcoding CAD Assembly Loader, Real Fab SBD1 Bead Slicer & Unit Delivery
    Assembly {
        #[command(subcommand)]
        action: AssemblySubcommand,
    },
    /// Inspect 4-process DFM checks and optionally apply interactive decisions
    Dfm {
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        apply: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Inspect hybrid-process BOM, exact TCO reconciliation, and 200->5k ramp curve
    Bom {
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        switch: Vec<String>,
        #[arg(long)]
        apply_gate: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Export a draft Adora example ZIP and its incomplete checklist
    Deliver {
        #[arg(long)]
        out: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        apply_gate: Option<String>,
        #[arg(long, hide = true)]
        sync_urdf: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Emit unified StudioState JSON for UI / Octos integration
    State {
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum MoldflowSubcommand {
    /// ADR-13 Run or load verified Zero-Docker native ARM64 OpenFOAM-v2612 3D solve (G0..G3)
    #[command(name = "solve-3d")]
    Solve3d {
        #[arg(long)]
        out_dir: Option<String>,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        json: bool,
    },
    /// ADR-12 Export real 30,082-tri pure M02 shell to binary SM3D `.meshbin`
    ExportMeshbin {
        #[arg(long)]
        out: String,
        #[arg(long)]
        stl: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// ADR-12 Interactive `< 50 ms` gate drag snapped onto M02 3D shell surface
    DragGate {
        #[arg(long, default_value = "G1")]
        candidate: String,
        #[arg(long, default_value_t = 2)]
        gate: usize,
        #[arg(long, default_value_t = 0.0)]
        dx: f64,
        #[arg(long, default_value_t = 18.0)]
        dy: f64,
        #[arg(long, default_value_t = 0.0)]
        dz: f64,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum OcctSubcommand {
    /// Inspect STEP AP214/AP242 via real OCCT STEPControl_Reader + BRepCheck_Analyzer
    Inspect {
        #[arg(long)]
        input: String,
        #[arg(long)]
        json: bool,
    },
    /// Apply real OCCT B-Rep DFM edits (draft, fillet, coring, shrinkage) and export STEP AP242
    DfmEdit {
        #[arg(long)]
        input: String,
        #[arg(long)]
        output: String,
        #[arg(long)]
        draft_deg: Option<f64>,
        #[arg(long)]
        fillet_mm: Option<f64>,
        #[arg(long)]
        coring_mm: Option<f64>,
        #[arg(long)]
        shrinkage_pct: Option<f64>,
        #[arg(long)]
        stl: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum PrintSubcommand {
    /// List available LAN & virtual 3D printers with AMS trays
    Devices {
        #[arg(long, default_value_t = true)]
        include_virtual: bool,
        #[arg(long)]
        json: bool,
    },
    /// Nest selected members on a full-scale review plate
    Slice {
        #[arg(long="part")]
        parts: Vec<String>,
        #[arg(long, default_value = "bambu_x1c_virtual")]
        printer: String,
        #[arg(long, default_value = "PETG")]
        material: String,
        #[arg(long, default_value_t = 0.20)]
        layer_height: f64,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Review an issued .gcode.3mf with Fab in a process-local virtual session
    Start {
        #[arg(long, default_value = "bambu_x1c_virtual")]
        printer: String,
        #[arg(long)]
        job: String,
        #[arg(long)]
        manifest_sha256: Option<String>,
        #[arg(long)]
        revision: Option<String>,
        #[arg(long, default_value_t = 1)]
        tray: usize,
        #[arg(long)]
        confirmed: bool,
        #[arg(long)]
        json: bool,
    },
    /// Query or simulate-control a printer (status | advance_sim | pause | resume | stop)
    Status {
        #[arg(long, default_value = "bambu_x1c_virtual")]
        printer: String,
        #[arg(long, default_value = "status")]
        action: String,
        #[arg(long)]
        target_layer: Option<u32>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AssemblySubcommand {
    /// Load ANY .urdf / .stl / .stp CAD assembly into universal AssemblyGraph + per-part SM3D v2 .meshbin
    Load {
        #[arg(long)]
        path: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Slice ANY .stl or SM3D .meshbin using REAL makepad-fab-slicer/toolpath/gcode -> SBD1 .beads + .gcode.3mf
    SliceBeads {
        #[arg(long)]
        stl: String,
        #[arg(long)]
        part_id: Option<String>,
        #[arg(long, default_value_t = 0.20)]
        layer_height: f32,
        #[arg(long, default_value_t = 0.40)]
        nozzle: f32,
        #[arg(long, default_value_t = 20.0)]
        infill_pct: f32,
        #[arg(long, default_value = "gyroid")]
        infill_pattern: String,
        #[arg(long, default_value_t = 2)]
        wall_loops: usize,
        #[arg(long, default_value_t = true)]
        support: bool,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Load ANY CAD assembly and package downstream outputs strictly grouped by ManufacturingUnit
    DeliverUnits {
        #[arg(long)]
        path: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        out: String,
        #[arg(long)]
        json: bool,
    },
    /// ADR-17 View A: Analyze mold draft angle, parting line & side sliders on ANY .stl / .meshbin
    MoldDemold {
        #[arg(long)]
        mesh: String,
        #[arg(long)]
        pull_axis: Option<String>,
        #[arg(long, default_value_t = 1000)]
        batch: u32,
        #[arg(long, default_value = "al7075")]
        steel: String,
        #[arg(long, default_value_t = 1)]
        cavities: u32,
        #[arg(long)]
        json: bool,
    },
    /// ADR-17 View B: Simulate mold-readiness DFM morph (fillets, draft, undercut removal, coring)
    MoldMorph {
        #[arg(long)]
        mesh: String,
        #[arg(long)]
        step: Option<String>,
        #[arg(long, default_value_t = 1000)]
        batch: u32,
        #[arg(long, default_value_t = 2.5)]
        fillet_mm: f64,
        #[arg(long, default_value_t = 1.5)]
        draft_deg: f64,
        #[arg(long, default_value_t = 2.2)]
        wall_mm: f64,
        #[arg(long)]
        commit_step: bool,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// ADR-17 Standalone 5-Axis vs 3-Axis CNC toolpath, billet removal & sharp corner analysis
    CncAnalyze {
        #[arg(long)]
        mesh: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long, default_value = "al6061")]
        material: String,
        #[arg(long, default_value_t = 6.0)]
        cutter_mm: f64,
        #[arg(long, default_value_t = 3.0)]
        enlarge_fillet_mm: f64,
        #[arg(long)]
        json: bool,
    },
    /// ADR-17 Standalone SLA vat orientation (35°/45°/0°), hollowing & drain holes analysis
    SlaAnalyze {
        #[arg(long)]
        mesh: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long, default_value_t = 0.05)]
        layer_mm: f64,
        #[arg(long, default_value_t = 2.0)]
        wall_mm: f64,
        #[arg(long, default_value = "tough_engineering")]
        resin: String,
        #[arg(long)]
        json: bool,
    },
    /// ADR-18 Global batch & cost-driven process allocator + 80/20 Pareto + 3-curve crossover
    Allocate {
        #[arg(long)]
        assembly_json: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long, default_value = "balanced_optimal")]
        strategy: String,
        #[arg(long)]
        budget: Option<f64>,
        #[arg(long, default_value_t = 1.8)]
        min_sf: f64,
        #[arg(long)]
        json: bool,
    },
    /// ADR-18 Before-vs-After DFM design-change ledger & strength verification
    DfmDelta {
        #[arg(long)]
        assembly_json: String,
        #[arg(long)]
        batch: Option<u32>,
        #[arg(long)]
        json: bool,
    },
    /// ADR-19 Tool 46: Query/recommend across 50 engineering plastics, resins & reference alloys
    Materials {
        #[arg(long, default_value = "list")]
        action: String,
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        min_yield: Option<f64>,
        #[arg(long)]
        max_cost: Option<f64>,
        #[arg(long)]
        process: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// ADR-19 Tool 47: Simulate packing, sink marks & conformal vs straight 3D cooling channels
    PackCool {
        #[arg(long)]
        mesh: String,
        #[arg(long, default_value = "pc_abs")]
        material: String,
        #[arg(long, default_value_t = 1000)]
        batch: u32,
        #[arg(long)]
        write_openfoam_case: bool,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// ADR-19 Tool 48: Pure-Rust 3D Hex8 thermo-elastic FEM + Jacobi-PCG warpage solver
    WarpageFea {
        #[arg(long)]
        mesh: String,
        #[arg(long, default_value = "pc_abs")]
        material: String,
        #[arg(long, default_value = "conformal")]
        cooling: String,
        #[arg(long, default_value_t = 0.50)]
        tolerance_mm: f64,
        #[arg(long)]
        export_calculix_inp: bool,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// ADR-19 Tool 49: Real BVH dual-raycast undercut detection & ejector pin whitening audit
    UndercutEjector {
        #[arg(long)]
        mesh: String,
        #[arg(long, default_value = "z")]
        pull_axis: String,
        #[arg(long, default_value = "pc_abs")]
        material: String,
        #[arg(long, default_value_t = 4.0)]
        pin_dia: f64,
        #[arg(long)]
        json: bool,
    },
    /// v2.3 Tool 50: Native OCCT STEP import -> per-part .meshbin + universal AssemblyGraph
    ImportStep {
        #[arg(long)]
        path: String,
        #[arg(long, default_value_t = 0.35)]
        deflection_mm: f64,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// v2.3 Tool 51: True OCCT B-Rep DFM export (or pure-Rust mesh DFM transform)
    DfmBrep {
        #[arg(long)]
        input: String,
        /// Occurrence ID returned by import-step for a multi-solid assembly.
        #[arg(long)]
        part_id: Option<String>,
        /// Reject a different revision of the input file.
        #[arg(long)]
        input_sha256: Option<String>,
        #[arg(long, default_value = "mold")]
        process: String,
        #[arg(long, default_value_t = 0.0)]
        draft_deg: f64,
        #[arg(long, default_value_t = 0.0)]
        fillet_mm: f64,
        #[arg(long, default_value_t = 0.0)]
        shell_wall_mm: f64,
        #[arg(long, default_value_t = 0.0)]
        shrinkage_pct: f64,
        #[arg(long, default_value_t = 0.0)]
        cnc_corner_r_mm: f64,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// v2.3 Tool 52: Pure-Rust 3D Hex8 linear elastic structural load FEA
    FeaLoad {
        #[arg(long)]
        mesh: String,
        #[arg(long, default_value = "pa66_gf30")]
        material: String,
        #[arg(long, default_value_t = 9.81)]
        load_n: f64,
        #[arg(long, default_value = "-z")]
        load_axis: String,
        #[arg(long, default_value = "auto_root")]
        fixed_end: String,
        #[arg(long)]
        export_calculix_inp: bool,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// v2.3 Tool 53: Multi-material structural FEA strength vs cost comparison
    FeaCompare {
        #[arg(long)]
        mesh: String,
        #[arg(long, default_value_t = 9.81)]
        load_n: f64,
        #[arg(long, default_value = "-z")]
        load_axis: String,
        #[arg(long, default_value = "auto_root")]
        fixed_end: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long, default_value_t = 2.0)]
        min_fos: f64,
        #[arg(long)]
        json: bool,
    },
    /// v2.4 Tool 54: Export complete 4-process factory manufacturing pack (BOM CSV, FDM, Mold HTML/MD, CNC .nc, SLA supported STL)
    ExportPack {
        #[arg(long)]
        assembly: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        out: Option<String>,
        #[arg(long, default_value = "pc_abs")]
        material: String,
        #[arg(long)]
        json: bool,
    },
    /// Validate a file offline or queue an approved plate in the virtual printer.
    DispatchPrint {
        #[arg(long)]
        file: String,
        #[arg(long, default_value = "bambu_x1c")]
        profile: String,
        #[arg(long, default_value = "virtual_queue")]
        mode: String,
        #[arg(long)]
        endpoint: Option<String>,
        /// Reviewed package required for every queue entry.
        #[arg(long)]
        manifest: Option<String>,
        #[arg(long)]
        manifest_sha256: Option<String>,
        #[arg(long)]
        revision: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// v2.4 Tool 56: Autonomous multi-step generative optimizer (FEA + Pareto TCO + DFM -> 3 plans)
    OctosOptimize {
        #[arg(long)]
        assembly: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long, default_value_t = 10000.0)]
        target_cost: f64,
        #[arg(long, default_value_t = 1.0)]
        min_load_kg: f64,
        #[arg(long, default_value_t = 2.0)]
        min_fos: f64,
        #[arg(long)]
        lock: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// v2.6 Tool 58: Pure-Rust True SLD1 SLA Tile & Laser Hatch Slicer (RLE tiles + 45/135 laser hatches + DFM audit)
    SlaSliceTiles {
        #[arg(long)]
        mesh: String,
        #[arg(long)]
        part_id: Option<String>,
        #[arg(long, default_value_t = 35.0)]
        tilt_deg: f64,
        #[arg(long, default_value_t = 0.05)]
        layer_height: f64,
        #[arg(long, default_value_t = true)]
        hollow: bool,
        #[arg(long, default_value_t = 2.0)]
        wall_mm: f64,
        #[arg(long, default_value_t = true)]
        lattice: bool,
        #[arg(long, default_value_t = true)]
        drain_holes: bool,
        #[arg(long, default_value = "bottom_up_msla")]
        printer_arch: String,
        #[arg(long)]
        out_sld: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// v3.0 Tool 59 (ADR-20): 6-Dimension MDO process+material allocation with 5th process SLS/MJF PA12-GF
    MdoMix {
        #[arg(long)]
        assembly: String,
        #[arg(long, default_value_t = 100)]
        initial_batch: u32,
        #[arg(long, default_value_t = 5000)]
        scale_batch: u32,
        #[arg(long, default_value = "general")]
        scenario: String,
        #[arg(long)]
        load_kg: Option<f64>,
        #[arg(long, default_value_t = 2.0)]
        min_fos: f64,
        #[arg(long, default_value = "industrial")]
        surface_grade: String,
        #[arg(long)]
        json: bool,
    },
    /// v3.0 Tool 60 (ADR-21): Anisotropic & creep reverse wall/rib sizing FEA
    SizeWall {
        #[arg(long)]
        mesh: String,
        #[arg(long, default_value = "cantilever_load")]
        scenario: String,
        #[arg(long, default_value_t = 19.62)]
        load_n: f64,
        #[arg(long, default_value_t = 2.0)]
        target_fos: f64,
        #[arg(long, default_value_t = 1.5)]
        max_deflection_mm: f64,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        json: bool,
    },
    /// v3.0 Tool 61 (ADR-22): Pure-geometry coaxial H7 bore / flange / insert datum lock
    DatumLock {
        #[arg(long)]
        assembly: String,
        #[arg(long)]
        json: bool,
    },
    /// v3.0 Tool 62 (ADR-23 L1): Deformed 3D static interference & non-datum relief audit
    DeformedFit {
        #[arg(long)]
        assembly: String,
        #[arg(long, default_value_t = true)]
        auto_compensate: bool,
        #[arg(long)]
        json: bool,
    },
    /// v3.0 Tool 63 (ADR-23 L2): Deterministic 1,000-trial 3D tolerance stackup Monte Carlo yield
    MonteCarloYield {
        #[arg(long)]
        assembly: String,
        #[arg(long, default_value_t = 1000)]
        trials: usize,
        #[arg(long, default_value_t = 20260300)]
        seed: u64,
        #[arg(long)]
        json: bool,
    },
    /// v3.0 Tool 64 (ADR-23 L3): Compliant snap-fit force & 24-frame assembly motion path audit
    ContactFit {
        #[arg(long)]
        assembly: String,
        #[arg(long, default_value_t = 1.0)]
        load_kg: f64,
        #[arg(long, default_value_t = 24)]
        frames: usize,
        #[arg(long)]
        json: bool,
    },
    /// v3.0 Tool 65 (ADR-24): Export real vector ISO 128 2D Engineering Drawing PDF
    IsoDrawing {
        #[arg(long)]
        input: String,
        #[arg(long)]
        out_pdf: String,
        #[arg(long)]
        material: Option<String>,
        #[arg(long)]
        finish: Option<String>,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ProjectSubcommand {
    /// Create a new `.solidproj/` directory bundle
    New {
        #[arg(long)]
        name: String,
        #[arg(long)]
        root: Option<String>,
        #[arg(long, default_value = "adora_nano")]
        template: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        json: bool,
    },
    /// Load and SHA-256 verify an existing `.solidproj/` directory bundle
    Load {
        #[arg(long)]
        path: String,
        #[arg(long)]
        json: bool,
    },
    /// Atomically save a `.solidproj/` bundle (with optional named snapshot)
    Save {
        #[arg(long)]
        path: String,
        #[arg(long)]
        snapshot: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Clone an existing `.solidproj/` bundle into an independent project (excluding `.trash/`)
    SaveAs {
        #[arg(long)]
        from: String,
        #[arg(long)]
        dest: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Verify dirty guard & cleanly close a `.solidproj/` bundle
    Close {
        #[arg(long)]
        path: String,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        force_discard: bool,
        #[arg(long)]
        json: bool,
    },
    /// Inspect status, stage file counts, snapshots, and integrity of a `.solidproj/` bundle
    Status {
        #[arg(long)]
        path: String,
        #[arg(long)]
        json: bool,
    },
    /// List all `.solidproj/` bundles in the workspace Project Hub
    List {
        #[arg(long)]
        root: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Seed the 3 example workspace `.solidproj/` projects (AdoraNano_SO102, AdoraNano_5k_Steel, SO-102_Shoulder_Proto)
    Seed {
        #[arg(long)]
        root: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum FsSubcommand {
    /// List files inside a `.solidproj/` sandbox (filterable by stage)
    List {
        #[arg(long)]
        project: String,
        #[arg(long, default_value = "all")]
        stage: String,
        #[arg(long)]
        rel_dir: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Read a file (UTF-8 text or binary metadata) strictly inside a `.solidproj/` sandbox
    Read {
        #[arg(long)]
        project: String,
        #[arg(long)]
        rel_path: String,
        #[arg(long)]
        max_bytes: Option<usize>,
        #[arg(long)]
        json: bool,
    },
    /// Atomically write a text/JSON/MD file strictly inside a `.solidproj/` sandbox
    Write {
        #[arg(long)]
        project: String,
        #[arg(long)]
        rel_path: String,
        #[arg(long)]
        content: String,
        #[arg(long)]
        stage: Option<String>,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
    /// Import an external asset into a stage folder inside a `.solidproj/` sandbox
    Import {
        #[arg(long)]
        project: String,
        #[arg(long)]
        source: String,
        #[arg(long)]
        stage: String,
        #[arg(long, default_value = "copy")]
        mode: String,
        #[arg(long)]
        subpath: Option<String>,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
    /// Move a file strictly inside a `.solidproj/` sandbox
    Move {
        #[arg(long)]
        project: String,
        #[arg(long)]
        src: String,
        #[arg(long)]
        dst: String,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
    /// Copy a file strictly inside a `.solidproj/` sandbox
    Copy {
        #[arg(long)]
        project: String,
        #[arg(long)]
        src: String,
        #[arg(long)]
        dst: String,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
    /// Soft-delete a file to `.trash/` (NEVER hard delete!)
    Delete {
        #[arg(long)]
        project: String,
        #[arg(long)]
        rel_path: String,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
    /// Restore a soft-deleted file from `.trash/` back into the project sandbox
    Restore {
        #[arg(long)]
        project: String,
        #[arg(long)]
        rel_path: String,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let mut session = EngineSession::default();

    let res: Result<(), String> = match cli.command {
        Commands::Ingest {
            adora_dir,
            so102_dir,
            json,
        } => {
            let brief =
                session.run_brief_ingest(adora_dir.as_deref(), so102_dir.as_deref(), None);
            match brief {
                Ok(b) => {
                    if json {
                        println!("{}", serde_json::to_string_pretty(&b).unwrap());
                    } else if let Some(rep) = &b.ingest_report {
                        println!("=== Adora Nano Brownfield Asset Ingest ===");
                        println!(
                            "URDF: {} | links={} joints={} spacing={:.2} mm reach={:.2} mm head_pan=[{:.1}°, {:.1}°]",
                            rep.urdf.robot_name,
                            rep.urdf.link_count,
                            rep.urdf.joint_count,
                            rep.urdf.dual_arm_spacing_mm,
                            rep.urdf.arm_reach_mm,
                            rep.urdf.head_pan_lower_deg,
                            rep.urdf.head_pan_upper_deg
                        );
                        for st in &rep.step_files {
                            println!(
                                "STEP: {:28} | solids={:3} faces={:6} bsplines={:4} cyl={:4} | sha256={}..",
                                st.file_name,
                                st.manifold_solid_brep,
                                st.advanced_face,
                                st.b_spline_surface_with_knots,
                                st.cylindrical_surface,
                                solid_domain::prefix(&st.sha256, 12)
                            );
                        }
                        println!(
                            "Catalog: {} parts | {} internal brackets (M11-M17) | {} baseline steel molds | {} inserts ({}x M3*8 + {}x M2*6)",
                            rep.base_catalog.len(),
                            rep.internal_bracket_count,
                            rep.baseline_steel_mold_count,
                            rep.total_heat_set_inserts,
                            rep.total_m3x8_inserts,
                            rep.total_m2x6_inserts
                        );
                    } else {
                        println!("Assets directory not found locally; loaded default Adora Nano brief.");
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }
        Commands::Explore {
            batch,
            payload,
            max_deflection,
            json,
        } => {
            if let Err(e) = session.model.set_batch_volume(batch) {
                Err(e.to_string())
            } else {
                let plans = session.model.explore_pareto(payload, max_deflection);
                if json {
                    println!("{}", serde_json::to_string_pretty(&plans).unwrap());
                } else {
                    println!("=== Explore Pareto (N={} units, payload={} g, limit<={} mm) ===", batch, payload, max_deflection);
                    for p in &plans {
                        println!(
                            "[{}] {:34} | TCO: ¥{:>7.0} | Molds: {:2} (¥{:>5.1}万) | Defl: {:.2} mm ({}) | SF: {:.2}{}",
                            p.code,
                            p.name,
                            p.unit_tco_cny,
                            p.mold_count,
                            p.upfront_mold_cny / 10_000.0,
                            p.physics.tip_deflection_mm,
                            if p.physics.deflection_pass { "PASS" } else { "FAIL" },
                            p.physics.safety_factor,
                            if p.recommended { "  <-- RECOMMENDED" } else { "" }
                        );
                    }
                }
                Ok(())
            }
        }
        Commands::Zoom {
            level,
            target,
            fullscreen,
            variant,
            batch,
            json,
        } => {
            if let Err(e) = session.model.set_batch_volume(batch) {
                Err(e.to_string())
            } else if let Some(zl) = ZoomLevel::from_str_loose(&level) {
                match session.zoom_navigate(
                    zl,
                    target.as_deref(),
                    fullscreen,
                    variant.as_deref(),
                ) {
                    Ok(scope) => {
                        if json {
                            println!("{}", serde_json::to_string_pretty(&scope).unwrap());
                        } else {
                            let bc: Vec<String> = scope.breadcrumbs.iter().map(|b| b.label.clone()).collect();
                            println!(
                                "=== ADR-09 Semantic Zoom: {} | fullscreen={} | ghost={:.0}% ===",
                                bc.join(" › "),
                                scope.fullscreen,
                                scope.ghost_opacity * 100.0
                            );
                            for v in &scope.local_variants {
                                println!(
                                    "  [{:6}] {:36} | Local ¥{:>6.0} | {} | Robot TCO ¥{:>6.0} ({:+.0}){}",
                                    v.code,
                                    v.name,
                                    v.local_cost_cny,
                                    v.local_metric_value,
                                    v.bubble_up_robot_tco_cny,
                                    v.bubble_up_delta_cny,
                                    if v.id == scope.selected_variant_id { "  <-- SELECTED" } else { "" }
                                );
                            }
                            println!(
                                "  Bubble-Up: L3 ¥{:.0} -> L2 ¥{:.0}/side (¥{:.0} dual) -> L1 ¥{:.0} -> L0 ¥{:.0} (reconciled={})",
                                scope.bubble_up_chain.l3_part_cost_cny,
                                scope.bubble_up_chain.l2_per_side_cost_cny,
                                scope.bubble_up_chain.l2_dual_arm_cost_cny,
                                scope.bubble_up_chain.l1_module_cost_cny,
                                scope.bubble_up_chain.l0_whole_robot_tco_cny,
                                scope.bubble_up_chain.reconciled
                            );
                        }
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            } else {
                Err(format!("Invalid zoom level '{}'; expected L0|L1|L2|L3", level))
            }
        }
        Commands::Occt { action } => match action {
            OcctSubcommand::Inspect { input, json } => match session.run_occt_inspect(&input) {
                Ok(rep) => {
                    if json {
                        println!("{}", serde_json::to_string_pretty(&rep).unwrap());
                    } else {
                        println!(
                            "=== OCCT {} B-Rep Inspect: {} ===",
                            rep.occt_version, rep.input_path
                        );
                        println!(
                            "Solids={} Shells={} Faces={} Edges={} | Dims={:.2}×{:.2}×{:.2} mm | Vol={:.2} cm³ | Valid={}",
                            rep.solid_count,
                            rep.shell_count,
                            rep.face_count,
                            rep.edge_count,
                            rep.dims_mm[0],
                            rep.dims_mm[1],
                            rep.dims_mm[2],
                            rep.volume_cm3,
                            rep.brep_valid
                        );
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            },
            OcctSubcommand::DfmEdit {
                input,
                output,
                draft_deg,
                fillet_mm,
                coring_mm,
                shrinkage_pct,
                stl,
                json,
            } => {
                let req = OcctDfmEditRequest {
                    input_step: input,
                    output_step: output,
                    output_stl: stl,
                    draft_deg,
                    fillet_mm,
                    coring_mm,
                    shrinkage_pct,
                };
                match session.run_occt_dfm_edit(&req) {
                    Ok(res) => {
                        if json {
                            println!("{}", serde_json::to_string_pretty(&res).unwrap());
                        } else {
                            println!(
                                "=== OCCT {} B-Rep DFM Edit (BRepCheck={}) ===",
                                res.occt_version, res.brep_check_passed
                            );
                            println!("Ops    : {}", res.operations_applied.join(" ; "));
                            println!(
                                "Before : {} faces | {:.2}×{:.2}×{:.2} mm | {:.2} cm³",
                                res.before.face_count,
                                res.before.dims_mm[0],
                                res.before.dims_mm[1],
                                res.before.dims_mm[2],
                                res.before.volume_cm3
                            );
                            println!(
                                "After  : {} faces | {:.2}×{:.2}×{:.2} mm | {:.2} cm³ (scale={:.5})",
                                res.after.face_count,
                                res.after.dims_mm[0],
                                res.after.dims_mm[1],
                                res.after.dims_mm[2],
                                res.after.volume_cm3,
                                res.scale_factor_applied
                            );
                            println!(
                                "Output : {} ({} B, sha256={}..)",
                                res.output_step_path,
                                res.output_step_size_bytes,
                                solid_domain::prefix(&res.output_step_sha256, 12)
                            );
                        }
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            }
        },
        Commands::Moldflow {
            action,
            resin,
            candidate,
            apply_gate,
            openfoam_dir,
            pptx,
            stl,
            json,
        } => {
            if let Some(sub) = action {
                match sub {
                    MoldflowSubcommand::Solve3d {
                        out_dir,
                        force,
                        json: j,
                    } => {
                        let od = out_dir.map(PathBuf::from);
                        match session.moldflow_solve_native_3d(od.as_deref(), force, None, None, None) {
                            Ok(rep) => {
                                if j {
                                    println!("{}", serde_json::to_string_pretty(&rep).unwrap());
                                } else {
                                    println!(
                                        "=== ADR-13 M02 reference ({} | executed now={}) ===",
                                        rep.source_kind, rep.executed_now
                                    );
                                    println!("Method {} | Recorded wall time {:.1}s",rep.solver_used,rep.total_batch_wall_s);
                                    for note in &rep.limitations{println!("Review required · {note}");}
                                    for c in &rep.candidates {
                                        println!(
                                            "  [{}] {:30} | {:6} cells ({:5.1}s) | Fill {} | Clamp {} | Tmax {:5.1}°C | Cycle {}",
                                            c.candidate_id,
                                            c.runner_kind,
                                            c.mesh_cells,
                                            c.solve_wall_s,
                                            c.final_3d_fill_pct.map_or("n/a".to_string(),|v|format!("{v:.1}%")),
                                            c.peak_clamping_ton.map_or("n/a".to_string(),|v|format!("{v:.1}T")),
                                            c.peak_temp_c,
                                            c.cycle_time_s.map_or("n/a".to_string(),|v|format!("{v:.1}s"))
                                        );
                                    }
                                }
                                Ok(())
                            }
                            Err(e) => Err(e),
                        }
                    }
                    MoldflowSubcommand::ExportMeshbin {
                        out,
                        stl: stl_in,
                        json: j,
                    } => {
                        let stl_pb = stl_in.map(PathBuf::from);
                        match solid_moldflow::export_m02_shell_meshbin(
                            stl_pb.as_deref(),
                            std::path::Path::new(&out),
                        ) {
                            Ok(hdr) => {
                                if j {
                                    println!(
                                        "{}",
                                        serde_json::to_string_pretty(&serde_json::json!({
                                            "path": out,
                                            "version": hdr.version,
                                            "num_triangles": hdr.num_triangles,
                                            "size_bytes": hdr.size_bytes
                                        }))
                                        .unwrap()
                                    );
                                } else {
                                    println!(
                                        "Exported SM3D v{} meshbin: {} ({} tris, {} bytes)",
                                        hdr.version, out, hdr.num_triangles, hdr.size_bytes
                                    );
                                }
                                Ok(())
                            }
                            Err(e) => Err(e),
                        }
                    }
                    MoldflowSubcommand::DragGate {
                        candidate: cid,
                        gate,
                        dx,
                        dy,
                        dz,
                        json: j,
                    } => match session.moldflow_drag_gate(
                        &resin,
                        &cid,
                        gate,
                        None,
                        Some([dx, dy, dz]),
                        false,
                    ) {
                        Ok(res) => {
                            if j {
                                println!("{}", serde_json::to_string_pretty(&res).unwrap());
                            } else {
                                println!(
                                    "[DragGate {} #{}] snapped=({:.1}, {:.1}, {:.1}) mm in {} ms | Clamp {:.1}T -> {:.1}T ({:+.1}T) | TCO ¥{:.0}",
                                    res.candidate_id,
                                    res.gate_index,
                                    res.snapped_pos_mm[0],
                                    res.snapped_pos_mm[1],
                                    res.snapped_pos_mm[2],
                                    res.solve_time_ms,
                                    res.before_clamping_ton,
                                    res.after_clamping_ton,
                                    res.clamping_delta_ton,
                                    res.after_robot_tco_cny
                                );
                            }
                            Ok(())
                        }
                        Err(e) => Err(e),
                    },
                }
            } else {
                if let Some(ref g) = apply_gate {
                    if let Err(e) = session.model.apply_moldflow_gate_decision(g) {
                        return fail(&e.to_string());
                    }
                }
                let pptx_pb = pptx.map(PathBuf::from);
                let stl_pb = stl.map(PathBuf::from);
                let of_pb = openfoam_dir.map(PathBuf::from);

                if candidate.eq_ignore_ascii_case("all") {
                    match solid_moldflow::run_full_moldflow_reconciliation(
                        &resin,
                        pptx_pb.as_deref(),
                        stl_pb.as_deref(),
                        of_pb.as_deref(),
                        1680.0,
                    ) {
                        Ok(rep) => {
                            if json {
                                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
                            } else {
                                println!("=== ADR-10 Dual-Layer Moldflow ({} {}) ===", rep.resin.producer, rep.resin.grade_name);
                                if let Some(ref fb) = rep.factory_baseline {
                                    println!(
                                        "Factory report, {} slides ({} media) | {} elements | {} chart scales | {:.2}s fill setting | placeholder conclusion={}",
                                        fb.slide_count,
                                        fb.embedded_media_count,
                                        fb.element_count,
                                        fb.chart_readings.len(),
                                        fb.filling_time_s,
                                        fb.blank_conclusion_slide_detected
                                    );
                                    for item in &fb.chart_readings {
                                        println!("  Slide {} · {} scale upper label {} {}", item.slide_number,item.key,item.label,item.unit);
                                    }
                                }
                                if let Some(candidate)=rep.candidates.first() {
                                    println!("{} | {} | No volume solve or release.",candidate.geometry_source,candidate.study_kind);
                                }
                                for c in &rep.candidates {
                                    println!(
                                        "  [{}] {:30} | {:5} tris ({:3} ms) | Clamp {:5.1}T ({}) | Tmax {:5.1}°C | Cycle {:5.1}s | budget {} shots | M02 {} -> Robot {}{}",
                                        c.candidate_id,
                                        c.runner_kind,
                                        c.mesh_triangles,
                                        c.solve_time_ms,
                                        c.peak_clamping_force_ton,
                                        c.recommended_press_ton.map_or_else(||"no listed press".to_string(),|t|format!("{t}t nominal press")),
                                        c.peak_melt_temp_c,
                                        c.estimated_cycle_time_s,
                                        c.alu_7075_expected_shots.map_or_else(|| "unknown".to_string(), |v| v.to_string()),
                                        c.m02_piece_cost_cny.map_or_else(|| "unpriced".to_string(), |v| format!("¥{v:.0}")),
                                        c.robot_tco_cny.map_or_else(|| "unpriced".to_string(), |v| format!("¥{v:.0}")),
                                        if c.recommended { "  <-- RECOMMENDED" } else { "" }
                                    );
                                }
                            }
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                } else {
                    match solid_moldflow::run_fast_flow_candidate(
                        &resin,
                        &candidate,
                        stl_pb.as_deref(),
                        None,
                        1680.0,
                    ) {
                        Ok(c) => {
                            if json {
                                println!("{}", serde_json::to_string_pretty(&c).unwrap());
                            } else {
                                println!("{} | {} | M02 reference costs only",c.geometry_source,c.study_kind);
                                println!(
                                    "[{}] {} | {} tris in {} ms | Clamp {:.1}T ({}) | Tmax {:.1}°C | Cycle {:.1}s | Vent candidates={} | M02 {} -> Robot {}",
                                    c.candidate_id,
                                    c.name,
                                    c.mesh_triangles,
                                    c.solve_time_ms,
                                    c.peak_clamping_force_ton,
                                    c.recommended_press_ton.map_or_else(||"no listed press".to_string(),|t|format!("{t}t nominal press")),
                                    c.peak_melt_temp_c,
                                    c.estimated_cycle_time_s,
                                    c.air_trap_count,
                                    c.m02_piece_cost_cny.map_or_else(|| "unpriced".to_string(), |v| format!("¥{v:.0}")),
                                    c.robot_tco_cny.map_or_else(|| "unpriced".to_string(), |v| format!("¥{v:.0}"))
                                );
                            }
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
            }
        }
        Commands::Project { action } => handle_project_cmd(&mut session, action),
        Commands::Fs { action } => handle_fs_cmd(&mut session, action),
        Commands::Print { action } => handle_print_cmd(&mut session, action),
        Commands::Assembly { action } => handle_assembly_cmd(&mut session, action),
        Commands::Dfm { batch, apply, json } => {
            if let Err(e) = session.model.set_batch_volume(batch) {
                Err(e.to_string())
            } else {
                for spec in &apply {
                    if let Some((fid, oid)) = spec.split_once('=') {
                        if let Err(e) = session.dfm_apply_decision(fid, oid) {
                            return fail(&e);
                        }
                    } else {
                        return fail(&format!("Expected finding=option, got '{}'", spec));
                    }
                }
                let report = session.model.dfm_inspect("plan_b");
                let gates = session.model.reference_checks();
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "dfm": report,
                            "gates": gates
                        }))
                        .unwrap()
                    );
                } else {
                    println!(
                        "=== DFM Inspection (N={} units) | action_required={} | passed={} | gates={}/8 ===",
                        batch,
                        report.action_required.len(),
                        report.passed.len(),
                        gates.iter().filter(|g| g.passed).count()
                    );
                }
                Ok(())
            }
        }
        Commands::Bom {
            batch,
            switch,
            apply_gate,
            json,
        } => {
            if let Err(e) = session.model.set_batch_volume(batch) {
                Err(e.to_string())
            } else {
                for spec in &switch {
                    if let Some((gid, proc_str)) = spec.split_once('=') {
                        if let Err(e) = session.switch_bom_process_str(gid, proc_str, None) {
                            return fail(&e);
                        }
                    } else {
                        return fail(&format!("Expected group=process, got '{}'", spec));
                    }
                }
                if let Some(ref g) = apply_gate {
                    if let Err(e) = session.model.apply_moldflow_gate_decision(g) {
                        return fail(&e.to_string());
                    }
                }
                let bom = session.model.compute_bom_ledger();
                if json {
                    println!("{}", serde_json::to_string_pretty(&bom).unwrap());
                } else {
                    println!(
                        "=== Hybrid BOM & TCO Ledger (N={} units) | Unit TCO: ¥{:.0} (vs 17-steel ¥{:.0}, -{:.1}%) ===",
                        bom.batch_volume, bom.unit_tco_cny, bom.baseline_steel_unit_tco_cny, bom.unit_savings_pct
                    );
                    for g in &bom.groups {
                        println!("  {} (小计 ¥{:.0})", g.title, g.subtotal_unit_cny);
                        for i in &g.items {
                            println!(
                                "    - {:36} | {:14} | 模摊 ¥{:>5.0} + 件 ¥{:>5.0} = ¥{:>5.0}",
                                i.name,
                                i.process.display_zh(),
                                i.mold_amort_per_unit_cny,
                                i.piece_cost_per_unit_cny,
                                i.unit_total_cny
                            );
                        }
                    }
                }
                Ok(())
            }
        }
        Commands::Deliver {
            out,
            batch,
            apply_gate,
            sync_urdf,
            json,
        } => {
            if let Err(e) = session.model.set_batch_volume(batch) {
                Err(e.to_string())
            } else {
                if let Some(ref g) = apply_gate {
                    if let Err(e) = session.model.apply_moldflow_gate_decision(g) {
                        return fail(&e.to_string());
                    }
                }
                match session.deliver(&out, sync_urdf.as_deref()) {
                    Ok(manifest) => {
                        if json {
                            println!("{}", serde_json::to_string_pretty(&manifest).unwrap());
                        } else {
                            println!("Adora Nano example archive · draft only · no production release");
                            println!("Directory : {}", manifest.output_dir);
                            println!(
                                "ZIP Pack  : {} (sha256={})",
                                manifest.zip_path, manifest.zip_sha256
                            );
                            println!(
                                "Unit TCO  : ¥{:.0} @ N={} units | {} tracked artifacts",
                                manifest.unit_tco_cny,
                                manifest.batch_volume,
                                manifest.files.len()
                            );
                            for f in &manifest.files {
                                println!(
                                    "  [{}] {:58} ({:>8} B) sha256={}..",
                                    f.format,
                                    f.relative_path,
                                    f.size_bytes,
                                    solid_domain::prefix(&f.sha256, 12)
                                );
                            }
                        }
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            }
        }
        Commands::State { batch, json: _ } => {
            if let Err(e) = session.model.set_batch_volume(batch) {
                Err(e.to_string())
            } else {
                let _ = session.run_brief_ingest(None, None, None);
                let state = session.snapshot_state();
                println!("{}", serde_json::to_string_pretty(&state).unwrap());
                Ok(())
            }
        }
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e),
    }
}

fn handle_project_cmd(session: &mut EngineSession, action: ProjectSubcommand) -> Result<(), String> {
    match action {
        ProjectSubcommand::New {
            name,
            root,
            template,
            batch,
            json,
        } => {
            session.model.set_batch_volume(batch).map_err(|e| e.to_string())?;
            let root_pb = root.map(PathBuf::from).unwrap_or_else(default_projects_root);
            let manifest = session
                .project_new(&name, &root_pb, &template, true)
                .map_err(|e| e.to_string())?;
            let status = session.project_status();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "project": manifest,
                        "status": status
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Created project '{}' at {} (id={}, {} files)",
                    manifest.name,
                    status.project_path.unwrap_or_default(),
                    manifest.project_id,
                    status.counts.total
                );
            }
            Ok(())
        }
        ProjectSubcommand::Load { path, json } => {
            let (manifest, integrity) = session
                .project_load(std::path::Path::new(&path), true)
                .map_err(|e| e.to_string())?;
            let status = session.project_status();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "project": manifest,
                        "integrity": integrity,
                        "status": status
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Loaded '{}' (id={}, schema={}, N={} units, TCO ¥{:.0}, files={}+{}+{}+{}={}, verified={}/{})",
                    manifest.name,
                    manifest.project_id,
                    manifest.schema_version,
                    manifest.studio_state.batch_volume,
                    manifest.studio_state.bom.unit_tco_cny,
                    status.counts.brief,
                    status.counts.explore,
                    status.counts.tune,
                    status.counts.ship,
                    status.counts.total,
                    integrity.verified,
                    status.counts.total
                );
            }
            Ok(())
        }
        ProjectSubcommand::Save {
            path,
            snapshot,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&path), true)
                .map_err(|e| e.to_string())?;
            let manifest = session
                .project_save(snapshot.as_deref())
                .map_err(|e| e.to_string())?;
            let status = session.project_status();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "project": manifest,
                        "status": status
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Saved '{}' ({} tracked files, dirty={})",
                    manifest.name, status.counts.total, status.dirty
                );
            }
            Ok(())
        }
        ProjectSubcommand::SaveAs {
            from,
            dest,
            name,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&from), true)
                .map_err(|e| e.to_string())?;
            let manifest = session
                .project_save_as(std::path::Path::new(&dest), &name)
                .map_err(|e| e.to_string())?;
            let status = session.project_status();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "project": manifest,
                        "status": status
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Cloned project -> '{}' at {} (new_id={}, {} files)",
                    manifest.name,
                    status.project_path.unwrap_or_default(),
                    manifest.project_id,
                    status.counts.total
                );
            }
            Ok(())
        }
        ProjectSubcommand::Close {
            path,
            save,
            force_discard,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&path), true)
                .map_err(|e| e.to_string())?;
            let rep = session
                .project_close(save, force_discard)
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Closed '{}' (saved_before_close={})",
                    rep.closed_project_name, rep.saved_before_close
                );
            }
            Ok(())
        }
        ProjectSubcommand::Status { path, json } => {
            let (_, integrity) = session
                .project_load(std::path::Path::new(&path), true)
                .map_err(|e| e.to_string())?;
            let status = session.project_status();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "status": status,
                        "integrity": integrity
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "=== Project Status: {} ===\nPath: {}\nBatch: {} units | Unit TCO: ¥{:.0} | Stage: {:?} | Zoom: {:?}\nFiles: {} Brief + {} Explore + {} Tune + {} Ship = {} total (verified={}, modified={}, missing={})\nDirty: {} | DeliveryStale: {} | Snapshots: {}",
                    status.name.clone().unwrap_or_default(),
                    status.project_path.clone().unwrap_or_default(),
                    status.batch_volume.unwrap_or(0),
                    status.unit_tco_cny.unwrap_or(0.0),
                    status.active_stage,
                    status.zoom_level,
                    status.counts.brief,
                    status.counts.explore,
                    status.counts.tune,
                    status.counts.ship,
                    status.counts.total,
                    integrity.verified,
                    integrity.modified,
                    integrity.missing,
                    status.dirty,
                    status.delivery_stale,
                    status.recent_snapshots.len()
                );
            }
            Ok(())
        }
        ProjectSubcommand::List { root, json } => {
            let root_pb = root.map(PathBuf::from).unwrap_or_else(default_projects_root);
            let cards = list_projects_in_workspace(&root_pb);
            if json {
                println!("{}", serde_json::to_string_pretty(&cards).unwrap());
            } else {
                println!(
                    "=== Project Hub ({}, {} projects) ===",
                    root_pb.display(),
                    cards.len()
                );
                for c in &cards {
                    println!(
                        "  {:32} | N={:<4} | TCO ¥{:>6.0} | 8-Gate={} | files={}+{}+{}+{}={} | {:?}",
                        c.folder_name,
                        c.batch_volume,
                        c.unit_tco_cny,
                        if c.all_gates_passed { "PASS" } else { "OPEN" },
                        c.counts.brief,
                        c.counts.explore,
                        c.counts.tune,
                        c.counts.ship,
                        c.counts.total,
                        c.active_stage
                    );
                }
            }
            Ok(())
        }
        ProjectSubcommand::Seed { root, json } => {
            let root_pb = root.map(PathBuf::from).unwrap_or_else(default_projects_root);
            let cards = seed_three_workspace_projects(&root_pb)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&cards).unwrap());
            } else {
                println!(
                    "=== Seeded {} Verified .solidproj/ Projects under {} ===",
                    cards.len(),
                    root_pb.display()
                );
                for c in &cards {
                    println!(
                        "  {:32} | id={} | N={:<4} | TCO ¥{:>6.0} | files={}+{}+{}+{}={} | 8-Gate={}",
                        c.folder_name,
                        c.project_id,
                        c.batch_volume,
                        c.unit_tco_cny,
                        c.counts.brief,
                        c.counts.explore,
                        c.counts.tune,
                        c.counts.ship,
                        c.counts.total,
                        if c.all_gates_passed { "PASS" } else { "OPEN" }
                    );
                }
            }
            Ok(())
        }
    }
}

fn handle_fs_cmd(session: &mut EngineSession, action: FsSubcommand) -> Result<(), String> {
    match action {
        FsSubcommand::List {
            project,
            stage,
            rel_dir,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let entries = session
                .fs_list(&stage, rel_dir.as_deref())
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&entries).unwrap());
            } else {
                println!("=== {} files (stage={}) ===", entries.len(), stage);
                for e in &entries {
                    println!(
                        "  [{:8}] {:54} {:>10} B  {}  sha256={}..",
                        e.stage,
                        e.path,
                        e.size_bytes,
                        e.status,
                        &e.sha256[..e.sha256.len().min(12)]
                    );
                }
            }
            Ok(())
        }
        FsSubcommand::Read {
            project,
            rel_path,
            max_bytes,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let res = session
                .fs_read(&rel_path, max_bytes)
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else if res.is_binary {
                println!(
                    "[BINARY] {} ({} B, {}, sha256={})",
                    res.path,
                    res.size_bytes,
                    res.format_magic.unwrap_or_default(),
                    res.sha256
                );
            } else {
                println!("{}", res.content.unwrap_or_default());
            }
            Ok(())
        }
        FsSubcommand::Write {
            project,
            rel_path,
            content,
            stage,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let entry = session
                .fs_write(&rel_path, &content, stage.as_deref())
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&entry).unwrap());
            } else {
                println!("Wrote {} ({} B)", entry.path, entry.size_bytes);
            }
            Ok(())
        }
        FsSubcommand::Import {
            project,
            source,
            stage,
            mode,
            subpath,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let entry = session
                .fs_import_asset(
                    std::path::Path::new(&source),
                    &stage,
                    &mode,
                    subpath.as_deref(),
                    None,
                    None,
                )
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&entry).unwrap());
            } else {
                println!("Imported -> {} ({} B)", entry.path, entry.size_bytes);
            }
            Ok(())
        }
        FsSubcommand::Move {
            project,
            src,
            dst,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let entry = session
                .fs_move_or_copy(&src, &dst, "move")
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&entry).unwrap());
            } else {
                println!("Moved {} -> {}", src, entry.path);
            }
            Ok(())
        }
        FsSubcommand::Copy {
            project,
            src,
            dst,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let entry = session
                .fs_move_or_copy(&src, &dst, "copy")
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&entry).unwrap());
            } else {
                println!("Copied {} -> {}", src, entry.path);
            }
            Ok(())
        }
        FsSubcommand::Delete {
            project,
            rel_path,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let res = session
                .fs_delete(&rel_path, false)
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Soft-deleted {} -> {} (recoverable={})",
                    res.path, res.trash_rel_path, res.recoverable
                );
            }
            Ok(())
        }
        FsSubcommand::Restore {
            project,
            rel_path,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let res = session
                .fs_delete(&rel_path, true)
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!("Restored {} from {}", res.path, res.trash_rel_path);
            }
            Ok(())
        }
    }
}

fn handle_print_cmd(session: &mut EngineSession, action: PrintSubcommand) -> Result<(), String> {
    match action {
        PrintSubcommand::Devices {
            include_virtual,
            json,
        } => {
            let devs = session.printer_list_devices(include_virtual);
            if json {
                println!("{}", serde_json::to_string_pretty(&devs).unwrap());
            } else {
                println!("=== Direct 3D Print Bay Devices ({}) ===", devs.len());
                for d in &devs {
                    println!(
                        "  [{}] {} | {} | bed={}×{}×{} mm | state={} | trays={}",
                        d.printer_id,
                        d.name,
                        d.protocol,
                        d.bed_mm[0],
                        d.bed_mm[1],
                        d.bed_mm[2],
                        d.state,
                        d.ams_trays.len()
                    );
                }
            }
            Ok(())
        }
        PrintSubcommand::Slice {
            parts,
            printer,
            material,
            layer_height,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let mf = session
                .printer_slice_plate((!parts.is_empty()).then_some(parts.as_slice()), &printer, &material, layer_height, out_pb.as_deref())
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&mf).unwrap());
            } else {
                println!(
                    "=== Sliced {} Parts onto {}×{}×{} mm PEI Bed ({} layers @ {:.2} mm) ===",
                    mf.part_count, mf.bed_mm[0], mf.bed_mm[1], mf.bed_mm[2], mf.total_layers, mf.layer_height_mm
                );
                println!(
                    "Filament : {:.1} g {} (¥{:.0}) | Est Time: {} ({} min) | Overhangs: {} | First Layer OK: {}",
                    mf.filament_grams,
                    mf.material,
                    mf.filament_cost_cny,
                    mf.estimated_time_label,
                    mf.estimated_time_min,
                    mf.overhang_warnings,
                    mf.first_layer_ok
                );
                println!(
                    "Package  : {} ({} B, sha256={}..)",
                    mf.gcode_3mf_path,
                    mf.gcode_3mf_size_bytes,
                    solid_domain::prefix(&mf.gcode_3mf_sha256, 12)
                );
                println!(
                    "Preview  : {} ({} tris, {} B, sha256={}..)",
                    mf.preview_meshbin_path,
                    mf.total_triangles,
                    mf.preview_meshbin_size_bytes,
                    solid_domain::prefix(&mf.preview_meshbin_sha256, 12)
                );
            }
            Ok(())
        }
        PrintSubcommand::Start {
            manifest_sha256,
            revision,
            printer,
            job,
            tray,
            confirmed,
            json,
        } => {
            let st = session
                .printer_send_and_start(&printer, &job, tray, confirmed, manifest_sha256.as_deref().zip(revision.as_deref()))
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                println!(
                    "[{}] {} | {} | Layer {}/{} | Nozzle {:.0}/{:.0}°C Bed {:.0}/{:.0}°C",
                    st.printer_id,
                    st.state,
                    st.message,
                    st.current_layer,
                    st.total_layers,
                    st.nozzle_current_c,
                    st.nozzle_target_c,
                    st.bed_current_c,
                    st.bed_target_c
                );
            }
            Ok(())
        }
        PrintSubcommand::Status {
            printer,
            action: act,
            target_layer,
            json,
        } => {
            let st = session
                .printer_control_status(&printer, &act, target_layer)
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                println!(
                    "[{}] {} | Layer {}/{} ({:.1}%) | {}",
                    st.printer_id, st.state, st.current_layer, st.total_layers, st.progress_pct, st.message
                );
            }
            Ok(())
        }
    }
}

fn handle_assembly_cmd(session: &mut EngineSession, action: AssemblySubcommand) -> Result<(), String> {
    match action {
        AssemblySubcommand::Load {
            path,
            batch,
            out,
            name,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let loaded = session.cad_load_assembly(
                std::path::Path::new(&path),
                batch,
                out_pb.as_deref(),
                name.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&loaded.assembly).unwrap());
            } else {
                let a = &loaded.assembly;
                println!(
                    "=== Loaded Universal CAD Assembly '{}' ({}, N={}) ===",
                    a.assembly_name, a.source_format, a.batch_qty
                );
                println!(
                    "Parts: {} | Units: {} | Total Unit Cost: ¥{:.2} | Tooling: ¥{:.0}",
                    a.rollup.total_parts,
                    a.rollup.unit_count,
                    a.rollup.total_unit_cost_cny,
                    a.rollup.total_tooling_cny
                );
                println!("Graph: {}", loaded.assembly_json_path.display());
            }
            Ok(())
        }
        AssemblySubcommand::SliceBeads {
            stl,
            part_id,
            layer_height,
            nozzle,
            infill_pct,
            infill_pattern,
            wall_loops,
            support,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.fab_slice_beads(
                part_id.as_deref(),
                Some(std::path::Path::new(&stl)),
                layer_height,
                nozzle,
                infill_pct,
                &infill_pattern,
                wall_loops,
                support,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Makepad Fab SBD1 Sliced '{}' ({} layers, {} moves) ===",
                    rep.part_id, rep.layer_count, rep.total_moves
                );
                println!(
                    "Roles    : outer={} inner={} infill={} ({}) support={} travel={} top_bottom={}",
                    rep.role_counts.outer_wall,
                    rep.role_counts.inner_wall,
                    rep.role_counts.infill,
                    rep.infill_pattern,
                    rep.role_counts.support,
                    rep.role_counts.travel,
                    rep.role_counts.top_bottom
                );
                println!(
                    "Beads    : {} ({} B, sha256={}..)",
                    rep.beads_path,
                    rep.beads_size_bytes,
                    solid_domain::prefix(&rep.beads_sha256, 12)
                );
                println!(
                    "3MF      : {} (sha256={}..)",
                    rep.gcode_3mf_path,
                    solid_domain::prefix(&rep.gcode_3mf_sha256, 12)
                );
            }
            Ok(())
        }
        AssemblySubcommand::DeliverUnits {
            path,
            batch,
            out,
            json,
        } => {
            let out_root = PathBuf::from(&out);
            session.cad_load_assembly(
                std::path::Path::new(&path),
                batch,
                Some(&out_root.join("_assembly")),
                None,
            )?;
            let rep = session.deliver_by_atomic_units(Some(&out_root.join("units")), None)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Unit-Packaged Delivery '{}' ({} units, {} files) ===",
                    rep.assembly_name, rep.total_units, rep.total_files
                );
                println!("Manifest : {} (sha256={}..)", rep.manifest_path, solid_domain::prefix(&rep.manifest_sha256, 12));
            }
            Ok(())
        }
        AssemblySubcommand::MoldDemold {
            mesh,
            pull_axis,
            batch,
            steel,
            cavities,
            json,
        } => {
            let rep = session.mold_analyze_demold(
                Some(std::path::Path::new(&mesh)),
                None,
                pull_axis.as_deref(),
                batch,
                &steel,
                cavities,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Mold Demold (axis={}, safe={:.1}%, risk={:.1}%, undercut={:.1}%, sliders={}) ===",
                    rep.pull_axis, rep.safe_draft_pct, rep.risk_draft_pct, rep.undercut_pct, rep.slider_count
                );
            }
            Ok(())
        }
        AssemblySubcommand::MoldMorph {
            mesh,
            step,
            batch,
            fillet_mm,
            draft_deg,
            wall_mm,
            commit_step,
            out,
            json,
        } => {
            let sp = step.map(PathBuf::from);
            let out_pb = out.map(PathBuf::from);
            let rep = session.mold_simulate_dfm_morph(
                Some(std::path::Path::new(&mesh)),
                None,
                sp.as_deref(),
                batch,
                fillet_mm,
                draft_deg,
                true,
                wall_mm,
                commit_step,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Mold geometry {}. Fillets {}, sampled rim displacement {:.3} mm, estimated tooling savings ¥{:.2}. Strength not evaluated.",
                    rep.blocked_reason.as_deref().unwrap_or("verified"), rep.fillet_edge_count,
                    rep.max_exterior_delta_mm, rep.mold_savings_cny
                );
            }
            Ok(())
        }
        AssemblySubcommand::CncAnalyze {
            mesh,
            batch,
            material,
            cutter_mm,
            enlarge_fillet_mm,
            json,
        } => {
            let rep = session.cnc_analyze_toolpath(
                Some(std::path::Path::new(&mesh)),
                None,
                batch,
                &material,
                cutter_mm,
                enlarge_fillet_mm,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== CNC Toolpath ({}, removal={:.1}%, 3ax setups={}, sharp_corners={}) ===",
                    rep.material, rep.removal_pct, rep.setups_3axis, rep.sharp_corner_count
                );
            }
            Ok(())
        }
        AssemblySubcommand::SlaAnalyze {
            mesh,
            batch,
            layer_mm,
            wall_mm,
            resin,
            json,
        } => {
            let rep = session.sla_analyze_orientation(
                Some(std::path::Path::new(&mesh)),
                None,
                batch,
                layer_mm,
                wall_mm,
                &resin,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                if let Some(option)=rep.options.iter().find(|o|o.recommended) {
                    println!("=== SLA Orientation (rec={}, layers={}, unit ¥{:.2}) ===",
                        option.option_id, option.total_layers, option.unit_cost_cny);
                } else {
                    println!("SLA orientation requires review. No pose cleared the suction screen.");
                }
            }
            Ok(())
        }
        AssemblySubcommand::Allocate {
            assembly_json,
            batch,
            strategy,
            budget,
            min_sf,
            json,
        } => {
            let rep = session.assembly_optimize_process_mix(
                Some(std::path::Path::new(&assembly_json)),
                None,
                batch,
                &strategy,
                budget,
                min_sf,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Global Allocator ('{}', N={}, strategy={}, unit ¥{:.2}, tooling ¥{:.0}, top2={:.1}%) ===",
                    rep.assembly_name, rep.batch_qty, rep.strategy, rep.total_unit_tco_cny, rep.total_tooling_cny, rep.top2_share_pct
                );
            }
            Ok(())
        }
        AssemblySubcommand::DfmDelta {
            assembly_json,
            batch,
            json,
        } => {
            let rep = session.assembly_evaluate_dfm_delta(
                None,
                Some(std::path::Path::new(&assembly_json)),
                batch,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== DFM Delta ('{}', N={}, cur ¥{:.2} -> pot ¥{:.2}, batch save ¥{:.0}) ===",
                    rep.assembly_name, rep.batch_qty, rep.current_unit_tco_cny, rep.potential_after_all_dfm_unit_cny, rep.pending_batch_savings_cny
                );
            }
            Ok(())
        }
        AssemblySubcommand::Materials {
            action,
            id,
            category,
            query,
            min_yield,
            max_cost,
            process,
            json,
        } => {
            let rep = session.mold_material_library(
                &action,
                id.as_deref(),
                category.as_deref(),
                query.as_deref(),
                min_yield,
                max_cost,
                process.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Mold Material Library (action={}, returned={}/{}) ===",
                    rep.action, rep.returned_count, rep.total_catalog_count
                );
                for m in rep.materials.iter().take(12) {
                    println!(
                        "  {:18} | {:10} | E={:7.0} MPa | Sy={:5.1} MPa | shrink={:.2}%/{:.2}% | ¥{:>5.1}/kg",
                        m.material_id, m.category, m.modulus_mpa, m.yield_mpa, m.shrink_flow_pct, m.shrink_trans_pct, m.cost_cny_per_kg
                    );
                }
            }
            Ok(())
        }
        AssemblySubcommand::PackCool {
            mesh,
            material,
            batch,
            write_openfoam_case,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.mold_simulate_packing_cooling(
                Some(std::path::Path::new(&mesh)),
                None,
                Some(&material),
                None,
                None,
                None,
                batch,
                write_openfoam_case,
                false,
                out_pb.as_deref(),
                Default::default(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Packing & Cooling ({}, {}) | conf {:.1}s vs straight {:.1}s (save {:.1}s / ¥{:.2}/pc) | sink {:.3}mm ===",
                    rep.part_id, rep.material_id, rep.conformal.cooling_time_s, rep.straight.cooling_time_s, rep.cycle_time_saved_s, rep.unit_cost_savings_cny, rep.max_sink_mark_mm
                );
            }
            Ok(())
        }
        AssemblySubcommand::WarpageFea {
            mesh,
            material,
            cooling,
            tolerance_mm,
            export_calculix_inp,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.mold_simulate_warpage_fea(
                Some(std::path::Path::new(&mesh)),
                None,
                Some(&material),
                &cooling,
                Some(tolerance_mm),
                export_calculix_inp,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Hex8 Warpage FEA ({}, {}, {}) | {} elems ({} DOFs, {} PCG iters) | max={:.3}mm flat={:.3}mm pass={} ===",
                    rep.part_id, rep.material_id, rep.cooling_layout, rep.hex_element_count, rep.dof_count, rep.pcg_iterations, rep.max_warpage_mm, rep.flatness_error_mm, rep.pass
                );
            }
            Ok(())
        }
        AssemblySubcommand::UndercutEjector {
            mesh,
            pull_axis,
            material,
            pin_dia,
            json,
        } => {
            let rep = session.mold_verify_undercut_ejector(
                Some(std::path::Path::new(&mesh)),
                None,
                &pull_axis,
                Some(&material),
                Some(pin_dia),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== BVH Undercut & Ejector ({}, axis={}) | undercuts={}/{} ({} pockets) | F_demold={:.2}kN | pins={} pass={} ===",
                    rep.part_id, rep.pull_axis, rep.undercut_tri_count, rep.total_tri_count, rep.pocket_count, rep.demold_force_kn, rep.ejector_pins.len(), rep.ejection_pass
                );
            }
            Ok(())
        }
        AssemblySubcommand::ImportStep {
            path,
            deflection_mm,
            batch,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.cad_import_step(
                std::path::Path::new(&path),
                deflection_mm,
                batch,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== OCCT STEP Import ({} | cache_hit={} | {} ms) | {} parts | {:.2} cm³ | {:.1}×{:.1}×{:.1} mm ===",
                    rep.occt_version, rep.cache_hit, rep.solve_time_ms, rep.part_count, rep.total_volume_cm3, rep.bbox_mm[0], rep.bbox_mm[1], rep.bbox_mm[2]
                );
            }
            Ok(())
        }
        AssemblySubcommand::DfmBrep {
            input,
            part_id,
            input_sha256,
            process,
            draft_deg,
            fillet_mm,
            shell_wall_mm,
            shrinkage_pct,
            cnc_corner_r_mm,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let selected = solid_occt::dfm_input(
                std::path::Path::new(&input), part_id.as_deref(), input_sha256.as_deref(), session.assembly.as_ref()
            ).map_err(|e|e.to_string())?;
            let rep = session.cad_apply_dfm_brep(
                &selected,
                &process,
                draft_deg,
                fillet_mm,
                shell_wall_mm,
                shrinkage_pct,
                cnc_corner_r_mm,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== DFM B-Rep ({}, backend={}, roundtrip={}, valid={}) | vol {:.2} -> {:.2} cm³ ({:+.2}%) ===",
                    rep.process, rep.geometry_backend, rep.roundtrip_reread_ok, rep.valid_solid, rep.before_volume_cm3, rep.after_volume_cm3, rep.volume_delta_pct
                );
            }
            Ok(())
        }
        AssemblySubcommand::FeaLoad {
            mesh,
            material,
            load_n,
            load_axis,
            fixed_end,
            export_calculix_inp,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.fea_analyze_load(
                Some(std::path::Path::new(&mesh)),
                None,
                Some(&material),
                load_n,
                &load_axis,
                &fixed_end,
                export_calculix_inp,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== 3D Hex8 FEA ({}, {}, {:.2}N {}) | disp={:.3}mm | VM={:.2}MPa | FoS={:.2}x [{}] | mass={:.1}g ===",
                    rep.part_id, rep.material_id, rep.load_n, rep.load_axis, rep.max_disp_mm, rep.max_von_mises_mpa, rep.min_fos, rep.verdict, rep.mass_g
                );
            }
            Ok(())
        }
        AssemblySubcommand::FeaCompare {
            mesh,
            load_n,
            load_axis,
            fixed_end,
            batch,
            min_fos,
            json,
        } => {
            let rep = session.fea_compare_materials(
                Some(std::path::Path::new(&mesh)),
                None,
                None,
                load_n,
                &load_axis,
                &fixed_end,
                batch,
                min_fos,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== FEA Material Compare ({}, {:.2}N, N={}) | Rec: {} ({}) ===",
                    rep.part_id, rep.load_n, rep.batch_qty, rep.recommended_material_id, rep.recommended_process
                );
                for r in &rep.rows {
                    println!(
                        "  #{} {:14} ({:4}) | VM {:6.2} MPa | disp {:6.3} mm | FoS {:5.2}x [{}] | {:6.1}g | ¥{:6.2}",
                        r.rank, r.material_id, r.process, r.max_von_mises_mpa, r.max_disp_mm, r.min_fos, r.verdict, r.mass_g, r.est_unit_cost_cny
                    );
                }
            }
            Ok(())
        }
        AssemblySubcommand::ExportPack {
            assembly,
            batch,
            out,
            material,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.export_process_deliverables(
                Some(std::path::Path::new(&assembly)),
                batch,
                out_pb.as_deref(),
                None,
                Some(&material),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== 4-Process Deliverables '{}' (N={}, {} files, validated={}) -> {} ===",
                    rep.assembly_name, rep.batch_qty, rep.total_files, rep.all_validated, rep.out_dir
                );
            }
            Ok(())
        }
        AssemblySubcommand::DispatchPrint {
            file,
            profile,
            mode,
            endpoint, manifest, manifest_sha256, revision,
            json,
        } => {
            use solid_deliver::printer_dispatch::{dispatch_released, Receipt};
            let file=std::path::Path::new(&file);
            let rep=match (manifest.as_deref(),manifest_sha256.as_deref(),revision.as_deref()) {
                (Some(path),Some(sha256),Some(revision))=>dispatch_released(
                    file,&profile,&mode,endpoint.as_deref(),None,
                    Receipt{manifest:std::path::Path::new(path),sha256,revision},
                )?,
                (None,None,None) if mode.trim().eq_ignore_ascii_case("dry_run")=>
                    session.printer_dispatch_job(file,&profile,&mode,endpoint.as_deref(),None)?,
                _=>return Err("Provide --manifest, --manifest-sha256 and --revision or use --mode dry_run for a local preview".into())
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Print Dispatch {} ({}, mode={}, status={}, fits={}, {:.1}min, {:.1}g) ===",
                    rep.job_id, rep.printer_profile, rep.effective_mode, rep.status, rep.fits_build_volume, rep.estimated_duration_min, rep.estimated_material_g
                );
            }
            Ok(())
        }
        AssemblySubcommand::OctosOptimize {
            assembly,
            batch,
            target_cost,
            min_load_kg,
            min_fos,
            lock,
            json,
        } => {
            let rep = session.octos_optimize_design(
                Some(std::path::Path::new(&assembly)),
                batch,
                target_cost,
                min_load_kg,
                min_fos,
                &lock,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("=== Octos Optimize '{}' (N={}, rec={}) ===", rep.assembly_name, rep.batch_qty, rep.recommended_plan_id);
                for p in &rep.plans {
                    println!(
                        "  [{}]{} ¥{:.2}/unit | capex ¥{:.0} | FoS {:.2}x | cost_ok={} fos_ok={}",
                        p.plan_id,
                        if p.recommended { " ★" } else { "" },
                        p.unit_tco_cny,
                        p.mold_capex_cny,
                        p.min_fos,
                        p.meets_cost_target,
                        p.meets_fos_target
                    );
                }
            }
            Ok(())
        }
        AssemblySubcommand::SlaSliceTiles {
            mesh,
            part_id,
            tilt_deg,
            layer_height,
            hollow,
            wall_mm,
            lattice,
            drain_holes,
            printer_arch,
            out_sld,
            json,
        } => {
            let out_pb = out_sld.map(PathBuf::from);
            let rep = session.sla_slice_tiles(
                Some(std::path::Path::new(&mesh)),
                part_id.as_deref(),
                tilt_deg,
                layer_height,
                hollow,
                wall_mm,
                lattice,
                drain_holes,
                &printer_arch,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== SLA SLD1 '{}' ({}, {} slices / {} phys, {:.1}% resin saved, {} RLE rects, {} hatch vecs, islands={}, suction {}->{}, peak peel {:.2}N) ===",
                    rep.part_id,
                    rep.printer_arch,
                    rep.sliced_layer_count,
                    rep.physical_layer_count,
                    rep.resin_savings_pct,
                    rep.total_rle_rects,
                    rep.total_hatch_vectors,
                    rep.island_count,
                    rep.suction_cups_before_drain,
                    rep.suction_cups_after_drain,
                    rep.peak_peel_force_n
                );
            }
            Ok(())
        }
        AssemblySubcommand::MdoMix {
            assembly,
            initial_batch,
            scale_batch,
            scenario,
            load_kg,
            min_fos,
            surface_grade,
            json,
        } => {
            let rep = session.mdo_recommend_process_mix(
                None,
                Some(std::path::Path::new(&assembly)),
                initial_batch,
                scale_batch,
                &scenario,
                load_kg,
                min_fos,
                &surface_grade,
                None,
                &[],
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::SizeWall {
            mesh,
            scenario,
            load_n,
            target_fos,
            max_deflection_mm,
            batch,
            json,
        } => {
            let rep = session.fea_size_wall_anisotropic(
                Some(std::path::Path::new(&mesh)),
                None,
                &scenario,
                load_n,
                target_fos,
                max_deflection_mm,
                None,
                None,
                batch,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::DatumLock { assembly, json } => {
            let rep = session.datum_lock_and_offset(
                None,
                Some(std::path::Path::new(&assembly)),
                &[],
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::DeformedFit {
            assembly,
            auto_compensate,
            json,
        } => {
            let rep = session.assembly_verify_deformed_fit(
                None,
                Some(std::path::Path::new(&assembly)),
                auto_compensate,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::MonteCarloYield {
            assembly,
            trials,
            seed,
            json,
        } => {
            let rep = session.assembly_monte_carlo_yield(
                None,
                Some(std::path::Path::new(&assembly)),
                trials,
                seed,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::ContactFit {
            assembly,
            load_kg,
            frames,
            json,
        } => {
            let rep = session.assembly_simulate_contact_fit(
                None,
                Some(std::path::Path::new(&assembly)),
                load_kg,
                frames,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::IsoDrawing {
            input,
            out_pdf,
            material,
            finish,
            batch,
            json,
        } => {
            let rep = session.drawing_export_iso_2d_pdf(
                Some(std::path::Path::new(&input)),
                None,
                Some(std::path::Path::new(&out_pdf)),
                material.as_deref(),
                finish.as_deref(),
                batch,
                None,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== ISO 128 2D PDF '{}' ({} bytes, {} segs, {} hatches, {} callouts) -> {} ===",
                    rep.part_id,
                    rep.pdf_size_bytes,
                    rep.vector_segment_count,
                    rep.hatch_line_count,
                    rep.callouts.len(),
                    rep.pdf_path
                );
            }
            Ok(())
        }
    }
}

fn fail(msg: &str) -> ExitCode {
    eprintln!("error: {}", msg);
    ExitCode::FAILURE
}
