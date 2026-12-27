//! A failed attachment leaves the last verified comparison intact. Keep
//! imported plots and computed estimates outside the editable document.
use super::*;

/// Export the actual plotted vertices for the independent walkthrough
/// verifier. This runs on the loading worker in an isolated capture only.
fn capture_arrival_fields(preview: &Preview) -> Result<(), String> {
    let Some(root) = std::env::var_os("SOLID_CAPTURE_ROOT") else { return Ok(()) };
    let vertices = &preview.tool.xyz_mm;
    if preview.fields.len() != 4 || preview.fields.iter().any(|field| field.values.len() != vertices.len()) {
        return Err("Invalid study plot dimensions".into());
    }
    let mut bytes = Vec::with_capacity(vertices.len() * 28);
    for (i, xyz) in vertices.iter().enumerate() {
        for v in xyz {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        for field in &preview.fields {
            bytes.extend_from_slice(&field.values[i][0].to_le_bytes());
        }
    }
    solid_domain::storage::atomic_write(&PathBuf::from(root).join("tmp/study-arrival.f32"), &bytes)
        .map_err(|e|e.to_string())
}

impl Playback {
    pub(super) fn stage_input(&mut self, path: PathBuf) {
        let Some(study) = self.study.clone() else { return };
        if self.pending.is_some() {
            return;
        }
        self.started = None;
        let mut sources = self.sources.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.note = if crate::cad_loader::is_step_path(&path) {
            "正在核对 STEP 实体、投影浇口并计算四组表面场…"
        } else {
            "正在读取工厂报告及图例…"
        }
        .into();
        std::thread::spawn(move || {
            let result = (|| -> Result<(Sources, bool), String> {
                let step = crate::cad_loader::is_step_path(&path);
                if step {
                    let helper = paths::resolve_occt_cli_bin().ok_or("缺少 OCCT 运行库")?;
                    let tool = study.tooling(&path, &helper, &paths::step_cache_dir())?;
                    let preview = tool.preview(sources.report.as_deref())?;
                    capture_arrival_fields(&preview)?;
                    sources.preview = Some(preview);
                } else {
                    let report = study.read_factory(&path)?;
                    if let Some(p) = &sources.preview {
                        sources.preview = Some(p.tool.preview(Some(&report))?);
                    }
                    sources.report = Some(Arc::new(report));
                }
                Ok((sources, step))
            })();
            let _ = tx.send(result);
            SignalToUI::set_ui_signal();
        });
    }

    pub(super) fn apply_request(&mut self, line: &str) -> Result<(), String> {
        if self.pending.is_some() {
            return Err("正在加载，请稍后再试。".into());
        }
        let request = prompt::parse(line)?;
        let data = self.study.as_ref().ok_or("请先打开档案")?;
        let local = request.local.unwrap_or(self.local);
        if local && self.sources.preview.is_none() {
            return Err("请拖入单实体 M02 工装 STEP 或在下方输入文件路径。".into());
        }
        let i = request.candidate.unwrap_or(self.candidate);
        let total = if local { 100 } else { data.steps(i) };
        let seconds = |k: usize| {
            if local {
                self.sources.preview.as_ref().unwrap().solutions[i]
                    .metrics
                    .arrival_max_s
                    * k as f64
                    / 100.
            } else {
                data.time(i, k).0
            }
        };
        let frame = match request.seek {
            Some(Seek::Frame(k)) if k > total => return Err(format!("该方案只有 {total} 帧，请检查帧号。")),
            Some(Seek::Frame(k)) => k,
            Some(Seek::Seconds(t)) => {
                if !t.is_finite() || t < 0. || t > seconds(total) + 1e-6 {
                    return Err(format!("超出时间范围 · 0 至 {:.4} s", seconds(total)));
                }
                (0..=total)
                    .min_by(|a, b| (seconds(*a) - t).abs().total_cmp(&(seconds(*b) - t).abs()))
                    .unwrap_or(0)
            }
            Some(Seek::Start) => 0,
            Some(Seek::End) => total,
            _ if local != self.local || i != self.candidate => total,
            _ => self.frame,
        };
        self.started = None;
        self.candidate = i;
        self.local = local;
        self.frame = frame;
        if let Some(channel) = request.field {
            self.channel = channel
        }
        self.question = request.question.unwrap_or(Question::Position);
        self.note.clear();
        if request.seek == Some(Seek::Play) {
            self.toggle()
        }
        Ok(())
    }

    pub(super) fn comparison(&self, data: &Study) -> String {
        let i = self.candidate;
        let archived = metric(data.report.candidates[i].peak_clamping_ton, "t");
        if self.sources.preview.is_none() && self.sources.report.is_none() {
            let quoted = metric(data.factory_g0_tonnes, "t");
            let estimated = metric(data.estimate_g1_tonnes, "t");
            return format!("锁模力   /   档案引用，未经独立核实\n原厂报告 G0    {quoted}\n历史预估 G1    {estimated}\nG{i} 档案值    {archived}\n不同方案不可直接计算吻合度。");
        }
        let reference = self.sources.report.as_ref().map_or_else(
            || "尚未导入".into(),
            |f| {
                f.clamping_force_ton
                    .map_or_else(|| "未能识别".into(), |v| format!("{v:.3} t"))
            },
        );
        let current = metric(
            self.sources
                .preview
                .as_ref()
                .map(|p| p.solutions[i].metrics.clamp_t),
            "t",
        );
        format!("锁模力   /   条件及几何有差异\n报告坐标轴上限    {reference}\nG{i} 本机表面估算    {current}\nG{i} 历史档案值    {archived}\n报告未标注方案，无法给出吻合度。")
    }
    pub(super) fn mapping(&self, data: &Study) -> String {
        if let Some(p) = &self.sources.preview {
            let i = self.candidate;
            let extra = if p.review_position(i) {
                "超过半径，位置待复核。"
            } else {
                "投影在名义半径内。"
            };
            let f = &p.tool.registration;
            format!(
                "G{i} 浇口最大偏移 {:.2} mm · {extra}\n仅映射标注 ×{:.5}，STEP 实体保持原尺寸。",
                p.max_offset(i),
                f.ratio
            )
        } else if data.topology.defects() {
            let t = &data.topology;
            format!(
                "档案模型存在 {} 条非流形边、{} 条绕序冲突边及 {} 条开边。仅作回放。",
                t.crowded_edges, t.winding_conflicts, t.open_edges
            )
        } else {
            "拖入工厂 PPTX 或 M02 工装 STEP 对照。".into()
        }
    }
    pub(super) fn reply(&self, data: &Study) -> String {
        if !self.note.is_empty() {
            return self.note.clone();
        }
        let i = self.candidate;
        let c = &data.report.candidates[i];
        match self.question {
            Question::Help => {
                "拖入 PPTX 读工厂报告，拖入 STEP 做本机预演。可问「网格」「浇口」「来源」或输入文件路径。"
                    .into()
            }
            Question::Position => format!(
                "G{i} · {} · {}\n已定位到最近采样时刻 {:.4} s。",
                if self.local {
                    "本机表面估算"
                } else {
                    "历史档案"
                },
                ["到达时间", "温度", "压力"][self.channel],
                self.at(self.frame)
            ),
            Question::Compare => {
                if let Some(p) = &self.sources.preview {
                    let m = &p.solutions[i].metrics;
                    format!("G{i} 预演到达 {:.3} s · 档案末帧 {:.3} s\n估算进胶 {:.2} MPa · 档案记录 {}。两者压力口径不同。",m.arrival_max_s,data.time(i,data.steps(i)).0,m.pressure_mpa,metric(c.raw_openfoam_peak_p_mpa,"MPa"))
                } else {
                    "请拖入 M02 的 STEP 以比较四组估算。报告读数是图表刻度，档案引用值尚未核实。".into()
                }
            }
            Question::Factory => {
                if let Some(f) = &self.sources.report {
                    let label = |v: Option<f64>| v.map_or_else(|| "未识别".to_owned(), |n| format!("{n:.3}"));
                    format!("报告 {} 页 · {} 单元 · 已识别 {}/6 图表\n图例压力 {} MPa · 主流道 {} MPa\n熔体 {} °C · 模具 {} °C · 保压 {} s", f.slide_count,f.element_count,f.chart_readings.len(),label(f.max_cavity_pressure_mpa),label(f.max_sprue_pressure_mpa),
                    f.melt_temp_c,f.mold_temp_c,f.packing_time_s)
                } else {
                    "请拖入工厂 PPTX 或输入完整路径。将检查 PC-345K 牌号、尺寸和图表单位。".into()
                }
            }
            Question::Source => {
                let hash =
                    |x: Option<&str>| x.map_or("未关联".to_string(), |s| s.chars().take(12).collect());
                format!(
                    "模型 {} · 场 {}\n工厂 PPTX {} · STEP {}\n当前会话只读，未修改设计或签核。",
                    hash(Some(&data.report.meshbin_sha256)),
                    hash(Some(&c.mfield_sha256)),
                    hash(self.sources.report.as_ref().map(|f| f.sha256.as_str())),
                    hash(self.sources.preview.as_ref().map(|p| p.tool.hash.as_str()))
                )
            }
            Question::Mesh => {
                if self.local {
                    let tool = &self.sources.preview.as_ref().unwrap().tool;
                    format!("STEP 有效实体 {:.2} cm³ · 网格 {:.2} cm³\n去除 {} 个重合顶点零面积片。\n双向检查 {} 个采样位置。",tool.volume_cm3,tool.surface.volume_mm3/1000.,tool.collapsed,tool.registration.samples)
                } else {
                    let t = &data.topology;
                    format!("档案 {} 面 · {} 个重复三角形\n开边 {} · 非流形边 {} · 绕序冲突 {}\n体积记录 {} 单元。",data.report.meshbin_triangles,t.repeated_triangles,t.open_edges,t.crowded_edges,t.winding_conflicts,c.mesh_cells)
                }
            }
            Question::Gates => {
                if let Some(p) = &self.sources.preview {
                    let dist = p.tool.offsets[i]
                        .iter()
                        .map(|d| format!("{d:.2}"))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    format!(
                        "G{i} 浇口投影偏移（mm）\n{dist}\n假设直径 {} mm，全部同时开启。",
                        p.tool.targets[i][0].diameter_mm
                    )
                } else {
                    format!(
                        "G{i} 共 {} 个名义浇口。可拖入 STEP 检查每个浇口在工装上的实际投影偏移。",
                        c.num_gates
                    )
                }
            }
        }
    }
}
