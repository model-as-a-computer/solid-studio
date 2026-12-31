//! Cutter and survey state for CNC.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CncSubMode {
    #[default]
    FiveAxis,
    ThreeAxisFlip,
    CollisionCheck,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CncVariant {
    #[default]
    FiveAxisOneSetup, // C-A: 5 轴联动一次成型
    ThreeAxisRelaxR3, // C-B: 3 轴 2 次装夹 + 扩角 R3.0
    ThreeAxisSharp,   // C-C: 3 轴 2 次装夹 (保留尖角)
}

impl CncVariant {
    pub fn method(self) -> solid_geometry::dfm::Method {
        use solid_geometry::dfm::Method;
        match self {
            Self::FiveAxisOneSetup => Method::FiveAxis,
            Self::ThreeAxisRelaxR3 => Method::ThreeAxisR3,
            Self::ThreeAxisSharp => Method::ThreeAxisPreserve,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CncStageState {
    pub reach_path: String,
    pub feature_focus: Option<usize>,
    // Only contacts on the displayed geometry may drive the spindle.
    // C-B is inspected on the original until its redesign is applied.
    pub reach: [Option<std::sync::Arc<solid_geometry::mill_access::Survey>>; 2],
    /// Phase 4 real generated CAM roughing/finishing/drilling toolpath for live 3D display.
    pub cam_part_id: String,
    pub cam_toolpath: Option<std::sync::Arc<Vec<solid_geometry::cnc_cam::CncToolpathSegment>>>,
    pub sub_mode: CncSubMode,
    pub variant: CncVariant,
    pub phase_t: f32,
    pub playing: bool,
    pub show_trunnion: bool,
    pub show_billet_ghost: bool,
    pub show_toolpath: bool,
    pub show_coolant: bool,
    pub show_sharp_corners: bool,
}

impl Default for CncStageState {
    fn default() -> Self {
        Self {
            reach_path: String::new(),
            feature_focus: None,
            reach: Default::default(),
            cam_part_id: String::new(),
            cam_toolpath: None,
            sub_mode: CncSubMode::FiveAxis,
            variant: CncVariant::FiveAxisOneSetup,
            phase_t: 0.64,
            playing: false,
            show_trunnion: true,
            show_billet_ghost: true,
            show_toolpath: true,
            show_coolant: true,
            show_sharp_corners: true,
        }
    }
}

impl CncStageState {
    pub fn survey(&self) -> Option<&solid_geometry::mill_access::Survey> {
        self.reach[usize::from(self.variant != CncVariant::FiveAxisOneSetup)].as_deref()
    }
    pub fn feature(&self) -> Option<&solid_geometry::mill_access::FeatureAccess> {
        self.survey()?.features.get(self.feature_focus?)
    }
    pub fn locate_feature(&mut self) {
        self.playing = false;
        let next = self.feature_focus.map_or(0, |i| i + 1);
        self.feature_focus = self
            .survey()
            .filter(|q| next < q.features.len())
            .map(|_| next);
    }
    pub fn pose(&self) -> Option<(solid_geometry::mill_access::Contact, f32)> {
        if let Some(f) = self.feature() {
            return f.contact.map(|contact| (contact, 1.));
        }
        let motions = &self.survey()?.preview;
        let t = self.phase_t.clamp(0., 0.999999) * motions.len() as f32;
        let sample = *motions.get(t as usize)?;
        let stroke = (1. - (2. * t.fract() - 1.).abs()).min(0.75) / 0.75;
        // Retract fully before indexing. Pause at each inspection site.
        let fraction = stroke * stroke * (3. - 2. * stroke);
        Some((sample, fraction))
    }
    pub fn compute_metrics(&self, part: &PartNode, batch_qty: u32) -> CncComputedMetrics {
        use solid_geometry::machining::{estimate, quantity_factor};
        let rate = |kind: CncVariant| {
            estimate(
                kind.method(),
                part.metrics.bbox_size_mm,
                part.metrics.volume_cm3,
                part.metrics.surface_area_cm2,
                0,
                1.,
            )
        };
        let base = rate(CncVariant::FiveAxisOneSetup);
        let discount = quantity_factor(batch_qty as f64);
        let cost_5ax = base.single_piece_cny * discount;
        let cost_3ax_r3 = rate(CncVariant::ThreeAxisRelaxR3).single_piece_cny * discount;
        let cost_3ax_sharp = rate(CncVariant::ThreeAxisSharp).single_piece_cny * discount;
        let removal_pct = base.removed_percent;

        let pose = self.pose().filter(|_| part.meshbin_path == self.reach_path);
        let (a_tilt_deg, c_rot_deg) = pose.map_or((0., 0.), |(p, _)| (p.a_deg, p.c_deg));

        CncComputedMetrics {
            cost_5ax,
            cost_3ax_r3,
            cost_3ax_sharp,
            removal_pct,
            a_tilt_deg,
            c_rot_deg,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CncComputedMetrics {
    pub cost_5ax: f64,
    pub cost_3ax_r3: f64,
    pub cost_3ax_sharp: f64,
    pub removal_pct: f64,
    pub a_tilt_deg: f32,
    pub c_rot_deg: f32,
}
