use clap::{Subcommand, ValueEnum};

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum LengthUnit {
    Mm,
    Cm,
    In,
    M,
}

impl LengthUnit {
    pub(super) fn millimetres(self) -> f64 {
        match self {
            Self::Mm => 1.,
            Self::Cm => 10.,
            Self::In => 25.4,
            Self::M => 1000.,
        }
    }
}

#[derive(Subcommand)]
pub(super) enum AssemblySubcommand {
    /// Compare five manufacturing processes for one member without modifying the source
    Compare {
        #[arg(long)]
        path: std::path::PathBuf,
        /// Exact member ID. Optional for a file with one component.
        #[arg(long)]
        part_id: Option<String>,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long, value_enum, default_value = "mm")]
        stl_unit: LengthUnit,
        #[arg(long)]
        json: bool,
    },
    /// Read URDF, STEP, STL or 3MF and save the assembly graph and component meshes
    Load {
        #[arg(long, value_enum, default_value = "mm")]
        stl_unit: LengthUnit,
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
    /// Slice an STL or SM3D mesh with Makepad Fab and generate a bead preview and plate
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
    /// Group draft artifacts by manufacturing unit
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
    /// Estimate draft, parting line and side actions on a component mesh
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
    /// Preview mold design changes and measure the edited mesh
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
    /// Compare sampled three-axis and five-axis cutter access and stock removal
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
    /// Compare SLA orientations, hollowing, supports and drains on sliced masks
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
    /// Compare manufacturing costs at several batch sizes respecting unit locks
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
    /// Compare estimated savings and strength checks before and after design changes
    DfmDelta {
        #[arg(long)]
        assembly_json: String,
        #[arg(long)]
        batch: Option<u32>,
        #[arg(long)]
        json: bool,
    },
    /// Search the 50-entry material catalog and inspect grade or family estimates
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
    /// Estimate packing, sink marks and transient cooling for two channel layouts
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
    /// Estimate warpage with C3D8I elements and optionally check the same load system in CalculiX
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
    /// Measure undercuts using dual rays and estimate ejector pin stress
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
    /// Import a STEP assembly with OCCT and bake per-occurrence component meshes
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
    /// Apply supported edits to one STEP solid or transform one mesh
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
    /// Estimate linear elastic response using a voxel C3D8I mesh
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
    /// Compare materials under a shared load and fixture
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
    /// Export an unsigned process package for review, including CNC setup information without NC code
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
    /// Compare candidate manufacturing plans with cost, strength and DFM estimates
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
    /// Slice SLA masks and laser hatches and export an SLD1 reference preview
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
    /// Compare process and material choices including SLS/MJF PA12-GF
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
    /// Estimate wall and rib dimensions with anisotropy and creep allowances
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
    /// Inspect bore, flange and insert fits and propose offsets
    DatumLock {
        #[arg(long)]
        assembly: String,
        #[arg(long)]
        json: bool,
    },
    /// Check predicted deformed gaps and contacts
    DeformedFit {
        #[arg(long)]
        assembly: String,
        #[arg(long, default_value_t = true)]
        auto_compensate: bool,
        #[arg(long)]
        json: bool,
    },
    /// Estimate joint yield with repeatable tolerance samples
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
    /// Inspect swept contact and modeled snap-fit forces along an assembly path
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
    /// Export a dimensioned vector drawing of a selected component as PDF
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
