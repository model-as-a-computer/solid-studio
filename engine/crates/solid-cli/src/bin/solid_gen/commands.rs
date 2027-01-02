use super::{AssemblySubcommand, FsSubcommand, PrintSubcommand, ProjectSubcommand};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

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
    /// Recover a separate review assembly from source URDF visuals and joint frames.
    UrdfRecover {
        #[arg(long)]
        urdf: PathBuf,
        /// New output directory. Existing directories are never replaced.
        #[arg(long)]
        out: PathBuf,
        /// Only after publication, score the recovered assembly against pinned RP1 STEP files.
        #[arg(long)]
        verify_rp1: Option<PathBuf>,
    },
    /// Check pinned RP1 manufacturing assets, actual STEP imports, quotes and slices.
    Rp1Check {
        /// Folder containing original STEP and XLSX files (see engine/qa/rp1).
        #[arg(long)]
        fixtures: PathBuf,
        /// Original URDF with its relative mesh files.
        #[arg(long)]
        urdf: PathBuf,
    },
    /// Read the Adora Nano and SO-ARM102 reference assets
    Ingest {
        #[arg(long)]
        adora_dir: Option<String>,
        #[arg(long)]
        so102_dir: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Compare four Adora reference plans at different batch sizes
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
    /// Inspect reference costs at system, module, subassembly and part level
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
    /// Inspect a STEP solid or apply supported B-Rep edits with OCCT
    Occt {
        #[command(subcommand)]
        action: OcctSubcommand,
    },
    /// Screen M02 filling and optionally prepare constant-property OpenFOAM cases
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
    /// Manage .solidproj bundles and named snapshots
    Project {
        #[command(subcommand)]
        action: ProjectSubcommand,
    },
    /// Read, import or edit files inside the active .solidproj bundle
    Fs {
        #[command(subcommand)]
        action: FsSubcommand,
    },
    /// Review plates and operate the virtual printer
    Print {
        #[command(subcommand)]
        action: PrintSubcommand,
    },
    /// Import CAD assemblies, run studies and export revision-bound packages
    Assembly {
        #[command(subcommand)]
        action: AssemblySubcommand,
    },
    /// Inspect reference DFM checks and apply explicit decisions
    Dfm {
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        apply: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Inspect the reference BOM and batch costs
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
    /// Emit a project snapshot, a blank state or an explicitly selected example
    State {
        #[arg(long, conflicts_with_all = ["template", "batch"])]
        project: Option<std::path::PathBuf>,
        #[arg(long, default_value = solid_project::DEFAULT_TEMPLATE)]
        template: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
pub(super) enum MoldflowSubcommand {
    /// Inspect a recorded M02 solve or run constant-property VOF with Cross-WLF and Tait diagnostics
    #[command(name = "solve-3d")]
    Solve3d {
        #[arg(long)]
        out_dir: Option<String>,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        json: bool,
    },
    /// Export the M02 reference mesh in SM3D format
    ExportMeshbin {
        #[arg(long)]
        out: String,
        #[arg(long)]
        stl: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Project a proposed gate position onto the M02 shell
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
    /// Inspect STEP geometry using OCCT and report shape validity
    Inspect {
        #[arg(long)]
        input: String,
        #[arg(long)]
        json: bool,
    },
    /// Edit a STEP solid and read the result back with OCCT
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
