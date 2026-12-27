use crate::EngineSession;
use crate::{ColorCodeResult, PeelExplodeResult};
use solid_domain::{
    AssemblyRollup, ColorCodeMode, DecisionState, ManufacturingUnit, PartNode, PeelViewMode,
    ProcessKind, Stage,
};
use solid_ingest::assembly::{default_unit_id, default_unit_name, LoadedAssemblyOutput};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

impl EngineSession {
    pub(crate) fn sync_assembly_to_project(&mut self, note: &str) -> Result<(), String> {
        if let Some(ref asm) = self.assembly {
            if self.projects.is_open() {
                self.projects.set_assembly_graph(Some(asm.clone()), note);
            }
            if let Some(ref dir) = self.assembly_out_dir {
                let bytes = serde_json::to_vec_pretty(asm).map_err(|e| e.to_string())?;
                solid_domain::storage::atomic_write(&dir.join("assembly_graph.json"), &bytes)
                    .map_err(|e| format!("Cannot save assembly cache: {e}"))?;
            }
        }
        Ok(())
    }

    /// Tool 32: `cad_load_assembly` — zero-hardcoding `.urdf` / `.stl` / `.stp` universal loader.
    pub fn cad_load_assembly(
        &mut self,
        source_path: &Path,
        batch_qty: u32,
        out_dir_opt: Option<&Path>,
        assembly_name_override: Option<&str>,
    ) -> Result<LoadedAssemblyOutput, String> {
        self.cad_load_assembly_units(
            source_path,
            batch_qty,
            out_dir_opt,
            assembly_name_override,
            1.,
        )
    }

    pub fn cad_load_assembly_units(
        &mut self,
        source_path: &Path,
        batch_qty: u32,
        out_dir_opt: Option<&Path>,
        assembly_name_override: Option<&str>,
        stl_unit_mm: f64,
    ) -> Result<LoadedAssemblyOutput, String> {
        if !(1..=1_000_000).contains(&batch_qty) {
            return Err("Batch must be 1–1000000".into());
        }
        let out_dir = out_dir_opt
            .map(|p| p.to_path_buf())
            .or_else(|| {
                self.projects
                    .active_root
                    .as_ref()
                    .map(|r| r.join("01_brief/assembly_cache"))
            })
            .unwrap_or_else(|| solid_domain::resolve_solidworks_home().join("out/assembly_v2"));
        let loaded = solid_ingest::assembly::load_assembly_with_units(
            source_path,
            batch_qty,
            &out_dir,
            assembly_name_override,
            stl_unit_mm,
        )
        .map_err(|e| e.to_string())?;
        // Only carry local annotations across a reload of the same geometry.
        // A changed unit scale or a different file with reused part IDs also
        // changes the design. Never inherit the previous robot or its budget.
        let graph = &loaded.assembly;
        let same_design = self.assembly.as_ref().is_some_and(|old| {
            !old.loaded_source_sha256.is_empty()
                && old.loaded_source_sha256 == graph.loaded_source_sha256
                && old.parts.len() == graph.parts.len()
                && old.parts.iter().zip(&graph.parts).all(|(a, b)| {
                    a.part_id == b.part_id
                        && a.metrics.geometry_sha256.is_some()
                        && a.metrics.geometry_sha256 == b.metrics.geometry_sha256
                })
        });
        let name = self
            .projects
            .manifest
            .as_ref()
            .map(|p| &p.name)
            .unwrap_or(&graph.assembly_name);
        let mut next =
            Self::from_template(solid_project::DEFAULT_TEMPLATE, name, Some(graph.batch_qty))
                .map_err(|e| e.to_string())?;
        if same_design || (self.is_blank_project && self.assembly.is_none()) {
            next.brief.intent_text = self.brief.intent_text.clone();
            if same_design {
                next.zones = std::mem::take(&mut self.zones);
            }
        }
        next.zoom_target_id = graph.assembly_name.clone();
        next.projects = std::mem::take(&mut self.projects);
        if let Some(m) = &mut next.projects.manifest {
            if solid_project::is_reference_template(&m.template) {
                m.template = solid_project::DEFAULT_TEMPLATE.to_owned();
            }
            m.ui_compat
                .retain(|k, _| k != "reference_viewport" && !k.starts_with("m02_"));
        }
        *self = next;
        self.assembly = Some(loaded.assembly.clone());
        self.assembly_out_dir = Some(out_dir);
        self.active_stage = Stage::Brief;
        let note = format!(
            "载入通用装配体 '{}' ({} 件, {} 制造单元, N={})",
            loaded.assembly.assembly_name,
            loaded.assembly.rollup.total_parts,
            loaded.assembly.rollup.unit_count,
            loaded.assembly.batch_qty
        );
        self.sync_assembly_to_project(&note)?;
        self.sync_active_project_dirty(&note, true);
        Ok(loaded)
    }

    /// Tool 33: `assembly_peel_explode` — Click-to-Peel / Explode animated offset computation.
    pub fn assembly_peel_explode(
        &mut self,
        view_mode: Option<PeelViewMode>,
        peel_factor: Option<f32>,
        toggle_part_ids: Option<&[String]>,
    ) -> Result<PeelExplodeResult, String> {
        let asm = self
            .assembly
            .as_mut()
            .ok_or("No active assembly loaded; call cad_load_assembly first")?;
        if peel_factor.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
            return Err("Expected a peel factor between 0 and 1".into());
        }
        if let Some(ids) = toggle_part_ids {
            if ids.iter().collect::<HashSet<_>>().len() != ids.len()
                || ids
                    .iter()
                    .any(|id| !asm.parts.iter().any(|p| &p.part_id == id))
            {
                return Err("Expected distinct loaded members".into());
            }
        }
        if let Some(vm) = view_mode {
            asm.view_mode = vm;
        }
        if let Some(pf) = peel_factor {
            asm.peel_factor = pf.clamp(0.0, 1.0);
        }
        if let Some(ids) = toggle_part_ids {
            for pid in ids {
                if let Some(p) = asm.parts.iter_mut().find(|p| p.part_id == *pid) {
                    p.peeled = !p.peeled;
                }
            }
        }
        let peeled_ids: Vec<String> = asm
            .parts
            .iter()
            .filter(|p| p.peeled)
            .map(|p| p.part_id.clone())
            .collect();
        let offsets = asm.compute_peel_offsets_mm();
        let out = (
            asm.view_mode,
            asm.peel_factor,
            peeled_ids,
            offsets,
            asm.rollup.clone(),
        );
        self.sync_assembly_to_project("更新装配体动感展开/掀开状态")?;
        Ok(out)
    }

    /// Tool 34: `assembly_group_atomic` — Create/update/lock/unlock indivisible `ManufacturingUnit`.
    pub fn assembly_group_atomic(
        &mut self,
        unit_id_opt: Option<&str>,
        unit_name: &str,
        part_ids: &[String],
        locked_indivisible: bool,
        process_opt: Option<ProcessKind>,
    ) -> Result<
        (
            ManufacturingUnit,
            Vec<ManufacturingUnit>,
            AssemblyRollup,
            Vec<String>,
        ),
        String,
    > {
        let asm = self
            .assembly
            .as_mut()
            .ok_or("No active assembly loaded; call cad_load_assembly first")?;
        if part_ids.is_empty() {
            return Err("part_ids must contain at least one part_id".to_string());
        }

        let target_unit_id = unit_id_opt
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                let slug: String = unit_name
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() {
                            c.to_ascii_lowercase()
                        } else {
                            '_'
                        }
                    })
                    .collect();
                let cleaned = slug.trim_matches('_').to_string();
                if cleaned.is_empty() {
                    format!("unit_atomic_{}", asm.units.len() + 1)
                } else {
                    format!("unit_atomic_{}", cleaned)
                }
            });

        if part_ids.iter().collect::<HashSet<_>>().len() != part_ids.len()
            || part_ids
                .iter()
                .any(|id| !asm.parts.iter().any(|p| p.part_id == *id))
        {
            return Err("Every requested member must be a distinct loaded part".into());
        }
        if let Some(existing) = asm.units.iter().find(|u| u.unit_id == target_unit_id) {
            if (existing.locked_indivisible || locked_indivisible || process_opt.is_some())
                && !existing.part_ids.iter().all(|id| part_ids.contains(id))
            {
                return Err(
                    "Include all current members when changing the unit process or lock".into(),
                );
            }
        }
        // P1-11: Reject stealing any part from ANOTHER locked indivisible ManufacturingUnit!
        let locked_units: HashSet<String> = asm
            .units
            .iter()
            .filter(|u| u.locked_indivisible && u.unit_id != target_unit_id)
            .map(|u| u.unit_id.clone())
            .collect();
        for p in &asm.parts {
            if part_ids.iter().any(|id| id == &p.part_id) && locked_units.contains(&p.unit_id) {
                return Err(format!(
                    "E_UNIT_LOCKED: Part '{}' belongs to locked indivisible unit '{}'; unlock it before reassigning",
                    p.part_id, p.unit_id
                ));
            }
        }

        // With no explicit process, use the first selected member in assembly order.
        let inferred_proc = process_opt.unwrap_or_else(|| {
            asm.parts
                .iter()
                .find(|p| part_ids.contains(&p.part_id))
                .map(|p| p.assigned_process)
                .unwrap_or(ProcessKind::Mold)
        });

        if locked_indivisible || process_opt.is_some() {
            let members = asm
                .parts
                .iter()
                .filter(|p| part_ids.contains(&p.part_id))
                .collect::<Vec<_>>();
            solid_moldflow::member::check_assignment(&members, inferred_proc)?;
        }
        let changed_lock = asm
            .units
            .iter()
            .find(|u| u.unit_id == target_unit_id)
            .is_some_and(|u| {
                u.locked_indivisible != locked_indivisible || u.part_ids.len() != part_ids.len()
            });
        let mut updated_parts = Vec::new();
        for p in &mut asm.parts {
            if part_ids.iter().any(|id| id == &p.part_id) {
                if changed_lock || p.unit_id != target_unit_id {
                    p.decision_state = DecisionState::Pending;
                }
                p.unit_id = target_unit_id.clone();
                if changed_lock || locked_indivisible {
                    (p.recommended_process, p.options) = solid_ingest::assembly::quote_for_unit(
                        &p.metrics,
                        asm.batch_qty,
                        p.steel_tool(),
                        locked_indivisible && part_ids.len() > 1,
                    );
                }
                if locked_indivisible || process_opt.is_some() {
                    if p.assigned_process != inferred_proc {
                        p.decision_state = DecisionState::Pending;
                    }
                    p.assigned_process = inferred_proc;
                }
                p.refresh_colors();
                updated_parts.push(p.part_id.clone());
            }
        }
        if updated_parts.is_empty() {
            return Err(format!(
                "None of part_ids {:?} matched loaded assembly parts",
                part_ids
            ));
        }

        if let Some(existing) = asm.units.iter_mut().find(|u| u.unit_id == target_unit_id) {
            if !unit_name.trim().is_empty() {
                existing.display_name = unit_name.trim().to_string();
            }
            existing.locked_indivisible = locked_indivisible;
            existing.process = inferred_proc;
        } else {
            asm.units.push(ManufacturingUnit {
                unit_id: target_unit_id.clone(),
                display_name: if unit_name.trim().is_empty() {
                    target_unit_id.clone()
                } else {
                    unit_name.trim().to_string()
                },
                locked_indivisible,
                process: inferred_proc,
                part_ids: updated_parts.clone(),
                committed_count: 0,
                total_count: 0,
                unit_cost_cny: 0.0,
                tooling_cost_cny: 0.0,
                deliverable_label: inferred_proc.deliverable_label().to_string(),
                deliverable_ready: false,
            });
        }

        asm.recompute_rollup();
        let unit = asm
            .units
            .iter()
            .find(|u| u.unit_id == target_unit_id)
            .cloned()
            .ok_or("Failed to locate updated atomic unit")?;
        let units = asm.units.clone();
        let rollup = asm.rollup.clone();
        self.sync_assembly_to_project(&format!(
            "编组制造单元 '{}' ({} 件, locked={})",
            unit.display_name,
            updated_parts.len(),
            unit.locked_indivisible
        ))?;
        Ok((unit, units, rollup, updated_parts))
    }

    /// Tool 35: `assembly_set_color_code` — Switch 5-color Process / 3-color Progress / Material overlay.
    pub fn assembly_set_color_code(
        &mut self,
        mode: ColorCodeMode,
    ) -> Result<ColorCodeResult, String> {
        let asm = self
            .assembly
            .as_mut()
            .ok_or("No active assembly loaded; call cad_load_assembly first")?;
        asm.color_mode = mode;
        asm.recompute_rollup();

        let mut part_colors = BTreeMap::new();
        for p in &asm.parts {
            part_colors.insert(p.part_id.clone(), p.active_rgba(mode));
        }

        let legend = match mode {
            ColorCodeMode::Process => {
                let procs = [
                    ProcessKind::Mold,
                    ProcessKind::Cnc,
                    ProcessKind::SlsMjf,
                    ProcessKind::Fdm,
                    ProcessKind::Sla,
                    ProcessKind::StandardHardware,
                ];
                procs
                    .iter()
                    .map(|&pk| {
                        let count = asm
                            .parts
                            .iter()
                            .filter(|p| p.assigned_process == pk)
                            .count();
                        serde_json::json!({
                            "key": pk.as_str(),
                            "label": pk.display_zh(),
                            "rgba": pk.rgba(),
                            "count": count,
                        })
                    })
                    .collect()
            }
            ColorCodeMode::Progress => {
                let states = [
                    (DecisionState::Pending, "pending", "待定"),
                    (DecisionState::Exploring, "exploring", "权衡中"),
                    (DecisionState::Committed, "committed", "已定型"),
                ];
                states
                    .iter()
                    .map(|&(ds, key, lbl)| {
                        let count = asm.parts.iter().filter(|p| p.decision_state == ds).count();
                        serde_json::json!({
                            "key": key,
                            "label": lbl,
                            "rgba": ds.rgba(),
                            "count": count,
                        })
                    })
                    .collect()
            }
            ColorCodeMode::Material => vec![serde_json::json!({
                "key": "material",
                "label": "原始 CAD 材质着色",
                "rgba": [0.76, 0.79, 0.84, 1.0],
                "count": asm.parts.len(),
            })],
        };

        let rollup = asm.rollup.clone();
        self.sync_assembly_to_project(&format!("切换整机着色模式 -> {:?}", mode))?;
        Ok((mode, part_colors, legend, rollup))
    }

    /// Tool 36: `node_explore_options` — Real-geometry multi-process exploration for ANY part (even tiny washers).
    pub fn node_explore_options(
        &self,
        part_id: &str,
        batch_qty_opt: Option<u32>,
    ) -> Result<(PartNode, ManufacturingUnit, Vec<String>, u32), String> {
        // A what-if quantity is local to this inspection. Price its entire
        // unit consistently without changing the live project or its cache.
        let mut asm = self
            .assembly
            .clone()
            .ok_or("No active assembly loaded; call cad_load_assembly first")?;
        let batch = batch_qty_opt.unwrap_or(asm.batch_qty);
        if !(1..=1_000_000).contains(&batch) {
            return Err("Invalid batch".into());
        }
        asm.batch_qty = batch;
        let shared = asm
            .units
            .iter()
            .filter(|u| u.shares_tool())
            .map(|u| &u.unit_id)
            .collect::<HashSet<_>>();
        for p in &mut asm.parts {
            (p.recommended_process, p.options) = solid_ingest::assembly::quote_for_unit(
                &p.metrics,
                batch,
                p.steel_tool(),
                shared.contains(&p.unit_id),
            );
        }
        let part = asm
            .parts
            .iter_mut()
            .find(|p| p.part_id == part_id)
            .ok_or_else(|| format!("Part '{}' not found in loaded assembly", part_id))?;

        let mut dfm_flags = Vec::new();
        if !part.metrics.printable_solid() {
            part.options.clear();
            dfm_flags.push("网格需要修复。当前无法核价，请查看独立的方坯试算或补全厚度。".into());
        }
        if part.metrics.is_tiny_hardware {
            dfm_flags.push(format!(
                "小件候选 · 体积 {:.2} cm³，请核对采购规格或改为自制",
                part.metrics.volume_cm3
            ));
        }
        if part.metrics.overhang_ratio > 0.15 {
            dfm_flags.push(format!(
                "悬垂面占比 {:.1}%：FDM 切片将自动启用 Makepad Fab 支撑或建议旋转摆放",
                part.metrics.overhang_ratio * 100.0
            ));
        }
        if part.metrics.is_thin_shell {
            dfm_flags.push("大面积薄壳特征：注塑开模需校核拔模角 ≥1.5° 与浇口平衡".to_string());
        }
        let max_dim = part.metrics.bbox_size_mm[0]
            .max(part.metrics.bbox_size_mm[1])
            .max(part.metrics.bbox_size_mm[2]);
        if let Some(reason) = solid_moldflow::member::build_limit(part, ProcessKind::Fdm) {
            dfm_flags.push(format!(
                "最长边 {max_dim:.1} mm，{reason}。请拆分或更换工艺。"
            ));
        }
        if dfm_flags.is_empty() {
            dfm_flags.push("初步检查未见明显悬垂或超尺寸风险，仍需按工艺核验".to_string());
        }

        let part_clone = part.clone();
        let unit_id = part_clone.unit_id.clone();
        asm.recompute_rollup();
        let unit = asm
            .units
            .iter()
            .find(|u| u.unit_id == unit_id)
            .cloned()
            .ok_or_else(|| format!("Unit '{}' not found", unit_id))?;

        Ok((part_clone, unit, dfm_flags, batch))
    }

    /// Tool 37: `node_commit_decision` — Commit process decision on a part or entire atomic unit and rollup immediately.
    pub fn node_commit_decision(
        &mut self,
        part_id_opt: Option<&str>,
        unit_id_opt: Option<&str>,
        process: ProcessKind,
        material: Option<&str>,
        state: DecisionState,
    ) -> Result<(Vec<String>, Vec<ManufacturingUnit>, AssemblyRollup), String> {
        let asm = self
            .assembly
            .as_mut()
            .ok_or("No active assembly loaded; call cad_load_assembly first")?;

        if let Some(id) = material {
            let grade = solid_moldflow::mechanics::Materials::default().base(process)?;
            if solid_domain::materials::lookup_material_50(id)
                .is_none_or(|m| m.material_id != grade.material_id)
            {
                return Err(format!("This quote uses {}. Select another material in the engineering settings and reprice before committing.",grade.material_id));
            }
        }
        let members = match (part_id_opt, unit_id_opt) {
            (None, Some(uid)) => {
                let u = asm
                    .units
                    .iter()
                    .find(|u| u.unit_id == uid)
                    .ok_or("Unknown manufacturing unit")?;
                let rows = asm
                    .parts
                    .iter()
                    .filter(|p| p.unit_id == uid)
                    .collect::<Vec<_>>();
                if rows.len() != u.part_ids.len()
                    || rows.iter().any(|p| !u.part_ids.contains(&p.part_id))
                {
                    return Err("Inconsistent manufacturing unit".into());
                }
                rows
            }
            (Some(pid), None) => {
                let p = asm
                    .parts
                    .iter()
                    .find(|p| p.part_id == pid)
                    .ok_or("Unknown part")?;
                if asm
                    .units
                    .iter()
                    .any(|u| u.unit_id == p.unit_id && u.locked_indivisible)
                {
                    asm.parts
                        .iter()
                        .filter(|other| other.unit_id == p.unit_id)
                        .collect()
                } else {
                    if asm
                        .units
                        .iter()
                        .any(|u| u.unit_id == default_unit_id(process) && u.locked_indivisible)
                    {
                        return Err("Cannot add members to a locked manufacturing unit".into());
                    }
                    vec![p]
                }
            }
            _ => return Err("Select exactly one part or unit".into()),
        };
        solid_moldflow::member::check_assignment(&members, process)?;

        let mut updated = Vec::new();
        if let Some(uid) = unit_id_opt {
            if let Some(u) = asm.units.iter_mut().find(|u| u.unit_id == uid) {
                u.process = process;
                let pids = u.part_ids.clone();
                for p in &mut asm.parts {
                    if pids.contains(&p.part_id) || p.unit_id == uid {
                        p.assigned_process = process;
                        p.decision_state = state;
                        p.refresh_colors();
                        updated.push(p.part_id.clone());
                    }
                }
            } else {
                return Err(format!("Unit '{}' not found", uid));
            }
        } else if let Some(pid) = part_id_opt {
            let mut target_unit_locked = None;
            if let Some(p) = asm.parts.iter().find(|p| p.part_id == pid) {
                let old_unit_id = p.unit_id.clone();
                if let Some(u) = asm.units.iter().find(|u| u.unit_id == old_unit_id) {
                    if u.locked_indivisible {
                        target_unit_locked = Some(old_unit_id);
                    }
                }
            } else {
                return Err(format!("Part '{}' not found", pid));
            }

            if let Some(locked_uid) = target_unit_locked {
                // Locked atomic unit: apply process consistently to the indivisible unit!
                if let Some(u) = asm.units.iter_mut().find(|u| u.unit_id == locked_uid) {
                    u.process = process;
                }
                for p in &mut asm.parts {
                    if p.unit_id == locked_uid {
                        p.assigned_process = process;
                        p.decision_state = state;
                        p.refresh_colors();
                        updated.push(p.part_id.clone());
                    }
                }
            } else {
                // Unlocked part: move into matching default process unit cleanly.
                let new_uid = default_unit_id(process);
                if !asm.units.iter().any(|u| u.unit_id == new_uid) {
                    asm.units.push(ManufacturingUnit {
                        unit_id: new_uid.clone(),
                        display_name: default_unit_name(process).to_string(),
                        locked_indivisible: false,
                        process,
                        part_ids: Vec::new(),
                        committed_count: 0,
                        total_count: 0,
                        unit_cost_cny: 0.0,
                        tooling_cost_cny: 0.0,
                        deliverable_label: process.deliverable_label().to_string(),
                        deliverable_ready: false,
                    });
                }
                if let Some(p) = asm.parts.iter_mut().find(|p| p.part_id == pid) {
                    p.assigned_process = process;
                    p.decision_state = state;
                    p.unit_id = new_uid;
                    p.refresh_colors();
                    updated.push(p.part_id.clone());
                }
            }
        } else {
            return Err("Either 'part_id' or 'unit_id' is required".to_string());
        }

        asm.recompute_rollup();
        let units = asm.units.clone();
        let rollup = asm.rollup.clone();
        self.sync_assembly_to_project(&format!(
            "定型工艺 {} -> {} 件 (整机进度 {}%, TCO ¥{:.0})",
            process.display_zh(),
            updated.len(),
            rollup.progress_pct,
            rollup.total_unit_cost_cny
        ))?;
        Ok((updated, units, rollup))
    }
}
