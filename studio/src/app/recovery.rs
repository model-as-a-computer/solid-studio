//! Read only the imported source. Never install a background result over an
//! open design. Opening the new assembly uses the standard save guard.
use super::*;
use solid_ingest::assembly::recovery::{recover, Report, Transfer, ROBOT};

#[derive(Default)]
pub(super) struct Panel {
    source: String,
    digest: String,
    pending: Option<Receiver<Result<(PathBuf, Report), String>>>,
    package: Option<(PathBuf, Report)>,
    checked: Option<(String, String)>,
    focus: Option<Focus>,
    drawer_open: bool,
    error: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Review {
    Structure,
    Pattern,
    Blocked,
    Completion,
    InLimit,
    Interface,
    Decision,
    Repeats,
    Rejected,
    Hardware,
    Patch,
    Axis,
    Seat,
    Warning,
}

impl Review {
    const ALL: [Self; 14] = [
        Self::Structure,
        Self::Pattern,
        Self::Blocked,
        Self::Patch,
        Self::Hardware,
        Self::Axis,
        Self::Seat,
        Self::Warning,
        Self::InLimit,
        Self::Interface,
        Self::Completion,
        Self::Decision,
        Self::Repeats,
        Self::Rejected,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Structure => "大件候选",
            Self::Pattern => "孔圈台阶",
            Self::Blocked => "大件待查",
            Self::Patch => "修复提案",
            Self::Hardware => "标准件",
            Self::Axis => "轴孔",
            Self::Seat => "贴合",
            Self::Warning => "疑点",
            Self::InLimit => "原面限内",
            Self::Interface => "邻面假设",
            Self::Completion => "重建假设",
            Self::Decision => "多解复核",
            Self::Repeats => "重复组",
            Self::Rejected => "未通过",
        }
    }

    fn count(self, r: &Report) -> usize {
        match self {
            Self::Structure => r.structures.iter().filter(|s| s.candidate.is_some()).count(),
            Self::Pattern => r
                .structures
                .iter()
                .filter(|s| !s.circles.is_empty() || !s.steps.is_empty())
                .count(),
            Self::Blocked => r.structures.iter().filter(|s| s.failure.is_some()).count(),
            Self::Patch => r.parts.iter().map(|p| p.proposals()).sum(),
            Self::Hardware => r.parts.iter().filter(|p| p.hardware.is_some()).count(),
            Self::Axis => r.axial_pairs.len(),
            Self::Seat => r.contacts.iter().filter(|c| c.seat.is_some()).count(),
            Self::Warning => r.misaligned.len(),
            Self::InLimit => r
                .completion
                .transfers
                .iter()
                .filter(|t| Self::InLimit.includes(t))
                .count(),
            Self::Interface => r
                .completion
                .transfers
                .iter()
                .filter(|t| Self::Interface.includes(t))
                .count(),
            Self::Completion => r
                .completion
                .transfers
                .iter()
                .filter(|t| t.reconstruction.is_some())
                .count(),
            Self::Decision => r
                .completion
                .transfers
                .iter()
                .filter(|t| t.decision.is_some())
                .count(),
            Self::Repeats => r
                .completion
                .transfers
                .iter()
                .filter_map(|t| t.decision.as_ref().and_then(|d| d.group))
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            Self::Rejected => r
                .completion
                .transfers
                .iter()
                .filter(|t| t.reconstruction.is_none())
                .count(),
        }
    }

    fn shows_mesh(self) -> bool {
        matches!(
            self,
            Self::Completion | Self::InLimit | Self::Interface | Self::Structure
        )
    }
    // Keep the viewport and list in exactly the same filtered order.
    fn includes(self, t: &Transfer) -> bool {
        let Some(h) = &t.reconstruction else {
            return false;
        };
        let audit = t.decision.as_ref().and_then(|d| d.retile.as_ref());
        match self {
            Self::Completion => true,
            Self::InLimit => audit.is_some() && h.original_delta.is_some(),
            Self::Interface => {
                audit.is_some_and(|a| a.seat.is_some()) && h.original_delta.is_none()
            }
            _ => false,
        }
    }
}

struct Focus {
    category: Review,
    index: usize,
    primary: String,
    other: Option<String>,
    preview_mesh: Option<String>,
    detail: String,
}

impl Focus {
    fn structural_row<'a>(
        &self,
        r: &'a Report,
    ) -> Option<&'a solid_ingest::assembly::recovery::Structure> {
        let row = r
            .structures
            .iter()
            .filter(|x| match self.category {
                Review::Structure => x.candidate.is_some(),
                Review::Blocked => x.failure.is_some(),
                _ => false,
            })
            .nth(self.index)?;
        (row.target == self.primary).then_some(row)
    }

    fn previews(&self, r: &Report) -> bool {
        self.category.shows_mesh()
            || (self.category == Review::Blocked
                && self
                    .structural_row(r)
                    .is_some_and(|row| row.supported.is_some()))
    }

    fn peer(&self, selected: &str) -> Option<&str> {
        let other = self.other.as_deref()?;
        if selected == self.primary {
            Some(other)
        } else if selected == other {
            Some(&self.primary)
        } else {
            None
        }
    }

    fn step(
        report: &Report,
        category: Review,
        previous: Option<&Self>,
        backwards: bool,
    ) -> Option<Self> {
        let mut items = Vec::new();
        match category {
            Review::Structure | Review::Pattern | Review::Blocked => {
                for row in &report.structures {
                    let name = if row.patch_no == 0 {
                        "整分区".into()
                    } else {
                        format!("残片 {}", row.patch_no)
                    };
                    let header = format!("{name} · 跨度 {:.2} mm", row.span_mm);
                    let fits = format!(
                        "圆柱 {} 段 · 孔圈 {} 组 · 台阶 {} 处",
                        row.walls.len(),
                        row.circles.len(),
                        row.steps.len()
                    );
                    if category == Review::Pattern {
                        if row.circles.is_empty() && row.steps.is_empty() {
                            continue;
                        }
                        let mut text = format!("{header}\n{fits}");
                        for c in row.circles.iter().take(2) {
                            text.push_str(&format!(
                                "\n{} × Ø{:.2} · 分布圆 Ø{:.2} mm",
                                c.member_faces.len(),
                                c.bore_mm,
                                c.pitch_diameter_mm
                            ));
                        }
                        if let Some(p) = row.steps.first() {
                            let diameter = |i| {
                                row.walls
                                    .iter()
                                    .find(|w| w.first_face == i)
                                    .map(|w| w.diameter_mm)
                            };
                            if let (Some(a), Some(b)) =
                                (diameter(p.small_face), diameter(p.large_face))
                            {
                                text.push_str(&format!("\n台阶示例 Ø{a:.2} / Ø{b:.2} mm"));
                            }
                        }
                        text.push_str(if row.candidate.is_some() {
                            "\n重构后已复核 · 未应用"
                        } else {
                            "\n原面测量 · 重构未通过"
                        });
                        items.push((&row.target, None, text));
                    } else if category == Review::Structure {
                        let Some(c) = &row.candidate else { continue };
                        let other = c.axial_peers.first().or_else(|| c.touching.first());
                        let prior = if row.previous_proposal {
                            " · 已有提案"
                        } else {
                            ""
                        };
                        let text = format!(
                            "{header}\n拼回 {} 面 · 移动 {} 点{prior}\n{fits}\n偏差上界 {:.5} mm · 未应用\n轴孔 {} 段 · 接触 {} 件\n{}",
                            row.attached_faces, row.audit.moved_vertices, c.deviation?.upper_bound_mm,
                            c.axial_peers.len(), c.touching.len(), c.file
                        );
                        items.push((&row.target, other, text));
                    } else if let Some(reason) = &row.failure {
                        let note = if let Some(c) = &row.supported {
                            format!("\n试补 {} 面 · 仅旁证假设\n{}", row.inferred_faces, c.file)
                        } else if let Some(j) = &row.joined {
                            format!("\n仅拼接原面 · 未放行\n{}", j.file)
                        } else {
                            String::new()
                        };
                        let mut brief = reason.chars().take(90).collect::<String>();
                        if brief.len() < reason.len() {
                            brief.push('…');
                        }
                        let text = format!(
                            "{header}\n拼回 {} 面 · 拼接后开放边 {}\n{fits}{note}\n{}",
                            row.attached_faces, row.audit.open_edges, brief
                        );
                        items.push((&row.target, row.support.first(), text));
                    }
                }
            }
            Review::Repeats => {
                let mut groups = std::collections::BTreeMap::<usize, Vec<_>>::new();
                for t in &report.completion.transfers {
                    if let Some(n) = t.decision.as_ref().and_then(|d| d.group) {
                        groups.entry(n).or_default().push(t);
                    }
                }
                for (n, group) in groups {
                    let first = group[0];
                    let matches = &first.decision.as_ref()?.repeats;
                    let partner = matches.iter().find(|r| {
                        r.id != first.target
                            && group
                                .iter()
                                .any(|t| t.target == r.id && t.patch_no == r.patch_no)
                    });
                    let detail = partner.map_or_else(
                        || "同一成员内重复".into(),
                        |r| {
                            format!(
                                "对照残片 {} · 双向采样最大 {:.4} mm",
                                r.patch_no, r.sampled_peak_mm
                            )
                        },
                    );
                    let count = group.iter().filter(|t| t.reconstruction.is_some()).count();
                    let text=format!("重复组 {n} · {} 个残片 · {} 份重建\n代表残片 {} · {} 面\n{detail}\n仅外形相近，料号与姿态待核对",
                        group.len(),count,first.patch_no,first.input_faces);
                    items.push((&first.target, partner.map(|r| &r.id), text));
                }
            }
            Review::Decision => {
                for t in &report.completion.transfers {
                    let Some(d) = t.decision.as_ref() else {
                        continue;
                    };
                    let (other, evidence) = if let Some(w) = d.blocked.first() {
                        (
                            Some(&w.neighbor),
                            format!("首处穿插 {:.4} mm · 另一侧查看邻件", w.depth_mm),
                        )
                    } else if let Some(w) = d.witnesses.iter().find(|w| w.id != t.target) {
                        (
                            Some(&w.id),
                            format!(
                                "交叉支持 {} 处 · 对照残片 {}",
                                d.witnesses.len(),
                                w.patch_no
                            ),
                        )
                    } else {
                        (
                            Some(&d.initial_donor),
                            format!(
                                "原面支持 {} 个姿态 · 异位重复 {} 处",
                                d.supported_poses, d.repeat_instances
                            ),
                        )
                    };
                    let text = format!(
                        "残片 {} · {}\n近似姿态 {} · 穿插排除 {} · 补面一致 {}\n{}\n{}",
                        t.patch_no,
                        d.outcome,
                        d.tied,
                        d.blocked.len(),
                        d.agreeing_poses,
                        evidence,
                        t.status()
                    );
                    items.push((&t.target, other.filter(|id| **id != t.target), text));
                }
            }
            Review::InLimit | Review::Interface => {
                for t in report
                    .completion
                    .transfers
                    .iter()
                    .filter(|t| category.includes(t))
                {
                    let h = t.reconstruction.as_ref()?;
                    let d = t.decision.as_ref()?;
                    let a = d.retile.as_ref()?;
                    let (other, proof) = if let Some(delta) = &h.original_delta {
                        let peer = d.witnesses.iter().find(|w| w.id != t.target);
                        (
                            peer.map(|w| &w.id),
                            format!("原面双向上界 {:.5} mm · 未应用", delta.upper_bound_mm),
                        )
                    } else {
                        let seat = a.seat.as_ref()?;
                        (
                            Some(&seat.id),
                            format!(
                                "原面未通过 · 仅假设\n含邻面上界 {:.5} mm · 邻面序号 {}",
                                a.measured_upper_mm?, seat.face_zero_based
                            ),
                        )
                    };
                    let contact = if h.touching.is_empty() {
                        String::new()
                    } else {
                        format!("新面接触 {} 件 · 待复核\n", h.touching.len())
                    };
                    let detail = format!(
                        "残片 {} · 异位复核 {} 处\n替换 {} 面 · 新铺 {} 面\n{proof}\n{contact}{}",
                        t.patch_no,
                        d.witnesses.len(),
                        h.replaced_faces,
                        h.added_faces,
                        h.file
                    );
                    items.push((&t.target, other, detail));
                }
            }
            Review::Completion | Review::Rejected => {
                for t in &report.completion.transfers {
                    let text = match &t.reconstruction {
                        Some(h) if category == Review::Completion => format!(
                            "{} · 残片 {} · 原 {} 面，替换 {} 面，新增 {} 面\n原面至参照 P95 {:.3} mm · 轴孔复查 {} 段\n{}\n{}",
                            t.method(),
                            t.patch_no,
                            t.input_faces,
                            h.replaced_faces,
                            h.added_faces,
                            t.p95_mm,
                            h.axial_peers.len(),
                            if h.original_delta.is_some() {
                                "双向限内 · 未应用"
                            } else {
                                "原面双向检查未过 0.05 mm · 未应用"
                            },
                            h.file
                        ),
                        None if category == Review::Rejected => format!(
                            "{} · 残片 {} · 未生成\n原面至参照 P95 {:.3} mm\n{}",
                            t.method(),
                            t.patch_no,
                            t.p95_mm,
                            t.reason
                                .as_deref()
                                .unwrap_or("待复核")
                                .split('（')
                                .next()
                                .unwrap_or("")
                        ),
                        _ => continue,
                    };
                    items.push((&t.target, (t.donor != t.target).then_some(&t.donor), text));
                }
            }
            Review::Hardware => {
                for p in &report.parts {
                    if let Some(h) = &p.hardware {
                        let bore = h
                            .bore_mm
                            .map(|d| format!(" 内径 {d:.2}"))
                            .unwrap_or_default();
                        items.push((
                            &p.id,
                            None,
                            format!(
                                "{}候选 · Ø{:.2} × {:.2}{bore} mm",
                                h.kind.label(),
                                h.outer_mm,
                                h.length_mm
                            ),
                        ));
                    }
                }
            }
            Review::Patch => {
                for p in &report.parts {
                    if let Some(q) = &p.repair_proposal {
                        items.push((
                            &p.id,
                            None,
                            format!(
                                "提案未应用 · 偏差上界约 {:.5} mm\n{}",
                                q.deviation.upper_bound_mm, q.file
                            ),
                        ));
                    }
                    for t in &p.patch_trials {
                        if let Some(q) = &t.proposal {
                            items.push((
                                &p.id,
                                None,
                                format!(
                                    "残片 {} · 未应用 · 偏差上界约 {:.5} mm\n{}",
                                    t.patch_no, q.deviation.upper_bound_mm, q.file
                                ),
                            ));
                        }
                    }
                }
            }
            Review::Seat => {
                for c in &report.contacts {
                    if let Some(s) = &c.seat {
                        items.push((
                            &c.a,
                            Some(&c.b),
                            format!("贴合线索 · 局部投影 {:.3} mm²", s.projected_area_mm2),
                        ));
                    }
                }
            }
            Review::Axis | Review::Warning => {
                let warning = category == Review::Warning;
                for p in if warning {
                    &report.misaligned
                } else {
                    &report.axial_pairs
                } {
                    let f = &p.alignment;
                    let note = if warning {
                        "对位疑点"
                    } else if p.both_closed {
                        "同轴线索 · 双方闭合"
                    } else {
                        "同轴线索 · 含待查分区"
                    };
                    let text = if warning {
                        format!(
                            "偏心 {:.3} mm · 轴角差 {:.2}°",
                            f.end_offset_mm, f.angle_deg
                        )
                    } else {
                        format!(
                            "轴 Ø{:.3} · 孔 Ø{:.3} · 重叠 {:.2} mm",
                            p.shaft_wall.diameter_mm, p.bore_wall.diameter_mm, f.overlap_mm
                        )
                    };
                    items.push((&p.shaft, Some(&p.bore), format!("{note}\n{text}")));
                }
            }
        }
        let count = items.len();
        if count == 0 {
            return None;
        }
        let index = match previous.filter(|p| p.category == category) {
            Some(p) if backwards => p.index.checked_sub(1).unwrap_or(count - 1),
            Some(p) => (p.index + 1) % count,
            None if backwards => count - 1,
            None => 0,
        };
        let (primary, other, text) = items.swap_remove(index);
        Some(Self {
            category,
            index,
            primary: primary.clone(),
            other: other.cloned(),
            preview_mesh: None,
            detail: format!("{}/{count} · {text}", index + 1),
        })
    }
}

impl App {
    pub(super) fn cap_preview(&self) -> Option<(String, Vec<solid_geometry::Triangle>)> {
        let f = self.recovery.focus.as_ref()?;
        let g = self.state.graph.as_ref()?;
        let (dir, r) = self.recovery.package.as_ref()?;
        if !f.previews(r)
            || self.state.subsystem_selecting()
            || f.primary != self.state.selected_part_id
            || dir.join(ROBOT) != std::path::Path::new(&g.source_path)
            || r.recovered_sha256 != g.loaded_source_sha256
            || g.color_mode == ColorCodeMode::StressHeatmap
        {
            return None;
        }
        if f.preview_mesh.as_ref()? != &self.state.active_part()?.meshbin_path {
            return None;
        }
        if matches!(f.category, Review::Structure | Review::Blocked) {
            let row = f.structural_row(r)?;
            let c = if f.category == Review::Structure {
                row.candidate.as_ref()?
            } else {
                row.supported.as_ref()?
            };
            if !(1..=256).contains(&c.changed) || c.preview_world_mm.len() != c.changed {
                return None;
            }
            return Some((row.target.clone(), c.preview_world_mm.clone()));
        }
        let t = r
            .completion
            .transfers
            .iter()
            .filter(|t| f.category.includes(t))
            .nth(f.index)?;
        let h = t.reconstruction.as_ref()?;
        if t.target != f.primary
            || h.preview_world_mm.is_empty()
            || h.preview_world_mm.len() > 256
            || h.preview_world_mm.len() != h.added_faces
        {
            return None;
        }
        Some((t.target.clone(), h.preview_world_mm.clone()))
    }

    fn recovery_current(&self) -> bool {
        self.state.graph.as_ref().is_some_and(|g| {
            g.source_path == self.recovery.source && g.loaded_source_sha256 == self.recovery.digest
        })
    }

    pub(super) fn sync_recovery(&mut self, cx: &mut Cx) {
        let Some(g) = &self.state.graph else { return };
        let show = g.source_format == "urdf" && g.color_mode != ColorCodeMode::StressHeatmap;
        self.ui.view(cx, ids!(urdf_recovery)).set_visible(cx, show);
        if !show {
            return;
        }
        let path = std::path::Path::new(&g.source_path);
        if path.file_name().is_some_and(|f| f == ROBOT)
            && self.recovery.pending.is_none()
            && !self
                .recovery
                .checked
                .as_ref()
                .is_some_and(|(p, d)| p == &g.source_path && d == &g.loaded_source_sha256)
        {
            let checked = Some((g.source_path.clone(), g.loaded_source_sha256.clone()));
            if !self.recovery.package.as_ref().is_some_and(|(dir, r)| {
                dir.join(ROBOT) == path && r.recovered_sha256 == g.loaded_source_sha256
            }) {
                if let Some(report) = Report::read_for(
                    path,
                    &g.loaded_source_sha256,
                    g.parts.iter().map(|p| p.part_id.as_str()),
                ) {
                    self.recovery = Panel {
                        package: Some((path.parent().unwrap().to_owned(), report)),
                        ..Default::default()
                    };
                }
            }
            self.recovery.checked = checked;
        }
        let current = self.recovery_current();
        let viewing = self.recovery.package.as_ref().filter(|(dir, r)| {
            dir.join(ROBOT) == path && r.recovered_sha256 == g.loaded_source_sha256
        });
        let busy = self.recovery.pending.is_some();
        let package = self.recovery.package.as_ref().filter(|_| current);
        let start = self.ui.button(cx, ids!(recovery_start));
        start.set_visible(cx, viewing.is_none());
        start.set_enabled(cx, !busy);
        start.set_text(
            cx,
            if busy {
                "拆分中…"
            } else if package.is_some() {
                "重新拆分"
            } else {
                "拆分整机"
            },
        );
        let single = !self.state.subsystem_selecting();
        let has_copy = package.is_some() || viewing.is_some();
        self.ui
            .button(cx, ids!(recovery_copy))
            .set_visible(cx, has_copy);
        let can_audit = single && viewing.is_some();
        let drawer_toggle = self.ui.button(cx, ids!(recovery_drawer_toggle));
        drawer_toggle.set_visible(cx, can_audit);
        drawer_toggle.set_text(
            cx,
            if self.recovery.drawer_open {
                "收起类别 ▾"
            } else {
                "审计类别 ▸"
            },
        );
        Self::style_layer_toggle(
            cx,
            &self.ui.widget(cx, ids!(recovery_drawer_toggle)),
            self.recovery.drawer_open,
        );
        self.ui
            .view(cx, ids!(recovery_result))
            .set_visible(cx, package.is_some() || can_audit);
        self.ui
            .button(cx, ids!(recovery_open))
            .set_visible(cx, package.is_some());
        self.ui
            .view(cx, ids!(recovery_drawer))
            .set_visible(cx, can_audit && self.recovery.drawer_open);

        let info = if let Some((_, report)) = viewing {
            let unclosed = report.parts.len().saturating_sub(report.closed_candidates);
            let id = &self.state.selected_part_id;
            let focus = self
                .recovery
                .focus
                .as_ref()
                .filter(|f| f.primary == *id || f.other.as_ref() == Some(id));
            let peer = focus.and_then(|f| f.peer(id));
            let active_cat = focus.map(|f| f.category);

            let cat_btn = self.ui.button(cx, ids!(recovery_cat_cycle));
            cat_btn.set_visible(cx, can_audit);
            let active_count = active_cat.map_or(unclosed, |c| c.count(report));
            let active_label = active_cat.map_or("待查分区", Review::label);
            cat_btn.set_text(cx, &format!("{active_label} ({active_count}) ▸"));

            let can_step = active_cat.map_or(unclosed > 0, |c| c.count(report) > 0);
            self.ui
                .button(cx, ids!(recovery_prev))
                .set_visible(cx, can_audit);
            self.ui
                .button(cx, ids!(recovery_prev))
                .set_enabled(cx, can_step);
            self.ui
                .button(cx, ids!(recovery_next))
                .set_visible(cx, can_audit);
            self.ui
                .button(cx, ids!(recovery_next))
                .set_enabled(cx, can_step);
            self.ui
                .button(cx, ids!(recovery_peer))
                .set_visible(cx, can_audit && peer.is_some());
            self.ui
                .button(cx, ids!(recovery_clear))
                .set_visible(cx, can_audit && focus.is_some());

            // Collapsible audit drawer with live counts & active highlight.
            let sync_chip = |cx: &mut Cx, id: &[LiveId], cat: Option<Review>, count: usize| {
                let btn = self.ui.button(cx, id);
                let label = cat.map_or("待查分区", Review::label);
                btn.set_text(cx, &format!("{label} {count}"));
                btn.set_enabled(cx, count > 0);
                Self::style_layer_toggle(cx, &self.ui.widget(cx, id), active_cat == cat && focus.is_some() == cat.is_some());
            };
            let n_struct = Review::Structure.count(report);
            let n_pattern = Review::Pattern.count(report);
            let n_blocked = Review::Blocked.count(report);
            let n_patch = Review::Patch.count(report);
            let show_struct_sec =
                unclosed > 0 || n_struct > 0 || n_pattern > 0 || n_blocked > 0 || n_patch > 0;
            self.ui
                .view(cx, ids!(recovery_structure_bar))
                .set_visible(cx, show_struct_sec);
            sync_chip(cx, ids!(recovery_structure), Some(Review::Structure), n_struct);
            sync_chip(cx, ids!(recovery_pattern), Some(Review::Pattern), n_pattern);
            sync_chip(cx, ids!(recovery_blocked), Some(Review::Blocked), n_blocked);
            sync_chip(cx, ids!(recovery_unclosed), None, unclosed);
            sync_chip(cx, ids!(recovery_patch), Some(Review::Patch), n_patch);
            self.ui
                .button(cx, ids!(recovery_patch))
                .set_visible(cx, n_patch > 0);

            let n_hw = Review::Hardware.count(report);
            let n_axis = Review::Axis.count(report);
            let n_seat = Review::Seat.count(report);
            let n_warn = Review::Warning.count(report);
            self.ui
                .view(cx, ids!(recovery_browse))
                .set_visible(cx, n_hw > 0 || n_axis > 0 || n_seat > 0 || n_warn > 0);
            sync_chip(cx, ids!(recovery_hw), Some(Review::Hardware), n_hw);
            sync_chip(cx, ids!(recovery_axis), Some(Review::Axis), n_axis);
            sync_chip(cx, ids!(recovery_seat), Some(Review::Seat), n_seat);
            sync_chip(cx, ids!(recovery_warn), Some(Review::Warning), n_warn);

            let n_limit = Review::InLimit.count(report);
            let n_iface = Review::Interface.count(report);
            let n_caps = Review::Completion.count(report);
            let n_dec = Review::Decision.count(report);
            let n_rep = Review::Repeats.count(report);
            let n_rej = Review::Rejected.count(report);
            let show_retile = report
                .completion
                .transfers
                .iter()
                .any(|t| t.decision.as_ref().is_some_and(|d| d.retile.is_some()));
            self.ui
                .view(cx, ids!(recovery_retile))
                .set_visible(cx, show_retile);
            self.ui
                .view(cx, ids!(recovery_inference))
                .set_visible(cx, !report.completion.transfers.is_empty());
            sync_chip(cx, ids!(recovery_limit), Some(Review::InLimit), n_limit);
            sync_chip(cx, ids!(recovery_interface), Some(Review::Interface), n_iface);
            sync_chip(cx, ids!(recovery_caps), Some(Review::Completion), n_caps);
            sync_chip(cx, ids!(recovery_decisions), Some(Review::Decision), n_dec);
            sync_chip(cx, ids!(recovery_repeats), Some(Review::Repeats), n_rep);
            sync_chip(cx, ids!(recovery_rejected), Some(Review::Rejected), n_rej);
            self.ui
                .button(cx, ids!(recovery_decisions))
                .set_visible(cx, n_dec > 0);
            self.ui
                .button(cx, ids!(recovery_repeats))
                .set_visible(cx, n_rep > 0);

            let p = report
                .parts
                .iter()
                .find(|p| p.id == self.state.selected_part_id);
            let detail = p
                .map(|p| {
                    let n = report
                        .contacts
                        .iter()
                        .filter(|c| c.a == p.id || c.b == p.id)
                        .count();
                    let origin = report
                        .joints
                        .iter()
                        .find(|j| j.child == p.link)
                        .map(|j| j.name.as_str())
                        .unwrap_or("根连杆");
                    if let Some(f) = focus {
                        let mut detail = format!(
                            "{} · {} · 来源 {}\n关节 {} · 原接触 {n}\n{}",
                            p.id,
                            p.status(),
                            p.source_visual,
                            origin,
                            f.detail
                        );
                        if f.previews(report)
                            && *id == f.primary
                            && f.preview_mesh.as_ref()
                                != self.state.active_part().map(|m| &m.meshbin_path)
                        {
                            detail.push_str("\n网格已变化或无法验证，已隐藏补面。");
                        }
                        if let Some(other) = peer {
                            let label = if f.category == Review::Structure && *id == f.primary {
                                "关联件"
                            } else if f.category == Review::Interface && *id == f.primary {
                                "邻件"
                            } else if f.category.shows_mesh() || f.category == Review::Rejected {
                                if *id == f.primary {
                                    "参照件"
                                } else {
                                    "目标件"
                                }
                            } else {
                                "另一侧"
                            };
                            detail.push_str(&format!("\n{label} · {other}"));
                        }
                        detail
                    } else {
                        let mut extra = String::new();
                        if let Some(h) = &p.hardware {
                            extra.push_str(&format!(
                                "\n{}候选 · Ø{:.2} × {:.2} mm",
                                h.kind.label(),
                                h.outer_mm,
                                h.length_mm
                            ));
                        } else if p.proposals() > 0 {
                            extra.push_str(&format!("\n修复提案 {} 份 · 未应用", p.proposals()));
                        }
                        format!(
                            "{} · {} · 原接触 {n}\n来源 {} · 关节 {}{extra}",
                            p.id, p.status(), p.source_visual, origin
                        )
                    }
                })
                .unwrap_or_else(|| "点「‹ / ›」或展开「审计类别」定位零件。".into());
            format!(
                "几何审计 · {unclosed} 项待查（含内向壳/接触/残面）\n{detail}"
            )
        } else {
            for id in [
                ids!(recovery_cat_cycle),
                ids!(recovery_prev),
                ids!(recovery_next),
                ids!(recovery_peer),
                ids!(recovery_clear),
            ] {
                self.ui.button(cx, id).set_visible(cx, false);
            }
            if busy {
                if current {
                    "正在拆分网格，回读核对位置与关节…".into()
                } else {
                    "其他源文件正在拆分中…".into()
                }
            } else if current && !self.recovery.error.is_empty() {
                paths::diagnostic(&self.recovery.error)
            } else if let Some((_, r)) = package {
                let selected = &self.state.sub_editor.selected;
                let multi = self.state.subsystem_selecting() && !selected.is_empty();
                let mut total = 0usize;
                let mut closed = 0usize;
                let mut small = 0usize;
                let mut proposals = 0;
                let mut hardware = 0;
                let mut members = std::collections::HashSet::new();
                for p in &r.parts {
                    if !multi || selected.contains(&p.source_visual) {
                        total += 1;
                        closed += usize::from(p.closed_candidate);
                        small += usize::from(p.small_detail);
                        proposals += p.proposals();
                        hardware += usize::from(p.hardware.is_some());
                        members.insert(p.id.as_str());
                    }
                }
                let scope = if multi {
                    format!("选区 {} 项", selected.len())
                } else {
                    format!("整机 {} 项", r.input_visuals)
                };
                let axial = r
                    .axial_pairs
                    .iter()
                    .filter(|p| {
                        members.contains(p.shaft.as_str()) || members.contains(p.bore.as_str())
                    })
                    .count();
                let hypotheses = r
                    .completion
                    .transfers
                    .iter()
                    .filter(|t| members.contains(t.target.as_str()) && t.reconstruction.is_some())
                    .count();
                let large = r
                    .structures
                    .iter()
                    .filter(|s| members.contains(s.target.as_str()) && s.candidate.is_some())
                    .count();
                format!(
                    "{scope} · 闭合候选 {} · 待查 {}\n另有 {small} 个微小闭壳（小于 1 mm³）\n修复提案 {proposals} · 标准件候选 {hardware} · 轴孔 {axial} 段\n重建假设 {hypotheses} · 大件候选 {large} · 未应用\n整机 {} 个连杆 · {} 个关节 · 仅供复核",
                    closed.saturating_sub(small), total.saturating_sub(closed), r.links.len(), r.joints.len()
                )
            } else {
                "从原始文件生成独立副本，不含工程内编辑。".into()
            }
        };
        self.ui.label(cx, ids!(recovery_info)).set_text(cx, &info);
    }

    pub(super) fn recovery_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let Some(g) = self
            .state
            .graph
            .as_ref()
            .filter(|g| g.source_format == "urdf")
        else {
            return false;
        };
        if self.ui.button(cx, ids!(recovery_start)).clicked(actions)
            && self.recovery.pending.is_none()
        {
            let (tx, rx) = mpsc::channel();
            let source = PathBuf::from(&g.source_path);
            let expected = g.loaded_source_sha256.clone();
            self.recovery = Panel {
                source: g.source_path.clone(),
                digest: expected.clone(),
                pending: Some(rx),
                ..Default::default()
            };
            std::thread::spawn(move || {
                let result = (|| {
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_err(|e| e.to_string())?
                        .as_nanos();
                    let dir = paths::out_dir()
                        .join("urdf-recovery")
                        .join(stamp.to_string());
                    if solid_ingest::assembly::source_sha256(&source).map_err(|e| e.to_string())?
                        != expected
                    {
                        return Err("源文件已改变，请核对后重新加载。".into());
                    }
                    let r = recover(&source, &dir)?;
                    if r.source_sha256 != expected {
                        return Err("源文件已改变，结果已隔离。".into());
                    }
                    Ok((dir, r))
                })();
                let _ = tx.send(result);
                SignalToUI::set_ui_signal();
            });
            return true;
        }
        let Some((dir, r)) = &self.recovery.package else {
            return false;
        };
        let current = self.recovery_current();
        let viewing = dir.join(ROBOT) == std::path::Path::new(&g.source_path)
            && r.recovered_sha256 == g.loaded_source_sha256;
        if !current && !viewing {
            return false;
        }
        if viewing && !self.state.subsystem_selecting() {
            if self
                .ui
                .button(cx, ids!(recovery_drawer_toggle))
                .clicked(actions)
            {
                self.recovery.drawer_open = !self.recovery.drawer_open;
                return true;
            }
            let mut target = None;
            if self.ui.button(cx, ids!(recovery_clear)).clicked(actions) {
                self.recovery.focus = None;
                return true;
            }
            let step_unclosed = |selected_id: &str, backwards: bool| -> Option<String> {
                let len = r.parts.len();
                if len == 0 {
                    return None;
                }
                let pos = r.parts.iter().position(|p| p.id == selected_id);
                if backwards {
                    let start = pos.unwrap_or(0);
                    r.parts[..start]
                        .iter()
                        .rev()
                        .chain(r.parts[start..].iter().rev())
                        .find(|p| !p.closed_candidate)
                        .map(|p| p.id.clone())
                } else {
                    let start = pos.map_or(0, |i| i + 1);
                    r.parts[start..]
                        .iter()
                        .chain(&r.parts[..start])
                        .find(|p| !p.closed_candidate)
                        .map(|p| p.id.clone())
                }
            };
            if self
                .ui
                .button(cx, ids!(recovery_cat_cycle))
                .clicked(actions)
            {
                let mut cats: Vec<Option<Review>> = Vec::new();
                if r.parts.len() > r.closed_candidates {
                    cats.push(None);
                }
                for cat in Review::ALL {
                    if cat.count(r) > 0 {
                        cats.push(Some(cat));
                    }
                }
                if !cats.is_empty() {
                    let current_cat = self
                        .recovery
                        .focus
                        .as_ref()
                        .filter(|f| {
                            f.primary == self.state.selected_part_id
                                || f.other.as_deref() == Some(self.state.selected_part_id.as_str())
                        })
                        .map(|f| f.category);
                    let next_idx = cats
                        .iter()
                        .position(|c| *c == current_cat)
                        .map_or(0, |i| (i + 1) % cats.len());
                    match cats[next_idx] {
                        Some(cat) => {
                            self.recovery.focus = Focus::step(r, cat, None, false);
                            target = self.recovery.focus.as_ref().map(|f| f.primary.clone());
                        }
                        None => {
                            self.recovery.focus = None;
                            target = step_unclosed(&self.state.selected_part_id, false);
                        }
                    }
                }
            }
            if self.ui.button(cx, ids!(recovery_unclosed)).clicked(actions) {
                self.recovery.focus = None;
                target = step_unclosed(&self.state.selected_part_id, false);
            }
            for (clicked, category) in [
                (
                    self.ui
                        .button(cx, ids!(recovery_structure))
                        .clicked(actions),
                    Review::Structure,
                ),
                (
                    self.ui.button(cx, ids!(recovery_pattern)).clicked(actions),
                    Review::Pattern,
                ),
                (
                    self.ui.button(cx, ids!(recovery_blocked)).clicked(actions),
                    Review::Blocked,
                ),
                (
                    self.ui.button(cx, ids!(recovery_limit)).clicked(actions),
                    Review::InLimit,
                ),
                (
                    self.ui
                        .button(cx, ids!(recovery_interface))
                        .clicked(actions),
                    Review::Interface,
                ),
                (
                    self.ui.button(cx, ids!(recovery_repeats)).clicked(actions),
                    Review::Repeats,
                ),
                (
                    self.ui
                        .button(cx, ids!(recovery_decisions))
                        .clicked(actions),
                    Review::Decision,
                ),
                (
                    self.ui.button(cx, ids!(recovery_caps)).clicked(actions),
                    Review::Completion,
                ),
                (
                    self.ui.button(cx, ids!(recovery_rejected)).clicked(actions),
                    Review::Rejected,
                ),
                (
                    self.ui.button(cx, ids!(recovery_hw)).clicked(actions),
                    Review::Hardware,
                ),
                (
                    self.ui.button(cx, ids!(recovery_patch)).clicked(actions),
                    Review::Patch,
                ),
                (
                    self.ui.button(cx, ids!(recovery_axis)).clicked(actions),
                    Review::Axis,
                ),
                (
                    self.ui.button(cx, ids!(recovery_seat)).clicked(actions),
                    Review::Seat,
                ),
                (
                    self.ui.button(cx, ids!(recovery_warn)).clicked(actions),
                    Review::Warning,
                ),
            ] {
                if clicked {
                    self.recovery.focus =
                        Focus::step(r, category, self.recovery.focus.as_ref(), false);
                    target = self.recovery.focus.as_ref().map(|f| f.primary.clone());
                    break;
                }
            }
            if self.ui.button(cx, ids!(recovery_peer)).clicked(actions) {
                target = self
                    .recovery
                    .focus
                    .as_ref()
                    .and_then(|f| f.peer(&self.state.selected_part_id))
                    .map(str::to_owned);
            }
            let prev_clicked = self.ui.button(cx, ids!(recovery_prev)).clicked(actions);
            let next_clicked = self.ui.button(cx, ids!(recovery_next)).clicked(actions);
            if prev_clicked || next_clicked {
                let backwards = prev_clicked;
                let active_focus = self.recovery.focus.as_ref().filter(|f| {
                    f.primary == self.state.selected_part_id
                        || f.other.as_deref() == Some(self.state.selected_part_id.as_str())
                });
                if let Some(f) = active_focus {
                    let cat = f.category;
                    self.recovery.focus = Focus::step(r, cat, Some(f), backwards);
                    target = self.recovery.focus.as_ref().map(|f| f.primary.clone());
                } else {
                    self.recovery.focus = None;
                    target = step_unclosed(&self.state.selected_part_id, backwards);
                }
            }
            if let Some(id) = target.filter(|id| g.parts.iter().any(|p| p.part_id == *id)) {
                // Mesh cache paths change with geometry edits. Hash once on
                // navigation, never on every frame while orbiting the model.
                if let Some(f) = self
                    .recovery
                    .focus
                    .as_mut()
                    .filter(|f| f.previews(r) && f.primary == id)
                {
                    f.preview_mesh = g.parts.iter().find(|p| p.part_id == id).and_then(|part| {
                        let source = r.parts.iter().find(|p| p.id == id)?;
                        let path = std::path::Path::new(&part.meshbin_path);
                        let mesh = solid_ingest::indexed_mesh::read_mm(path).ok()?;
                        (solid_ingest::indexed_mesh::mesh_digest(&mesh) == source.residual_sha256)
                            .then(|| part.meshbin_path.clone())
                    });
                }
                // Navigation may still be checking the previous target's
                // interfaces. Follow its pending level as well as the visible one.
                self.state.switch_zoom_anchor(&id);
                return true;
            }
        }
        if current && self.ui.button(cx, ids!(recovery_open)).clicked(actions) {
            self.state
                .request_close_or_switch(PendingCloseAction::OpenPath(dir.join(ROBOT)));
            return true;
        }
        if self.ui.button(cx, ids!(recovery_copy)).clicked(actions) {
            let ok = file_menu::copy_text(cx, &dir.to_string_lossy()).is_ok();
            self.state.push_receipt(if ok {
                "已复制复核副本目录".into()
            } else {
                paths::output_location(dir)
            });
            return true;
        }
        false
    }

    pub(super) fn poll_recovery(&mut self) -> bool {
        let Some(rx) = &self.recovery.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("拆分任务中断".into()),
        };
        self.recovery.pending = None;
        if !self.recovery_current() {
            self.recovery = Panel::default();
            return true;
        }
        match result {
            Ok((path, report)) => {
                self.state
                    .push_receipt(format!("URDF 复核副本 · {}", paths::output_location(&path)));
                self.recovery.package = Some((path, report));
            }
            Err(e) => self.recovery.error = e,
        }
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            eprintln!("[studio-ready] recovery");
        }
        true
    }
}
