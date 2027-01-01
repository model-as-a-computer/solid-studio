//! Model intake, project loading, unit confirmation and saved views.
use super::*;

impl StudioState {
    /// Load ANY `.urdf`, `.stl`, directory of `.stl` files, or `.solidproj` bundle into the workspace.
    pub fn load_cad_path(&mut self, path: &Path) -> Result<(), String> {
        let norm = normalize_user_path(&path.to_string_lossy());
        if norm.is_dir() {
            let is_solidproj = norm
                .file_name()
                .map(|s| s.to_string_lossy().ends_with(".solidproj"))
                .unwrap_or(false);
            if is_solidproj || norm.join("project.json").is_file() {
                return self.open_project_dir(&norm);
            }
        }
        if norm.is_file()
            && norm
                .file_name()
                .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("project.json"))
        {
            if let Some(parent) = norm.parent() {
                return self.open_project_dir(parent);
            }
        }
        self.load_cad_file_inner(&norm, None)
    }

    /// Open a `.solidproj` design project directory (relocating cross-machine URDF paths cleanly
    /// and restoring UI prefs strictly from `studio_ui.json` without ever modifying `project.json`).
    pub fn open_project_dir(&mut self, proj_dir: &Path) -> Result<(), String> {
        let mut dir = normalize_user_path(&proj_dir.to_string_lossy());
        if dir.is_file()
            && dir
                .file_name()
                .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("project.json"))
        {
            if let Some(parent) = dir.parent() {
                dir = parent.to_path_buf();
            }
        }
        if !dir.is_dir() {
            return Err(format!("工程目录不存在: {}", dir.display()));
        }
        solid_domain::storage::check_tree(&dir)?;
        if std::env::var_os("SOLID_PRIVATE_PROJECTS_ONLY").is_some() {
            let root = std::fs::canonicalize(paths::projects_root()).map_err(|e| e.to_string())?;
            let project = std::fs::canonicalize(&dir).map_err(|e| e.to_string())?;
            if project == root || !project.starts_with(&root) {
                return Err("自动演示只能打开隔离工作区中的工程副本".into());
            }
        }
        if self.discovered_cad_files.is_empty() {
            self.discovered_cad_files = paths::discover_local_cad_files(12);
        }
        self.pending_source=None;
        let stored_hint = find_project_source_hint(&dir);
        let Some(resolved_src) = resolve_project_assembly_source(
            &dir,
            stored_hint.as_deref(),
            &self.discovered_cad_files,
        ) else {
            self.pending_source=stored_hint.as_deref().and_then(|path|migration::MissingSource::read(&dir,path))
                .map(|mut request|{request.archive=request.verified_archive();request});
            if std::env::var_os("SOLID_CAPTURE_ROOT").is_some(){eprintln!("[studio-ready] unresolved");}
            return Err(format!("工程 {} 缺少匹配的 URDF / STL / STEP / 3MF 源模型。{}",
                dir.display(), if self.pending_source.is_some(){"请重新关联原始版本"}else{"没有可核对的摘要，请提供原始工程或从模型新建"}));
        };

        self.load_cad_file_inner(&resolved_src, Some(&dir))
    }

    fn opening_batch(&self) -> u32 {
        self.deferred_cli.as_ref().and_then(|c|c.batch).unwrap_or(200)
    }

    pub fn confirm_stl_units(&mut self,scale:Option<f64>){
        let Some(prompt)=self.stl_confirmation.take() else{return};
        let create=self.creating_after_step.take();
        let Some(scale)=scale else{self.deferred_cli=None;return};
        let result=(||->Result<(),String>{
            if crate::cad_loader::source_digest(&prompt.path)?!=prompt.digest{
                return Err("确认期间源文件已更改，请重新载入".into())
            }
            let graph=crate::cad_loader::load_assembly_scaled(&prompt.path,self.opening_batch(),scale)?;
            self.install_scaled_graph(graph,&prompt.path,None,Some(scale))?;
            if let Some(args)=self.deferred_cli.take(){self.apply_loaded_cli(&args);}
            if let Some(target)=create {self.queue_new_project(target)?;}
            Ok(())
        })();
        if let Err(e)=result {
            self.import_failed(launch::input_error(&prompt.path,&e));
        }
    }

    pub(super) fn load_cad_file_inner(
        &mut self,
        path: &Path,
        project_dir: Option<&Path>,
    ) -> Result<(), String> {
        self.cancel_in_flight_slice();
        self.stop_all_playback();

        if self.saving() { return Err("工程正在保存，请稍候".into()); }
        self.step_gen = self.step_gen.wrapping_add(1);
        if self.step_rx.is_some()||self.stl_confirmation.is_some(){self.deferred_cli=None;}
        self.step_rx = None;
        self.step_loading_in_progress = false;
        self.creating_after_step = None;
        self.stl_confirmation=None;
        // v2.3 Native `.stp` / `.step` support: instant cache hit OR non-blocking background OCCT tessellation!
        if is_step_path(path) {
            if let Some(cached_res) = try_load_cached_step_assembly(path, self.opening_batch()) {
                let graph = cached_res?;
                return self.install_loaded_graph(graph, path, project_dir);
            }
            let fname = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());
            let gen = self.step_gen;
            let batch = self.opening_batch();
            let src = path.to_path_buf();
            let pdir = project_dir.map(Path::to_path_buf);
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name("occt-step-loader".into())
                .spawn(move || {
                    let result = load_step_via_occt_blocking(&src, batch);
                    let _ = tx.send(StepLoadEvent {
                        gen,
                        source_path: src,
                        project_dir: pdir,
                        result,
                    });
                    SignalToUI::set_ui_signal();
                }).map_err(|e|format!("无法启动 STEP 解析任务 · {e}"))?;
            self.step_rx = Some(rx);
            self.step_loading_in_progress = true;
            self.hub_status = format!("⏳ 正在解析 STEP 无损实体几何：{fname}…");
            self.hub_status_is_err = false;
            self.status_toast = format!("正在解析无损实体 {fname}…");
            return Ok(());
        }

        let scale=if is_stl_path(path) || path.is_dir(){
            if let Some(dir)=project_dir{
                let bytes=std::fs::read(dir.join("project.json")).map_err(|e|e.to_string())?;
                let manifest:serde_json::Value=serde_json::from_slice(&bytes).map_err(|e|e.to_string())?;
                Some(manifest["workspace_revision"]["stl_unit_mm"].as_f64().unwrap_or(1.))
            }else{self.deferred_cli.as_ref().and_then(|cli|cli.scale)}
        }else{None};
        let graph=crate::cad_loader::load_assembly_scaled(path,self.opening_batch(),scale.unwrap_or(1.))?;
        if (is_stl_path(path) || path.is_dir()) && scale.is_none(){
            let dimensions=std::array::from_fn(|i|graph.bbox_max_mm[i]-graph.bbox_min_mm[i]);
            let span=dimensions.iter().copied().fold(0f32,f32::max);
            if self.ask_stl_units || span<=5. || span>=3000. {
                self.stl_confirmation=Some(StlConfirmation{path:path.into(),dimensions,digest:graph.loaded_source_sha256});
                return Ok(());
            }
        }
        self.install_scaled_graph(graph,path,project_dir,scale)
    }

    pub(super) fn install_loaded_graph(&mut self,graph:AssemblyGraph,path:&Path,project_dir:Option<&Path>)->Result<(),String>{
        self.install_scaled_graph(graph,path,project_dir,None)
    }

    pub(super) fn install_scaled_graph(&mut self,graph:AssemblyGraph,path:&Path,project_dir:Option<&Path>,scale:Option<f64>)->Result<(),String>{
        // A launch may name a particular component. Validate it before any
        // restore, assignment, analysis request or preference write.
        if let Some(cli) = &mut self.deferred_cli { cli.resolve(&graph)?; }
        let mut restore = workspace::Restore::read(path, project_dir, &graph)?;
        restore.session.stl_unit_mm=if is_stl_path(path)||path.is_dir(){Some(scale.unwrap_or(1.))}else{None};
        let initial_part = graph
            .parts
            .iter()
            .find(|p| p.decision_state == DecisionState::Exploring && !p.is_purchased())
            .or_else(|| {
                graph
                    .parts
                    .iter()
                    .find(|p| p.assigned_process == ProcessKind::Fdm && !p.is_purchased())
            })
            .or_else(|| graph.parts.first())
            .map(|p| p.part_id.clone())
            .unwrap_or_default();

        let initial_unit = graph
            .part_by_id(&initial_part)
            .map(|p| p.unit_id.clone())
            .or_else(|| graph.units.first().map(|u| u.unit_id.clone()))
            .unwrap_or_default();

        let is_step = graph.source_format == "step";
        let parts_n = graph.parts.len();
        self.clear_project_release();
        self.octos_bridge.cancel_and_bump_epoch();
        self.graph = Some(graph);
        self.selected_part_id = initial_part;
        self.expanded_unit_id = initial_unit;
        self.part_page = 0;
        self.unit_page=0;
        self.allocation_page=0;
        self.part_filter_query.clear();
        self.active_project_dir = project_dir.map(Path::to_path_buf);
        self.screen = ScreenMode::Workspace;
        self.top_stage = TopStage::Import;
        self.adapt_sub_tab = AdaptSubTab::ProcessSim;
        self.ship_view_mode = ShipViewMode::Dual3D2D;
        self.slice_cache.clear();
        self.clear_fdm_preview();
        self.sla_slice_cache.clear();
        self.active_sla_stack = None;
        self.datum_lock.pins.clear();
        self.physical_fit.compensated = false;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.repaired_meshes.clear();
        self.repair_feedback.clear();
        self.show_repair_errors = false;
        self.repair_markers = None;
        self.original_part_meshes.clear();
        self.last_fdm_nest_summary.clear();
        self.phase4 = process_prep::Phase4PrepState::default();
        self.phase5 = deliverables::Phase5DeliverablesState::default();
        self.cnc.cam_part_id.clear();
        self.cnc.cam_toolpath = None;
        self.close_guard_open = false;
        self.pending_close_action = PendingCloseAction::None;
        self.last_save_error.clear();
        self.prompt_proposal=None;
        self.fullscreen = false;
        self.ai_follow = true;
        self.cam_yaw = -0.58;
        self.cam_pitch = 0.38;
        self.cam_distance = 6.35;
        self.cam_pan_x = 0.0;
        self.cam_pan_y = 0.05;
        self.snap_peel_once = true;
        self.hub_status.clear();
        self.hub_status_is_err = false;
        self.restore_workspace(restore);
        if let Some(qty)=self.deferred_cli.as_ref().and_then(|cli|cli.batch){
            self.advisor_goal.scale_batch=self.advisor_goal.scale_batch.max(qty);
            if qty!=self.batch_qty {
                self.batch_qty=qty;
                self.refresh_tco();
            }
        }
        self.receipts.clear();
        if is_step {
            let count=self.graph.as_ref().map(|g|g.parts.iter().filter(|p|is_step_path(Path::new(&p.source_mesh_path))).count()).unwrap_or(0);
            self.push_receipt(format!("✓ 已解析 STEP · {parts_n} 件 · 独立实体 {count} 件"));
            if count<parts_n {self.push_receipt("无法独立核对的实体仅保留网格，禁止整机代替单件改模");}
        } else {
            self.push_receipt(format!("✓ 已解析 {parts_n} 个部件"));
        }
        let invalid=self.graph.as_ref().into_iter().flat_map(|g|&g.parts)
            .filter(|p|!p.metrics.is_watertight).count();
        if invalid>0 {
            let notice=format!("{invalid}/{parts_n} 件未形成有效实体 · 可查看，需修复后才能通过交付检查");
            self.push_receipt(notice.clone());
            self.status_toast=notice;
        }
        if self.workspace.migration {
            self.status_toast = "旧工程已恢复批量和阶段，原方案已保留，请重新确认零件工艺".into();
            self.push_receipt(self.status_toast.clone());
        }
        // Initial model information belongs to this workspace only. Opening an
        // existing project must not append messages or overwrite preferences.
        if self.chat.is_empty() {
            // Chat is read independently of the live status bar. Bind this
            // opening message to the resolved batch, even on a mesh warning.
            let text=format!("{} · 批量 {} 台",self.status_toast,self.batch_qty);
            self.chat.push(ChatMessage {
                from_user: false,
                speaker: Some("Studio".into()),
                text,
            });
        }
        self.connect_model();
        if let Some(target) = self.creating_after_step.take() {
            self.queue_new_project(target)?;
        }
        Ok(())
    }

    pub(super) fn import_failed(&mut self, reason: String) {
        self.step_rx = None;
        self.step_loading_in_progress = false;
        self.creating_after_step = None;
        if self.deferred_cli.is_some() {
            self.cancel_launch(reason);
        } else {
            self.hub_status = reason;
            self.hub_status_is_err = true;
            self.status_toast = self.hub_status.clone();
        }
    }

    pub(super) fn finish_step(&mut self, ev: StepLoadEvent) {
        if ev.gen != self.step_gen { return; }
        self.step_rx = None;
        self.step_loading_in_progress = false;
        let graph = match ev.result {
            Ok(graph) => graph,
            Err(e) => return self.import_failed(format!("STEP 解析失败 · {}", launch::input_error(&ev.source_path, &e))),
        };
        if let Err(e) = self.install_loaded_graph(graph, &ev.source_path, ev.project_dir.as_deref()) {
            return self.import_failed(launch::input_error(&ev.source_path, &e));
        }
        if let Some(args) = self.deferred_cli.take() { self.apply_loaded_cli(&args); }
    }

    pub(super) fn step_disconnected(&mut self) {
        self.import_failed("STEP 解析任务已中断，请重新载入".into());
    }

    pub fn load_discovered_project(&mut self, idx: usize) {
        let Some(proj) = self.hub_projects.row(idx).cloned() else {
            return;
        };
        if let Err(e) = self.open_project_dir(&proj.path) {
            self.hub_status = format!("打开工程「{}」失败：{e}", proj.display_name);
            self.hub_status_is_err = true;
        }
    }

    pub fn generate_and_load_synthetic_sample(&mut self) {
        let result=crate::cad_loader::create_gimbal_sample(&paths::out_dir().join("samples"))
            .map_err(|e|e.to_string()).and_then(|path|self.load_cad_path(&path));
        if let Err(error)=result{
            self.hub_status=format!("示例模型载入失败 · {error}");
            self.hub_status_is_err=true;
        }
    }

    /// Save UI-only preferences strictly to `studio_ui.json` (NEVER touches `project.json`!).
    pub fn save_ui_prefs_only(&self) {
        if self.legacy_preview(){return;}
        if let Some(dir) = &self.active_project_dir {
            let _ = self.ui_preferences().save_to_project_dir(dir);
        }
    }

    pub(super) fn ui_preferences(&self) -> StudioUiPrefs {
        let (color_mode, view_mode, peel_factor) = self
            .graph
            .as_ref()
            .map(|g| (g.color_mode, g.view_mode, g.peel_factor))
            .unwrap_or_default();
        let (part, [cam_yaw, cam_pitch, cam_distance, x, y]) = self.persistent_view();
        StudioUiPrefs {
            schema_version: "3.0".to_string(),
            active_part_id: part.to_owned(),
            color_mode,
            view_mode,
            peel_factor,
            cam_yaw,
            cam_pitch,
            cam_distance,
            cam_pan: Some([x, y]),
            section: Some(self.section),
            orthographic: Some(self.inspecting().map(|d| d.orthographic).unwrap_or(self.orthographic)),
            ai_follow: self.ai_follow,
            left_open: self.left_open,
            right_open: self.ai_open,
            batch_qty: self.workspace.saved_batch,
            printer_protocol: Some(
                match self.phase5.printer_endpoint.protocol {
                    solid_geometry::printer_link::PrinterProtocol::KlipperMoonraker => "klipper",
                    solid_geometry::printer_link::PrinterProtocol::OctoPrint => "octoprint",
                    solid_geometry::printer_link::PrinterProtocol::BambuLan => "bambu_lan",
                }
                .to_string(),
            ),
            printer_host: (!self.phase5.printer_endpoint.host.trim().is_empty())
                .then(|| self.phase5.printer_endpoint.host.clone()),
            printer_port: Some(self.phase5.printer_endpoint.port),
            printer_serial: (!self.phase5.printer_endpoint.serial_number.trim().is_empty())
                .then(|| self.phase5.printer_endpoint.serial_number.clone()),
        }
    }
}
