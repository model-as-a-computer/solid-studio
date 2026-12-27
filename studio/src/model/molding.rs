//! Mold configuration and results from the current solve.
use super::*;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoldSubMode {
    #[default]
    Demold,
    DfmMorph,
    Moldflow,
    CoolingWarpage,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CoolingChannelKind {
    #[default]
    Conformal, // 随形水路 ★
    StraightDrilled, // 直钻水路 (传统基准)
}

impl CoolingChannelKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Conformal => "三维随形水路",
            Self::StraightDrilled => "传统直钻水路",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WarpageDisplayMode {
    Actual1x,
    #[default]
    Amplified5x, // 5× 翘曲放大 (默认，匹配 LD-19)
    Compensated, // 反变形预补偿 ✓
}

impl WarpageDisplayMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Actual1x => "1× 真实翘曲",
            Self::Amplified5x => "5× 放大对比",
            Self::Compensated => "反向位移预览",
        }
    }
}

pub use solid_ingest::resins::{
    find_resin_by_id, resin_catalog_50, resin_index_by_id, ResinMaterialSpec, RESIN_CATALOG_50,
};

pub use solid_domain::mold_inputs::MoldVariant;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoldSteel {
    #[default]
    Alu7075,
    P20,
    Steel718H,
}

impl MoldSteel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Alu7075 => "7075 铝模",
            Self::P20 => "P20 钢模",
            Self::Steel718H => "718H 永久钢模",
        }
    }

    pub fn life_label(self) -> &'static str {
        match self {
            Self::Alu7075 => "7075 铝模 · 3k–5k 模",
            Self::P20 => "P20 钢模 · 50k 模",
            Self::Steel718H => "718H 永久钢模 · 300k+ 模",
        }
    }

    pub fn metal(self) -> solid_domain::mold_inputs::ToolMetal {
        use solid_domain::mold_inputs::ToolMetal;
        match self {
            Self::Alu7075 => ToolMetal::Alu7075,
            Self::P20 => ToolMetal::P20,
            Self::Steel718H => ToolMetal::Steel718H,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MoldStageState {
    pub sub_mode: MoldSubMode,
    pub variant: MoldVariant,
    pub steel: MoldSteel,
    pub cavities: u8,
    pub phase_t: f32,
    pub playing: bool,
    pub show_cavity_core: bool,
    pub show_parting_line: bool,
    pub show_sliders: bool,
    pub show_ejectors: bool,
    pub show_draft_heatmap: bool,
    // LD-17A Mold DFM Morph 4 adaptation toggles
    pub morph_fillets: bool,
    pub morph_draft: bool,
    pub morph_pass_through: bool,
    pub morph_shell_uniform: bool,
    pub show_orig_ghost: bool,
    // ADR-19 / LD-19 v2.2 Cooling, Warpage & 50-Resin Physics Controls
    pub cooling_type: CoolingChannelKind,
    pub warpage_scale: WarpageDisplayMode,
    pub material_id: String,
    pub ejector_pin_dia_mm: f32,
    pub show_cooling_channels: bool,
    pub show_warpage_heatmap: bool,
    pub show_warpage_ghost: bool,
    pub show_ejector_stress: bool,
}

impl Default for MoldStageState {
    fn default() -> Self {
        Self {
            sub_mode: MoldSubMode::Demold,
            variant: MoldVariant::WithSliders,
            steel: MoldSteel::Alu7075,
            cavities: 1,
            phase_t: 0.68,
            playing: false,
            show_cavity_core: true,
            show_parting_line: true,
            show_sliders: true,
            show_ejectors: true,
            show_draft_heatmap: true,
            morph_fillets: false,
            morph_draft: false,
            morph_pass_through: false,
            morph_shell_uniform: false,
            show_orig_ghost: true,
            cooling_type: CoolingChannelKind::Conformal,
            warpage_scale: WarpageDisplayMode::Amplified5x,
            material_id: "pc_abs".to_string(),
            ejector_pin_dia_mm: 4.0,
            show_cooling_channels: true,
            show_warpage_heatmap: true,
            show_warpage_ghost: true,
            show_ejector_stress: true,
        }
    }
}

impl MoldStageState {
    pub fn active_resin(&self) -> &'static ResinMaterialSpec {
        find_resin_by_id(&self.material_id)
    }

    pub fn conformal(&self) -> bool {
        self.cooling_type == CoolingChannelKind::Conformal
    }

    fn rates(&self, part: &PartNode, variant: MoldVariant) -> solid_domain::pricing::MoldRates {
        let m = &part.metrics;
        let resin = self.active_resin();
        solid_domain::pricing::Part {
            size_mm: m.bbox_size_mm,
            volume_cm3: m.volume_cm3,
            area_cm2: m.surface_area_cm2,
        }
        .mold(
            resin.density_g_cm3 as f64,
            resin.cost_cny_per_kg as f64,
            self.steel.metal(),
            self.cavities,
            self.conformal(),
            variant,
        )
    }

    pub fn tool_price(&self, part: &PartNode, variant: MoldVariant) -> f64 {
        self.rates(part, variant).tool
    }

    pub fn budget_piece(&self, part: &PartNode) -> f64 {
        self.rates(part, MoldVariant::WithSliders).piece
    }

    pub fn price_part(&self, part: &mut PartNode, variant: MoldVariant, rate: Option<[f64; 2]>) {
        let plan = self.rates(part, variant);
        let price = rate.unwrap_or([plan.piece, 0.]);
        part.fill_quote = None;
        part.mold_capacity = plan.capacity;
        if let Some(q) = part
            .options
            .iter_mut()
            .find(|q| q.process == ProcessKind::Mold)
        {
            q.tooling_cost_cny = plan.tool;
            q.mass_g = part.metrics.volume_cm3 * self.active_resin().density_g_cm3 as f64;
            part.fill_quote = Some(price);
        }
    }
}

/// Populated only from a complete, revision-matched solve.
#[derive(Clone, Copy, Debug, Default)]
pub struct MoldComputedMetrics {
    pub conformal_cycle_s: f32,
    pub straight_cycle_s: f32,
    pub cycle_saved_pct: i32,
    pub punching_risk_count: u32,
    pub pin_layout_pass: bool,
    pub direct_pull_clear: bool,
    pub coolant_in_c: f32,
    pub coolant_out_c: f32,
    pub hotspot_temp_c: f32,
    pub warpage_mm: f32,
    pub tolerance_mm: f32,
    pub warpage_pass: bool,
    pub undercut_area_mm2: f32,
    pub demold_force_kn: f32,
    pub max_pin_stress_mpa: f32,
    pub whitening_risk_count: u32,
}
