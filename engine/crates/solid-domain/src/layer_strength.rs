//! Screening model for the print direction. Geometric build axis and
//! assumptions are part of every structural receipt. The ratios are design
//! assumptions for comparing orientations, not measured coupon properties.
use super::FeaLoadReport;
use serde::{Deserialize, Serialize};

pub const STRENGTH: f64 = 0.42;
pub const STIFFNESS: f64 = 0.58;

/// The last three components use engineering shears xy, yz, zx.
pub const TRACTION: [[usize; 3]; 3] = [[0, 3, 5], [1, 3, 4], [2, 4, 5]];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LayerModel {
    pub orientation_deg: u16,
    pub build_axis: usize,
    pub strength_ratio: f64,
    pub modulus_ratio: f64,
    pub shear_ratio: f64,
    pub max_traction_mpa: f64,
    /// xx, yy, zz, xy, yz, zx at the critical layer integration site.
    pub stress_mpa: [f64; 6],
}

impl LayerModel {
    pub fn new(span: [f64; 3], deg: u16) -> Result<Self, String> {
        let axis = solid_geometry::printing::vertical_axis(span, deg)?;
        Ok(Self {
            orientation_deg: deg,
            build_axis: axis,
            strength_ratio: STRENGTH,
            modulus_ratio: STIFFNESS,
            shear_ratio: STIFFNESS,
            max_traction_mpa: 0.,
            stress_mpa: [0.; 6],
        })
    }
    /// Normal traction and the two interlaminar shear components with the
    /// von Mises shear conversion. Symmetric tension and compression limits
    /// are assumed in the absence of independent coupon strengths.
    pub fn equivalent(&self, s: &[f64; 6]) -> f64 {
        let [n, u, v] = TRACTION[self.build_axis];
        (s[n] * s[n] + 3. * (s[u] * s[u] + s[v] * s[v])).sqrt()
    }
    pub fn observe(&mut self, stress: [f64; 6]) -> f64 {
        let t = self.equivalent(&stress);
        if t > self.max_traction_mpa {
            self.max_traction_mpa = t;
            self.stress_mpa = stress;
        }
        t
    }
    pub fn matches(&self, span: [f64; 3], deg: u16) -> bool {
        self.orientation_deg == deg
            && self.build_axis < 3
            && solid_geometry::printing::vertical_axis(span, deg) == Ok(self.build_axis)
            && self.strength_ratio == STRENGTH
            && self.modulus_ratio == STIFFNESS
            && self.shear_ratio == STIFFNESS
            && self.stress_mpa.iter().all(|s| s.is_finite())
            && self.max_traction_mpa >= 0.
            && (self.equivalent(&self.stress_mpa) - self.max_traction_mpa).abs()
                <= 1e-8 * self.max_traction_mpa.max(1.)
    }
}

impl FeaLoadReport {
    /// Limit the bulk von Mises stress and the traction across layers
    /// separately. Return the governing stress paired with its own limit.
    pub fn governing(&self) -> (f64, f64) {
        if let Some(l) = &self.layer_model {
            if l.max_traction_mpa > self.max_von_mises_mpa * STRENGTH {
                return (l.max_traction_mpa, self.yield_mpa * STRENGTH);
            }
        }
        (self.max_von_mises_mpa, self.yield_mpa)
    }
    pub fn safety_factor(&self) -> f64 {
        let (stress, limit) = self.governing();
        limit / stress
    }
    pub fn summary_values(&self) -> [f64; 4] {
        let (stress, limit) = self.governing();
        [self.min_fos, stress, limit, self.max_disp_mm]
    }
    pub fn valid_strength(&self, process: &str, span: [f64; 3], deg: u16) -> bool {
        self.recommended_process == process
            && self.max_von_mises_mpa > 0.
            && self.yield_mpa > 0.
            && self.min_fos > 0.
            && self.modulus_mpa > 0.
            && self.max_disp_mm > 0.
            && (self.min_fos - self.safety_factor()).abs() <= 1e-8 * self.min_fos.max(1.)
            && match &self.layer_model {
                Some(l) => process == "fdm" && l.matches(span, deg),
                None => process != "fdm",
            }
    }
}
