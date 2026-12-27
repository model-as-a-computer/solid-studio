//! Resolve Studio's launch options before issuing edits or starting a job.
//! File imports can finish asynchronously, so keep the parsed request until
//! the chosen source and its individual members are available.
use super::*;

#[derive(Clone, Copy)]
enum Mode {
    Mold(MoldSubMode),
    Cnc(CncVariant),
    Vat(SlaPrinterArch),
    Hollow,
}

#[derive(Default)]
pub(super) struct Intent {
    source: Option<PathBuf>,
    pub(super) scale: Option<f64>,
    pub(super) batch: Option<u32>,
    stage: Option<TopStage>,
    hub: bool,
    route: Option<AdaptProcess>,
    mode: Option<Mode>,
    tab: Option<AdaptSubTab>,
    sheet: Option<ShipViewMode>,
    scope: Option<AdaptScopeMode>,
    pin: Option<String>,
    part: Option<String>,
    material: Option<String>,
    cooling: Option<CoolingChannelKind>,
    peel: Option<f32>,
    color: Option<ColorCodeMode>,
    view: Option<PeelViewMode>,
    load: Option<f32>,
    beat: Option<f32>,
    layer: Option<f32>,
    fix_fit: bool,
    commit: bool,
    export: bool,
    optimize: bool,
    print: bool,
    remote: bool,
}

fn setting(value: &str, lower: f32, upper: f32) -> Option<f32> {
    value
        .parse::<f32>()
        .ok()
        .filter(|v| (lower..=upper).contains(v))
}

impl Intent {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut plan = Self::default();
        let mut flags = std::collections::HashSet::new();
        let mut input = args.iter().skip(1).map(String::as_str);
        while let Some(option) = input.next() {
            // Remote and the host runner have switches of their own.
            match option {
                "--remote" => {
                    plan.remote = true;
                    continue;
                }
                "--fix-fit" => {
                    plan.fix_fit = true;
                    continue;
                }
                "--commit-all" => {
                    plan.commit = true;
                    continue;
                }
                "--export-units" => {
                    plan.export = true;
                    continue;
                }
                "--optimize" => {
                    plan.optimize = true;
                    continue;
                }
                "--dispatch-print" => {
                    plan.print = true;
                    continue;
                }
                "--load" | "--stl-unit" | "--batch" | "--stage" | "--process" | "--submode"
                | "--subtab" | "--shipview" | "--scope" | "--pin" | "--part" | "--material"
                | "--cooling" | "--peel" | "--color" | "--view" | "--load-kg" | "--sla-beat"
                | "--sla-layer" => {}
                "--virtual-clock" | "--devtools" | "--stdin-loop" | "--hot" | "--window"
                | "--seed" => continue,
                _ if option.starts_with("--remote-title-tag=")
                    || option.starts_with("--window=")
                    || option.starts_with("--seed=") =>
                {
                    continue
                }
                #[cfg(test)]
                _ if option.starts_with("--test-threads")
                    || matches!(option, "--exact" | "--nocapture" | "--quiet") =>
                {
                    continue
                }
                _ if option.starts_with("--") => return Err(format!("未知启动选项 {option}")),
                _ => continue,
            }
            if !flags.insert(option) {
                return Err(format!("{option} 重复，请只指定一次"));
            }
            let raw = input
                .next()
                .filter(|v| !v.starts_with("--") && !v.trim().is_empty())
                .ok_or_else(|| format!("{option} 缺少参数"))?;
            let lower = raw.trim().to_ascii_lowercase();
            let value = lower.as_str();
            let invalid = || format!("{option} 参数无效 · {raw}");
            match option {
                "--load" => plan.source = Some(normalize_user_path(raw)),
                "--stl-unit" => {
                    plan.scale = Some(match value {
                        "mm" => 1.,
                        "cm" => 10.,
                        "in" | "inch" => 25.4,
                        "m" => 1000.,
                        _ => return Err("--stl-unit 需要 mm、cm、inch 或 m".into()),
                    })
                }
                "--batch" => {
                    plan.batch = Some(
                        value
                            .parse()
                            .ok()
                            .filter(|v| (1..=50_000).contains(v))
                            .ok_or_else(|| format!("{option} 需要 1–50000 的整数 · {raw}"))?,
                    )
                }
                "--stage" => {
                    plan.stage = match value {
                        "hub" => {
                            plan.hub = true;
                            None
                        }
                        "import" | "assembly" | "brief" => Some(TopStage::Import),
                        "allocate" => Some(TopStage::Allocate),
                        "adapt" | "explore" | "tune" | "node_beads" | "beads" => {
                            Some(TopStage::Adapt)
                        }
                        "ship" | "deliver" => Some(TopStage::Ship),
                        _ => return Err(invalid()),
                    }
                }
                "--process" => {
                    plan.route = Some(match value {
                        "fdm" => AdaptProcess::Fdm,
                        "mold" => AdaptProcess::Mold,
                        "cnc" => AdaptProcess::Cnc,
                        "sla" => AdaptProcess::Sla,
                        "sls" | "mjf" | "sls_mjf" => AdaptProcess::Sls,
                        _ => return Err(invalid()),
                    })
                }
                "--submode" => {
                    plan.mode = Some(match value {
                        "morph" | "dfm_morph" => Mode::Mold(MoldSubMode::DfmMorph),
                        "demold" => Mode::Mold(MoldSubMode::Demold),
                        "moldflow" => Mode::Mold(MoldSubMode::Moldflow),
                        "cooling" | "warpage" | "cooling_warpage" => {
                            Mode::Mold(MoldSubMode::CoolingWarpage)
                        }
                        "5axis" => Mode::Cnc(CncVariant::FiveAxisOneSetup),
                        "3axis" => Mode::Cnc(CncVariant::ThreeAxisSharp),
                        "hollow" => Mode::Hollow,
                        "msla" | "bottom_up" => Mode::Vat(SlaPrinterArch::BottomUpMsla),
                        "laser" | "top_down" => Mode::Vat(SlaPrinterArch::TopDownLaser),
                        _ => return Err(invalid()),
                    })
                }
                "--subtab" => {
                    plan.tab = Some(match value {
                        "wall" | "wallsizing" | "fea" => AdaptSubTab::WallSizing,
                        "datum" | "tolerance" | "pins" => AdaptSubTab::DatumLock,
                        "fit" | "mc" | "montecarlo" => AdaptSubTab::PhysicalFit,
                        "process" | "sim" | "process_sim" => AdaptSubTab::ProcessSim,
                        _ => return Err(invalid()),
                    })
                }
                "--shipview" => {
                    plan.sheet = Some(match value {
                        "guide" | "a4" => ShipViewMode::AssemblyGuide,
                        "bom" | "rfq" => ShipViewMode::BomRfq,
                        "dual" | "dual3d2d" => ShipViewMode::Dual3D2D,
                        _ => return Err(invalid()),
                    })
                }
                "--scope" => {
                    plan.scope = Some(match value {
                        "unit" | "group" | "indivisible" => AdaptScopeMode::IndivisibleUnit,
                        "part" | "single" => AdaptScopeMode::SinglePart,
                        _ => return Err(invalid()),
                    })
                }
                "--pin" => plan.pin = Some(raw.to_owned()),
                "--part" => plan.part = Some(raw.trim().to_owned()),
                "--material" => {
                    let index = solid_ingest::resins::try_resin_index(raw).ok_or_else(invalid)?;
                    plan.material = Some(resin_catalog_50()[index].id.to_owned());
                }
                "--cooling" => {
                    plan.cooling = Some(match value {
                        "straight" | "drilled" => CoolingChannelKind::StraightDrilled,
                        "conformal" => CoolingChannelKind::Conformal,
                        _ => return Err(invalid()),
                    })
                }
                "--peel" => {
                    let v = setting(value, 0., 100.).ok_or_else(invalid)?;
                    plan.peel = Some(if v > 1. { v / 100. } else { v });
                }
                "--color" => {
                    plan.color = Some(match value {
                        "process" => ColorCodeMode::Process,
                        "progress" => ColorCodeMode::Progress,
                        "material" => ColorCodeMode::Material,
                        "cost" | "heat" => ColorCodeMode::CostHeatmap,
                        "stress" | "fea" => ColorCodeMode::StressHeatmap,
                        _ => return Err(invalid()),
                    })
                }
                "--view" => {
                    plan.view = Some(match value {
                        "full" => PeelViewMode::Full,
                        "interior" => PeelViewMode::Interior,
                        "section" => PeelViewMode::Section,
                        "peel" | "explode" => PeelViewMode::Peel,
                        _ => return Err(invalid()),
                    })
                }
                "--load-kg" => plan.load = Some(setting(value, 0.01, 20.).ok_or_else(invalid)?),
                "--sla-beat" => plan.beat = Some(setting(value, 0., 1.).ok_or_else(invalid)?),
                "--sla-layer" => plan.layer = Some(setting(value, 0., 1.).ok_or_else(invalid)?),
                _ => unreachable!(),
            }
        }
        if plan.scale.is_some()
            && !plan.source.as_ref().is_some_and(|p| {
                is_stl_path(p)
                    || p.is_dir()
                        && !p.join("project.json").is_file()
                        && !p
                            .extension()
                            .is_some_and(|s| s.eq_ignore_ascii_case("solidproj"))
            })
        {
            return Err("--stl-unit 仅适用于 STL 模型".into());
        }
        if let Some(mode) = plan.mode {
            let route = match mode {
                Mode::Cnc(_) => AdaptProcess::Cnc,
                Mode::Mold(_) => AdaptProcess::Mold,
                Mode::Vat(_) | Mode::Hollow => AdaptProcess::Sla,
            };
            if plan.route.is_some_and(|r| r != route) {
                return Err("--submode 与 --process 不匹配".into());
            }
            plan.route = Some(route);
        }
        if plan.layer.is_some() || plan.beat.is_some() {
            if plan.route.is_some_and(|r| r != AdaptProcess::Sla) {
                return Err("--sla-layer 和 --sla-beat 需要 SLA 工艺".into());
            }
            plan.route = Some(AdaptProcess::Sla);
        }
        Ok(plan)
    }
}

impl Intent {
    pub(super) fn resolve(&mut self, graph: &AssemblyGraph) -> Result<(), String> {
        let Some(hint) = self.part.as_deref() else {
            return Ok(());
        };
        let ambiguous = || format!("--part {hint} 匹配多个零件，请指定完整 ID");
        let unique = |mut ids: Vec<&str>| -> Result<Option<String>, String> {
            if ids.len() > 1 {
                return Err(ambiguous());
            }
            Ok(ids.pop().map(str::to_owned))
        };
        let matching = |predicate: &dyn Fn(&str, &str) -> bool| {
            unique(
                graph
                    .parts
                    .iter()
                    .filter(|p| predicate(&p.part_id, &p.display_name))
                    .map(|p| p.part_id.as_str())
                    .collect(),
            )
        };
        let low = hint.to_ascii_lowercase();
        // Preserve intentional aliases but never give a partial ID priority
        // over the exact identity of another component.
        let mut id = matching(&|pid, _| pid == hint)?;
        if id.is_none() {
            id = matching(&|pid, _| pid.eq_ignore_ascii_case(hint))?;
        }
        if id.is_none() {
            id = matching(&|_, name| name.eq_ignore_ascii_case(hint))?;
        }
        if id.is_none() && matches!(low.as_str(), "tiny" | "smallest" | "washer") {
            id = StudioState::small_part_target(graph).map(|p| p.part_id.clone());
        }
        if id.is_none() {
            id = matching(&|pid, name| {
                pid.to_ascii_lowercase().contains(&low) || name.to_ascii_lowercase().contains(&low)
            })?;
        }
        self.part = Some(id.ok_or_else(|| format!("--part {hint} 找不到匹配零件"))?);
        Ok(())
    }
}

/// OCCT can repeat diagnostics and add terminal color escapes to stderr.
/// Keep the source and the first useful cause on one readable line.
fn import_message(error: &str) -> String {
    let mut plain = String::new();
    let mut chars = error.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for code in chars.by_ref() {
                if ('@'..='~').contains(&code) {
                    break;
                }
            }
        } else if c.is_whitespace() {
            plain.push(' ');
        } else if !c.is_control() {
            plain.push(c);
        }
    }
    if plain.contains("Invalid STL:") {
        return "STL 数据不完整或格式无效，请检查所有实体和三角面后重新导出".into();
    }
    if plain.starts_with("OCCT tessellate") {
        let line = plain
            .split_once("Line ")
            .and_then(|(_, detail)| detail.split_once(':'))
            .and_then(|(n, _)| n.parse::<u32>().ok())
            .map(|n| format!("第 {n} 行 · "))
            .unwrap_or_default();
        if plain.contains("unexpected end of file") {
            return format!("{line}文件意外结束，请检查 STEP 文件是否完整");
        }
        if plain.contains("Incorrect syntax") || plain.contains("Undefined Parsing") {
            return format!("{line}STEP 文件格式有误，请检查并重新导出");
        }
    }
    let text = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > 180 {
        format!("{}…", text.chars().take(179).collect::<String>())
    } else {
        text
    }
}

pub(super) fn input_error(path: &Path, error: &str) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let error = import_message(&crate::paths::diagnostic(error));
    if name.is_empty() || error.contains(name.as_ref()) {
        error
    } else {
        format!("{error} · {name}")
    }
}

impl StudioState {
    pub(super) fn apply_cli_args(&mut self) {
        self.load_cli(&std::env::args().collect::<Vec<_>>());
    }

    pub(super) fn cancel_launch(&mut self, reason: String) {
        self.deferred_cli = None;
        self.hub_status = format!("{reason} · 启动命令已取消");
        self.hub_status_is_err = true;
        self.push_receipt(self.hub_status.clone());
    }

    pub(super) fn load_cli(&mut self, args: &[String]) {
        let mut intent = match Intent::parse(args) {
            Ok(plan) => plan,
            Err(e) => return self.cancel_launch(e),
        };
        if let Some(path) = intent.source.take() {
            if path
                .file_name()
                .is_some_and(|n| n == solid_moldflow::openfoam::recording::FILE_NAME)
            {
                return;
            }
            if !path.exists() {
                return self.cancel_launch(format!("找不到模型 · {}", crate::paths::output_location(&path)));
            }
            let remote = intent.remote;
            self.deferred_cli = Some(intent);
            if let Err(e) = self.load_cad_path(&path) {
                return self.cancel_launch(input_error(&path, &e));
            }
            if self.stl_confirmation.is_some() || self.step_loading_in_progress {
                if remote {
                    self.wait_for_pending_step_job();
                }
                return;
            }
            if let Some(cli) = self.deferred_cli.take() {
                self.apply_loaded_cli(&cli);
            }
        } else {
            if let Some(graph) = &self.graph {
                if let Err(e) = intent.resolve(graph) {
                    return self.cancel_launch(e);
                }
            } else if intent.part.is_some()
                || intent.pin.is_some()
                || intent.commit
                || intent.export
                || intent.print
                || intent.optimize
                || intent.fix_fit
            {
                return self.cancel_launch("请先使用 --load 指定模型".into());
            }
            self.apply_loaded_cli(&intent);
        }
    }

    pub(super) fn apply_loaded_cli(&mut self, args: &Intent) {
        if args.hub {
            self.open_hub();
            return;
        }
        if let Some(pid) = &args.part {
            if !self
                .graph
                .as_ref()
                .is_some_and(|g| g.part_by_id(pid).is_some())
            {
                return self.cancel_launch(format!("--part {pid} 已失效"));
            }
            self.select_part(pid);
        }
        if let Some(kg) = args.load.filter(|v|*v!=self.fea_load_kg) {
            self.push_undo_snapshot();
            self.change_load(kg);
            self.refresh_tco();
        }
        if let Some(material) = args.material.as_ref().filter(|v|**v!=self.mold.material_id) {
            self.set_mold_material(material);
        }
        if let Some(cooling) = args.cooling.filter(|v|*v!=self.mold.cooling_type) {
            self.set_mold_cooling_type(cooling);
        }
        if let Some(beat) = args.beat {
            self.sla.sub_beat_t = beat.max(0.02);
        }
        if let Some(layer) = args.layer {
            self.sla.phase_t = layer.max(0.02);
        }
        if let Some(batch) = args.batch {
            self.advisor_goal.scale_batch = self.advisor_goal.scale_batch.max(batch);
            if self.batch_qty != batch {
                self.batch_qty = batch;
                self.refresh_tco();
                if self.graph.is_some() {
                    self.octos_bridge.cancel_and_bump_epoch();
                    self.workspace.loading = false;
                    self.workspace.engine_loaded = false;
                    self.connect_model();
                }
            }
        }
        if let Some(color) = args.color {
            self.set_color_mode(color);
        }
        if let Some(view) = args.view {
            self.set_view_mode(view);
        }
        if let Some(factor) = args.peel {
            self.set_peel_factor(factor);
            self.snap_peel_once = true;
        }
        if let Some(mode) = args.mode {
            match mode {
                Mode::Cnc(kind) => self.select_cnc_method(kind),
                Mode::Mold(MoldSubMode::Moldflow) => self.set_mold_sub_mode(MoldSubMode::Moldflow),
                Mode::Mold(kind) => {
                    self.mold.sub_mode = kind;
                    self.mold.phase_t = if kind == MoldSubMode::Demold {
                        0.68
                    } else {
                        0.72
                    };
                }
                Mode::Hollow => self.sla.sub_mode = SlaSubMode::HollowSection,
                Mode::Vat(kind) => if self.sla.printer_arch != kind {
                    self.push_undo_snapshot();
                    self.sla.printer_arch = kind;
                    self.process_settings_changed(ProcessKind::Sla);
                },
            }
        }
        match args.stage {
            Some(TopStage::Import) => self.enter_import_stage(),
            Some(TopStage::Allocate) => self.enter_allocate_stage(),
            Some(TopStage::Adapt) => {
                let pid = self.selected_part_id.clone();
                self.enter_adapt_process(
                    args.route.unwrap_or(AdaptProcess::Fdm),
                    (!pid.is_empty()).then_some(pid.as_str()),
                );
            }
            Some(TopStage::Ship) => self.enter_ship_stage(),
            None => {}
        }
        if let Some(tab) = args.tab {
            self.enter_adapt_sub_tab(tab);
        }
        if let Some(mode) = args.sheet {
            self.set_ship_view_mode(mode);
        }
        if let Some(note) = &args.pin {
            self.datum_lock.pin_mode_active = true;
            let pid = self.selected_part_id.clone();
            let previous = self.datum_lock.pins.len();
            self.pin_largest_face(&pid, Some(note));
            if self.datum_lock.pins.len() <= previous {
                return self.cancel_launch(format!("--pin · {}", self.status_toast));
            }
        }
        if args.fix_fit {
            self.fix_fit_interference_and_rerun();
        }
        if args.commit {
            self.commit_all_parts_for_release();
        }
        // Entering a single-part process has already dispatched its preview.
        // Re-entering for an identical --scope part cancels or duplicates it.
        if let Some(scope) = args.scope {
            let already_active = args.stage == Some(TopStage::Adapt)
                && self.adapt_sub_tab == AdaptSubTab::ProcessSim
                && scope == AdaptScopeMode::SinglePart && self.adapt_scope == scope;
            if !already_active {
                self.set_adapt_scope(scope);
            }
        }
        if args.optimize {
            self.run_autonomous_optimizer("optimize");
        }
        if args.export {
            self.export_atomic_units();
        }
        if args.remote
            && (self.slicing_in_progress()
                || self.exporting_in_progress
                || self.sla_slicing_in_progress)
        {
            self.wait_for_pending_fab_jobs();
        }
        if args.print {
            let _ = self.dispatch_to_printer_queue();
            if args.remote {
                self.wait_for_pending_fab_jobs();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(input: &str) -> Result<Intent, String> {
        Intent::parse(
            &format!("studio {input}")
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn launch_exact_member_names_take_precedence_over_small_part_shortcuts() {
        let mut graph = AssemblyGraph::default();
        for (id, name, size) in [("mount", "Washer", 4.), ("shim", "Spacer", 1.)] {
            let mut p = PartNode::default();
            p.part_id = id.into();
            p.display_name = name.into();
            p.metrics.volume_cm3 = size;
            p.metrics.is_watertight = true;
            graph.parts.push(p);
        }
        for (hint, expected) in [("washer", "mount"), ("tiny", "shim"), ("SHIM", "shim")] {
            let mut request = parse(&format!("--part {hint}")).unwrap();
            request.resolve(&graph).unwrap();
            assert_eq!(request.part.as_deref(), Some(expected));
        }
        graph.parts[1].display_name = "washer".into();
        assert!(parse("--part washer").unwrap().resolve(&graph).is_err());
    }

    #[test]
    fn launch_converter_failure_uses_one_readable_location() {
        let hint = "OCCT tessellate exit status: 1: \u{1b}[31;1m**** ERR StepFile : Undefined Parsing: Line 3: Incorrect syntax: unexpected end of file, expecting HEADER ****\n\u{1b}[0m";
        let message = input_error(Path::new("bad.step"), &format!("{hint}\n{hint}"));
        assert_eq!(
            message,
            "第 3 行 · 文件意外结束，请检查 STEP 文件是否完整 · bad.step"
        );
        assert_eq!(
            input_error(
                Path::new("x.step"),
                "\u{1b}[31;1mx.step\nread failed\u{1b}[0m"
            ),
            "x.step read failed"
        );
        assert_eq!(
            input_error(Path::new("x.step"), "duplicate\n  diagnostics"),
            "duplicate diagnostics · x.step"
        );
    }
    #[test]
    fn launch_rejects_typos_missing_values_duplicates_and_nonfinite_numbers() {
        for raw in [
            "--part --pin bad",
            "--pin",
            "--load",
            "--batch three",
            "--batch 1.25",
            "--batch 0",
            "--batch 50001",
            "--batch 2 --batch 3",
            "--process unknown --submode 5axis",
            "--load a.stl --prt missing --pin Oops",
            "--stage tube",
            "--view plate",
            "--color X",
            "--subtab other",
            "--material fake",
            "--scope all",
            "--shipview map",
            "--cooling yes",
            "--load-kg NaN",
            "--load-kg -3",
            "--load-kg 20.01",
            "--peel inf",
            "--peel 101",
            "--sla-layer NaN",
            "--sla-beat -0.01",
            "--sla-layer 1.01",
            "--sla-layer 0.9 --process fdm",
            "--submode 5axis --process sls",
            "--submode wat",
            "--load a.stl --stl-unit yards",
            "--load a.3mf --stl-unit inch",
        ] {
            assert!(parse(raw).is_err(), "{raw}");
        }
        let p=parse("--remote --stage explore --process mjf --batch 50000 --part TINY --view section --peel 75 --load-kg 20").unwrap();
        assert!(p.remote && p.route == Some(AdaptProcess::Sls) && p.stage == Some(TopStage::Adapt));
        assert_eq!(p.peel, Some(0.75));
        assert_eq!(p.batch, Some(50_000));
        assert_eq!(
            parse("--stage adapt --sla-layer 0.48").unwrap().route,
            Some(AdaptProcess::Sla)
        );
    }
}
