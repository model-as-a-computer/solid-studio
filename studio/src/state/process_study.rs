//! Compare the selected component without committing a route, modifying an
//! assignment, manufacturing a proof or replacing a purchased part's quote.
use super::*;
use crate::model::eligibility::{ProcessAvailability, Unavailable, ROUTES};
use solid_moldflow::{powder, sla_slicer::raster};

pub(crate) struct ProcessStudy {
    pub heading: String,
    pub rows: [String; 5],
    pub budget: String,
    pub guidance: String,
    pub basis: String,
}

fn short_reason(reason: Option<Unavailable>) -> &'static str {
    match reason {
        Some(Unavailable::Hardware) => "外购中",
        Some(Unavailable::Mesh) => "需修复",
        Some(Unavailable::Missing) => "缺选项",
        Some(Unavailable::Pool) => "池外",
        Some(Unavailable::Pinned) => "已锁定",
        Some(Unavailable::Group) => "组内受限",
        Some(Unavailable::Selection) => "未选择",
        Some(Unavailable::Size) => "超尺寸",
        None => "可试算",
    }
}

fn machine_size(route: AdaptProcess) -> String {
    match route {
        AdaptProcess::Fdm => format!("FDM 成形边长 {:.0} mm", solid_fab::BUILD_EDGE_MM),
        AdaptProcess::Sla => format!(
            "SLA {:.1} × {:.1} × {:.0} mm",
            raster::BED_X,
            raster::BED_Y,
            raster::HEIGHT
        ),
        AdaptProcess::Sls => format!("粉箱可用边长 {:.0} mm", powder::BED - 2. * powder::GAP),
        _ => String::new(),
    }
}

fn size_reason(p: &PartNode, route: AdaptProcess) -> String {
    let span = p.metrics.bbox_size_mm.into_iter().fold(0.0_f32, f32::max);
    if route == AdaptProcess::Sla {
        format!("{}，三种摆放均超限", machine_size(route))
    } else {
        format!("最长边 {span:.1} mm，超过{}", machine_size(route))
    }
}

// Numbered instances often differ only at the end of the name.
fn compact_member(s: &str) -> String {
    let n = s.chars().count();
    if n <= 22 {
        return s.into();
    }
    format!(
        "{}…{}",
        s.chars().take(12).collect::<String>(),
        s.chars().skip(n - 8).collect::<String>()
    )
}

fn money(price: f64) -> String {
    if price >= 1_000_000. {
        format!("¥{:.1}万", price / 10_000.)
    } else {
        format!("¥{price:.2}")
    }
}

impl StudioState {
    pub(crate) fn study_member(&self) -> Option<&PartNode> {
        self.graph.as_ref()?.part_by_id(&self.selected_part_id)
    }

    /// Physical simulation is independent of a purchase, project pool or
    /// another member's pin. A non-solid still supports section inspection.
    pub(super) fn can_simulate_tooling(&self) -> bool {
        self.study_member().is_some_and(|p| {
            p.metrics.printable_solid()
                && p.metrics
                    .bbox_size_mm
                    .iter()
                    .all(|v| v.is_finite() && *v > 0.)
        })
    }

    fn process_workspace_open(&self) -> bool {
        self.top_stage == TopStage::Adapt
            && self.adapt_sub_tab == AdaptSubTab::ProcessSim
            && self.study_member().is_some()
    }

    /// A tooling trial can show its source, costs and (for a valid solid)
    /// its simulation. Parameter edits on a blocked route stay unavailable.
    pub(crate) fn tooling_study_only(&self) -> bool {
        self.process_workspace_open()
            && matches!(self.adapt_process, AdaptProcess::Mold | AdaptProcess::Cnc)
            && !self.process_availability().allows(self.adapt_process)
    }

    pub(crate) fn comparing_processes(&self) -> bool {
        self.process_workspace_open() && (self.compare_processes || self.tooling_study_only())
    }

    pub(crate) fn toggle_process_comparison(&mut self) {
        if self.process_workspace_open() && !self.tooling_study_only() {
            self.compare_processes = !self.compare_processes;
        }
    }

    /// An open shell has no reliable volume. A separate solid stock scenario
    /// uses just its measured spans and the same catalog as an imported box.
    /// It never enters the project, part options, optimizer or release.
    fn stock_scenario(&self, p: &PartNode) -> Option<PartNode> {
        let metrics = solid_domain::pricing::stock_estimate(p.metrics.bbox_size_mm)?;
        let mut stock = PartNode::default();
        stock.metrics.bbox_size_mm = metrics.bbox_size_mm;
        stock.metrics.volume_cm3 = metrics.volume_cm3;
        stock.metrics.surface_area_cm2 = metrics.surface_area_cm2;
        stock.options =
            crate::cad_loader::compute_process_options(&stock.metrics, "", self.batch_qty).1;
        let preset = self.fdm_filament.preset();
        if let Some(q) = stock
            .options
            .iter_mut()
            .find(|o| o.process == ProcessKind::Fdm)
        {
            q.unit_cost_cny = solid_geometry::printing::preliminary_with_grade(
                false,
                stock.metrics.volume_cm3,
                stock.metrics.surface_area_cm2,
                preset.density_g_cm3,
                preset.price_per_kg,
            )
            .0;
        }
        Self::price_powder(&mut stock, self.sls.grade(&p.part_id));
        self.mold
            .price_part(&mut stock, MoldVariant::WithSliders, None);
        Some(stock)
    }

    fn restriction_message(
        &self,
        p: &PartNode,
        route: AdaptProcess,
        reason: Unavailable,
    ) -> String {
        match reason {
            Unavailable::Hardware => {
                "保留外购选择。若要自制，请在导入页的目标面板确认改为自制。".into()
            }
            Unavailable::Mesh => {
                let problem = match p.metrics.boundary_edges {
                    Some(n) if n > 0 => format!("网格有 {n} 条异常边"),
                    _ => "网格未闭合、体积或尺寸无效".into(),
                };
                format!("{problem}。请检查截面，修复开口、重叠面或面向后重新导入。")
            }
            Unavailable::Pool => {
                "当前工艺不在已确认的工艺池。请在导入页勾选并重新确认目标。".into()
            }
            Unavailable::Pinned => format!(
                "工艺已锁定为 {}，请先解除该零件的工艺锁。",
                p.assigned_process.short_tag()
            ),
            Unavailable::Missing => "当前零件缺少此工艺选项。请核对源模型并重新导入。".into(),
            Unavailable::Size => format!(
                "{}。请拆分零件或选择更大成形范围的设备。",
                size_reason(p, route)
            ),
            Unavailable::Selection => "请先选择零件。".into(),
            Unavailable::Group => {
                let issue = self
                    .graph
                    .as_ref()
                    .and_then(|g| {
                        g.parts
                            .iter()
                            .filter(|m| m.unit_id == p.unit_id && m.part_id != p.part_id)
                            .find_map(|m| {
                                self.member_availability(m).reason(route).map(|r| {
                                    let text = if r == Unavailable::Size {
                                        size_reason(m, route)
                                    } else {
                                        r.reason().into()
                                    };
                                    format!("{} · {text}", compact_member(self.member_caption(m)))
                                })
                            })
                    })
                    .unwrap_or_else(|| {
                        if route == AdaptProcess::Sla {
                            "没有共同可用的摆放角度".into()
                        } else {
                            "需核对制造单元成员".into()
                        }
                    });
                format!("组内受限 · {issue}。请改用共同工艺，或解锁后按单件复核。")
            }
        }
    }

    pub(crate) fn study_warning(&self, routes: &ProcessAvailability) -> Option<String> {
        let p = self.study_member()?;
        let route = self.adapt_process;
        if route == AdaptProcess::Sla
            && routes.allows(route)
            && !routes.allows_sla(self.sla.variant)
        {
            return Some("仅预览 · 当前角度超出成形范围，请改选同组可用的摆放方式。".into());
        }
        let reason = routes.reason(route)?;
        Some(format!(
            "仅预览 · {}",
            self.restriction_message(p, route, reason)
        ))
    }

    fn process_guidance(&self, p: &PartNode, route: AdaptProcess) -> String {
        let limit = machine_size(route);
        let mut message = if limit.is_empty() {
            String::new()
        } else {
            format!("{limit}。")
        };
        match route {
            AdaptProcess::Fdm => {
                if let FdmPreview::Failed(error) = self.fdm_preview() {
                    message.push_str(&format!("{error}。"));
                }
            }
            AdaptProcess::Sla => {
                if let Some(s) = self
                    .active_sla_stack
                    .as_ref()
                    .filter(|s| s.part_id == p.part_id && s.suction_cups_active > 0)
                {
                    message.push_str(&format!("仍有 {} 个未通气截面。", s.suction_cups_active));
                }
            }
            AdaptProcess::Sls => {
                if let Some(s) = self.sls.preview.as_ref().filter(|s| !s.ok) {
                    message.push_str(&format!("{}。", s.summary));
                }
            }
            AdaptProcess::Cnc => {
                if let Some(s) = self
                    .cnc
                    .survey()
                    .filter(|_| self.cnc.reach_path == p.meshbin_path)
                {
                    message.push_str(&format!("{}。", s.description()));
                }
            }
            AdaptProcess::Mold => {
                if solid_domain::resins::thermal_family(&self.mold.material_id).is_none() {
                    message.push_str("当前材料缺注塑物性，先换用数据完整的牌号。");
                }
            }
        }
        let kind: solid_domain::ProcessKind = route.to_process_kind().into();
        message.push_str(kind.study_guidance());
        message
    }

    pub(crate) fn process_study(&self, routes: &ProcessAvailability) -> Option<ProcessStudy> {
        let p = self.study_member()?;
        let qty = self.batch_qty.max(1);
        let proxy = !self.can_simulate_tooling();
        let stock = if proxy { self.stock_scenario(p) } else { None };
        let subject = if proxy { stock.as_ref() } else { Some(p) };
        let combined = !proxy
            && self
                .active_unit_for_selected_part()
                .is_some_and(|u| u.locked_indivisible && u.part_ids.len() > 1);
        let price = |k: ProcessKind| -> Option<(f64, f64)> {
            let candidate = subject?;
            candidate.quote_for(k)?;
            let (cost, tool) = candidate.planning_price(k, qty as f64, combined);
            (cost.is_finite() && cost > 0. && tool.is_finite() && tool >= 0.)
                .then_some((cost, tool))
        };
        let focus = self.adapt_process.to_process_kind();
        let rows = ROUTES.map(|route| {
            let k = route.to_process_kind();
            let amount = price(k)
                .map(|v| money(v.0))
                .unwrap_or_else(|| "待估".into());
            let mark = if k == p.assigned_process {
                " · 已选"
            } else {
                ""
            };
            let active = if route == self.adapt_process {
                "▸ "
            } else {
                ""
            };
            format!(
                "{active}{}   {amount}   · {}{mark}",
                k.short_tag(),
                short_reason(routes.reason(route))
            )
        });
        let heading = if proxy && subject.is_some() {
            format!("同尺寸实心方坯 · {qty} 件 · 元/件")
        } else {
            format!("本件预估 · {qty} 件 · 元/件")
        };
        let mut budget = if let Some((unit, tool)) = price(focus) {
            let mut s = format!("{} · 整批 {}", focus.short_tag(), money(unit * qty as f64));
            if tool > 0. {
                s.push_str(&format!(" · 已含模费 {}", money(tool)));
            }
            if !proxy && p.assigned_process != focus {
                if let Some((base, _)) = price(p.assigned_process) {
                    s.push_str(&format!(
                        "\n相对已选 {}  {:+.2} 元/件",
                        p.assigned_process.short_tag(),
                        unit - base
                    ));
                }
            }
            s
        } else {
            "缺少可用的尺寸或成本数据，暂不估价。".into()
        };
        let basis = if proxy {
            if let Some(s) = stock.as_ref() {
                budget.insert_str(0, "方坯参考 · ");
                format!("原网格无可靠实体体积。仅用包围盒构造 {:.2} cm³ 的实心方坯比较预算，实际零件需修复后重新核价。",s.metrics.volume_cm3)
            } else {
                "请补全实体厚度和有效尺寸后再试算。".into()
            }
        } else if combined {
            "只计本件。按锁定组共模估算，注塑单价已摊入本件分担的模费。整组须同时复核，未计改造或换机费用。".into()
        } else {
            "按当前批量和零件成本表估算，注塑单价已摊入开模费。超限方案沿用现有费率，未计改造或换机费用。实际用量以复核为准。".into()
        };
        Some(ProcessStudy {
            heading,
            rows,
            budget,
            basis,
            guidance: self.process_guidance(p, self.adapt_process),
        })
    }
}
