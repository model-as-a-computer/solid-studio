//! Serializable boundary conditions shared by filling, cooling, the HEX8 load
//! case and manufacturing fit. Positions refer to the selected member mesh.
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolMetal {
    Alu7075,
    #[default]
    P20,
    Steel718H,
}

impl ToolMetal {
    /// Planning assumption at the lower end of the displayed life range,
    /// in shots. It is independent of the actual service life of a mold.
    pub fn shots(self) -> u32 {
        match self {
            Self::Alu7075 => 3_000,
            Self::P20 => 50_000,
            Self::Steel718H => 300_000,
        }
    }
    pub fn price_factor(self) -> f64 {
        match self {
            Self::Alu7075 => 1.,
            Self::P20 => 1.55,
            Self::Steel718H => 2.15,
        }
    }
    pub fn capacity(self, cavities: u8) -> u32 {
        self.shots() * cavities.max(1) as u32
    }

    /// Nominal conductivity in W/(m K), density in kg/m³ and specific heat
    /// in J/(kg K). Both prehardened steels use the same approximation.
    pub fn thermal(self) -> [f64; 3] {
        match self {
            Self::Alu7075 => [130., 2810., 960.],
            Self::P20 | Self::Steel718H => [32., 7800., 470.],
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    /// Zero-based triangle in the original, unrefined member mesh.
    pub face: usize,
    pub point_mm: [f32; 3],
    pub diameter_mm: f32,
    pub delay_s: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Feed {
    pub mesh_sha256: String,
    pub candidate: usize,
    pub gates: Vec<Gate>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MoldInputs {
    pub tool: ToolMetal,
    pub cavities: u8,
    /// Omit for an explicitly unlocated gate and uniform initial melt.
    pub feed: Option<Feed>,
}

impl Default for MoldInputs {
    fn default() -> Self {
        Self {
            tool: ToolMetal::P20,
            cavities: 1,
            feed: None,
        }
    }
}

impl MoldInputs {
    pub fn valid(&self) -> bool {
        (1..=16).contains(&self.cavities)
            && self.feed.as_ref().is_none_or(|f| {
                f.mesh_sha256.len() == 64
                    && f.mesh_sha256.bytes().all(|c| c.is_ascii_hexdigit())
                    && [3, 4, 2, 5].get(f.candidate) == Some(&f.gates.len())
                    && f.gates.iter().all(|g| {
                        (0.4..=8.).contains(&g.diameter_mm)
                            && (0.0..=3.).contains(&g.delay_s)
                            && g.point_mm.iter().all(|x| x.is_finite())
                    })
            })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThermalStart {
    pub mold_inputs: MoldInputs,
    pub gate_diameter_mm: f64,
    pub travel_mm: f64,
    pub fill_time_s: f64,
    /// Min, volume-weighted mean and max over the occupied polymer cells.
    pub initial_temperature_c: [f64; 3],
    pub packing_mpa: [f64; 3],
}

impl ThermalStart {
    pub fn valid(&self) -> bool {
        let bounded = |[a, m, b]: [f64; 3]| a > 0. && b.is_finite() && a <= m + 1e-8 && m <= b + 1e-8;
        self.mold_inputs.valid()
            && (0.39..=8.).contains(&self.gate_diameter_mm)
            && self.travel_mm.is_finite()
            && self.travel_mm > 0.
            && self.fill_time_s.is_finite()
            && self.fill_time_s > 0.
            && bounded(self.initial_temperature_c)
            && bounded(self.packing_mpa)
            && self.mold_inputs.feed.as_ref().is_none_or(|f| {
                f.gates.iter().map(|g| g.diameter_mm as f64).fold(0., f64::max) == self.gate_diameter_mm
            })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoldVariant {
    #[default]
    WithSliders,
    PassThrough,
    Lifter,
}

/// Comparative shop assumptions in CNY for the same geometry. These
/// surcharges are independent of whether the tool is manufacturable.
pub fn base_tool(size: [f32; 3], area_cm2: f64) -> f64 {
    let length = size.into_iter().fold(0_f32, f32::max) as f64;
    (16_000. + length * 95. + area_cm2 * 12.)
        .clamp(18_000., 120_000.)
        .round()
}

pub fn tool_price(base: f64, tool: ToolMetal, cavities: u8, conformal: bool, variant: MoldVariant) -> f64 {
    let alloy = tool.price_factor();
    let value =
        base * alloy * (1. + 0.45 * cavities.saturating_sub(1) as f64) + if conformal { 2800. } else { 0. };
    let sliding = (value * 0.24).clamp(4500., 28000.).round();
    value.round()
        + match variant {
            MoldVariant::WithSliders => sliding,
            MoldVariant::Lifter => (sliding * 0.42).round(),
            MoldVariant::PassThrough => 0.,
        }
}

/// Each replacement set includes its own runner and inserts. A zero
/// capacity denotes a non-tooling rate or a legacy one-off quote.
pub fn sets(capacity: u32, quantity: f64) -> f64 {
    if capacity == 0 {
        1.
    } else {
        (quantity.max(1.) / capacity as f64).ceil()
    }
}

pub fn combined_tool(tool: f64, runner: f64, combined: bool) -> f64 {
    (tool + runner) * if combined { 0.68 } else { 1. }
}

/// Early comparison until there is a physical gate layout. Only the
/// press allowance is shared by the cavities. No runner is quoted yet.
pub fn budget_piece(volume_cm3: f64, material_cny_cm3: f64, cavities: u8) -> f64 {
    let press = (4. + volume_cm3 * 0.12).max(5.);
    (1e6 * (press / cavities.max(1) as f64 + volume_cm3 * material_cny_cm3)).round() / 1e6
}

#[cfg(test)]
mod quantity_checks {
    use super::*;
    #[test]
    fn charge_for_the_next_tool_only_on_the_first_excess_shot() {
        for metal in [ToolMetal::Alu7075, ToolMetal::P20, ToolMetal::Steel718H] {
            for cavities in [1, 2, 16] {
                let life = metal.capacity(cavities);
                for n in [1, life - 1, life, life + 1, life * 2, life * 2 + 1] {
                    let shots = n.div_ceil(cavities as u32);
                    assert_eq!(sets(life, n as f64), shots.div_ceil(metal.shots()) as f64);
                }
            }
        }
    }
}
