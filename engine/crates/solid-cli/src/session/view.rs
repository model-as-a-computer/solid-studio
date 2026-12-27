use crate::EngineSession;
use solid_domain::{
    BubbleUpLedger, PartNode, Stage, ViewportControlState, ZoomBreadcrumb, ZoomLevel,
    ZoomScopeState,
};

impl EngineSession {
    /// ADR-09 Semantic Zoom navigation across `L0 -> L1 -> L2 -> L3` + per-level fullscreen focus.
    /// P1-17: Strictly validates `target_id` against the loaded assembly when an external assembly is active.
    pub fn zoom_navigate(
        &mut self,
        level: ZoomLevel,
        target_id: Option<&str>,
        fullscreen: bool,
        variant_id: Option<&str>,
    ) -> Result<ZoomScopeState, String> {
        let requested_target = target_id.map(str::trim).unwrap_or("");

        if let Some(ref asm) = self.assembly {
            // Grounded assembly zoom (zero hardcoded Adora Nano fallback!)
            let part_unit_cost = |p: &PartNode| -> f64 {
                p.options
                    .iter()
                    .find(|o| o.process == p.assigned_process)
                    .or_else(|| p.options.first())
                    .map(|o| o.unit_cost_cny)
                    .unwrap_or(0.0)
            };
            let (resolved_id, resolved_label, part_cost) = match level {
                ZoomLevel::L0System => (
                    asm.assembly_name.clone(),
                    asm.assembly_name.clone(),
                    asm.rollup.total_unit_cost_cny,
                ),
                ZoomLevel::L1Module | ZoomLevel::L2SubAssembly => {
                    if requested_target.is_empty() {
                        if let Some(u) = asm.units.first() {
                            (u.unit_id.clone(), u.display_name.clone(), u.unit_cost_cny)
                        } else {
                            (
                                asm.assembly_name.clone(),
                                asm.assembly_name.clone(),
                                asm.rollup.total_unit_cost_cny,
                            )
                        }
                    } else if let Some(u) = asm.units.iter().find(|u| u.unit_id == requested_target)
                    {
                        (u.unit_id.clone(), u.display_name.clone(), u.unit_cost_cny)
                    } else if let Some(p) = asm.parts.iter().find(|p| p.part_id == requested_target)
                    {
                        (p.part_id.clone(), p.display_name.clone(), part_unit_cost(p))
                    } else {
                        return Err(format!(
                            "E_PART_NOT_FOUND: Target '{}' not found in active assembly '{}'",
                            requested_target, asm.assembly_name
                        ));
                    }
                }
                ZoomLevel::L3Part => {
                    if requested_target.is_empty() {
                        let p = asm.parts.first().ok_or_else(|| {
                            "E_PART_NOT_FOUND: Active assembly has no parts".to_string()
                        })?;
                        (p.part_id.clone(), p.display_name.clone(), part_unit_cost(p))
                    } else if let Some(p) = asm.parts.iter().find(|p| p.part_id == requested_target)
                    {
                        (p.part_id.clone(), p.display_name.clone(), part_unit_cost(p))
                    } else {
                        return Err(format!(
                            "E_PART_NOT_FOUND: Part '{}' not found in active assembly '{}'",
                            requested_target, asm.assembly_name
                        ));
                    }
                }
            };

            let scope = ZoomScopeState {
                current_level: level,
                target_id: resolved_id.clone(),
                target_label: resolved_label.clone(),
                fullscreen,
                ghost_opacity: if level == ZoomLevel::L0System {
                    1.0
                } else {
                    0.15
                },
                breadcrumbs: vec![
                    ZoomBreadcrumb {
                        level: ZoomLevel::L0System,
                        target_id: asm.assembly_name.clone(),
                        label: asm.assembly_name.clone(),
                    },
                    ZoomBreadcrumb {
                        level,
                        target_id: resolved_id.clone(),
                        label: resolved_label.clone(),
                    },
                ],
                frozen_interfaces: Vec::new(),
                local_variants: Vec::new(),
                selected_variant_id: variant_id.unwrap_or("").to_string(),
                bubble_up_chain: BubbleUpLedger {
                    l3_part_name: resolved_label.clone(),
                    l3_part_cost_cny: part_cost,
                    l2_subassembly_name: resolved_label.clone(),
                    l2_per_side_cost_cny: part_cost,
                    l2_dual_arm_cost_cny: part_cost,
                    l1_module_name: asm.assembly_name.clone(),
                    l1_module_cost_cny: asm.rollup.total_unit_cost_cny,
                    l0_whole_robot_tco_cny: asm.rollup.total_unit_cost_cny,
                    delta_vs_baseline_plan_b_cny: 0.0,
                    symmetric_dual_arm: false,
                    reconciled: true,
                },
            };

            self.zoom_level = level;
            self.zoom_target_id = resolved_id;
            self.zoom_fullscreen = fullscreen;
            self.zoom_selected_variant = variant_id.map(|s| s.to_string());
            self.active_stage = Stage::Explore;
            self.sync_active_project_dirty(
                &format!(
                    "切换语义缩放视图 {} ({})",
                    level.code(),
                    self.zoom_target_id
                ),
                false,
            );
            return Ok(scope);
        }

        self.zoom_level = level;
        self.zoom_target_id = requested_target.to_string();
        self.zoom_fullscreen = fullscreen;
        self.zoom_selected_variant = variant_id.map(|s| s.to_string());
        self.active_stage = Stage::Explore;
        let scope = self.model.zoom_scope(
            self.zoom_level,
            &self.zoom_target_id,
            self.zoom_fullscreen,
            self.zoom_selected_variant.as_deref(),
        );
        self.zoom_target_id = scope.target_id.clone();
        self.sync_active_project_dirty(
            &format!(
                "切换语义缩放视图 {} ({})",
                level.code(),
                self.zoom_target_id
            ),
            false,
        );
        Ok(scope)
    }

    /// ADR-12 Tool 25: Synchronize interactive 3D viewport camera, projection, section plane,
    /// scalar field mode, playback ratio, and active gate candidate (persisting to active `.solidproj`).
    #[allow(clippy::too_many_arguments)]
    pub fn viewport_control(
        &mut self,
        camera_preset: Option<&str>,
        projection: Option<&str>,
        section_axis: Option<&str>,
        section_ratio: Option<f64>,
        field_mode: Option<&str>,
        playback_ratio: Option<f64>,
        candidate_id: Option<&str>,
    ) -> Result<ViewportControlState, String> {
        let mut next = self.viewport.clone();
        if let Some(cp) = camera_preset {
            let norm = cp.trim().to_ascii_lowercase();
            match norm.as_str() {
                "iso" | "front" | "side" | "top" | "back_wall" | "section_front" => {
                    next.camera_preset = norm;
                }
                _ => {
                    return Err(format!(
                        "Invalid camera_preset '{}'; expected iso|front|side|top|back_wall|section_front",
                        cp
                    ))
                }
            }
        }
        if let Some(pr) = projection {
            let norm = pr.trim().to_ascii_lowercase();
            match norm.as_str() {
                "perspective" | "ortho" => next.projection = norm,
                _ => {
                    return Err(format!(
                        "Invalid projection '{}'; expected perspective|ortho",
                        pr
                    ))
                }
            }
        }
        if let Some(ax) = section_axis {
            let norm = ax.trim().to_ascii_lowercase();
            match norm.as_str() {
                "none" | "x" | "y" | "z" => next.section_axis = norm,
                _ => {
                    return Err(format!(
                        "Invalid section_axis '{}'; expected none|x|y|z",
                        ax
                    ))
                }
            }
        }
        if let Some(sr) = section_ratio {
            if !(0.0..=1.0).contains(&sr) {
                return Err("section_ratio must be between 0 and 1".into());
            }
            next.section_ratio = sr;
        }
        if let Some(fm) = field_mode {
            let norm = fm.trim().to_ascii_lowercase();
            match norm.as_str() {
                "solid" | "section_fill" | "wavefront" | "temp" | "pressure" | "weld" => {
                    next.field_mode = norm;
                }
                _ => {
                    return Err(format!(
                        "Invalid field_mode '{}'; expected solid|section_fill|wavefront|temp|pressure|weld",
                        fm
                    ))
                }
            }
        }
        if let Some(pb) = playback_ratio {
            if !(0.0..=1.0).contains(&pb) {
                return Err("playback_ratio must be between 0 and 1".into());
            }
            next.playback_ratio = pb;
        }
        if let Some(cid) = candidate_id {
            let up = cid.trim().to_ascii_uppercase();
            match up.as_str() {
                "G0" | "G1" | "G2" | "G3" => next.candidate_id = up,
                _ => {
                    return Err(format!(
                        "Invalid candidate_id '{}'; expected G0|G1|G2|G3",
                        cid
                    ))
                }
            }
        }

        if self.projects.is_open() {
            let vp_json = serde_json::to_string_pretty(&next).map_err(|e| e.to_string())?;
            self.projects
                .fs_write("03_tune/viewport_state.json", &vp_json, Some("tune"))
                .map_err(|e| e.to_string())?;
            if let Some(manifest) = &mut self.projects.manifest {
                manifest
                    .ui_compat
                    .insert("reference_viewport".into(), serde_json::json!(&next));
            }
        }
        self.viewport = next;
        Ok(self.viewport.clone())
    }
}
