use super::{AssemblySubcommand, FsSubcommand, PrintSubcommand, ProjectSubcommand};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "solid-gen",
    version,
    about = "Solid Studio assembly analysis, process planning and project tools. Adora examples are for review only."
)]
pub(super) struct Cli {
    #[command(subcommand)]
    pub(super) command: Commands,
}

#[derive(Subcommand)]
pub(super) enum Commands {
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
pub(super) enum MoldflowSubcommand {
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
pub(super) enum OcctSubcommand {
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
