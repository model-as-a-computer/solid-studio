//! Constant-property water model shared by the cycle estimator and receipt reader.
//! These assumptions describe the local estimate. Calibration requires measured
//! inlet, outlet, flow and mold temperatures for the physical tool.

use crate::{CoolingBalance, CoolingStrategySummary};

pub const DEFAULT_INLET_C: f64 = 22.;
pub const DEFAULT_FLOW_LPM: f64 = 6.;
pub const DEFAULT_PACKING_MPA: f64 = 65.;

pub struct WaterCircuit {
    pub diameter_mm: f64,
    pub capacity_rate_w_k: f64,
    pub reynolds: f64,
    pub turbulent: bool,
    pub film_w_m2_k: f64,
}

impl WaterCircuit {
    pub fn new(layout: &str, flow_lpm: f64) -> Option<Self> {
        if !(1.0..=30.).contains(&flow_lpm) {
            return None;
        }
        let diameter_mm = match layout {
            "straight" => 8.,
            "conformal" => 6.5,
            _ => return None,
        };
        let d = diameter_mm * 1e-3;
        let m3_s = flow_lpm / 60_000.;
        let density = 996.;
        let cp = 4182.;
        let k = 0.61;
        let mu = 0.00085;
        let prandtl: f64 = cp * mu / k;
        let reynolds = (4. * density * m3_s) / (std::f64::consts::PI * mu * d);
        let turbulent = reynolds >= 4000.;
        let nusselt = if turbulent {
            0.023 * reynolds.powf(0.8) * prandtl.powf(0.4)
        } else {
            3.66
        };
        Some(Self {
            diameter_mm,
            capacity_rate_w_k: density * m3_s * cp,
            reynolds,
            turbulent,
            film_w_m2_k: nusselt * k / d,
        })
    }

    pub(super) fn matches(&self, cycle: &CoolingStrategySummary, thermal: &CoolingBalance) -> bool {
        let mut water = cycle.coolant_inlet_c as f32;
        if !(8.0..=90.).contains(&cycle.coolant_inlet_c)
            || cycle.coolant_inlet_c >= cycle.ejection_temperature_c
            || cycle.coolant_reynolds != (self.reynolds * 100.).round() / 100.
            || cycle.turbulent_flow != self.turbulent
            || cycle.channels.len() != 2
        {
            return false;
        }
        // The water flows through the cavity, then the core. A cold-start
        // temperature applied afresh at the core inlet would break the balance.
        for (i, ch) in cycle.channels.iter().enumerate() {
            if ch.loop_id != i + 1
                || ch.region != ["cavity_upper", "core_lower"][i]
                || ch.diameter_mm as f64 != self.diameter_mm
                || ch.points.len() < 2
                || ch.points[0].temp_c != water
                || ch.points.iter().any(|p| {
                    !p.temp_c.is_finite() || !p.pos_mm.iter().all(|v| v.is_finite())
                })
            {
                return false;
            }
            water = ch.points[ch.points.len() - 1].temp_c;
        }
        let seconds = cycle.cooling_time_s;
        let outlet = water as f64;
        if !seconds.is_finite() || seconds <= 0.
            || cycle.coolant_outlet_c != (outlet * 1000.).round() / 1000.
        {
            return false;
        }
        // Check Q = m_dot * cp * (T_out - T_in) * t separately from the
        // polymer/tool balance. The public time is rounded to 0.01 s and the
        // channel trace stores f32 temperatures. Allow only those roundoffs.
        let delta = outlet - cycle.coolant_inlet_c;
        let expected = self.capacity_rate_w_k * delta * seconds;
        let temp_error = outlet.abs().max(1.) * f32::EPSILON as f64;
        let bound = self.capacity_rate_w_k * (delta.abs() * 0.005001 + temp_error * (seconds + 0.005001));
        expected.is_finite() && bound.is_finite() && (expected - thermal.heat_to_water_j).abs() <= bound
    }
}
