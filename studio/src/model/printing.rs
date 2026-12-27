//! Powder, resin and filament preview controls.
use super::*;

#[derive(Clone, Debug)]
pub struct PowderDisplay {
    pub key: String,
    pub tray: solid_moldflow::powder::Tray,
    pub active_index: usize,
    /// Chamber footprint and the selected member's anchor in the common
    /// scene frame. The camera fits the occupied region.
    pub bed_xz: [f32; 4],
    pub anchor_xz: [f32; 2],
    pub triangles: Vec<[[f32; 3]; 3]>,
    pub height: f32,
    pub z_mm: [f64; 2],
    pub summary: String,
    pub detail: String,
    pub ok: bool,
}

#[derive(Clone, Debug)]
pub struct SlsStageState {
    pub phase_t: f32,
    pub playing: bool,
    pub material_pa12_gf: bool,
    pub material_label: String,
    pub default_gf: bool,
    pub grades: std::collections::BTreeMap<String, bool>,
    pub preview: Option<std::sync::Arc<PowderDisplay>>,
    pub status: String,
    pub show_laser: bool,
    pub show_nesting: bool,
}

impl Default for SlsStageState {
    fn default() -> Self {
        Self {
            phase_t: 0.58,
            playing: false,
            material_pa12_gf: true,
            material_label: "PA12-GF 玻纤尼龙".to_string(),
            default_gf: true,
            grades: Default::default(),
            preview: None,
            status: "等待粉箱计算".into(),
            show_laser: true,
            show_nesting: true,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlaPrinterArch {
    #[default]
    BottomUpMsla, // 桌面倒挂 MSLA (405 nm UV LCD 底部固化 + 倒挂拉升)
    TopDownLaser, // 工业激光 SLA (355 nm 振镜顶部激光扫描 + 平台下沉)
}

impl SlaPrinterArch {
    pub fn label(self) -> &'static str {
        match self {
            Self::BottomUpMsla => "桌面倒挂 MSLA",
            Self::TopDownLaser => "工业激光 SLA",
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlaSubMode {
    #[default]
    VatPullUp,
    HollowSection,
    SupportContacts,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlaVariant {
    #[default]
    Tilt35Hollow, // S-A: 35° 防翘曲 + 2 mm 抽壳 ★
    Tilt45Cosmetic, // S-B: 45° 极致外观面 (零前支撑)
    Flat0Solid,     // S-C: 0° 贴底实心 (高翘曲风险)
}

impl SlaVariant {
    pub const ALL: [Self; 3] = [Self::Tilt35Hollow, Self::Tilt45Cosmetic, Self::Flat0Solid];

    pub fn tilt_deg(self) -> f32 {
        let [a, b, c] = solid_moldflow::sla_slicer::SUPPORTED_TILTS;
        (match self {
            Self::Tilt35Hollow => a,
            Self::Tilt45Cosmetic => b,
            Self::Flat0Solid => c,
        }) as f32
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FdmVariant {
    #[default]
    StrengthPetgCf, // F-A: 结构强化 · 0.20mm · 30% 螺旋体 ★ (PETG-CF, 4 壁)
    FastDraftPla, // F-B: 快速验证 · 0.28mm · 15% 网格 (PLA+, 2 壁)
    FineDetail,   // F-C: 精细外观 · 0.16mm · 20% 螺旋体 + 支撑
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FdmFilament {
    #[default]
    PetgCf,
    PlaPlus,
    Pa12Cf,
}

impl FdmFilament {
    pub fn label(self) -> &'static str {
        match self {
            Self::PetgCf => "PETG-CF 碳纤",
            Self::PlaPlus => "PLA+ 韧性料",
            Self::Pa12Cf => "PA12-CF 尼龙",
        }
    }

    pub fn preset(self) -> solid_geometry::printing::Filament {
        use solid_geometry::printing::*;
        match self {
            Self::PetgCf => PETG_CF,
            Self::PlaPlus => PLA_PLUS,
            Self::Pa12Cf => PA12_CF,
        }
    }

    pub fn cny_per_kg(self) -> f64 {
        self.preset().price_per_kg
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FdmLayerVisibility {
    pub show_outer_wall: bool,
    pub show_inner_wall: bool,
    pub show_infill: bool,
    pub show_supports: bool,
    pub show_travel: bool,
    pub show_ghost: bool,
}

impl Default for FdmLayerVisibility {
    fn default() -> Self {
        Self {
            show_outer_wall: true,
            show_inner_wall: true,
            show_infill: true,
            show_supports: true,
            show_travel: true,
            show_ghost: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SlaStageState {
    pub slice_error: String,
    pub printer_arch: SlaPrinterArch,
    pub sub_mode: SlaSubMode,
    pub variant: SlaVariant,
    pub phase_t: f32,
    pub playing: bool,
    pub sla_move_playing: bool,
    /// Active slab index in `SlaSliceStack` (`0..slab_count-1`).
    pub active_slab_idx: usize,
    /// Intra-layer animation progress `0.0..=1.0`:
    /// - MSLA: `0.00–0.18` press -> `0.18–0.52` UV tile flash -> `0.52–0.80` FEP peel-lift -> `0.80–1.00` dip-back
    /// - Laser SLA: `0.00–0.18` recoater blade sweep -> `0.18–1.00` 355 nm galvo laser move-by-move hatch scan!
    pub sub_beat_t: f32,
    pub active_laser_move: usize,
    pub total_laser_moves: usize,
    pub show_platform: bool,
    pub show_resin_vat: bool,
    pub show_supports: bool,
    pub show_drain_holes: bool,
    pub show_hollow_cavity: bool,
    pub show_honeycomb: bool,
    pub active_area_cm2: f32,
    pub peak_area_cm2: f32,
    pub peel_force_n: f32,
    pub live_support_count: u32,
    pub detected_islands: usize,
    pub suction_cups_raw: usize,
    pub suction_cups_active: usize,
    pub peak_layer_idx: usize,
    pub peak_physical_layer: u32,
}

impl Default for SlaStageState {
    fn default() -> Self {
        Self {
            slice_error: String::new(),
            printer_arch: SlaPrinterArch::BottomUpMsla,
            sub_mode: SlaSubMode::VatPullUp,
            variant: SlaVariant::Tilt35Hollow,
            phase_t: 0.56,
            playing: false,
            sla_move_playing: false,
            active_slab_idx: 32,
            sub_beat_t: 0.42,
            active_laser_move: 48,
            total_laser_moves: 120,
            show_platform: true,
            show_resin_vat: true,
            show_supports: true,
            show_drain_holes: true,
            show_hollow_cavity: true,
            show_honeycomb: true,
            active_area_cm2: 0.0,
            peak_area_cm2: 0.0,
            peel_force_n: 0.0,
            live_support_count: 0,
            detected_islands: 0,
            suction_cups_raw: 0,
            suction_cups_active: 0,
            peak_layer_idx: 0,
            peak_physical_layer: 1,
        }
    }
}

impl SlaStageState {
    pub fn compute_metrics(
        &self,
        stack: Option<&crate::sla_slicer::SlaSliceStack>,
    ) -> SlaComputedMetrics {
        let mut met = SlaComputedMetrics {
            tilt_deg: self.variant.tilt_deg(),
            layer_mm: if self.printer_arch == SlaPrinterArch::BottomUpMsla {
                0.05
            } else {
                0.10
            },
            ..Default::default()
        };
        if let Some(stack) = stack {
            let i = stack.layer_index_for_phase(self.phase_t);
            let current = &stack.layers[i];
            met.current_layer = stack.physical_layer_for_slab(i);
            met.total_layers = stack.physical_total_layers;
            met.active_area_cm2 = current.area_cm2;
            met.peak_area_cm2 = stack.layers[stack.peak_layer_idx].area_cm2;
            met.peel_force_n = current.peel_force_n;
        }
        met
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SlaComputedMetrics {
    pub tilt_deg: f32,
    pub layer_mm: f32,
    pub total_layers: u32,
    pub current_layer: u32,
    pub active_area_cm2: f32,
    pub peak_area_cm2: f32,
    pub peel_force_n: f32,
}
