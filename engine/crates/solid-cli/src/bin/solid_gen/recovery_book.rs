//! Human-readable review sheets use only the frozen recovery report.
use solid_deliver::xlsx::{
    write_xlsx_with_widths,
    CellValue::{Number, Text},
    SheetSpec,
};
use solid_ingest::assembly::recovery::Report;
use std::path::Path;

pub(super) fn write(dir: &Path, report: &Report) -> Result<(), String> {
    let headings = |names: &[&str]| names.iter().map(|s| Text((*s).into())).collect::<Vec<_>>();
    let mut summary = vec![headings(&[
        "来源视觉模型",
        "所属连杆",
        "闭合候选 ≥1 mm³",
        "微小闭壳 <1 mm³",
        "待查项",
        "候选及微壳面数",
        "源面数",
        "精密修复提案",
        "判读",
    ])];
    for chunk in report.parts.chunk_by(|a, b| a.visual_no == b.visual_no) {
        let p = &chunk[0];
        let closed = chunk.iter().filter(|p| p.closed_candidate).count();
        let small = chunk.iter().filter(|p| p.small_detail).count();
        summary.push(vec![
            Text(p.source_visual.clone()),
            Text(p.link.clone()),
            Number((closed - small) as f64),
            Number(small as f64),
            Number((chunk.len() - closed) as f64),
            Number(
                chunk
                    .iter()
                    .filter(|p| p.closed_candidate)
                    .map(|p| p.topology.triangle_count)
                    .sum::<usize>() as f64,
            ),
            Number(
                chunk
                    .iter()
                    .map(|p| p.topology.triangle_count)
                    .sum::<usize>() as f64,
            ),
            Number(chunk.iter().map(|p| p.proposals()).sum::<usize>() as f64),
            Text(
                if closed == chunk.len() {
                    "全闭合，仍需核对物料"
                } else {
                    "存在未决几何"
                }
                .into(),
            ),
        ]);
    }
    let mut bodies = vec![headings(&[
        "复核副本成员",
        "来源视觉模型",
        "几何状态",
        "局部 STL（毫米）",
        "体积 mm³",
        "三角面",
        "开放边",
        "非流形边",
        "聚合残片数",
        "回读最大坐标差 mm",
        "修复提案（独立）",
        "双向偏差上界 mm",
        "驳回原因",
        "通过的提案数",
        "标准件外形候选",
        "完整圆柱面",
    ])];
    for p in &report.parts {
        bodies.push(vec![
            Text(p.id.clone()),
            Text(p.source_visual.clone()),
            Text(p.status().into()),
            Text(p.file.clone()),
            p.volume_mm3.map(Number).unwrap_or(Text(String::new())),
            Number(p.topology.triangle_count as f64),
            Number(p.topology.open_edges as f64),
            Number(p.topology.non_manifold_edges as f64),
            Number(p.unresolved_patches as f64),
            Number(p.max_coordinate_error_mm),
            Text(
                p.repair_proposal
                    .as_ref()
                    .map(|q| q.file.clone())
                    .unwrap_or_default(),
            ),
            p.repair_proposal
                .as_ref()
                .map(|q| Number(q.deviation.upper_bound_mm))
                .unwrap_or(Text(String::new())),
            Text(p.repair_rejection.clone().unwrap_or_default()),
            Number(p.proposals() as f64),
            Text(
                p.hardware
                    .as_ref()
                    .map(|h| h.kind.label())
                    .unwrap_or("")
                    .into(),
            ),
            Number(p.walls.len() as f64),
        ]);
    }
    let mut joints = vec![headings(&[
        "关节",
        "父连杆",
        "类型",
        "子连杆",
        "从动源",
        "倍率",
        "偏置 SI",
        "下限 SI",
        "上限 SI",
        "局部轴",
        "父系原点 mm",
        "子连杆刚体组根",
    ])];
    for j in &report.joints {
        let source = j.mimic.as_ref();
        let xyz = [0, 1, 2].map(|i| 1000. * j.parent_from_child_zero_m[i][3]);
        let root = &report
            .links
            .iter()
            .find(|l| l.name == j.child)
            .ok_or("Missing joint child")?
            .rigid_root;
        joints.push(vec![
            Text(j.name.clone()),
            Text(j.parent.clone()),
            Text(j.kind.clone()),
            Text(j.child.clone()),
            Text(source.map(|m| m.joint.clone()).unwrap_or_default()),
            source
                .and_then(|m| m.multiplier)
                .map(Number)
                .unwrap_or(Text(String::new())),
            source
                .and_then(|m| m.offset)
                .map(Number)
                .unwrap_or(Text(String::new())),
            j.limits_si
                .map(|(v, _)| Number(v))
                .unwrap_or(Text(String::new())),
            j.limits_si
                .map(|(_, v)| Number(v))
                .unwrap_or(Text(String::new())),
            Text(if j.kind == "fixed" {
                String::new()
            } else {
                format!("{:?}", j.axis_local)
            }),
            Text(format!("{:.6?}", xyz)),
            Text(root.clone()),
        ]);
    }
    let mut contacts = vec![headings(&[
        "成员 A",
        "成员 B",
        "所属关系",
        "直接关节",
        "A 面序号从 0 起",
        "B 面序号从 0 起",
        "证据范围",
    ])];
    for c in &report.contacts {
        contacts.push(vec![
            Text(c.a.clone()),
            Text(c.b.clone()),
            Text(
                if c.same_link {
                    "同一连杆"
                } else {
                    "跨连杆"
                }
                .into(),
            ),
            Text(c.joint.clone().unwrap_or_default()),
            Number(c.triangles_zero_based.0 as f64),
            Number(c.triangles_zero_based.1 as f64),
            Text("零位接触或相交，需复核".into()),
        ]);
    }
    let mut patches = vec![headings(&[
        "来源成员",
        "原视觉模型",
        "残片序号",
        "首面（从 0 起）",
        "源面数",
        "开放边",
        "判读",
        "建议面数",
        "双向上界 mm",
        "限值 mm",
        "独立 STL",
        "驳回原因",
    ])];
    let mut hardware = vec![headings(&[
        "来源成员",
        "原视觉模型",
        "外形候选",
        "外径或杆径 mm",
        "内径 mm",
        "总长 mm",
        "头径 mm",
        "包络体积占比",
        "零位中心 mm",
        "轴向",
        "判读",
    ])];
    let opt = |x: Option<f64>| x.map(Number).unwrap_or_else(|| Text(String::new()));
    for p in &report.parts {
        let mut trial = |n: usize,
                         start: usize,
                         faces: usize,
                         edges: usize,
                         q: Option<&solid_ingest::assembly::recovery::Proposal>,
                         e: Option<&str>| {
            patches.push(vec![
                Text(p.id.clone()),
                Text(p.source_visual.clone()),
                Number(n as f64),
                Number(start as f64),
                Number(faces as f64),
                Number(edges as f64),
                Text(
                    if q.is_some() {
                        "提案待复核"
                    } else {
                        "已拒绝"
                    }
                    .into(),
                ),
                opt(q.map(|q| q.triangles as f64)),
                opt(q.map(|q| q.deviation.upper_bound_mm)),
                opt(q.map(|q| q.deviation.limit_mm)),
                Text(q.map(|q| q.file.clone()).unwrap_or_default()),
                Text(e.unwrap_or("").into()),
            ]);
        };
        if p.repair_proposal.is_some() || p.repair_rejection.is_some() {
            trial(
                1,
                0,
                p.topology.triangle_count,
                p.topology.open_edges,
                p.repair_proposal.as_ref(),
                p.repair_rejection.as_deref(),
            );
        }
        for t in &p.patch_trials {
            trial(
                t.patch_no,
                t.first_face_zero_based,
                t.input_faces,
                t.open_edges,
                t.proposal.as_ref(),
                t.rejection.as_deref(),
            );
        }
        if let Some(h) = &p.hardware {
            hardware.push(vec![
                Text(p.id.clone()),
                Text(p.source_visual.clone()),
                Text(h.kind.label().into()),
                Number(h.outer_mm),
                opt(h.bore_mm),
                Number(h.length_mm),
                opt(h.head_mm),
                Number(h.envelope_fill),
                Text(format!("{:.5?}", h.center_mm)),
                Text(format!("{:.6?}", h.axis)),
                Text("仅凭几何，规格与料号待核对".into()),
            ]);
        }
    }
    let mut axial = vec![headings(&[
        "外圆成员",
        "孔壁成员",
        "几何证据",
        "直接关节",
        "外径 mm",
        "孔径 mm",
        "孔径减外径 mm",
        "端部最大偏心 mm",
        "重叠长 mm",
        "轴角差 °",
        "外圆首面（从 0 起）",
        "孔壁首面（从 0 起）",
        "外圆轴向",
        "外圆中心 mm",
        "孔壁中心 mm",
        "最大径向残差 mm",
        "测量范围",
    ])];
    let mut warnings = axial.clone();
    for (sheet, rows) in [
        (&mut axial, &report.axial_pairs),
        (&mut warnings, &report.misaligned),
    ] {
        for p in rows {
            let (a, b, f) = (&p.shaft_wall, &p.bore_wall, &p.alignment);
            sheet.push(vec![
                Text(p.shaft.clone()),
                Text(p.bore.clone()),
                Text(
                    if p.both_closed {
                        "双方闭合"
                    } else {
                        "含待查分区"
                    }
                    .into(),
                ),
                Text(p.joint.clone().unwrap_or_else(|| {
                    if p.same_link {
                        "同连杆"
                    } else {
                        "无直接关节"
                    }
                    .into()
                })),
                Number(a.diameter_mm),
                Number(b.diameter_mm),
                Number(f.diameter_gap_mm),
                Number(f.end_offset_mm),
                Number(f.overlap_mm),
                Number(f.angle_deg),
                Number(a.first_face as f64),
                Number(b.first_face as f64),
                Text(format!("{:.6?}", a.axis)),
                Text(format!("{:.5?}", a.center_mm)),
                Text(format!("{:.5?}", b.center_mm)),
                Number(a.max_radial_error_mm.max(b.max_radial_error_mm)),
                Text(
                    if a.trimmed || b.trimmed {
                        "含中段拟合"
                    } else {
                        "两端完整"
                    }
                    .into(),
                ),
            ]);
        }
    }
    let mut seats = vec![headings(&[
        "成员 A",
        "成员 B",
        "直接关节",
        "证据面 A（从 0 起）",
        "证据面 B（从 0 起）",
        "单对投影重叠 mm²",
        "最大面距 mm",
        "A 面法向",
        "判读",
    ])];
    for c in &report.contacts {
        if let Some(s) = &c.seat {
            seats.push(vec![
                Text(c.a.clone()),
                Text(c.b.clone()),
                Text(c.joint.clone().unwrap_or_else(|| {
                    if c.same_link {
                        "同连杆"
                    } else {
                        "无直接关节"
                    }
                    .into()
                })),
                Number(s.faces_zero_based.0 as f64),
                Number(s.faces_zero_based.1 as f64),
                Number(s.projected_area_mm2),
                Number(s.max_plane_distance_mm),
                Text(format!("{:.6?}", s.normal_a)),
                Text("仅一对反向平面见证，待排除穿插".into()),
            ]);
        }
    }
    let mut completion = vec![headings(&[
        "目标成员",
        "残片序号",
        "参照件",
        "定位方式",
        "原面首序号从 0 起",
        "原面数",
        "开放边",
        "原面至参照 P95 mm",
        "最大采样距离 mm",
        "支持的参照面积占比",
        "其他初筛姿态数",
        "判读",
        "新增面数",
        "与参照双向上界 mm",
        "保留轴孔对象",
        "新增面接触或相交",
        "与原面双向上界 mm",
        "未通过原因",
        "独立 STL（局部毫米）",
        "参照轴次序 / 符号 / 零位偏移 mm",
        "被替换的原面数",
    ])];
    let mut transfers = report.completion.transfers.iter().collect::<Vec<_>>();
    transfers.sort_by_key(|t| t.reconstruction.is_none());
    for t in transfers {
        let h = t.reconstruction.as_ref();
        let p = &t.placement;
        completion.push(vec![
            Text(t.target.clone()),
            Number(t.patch_no as f64),
            Text(t.donor.clone()),
            Text(t.method().into()),
            Number(t.first_face_zero_based as f64),
            Number(t.input_faces as f64),
            Number(t.open_edges as f64),
            Number(t.p95_mm),
            Number(t.worst_mm),
            Number(t.supported_fraction),
            Number(t.alternatives as f64),
            Text(t.status().into()),
            opt(h.map(|r| r.added_faces as f64)),
            opt(h.map(|r| r.reference_delta.upper_bound_mm)),
            Text(h.map(|r| r.axial_peers.join(", ")).unwrap_or_default()),
            Text(h.map(|r| r.touching.join(", ")).unwrap_or_default()),
            opt(h
                .and_then(|r| r.original_delta.as_ref())
                .map(|v| v.upper_bound_mm)),
            Text(
                t.reason
                    .as_ref()
                    .or_else(|| h.and_then(|r| r.original_failure.as_ref()))
                    .cloned()
                    .unwrap_or_default(),
            ),
            Text(h.map(|r| r.file.clone()).unwrap_or_default()),
            Text(format!(
                "{:?} / {:?} / {:.6?}",
                p.axes, p.signs, p.offset_mm
            )),
            opt(h.map(|r| r.replaced_faces as f64)),
        ]);
    }
    let mut decisions = vec![headings(&[
        "目标成员",
        "残片号",
        "初始参照",
        "结论",
        "近似姿态",
        "穿插排除",
        "原面支持",
        "补面一致",
        "异位重复",
        "独立覆盖",
        "干涉邻件及首个深度 mm",
        "覆盖来源及整面上界 mm",
        "参照片号",
        "复核状态",
        "说明",
        "重复组",
        "双向采样通过数",
        "异位实测残片与双向采样最大值 mm",
    ])];
    let mut topology = vec![headings(&[
        "所属成员",
        "残片号",
        "重复组",
        "状态",
        "输入面数",
        "开放边数",
        "替换面数",
        "新铺面数",
        "同连杆反向邻件",
        "邻件面序号从 0 起",
        "相对原面双向上界 mm",
        "相对含邻面观测双向上界 mm",
        "异位复核数",
        "异位复核最大上界 mm",
        "体积 mm³",
        "独立 STL（局部毫米）",
        "未通过原因",
        "重构前诊断",
    ])];
    for t in &report.completion.transfers {
        let Some(d) = &t.decision else {
            continue;
        };
        if let Some(a) = &d.retile {
            let r = t.reconstruction.as_ref();
            topology.push(vec![
                Text(t.target.clone()),
                Number(t.patch_no as f64),
                opt(d.group.map(|n| n as f64)),
                Text(t.status().into()),
                Number(t.input_faces as f64),
                Number(t.open_edges as f64),
                opt(r.map(|h| h.replaced_faces as f64)),
                opt(r.map(|h| h.added_faces as f64)),
                Text(a.seat.as_ref().map(|s| s.id.clone()).unwrap_or_default()),
                opt(a.seat.as_ref().map(|s| s.face_zero_based as f64)),
                opt(r.and_then(|h| h.original_delta.map(|p| p.upper_bound_mm))),
                opt(a.measured_upper_mm),
                Number(d.witnesses.len() as f64),
                opt(d.witnesses.iter().map(|w| w.upper_mm).reduce(f64::max)),
                opt(r.map(|h| h.volume_mm3)),
                Text(r.map(|h| h.file.clone()).unwrap_or_default()),
                Text(
                    a.failure
                        .as_ref()
                        .or_else(|| r.and_then(|h| h.original_failure.as_ref()))
                        .cloned()
                        .unwrap_or_default(),
                ),
                Text(a.previous_failure.clone()),
            ]);
        }
        decisions.push(vec![
            Text(t.target.clone()),
            Number(t.patch_no as f64),
            Text(d.initial_donor.clone()),
            Text(d.outcome.clone()),
            Number(d.tied as f64),
            Number(d.blocked.len() as f64),
            Number(d.supported_poses as f64),
            Number(d.agreeing_poses as f64),
            Number(d.repeat_instances as f64),
            Number(d.witnesses.len() as f64),
            Text(
                d.blocked
                    .iter()
                    .map(|b| format!("{} {:.4}", b.neighbor, b.depth_mm))
                    .collect::<Vec<_>>()
                    .join(" / "),
            ),
            Text(
                d.witnesses
                    .iter()
                    .map(|w| format!("{} #{} {:.5}", w.id, w.patch_no, w.upper_mm))
                    .collect::<Vec<_>>()
                    .join(" / "),
            ),
            opt(d.peer_patch.map(|i| i as f64)),
            Text(t.status().into()),
            Text(t.reason.clone().unwrap_or_default()),
            opt(d.group.map(|i| i as f64)),
            Number(d.repeats.len() as f64),
            Text(
                d.repeats
                    .iter()
                    .map(|r| format!("{} #{} {:.5}", r.id, r.patch_no, r.sampled_peak_mm))
                    .collect::<Vec<_>>()
                    .join(" / "),
            ),
        ]);
    }
    let mut structures = vec![headings(&[
        "所属成员",
        "残片号（整件为 0）",
        "跨度 mm",
        "判读",
        "前版已有提案",
        "主片面数",
        "拼回原面数",
        "拼回残片号",
        "拼回前开放边",
        "拼回后开放边",
        "非邻面相交对数",
        "最大顶点移动 mm",
        "原面双向上界 mm",
        "体积 mm³",
        "轴孔配合对象",
        "变化面接触对象",
        "圆柱面段数",
        "最大直径变化 mm",
        "轴端最大位移 mm",
        "独立 STL 或未通过原因",
    ])];
    let mut patterns = vec![headings(&[
        "所属成员",
        "残片号",
        "状态",
        "测量类型",
        "直径 mm",
        "大径 mm",
        "孔数",
        "分布圆直径 mm",
        "轴偏心或孔位残差 mm",
        "台阶端面间距 mm",
        "面序号（从 0 起）",
    ])];
    let mut joins = vec![headings(&[
        "所属成员",
        "残片号",
        "拼接原面 STL",
        "拼回残片号",
        "拼回原面数",
        "拼回前开放边",
        "拼回后开放边",
        "试补面数",
        "邻面或镜像覆盖",
        "独立假设 STL",
        "原面检查或其他未通过原因",
    ])];
    for row in &report.structures {
        let c = row.candidate.as_ref();
        let status = if c.is_some() {
            "限内候选 · 未应用"
        } else if row.supported.is_some() {
            "仅假设 · 未通过原面检查"
        } else {
            "未通过"
        };
        let a = &row.audit;
        if let Some(j) = &row.joined {
            joins.push(vec![
                Text(row.target.clone()),
                Number(row.patch_no as f64),
                Text(j.file.clone()),
                Text(format!("{:?}", row.attached)),
                Number(row.attached_faces as f64),
                Number(row.original_edges as f64),
                Number(a.open_edges as f64),
                Number(row.inferred_faces as f64),
                Text(row.support.join(", ")),
                Text(
                    row.supported
                        .as_ref()
                        .map(|c| c.file.clone())
                        .unwrap_or_default(),
                ),
                Text(row.failure.clone().unwrap_or_default()),
            ]);
        }
        structures.push(vec![
            Text(row.target.clone()),
            Number(row.patch_no as f64),
            Number(row.span_mm),
            Text(status.into()),
            Text(if row.previous_proposal { "有" } else { "无" }.into()),
            Number(row.faces as f64),
            Number(row.attached_faces as f64),
            Text(format!("{:?}", row.attached)),
            Number(row.original_edges as f64),
            Number(a.open_edges as f64),
            Number(a.crossings as f64),
            Number(a.max_shift_mm),
            opt(c.and_then(|x| x.deviation.map(|d| d.upper_bound_mm))),
            opt(c.map(|x| x.volume_mm3)),
            Text(c.map(|x| x.axial_peers.join(", ")).unwrap_or_default()),
            Text(c.map(|x| x.touching.join(", ")).unwrap_or_default()),
            Number(row.walls.len() as f64),
            opt(c.map(|x| x.max_diameter_change_mm)),
            opt(c.map(|x| x.max_endpoint_change_mm)),
            Text(
                c.map(|x| x.file.clone())
                    .or_else(|| row.failure.clone())
                    .unwrap_or_default(),
            ),
        ]);
        for g in &row.circles {
            patterns.push(vec![
                Text(row.target.clone()),
                Number(row.patch_no as f64),
                Text(status.into()),
                Text("等距孔圈".into()),
                Number(g.bore_mm),
                opt(None),
                Number(g.member_faces.len() as f64),
                Number(g.pitch_diameter_mm),
                Number(g.max_error_mm),
                opt(None),
                Text(format!("{:?}", g.member_faces)),
            ]);
        }
        for g in &row.steps {
            let diameter = |face| {
                row.walls
                    .iter()
                    .find(|a| a.first_face == face)
                    .map(|a| a.diameter_mm)
            };
            patterns.push(vec![
                Text(row.target.clone()),
                Number(row.patch_no as f64),
                Text(status.into()),
                Text("同轴台阶线索".into()),
                opt(diameter(g.small_face)),
                opt(diameter(g.large_face)),
                Number(1.),
                opt(None),
                Number(g.offset_mm),
                Number(g.gap_mm),
                Text(format!("{}, {}", g.small_face, g.large_face)),
            ]);
        }
    }
    let overview = vec![
        headings(&["复核范围", "说明"]),
        headings(&[
            "输入",
            "仅使用 URDF 和引用的几何。独立 STEP 对照见可选的 step-review.json。",
        ]),
        headings(&[
            "数量",
            "按几何分区统计。微小闭壳按 1 mm³ 分栏，保留全部几何。请勿用作生产 BOM。",
        ]),
        headings(&[
            "装配",
            "同连杆随动，固定关节归入同一刚体组。接触含穿插，紧固方式、装配顺序待确认。",
        ]),
        headings(&[
            "坐标",
            "STL 在原视觉坐标系中，单位毫米。关节量为弧度或米，矩阵及成员清单见 report.json。",
        ]),
        headings(&[
            "修复",
            "残片按连通边界单独复检。0.05 mm 为双向偏差上限。提案未应用，副本保留原面。",
        ]),
        headings(&[
            "标准件",
            "依据完整闭合几何推断外形。尺寸为网格测量值，不能直接用于采购。",
        ]),
        headings(&[
            "配合",
            "轴孔按圆柱面段计数，孔径差不能替代公差或实际间隙。平面表仅列出局部证据。",
        ]),
        headings(&[
            "缺失几何",
            "仅列出有参照的残片。参照件复核窗口 0.25 mm，原面限值仍为 0.05 mm。假设未应用。",
        ]),
        headings(&[
            "多解复核",
            "重复组内各残片两两双向采样通过。穿插排除、重复组和恢复成功分开统计。零位采样只提供局部线索。",
        ]),
        headings(&[
            "拓扑重构",
            "重铺浅表细节可能损失纹理。原面上界与含邻面上界分别记录。原面上界为空时，不能认定通过精密修复。",
        ]),
        headings(&[
            "结构件",
            "跨度至少 40 mm 且至少 64 面。轴孔、孔圈和台阶来自原始几何，候选须逐项复核。原面上界相对主片与拼回的原始面。未通过项的诊断可能提前停止。",
        ]),
        headings(&[
            "发布状态",
            "仅供复核。材料、公差、有效壁厚和配合均须另行核实。",
        ]),
        headings(&["源摘要", &report.source_sha256]),
        headings(&["副本摘要", &report.recovered_sha256]),
    ];
    let sheets = [
        ("使用说明", overview),
        ("按原模型", summary),
        ("几何明细", bodies),
        ("关节与刚体组", joints),
        ("接触线索", contacts),
        ("局部修复", patches),
        ("标准件候选", hardware),
        ("同轴配合线索", axial),
        ("平面贴合线索", seats),
        ("对位疑点", warnings),
        ("缺失几何重建", completion),
        ("多解复核", decisions),
        ("拓扑重构", topology),
        ("大结构件", structures),
        ("孔系与台阶", patterns),
        ("原面拼接", joins),
    ]
    .into_iter()
    .map(|(name, rows)| SheetSpec {
        name: name.into(),
        rows,
    })
    .collect::<Vec<_>>();
    write_xlsx_with_widths(
        &dir.join("review.xlsx"),
        &sheets,
        &[
            37, 36, 36, 34, 26, 22, 22, 35, 46, 39, 44, 60, 42, 43, 43, 35, 27, 75, 40, 72,
        ],
    )
}
