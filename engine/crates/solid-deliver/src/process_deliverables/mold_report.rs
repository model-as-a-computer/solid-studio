use super::*;

use super::bom::unit_quote;
pub(super) fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn pin_status(p: &solid_domain::EjectorPinSpec) -> &'static str {
    if !(p.whitening_risk || p.punching_risk) {
        "局部应力符合限值"
    } else if !p.recommended_diameter_fits {
        "建议径空间不足，需重新布置"
    } else if p.punching_risk && p.whitening_risk {
        "顶白和顶穿风险"
    } else if p.punching_risk {
        "顶穿风险"
    } else {
        "顶白风险"
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_mold_dfm_markdown(
    asm: &AssemblyGraph,
    part: &PartNode,
    mat: &solid_domain::MaterialEntry50,
    pc: &solid_domain::PackingCoolingReport,
    w_conf: &solid_domain::WarpageFeaReport,
    w_str: &solid_domain::WarpageFeaReport,
    uc: &solid_domain::UndercutEjectorReport,
    dfm: &solid_domain::CadApplyDfmBrepReport,
) -> String {
    let mut md = format!(
        "# 注塑开模 DFM / 保压冷却 / 翘曲顶出工程对账报告\n\n\
         - **装配体**：`{}`（批量 `N = {}`）\n\
         - **当前开模件**：`{}`（尺寸 `{:.1} × {:.1} × {:.1} mm`，体积 `{:.2} cm³`）\n\
         - **选用树脂（50 材料库）**：`{}`（`{}` · 熔温 `{:.0}°C` / 模温 `{:.0}°C` / 顶出 `{:.0}°C` / 缩水 `{:.2}%/{:.2}%` / 单价 `¥{:.1}/kg`）\n\
         - **几何改模内核**：`{}`（实体闭合 `valid_solid = {}`，体积变化 `{:+.2}%`）\n\n\
         ## 一、保压、缩痕与随形水路 vs 直钻水路冷却对比\n\n\
         | 指标 | 随形水路 (Conformal) | 钻孔直水路 (Straight) | 直钻减随形 |\n\
         |---|---:|---:|---:|\n\
         | 冷却时间 (s) | **{:.2} s** | {:.2} s | **{:+.2} s ({:+.1}%)** |\n\
         | 每模成型周期 (s) | **{:.2} s** | {:.2} s | 机时费差 **¥{:+.2}/件** (批量 ¥{:+.2}) |\n\
         | 模壁温差 ΔT (°C) | **{:.2} °C** | {:.2} °C | 温差估计 |\n\
         | 冷却液雷诺数 Re | {:.0} (湍流={}) | {:.0} (湍流={}) | 按雷诺数判断 |\n\
         | 当前选定水路 | 体收缩 {:.2}% | 最大缩痕 **{:.3} mm** (Pass={}) | 浇口冻结 {:.2} s |\n\n\
         ## 二、3D Hex8 热力耦合翘曲有限元分析\n\n\
         - **随形冷却方案**：最大翘曲 **`{:.3} mm`**，平面度误差 **`{:.3} mm`**（公差 `{:.2} mm`，结论：**`{}`**），反向位移预览 `[{:+.3}, {:+.3}, {:+.3}] mm`\n\
         - **直钻水路对照**：最大翘曲 `{:.3} mm`，平面度误差 `{:.3} mm`（网格 `{}` `HEX8` 单元，`{}` DOFs，PCG 残差 `{:.2e}`）\n\n\
         ## 三、BVH 双向开模倒扣滑块与顶针发白校核\n\n\
         - **开模方向**：`{}` 轴 | **倒扣三角面**：`{}` / `{}` (`{:.2}%`) | **倒扣投影面积**：`{:.1} mm²` | **滑块口袋数**：`{}`\n\
         - **脱模力 `F_demold`**：`{:.3} kN` | **顶出许用应力 `0.65·σ_y`**：`{:.2} MPa` | **发白风险顶针数**：`{}` / `{}`\n\n",
        asm.assembly_name,
        asm.batch_qty,
        part.part_id,
        part.metrics.bbox_size_mm[0],
        part.metrics.bbox_size_mm[1],
        part.metrics.bbox_size_mm[2],
        part.metrics.volume_cm3,
        mat.display_name_zh,
        mat.grade_code,
        mat.melt_temp_c,
        mat.mold_temp_c,
        mat.eject_temp_c,
        mat.shrink_flow_pct,
        mat.shrink_trans_pct,
        mat.cost_cny_per_kg,
        dfm.geometry_backend,
        dfm.valid_solid,
        dfm.volume_delta_pct,
        pc.conformal.cooling_time_s,
        pc.straight.cooling_time_s,
        pc.straight.cooling_time_s-pc.conformal.cooling_time_s,
        100.*(pc.straight.cooling_time_s-pc.conformal.cooling_time_s)/pc.straight.cooling_time_s.max(1e-6),
        pc.conformal.total_cycle_s,
        pc.straight.total_cycle_s,
        pc.unit_cost_savings_cny,
        pc.batch_cost_savings_cny,
        pc.conformal.mold_wall_delta_c,
        pc.straight.mold_wall_delta_c,
        pc.conformal.coolant_reynolds,
        pc.conformal.turbulent_flow,
        pc.straight.coolant_reynolds,
        pc.straight.turbulent_flow,
        pc.volumetric_shrinkage_pct,
        pc.max_sink_mark_mm,
        pc.sink_mark_pass,
        pc.gate_freeze_time_s,
        w_conf.max_warpage_mm,
        w_conf.flatness_error_mm,
        w_conf.tolerance_mm,
        if w_conf.pass { "PASS" } else { "REVIEW" },
        w_conf.inverse_camber_compensation_mm[0],
        w_conf.inverse_camber_compensation_mm[1],
        w_conf.inverse_camber_compensation_mm[2],
        w_str.max_warpage_mm,
        w_str.flatness_error_mm,
        w_str.hex_element_count,
        w_str.dof_count,
        w_str.pcg_residual,
        uc.pull_axis.to_uppercase(),
        uc.undercut_tri_count,
        uc.total_tri_count,
        uc.undercut_pct,
        uc.projected_undercut_area_mm2,
        uc.pocket_count,
        uc.demold_force_kn,
        uc.allowable_pin_stress_mpa,
        uc.whitening_risk_count,
        uc.ejector_pins.len()
    );
    if !uc.pockets.is_empty() {
        md.push_str("### 滑块口袋清单\n| 编号 | 倒扣面数 | 投影面积 (mm²) | 滑块方向 | 最小抽芯行程 (mm) |\n|---:|---:|---:|---|---:|\n");
        for pk in &uc.pockets {
            md.push_str(&format!(
                "| S{:02} | {} | {:.1} | `[{:.2}, {:.2}, {:.2}]` | **{:.1} mm** |\n",
                pk.pocket_id,
                pk.tri_count,
                pk.projected_area_mm2,
                pk.slider_dir[0],
                pk.slider_dir[1],
                pk.slider_dir[2],
                pk.required_slider_stroke_mm
            ));
        }
        md.push('\n');
    }
    md.push_str("### 顶针布置与顶白应力校核\n| 顶针 | 坐标 (mm) | 局部壁厚 (mm) | 现选径 (mm) | 接触应力 (MPa) | 推荐径 (mm) | 状态 |\n|---:|---|---:|---:|---:|---:|---|\n");
    for pin in &uc.ejector_pins {
        md.push_str(&format!(
            "| E{:02} | `({:.1}, {:.1}, {:.1})` | {:.2} | Ø{:.1} | {:.2} | Ø{:.1} | {} |\n",
            pin.pin_id,
            pin.x,
            pin.y,
            pin.z,
            pin.local_wall_mm,
            pin.dia_mm,
            pin.stress_mpa,
            pin.recommended_dia_mm,
            pin_status(pin)
        ));
    }
    md
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_mold_dfm_html(
    asm: &AssemblyGraph,
    part: &PartNode,
    mat: &solid_domain::MaterialEntry50,
    pc: &solid_domain::PackingCoolingReport,
    w_conf: &solid_domain::WarpageFeaReport,
    w_str: &solid_domain::WarpageFeaReport,
    uc: &solid_domain::UndercutEjectorReport,
    dfm: &solid_domain::CadApplyDfmBrepReport,
    rates: &serde_json::Value,
) -> String {
    let max_cool = pc
        .straight
        .total_cycle_s
        .max(pc.conformal.total_cycle_s)
        .max(1.0);
    let w_conf_bar = (pc.conformal.total_cycle_s / max_cool * 220.0).clamp(0.0, 220.0);
    let w_str_bar = (pc.straight.total_cycle_s / max_cool * 220.0).clamp(0.0, 220.0);

    let max_warp = w_str
        .max_warpage_mm
        .max(w_conf.max_warpage_mm)
        .max(w_conf.tolerance_mm)
        .max(0.1);
    let warp_c_bar = (w_conf.max_warpage_mm / max_warp * 220.0).clamp(0.0, 220.0);
    let warp_s_bar = (w_str.max_warpage_mm / max_warp * 220.0).clamp(0.0, 220.0);
    let tol_x = 95.0 + (w_conf.tolerance_mm / max_warp * 220.0).clamp(0.0, 220.0);

    let map: HashMap<_, _> = asm.parts.iter().map(|p| (&p.part_id, p)).collect();
    let tco_vals = [50, 200, 1000, 5000].map(|q| {
        round2(
            asm.units
                .iter()
                .map(|u| {
                    let members = u
                        .part_ids
                        .iter()
                        .filter_map(|id| map.get(id).copied())
                        .collect::<Vec<_>>();
                    unit_quote(&members, u.process, rates, q).0
                })
                .sum::<f64>(),
        )
    });
    let tco_max = tco_vals.iter().copied().fold(1.0_f64, f64::max);
    let pts: Vec<String> = tco_vals
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = 55.0 + i as f64 * 95.0;
            let y = 125.0 - (v / tco_max * 88.0);
            format!("{:.1},{:.1}", x, y)
        })
        .collect();

    let mut pin_rows = String::new();
    for pin in &uc.ejector_pins {
        pin_rows.push_str(&format!(
            "<tr><td>E{:02}</td><td>({:.1}, {:.1}, {:.1})</td><td>{:.2} mm</td><td>Ø{:.1}</td><td>{:.2} MPa</td><td>Ø{:.1}</td><td class='{}'>{}</td></tr>\n",
            pin.pin_id,
            pin.x,
            pin.y,
            pin.z,
            pin.local_wall_mm,
            pin.dia_mm,
            pin.stress_mpa,
            pin.recommended_dia_mm,
            if pin.whitening_risk || pin.punching_risk { "warn" } else { "ok" },
            pin_status(pin)
        ));
    }

    format!(
        r##"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<title>注塑开模 DFM 与冷却翘曲工程报告 — {asm}</title>
<style>
  body {{ font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", "Helvetica Neue", sans-serif; color: #1e293b; background: #f8fafc; margin: 0; padding: 28px; }}
  .sheet {{ max-width: 980px; margin: 0 auto; background: #ffffff; border: 1px solid #e2e8f0; border-radius: 12px; padding: 32px; box-shadow: 0 4px 18px rgba(15,23,42,0.06); }}
  h1 {{ margin: 0 0 8px 0; font-size: 22px; color: #0f172a; }}
  h2 {{ margin: 24px 0 10px 0; font-size: 16px; border-left: 4px solid #0284c7; padding-left: 10px; color: #0f172a; }}
  .meta {{ display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px; margin: 16px 0; }}
  .card {{ background: #f1f5f9; border-radius: 8px; padding: 12px 14px; font-size: 13px; }}
  .card b {{ display: block; font-size: 17px; color: #0f172a; margin-top: 4px; }}
  .charts {{ display: grid; grid-template-columns: 1fr 1fr; gap: 16px; margin-top: 12px; }}
  .chart-box {{ border: 1px solid #e2e8f0; border-radius: 8px; padding: 12px; background: #ffffff; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 13px; margin-top: 10px; }}
  th, td {{ border: 1px solid #cbd5e1; padding: 7px 10px; text-align: left; }}
  th {{ background: #f1f5f9; font-weight: 600; }}
  .ok {{ color: #15803d; font-weight: 600; }}
  .warn {{ color: #b45309; font-weight: 600; }}
  @media print {{ body {{ background: #fff; padding: 0; }} .sheet {{ box-shadow: none; border: none; }} }}
</style>
</head>
<body>
<div class="sheet">
  <h1>注塑开模 DFM · 保压冷却 · 3D 翘曲与顶出工程报告</h1>
  <p style="color:#475569;font-size:13px;margin:0;">装配体：<b>{asm}</b> · 当前开模件：<b>{part}</b> · 树脂：<b>{mat_zh} ({mat_grade})</b> · 改模内核：<b>{backend}</b> (实体闭合={valid})</p>

  <div class="meta">
    <div class="card">直钻减随形 · 周期差<b>{saved_s:+.2} s ({red_pct:+.1}%)</b>估算机时费差 ¥{unit_save:+.2}/件</div>
    <div class="card">3D HEX8 已选水路翘曲<b>{selected_w:.3} mm (平面度 {selected_f:.3} mm)</b>公差 ≤ {tol:.2} mm</div>
    <div class="card">BVH 倒扣与脱模力<b>{uc_n} 倒扣面 · {pockets} 滑块</b>F_demold = {fd:.2} kN</div>
  </div>

  <h2>一、随形冷却 vs 直水路周期与 3D 翘曲对比（内嵌矢量图表）</h2>
  <div class="charts">
    <div class="chart-box">
      <svg viewBox="0 0 380 140" width="100%" height="140">
        <text x="10" y="18" font-size="12" font-weight="600" fill="#0f172a">每模周期对比 (s)</text>
        <text x="10" y="58" font-size="11" fill="#334155">随形水路</text>
        <rect x="95" y="44" width="{w_conf_bar:.1}" height="20" rx="4" fill="#0ea5e9" />
        <text x="{w_conf_tx:.1}" y="58" font-size="11" font-weight="600" fill="#0369a1">{c_cyc:.1}s</text>
        <text x="10" y="98" font-size="11" fill="#334155">钻孔直水路</text>
        <rect x="95" y="84" width="{w_str_bar:.1}" height="20" rx="4" fill="#94a3b8" />
        <text x="{w_str_tx:.1}" y="98" font-size="11" fill="#475569">{s_cyc:.1}s</text>
      </svg>
    </div>
    <div class="chart-box">
      <svg viewBox="0 0 380 140" width="100%" height="140">
        <text x="10" y="18" font-size="12" font-weight="600" fill="#0f172a">3D Hex8 翘曲对比 (mm)</text>
        <text x="10" y="58" font-size="11" fill="#334155">随形冷却</text>
        <rect x="95" y="44" width="{warp_c_bar:.1}" height="20" rx="4" fill="#10b981" />
        <text x="{warp_c_tx:.1}" y="58" font-size="11" font-weight="600" fill="#047857">{wc:.3}mm</text>
        <text x="10" y="98" font-size="11" fill="#334155">直钻冷却</text>
        <rect x="95" y="84" width="{warp_s_bar:.1}" height="20" rx="4" fill="#f59e0b" />
        <text x="{warp_s_tx:.1}" y="98" font-size="11" fill="#b45309">{ws:.3}mm</text>
        <line x1="{tol_x:.1}" y1="30" x2="{tol_x:.1}" y2="120" stroke="#ef4444" stroke-dasharray="4 3" stroke-width="1.5" />
        <text x="{tol_x:.1}" y="132" font-size="10" fill="#dc2626">公差 {tol:.2}mm</text>
      </svg>
    </div>
  </div>

  <h2>二、整机分批量单价（N = 50 / 200 / 1,000 / 5,000）</h2>
  <div class="chart-box">
    <svg viewBox="0 0 420 155" width="100%" height="155">
      <line x1="45" y1="125" x2="385" y2="125" stroke="#cbd5e1" />
      <polyline fill="none" stroke="#2563eb" stroke-width="2.5" points="{tco_pts}" />
      <text x="42" y="144" font-size="11" fill="#475569">N=50 (¥{t0:.2})</text>
      <text x="132" y="144" font-size="11" fill="#475569">N=200 (¥{t1:.2})</text>
      <text x="222" y="144" font-size="11" fill="#475569">N=1k (¥{t2:.2})</text>
      <text x="318" y="144" font-size="11" fill="#475569">N=5k (¥{t3:.2})</text>
    </svg>
  </div>

  <h2>三、顶针排布与顶白应力验证（许用 ≤ {allow_mpa:.2} MPa）</h2>
  <table>
    <thead><tr><th>顶针</th><th>坐标 (mm)</th><th>局部壁厚</th><th>现选径</th><th>接触应力</th><th>推荐径</th><th>状态</th></tr></thead>
    <tbody>{pin_rows}</tbody>
  </table>
</div>
</body>
</html>
"##,
        asm = escape_html(&asm.assembly_name),
        part = escape_html(&part.part_id),
        mat_zh = mat.display_name_zh,
        mat_grade = mat.grade_code,
        backend = dfm.geometry_backend,
        valid = dfm.valid_solid,
        saved_s = pc.cycle_time_saved_s,
        red_pct = pc.cycle_reduction_pct,
        unit_save = pc.unit_cost_savings_cny,
        wc = w_conf.max_warpage_mm,
        ws = w_str.max_warpage_mm,
        selected_w = if pc.sink_layout == "straight" {
            w_str.max_warpage_mm
        } else {
            w_conf.max_warpage_mm
        },
        selected_f = if pc.sink_layout == "straight" {
            w_str.flatness_error_mm
        } else {
            w_conf.flatness_error_mm
        },
        tol = w_conf.tolerance_mm,
        uc_n = uc.undercut_tri_count,
        pockets = uc.pocket_count,
        fd = uc.demold_force_kn,
        w_conf_bar = w_conf_bar,
        w_conf_tx = 100.0 + w_conf_bar,
        c_cyc = pc.conformal.total_cycle_s,
        w_str_bar = w_str_bar,
        w_str_tx = 100.0 + w_str_bar,
        s_cyc = pc.straight.total_cycle_s,
        warp_c_bar = warp_c_bar,
        warp_c_tx = 100.0 + warp_c_bar,
        warp_s_bar = warp_s_bar,
        warp_s_tx = 100.0 + warp_s_bar,
        tol_x = tol_x,
        tco_pts = pts.join(" "),
        t0 = tco_vals[0],
        t1 = tco_vals[1],
        t2 = tco_vals[2],
        t3 = tco_vals[3],
        allow_mpa = uc.allowable_pin_stress_mpa,
        pin_rows = pin_rows
    )
}
