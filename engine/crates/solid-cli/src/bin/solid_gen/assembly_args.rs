use clap::Subcommand;
#[derive(Subcommand)]
pub(super) enum AssemblySubcommand {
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
