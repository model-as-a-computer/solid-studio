//! Pure-Rust Vacuum Casting (硅胶复模) Engineering & Small-Batch TCO Crossover Kernel.
//! Bridges prototype 3D printing (N=1..15) and hard injection tooling (N=500+) for
//! robotics small-batch runs (N=15..150 units).

use crate::{bounds, dfm, dot, normal, Triangle};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VacuumResin {
    #[default]
    PuAbs8400,
    PuPcClear,
    PuPaTough,
    PuElastomer60A,
    PuFlameV0,
}

impl VacuumResin {
    pub fn parse_loose(s: &str) -> Self {
        let lower = s.trim().to_ascii_lowercase();
        if lower.contains("pc") || lower.contains("clear") || lower.contains("透明") {
            Self::PuPcClear
        } else if lower.contains("pa") || lower.contains("nylon") || lower.contains("尼龙") {
            Self::PuPaTough
        } else if lower.contains("60a") || lower.contains("tpu") || lower.contains("elast") || lower.contains("软") {
            Self::PuElastomer60A
        } else if lower.contains("v0") || lower.contains("fr") || lower.contains("flame") || lower.contains("阻燃") {
            Self::PuFlameV0
        } else {
            Self::PuAbs8400
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PuAbs8400 => "PU-8400 仿 ABS 聚氨酯",
            Self::PuPcClear => "PU-8150 仿 PC 透明聚氨酯",
            Self::PuPaTough => "PU-8460 仿尼龙高韧聚氨酯",
            Self::PuElastomer60A => "PU-60A 仿 TPU 软胶弹性体",
            Self::PuFlameV0 => "PU-FR UL94-V0 阻燃聚氨酯",
        }
    }

    /// `(density_g_cm3, cny_per_kg, shrink_pct, tensile_mpa, cure_min, master_cnc_preferred)`
    pub fn spec(self) -> (f64, f64, f32, f32, f64, bool) {
        match self {
            Self::PuAbs8400 => (1.16, 115.0, 0.18, 48.0, 45.0, false),
            Self::PuPcClear => (1.19, 185.0, 0.22, 60.0, 65.0, true),
            Self::PuPaTough => (1.14, 155.0, 0.20, 56.0, 55.0, false),
            Self::PuElastomer60A => (1.10, 140.0, 0.28, 12.0, 60.0, false),
            Self::PuFlameV0 => (1.26, 175.0, 0.16, 52.0, 50.0, false),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VacuumCastRequest {
    pub part_id: String,
    pub resin: VacuumResin,
    pub batch_qty: u32,
}

impl Default for VacuumCastRequest {
    fn default() -> Self {
        Self {
            part_id: "part".into(),
            resin: VacuumResin::PuAbs8400,
            batch_qty: 50,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatchProcessComparison {
    pub batch_qty: u32,
    pub vacuum_cast_unit_cny: f64,
    pub fdm_unit_cny: f64,
    pub sla_unit_cny: f64,
    pub sls_unit_cny: f64,
    pub cnc_unit_cny: f64,
    pub al_mold_unit_cny: f64,
    pub winner: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VacuumCastReport {
    pub part_id: String,
    pub resin: VacuumResin,
    pub resin_label: String,
    pub batch_qty: u32,
    pub bbox_size_mm: [f32; 3],
    pub part_volume_cm3: f64,
    pub part_mass_g: f64,
    pub shrinkage_pct: f32,
    pub tensile_mpa: f32,
    pub master_process: String,
    pub master_cost_cny: f64,
    pub silicone_block_mm: [f32; 3],
    pub silicone_weight_kg: f64,
    pub shots_per_mold: u32,
    pub molds_required: u32,
    pub single_silicone_mold_cny: f64,
    pub total_tooling_cny: f64,
    pub casting_piece_cny: f64,
    pub unit_tco_cny: f64,
    pub lead_time_days: u32,
    pub sweet_spot_window: String,
    pub crossover_table: Vec<BatchProcessComparison>,
    pub recommendations: Vec<String>,
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Analyze any 3D mesh for Vacuum Casting (硅胶复模) tooling, mold life, and multi-process TCO crossover.
pub fn analyze_vacuum_casting(
    mesh: &[Triangle],
    req: &VacuumCastRequest,
) -> Result<VacuumCastReport, String> {
    let (lo, hi) = bounds(mesh)?;
    let size = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let vol_mm3 = dfm::volume_mm3(mesh).unwrap_or_else(|_| {
        (size[0] as f64 * size[1] as f64 * size[2] as f64 * 0.28).max(500.0)
    });
    let vol_cm3 = (vol_mm3 / 1000.0).max(0.5);
    let area_cm2 = mesh
        .iter()
        .map(|t| {
            let n = normal(t);
            0.5 * (dot(n, n) as f64).sqrt()
        })
        .sum::<f64>()
        / 100.0;

    let (density, pu_cny_kg, shrink_pct, tensile_mpa, cure_min, cnc_master) = req.resin.spec();
    let part_mass_g = r2(vol_cm3 * density);

    // Estimate geometry complexity from surface-to-volume ratio (thin ribs/undercuts tear silicone faster)
    let sv_ratio = area_cm2 / vol_cm3.powf(2.0 / 3.0).max(0.1);
    let shots_per_mold: u32 = if sv_ratio > 14.0 {
        16
    } else if sv_ratio > 10.0 {
        20
    } else {
        24
    };

    // Master pattern (high-precision SLA + hand sanding, or CNC PMMA for optical clarity)
    let master_process = if cnc_master {
        "CNC PMMA 精抛光母模".to_string()
    } else {
        "工业级 0.05mm SLA 精密打磨母模".to_string()
    };
    let master_cost_cny = if cnc_master {
        r2(280.0 + vol_cm3 * 2.6 + area_cm2 * 0.45)
    } else {
        r2(140.0 + vol_cm3 * 1.45 + area_cm2 * 0.28)
    };

    // Silicone block: 25 mm wall margin around part on every side
    let block_mm = [size[0] + 50.0, size[1] + 50.0, size[2] + 50.0];
    let block_vol_cm3 = (block_mm[0] as f64 * block_mm[1] as f64 * block_mm[2] as f64) / 1000.0;
    let sil_vol_cm3 = (block_vol_cm3 - vol_cm3).max(120.0);
    let silicone_weight_kg = r2((sil_vol_cm3 * 1.12) / 1000.0); // Shore A 40 platinum silicone ~1.12 g/cm³
    let single_silicone_mold_cny = r2(silicone_weight_kg * 135.0 + 180.0 + area_cm2 * 0.22);

    // Per-shot casting cost: PU resin + 15% runner/degas waste + oven/demold/trim labor
    let casting_piece_cny = r2(
        (part_mass_g * 1.15 / 1000.0) * pu_cny_kg
            + (cure_min / 60.0) * 18.0
            + 9.5
            + area_cm2 * 0.04,
    );

    let eval_vc = |qty: u32| -> (u32, f64, f64) {
        let q = qty.max(1);
        let molds = q.div_ceil(shots_per_mold);
        let tooling = r2(master_cost_cny + molds as f64 * single_silicone_mold_cny);
        let unit = r2(casting_piece_cny + tooling / q as f64);
        (molds, tooling, unit)
    };

    let (molds_required, total_tooling_cny, unit_tco_cny) = eval_vc(req.batch_qty);

    // Crossover comparison across representative batch sizes
    let fdm_base = 8.0 + vol_cm3 * 0.48 + area_cm2 * 0.05;
    let sla_base = 12.0 + vol_cm3 * 0.95 + area_cm2 * 0.07;
    let sls_base = 14.0 + vol_cm3 * 0.82 + area_cm2 * 0.06;
    let cnc_est = crate::machining::estimate(
        dfm::Method::ThreeAxisR3,
        size,
        vol_cm3,
        area_cm2,
        0,
        1.0,
    );
    let al_mold_tool = (18000.0 + area_cm2 * 22.0 + (size[0].max(size[1]) as f64) * 45.0).clamp(16000.0, 95000.0);
    let al_mold_piece = 3.2 + (vol_cm3 * 1.15 / 1000.0) * 32.0 + area_cm2 * 0.012;

    let mut crossover_table = Vec::new();
    let mut vc_win_batches = Vec::new();
    for &n in &[5_u32, 10, 20, 35, 50, 100, 200, 500] {
        let (_, _, vc_u) = eval_vc(n);
        let qf = crate::machining::quantity_factor(n as f64);
        let fdm_u = r2(fdm_base * qf);
        let sla_u = r2(sla_base * qf);
        let sls_u = r2(sls_base * qf);
        let cnc_u = r2(cnc_est.single_piece_cny * qf);
        let mold_u = r2(al_mold_piece + al_mold_tool / n as f64);

        let options = [
            ("硅胶复模", vc_u),
            ("FDM", fdm_u),
            ("SLA", sla_u),
            ("SLS", sls_u),
            ("CNC", cnc_u),
            ("铝模注塑", mold_u),
        ];
        let winner = options
            .iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|o| o.0.to_string())
            .unwrap_or_default();
        if winner == "硅胶复模" {
            vc_win_batches.push(n);
        }
        crossover_table.push(BatchProcessComparison {
            batch_qty: n,
            vacuum_cast_unit_cny: vc_u,
            fdm_unit_cny: fdm_u,
            sla_unit_cny: sla_u,
            sls_unit_cny: sls_u,
            cnc_unit_cny: cnc_u,
            al_mold_unit_cny: mold_u,
            winner,
        });
    }

    let sweet_spot_window = if let (Some(&lo_n), Some(&hi_n)) = (vc_win_batches.first(), vc_win_batches.last()) {
        format!("{lo_n}–{hi_n} 套为硅胶复模综合 TCO 最优窗口")
    } else {
        "适合 15–120 套外观接近注塑件的小批量试产（比铝模省 85%+ 前期模费）".to_string()
    };

    let lead_time_days = 5 + (molds_required.saturating_sub(1)).min(4);
    let mut recommendations = vec![
        format!(
            "单套硅胶模寿命约 {shots_per_mold} 模，当前批量 {} 套需制作 {molds_required} 套硅胶模（总工装 ¥{total_tooling_cny:.0}）",
            req.batch_qty
        ),
        format!(
            "选用 {}（缩水 {:.2}% · 抗拉 {:.0} MPa），母模建议按 {:.2}% 缩放预补偿",
            req.resin.label(),
            shrink_pct,
            tensile_mpa,
            shrink_pct
        ),
    ];
    if req.batch_qty >= 250 {
        recommendations.push("批量 >= 250 套时硅胶模翻模次数偏高，建议切换至 7075 铝模或 P20 钢模注塑".into());
    } else if req.batch_qty <= 5 {
        recommendations.push("批量 <= 5 套时母模摊销较高，可对比直接 SLA/SLS 打印".into());
    }

    Ok(VacuumCastReport {
        part_id: req.part_id.clone(),
        resin: req.resin,
        resin_label: req.resin.label().to_string(),
        batch_qty: req.batch_qty,
        bbox_size_mm: size.map(|v| (v * 100.0).round() / 100.0),
        part_volume_cm3: r2(vol_cm3),
        part_mass_g,
        shrinkage_pct: shrink_pct,
        tensile_mpa,
        master_process,
        master_cost_cny,
        silicone_block_mm: block_mm.map(|v| (v * 10.0).round() / 10.0),
        silicone_weight_kg,
        shots_per_mold,
        molds_required,
        single_silicone_mold_cny,
        total_tooling_cny,
        casting_piece_cny,
        unit_tco_cny,
        lead_time_days,
        sweet_spot_window,
        crossover_table,
        recommendations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_csg_cad::{extrude, Region};

    #[test]
    fn vacuum_casting_computes_mold_count_and_crossover() {
        let m = extrude(&[Region::rect(120.0, 80.0)], 25.0, 0.0, false).unwrap();
        let tris: Vec<Triangle> = m
            .triangles
            .iter()
            .map(|t| {
                t.map(|i| {
                    let v = m.vertices[i as usize];
                    [v.x as f32, v.y as f32, v.z as f32]
                })
            })
            .collect();
        let rep = analyze_vacuum_casting(
            &tris,
            &VacuumCastRequest {
                part_id: "shell_cover".into(),
                resin: VacuumResin::PuAbs8400,
                batch_qty: 50,
            },
        )
        .unwrap();
        assert!(rep.molds_required >= 2 && rep.molds_required <= 4);
        assert!(rep.unit_tco_cny > rep.casting_piece_cny);
        assert_eq!(rep.crossover_table.len(), 8);
    }
}
