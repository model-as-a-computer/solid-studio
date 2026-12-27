use super::*;

#[derive(Deserialize)]
struct LoadAssembly<'a> {
    #[serde(alias = "source_path")]
    path: PathBuf,
    batch_qty: Option<u32>,
    batch_volume: Option<u32>,
    out_dir: Option<PathBuf>,
    #[serde(alias = "project_name")]
    assembly_name: Option<&'a str>,
    stl_unit_mm: Option<f64>,
}

#[derive(Deserialize)]
struct AssemblyPeelExplode<'a> {
    #[serde(alias = "mode")]
    view_mode: Option<&'a str>,
    #[serde(alias = "ratio")]
    peel_factor: Option<f32>,
    #[serde(alias = "peeled_node_ids")]
    toggle_part_ids: Option<Vec<String>>,
}
#[derive(Deserialize)]
struct AssemblyGroupAtomic<'a> {
    unit_id: Option<&'a str>,
    unit_name: Option<&'a str>,
    #[serde(alias = "node_ids")]
    part_ids: Vec<String>,
    locked_indivisible: Option<bool>,
    action: Option<&'a str>,
    #[serde(alias = "locked_process")]
    process: Option<&'a str>,
}
#[derive(Deserialize)]
struct AssemblySetColorCode<'a> {
    #[serde(alias = "scheme")]
    mode: Option<&'a str>,
}
#[derive(Deserialize)]
struct NodeExploreOptions<'a> {
    #[serde(alias = "target_id")]
    part_id: &'a str,
    batch_qty: Option<u32>,
    batch_volume: Option<u32>,
}
#[derive(Deserialize)]
struct NodeCommitDecision<'a> {
    #[serde(alias = "target_id")]
    part_id: Option<&'a str>,
    unit_id: Option<&'a str>,
    process: &'a str,
    material: Option<&'a str>,
    #[serde(alias = "status")]
    state: Option<&'a str>,
}
#[derive(Deserialize)]
struct FabSliceBeads<'a> {
    #[serde(alias = "unit_id_or_node_id")]
    part_id: Option<&'a str>,
    stl_path: Option<PathBuf>,
    layer_height_mm: Option<f32>,
    nozzle_mm: Option<f32>,
    infill_pct: Option<f32>,
    infill_pattern: Option<&'a str>,
    wall_loops: Option<usize>,
    support_enabled: Option<bool>,
    out_dir: Option<PathBuf>,
}

impl McpServer {
    pub(super) fn cad_load_assembly(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: LoadAssembly = input(args)?;
        let loaded = self.session.cad_load_assembly_units(
            &req.path,
            req.batch_qty.or(req.batch_volume).unwrap_or(200),
            req.out_dir.as_deref(),
            req.assembly_name,
            req.stl_unit_mm.unwrap_or(1.0),
        )?;
        Ok(json!({
            "assembly": loaded.assembly,
            "assembly_json_path": loaded.assembly_json_path.display().to_string(),
            "meshes_dir": loaded.meshes_dir.display().to_string(),
            "project_status": self.session.project_status(),
        }))
    }

    pub(super) fn assembly_peel_explode(&mut self, args: &Value) -> Result<Value, ToolError> {
        let AssemblyPeelExplode {
            view_mode,
            peel_factor,
            toggle_part_ids: toggle_ids,
        } = input(args)?;

        let view_mode = view_mode
            .map(|s| {
                PeelViewMode::from_str_loose(s).ok_or_else(|| format!("Invalid view mode {s}"))
            })
            .transpose()?;
        let (vm, pf, peeled, offsets, rollup) =
            self.session
                .assembly_peel_explode(view_mode, peel_factor, toggle_ids.as_deref())?;
        Ok(json!({
            "view_mode": vm,
            "peel_factor": pf,
            "peeled_part_ids": peeled,
            "offsets_mm": offsets,
            "rollup": rollup,
        }))
    }

    pub(super) fn assembly_group_atomic(&mut self, args: &Value) -> Result<Value, ToolError> {
        let AssemblyGroupAtomic {
            unit_id,
            unit_name,
            part_ids,
            locked_indivisible,
            action,
            process,
        } = input(args)?;

        let locked = locked_indivisible
            .unwrap_or_else(|| action.is_none_or(|s| !s.eq_ignore_ascii_case("ungroup")));
        let unit_name = unit_name.unwrap_or("Atomic Manufacturing Unit");
        let proc_opt = process
            .map(|s| ProcessKind::from_str_loose(s).ok_or_else(|| format!("Invalid process {s}")))
            .transpose()?;
        let (unit, units, rollup, updated) = self
            .session
            .assembly_group_atomic(unit_id, unit_name, &part_ids, locked, proc_opt)?;
        Ok(json!({
            "unit": unit,
            "units": units,
            "rollup": rollup,
            "parts_updated": updated,
        }))
    }

    pub(super) fn assembly_set_color_code(&mut self, args: &Value) -> Result<Value, ToolError> {
        let AssemblySetColorCode { mode: mode_str } = input(args)?;
        let mode_str = mode_str.unwrap_or("process");

        let mode = ColorCodeMode::from_str_loose(mode_str)
            .ok_or_else(|| format!("Invalid color mode '{}'", mode_str))?;
        let (m, part_colors, legend, rollup) = self.session.assembly_set_color_code(mode)?;
        Ok(json!({
            "mode": m,
            "part_colors": part_colors,
            "legend": legend,
            "rollup": rollup,
        }))
    }

    pub(super) fn node_explore_options(&mut self, args: &Value) -> Result<Value, ToolError> {
        let NodeExploreOptions {
            part_id,
            batch_qty,
            batch_volume,
        } = input(args)?;

        let batch = batch_qty.or(batch_volume);
        let (part, unit, dfm_flags, batch_used) =
            self.session.node_explore_options(part_id, batch)?;
        let study = self.session.member_study(&part, &unit, batch_used)?;
        // The raw open surface cannot support a manufacturing quote.
        // Stock estimates remain separate and never populate part.options.
        let mut part = part;
        if study.budget_basis != "member" {
            part.options.clear();
        }
        Ok(json!({
            "study": study,
            "part": part,
            "unit": unit,
            "dfm_flags": dfm_flags,
            "meshbin_path": part.meshbin_path,
            "batch_qty": batch_used,
        }))
    }

    pub(super) fn node_commit_decision(&mut self, args: &Value) -> Result<Value, ToolError> {
        let NodeCommitDecision {
            part_id,
            unit_id,
            process: proc_str,
            material,
            state: state_str,
        } = input(args)?;
        let state_str = state_str.unwrap_or("committed");
        let proc = ProcessKind::from_str_loose(proc_str)
            .ok_or_else(|| format!("Invalid process {proc_str}"))?;
        let state = DecisionState::from_str_loose(state_str)
            .ok_or_else(|| format!("Invalid decision state {state_str}"))?;
        let (updated, units, rollup) = self
            .session
            .node_commit_decision(part_id, unit_id, proc, material, state)?;
        Ok(json!({
            "updated_part_ids": updated,
            "units": units,
            "rollup": rollup,
            "project_status": self.session.project_status(),
        }))
    }

    pub(super) fn fab_slice_beads(&mut self, args: &Value) -> Result<Value, ToolError> {
        let FabSliceBeads {
            part_id,
            stl_path,
            layer_height_mm: layer_h,
            nozzle_mm: nozzle,
            infill_pct,
            infill_pattern,
            wall_loops,
            support_enabled,
            out_dir,
        } = input(args)?;
        let layer_h = layer_h.unwrap_or(0.20);
        let nozzle = nozzle.unwrap_or(0.40);
        let infill_pct = infill_pct.unwrap_or(20.0);
        let infill_pattern = infill_pattern.unwrap_or("gyroid");
        let wall_loops = wall_loops.unwrap_or(2);
        let support_enabled = support_enabled.unwrap_or(true);
        if ![layer_h, nozzle, infill_pct].iter().all(|n| n.is_finite()) {
            return Err("Non-finite slice settings".into());
        }
        let rep = self.session.fab_slice_beads(
            part_id,
            stl_path.as_deref(),
            layer_h,
            nozzle,
            infill_pct,
            infill_pattern,
            wall_loops,
            support_enabled,
            out_dir.as_deref(),
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn deliver_by_atomic_units(&mut self, args: &Value) -> Result<Value, ToolError> {
        let out_dir = args
            .get("out_dir")
            .or_else(|| args.get("output_dir"))
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        let unit_ids = args
            .get("unit_ids")
            .map(|ids| {
                let list = ids
                    .as_array()
                    .filter(|v| !v.is_empty())
                    .ok_or("Specify a nonempty unit list or omit unit_ids")?;
                list.iter()
                    .map(|id| {
                        id.as_str()
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .ok_or("Unit IDs must be nonempty strings")
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?;
        let rep = self
            .session
            .deliver_by_atomic_units(out_dir.as_deref(), unit_ids.as_deref())?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }
}
