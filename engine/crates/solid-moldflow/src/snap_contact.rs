//! Frictionless, quasistatic insertion and extraction. The measured hook
//! rides on a linear cantilever spring. Rapier resolves its contact with a
//! displacement-controlled striker. All lengths are mm, mass kg, time s.
use super::{SnapFitForceResult, SnapPose, Tab};
use rapier3d::prelude::*;

impl Tab {
    pub(super) fn solve(
        &self,
        part: &str,
        seat: &str,
        m: &solid_domain::MaterialEntry50,
    ) -> Result<SnapFitForceResult, String> {
        let [a, b, c, d] = self.lip;
        let [left, right] = self.seat;
        let center = (left + right) * 0.5;
        let half = (right - left) * 0.5;
        let width = self.width;
        let height = self.height;
        let t = self.thickness;
        let l = self.length;
        let lead = height / (d - c);
        let back = height / (b - a);
        let lift = height - self.gap;
        let k = m.modulus_mpa * width * t.powi(3) / (4. * l.powi(3));
        let strain = 1.5 * t * lift / l.powi(2) * 100.;
        let limit = m.yield_mpa / m.modulus_mpa * 100.;
        if !(0.001..=1e5).contains(&k)
            || lift > l * 0.10
            || half < 0.1
            || self.seat_height < 0.2
            || lead.min(back) < 0.12
            || lead.max(back) > 2.0
        {
            return Err("卡扣超出小挠度与接触模型范围".into());
        }
        // Mode-equivalent tip mass plus the trapezoid on the end. Damping
        // and fixture mass only control the approach to equilibrium.
        let mass = ((0.236 * l * t + 0.5 * (d - a + c - b) * height) * width * m.density_g_cm3 * 1e-6) as f32;
        if !mass.is_finite() || mass <= 0. {
            return Err("无有效卡扣质量".into());
        }
        let mut physics = PhysicsPipeline::new();
        let mut bodies = RigidBodySet::new();
        let mut colliders = ColliderSet::new();
        let hook = bodies.insert(
            RigidBodyBuilder::dynamic()
                .enabled_translations(false, true, false)
                .lock_rotations()
                .can_sleep(false)
                .additional_mass(mass)
                .build(),
        );
        let shoe = bodies.insert(
            RigidBodyBuilder::dynamic()
                .enabled_translations(true, false, false)
                .lock_rotations()
                .can_sleep(false)
                .additional_mass(100. * mass)
                .build(),
        );
        let mut pts = Vec::new();
        for z in [-0.5 * width, 0.5 * width] {
            for (x, y) in [(a, 0.), (b, height), (c, height), (d, 0.)] {
                pts.push(Vector::new((x - l) as f32, y as f32, z as f32));
            }
        }
        let collider = ColliderBuilder::convex_hull(&pts).ok_or("未能生成卡扣接触体")?;
        let top = colliders.insert_with_parent(collider.density(0.).friction(0.).build(), hook, &mut bodies);
        let bot = colliders.insert_with_parent(
            ColliderBuilder::cuboid(
                half as f32,
                (self.seat_height * 0.5) as f32,
                (self.seat_width * 0.5) as f32,
            )
            .density(0.)
            .friction(0.)
            .build(),
            shoe,
            &mut bodies,
        );
        let mut islands = IslandManager::new();
        let mut broad = BroadPhaseBvh::new();
        let mut narrow = NarrowPhase::new();
        let mut impulse = ImpulseJointSet::new();
        let mut multi = MultibodyJointSet::new();
        let mut ccd = CCDSolver::new();
        let stiffness = 1000. * k as f32;
        let omega = (stiffness / mass).sqrt();
        let dt = 0.26 / omega;
        let mut params = IntegrationParameters {
            dt,
            warmstart_coefficient: 0.,
            length_unit: 1.,
            num_solver_iterations: 3,
            normalized_max_corrective_velocity: 20000.,
            normalized_allowed_linear_error: 0.00005,
            ..Default::default()
        };
        params.contact_softness.natural_frequency = 0.55 / dt;
        params.contact_softness.damping_ratio = 1.;
        let x0 = a + self.gap / back - half;
        let x1 = b - half;
        let x2 = c + half;
        let x3 = d - self.gap / lead + half;
        // Include the approach to both crests. Avoid a single normal at
        // their exact corners where the contact reaction is multivalued.
        let mut path = vec![center, x0];
        for i in 1..=20 {
            path.push(x0 + (x1 - x0) * i as f64 / 21.)
        }
        path.push(x1 - 0.01 * (x1 - x0));
        for i in 1..=7 {
            path.push(x1 + (x2 - x1) * i as f64 / 8.)
        }
        path.push(x2 + 0.01 * (x3 - x2));
        for i in 1..=20 {
            path.push(x2 + (x3 - x2) * i as f64 / 21.)
        }
        path.extend([x3, self.tip + half + 0.2]);
        let mut trace = Vec::new();
        let mut insertion = 0f64;
        let mut retention = 0f64;
        let mut error = 0f64;
        for i in 0..2 * path.len() {
            let out = i < path.len();
            let x = path[if out { i } else { 2 * path.len() - 1 - i }];
            let target = Vector::new(
                (x - l) as f32,
                (self.gap + self.seat_height * 0.5) as f32,
                self.seat_offset as f32,
            );
            let mut reaction = 0.;
            const STEPS: usize = 36;
            for j in 0..STEPS {
                let y = bodies[hook].translation().y;
                let speed = bodies[hook].linvel().y;
                bodies[hook].reset_forces(true);
                bodies[hook].add_force(Vector::new(0., -stiffness * (y + 1.5 * speed / omega), 0.), true);
                bodies[shoe].set_translation(target, true);
                bodies[shoe].set_linvel(Vector::ZERO, true);
                physics.step(
                    Vector::ZERO,
                    &params,
                    &mut islands,
                    &mut broad,
                    &mut narrow,
                    &mut bodies,
                    &mut colliders,
                    &mut impulse,
                    &mut multi,
                    &mut ccd,
                    &(),
                    &(),
                );
                // The striker starts at rest each step. Its only free axis
                // has no external force. Its momentum change divided by
                // the full timestep is the axial contact reaction in mN.
                if j >= STEPS - 4 {
                    reaction += (bodies[shoe].mass() * bodies[shoe].linvel().x / dt * 0.00025) as f64;
                }
            }
            let force = if out { -reaction } else { reaction };
            let flex = -bodies[hook].translation().y as f64;
            let contact = narrow
                .contact_pair(top, bot)
                .is_some_and(|p| p.has_any_active_contact());
            let expected = lift.min((x - x0) * back).min((x3 - x) * lead).max(0.);
            if !force.is_finite() || !flex.is_finite() || expected > 0.01 && !contact {
                return Err("压装接触未收敛".into());
            }
            error = error.max((expected - flex).abs());
            if out {
                retention = retention.max(force)
            } else {
                insertion = insertion.max(force)
            }
            trace.push(SnapPose {
                withdrawing: out,
                stroke_mm: x - center,
                flex_mm: flex.max(0.),
                force_n: force,
                contact,
            });
        }
        // Independently compare both ramps to d(1/2 k u²)/dx. Never
        // substitute this value if the dynamic solution fails its check.
        if error > 0.008
            || (insertion / (k * lift * lead) - 1.).abs() > 0.04
            || (retention / (k * lift * back) - 1.).abs() > 0.04
        {
            return Err(format!("压装位移或力未通过交叉校核 · 误差 {error:.4} mm"));
        }
        Ok(SnapFitForceResult {
            feature_id: format!("hook:{part}:{seat}"),
            part_id: part.into(),
            counterpart_id: seat.into(),
            model: "rapier3d_quasistatic_frictionless_cantilever".into(),
            material: m.grade_code.clone(),
            root_mm: self.origin,
            stroke_axis: self.stroke,
            flex_axis: self.flex,
            length_mm: l,
            hook_start_mm: a,
            width_mm: width,
            thickness_mm: t,
            lift_mm: lift,
            lead_slope: lead,
            return_slope: back,
            max_strain_pct: strain,
            elastic_limit_pct: limit,
            stiffness_n_mm: k,
            max_flex_error_mm: error,
            trace,
            insertion_force_n: insertion,
            retention_force_n: retention,
            comfort_band_min_n: 12.,
            comfort_band_max_n: 25.,
            in_comfort_band: (12.0..=25.).contains(&insertion),
        })
    }
}
