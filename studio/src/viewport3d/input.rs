//! Layer scrubbing, mesh picking and viewport events.

use super::*;

#[derive(serde::Serialize)]
pub(crate) struct PartHitTarget {
    pub part_id: String,
    pub x: f64,
    pub y: f64,
    pub ghosted: bool,
    pub hittable: bool,
}

impl SolidViewport3D {
    pub(crate) fn capture_part_targets(&self, blocked: &[[f64; 4]]) -> Vec<PartHitTarget> {
        let mut out = Vec::new();
        let rect = self.last_rect;
        if rect.size.x < 16.0 || rect.size.y < 16.0 {
            return out;
        }
        let aspect = (rect.size.x / rect.size.y) as f32;
        let view = self.display_view();
        let proj = self.display_projection(aspect);
        let in_blocked = |x: f64, y: f64| -> bool {
            blocked.iter().any(|&[bx, by, bw, bh]| {
                x >= bx - 3.0 && x <= bx + bw + 3.0 && y >= by - 3.0 && y <= by + bh + 3.0
            })
        };
        let in_rect = |x: f64, y: f64| -> bool {
            x >= rect.pos.x + 6.0
                && x <= rect.pos.x + rect.size.x - 6.0
                && y >= rect.pos.y + 6.0
                && y <= rect.pos.y + rect.size.y - 6.0
        };

        if self.scene_mode == SceneMode::AdaptUnit3D {
            for ug in &self.unit_group_parts {
                let off = ug.plate_offset;
                let mut found: Option<(f64, f64)> = None;
                let mut raw: Option<(f64, f64)> = None;
                let n = ug.tris_local.len();
                let step = (n / 36).max(1);
                for tri in ug.tris_local.iter().step_by(step) {
                    let c = [
                        (tri[0][0] + tri[1][0] + tri[2][0]) / 3.0 + off[0],
                        (tri[0][1] + tri[1][1] + tri[2][1]) / 3.0 + off[1],
                        (tri[0][2] + tri[1][2] + tri[2][2]) / 3.0 + off[2],
                    ];
                    if let Some((sx, sy, _)) = project_to_screen(c, &view, &proj, rect) {
                        let (fx, fy) = (sx as f64, sy as f64);
                        if in_rect(fx, fy) && !in_blocked(fx, fy) {
                            if raw.is_none() {
                                raw = Some((fx, fy));
                            }
                            if self
                                .pick_part(dvec2(fx, fy))
                                .is_some_and(|(hit, _)| hit == ug.part_id)
                            {
                                found = Some((fx, fy));
                                break;
                            }
                        }
                    }
                }
                let (x, y) = found.or(raw).unwrap_or((-1.0, -1.0));
                out.push(PartHitTarget {
                    part_id: ug.part_id.clone(),
                    x,
                    y,
                    ghosted: false,
                    hittable: found.is_some(),
                });
            }
            return out;
        }

        for part in &self.gpu_parts {
            let off = part.current_offset;
            let ghosted = self.ghosted(&part.part_id);
            let mut best_interior: Option<(f64, f64)> = None;
            let mut found: Option<(f64, f64)> = None;
            let mut raw: Option<(f64, f64)> = None;
            let n = part.tris_world.len();
            let step = (n / 72).max(1);
            let hits_part = |fx: f64, fy: f64| -> bool {
                in_rect(fx, fy)
                    && !in_blocked(fx, fy)
                    && self
                        .pick_part(dvec2(fx, fy))
                        .is_some_and(|(hit, _)| hit == part.part_id)
            };
            let is_interior = |fx: f64, fy: f64| -> bool {
                hits_part(fx, fy)
                    && hits_part(fx - 4.0, fy)
                    && hits_part(fx + 4.0, fy)
                    && hits_part(fx, fy - 4.0)
                    && hits_part(fx, fy + 4.0)
            };
            for tri in part.tris_world.iter().step_by(step) {
                let c = [
                    (tri[0][0] + tri[1][0] + tri[2][0]) / 3.0 + off[0],
                    (tri[0][1] + tri[1][1] + tri[2][1]) / 3.0 + off[1],
                    (tri[0][2] + tri[1][2] + tri[2][2]) / 3.0 + off[2],
                ];
                if let Some((sx, sy, _)) = project_to_screen(c, &view, &proj, rect) {
                    let (fx, fy) = (sx as f64, sy as f64);
                    if in_rect(fx, fy) && !in_blocked(fx, fy) {
                        if raw.is_none() {
                            raw = Some((fx, fy));
                        }
                        if is_interior(fx, fy) {
                            best_interior = Some((fx, fy));
                            break;
                        }
                        if found.is_none() && hits_part(fx, fy) {
                            found = Some((fx, fy));
                        }
                    }
                }
            }
            if best_interior.is_none() {
                let mid = [
                    (part.bbox_min[0] + part.bbox_max[0]) * 0.5 + off[0],
                    (part.bbox_min[1] + part.bbox_max[1]) * 0.5 + off[1],
                    (part.bbox_min[2] + part.bbox_max[2]) * 0.5 + off[2],
                ];
                if let Some((sx, sy, _)) = project_to_screen(mid, &view, &proj, rect) {
                    let (fx, fy) = (sx as f64, sy as f64);
                    if in_rect(fx, fy) && !in_blocked(fx, fy) {
                        if raw.is_none() {
                            raw = Some((fx, fy));
                        }
                        if is_interior(fx, fy) {
                            best_interior = Some((fx, fy));
                        } else if found.is_none() && hits_part(fx, fy) {
                            found = Some((fx, fy));
                        }
                    }
                }
            }
            let chosen = best_interior.or(found);
            let (x, y) = chosen.or(raw).unwrap_or((-1.0, -1.0));
            out.push(PartHitTarget {
                part_id: part.part_id.clone(),
                x,
                y,
                ghosted,
                hittable: chosen.is_some(),
            });
        }
        out
    }

    fn scrubber_ratio_from_y(&self, abs_y: f64) -> f32 {
        // The hit rectangle extends 8 px above and below the visible
        // rail. The drawn track is inset another 24 px at both ends.
        let track_top = self.scrubber_rect.pos.y + 32.0;
        let track_bot = self.scrubber_rect.pos.y + self.scrubber_rect.size.y - 32.0;
        let span = (track_bot - track_top).max(40.0);
        ((track_bot - abs_y) / span).clamp(0., 1.0) as f32
    }

    fn layer_from_scrubber_y(&self, abs_y: f64) -> u32 {
        let total = self.beads_data.as_ref().map_or(1, |b| b.layer_count.max(1));
        let ratio = self.scrubber_ratio_from_y(abs_y);
        1 + (ratio * (total - 1) as f32).round() as u32
    }

    pub(super) fn pick_part_and_hit_at(&self, abs: Vec2d) -> Option<(String, [f32; 3])> {
        let (part, point) = self.pick_part(abs)?;
        Some((part, point?))
    }

    pub(crate) fn pick_part_info(&self, abs: Vec2d) -> Option<(String, Option<[f32; 3]>)> {
        self.pick_part(abs)
    }

    fn pick_part(&self, abs: Vec2d) -> Option<(String, Option<[f32; 3]>)> {
        if !matches!(
            self.scene_mode,
            SceneMode::Assembly3D
                | SceneMode::AdaptUnit3D
                | SceneMode::DatumLock3D
                | SceneMode::PhysicalFit3D
        ) || self.last_rect.size.x < 4.0
        {
            return None;
        }
        let aspect = (self.last_rect.size.x / self.last_rect.size.y) as f32;
        let view = self.display_view();
        let proj = self.display_projection(aspect);
        let (ray_orig, ray_dir) = screen_ray(abs, self.last_rect, &view, &proj)?;

        let mut best_t = f32::INFINITY;
        let mut best_id: Option<String> = None;
        let mut ghost_t = f32::INFINITY;
        let mut ghost_id: Option<String> = None;
        let mut fallback_t = f32::INFINITY;
        let mut fallback_id: Option<String> = None;
        let clip = self.section_plane();
        let allow_ghost = self.can_pick_ghost();

        if self.scene_mode == SceneMode::AdaptUnit3D {
            for ug in &self.unit_group_parts {
                let off = ug.plate_offset;
                let pad = 0.025f32;
                let bmin = [
                    ug.bbox_min[0] + off[0] - pad,
                    ug.bbox_min[1] + off[1] - pad,
                    ug.bbox_min[2] + off[2] - pad,
                ];
                let bmax = [
                    ug.bbox_max[0] + off[0] + pad,
                    ug.bbox_max[1] + off[1] + pad,
                    ug.bbox_max[2] + off[2] + pad,
                ];
                let Some(t_box) = ray_aabb(ray_orig, ray_dir, bmin, bmax) else {
                    continue;
                };
                if ug.tris_local.is_empty() && t_box < fallback_t {
                    fallback_t = t_box;
                    fallback_id = Some(ug.part_id.clone());
                }
                if t_box >= best_t {
                    continue;
                }
                for tri in &ug.tris_local {
                    let p0 = [tri[0][0] + off[0], tri[0][1] + off[1], tri[0][2] + off[2]];
                    let p1 = [tri[1][0] + off[0], tri[1][1] + off[1], tri[1][2] + off[2]];
                    let p2 = [tri[2][0] + off[0], tri[2][1] + off[1], tri[2][2] + off[2]];
                    if let Some(t) = ray_triangle(ray_orig, ray_dir, p0, p1, p2) {
                        if t < best_t {
                            best_t = t;
                            best_id = Some(ug.part_id.clone());
                        }
                    }
                }
            }
            return Some((best_id.or(fallback_id)?, None));
        }

        for part in &self.gpu_parts {
            let is_ghost = self.ghosted(&part.part_id);
            if is_ghost && !allow_ghost {
                continue;
            }
            if self.scene_mode == SceneMode::Assembly3D
                && self.view_mode == PeelViewMode::Interior
                && part.is_outer_cover
            {
                continue;
            }
            let (ray_orig, ray_dir) = self.joint_ray(&part.part_id, ray_orig, ray_dir);
            let flex = if self.scene_mode == SceneMode::PhysicalFit3D {
                fit_view::active(part, &self.physical_fit)
            } else {
                None
            };
            let (lo, hi, tris) = if let Some(f) = flex {
                (f.lo, f.hi, &f.tris)
            } else {
                (part.bbox_min, part.bbox_max, &part.tris_world)
            };
            let off = part.current_offset;
            let pad = if part.is_tiny_hardware { 0.03 } else { 0.0 };
            let bmin = [
                lo[0] + off[0] - pad,
                lo[1] + off[1] - pad,
                lo[2] + off[2] - pad,
            ];
            let bmax = [
                hi[0] + off[0] + pad,
                hi[1] + off[1] + pad,
                hi[2] + off[2] + pad,
            ];
            let Some(t_box) = ray_aabb(ray_orig, ray_dir, bmin, bmax) else {
                continue;
            };
            if !is_ghost && tris.is_empty() && t_box < fallback_t {
                fallback_t = t_box;
                fallback_id = Some(part.part_id.clone());
            }
            let cur_best = if is_ghost { ghost_t } else { best_t };
            if t_box >= cur_best {
                continue;
            }
            for tri in tris {
                let p0 = [tri[0][0] + off[0], tri[0][1] + off[1], tri[0][2] + off[2]];
                let p1 = [tri[1][0] + off[0], tri[1][1] + off[1], tri[1][2] + off[2]];
                let p2 = [tri[2][0] + off[0], tri[2][1] + off[1], tri[2][2] + off[2]];
                if let Some(t) = ray_triangle(ray_orig, ray_dir, p0, p1, p2) {
                    let limit = if is_ghost { ghost_t } else { best_t };
                    if t < limit
                        && !clip.is_some_and(|p| {
                            p.clipped(std::array::from_fn(|i| ray_orig[i] + ray_dir[i] * t))
                        })
                    {
                        if is_ghost {
                            ghost_t = t;
                            ghost_id = Some(part.part_id.clone());
                        } else {
                            best_t = t;
                            best_id = Some(part.part_id.clone());
                        }
                    }
                }
            }
        }
        let Some(id) = best_id else {
            if let Some(gid) = ghost_id {
                return Some((gid, None));
            }
            if clip.is_some() || self.painting() || self.scene_mode == SceneMode::PhysicalFit3D {
                return None;
            }
            // Only placeholders may use their bounds. A ray through a hole
            // in a real mesh must not select it or open its surface menu.
            return Some((fallback_id?, None));
        };
        let point = if matches!(
            self.scene_mode,
            SceneMode::Assembly3D | SceneMode::DatumLock3D
        ) {
            let off = self
                .gpu_parts
                .iter()
                .find(|p| p.part_id == id)?
                .current_offset;
            let p: [f32; 3] = std::array::from_fn(|i| {
                (ray_orig[i] + ray_dir[i] * best_t - off[i]) / self.assembly_scale
            });
            let c = self.assembly_center_mm;
            Some([c[0] + p[0], c[1] - p[2], c[2] + p[1]])
        } else {
            Some(std::array::from_fn(|i| ray_orig[i] + ray_dir[i] * best_t))
        };
        Some((id, point))
    }
}

impl Widget for SolidViewport3D {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        if rect.size.x < 4.0 || rect.size.y < 4.0 {
            return DrawStep::done();
        }
        self.last_rect = rect;

        let aspect = (rect.size.x / rect.size.y) as f32;
        let view = self.display_view();
        let proj = self.display_projection(aspect);
        self.pass.set_camera(cx, view, proj);

        cx.make_child_pass(&self.pass);
        cx.begin_pass(&self.pass, None);
        self.draw_list.begin_always(cx);
        self.draw_scene(cx);
        self.draw_list.end(cx);
        cx.end_pass(&self.pass);

        self.draw_image
            .draw_vars
            .set_texture(0, &self.color_texture);
        self.draw_image.draw_abs(cx, rect);
        self.area = self.draw_image.area();
        cx.set_pass_area(&self.pass, self.area);

        if self.recording.is_some() {
            self.draw_recording_marks(cx, rect, &view, &proj);
        } else {
            self.draw_2d_overlay(cx, rect, &view, &proj);
            self.draw_prompt_link(cx, rect);
            self.draw_cube(cx);
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(fe) | Hit::FingerHoverOver(fe) => {
                cx.set_cursor(if self.cube_hit(fe.abs).is_some() {
                    MouseCursor::Hand
                } else {
                    MouseCursor::Grab
                });
            }
            Hit::FingerDown(fe) => {
                self.cam_animating = false;
                self.down_pos = fe.abs;
                self.last_pos = fe.abs;
                self.down_tap_count = fe.tap_count;
                if fe.modifiers.shift && self.subsystem_selection.is_some()
                    && self.scene_mode == SceneMode::Assembly3D && !self.source_only {
                    self.drag_mode = DragMode::SubBox;
                    self.area.redraw(cx);
                    return;
                }
                if !fe.modifiers.shift
                    && !fe.device.mouse_button().is_some_and(|b| b.is_secondary())
                {
                    if let Some(view) = self.cube_hit(fe.abs) {
                        self.drag_mode = DragMode::Cube(view);
                        return;
                    }
                }
                if !fe.modifiers.shift
                    && !fe.device.mouse_button().is_some_and(|b| b.is_secondary())
                    && self.motion_down(cx, fe.abs)
                {
                    return;
                }
                if let Some(gate) = self.gate_near(fe.abs) {
                    self.drag_mode = DragMode::Gate(gate);
                    cx.set_cursor(MouseCursor::Move);
                    return;
                }
                if self.scene_mode == SceneMode::FabBeads3D
                    && self.beads_data.is_some()
                    && self.bay_report.is_none()
                    && self.scrubber_rect.contains(fe.abs)
                {
                    self.drag_mode = DragMode::LayerScrub;
                    let layer = self.layer_from_scrubber_y(fe.abs.y);
                    self.active_layer = layer;
                    self.beads_dirty = true;
                    cx.widget_action(
                        self.widget_uid(),
                        Viewport3DAction::BeadLayerChanged { layer },
                    );
                    cx.set_cursor(MouseCursor::NsResize);
                    self.area.redraw(cx);
                    return;
                }
                if self.scene_mode == SceneMode::Sla3D && self.scrubber_rect.contains(fe.abs) {
                    self.drag_mode = DragMode::LayerScrub;
                    let t = self.scrubber_ratio_from_y(fe.abs.y);
                    self.sla_state.phase_t = t;
                    cx.widget_action(self.widget_uid(), Viewport3DAction::SlaLayerChanged { t });
                    cx.set_cursor(MouseCursor::NsResize);
                    self.area.redraw(cx);
                    return;
                }
                if fe.modifiers.shift || fe.device.mouse_button().is_some_and(|b| b.is_secondary())
                {
                    self.drag_mode = DragMode::Pan;
                    cx.set_cursor(MouseCursor::Move);
                } else {
                    self.drag_mode = DragMode::Orbit;
                    cx.set_cursor(MouseCursor::Grabbing);
                }
            }
            Hit::FingerMove(fe) => {
                let dx = (fe.abs.x - self.last_pos.x) as f32;
                let dy = (fe.abs.y - self.last_pos.y) as f32;
                self.last_pos = fe.abs;
                match self.drag_mode {
                    DragMode::SubBox => self.area.redraw(cx),
                    DragMode::MotionTrack | DragMode::Joint(_) | DragMode::Snap(_, _) => {
                        self.motion_drag(cx, fe.abs)
                    }
                    DragMode::Gate(gate) => self.emit_gate(cx, gate, fe.abs, false),
                    DragMode::Orbit => {
                        self.cam.yaw -= dx * 0.0085;
                        self.cam.pitch = if self.scene_mode == SceneMode::Assembly3D {
                            let limit = std::f32::consts::FRAC_PI_2;
                            (self.cam.pitch + dy * 0.0085).clamp(-limit, limit)
                        } else {
                            (self.cam.pitch + dy * 0.0085).clamp(-1.35, 1.38)
                        };
                        cx.widget_action(
                            self.widget_uid(),
                            Viewport3DAction::CameraChanged {
                                yaw: self.cam.yaw,
                                pitch: self.cam.pitch,
                                distance: self.cam.distance,
                                pan_x: self.cam.pan_x,
                                pan_y: self.cam.pan_y,
                            },
                        );
                        self.area.redraw(cx);
                    }
                    DragMode::Pan => {
                        let unit = if self.scene_mode == SceneMode::Assembly3D {
                            let size = self.last_rect.size;
                            self.cam.distance * 2. * 18_f32.to_radians().tan()
                                / size.x.min(size.y).max(1.) as f32
                        } else {
                            0.004
                        };
                        self.cam.pan_x = (self.cam.pan_x - dx * unit).clamp(-2.0, 2.0);
                        self.cam.pan_y = (self.cam.pan_y + dy * unit).clamp(-1.5, 1.5);
                        cx.widget_action(
                            self.widget_uid(),
                            Viewport3DAction::CameraChanged {
                                yaw: self.cam.yaw,
                                pitch: self.cam.pitch,
                                distance: self.cam.distance,
                                pan_x: self.cam.pan_x,
                                pan_y: self.cam.pan_y,
                            },
                        );
                        self.area.redraw(cx);
                    }
                    DragMode::LayerScrub => {
                        if self.scene_mode == SceneMode::Sla3D {
                            let t = self.scrubber_ratio_from_y(fe.abs.y);
                            if (t - self.sla_state.phase_t).abs() > f32::EPSILON {
                                self.sla_state.phase_t = t;
                                cx.widget_action(
                                    self.widget_uid(),
                                    Viewport3DAction::SlaLayerChanged { t },
                                );
                                self.area.redraw(cx);
                            }
                        } else {
                            let layer = self.layer_from_scrubber_y(fe.abs.y);
                            if layer != self.active_layer {
                                self.active_layer = layer;
                                self.beads_dirty = true;
                                cx.widget_action(
                                    self.widget_uid(),
                                    Viewport3DAction::BeadLayerChanged { layer },
                                );
                                self.area.redraw(cx);
                            }
                        }
                    }
                    DragMode::None | DragMode::Cube(_) => {}
                }
            }
            Hit::FingerUp(fe) => {
                let moved = ((fe.abs.x - self.down_pos.x).powi(2)
                    + (fe.abs.y - self.down_pos.y).powi(2))
                .sqrt();
                if self.drag_mode == DragMode::SubBox {
                    if moved < 5. {
                        self.drag_mode = DragMode::Orbit;
                    } else {
                        let rect = self.last_rect;
                        let view = self.display_view();
                        let proj = self.display_projection((rect.size.x / rect.size.y.max(1.)) as f32);
                        let a = self.down_pos;
                        let b = fe.abs;
                        let ids = self.gpu_parts.iter().filter_map(|p| {
                            if self.ghosted(&p.part_id) || self.view_mode == PeelViewMode::Interior && p.is_outer_cover {
                                return None;
                            }
                            let point = Self::transformed_centroid(p, &self.part_kinematic_mats);
                            let (x,y,_) = project_to_screen(point, &view, &proj, rect)?;
                            ((a.x.min(b.x)..=a.x.max(b.x)).contains(&(x as f64))
                                && (a.y.min(b.y)..=a.y.max(b.y)).contains(&(y as f64)))
                                .then(|| p.part_id.clone())
                        }).collect();
                        cx.widget_action(self.widget_uid(), Viewport3DAction::SubsystemBox(ids));
                    }
                    self.area.redraw(cx);
                }
                if self.scene_mode == SceneMode::WallSizing3D
                    && self.wall_picker.is_some()
                    && moved < 8.
                {
                    let hit = self.pick_wall(fe.abs);
                    cx.widget_action(
                        self.widget_uid(),
                        Viewport3DAction::WallPicked {
                            part: self.wall_sizing.part_id.clone(),
                            hit,
                        },
                    );
                }
                if let DragMode::Cube(view) = self.drag_mode {
                    if self.cube_hit(fe.abs) == Some(view) {
                        cx.widget_action(self.widget_uid(), Viewport3DAction::CameraView(view));
                    }
                }
                if matches!(
                    self.drag_mode,
                    DragMode::MotionTrack | DragMode::Joint(_) | DragMode::Snap(_, _)
                ) {
                    self.motion_drag(cx, fe.abs);
                }
                if let DragMode::Gate(gate) = self.drag_mode {
                    self.emit_gate(cx, gate, fe.abs, true);
                }
                if self.drag_mode == DragMode::Orbit
                    && !(self.scene_mode == SceneMode::Assembly3D && self.source_only)
                    && moved < 12.0
                    && matches!(
                        self.scene_mode,
                        SceneMode::Assembly3D
                            | SceneMode::AdaptUnit3D
                            | SceneMode::DatumLock3D
                            | SceneMode::PhysicalFit3D
                    )
                {
                    if let Some((pid, hit_world)) = self.pick_part(fe.abs) {
                        if let (true, Some(point)) = (self.painting(), hit_world) {
                            cx.widget_action(
                                self.widget_uid(),
                                Viewport3DAction::SpatialPinDropped {
                                    part_id: pid,
                                    world_pos: point,
                                },
                            );
                        } else if !self.painting() {
                            let now = Cx::monotonic_now();
                            let dist_last = ((fe.abs.x - self.last_click_pos.x).powi(2)
                                + (fe.abs.y - self.last_click_pos.y).powi(2))
                            .sqrt();
                            let within_window = (now - self.last_click_time) < 0.60;
                            let dbl = (within_window
                                && (pid == self.last_click_part || dist_last < 16.0))
                                || self.down_tap_count >= 2
                                || fe.tap_count >= 2;
                            if dbl {
                                self.last_click_time = 0.0;
                                self.last_click_part.clear();
                            } else {
                                self.last_click_part = pid.clone();
                                self.last_click_time = now;
                                self.last_click_pos = fe.abs;
                            }
                            cx.widget_action(
                                self.widget_uid(),
                                Viewport3DAction::PartClicked {
                                    part_id: pid,
                                    double_click: dbl,
                                    surface_mm: hit_world,
                                },
                            );
                        }
                    }
                }
                self.drag_mode = DragMode::None;
                cx.set_cursor(MouseCursor::Grab);
            }
            Hit::FingerScroll(fe) if fe.scroll.y != 0.0 => {
                self.cam_animating = false;
                let factor = if fe.scroll.y > 0.0 { 1.08 } else { 1.0 / 1.08 };
                self.cam.distance = (self.cam.distance * factor).clamp(1.6, 12.0);
                cx.widget_action(
                    self.widget_uid(),
                    Viewport3DAction::CameraChanged {
                        yaw: self.cam.yaw,
                        pitch: self.cam.pitch,
                        distance: self.cam.distance,
                        pan_x: self.cam.pan_x,
                        pan_y: self.cam.pan_y,
                    },
                );
                self.area.redraw(cx);
            }
            _ => {}
        }
    }
}
