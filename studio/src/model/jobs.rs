//! Printer profiles, plans and delivery summaries.
use super::*;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdaptScopeMode {
    #[default]
    SinglePart, // 单件精调 (default, keeps v2.1.3 exact selected-part lock)
    IndivisibleUnit, // 不可分整组 (full manufacturing unit arranged together on stage)
}

impl AdaptScopeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::SinglePart => "单件精调",
            Self::IndivisibleUnit => "不可分整组",
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrinterProfile {
    #[default]
    BambuX1C, // Bambu Lab X1-Carbon (256×256×256 mm FDM)
    FormlabsForm4, // Formlabs Form 4 (200×125×210 mm MSLA)
    UnionTechSla,  // 联泰激光 SLA (450×450×350 mm Top-Down)
}

impl PrinterProfile {
    pub fn id(self) -> &'static str {
        match self {
            Self::BambuX1C => "bambu_x1c",
            Self::FormlabsForm4 => "formlabs_form4",
            Self::UnionTechSla => "uniontech_sla",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::BambuX1C => "Bambu X1C",
            Self::FormlabsForm4 => "Form 4 MSLA",
            Self::UnionTechSla => "联泰激光 SLA",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::BambuX1C => "Bambu X1C (256³ FDM)",
            Self::FormlabsForm4 => "Formlabs Form 4 (200×125 MSLA)",
            Self::UnionTechSla => "联泰工业激光 SLA (450³)",
        }
    }

    pub fn build_volume_mm(self) -> [f32; 3] {
        match self {
            Self::BambuX1C => [256.0, 256.0, 256.0],
            Self::FormlabsForm4 => [200.0, 125.0, 210.0],
            Self::UnionTechSla => [450.0, 450.0, 350.0],
        }
    }

    pub fn is_sla(self) -> bool {
        !matches!(self, Self::BambuX1C)
    }
}

#[derive(Clone, Debug)]
pub struct PrinterJobState {
    pub job_id: String,
    pub profile: PrinterProfile,
    pub file_path: PathBuf,
    pub file_label: String,
    pub file_size_bytes: u64,
    pub status: String,
    pub progress_pct: f32,
    pub layer_count: u32,
    pub est_duration_min: f32,
    pub est_material_g: f32,
    pub active: bool,
    pub queue_depth: usize,
}

impl Default for PrinterJobState {
    fn default() -> Self {
        Self {
            job_id: String::new(),
            profile: PrinterProfile::BambuX1C,
            file_path: PathBuf::new(),
            file_label: String::new(),
            file_size_bytes: 0,
            status: "idle".to_string(),
            progress_pct: 0.0,
            layer_count: 0,
            est_duration_min: 0.0,
            est_material_g: 0.0,
            active: false,
            queue_depth: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct OptimizerPlan {
    pub stress: HashMap<String, [f32; 4]>,
    pub plan_id: String,
    pub short_title: String,
    pub title_zh: String,
    pub recommended: bool,
    pub unit_tco_cny: f64,
    pub mold_capex_cny: f64,
    pub min_fos: f32,
    pub meets_cost_target: bool,
    pub meets_fos_target: bool,
    pub dfm_unit_savings_cny: f64,
    pub strategy: GlobalStrategy,
    /// Per-part process assignments computed by real FEA + TCO optimization.
    pub part_assignments: Vec<(String, ProcessKind)>,
    pub apply_mold_dfm: bool,
    pub apply_cnc_dfm: bool,
    pub apply_sla_dfm: bool,
    pub explanation_zh: String,
}

#[derive(Clone, Debug)]
pub struct OptimizerRunResult {
    pub revision: String,
    pub review_idx: Option<usize>,
    pub goal_prompt: String,
    pub batch_qty: u32,
    pub target_cost_cny: f64,
    pub load_kg: f32,
    pub min_fos_req: f32,
    pub plans: Vec<OptimizerPlan>,
    pub applied_idx: Option<usize>,
    pub hotspot_part_id: String,
    pub summary_zh: String,
}

#[derive(Clone, Debug, Default)]
pub struct DeliverableCategoryEntry {
    pub key: String,
    pub label_zh: String,
    pub ext_tag: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub primary_path: PathBuf,
    pub validated: bool,
}

#[derive(Clone, Debug, Default)]
pub struct UnitExportEntry {
    pub unit_id: String,
    pub display_name: String,
    pub process: ProcessKind,
    pub locked_indivisible: bool,
    pub part_count: usize,
    pub output_dir: PathBuf,
    pub artifact_summary: String,
}

#[derive(Clone, Debug, Default)]
pub struct AtomicDeliverySummary {
    pub sample_summary: String,
    pub acceptance: Option<solid_ingest::assembly::criteria::Record>,
    pub archive: Option<(PathBuf, String)>,
    pub gates: Vec<(String, bool)>,
    pub issues: Vec<String>,
    pub out_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub units_exported: Vec<UnitExportEntry>,
    pub categories: Vec<DeliverableCategoryEntry>,
    pub bom_csv_path: Option<PathBuf>,
    pub mold_report_html_path: Option<PathBuf>,
    pub fdm_gcode_path: Option<PathBuf>,
    pub cnc_nc_path: Option<PathBuf>,
    pub sla_supported_stl_path: Option<PathBuf>,
    pub total_files: usize,
    pub total_bytes: u64,
    pub all_validated: bool,
}
