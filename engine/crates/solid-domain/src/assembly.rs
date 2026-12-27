use serde::{Deserialize, Serialize};

// =============================================================================
// ADR-15 Universal Zero-Hardcoding Assembly Engine + Real Fab Beads Types (v2.0)
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessKind {
    Mold,
    Cnc,
    SlsMjf,
    Fdm,
    Sla,
    StandardHardware,
}

impl ProcessKind {
    /// Recommended next checks, independent of any example model.
    pub fn study_guidance(self) -> &'static str {
        match self {
            Self::Fdm => "检查层向强度和悬垂，必要时调整摆放、加支撑或分件打印。",
            Self::Sla => "比较倾斜和贴底摆放。封闭腔体需排液、通气或取消抽壳。",
            Self::SlsMjf => "为封闭内腔增加连通的排粉口，检查拼盘间距。",
            Self::Cnc => "检查刀柄与深孔干涉。可比较翻面、五轴加工及放宽内角半径。",
            Self::Mold => {
                "检查拔模角和倒扣，尝试均匀壁厚、调整分型面或增加滑块，再复核充模和翘曲。"
            }
            Self::StandardHardware => "核对采购规格、设计载荷和价格。",
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Mold => "mold",
            Self::Cnc => "cnc",
            Self::SlsMjf => "sls_mjf",
            Self::Fdm => "fdm",
            Self::Sla => "sla",
            Self::StandardHardware => "standard_hardware",
        }
    }

    pub fn from_str_loose(s: &str) -> Option<Self> {
        let low = s.trim().to_ascii_lowercase();
        match low.as_str() {
            "mold" | "injection" | "injection_mold" | "alu_mold" | "steel_mold" | "开模"
            | "注塑" => Some(Self::Mold),
            "cnc" | "cnc_6061" | "machining" | "机加" => Some(Self::Cnc),
            "sls" | "mjf" | "sls_mjf" | "sls/mjf" | "pa12" | "pa12_gf" | "nylon_sinter"
            | "尼龙烧结" | "烧结" => Some(Self::SlsMjf),
            "fdm" | "3dp" | "print" | "petg" | "pet_cf" | "打印" => Some(Self::Fdm),
            "sla" | "resin" | "光敏" => Some(Self::Sla),
            "standard_hardware" | "standard" | "hardware" | "cots" | "buy" | "外购" | "标准件" => {
                Some(Self::StandardHardware)
            }
            _ => None,
        }
    }

    pub fn display_zh(&self) -> &'static str {
        match self {
            Self::Mold => "注塑开模",
            Self::Cnc => "CNC 金属机加",
            Self::SlsMjf => "SLS/MJF 尼龙烧结",
            Self::Fdm => "FDM 3D 打印",
            Self::Sla => "SLA 光敏树脂",
            Self::StandardHardware => "外购标准件/沿用",
        }
    }

    /// Exact ADR-20 / HD_DESIGN_SPEC Section 13 6-color process palette (`[r, g, b, a]`).
    pub fn rgba(&self) -> [f32; 4] {
        match self {
            Self::Fdm => [0.922, 0.541, 0.204, 1.0], // #eb8a34 Warm Orange
            Self::Sla => [0.643, 0.471, 0.949, 1.0], // #a478f2 Violet
            Self::Cnc => [0.333, 0.604, 1.000, 1.0], // #559aff Steel Blue
            Self::SlsMjf => [0.149, 0.816, 0.808, 1.0], // #26d0ce Turquoise
            Self::Mold => [0.314, 0.784, 0.522, 1.0], // #50c885 Emerald Green
            Self::StandardHardware => [0.553, 0.580, 0.651, 1.0], // #8d94a6 Cool Satin Grey
        }
    }

    pub fn color_hex(&self) -> &'static str {
        match self {
            Self::Mold => "#50c885",
            Self::Cnc => "#559aff",
            Self::SlsMjf => "#26d0ce",
            Self::Fdm => "#eb8a34",
            Self::Sla => "#a478f2",
            Self::StandardHardware => "#8d94a6",
        }
    }

    pub fn deliverable_label(&self) -> &'static str {
        match self {
            Self::Mold => "型腔 STEP、STL 与模流冷却分析",
            Self::Cnc => "零件 STEP、特征测量与尺寸检查图 PDF",
            Self::SlsMjf => "按粉材分箱 3MF 与抽粉检查",
            Self::Fdm => "Fab 切片 G-code、3MF 与 SBD 预览",
            Self::Sla => "SLD 分层与支撑参考 STL",
            Self::StandardHardware => "标准外购件采购 BOM (.csv)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionState {
    Pending,
    Exploring,
    Committed,
}

impl DecisionState {
    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pending" | "todo" | "待定" => Some(Self::Pending),
            "exploring" | "review" | "权衡" | "权衡中" => Some(Self::Exploring),
            "committed" | "ready" | "done" | "confirmed" | "定型" | "已定型" => {
                Some(Self::Committed)
            }
            _ => None,
        }
    }

    pub fn rgba(&self) -> [f32; 4] {
        match self {
            Self::Pending => [0.392, 0.455, 0.545, 1.0], // #64748b Cool Slate
            Self::Exploring => [0.961, 0.620, 0.043, 1.0], // #f59e0b Amber
            Self::Committed => [0.133, 0.773, 0.369, 1.0], // #22c55e Green
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorCodeMode {
    Process,
    Progress,
    Material,
}

impl ColorCodeMode {
    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "process" | "craft" | "工艺" => Some(Self::Process),
            "progress" | "status" | "state" | "进展" => Some(Self::Progress),
            "material" | "appearance" | "材质" => Some(Self::Material),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeelViewMode {
    Full,
    Peel,
    Interior,
    Section,
}

impl PeelViewMode {
    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "full" | "assembled" | "normal" | "整机" => Some(Self::Full),
            "peel" | "explode" | "exploded" | "展开" | "掀开" => Some(Self::Peel),
            "interior" | "inside" | "内部" => Some(Self::Interior),
            "section" | "cut" | "剖面" => Some(Self::Section),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartGeometryMetrics {
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub bbox_size_mm: [f32; 3],
    pub centroid_mm: [f32; 3],
    pub volume_cm3: f64,
    pub surface_area_cm2: f64,
    pub tri_count: usize,
    pub overhang_ratio: f32,
    pub is_thin_shell: bool,
    pub is_outer_cover: bool,
    pub is_tiny_hardware: bool,
    #[serde(default)]
    pub is_watertight: bool,
    #[serde(default)]
    pub boundary_edges: usize,
    #[serde(default)]
    pub geometry_sha256: Option<String>,
    /// Ordered f32 world coordinates in the component mesh. The shape
    /// fingerprint above deliberately ignores face order and winding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_sha256: Option<String>,
}

impl PartGeometryMetrics {
    pub fn printable_solid(&self) -> bool {
        self.is_watertight
            && self.volume_cm3.is_finite()
            && self.volume_cm3 > 0.
            && self.bbox_size_mm.iter().all(|v| v.is_finite() && *v > 0.)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessOptionQuote {
    pub process: ProcessKind,
    /// Explicit family for a fixed tooling route. None follows the quantity schedule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steel_tool: Option<bool>,
    pub label: String,
    pub recommended: bool,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub lead_time_label: String,
    pub print_time_min: Option<f64>,
    pub mass_g: f64,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartNode {
    pub part_id: String,
    pub display_name: String,
    pub parent_id: Option<String>,
    pub source_mesh_path: String,
    pub meshbin_path: String,
    pub unit_id: String,
    pub metrics: PartGeometryMetrics,
    pub peel_vector_mm: [f32; 3],
    pub peeled: bool,
    pub recommended_process: ProcessKind,
    pub assigned_process: ProcessKind,
    pub decision_state: DecisionState,
    pub options: Vec<ProcessOptionQuote>,
    pub rgba_process: [f32; 4],
    pub rgba_progress: [f32; 4],
    pub rgba_material: [f32; 4],
}

impl PartNode {
    /// Size is a procurement suggestion only. Manufacturing studies,
    /// assignment constraints and release all follow the selected role.
    pub fn is_purchased(&self) -> bool {
        self.assigned_process == ProcessKind::StandardHardware
    }

    pub fn refresh_colors(&mut self) {
        self.rgba_process = self.assigned_process.rgba();
        self.rgba_progress = self.decision_state.rgba();
    }

    pub fn active_rgba(&self, mode: ColorCodeMode) -> [f32; 4] {
        match mode {
            ColorCodeMode::Process => self.rgba_process,
            ColorCodeMode::Progress => self.rgba_progress,
            ColorCodeMode::Material => self.rgba_material,
        }
    }

    pub fn steel_tool(&self) -> Option<bool> {
        self.options
            .iter()
            .find(|q| q.process == ProcessKind::Mold)
            .and_then(|q| q.steel_tool)
    }

    pub fn selected_quote(&self) -> Option<&ProcessOptionQuote> {
        self.options
            .iter()
            .find(|o| o.process == self.assigned_process)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManufacturingUnit {
    pub unit_id: String,
    pub display_name: String,
    pub locked_indivisible: bool,
    pub process: ProcessKind,
    pub part_ids: Vec<String>,
    pub committed_count: usize,
    pub total_count: usize,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub deliverable_label: String,
    pub deliverable_ready: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyRollup {
    pub total_parts: usize,
    pub committed_parts: usize,
    pub exploring_parts: usize,
    pub pending_parts: usize,
    pub progress_pct: u8,
    pub unit_count: usize,
    pub locked_atomic_count: usize,
    pub remaining_by_process: std::collections::BTreeMap<String, usize>,
    /// Nonempty means the two cost fields are subtotals of priced members.
    /// Never count a thickness assumption or proxy stock as a product price.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unpriced_part_ids: Vec<String>,
    pub total_unit_cost_cny: f64,
    pub total_tooling_cny: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyGraph {
    pub schema_version: String,
    pub source_path: String,
    /// Fingerprint at import, including reference assets. Older graphs must be
    /// reloaded before requesting manufacturing files.
    #[serde(default)]
    pub loaded_source_sha256: String,
    pub source_format: String,
    pub assembly_name: String,
    pub batch_qty: u32,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub color_mode: ColorCodeMode,
    pub view_mode: PeelViewMode,
    pub peel_factor: f32,
    pub parts: Vec<PartNode>,
    pub units: Vec<ManufacturingUnit>,
    pub rollup: AssemblyRollup,
}

impl ManufacturingUnit {
    /// Only a locked group spanning multiple parts has a shared tool budget.
    pub fn shares_tool(&self) -> bool {
        self.locked_indivisible && self.part_ids.len() > 1
    }
}

impl AssemblyGraph {
    pub fn shares_tool(&self, p: &PartNode) -> bool {
        self.units
            .iter()
            .any(|u| u.unit_id == p.unit_id && u.shares_tool())
    }

    /// Recompute per-part colors, per-unit membership/costs/commit counts, and whole-assembly rollup.
    pub fn recompute_rollup(&mut self) {
        for p in &mut self.parts {
            if !p.metrics.printable_solid() {
                p.options.clear();
            }
            p.refresh_colors();
        }
        // Rebuild each unit's part_ids & totals cleanly from parts.
        for u in &mut self.units {
            u.part_ids.clear();
            u.committed_count = 0;
            u.total_count = 0;
            u.unit_cost_cny = 0.0;
            u.tooling_cost_cny = 0.0;
        }
        let mut unit_index: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for (idx, u) in self.units.iter().enumerate() {
            unit_index.insert(u.unit_id.clone(), idx);
        }
        for p in &self.parts {
            if let Some(&ui) = unit_index.get(&p.unit_id) {
                let u = &mut self.units[ui];
                u.part_ids.push(p.part_id.clone());
                u.total_count += 1;
                if p.decision_state == DecisionState::Committed {
                    u.committed_count += 1;
                }
                if let Some(q) = p.selected_quote() {
                    u.unit_cost_cny += q.unit_cost_cny;
                    u.tooling_cost_cny += q.tooling_cost_cny;
                }
            }
        }
        // Drop empty unlocked units so unit list stays tidy; keep locked units even if manually emptied.
        self.units
            .retain(|u| u.total_count > 0 || u.locked_indivisible);

        for u in &mut self.units {
            u.unit_cost_cny = (u.unit_cost_cny * 100.0).round() / 100.0;
            u.tooling_cost_cny = (u.tooling_cost_cny * 100.0).round() / 100.0;
            // Each member quote already includes its share of the tool.
            u.deliverable_label = u.process.deliverable_label().to_string();
            u.deliverable_ready = u.total_count > 0
                && u.committed_count == u.total_count
                && self
                    .parts
                    .iter()
                    .filter(|p| p.unit_id == u.unit_id)
                    .all(|p| p.selected_quote().is_some());
        }

        let total_parts = self.parts.len();
        let mut committed_parts = 0usize;
        let mut exploring_parts = 0usize;
        let mut pending_parts = 0usize;
        let mut remaining_by_process: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        let mut total_unit_cost_cny = 0.0_f64;
        let mut total_tooling_cny = 0.0_f64;

        for p in &self.parts {
            match p.decision_state {
                DecisionState::Committed => committed_parts += 1,
                DecisionState::Exploring => {
                    exploring_parts += 1;
                    *remaining_by_process
                        .entry(p.assigned_process.as_str().to_string())
                        .or_insert(0) += 1;
                }
                DecisionState::Pending => {
                    pending_parts += 1;
                    *remaining_by_process
                        .entry(p.assigned_process.as_str().to_string())
                        .or_insert(0) += 1;
                }
            }
            if let Some(q) = p.selected_quote() {
                total_unit_cost_cny += q.unit_cost_cny;
                total_tooling_cny += q.tooling_cost_cny;
            }
        }

        let progress_pct =
            ((committed_parts as f64 / total_parts.max(1) as f64) * 100.0).round() as u8;
        let locked_atomic_count = self.units.iter().filter(|u| u.locked_indivisible).count();

        self.rollup = AssemblyRollup {
            total_parts,
            committed_parts,
            exploring_parts,
            pending_parts,
            progress_pct,
            unit_count: self.units.len(),
            locked_atomic_count,
            remaining_by_process,
            unpriced_part_ids: self
                .parts
                .iter()
                .filter(|p| p.selected_quote().is_none())
                .map(|p| p.part_id.clone())
                .collect(),
            total_unit_cost_cny: (total_unit_cost_cny * 100.0).round() / 100.0,
            total_tooling_cny: (total_tooling_cny * 100.0).round() / 100.0,
        };
    }

    /// Compute current per-part 3D display translation offsets `[dx, dy, dz]` in mm based on
    /// `view_mode`, `peel_factor` (`0.0..=1.0`), and individual `part.peeled` toggles.
    pub fn compute_peel_offsets_mm(&self) -> std::collections::BTreeMap<String, [f32; 3]> {
        let mut out = std::collections::BTreeMap::new();
        let pf = self.peel_factor.clamp(0.0, 1.0);
        for p in &self.parts {
            let eff = match self.view_mode {
                PeelViewMode::Full => {
                    if p.peeled {
                        1.0_f32
                    } else {
                        0.0_f32
                    }
                }
                PeelViewMode::Peel => {
                    let base = if p.metrics.is_outer_cover {
                        pf
                    } else {
                        pf * 0.45
                    };
                    if p.peeled {
                        base.max(1.0)
                    } else {
                        base
                    }
                }
                PeelViewMode::Interior => {
                    if p.metrics.is_outer_cover || p.peeled {
                        1.0_f32.max(pf)
                    } else {
                        0.0_f32
                    }
                }
                PeelViewMode::Section => {
                    if p.peeled {
                        1.0_f32
                    } else {
                        0.0_f32
                    }
                }
            };
            out.insert(
                p.part_id.clone(),
                [
                    (p.peel_vector_mm[0] * eff * 100.0).round() / 100.0,
                    (p.peel_vector_mm[1] * eff * 100.0).round() / 100.0,
                    (p.peel_vector_mm[2] * eff * 100.0).round() / 100.0,
                ],
            );
        }
        out
    }
}
