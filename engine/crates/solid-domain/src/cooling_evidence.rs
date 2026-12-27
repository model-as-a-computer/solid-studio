//! Conditions shared by the interactive inspector and package writer.
//! A complete estimate is allowed to report a failure.
use super::*;

impl CoolingBalance {
    pub fn valid(&self) -> bool {
        let reference = self
            .heat_from_polymer_j
            .abs()
            .max(self.heat_to_water_j.abs())
            .max(1e-10);
        let error =
            (self.heat_from_polymer_j + self.heat_from_tool_j - self.heat_to_water_j).abs() / reference;
        self.start.valid()
            && self.dimensions.iter().all(|d| (2..=64).contains(d))
            && (4..=self.dimensions.iter().product()).contains(&self.active_cells)
            && self.boundary_faces > 0
            && self.steps > 0
            && self.dt_s.is_finite() && self.dt_s > 0.
            && self.mesh_volume_mm3 > 0.
            && (self.volume_mm3 / self.mesh_volume_mm3 - 1.).abs() <= 0.25
            && self.heat_from_polymer_j > 0.
            && self.heat_to_water_j.is_finite()
            && error <= 1e-7
            && (self.relative_energy_error - error).abs() <= 1e-10
            && self.min_channel_clearance_mm > 0.
            && self.max_channel_clearance_mm >= self.min_channel_clearance_mm
            && self.peak_location_mm.iter().all(|x| x.is_finite())
            && self.mean_temperature_c.is_finite()
    }
}

impl PackingCoolingReport {
    pub fn select_layout(&mut self, name: &str) -> Result<(), String> {
        let cycle = match name {
            "straight" => &self.straight,
            "conformal" => &self.conformal,
            _ => return Err("Unknown cooling layout".into()),
        };
        let max = cycle
            .sink_mark_spots
            .first()
            .ok_or("No gate freeze section measurements")?
            .sink_depth_mm;
        self.sink_layout = name.into();
        self.sink_mark_spots = cycle.sink_mark_spots.clone();
        self.max_sink_mark_mm = max;
        self.sink_mark_pass = max <= 0.08;
        Ok(())
    }
    pub fn complete(&self) -> bool {
        if !matches!(self.sink_layout.as_str(), "straight" | "conformal")
            || self.freeze_temperature_c <= 0.
            || self.straight.thermal.as_ref().map(|t| &t.start)
                != self.conformal.thermal.as_ref().map(|t| &t.start)
            || self.solver_backend != "rust_fvm_3d_tool_paths"
            || self.openfoam_native_ran
            || self.batch_qty == 0
            || self.straight.coolant_inlet_c != self.conformal.coolant_inlet_c
            || !(15.0..=160.0).contains(&self.packing_pressure_mpa)
            || self.fill_time_s <= 0.
            || self.gate_freeze_time_s <= 0.
            || self.open_close_s <= 0.
            || self.sink_mark_spots.is_empty()
            || self.max_sink_mark_mm
                != self
                    .sink_mark_spots
                    .iter()
                    .map(|s| s.sink_depth_mm)
                    .fold(0., f64::max)
            || self.sink_mark_pass != (self.max_sink_mark_mm <= 0.08)
            || (self.straight.total_cycle_s - self.conformal.total_cycle_s - self.cycle_time_saved_s).abs()
                > 1e-5
            || (self.unit_cost_savings_cny * self.batch_qty as f64 - self.batch_cost_savings_cny).abs()
                > 0.005001
        {
            return false;
        }
        for (layout, c) in [("straight", &self.straight), ("conformal", &self.conformal)] {
            let Some(t) = &c.thermal else { return false };
            let Some(circuit) = coolant::WaterCircuit::new(layout, self.coolant_flow_lpm) else {
                return false;
            };
            if !circuit.matches(c, t)
                || t.start.fill_time_s != self.fill_time_s
                || t.start.packing_mpa[2] > self.packing_pressure_mpa + 1e-6
                || t.start.packing_mpa[0] < self.packing_pressure_mpa - self.packing_pressure_drop_mpa - 1e-6
                || !(0.0..=100.00001).contains(&c.hot_core_pct_at_gate_freeze)
                || c.sink_mark_spots.is_empty()
                || c.sink_mark_spots
                    .iter()
                    .any(|s| s.local_wall_mm <= 0. || s.sink_depth_mm < 0.)
                || (layout == self.sink_layout && c.sink_mark_spots[0].sink_depth_mm != self.max_sink_mark_mm)
                || !t.valid()
                || c.layout != layout
                || !(c.center_temperature_c <= c.ejection_temperature_c)
                || !(t.mean_temperature_c <= c.center_temperature_c + 1e-6)
                || c.after_pack_s < 0.
                || (c.cooling_time_s - c.after_pack_s - self.gate_freeze_time_s).abs() > 1e-5
                || (c.total_cycle_s - self.fill_time_s - c.cooling_time_s - self.open_close_s).abs() > 1e-5
            {
                return false;
            }
        }
        true
    }
}

impl WarpageFeaReport {
    pub fn complete(&self) -> bool {
        let Some(grid) = &self.displacement_field else {
            return false;
        };
        let Some(t) = &self.thermal else { return false };
        if !t.valid()
            || !grid.valid()
            || !self.max_warpage_mm.is_finite() || !self.flatness_error_mm.is_finite()
            || grid.cooling != self.cooling_layout
            || grid.residual != self.pcg_residual
            || self.node_count < 8
            || self.dof_count != self.node_count.saturating_mul(3)
            || grid.active.iter().filter(|&&a| a).count() != self.hex_element_count
            || self.warpage_5x_samples.is_empty()
            || !(0.02..=10.).contains(&self.tolerance_mm)
            || self.pass
                != (self.flatness_error_mm <= self.tolerance_mm && self.max_warpage_mm <= self.tolerance_mm)
        {
            return false;
        }
        let peak = grid
            .vectors
            .iter()
            .map(|p| p.iter().map(|x| x * x).sum::<f64>().sqrt())
            .fold(0., f64::max);
        if (peak - self.max_warpage_mm).abs() > 1e-7 || self.flatness_error_mm < 0. {
            return false;
        }
        if let Some(proof) = &self.calculix_comparison {
            self.solver_backend == WARP_CCX_BACKEND
                && proof.scope == CALCULIX_SCOPE
                && self.calculix_native_available
                && !proof.version.is_empty()
                && proof.nodes_checked == self.node_count
                && proof.input_sha256.len() == 64
                && proof.input_sha256.bytes().all(|c| c.is_ascii_hexdigit())
                && proof.comparison_limit_mm.is_finite() && proof.comparison_limit_mm > 0.
                && (0.0..=proof.comparison_limit_mm).contains(&proof.max_vector_error_mm)
        } else {
            self.solver_backend == WARP_BACKEND
        }
    }
}

impl UndercutEjectorReport {
    pub fn complete(&self) -> bool {
        let axis = match self.pull_axis.as_str() {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            _ => return false,
        };
        let pins = &self.ejector_pins;
        if self.solver_backend != "pure_rust_bvh_dual_raycast"
            || self.allowable_pin_stress_mpa <= 0.
            || self.allowable_shear_mpa <= 0.
            || self.total_tri_count == 0
            || self.undercut_tri_count > self.total_tri_count
            || self.pockets.len() != self.pocket_count
            || self.direct_pull_clear != (self.undercut_tri_count == 0)
            || self.demold_force_kn <= 0.
            || self.requested_pin_count < 3
            || pins.len() > self.requested_pin_count
            || self.whitening_risk_count != pins.iter().filter(|p| p.whitening_risk).count()
            || self.punching_risk_count != pins.iter().filter(|p| p.punching_risk).count()
            || self.pin_layout_pass != (self.reactions_balanced && pins.len() == self.requested_pin_count)
            || self.ejection_pass
                != (self.direct_pull_clear
                    && self.pin_layout_pass
                    && self.whitening_risk_count == 0
                    && self.punching_risk_count == 0)
        {
            return false;
        }
        let force = self.demold_force_kn * 1000.;
        let mut total = 0.;
        let mut moments = [0.; 3];
        for (i, p) in pins.iter().enumerate() {
            let area = std::f64::consts::PI * (p.dia_mm * 0.5).powi(2);
            let shear = std::f64::consts::PI * p.dia_mm * p.local_wall_mm;
            if p.pin_id != i + 1
                || p.face_index >= self.total_tri_count
                || p.load_n < 0.
                || !(1.5..=16.).contains(&p.dia_mm)
                || p.local_wall_mm <= 0.
                || p.radial_clearance_mm < 0.19999
                || (p.stress_mpa - p.load_n / area).abs() > 1e-7
                || (p.punching_shear_mpa - p.load_n / shear).abs() > 1e-7
                || p.whitening_risk != (p.stress_mpa > self.allowable_pin_stress_mpa)
                || p.punching_risk != (p.punching_shear_mpa > self.allowable_shear_mpa)
            {
                return false;
            }
            total += p.load_n;
            for (k, x) in [p.x, p.y, p.z].into_iter().enumerate() {
                moments[k] += p.load_n * (x as f64 - self.load_center_mm[k])
            }
        }
        if !pins.is_empty() && (total - force).abs() > force.max(1.) * 1e-6 {
            return false;
        }
        !self.reactions_balanced
            || (pins.len() >= 3
                && (0..3).all(|k| {
                    k == axis || moments[k].abs() <= force * (1e-4 + self.load_center_mm[k].abs() * 2e-7)
                }))
    }
}
