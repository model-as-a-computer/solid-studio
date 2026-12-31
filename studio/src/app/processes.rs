//! Process-specific setup panels and machine settings.
use super::*;

impl App {
    pub(super) fn sync_adapt_fdm(&self, cx: &mut Cx) {
        if self.state.active_part().is_none(){return;}
        for (variant,button) in [
            (FdmVariant::StrengthPetgCf,ids!(btn_fdm_fa)),
            (FdmVariant::FastDraftPla,ids!(btn_fdm_fb)),
            (FdmVariant::FineDetail,ids!(btn_fdm_fc)),
        ]{
            self.ui.button(cx,button).set_text(cx,&self.state.preset_label(variant));
        }

        let wfa = self.ui.widget(cx, ids!(btn_fdm_fa));
        let wfb = self.ui.widget(cx, ids!(btn_fdm_fb));
        let wfc = self.ui.widget(cx, ids!(btn_fdm_fc));
        Self::style_variant_card(
            cx,
            &wfa,
            self.state.preset_matches(FdmVariant::StrengthPetgCf),
            vec4(0.93, 0.56, 0.22, 1.0),
        );
        Self::style_variant_card(
            cx,
            &wfb,
            self.state.preset_matches(FdmVariant::FastDraftPla),
            vec4(0.30, 0.80, 0.55, 1.0),
        );
        Self::style_variant_card(
            cx,
            &wfc,
            self.state.preset_matches(FdmVariant::FineDetail),
            vec4(0.32, 0.64, 0.98, 1.0),
        );

        let fil_short = match self.state.fdm_filament {
            FdmFilament::PetgCf => "PETG-CF",
            FdmFilament::PlaPlus => "PLA+",
            FdmFilament::Pa12Cf => "PA12-CF",
        };
        let preview = self.state.fdm_preview();
        let reason = preview.explanation();
        self.ui.view(cx, ids!(fdm_problem)).set_visible(cx, reason.is_some());
        self.ui.view(cx, ids!(fdm_path_layers)).set_visible(cx, matches!(preview, FdmPreview::Ready(_)));
        if let Some(reason) = reason {
            let title = if matches!(preview, FdmPreview::Blocked(_)) { "未开始切片 · 需要修复模型" } else { "切片失败" };
            self.ui.label(cx, ids!(lbl_fdm_problem)).set_text(cx, title);
            self.ui.label(cx, ids!(lbl_fdm_reason)).set_text(cx, &reason);
            let alternative = self.state.fdm_alternative();
            let button = self.ui.button(cx, ids!(btn_fdm_alternative));
            button.set_visible(cx, alternative.is_some());
            if let Some(next) = alternative {
                button.set_text(cx, &format!("切换并试切 {} →", truncate_label(self.state.member_caption(next), 22)));
            }
        }
        if let FdmPreview::Ready(sum) = preview {
            let pat_cn = match sum.infill_pattern.as_str() {
                "grid" => "网格",
                "triangles" => "三角",
                _ => "螺旋",
            };
            self.ui
                .label(cx, ids!(lbl_fdm_layers))
                .set_text(cx, &format!("{} 层 · {:.1}g", sum.layer_count, sum.filament_g));
            self.ui.label(cx, ids!(lbl_fdm_params)).set_text(
                cx,
                &format!(
                    "{fil_short} · {:.1}mm 嘴 · {:.2}mm 层 · {:.0}% {pat_cn}",
                    sum.nozzle_mm, sum.layer_height_mm, sum.infill_pct
                ),
            );
        } else if let FdmPreview::Running(seconds) = preview {
            self.ui.label(cx, ids!(lbl_fdm_layers)).set_text(cx, &format!("切片中 · {seconds} 秒"));
            self.ui.label(cx,ids!(lbl_fdm_params)).set_text(cx,&format!("{fil_short} · {}", self.state.fdm_stage_label()));
        } else {
            self.ui
                .label(cx, ids!(lbl_fdm_layers))
                .set_text(cx, match preview {
                    FdmPreview::Blocked(_) => "",
                    FdmPreview::Failed(_) => "切片失败",
                    _ => "未切片",
                });
            self.ui.label(cx, ids!(lbl_fdm_params)).set_text(
                cx,
                &format!(
                    "{fil_short} · {:.1}mm 嘴 · {:.2}mm 层 · {:.0}% 填充",
                    self.state.slice_params.nozzle_mm,
                    self.state.slice_params.layer_height_mm,
                    self.state.slice_params.infill_pct
                ),
            );
        }

        let sp = &self.state.slice_params;
        let wn4 = self.ui.widget(cx, ids!(btn_fdm_noz_04));
        let wn6 = self.ui.widget(cx, ids!(btn_fdm_noz_06));
        let wfp = self.ui.widget(cx, ids!(btn_fdm_fil_petg));
        let wfl = self.ui.widget(cx, ids!(btn_fdm_fil_pla));
        Self::style_layer_toggle(cx, &wn4, sp.nozzle_mm <= 0.50);
        Self::style_layer_toggle(cx, &wn6, sp.nozzle_mm > 0.50);
        Self::style_layer_toggle(cx, &wfp, self.state.fdm_filament == FdmFilament::PetgCf);
        Self::style_layer_toggle(cx, &wfl, self.state.fdm_filament == FdmFilament::PlaPlus);

        let w20 = self.ui.widget(cx, ids!(btn_fdm_infill_20));
        let w30 = self.ui.widget(cx, ids!(btn_fdm_infill_30));
        let wgr = self.ui.widget(cx, ids!(btn_fdm_grid));
        let wsu = self.ui.widget(cx, ids!(btn_fdm_sup));
        let wtr = self.ui.widget(cx, ids!(btn_fdm_tree_sup));
        Self::style_layer_toggle(cx, &w20, sp.infill_pattern == "gyroid" && (sp.infill_pct - 20.0).abs() < 2.0);
        Self::style_layer_toggle(cx, &w30, sp.infill_pattern == "gyroid" && (sp.infill_pct - 30.0).abs() < 2.0);
        Self::style_layer_toggle(cx, &wgr, sp.infill_pattern == "grid");
        Self::style_layer_toggle(cx, &wsu, sp.support_enabled);
        Self::style_layer_toggle(cx, &wtr, sp.support_enabled && sp.tree_support);
        self.ui.button(cx, ids!(btn_fdm_sup)).set_text(
            cx,
            if sp.support_enabled { "支撑 ✓" } else { "支撑 ✕" },
        );
        self.ui.button(cx, ids!(btn_fdm_tree_sup)).set_text(
            cx,
            if sp.support_enabled && sp.tree_support {
                "树状支撑 ✓"
            } else {
                "树状支撑"
            },
        );
        let has_nest = !self.state.last_fdm_nest_summary.is_empty();
        self.ui
            .widget(cx, ids!(lbl_fdm_nest_summary))
            .set_visible(cx, has_nest);
        if has_nest {
            self.ui
                .label(cx, ids!(lbl_fdm_nest_summary))
                .set_text(cx, &self.state.last_fdm_nest_summary);
        }

        let fl = self.state.fdm_layers;
        for (on, id, name) in [
            (fl.show_outer_wall, ids!(btn_flay_outer), "外墙"),
            (fl.show_inner_wall, ids!(btn_flay_inner), "内墙"),
            (fl.show_infill, ids!(btn_flay_infill), "填充"),
            (fl.show_supports, ids!(btn_flay_sup), "支撑"),
            (fl.show_travel, ids!(btn_flay_travel), "空走"),
            (fl.show_ghost, ids!(btn_flay_ghost), "待打轮廓"),
        ] {
            self.ui
                .button(cx, id)
                .set_text(cx, &format!("{name} {}", if on { "✓" } else { "✕" }));
            let w = self.ui.widget(cx, id);
            Self::style_layer_toggle(cx, &w, on);
        }
    }

    pub(super) fn sync_adapt_mold(&self, cx: &mut Cx) {
        let Some(part) = self.state.active_part() else {
            return;
        };
        let m = &self.state.mold;

        let resin = m.active_resin();
        let mat_idx = resin_index_by_id(&m.material_id) + 1;

        // Shared 50-Resin Engineering Polymer Selector
        self.ui
            .label(cx, ids!(lbl_mold_mat_name))
            .set_text(cx, &truncate_label(resin.display_name_zh, 18));
        self.ui
            .label(cx, ids!(lbl_mat_idx))
            .set_text(cx, &format!("{mat_idx}/50"));
        self.ui.label(cx, ids!(lbl_mold_mat_spec)).set_text(
            cx,
            &if solid_domain::resins::thermal_family(resin.id).is_none(){
                "仅供查阅 · 缺少注塑物性，请改选牌号".to_string()
            }else{format!(
                "缩水 {:.2}% · 模温 {:.0}°C · 屈服 {:.0}MPa · ¥{:.1}/kg",
                resin.shrink_flow_pct, resin.mold_temp_c, resin.eject_yield_mpa, resin.cost_cny_per_kg
            )},
        );
        for (mid, id) in [
            ("pc_abs", ids!(btn_mat_pcabs)),
            ("abs_pa757", ids!(btn_mat_abs)),
            ("pa66_gf30", ids!(btn_mat_pa66gf)),
            ("pc_2407", ids!(btn_mat_pc)),
            ("pom_500p", ids!(btn_mat_pom)),
        ] {
            let w = self.ui.widget(cx, id);
            Self::style_layer_toggle(cx, &w, resin.id == mid);
        }

        let has_mold_dfm = !self.state.phase4.mold_dfm_summary.is_empty();
        self.ui
            .widget(cx, ids!(lbl_mold_dfm_summary))
            .set_visible(cx, has_mold_dfm);
        if has_mold_dfm {
            self.ui
                .label(cx, ids!(lbl_mold_dfm_summary))
                .set_text(cx, &self.state.phase4.mold_dfm_summary);
        }

        let is_flow=m.sub_mode==MoldSubMode::Moldflow;
        let is_morph = m.sub_mode == MoldSubMode::DfmMorph;
        let is_cool = m.sub_mode == MoldSubMode::CoolingWarpage;

        self.ui
            .view(cx, ids!(adapt_mold_demold))
            .set_visible(cx, !is_morph && !is_cool && !is_flow);
        self.ui.view(cx,ids!(adapt_mold_fill)).set_visible(cx,is_flow);
        self.ui
            .view(cx, ids!(adapt_mold_morph))
            .set_visible(cx, is_morph);
        self.ui
            .view(cx, ids!(adapt_mold_cooling))
            .set_visible(cx, is_cool);

        if is_flow{
            self.ui.label(cx,ids!(lbl_fill_detail)).set_text(cx,&self.state.fill_detail());
            for (i,id) in [ids!(btn_fill_0),ids!(btn_fill_1),ids!(btn_fill_2),ids!(btn_fill_3)].into_iter().enumerate(){
                self.ui.button(cx,id).set_text(cx,&self.state.fill_option(i));
                let w=self.ui.widget(cx,id);
                Self::style_layer_toggle(cx,&w,self.state.fill_preview().is_some_and(|p|p.layout.selected==i));
            }
            for (field,id) in [(FillField::Arrival,ids!(btn_fill_t)),(FillField::Temperature,ids!(btn_fill_c)),(FillField::Pressure,ids!(btn_fill_p)),
                (FillField::Meetings,ids!(btn_fill_w)),(FillField::VentReview,ids!(btn_fill_v))]{
                let w=self.ui.widget(cx,id);
                Self::style_layer_toggle(cx,&w,self.state.fill_field()==field);
            }
        } else if is_cool {
            let wc = self.ui.widget(cx, ids!(btn_cool_conformal));
            let ws = self.ui.widget(cx, ids!(btn_cool_straight));
            Self::style_active_tab(cx, &wc, m.cooling_type == CoolingChannelKind::Conformal);
            Self::style_active_tab(cx, &ws, m.cooling_type == CoolingChannelKind::StraightDrilled);

            for (mode, id) in [
                (WarpageDisplayMode::Actual1x, ids!(btn_warp_1x)),
                (WarpageDisplayMode::Amplified5x, ids!(btn_warp_5x)),
                (WarpageDisplayMode::Compensated, ids!(btn_warp_comp)),
            ] {
                let w = self.ui.widget(cx, id);
                Self::style_active_tab(cx, &w, m.warpage_scale == mode);
            }

            let report=self.state.cooling_report();
            let muted=vec4(0.77,0.77,0.81,1.0);
            let color=|pass:bool| if pass {vec4(0.42,0.89,0.63,1.0)} else {vec4(0.98,0.61,0.36,1.0)};
            let num=|v:&serde_json::Value,key:&str|v[key].as_f64().unwrap_or_default();
            let mut titles=["未验证".to_string(),"未验证".to_string(),"未验证".to_string()];
            let mut text=[self.state.cooling_status(),"等待热弹性计算".into(),"等待顶出应力计算".into()];
            let mut colors=[muted;3];
            if let Some(r)=report{
                let signs=[r.packing["sink_mark_pass"]==true,r.warp["pass"]==true,r.pins["ejection_pass"]==true];
                colors=signs.map(color);
                titles=[
                    format!("缩痕 {:.3}mm {}",num(r.packing,"max_sink_mark_mm"),if signs[0]{"✓"}else{"⚠"}),
                    format!("{:.3} mm {}",num(r.warp,"max_warpage_mm"),if signs[1]{"✓"}else{"⚠"}),
                    format!("{} {}",r.ejection(),if signs[2]{"✓"}else{"⚠"})];
                let stress=r.pins["ejector_pins"].as_array().into_iter().flatten()
                    .map(|p|num(p,"stress_mpa")).fold(0.0_f64,f64::max);
                text=[
                    format!("随形 {:.1}s / 直钻 {:.1}s · 差 ¥{:.2}/件",num(&r.packing["conformal"],"total_cycle_s"),
                        num(&r.packing["straight"],"total_cycle_s"),num(r.packing,"unit_cost_savings_cny")),
                    format!("限值 {:.2}mm · {} 节点 · {}",num(r.warp,"tolerance_mm"),r.warp["node_count"],
                        if r.warp["calculix_comparison"].is_object(){"CalculiX 已复核"}else{"HEX8 估算"}),
                    format!("{:.1}mm² · {:.2}kN · {:.1}/{:.1} MPa",num(r.pins,"projected_undercut_area_mm2"),
                        num(r.pins,"demold_force_kn"),stress,num(r.pins,"allowable_pin_stress_mpa"))];
            }
            for (i,(badge,line)) in [
                (ids!(lbl_cool_cycle_badge),ids!(lbl_cool_cycle)),
                (ids!(lbl_cool_warp_badge),ids!(lbl_cool_warp)),
                (ids!(lbl_cool_eject_badge),ids!(lbl_cool_eject))].into_iter().enumerate(){
                self.ui.label(cx,badge).set_text(cx,&titles[i]);
                self.ui.label(cx,line).set_text(cx,&text[i]);
                let w=self.ui.widget(cx,badge);
                Self::style_text_color(cx,&w,colors[i]);
            }
            let dia=m.ejector_pin_dia_mm;
            let next=if dia<5.5{6}else if dia<7.5{8}else{4};
            self.ui.button(cx,ids!(btn_cool_fix_pins))
                .set_text(cx,&format!("当前 Ø{dia:.0} mm · 切换 Ø{next} mm 并重算"));

            for (on, id, name) in [
                (m.show_cooling_channels, ids!(btn_cl_pipes), "冷却水路"),
                (m.show_warpage_heatmap, ids!(btn_cl_heat), "翘曲热图"),
                (m.show_warpage_ghost, ids!(btn_cl_ghost), "原廓对比"),
                (m.show_ejector_stress, ids!(btn_cl_pins), "顶针应力"),
                (m.show_cavity_core, ids!(btn_cl_housing), "模仁外壳"),
            ] {
                self.ui
                    .button(cx, id)
                    .set_text(cx, &format!("{name} {}", if on { "✓" } else { "✕" }));
                let w = self.ui.widget(cx, id);
                Self::style_layer_toggle(cx, &w, on);
            }
        } else if !is_morph {
            let (unit_a,tool_a)=self.state.mold_variant_quote(part,MoldVariant::WithSliders);
            let (unit_c,tool_c)=self.state.mold_variant_quote(part,MoldVariant::Lifter);
            self.ui.button(cx, ids!(btn_mold_ma)).set_text(
                cx,
                &format!(
                    "M-A 双滑块方案 · 模{} · ¥{}/件",
                    format_wan(tool_a),
                    format_cny(unit_a)
                ),
            );
            self.ui.button(cx, ids!(btn_mold_mb)).set_text(
                cx,
                "M-B 插穿直通槽 · 复测后核对侧抽芯",
            );
            self.ui.button(cx, ids!(btn_mold_mc)).set_text(
                cx,
                &format!(
                    "M-C 斜顶方案 · 模{} · ¥{}/件",
                    format_wan(tool_c),
                    format_cny(unit_c)
                ),
            );

            let green = vec4(0.30, 0.80, 0.55, 1.0);
            let wa = self.ui.widget(cx, ids!(btn_mold_ma));
            let wb = self.ui.widget(cx, ids!(btn_mold_mb));
            let wc = self.ui.widget(cx, ids!(btn_mold_mc));
            Self::style_variant_card(cx, &wa, m.variant == MoldVariant::WithSliders, vec4(0.70, 0.48, 0.96, 1.0));
            Self::style_variant_card(cx, &wb, m.variant == MoldVariant::PassThrough, green);
            Self::style_variant_card(cx, &wc, m.variant == MoldVariant::Lifter, vec4(0.92, 0.68, 0.25, 1.0));

            self.ui
                .label(cx, ids!(lbl_mold_steel_life))
                .set_text(cx, &format!("{} · 按 {} 套计价",m.steel.life_label(),
                    self.state.batch_qty.div_ceil(m.steel.metal().capacity(m.cavities))));
            for (st, id) in [
                (MoldSteel::Alu7075, ids!(btn_steel_alu)),
                (MoldSteel::P20, ids!(btn_steel_p20)),
                (MoldSteel::Steel718H, ids!(btn_steel_718h)),
            ] {
                let w = self.ui.widget(cx, id);
                Self::style_layer_toggle(cx, &w, m.steel == st);
            }
            let c1 = self.ui.widget(cx, ids!(btn_cav_1));
            let c2 = self.ui.widget(cx, ids!(btn_cav_2));
            Self::style_layer_toggle(cx, &c1, m.cavities == 1);
            Self::style_layer_toggle(cx, &c2, m.cavities >= 2);

            for (on, id, name) in [
                (m.show_cavity_core, ids!(btn_mlay_cav), "上下模仁"),
                (m.show_parting_line, ids!(btn_mlay_parting), "发光分型线"),
                (m.show_sliders, ids!(btn_mlay_sliders), "侧滑块"),
                (m.show_ejectors, ids!(btn_mlay_ejectors), "顶针阵列"),
                (m.show_draft_heatmap, ids!(btn_mlay_draft), "拔模热图"),
            ] {
                self.ui
                    .button(cx, id)
                    .set_text(cx, &format!("{name} {}", if on { "✓" } else { "✕" }));
                let w = self.ui.widget(cx, id);
                Self::style_layer_toggle(cx, &w, on);
            }
        } else {
            let chk = |on: bool| if on { "☑ " } else { "☐ " };
            self.ui.button(cx, ids!(btn_morph_fillet)).set_text(
                cx,
                &format!("{}轮廓圆角 R2.5 mm",chk(m.morph_fillets)),
            );
            self.ui.button(cx, ids!(btn_morph_draft)).set_text(
                cx,
                &format!("{}四壁加拔模斜度 (0° → +1.5°)", chk(m.morph_draft)),
            );
            self.ui.button(cx, ids!(btn_morph_pass)).set_text(
                cx,
                &format!("{}插穿 6×3 mm · 批注点或腔底中心",chk(m.morph_pass_through)),
            );
            self.ui.button(cx, ids!(btn_morph_shell)).set_text(
                cx,
                &format!("{}开口抽壳 · 底壁 2 mm", chk(m.morph_shell_uniform)),
            );
            self.ui.button(cx, ids!(btn_morph_ghost)).set_text(
                cx,
                &format!("{}叠放紫色原设计轮廓 (Ghost)", chk(m.show_orig_ghost)),
            );
            for (on, id, accent) in [
                (m.morph_fillets, ids!(btn_morph_fillet), vec4(0.95, 0.72, 0.25, 1.0)),
                (m.morph_draft, ids!(btn_morph_draft), vec4(0.30, 0.80, 0.55, 1.0)),
                (m.morph_pass_through, ids!(btn_morph_pass), vec4(0.24, 0.82, 0.92, 1.0)),
                (m.morph_shell_uniform, ids!(btn_morph_shell), vec4(0.34, 0.65, 0.98, 1.0)),
            ] {
                let w = self.ui.widget(cx, id);
                Self::style_variant_card(cx, &w, on, accent);
            }
            let gw = self.ui.widget(cx, ids!(btn_morph_ghost));
            Self::style_variant_card(cx, &gw, m.show_orig_ghost, vec4(0.72, 0.46, 0.96, 1.0));

            self.ui.label(cx,ids!(lbl_morph_delta)).set_text(cx,&self.state.adaptation_status());
            self.ui.label(cx,ids!(lbl_morph_tool_diff)).set_text(cx,"不自动扣减侧抽芯费用");
            self.ui.label(cx,ids!(lbl_morph_unit_diff)).set_text(cx,
                &format!("当前体积 {:.2} cm³ · 复测后更新估价",part.metrics.volume_cm3));
        }
    }

    pub(super) fn sync_adapt_cnc(&self, cx: &mut Cx) {
        let Some(part) = self.state.active_part() else {
            return;
        };
        let c = &self.state.cnc;
        let met = c.compute_metrics(part, self.state.batch_qty);

        let applied=self.state.applied_cnc();
        for (id,method,label,base) in [
            (ids!(btn_cnc_ca),CncVariant::FiveAxisOneSetup,"C-A 五轴 · 保留原角",met.cost_5ax),
            (ids!(btn_cnc_cb),CncVariant::ThreeAxisRelaxR3,"C-B 三轴 · 内角 R3",met.cost_3ax_r3),
            (ids!(btn_cnc_cc),CncVariant::ThreeAxisSharp,"C-C 三轴 · 保留原角",met.cost_3ax_sharp),
        ]{
            let tail=if applied==Some(method){
                let rate=part.price_at(crate::model::ProcessKind::Cnc,self.state.batch_qty as f64,false).0;
                if c.survey().filter(|_|c.reach_path==part.meshbin_path && c.variant==method).is_some_and(|v|!v.passed()){
                    format!("受阻 ¥{rate:.2}")
                }else{format!("已核形 ¥{rate:.2}")}
            }else if let Some(preview)=self.state.cnc_preview(method){
                if preview["geometry_screen_passed"]==true{
                    format!("试算 ¥{:.2}",preview["unit_cost_cny"].as_f64().unwrap_or(base))
                }else{"待复核".into()}
            }else{format!("预估 ¥{base:.2}")};
            self.ui.button(cx,id).set_text(cx,&format!("{label} · {tail}"));
        }
        let status=if self.state.engineering_pending("cnc_analyze_toolpath"){
            "正在复核当前网格…".to_string()
        }else if c.sub_mode==CncSubMode::CollisionCheck && self.state.applied_cnc()!=Some(c.variant){
            self.state.cnc_preview(c.variant).and_then(|a|a["rationale"].as_str())
                .unwrap_or("分析未验证 · 请重试").to_string()
        }else if let Some(q)=c.survey().filter(|_|c.reach_path==part.meshbin_path && applied!=Some(c.variant)){
            format!("当前形状 · {}",q.description())
        }else{self.state.adaptation_status()};
        self.ui.label(cx,ids!(lbl_cnc_tool)).set_text(cx,&status);
        let has_cnc_cam = !self.state.phase4.cnc_summary.is_empty();
        self.ui
            .widget(cx, ids!(lbl_cnc_cam_summary))
            .set_visible(cx, has_cnc_cam);
        if has_cnc_cam {
            self.ui
                .label(cx, ids!(lbl_cnc_cam_summary))
                .set_text(cx, &self.state.phase4.cnc_summary);
        }
        let current = c.survey().filter(|q| c.reach_path == part.meshbin_path && !q.features.is_empty());
        self.ui.view(cx,ids!(cnc_local)).set_visible(cx,current.is_some());
        if let Some(q) = current {
            let count = q.features.len();
            let clear = q.features.iter().filter(|f| f.passed()).count();
            let (heading, reach, coverage, action) = match c.feature().zip(c.feature_focus) {
                Some((f, i)) => (
                    format!("{} · {}/{}",f.label(),i+1,count),
                    format!("{} · {} 面 · {} 处受阻",f.result(),f.faces.len(),f.blocked()),
                    if q.method == solid_geometry::dfm::Method::FiveAxis {
                        format!("覆盖 {}/{} 段 · 单次装夹 {} 点",f.covered_segments,f.required_segments,f.setup_sites[0])
                    } else {
                        format!("覆盖 {}/{} 段 · 装夹 1 / 2 各 {} / {} 点", f.covered_segments,
                            f.required_segments,f.setup_sites[0],f.setup_sites[1])
                    },
                    if i+1<count { "下一处 →" } else { "返回总览" },
                ),
                None => (
                    format!("当前形状 · {count} 处特征"),
                    format!("采样净空通过 {clear} · 待处理 {}",count-clear),
                    if q.planar_section { "孔、圆角与内尖角 · 夹具与余料待核" } else { "仅识别内尖角 · 非等截面待复核" }.into(),
                    "定位特征 →",
                ),
            };
            self.ui.label(cx,ids!(lbl_cnc_feature)).set_text(cx,&heading);
            self.ui.label(cx,ids!(lbl_cnc_reach)).set_text(cx,&reach);
            self.ui.label(cx,ids!(lbl_cnc_coverage)).set_text(cx,&coverage);
            self.ui.button(cx,ids!(btn_cnc_feature)).set_text(cx,action);
        }
        let wa = self.ui.widget(cx, ids!(btn_cnc_ca));
        let wb = self.ui.widget(cx, ids!(btn_cnc_cb));
        let wc = self.ui.widget(cx, ids!(btn_cnc_cc));
        Self::style_variant_card(cx, &wa, c.variant == CncVariant::FiveAxisOneSetup, vec4(0.32, 0.64, 0.98, 1.0));
        Self::style_variant_card(cx, &wb, c.variant == CncVariant::ThreeAxisRelaxR3, vec4(0.30, 0.80, 0.55, 1.0));
        Self::style_variant_card(cx, &wc, c.variant == CncVariant::ThreeAxisSharp, vec4(0.92, 0.65, 0.25, 1.0));

        self.ui
            .label(cx, ids!(lbl_cnc_removal))
            .set_text(cx, &format!("去料率 {:.1}%", met.removal_pct));
        self.ui
            .label(cx, ids!(lbl_cnc_a_deg))
            .set_text(cx, &format!("A 轴 {:+.1}°", met.a_tilt_deg));
        self.ui
            .label(cx, ids!(lbl_cnc_c_deg))
            .set_text(cx, &format!("C 轴 {:.1}°", met.c_rot_deg));

        for (on, id, name) in [
            (c.show_trunnion, ids!(btn_clay_trunnion), "A/C 摇篮转台"),
            (c.show_billet_ghost, ids!(btn_clay_billet), "6061 毛坯"),
            (c.show_toolpath, ids!(btn_clay_tp), "进刀采样"),
            (c.show_coolant, ids!(btn_clay_coolant), "冷却切点"),
            (c.show_sharp_corners, ids!(btn_clay_sharp), "尖角告警"),
        ] {
            self.ui
                .button(cx, id)
                .set_text(cx, &format!("{name} {}", if on { "✓" } else { "✕" }));
            let w = self.ui.widget(cx, id);
            Self::style_layer_toggle(cx, &w, on);
        }
    }

    pub(super) fn sync_adapt_sla(&self, cx: &mut Cx) {
        if self.state.active_part().is_none(){return;}
        let s = &self.state.sla;
        let met = s.compute_metrics(self.state.active_sla_stack.as_ref());
        let is_msla = s.printer_arch == SlaPrinterArch::BottomUpMsla;

        let w_msla = self.ui.widget(cx, ids!(btn_sla_arch_msla));
        let w_laser = self.ui.widget(cx, ids!(btn_sla_arch_laser));
        Self::style_active_tab(cx, &w_msla, is_msla);
        Self::style_active_tab(cx, &w_laser, !is_msla);

        let active=self.state.active_sla_stack.as_ref();
        let routes = self.state.process_availability();
        for (btn,variant,label) in [
            (ids!(btn_sla_sa),SlaVariant::Tilt35Hollow,"S-A 35° 倾斜"),
            (ids!(btn_sla_sb),SlaVariant::Tilt45Cosmetic,"S-B 45° 倾斜"),
            (ids!(btn_sla_sc),SlaVariant::Flat0Solid,"S-C 0° 贴底实心"),
        ]{
            let enabled = routes.allows_sla(variant);
            let status = if !enabled && routes.allows(AdaptProcess::Sla) {
                " · 超出成形范围".to_owned()
            } else {
                match active.filter(|_|s.variant==variant) {
                    Some(st)=>format!(" · {:.2} cm³ · 减料 {:.1}%",st.resin_cm3,st.savings_pct),
                    None=>String::new()
                }
            };
            let button = self.ui.button(cx,btn);
            button.set_text(cx,&format!("{label}{status}"));
            button.set_enabled(cx,enabled);
        }

        let wa = self.ui.widget(cx, ids!(btn_sla_sa));
        let wb = self.ui.widget(cx, ids!(btn_sla_sb));
        let wc = self.ui.widget(cx, ids!(btn_sla_sc));
        Self::style_variant_card(cx, &wa, s.variant == SlaVariant::Tilt35Hollow, vec4(0.68, 0.47, 0.95, 1.0));
        Self::style_variant_card(cx, &wb, s.variant == SlaVariant::Tilt45Cosmetic, vec4(0.32, 0.64, 0.98, 1.0));
        Self::style_variant_card(cx, &wc, s.variant == SlaVariant::Flat0Solid, vec4(0.95, 0.40, 0.36, 1.0));

        let (cur_phys, total_phys, islands, suction_active, peak_phys) =
            if let Some(st) = &self.state.active_sla_stack {
                let idx = st.layer_index_for_phase(s.phase_t);
                (
                    st.physical_layer_for_slab(idx),
                    st.physical_total_layers,
                    st.islands.len(),
                    st.suction_cups_active,
                    st.physical_layer_for_slab(st.peak_layer_idx),
                )
            } else {
                (
                    met.current_layer,
                    met.total_layers,
                    s.detected_islands,
                    s.suction_cups_active,
                    (met.total_layers / 2).max(1),
                )
            };
        let active_area = met.active_area_cm2;
        let peak_area = met.peak_area_cm2;
        let peel_n = met.peel_force_n;

        let layer_lbl = if self.state.sla_slicing_in_progress {
            "逐层切片中…".to_string()
        } else if active.is_none(){"未切片".to_string()} else {
            format!("{cur_phys}/{total_phys} 层")
        };
        self.ui
            .label(cx, ids!(lbl_sla_total_layers))
            .set_text(cx, &layer_lbl);
        let hollow_txt = if s.variant != SlaVariant::Flat0Solid && s.show_hollow_cavity {
            if s.show_honeycomb {
                "2mm 外壳 + 蜂窝格栅"
            } else {
                "2mm 中空抽壳"
            }
        } else {
            "全实心切片"
        };
        self.ui.label(cx, ids!(lbl_sla_spec1)).set_text(
            cx,
            &format!(
                "倾角 {:.0}° · {:.2}mm 层厚 · {hollow_txt}",
                met.tilt_deg, met.layer_mm
            ),
        );
        let notice = self.state.preview_notice();
        let description=match (active, &notice) {
            (Some(st), _) => format!("孤岛 {islands} · 支撑 {} · 未通气截面 {suction_active} · 排液口 {}",st.support_tips.len(),st.drain_ports_local.len()),
            (None, Some(n)) => n.reason.clone(),
            (None, None) if !s.slice_error.is_empty()=>s.slice_error.clone(),
            _ => "等待物理切片".into()
        };
        self.ui.label(cx,ids!(lbl_sla_spec2)).set_text(cx,&description);
        let spec2_w = self.ui.widget(cx, ids!(lbl_sla_spec2));
        Self::style_text_color(
            cx,
            &spec2_w,
            if suction_active > 0 || islands>0 || active.is_none() {
                vec4(0.98, 0.50, 0.44, 1.0)
            } else {
                vec4(0.68, 0.88, 0.78, 1.0)
            },
        );
        let spec3 = if let Some(n) = notice { n.envelope }
            else if active.is_none(){"当前截面与峰值待测".into()}else if is_msla {
            format!(
                "当前 {:.2} cm² · 峰值 {:.2} cm² · 估算 {:.1} N",
                active_area, peak_area, peel_n
            )
        } else {
            let cur_mv = s.active_laser_move.max(1);
            let tot_mv = s.total_laser_moves.max(cur_mv);
            format!(
                "当前 {:.2} cm² · 峰值 {:.2} cm² · 激光 {cur_mv}/{tot_mv} 笔",
                active_area, peak_area
            )
        };
        self.ui.label(cx, ids!(lbl_sla_spec3)).set_text(cx, &spec3);
        self.ui.button(cx, ids!(btn_sla_jump_peak)).set_visible(cx, active.is_some());
        self.ui.button(cx, ids!(btn_sla_jump_peak)).set_text(
            cx,
            &if active.is_some(){format!("跳至最大截面 · 第 {peak_phys} 层 · {peak_area:.2} cm²")}else{"最大截面待测".into()},
        );

        self.ui.view(cx, ids!(sla_machine_layers)).set_visible(cx, active.is_some());
        self.ui.label(cx, ids!(sla_layer_heading)).set_text(cx, if active.is_some() { "3D 光固化仿真图层" } else { "抽壳与排液设置" });
        let plat_lbl = if is_msla { "倒挂铝平台" } else { "下沉打孔平台" };
        let vat_lbl = if is_msla { "405nm 树脂槽" } else { "工业深液缸" };
        for (on, id, name) in [
            (s.show_platform, ids!(btn_slay_plat), plat_lbl),
            (s.show_resin_vat, ids!(btn_slay_vat), vat_lbl),
            (s.show_supports, ids!(btn_slay_sup), "支撑接点"),
            (s.show_drain_holes && s.show_hollow_cavity && s.variant!=SlaVariant::Flat0Solid, ids!(btn_slay_drain), "排液孔"),
            (s.show_hollow_cavity, ids!(btn_slay_hollow), "抽壳内腔"),
            (s.show_honeycomb && s.show_hollow_cavity && s.variant!=SlaVariant::Flat0Solid, ids!(btn_slay_honey), "蜂窝格栅"),
        ] {
            self.ui
                .button(cx, id)
                .set_text(cx, &format!("{name} {}", if on { "✓" } else { "✕" }));
            let w = self.ui.widget(cx, id);
            Self::style_layer_toggle(cx, &w, on);
        }
    }
}
