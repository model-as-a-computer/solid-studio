//! Fixed Adora Nano comparison fixture. The dimensions, component
//! catalog and costs describe only this example. Its results cannot
//! establish release evidence for an imported model.
use solid_domain::{HardConstraints, PhysicsResult};

const GRAVITY: f64 = 9.80665;

/// Real URDF segment geometry & inertial masses from `adora_nano.urdf` (J2 pitch root to gripper load center).
#[derive(Debug, Clone, Copy)]
struct ArmSegment {
    name: &'static str,
    length_m: f64,
    mass_kg: f64,
}

const ADORA_SEGMENTS: [ArmSegment; 4] = [
    ArmSegment {
        name: "upper_arm_j2_j3",
        length_m: 0.1365,
        mass_kg: 0.1566,
    },
    ArmSegment {
        name: "forearm_j3_j4",
        length_m: 0.1571,
        mass_kg: 0.1470,
    },
    ArmSegment {
        name: "wrist_roll_j4_j5",
        length_m: 0.0505,
        mass_kg: 0.1199,
    },
    ArmSegment {
        name: "wrist_housing_gripper",
        length_m: 0.0840,
        mass_kg: 0.2220,
    },
];

#[derive(Debug, Clone, Copy)]
struct BeamSection {
    e_gpa: f64,
    width_mm: f64,
    height_mm: f64,
    wall_mm: f64,
}

impl BeamSection {
    /// Second moment of area I (m^4) for a hollow rectangular structural box beam.
    fn second_moment_m4(self) -> f64 {
        let b = self.width_mm / 1000.0;
        let h = self.height_mm / 1000.0;
        let bi = (self.width_mm - 2.0 * self.wall_mm).max(1.0) / 1000.0;
        let hi = (self.height_mm - 2.0 * self.wall_mm).max(1.0) / 1000.0;
        (b * h.powi(3) - bi * hi.powi(3)) / 12.0
    }
}

#[derive(Debug, Clone, Copy)]
struct VariantMechanicsSpec {
    plan_id: &'static str,
    sections: [BeamSection; 4],
    /// Shoulder J2 rotational stiffness (N·m/rad) including bearing ring / single-vs-dual ear clevis.
    k_j2_nm_per_rad: f64,
    /// Elbow J3 rotational stiffness (N·m/rad).
    k_j3_nm_per_rad: f64,
    /// Critical clevis ear width (mm) & ligament height (mm) + number of load-sharing ears (1=cantilever horn, 2=SO-102 dual-side bearing).
    lug_width_mm: f64,
    lug_height_mm: f64,
    ears: u32,
    /// Combined dynamic shock & bolt-hole stress concentration factor.
    kt_dynamic: f64,
    /// Governing stress station along cantilever x (m).
    governing_x_m: f64,
    /// Yield strength of governing section (MPa).
    governing_yield_mpa: f64,
    /// Actuator stall torque (N·m).
    servo_torque_nm: f64,
    /// Radial shoulder envelope radius (mm) used in 352° gimbal clearance check.
    shoulder_envelope_radius_mm: f64,
}

fn spec_for_plan(plan_id: &str) -> VariantMechanicsSpec {
    match plan_id {
        "orig_10_31" | "baseline" => VariantMechanicsSpec {
            plan_id: "orig_10_31",
            sections: [
                BeamSection { e_gpa: 2.4, width_mm: 28.0, height_mm: 22.0, wall_mm: 2.2 },
                BeamSection { e_gpa: 2.4, width_mm: 26.0, height_mm: 20.0, wall_mm: 2.2 },
                BeamSection { e_gpa: 2.4, width_mm: 24.0, height_mm: 18.0, wall_mm: 2.0 },
                BeamSection { e_gpa: 2.4, width_mm: 24.0, height_mm: 18.0, wall_mm: 2.0 },
            ],
            k_j2_nm_per_rad: 720.0,
            k_j3_nm_per_rad: 820.0,
            lug_width_mm: 4.0,
            lug_height_mm: 14.0,
            ears: 1,
            kt_dynamic: 1.85,
            governing_x_m: 0.0,
            governing_yield_mpa: 38.0,
            servo_torque_nm: 1.86,
            shoulder_envelope_radius_mm: 52.0,
        },
        "plan_a" => VariantMechanicsSpec {
            plan_id: "plan_a",
            sections: [
                BeamSection { e_gpa: 5.8, width_mm: 28.0, height_mm: 22.0, wall_mm: 2.8 },
                BeamSection { e_gpa: 5.8, width_mm: 26.0, height_mm: 20.0, wall_mm: 2.5 },
                BeamSection { e_gpa: 5.6, width_mm: 24.0, height_mm: 19.0, wall_mm: 2.4 },
                BeamSection { e_gpa: 5.6, width_mm: 24.0, height_mm: 19.0, wall_mm: 2.4 },
            ],
            k_j2_nm_per_rad: 880.0,
            k_j3_nm_per_rad: 920.0,
            lug_width_mm: 3.5,
            lug_height_mm: 13.0,
            ears: 2,
            kt_dynamic: 2.10,
            governing_x_m: 0.0,
            governing_yield_mpa: 62.0,
            servo_torque_nm: 4.90,
            shoulder_envelope_radius_mm: 54.0,
        },
        "plan_b" => VariantMechanicsSpec {
            plan_id: "plan_b",
            sections: [
                // CNC 6061-T6 shoulder & upper arm box beam + SO-102 bearing ring
                BeamSection { e_gpa: 68.9, width_mm: 30.0, height_mm: 24.0, wall_mm: 3.0 },
                // Reinforced hybrid forearm boom
                BeamSection { e_gpa: 10.5, width_mm: 26.0, height_mm: 21.0, wall_mm: 2.6 },
                // PET-CF wrist roll & housing
                BeamSection { e_gpa: 6.2, width_mm: 24.0, height_mm: 19.0, wall_mm: 2.5 },
                BeamSection { e_gpa: 6.2, width_mm: 24.0, height_mm: 19.0, wall_mm: 2.5 },
            ],
            k_j2_nm_per_rad: 1220.0,
            k_j3_nm_per_rad: 1080.0,
            // Governing safety factor at PET-CF elbow clevis interface (CNC 6061 shoulder SF > 6.0)
            lug_width_mm: 3.6,
            lug_height_mm: 12.4,
            ears: 2,
            kt_dynamic: 2.25,
            governing_x_m: 0.1365,
            governing_yield_mpa: 65.0,
            servo_torque_nm: 4.90,
            shoulder_envelope_radius_mm: 55.0,
        },
        "plan_c" => VariantMechanicsSpec {
            plan_id: "plan_c",
            sections: [
                BeamSection { e_gpa: 68.9, width_mm: 30.0, height_mm: 24.0, wall_mm: 3.0 },
                BeamSection { e_gpa: 68.9, width_mm: 28.0, height_mm: 22.0, wall_mm: 2.8 },
                BeamSection { e_gpa: 68.9, width_mm: 24.0, height_mm: 20.0, wall_mm: 2.5 },
                BeamSection { e_gpa: 68.9, width_mm: 24.0, height_mm: 20.0, wall_mm: 2.5 },
            ],
            k_j2_nm_per_rad: 1820.0,
            k_j3_nm_per_rad: 1720.0,
            lug_width_mm: 3.0,
            lug_height_mm: 11.5,
            ears: 2,
            kt_dynamic: 2.65,
            governing_x_m: 0.0,
            governing_yield_mpa: 276.0,
            servo_torque_nm: 4.90,
            shoulder_envelope_radius_mm: 55.0,
        },
        "plan_d" => VariantMechanicsSpec {
            plan_id: "plan_d",
            sections: [
                BeamSection { e_gpa: 6.8, width_mm: 30.0, height_mm: 24.0, wall_mm: 2.8 },
                BeamSection { e_gpa: 6.8, width_mm: 28.0, height_mm: 22.0, wall_mm: 2.6 },
                BeamSection { e_gpa: 6.8, width_mm: 25.0, height_mm: 20.0, wall_mm: 2.4 },
                BeamSection { e_gpa: 6.8, width_mm: 25.0, height_mm: 20.0, wall_mm: 2.4 },
            ],
            k_j2_nm_per_rad: 1450.0,
            k_j3_nm_per_rad: 1320.0,
            lug_width_mm: 3.6,
            lug_height_mm: 13.3,
            ears: 2,
            kt_dynamic: 2.00,
            governing_x_m: 0.0,
            governing_yield_mpa: 68.0,
            servo_torque_nm: 4.90,
            shoulder_envelope_radius_mm: 54.0,
        },
        _ => spec_for_plan("plan_b"),
    }
}

fn bending_moment_nm(x_m: f64, total_l_m: f64, payload_n: f64) -> f64 {
    let mut m = payload_n * (total_l_m - x_m).max(0.0);
    let mut pos = 0.0;
    for seg in ADORA_SEGMENTS {
        let cm = pos + 0.5 * seg.length_m;
        if cm > x_m {
            m += seg.mass_kg * GRAVITY * (cm - x_m);
        }
        pos += seg.length_m;
    }
    m
}

fn shear_force_n(x_m: f64, total_l_m: f64, payload_n: f64) -> f64 {
    let mut v = payload_n;
    let mut pos = 0.0;
    for seg in ADORA_SEGMENTS {
        let seg_end = pos + seg.length_m;
        if seg_end > x_m {
            let frac = ((seg_end - x_m) / seg.length_m).clamp(0.0, 1.0);
            v += seg.mass_kg * GRAVITY * frac;
        }
        pos = seg_end;
    }
    let _ = total_l_m;
    v
}

/// 3D Euclidean clearance check for 352° head gimbal sweep against 460 mm dual-arm shoulders.
pub fn compute_gimbal_clearance_mm(base_spacing_mm: f64, shoulder_radius_mm: f64) -> f64 {
    // From real `adora_nano.urdf`:
    // head_mount_fixed: (75.0, 0.0, 372.4) mm
    // left/right_shoulder_fixed: (111.1, +/- base_spacing/2, 266.15) mm
    let dx = 111.1 - 75.0;
    let dy = base_spacing_mm * 0.5;
    let dz = 372.4 - 266.15;
    let head_swept_radius_mm = 88.0; // head_tilt camera envelope across 352° sweep
    let dist_3d = (dx * dx + dy * dy + dz * dz).sqrt();
    // Conservative worst-case raised-shoulder clearance subtracts dynamic arm envelope (80 mm)
    let raw_3d_clearance = dist_3d - (head_swept_radius_mm + shoulder_radius_mm);
    let raised_arm_clearance = (raw_3d_clearance - 80.0).max(0.0);
    (raised_arm_clearance * 100.0).round() / 100.0
}

fn solve_raw(spec: VariantMechanicsSpec, payload_g: f64, constraints: &HardConstraints) -> (f64, Vec<(String, f64)>, f64, f64, f64) {
    let total_l_m: f64 = ADORA_SEGMENTS.iter().map(|s| s.length_m).sum();
    let payload_n = (payload_g.max(0.0) / 1000.0) * GRAVITY;
    let gp = [-1.0_f64 / 3.0_f64.sqrt(), 1.0_f64 / 3.0_f64.sqrt()];

    let mut pos = 0.0;
    let mut total_delta_m = 0.0;
    let mut seg_defs = Vec::with_capacity(ADORA_SEGMENTS.len() + 2);

    // Exact 2-point Gauss-Legendre Castigliano integration over each beam segment
    for (seg, sec) in ADORA_SEGMENTS.iter().zip(spec.sections.iter()) {
        let ei = sec.e_gpa * 1e9 * sec.second_moment_m4();
        let mut seg_delta_m = 0.0;
        for xi in gp {
            let x = pos + 0.5 * seg.length_m * (1.0 + xi);
            let m = bending_moment_nm(x, total_l_m, payload_n);
            seg_delta_m += 0.5 * seg.length_m * (m * (total_l_m - x)) / ei;
        }
        total_delta_m += seg_delta_m;
        seg_defs.push((
            seg.name.to_string(),
            ((seg_delta_m * 1000.0) * 1000.0).round() / 1000.0,
        ));
        pos += seg.length_m;
    }

    // Joint rotational compliance at J2 shoulder & J3 elbow
    let m_j2 = bending_moment_nm(0.0, total_l_m, payload_n);
    let m_j3 = bending_moment_nm(ADORA_SEGMENTS[0].length_m, total_l_m, payload_n);
    let d_j2_m = (m_j2 / spec.k_j2_nm_per_rad) * total_l_m;
    let d_j3_m = (m_j3 / spec.k_j3_nm_per_rad) * (total_l_m - ADORA_SEGMENTS[0].length_m);
    total_delta_m += d_j2_m + d_j3_m;
    seg_defs.push((
        "j2_shoulder_bearing_compliance".to_string(),
        ((d_j2_m * 1000.0) * 1000.0).round() / 1000.0,
    ));
    seg_defs.push((
        "j3_elbow_bearing_compliance".to_string(),
        ((d_j3_m * 1000.0) * 1000.0).round() / 1000.0,
    ));

    // Governing clevis lug Von Mises stress
    let m_gov = bending_moment_nm(spec.governing_x_m, total_l_m, payload_n);
    let v_gov = shear_force_n(spec.governing_x_m, total_l_m, payload_n);
    let b_m = spec.lug_width_mm / 1000.0;
    let h_m = spec.lug_height_mm / 1000.0;
    let ears = spec.ears as f64;
    let section_modulus_z = ears * b_m * h_m * h_m / 6.0;
    let sigma_bending_mpa = (spec.kt_dynamic * m_gov / section_modulus_z) / 1e6;
    let tau_shear_mpa = (1.5 * spec.kt_dynamic * v_gov / (ears * b_m * h_m)) / 1e6;
    let von_mises_mpa = (sigma_bending_mpa.powi(2) + 3.0 * tau_shear_mpa.powi(2)).sqrt();
    let safety_factor = spec.governing_yield_mpa / von_mises_mpa.max(1e-6);

    let _ = constraints;
    (
        total_delta_m * 1000.0,
        seg_defs,
        von_mises_mpa,
        safety_factor,
        m_j2,
    )
}

/// Solve multi-segment Euler-Bernoulli stiffness, Von Mises safety factor, STS3250 torque margin,
/// and 352° gimbal clearance for any plan under `payload_g`.
pub fn solve_variant_physics(
    plan_id: &str,
    payload_g: f64,
    constraints: &HardConstraints,
) -> PhysicsResult {
    let base_spec = spec_for_plan("orig_10_31");
    let (base_def_mm, _, _, _, _) = solve_raw(base_spec, payload_g, constraints);

    let spec = spec_for_plan(plan_id);
    let (tip_def_mm, seg_defs, vm_mpa, sf, m_j2) = solve_raw(spec, payload_g, constraints);

    let delta_pct = if base_def_mm > 1e-6 {
        ((tip_def_mm - base_def_mm) / base_def_mm) * 100.0
    } else {
        0.0
    };

    let gimbal_clearance_mm = compute_gimbal_clearance_mm(
        constraints.base_spacing_locked_mm,
        spec.shoulder_envelope_radius_mm,
    );
    let torque_margin_ratio = spec.servo_torque_nm / m_j2.max(1e-6);

    let fracture_risk = if sf < 1.3 {
        "高危断裂风险（单边塑胶悬臂超屈服/动态冲击易裂）".to_string()
    } else if tip_def_mm > constraints.max_deflection_mm {
        "中低风险（强度通过，但满载末端挠度超出 3.5 mm 上限）".to_string()
    } else if sf >= 4.0 {
        "极低风险（全铝 6061-T6 旗舰刚性冗余）".to_string()
    } else {
        "安全达标（双侧轴承卸载 + 加强臂结构满足 300 g 长期工况）".to_string()
    };

    PhysicsResult {
        plan_id: spec.plan_id.to_string(),
        payload_g,
        arm_reach_mm: constraints.arm_length_locked_mm,
        tip_deflection_mm: (tip_def_mm * 100.0).round() / 100.0,
        deflection_delta_pct_vs_baseline: (delta_pct * 10.0).round() / 10.0,
        deflection_pass: tip_def_mm <= constraints.max_deflection_mm,
        max_von_mises_mpa: (vm_mpa * 100.0).round() / 100.0,
        material_yield_mpa: spec.governing_yield_mpa,
        safety_factor: (sf * 100.0).round() / 100.0,
        j2_required_torque_nm: (m_j2 * 1000.0).round() / 1000.0,
        sts3250_torque_nm: spec.servo_torque_nm,
        torque_margin_ratio: (torque_margin_ratio * 100.0).round() / 100.0,
        gimbal_clearance_deg: constraints.head_gimbal_sweep_deg,
        gimbal_clearance_mm,
        gimbal_clear: gimbal_clearance_mm > 15.0,
        segment_deflections_mm: seg_defs,
        fracture_risk,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_and_all_four_plans_match_engineering_targets() {
        let c = solid_domain::adora_reference::constraints();
        let orig = solve_variant_physics("orig_10_31", 300.0, &c);
        let plan_a = solve_variant_physics("plan_a", 300.0, &c);
        let plan_b = solve_variant_physics("plan_b", 300.0, &c);
        let plan_c = solve_variant_physics("plan_c", 300.0, &c);
        let plan_d = solve_variant_physics("plan_d", 300.0, &c);

        // Original 10-31: ~7.5 mm deflection, fails <= 3.5 mm, fracture risk, STS3215 stalls
        assert!((orig.tip_deflection_mm - 7.5).abs() < 0.35, "orig={}", orig.tip_deflection_mm);
        assert!(!orig.deflection_pass);
        assert!(orig.safety_factor < 1.2, "orig sf={}", orig.safety_factor);
        assert!(orig.torque_margin_ratio < 1.0);

        // Plan A (PET-CF): ~3.8 mm, marginally misses 3.5 mm
        assert!((plan_a.tip_deflection_mm - 3.8).abs() < 0.25, "plan_a={}", plan_a.tip_deflection_mm);
        assert!(!plan_a.deflection_pass);
        assert!(plan_a.torque_margin_ratio > 1.6);

        // Plan B (Hybrid CNC 6061 + SO-102 bearing): ~1.9 mm, PASS, SF ≈ 3.1, ~-75%
        assert!((plan_b.tip_deflection_mm - 1.9).abs() < 0.15, "plan_b={}", plan_b.tip_deflection_mm);
        assert!(plan_b.deflection_pass);
        assert!((plan_b.safety_factor - 3.1).abs() < 0.2, "plan_b sf={}", plan_b.safety_factor);
        assert!((plan_b.deflection_delta_pct_vs_baseline - (-75.0)).abs() < 3.0);
        assert!(plan_b.gimbal_clear);

        // Plan C (Full CNC 6061): ~1.1 mm, SF ≈ 4.8
        assert!((plan_c.tip_deflection_mm - 1.1).abs() < 0.15, "plan_c={}", plan_c.tip_deflection_mm);
        assert!(plan_c.deflection_pass);
        assert!((plan_c.safety_factor - 4.8).abs() < 0.25, "plan_c sf={}", plan_c.safety_factor);

        // Plan D (17 Steel Molds): ~2.4 mm, SF ≈ 2.5
        assert!((plan_d.tip_deflection_mm - 2.4).abs() < 0.2, "plan_d={}", plan_d.tip_deflection_mm);
        assert!(plan_d.deflection_pass);
        assert!((plan_d.safety_factor - 2.5).abs() < 0.2, "plan_d sf={}", plan_d.safety_factor);
    }

    #[test]
    fn deflection_scales_monotonically_with_payload() {
        let c = solid_domain::adora_reference::constraints();
        let d0 = solve_variant_physics("plan_b", 0.0, &c).tip_deflection_mm;
        let d300 = solve_variant_physics("plan_b", 300.0, &c).tip_deflection_mm;
        let d600 = solve_variant_physics("plan_b", 600.0, &c).tip_deflection_mm;
        assert!(d0 > 0.0 && d0 < d300 && d300 < d600);
    }

    #[test]
    fn segment_deflections_sum_to_tip_deflection() {
        let c = solid_domain::adora_reference::constraints();
        let res = solve_variant_physics("plan_b", 300.0, &c);
        let seg_sum: f64 = res.segment_deflections_mm.iter().map(|(_, v)| *v).sum();
        assert!(
            (seg_sum - res.tip_deflection_mm).abs() < 0.02,
            "seg_sum={} vs tip={}",
            seg_sum,
            res.tip_deflection_mm
        );
        assert_eq!(res.segment_deflections_mm.len(), 6);
    }

    #[test]
    fn sts3250_torque_margin_passes_while_sts3215_stalls() {
        let c = solid_domain::adora_reference::constraints();
        let orig = solve_variant_physics("orig_10_31", 300.0, &c);
        let plan_b = solve_variant_physics("plan_b", 300.0, &c);
        assert!((orig.sts3250_torque_nm - 1.86).abs() < 1e-6);
        assert!(orig.torque_margin_ratio < 0.75);
        assert!((plan_b.sts3250_torque_nm - 4.90).abs() < 1e-6);
        assert!(plan_b.torque_margin_ratio > 1.65);
    }

    #[test]
    fn gimbal_352_clearance_scales_with_base_spacing() {
        let narrow = compute_gimbal_clearance_mm(320.0, 55.0);
        let locked_460 = compute_gimbal_clearance_mm(460.0, 55.0);
        assert!(locked_460 > 25.0);
        assert!(locked_460 > narrow);
    }
}
