//! Assembly upload, component focus, picking overlays and group selection.
use super::*;

impl SolidViewport3D {
    pub fn set_interference_parts(&mut self, parts: &std::collections::BTreeSet<String>) {
        self.interference_parts = parts.clone();
    }

    pub fn set_kinematic_transforms(
        &mut self,
        mats: std::collections::HashMap<String, [f32; 16]>,
        badge: Option<(String, String)>,
    ) {
        self.part_kinematic_mats.clear();
        for (pid, arr) in mats {
            self.part_kinematic_mats.insert(pid, Mat4f { v: arr });
        }
        self.kinematic_badge = badge;
    }

    pub fn set_phase8_overlays(
        &mut self,
        ruler: crate::state::phase8::Ruler3dOverlay,
        pose_fea_badge: Option<(String, String)>,
        hardware_stream_badge: Option<(String, String)>,
    ) {
        self.ruler_3d = ruler;
        self.pose_fea_badge = pose_fea_badge;
        self.hardware_stream_badge = hardware_stream_badge;
    }

    /// Synchronize multi-part `Assembly3D` (`1 Import` / `2 Allocate`).
    #[allow(clippy::too_many_arguments)]
    pub fn sync_assembly(
        &mut self,
        cx: &mut Cx,
        graph: &AssemblyGraph,
        fea: &FeaAssemblySummary,
        selected_part_id: &str,
        allocate_mode: bool,
        cam_yaw: f32,
        cam_pitch: f32,
        cam_dist: f32,
        cam_pan_x: f32,
        cam_pan_y: f32,
        section: crate::model::Section,
        snap_peel_instant: bool,
    ) {
        self.scene_mode = SceneMode::Assembly3D;
        self.assembly_projection = None;
        self.source_only = false;
        self.allocate_mode = allocate_mode;
        self.fea_summary = fea.clone();
        self.cam.yaw = cam_yaw;
        self.cam.pitch = cam_pitch;
        self.cam.distance = cam_dist;
        self.cam.pan_x = cam_pan_x;
        self.cam.pan_y = cam_pan_y;
        self.selected_part_id = selected_part_id.to_string();
        self.view_mode = graph.view_mode;
        self.color_mode = graph.color_mode;
        self.peel_factor = graph.peel_factor;
        self.section = section;

        // Build Top-2 Pareto cost callout metadata dynamically in `2 Allocate` mode
        self.top_pareto_callouts.clear();
        if allocate_mode && graph.invalid_solids() == 0 {
            let sorted = graph.units_sorted_by_cost();
            for (rank, (_, u, pct)) in sorted.iter().take(2).enumerate() {
                let title = format!("● Top {} · 占 {}%: {}", rank + 1, pct, truncate_cn(&u.display_name, 10));
                let sub = format!(
                    "{} · {} 件 · 单台 ¥{}",
                    u.process.display_label(),
                    u.total_count,
                    crate::model::format_cny(u.unit_cost_cny)
                );
                self.top_pareto_callouts.push((
                    u.unit_id.clone(),
                    title,
                    sub,
                    u.process.hex_u32(),
                ));
            }
        }

        let sig = format!(
            "{}:{}:{}",
            graph.source_path,
            graph.parts.len(),
            graph.parts.iter().map(|p|p.meshbin_path.as_str()).collect::<Vec<_>>().join("|")
        );
        if self.loaded_assembly_sig != sig {
            self.section_cache=Default::default();
            self.upload_assembly_meshes(cx, graph);
            self.loaded_assembly_sig = sig;
        }

        let ab_span = (graph.bbox_max_mm[0] - graph.bbox_min_mm[0])
            .max(graph.bbox_max_mm[1] - graph.bbox_min_mm[1])
            .max(graph.bbox_max_mm[2] - graph.bbox_min_mm[2])
            .max(10.0);
        let scale = 2.85 / ab_span;

        for gpu in &mut self.gpu_parts {
            if let Some(node) = graph.parts.iter().find(|p| p.part_id == gpu.part_id) {
                gpu.unit_id = node.unit_id.clone();
                gpu.color_rgba = match graph.color_mode {
                    ColorCodeMode::Process => node.rgba_process,
                    ColorCodeMode::Progress => node.rgba_progress,
                    ColorCodeMode::Material => node.rgba_material,
                    ColorCodeMode::CostHeatmap => graph.part_cost_heatmap_rgba(node),
                    ColorCodeMode::StressHeatmap => [0.42, 0.45, 0.51, 1.0],
                };
                if let Some(fs) = fea.parts.get(&node.part_id) {
                    gpu.fea_stress_ratio = fs.stress_ratio;
                    gpu.fea_fos = fs.min_fos;
                    gpu.fea_sigma_mpa = fs.governing_stress_mpa;
                } else {
                    gpu.fea_stress_ratio = 0.0;
                    gpu.fea_fos = 0.0;
                    gpu.fea_sigma_mpa = 0.0;
                }
                gpu.peeled = node.peeled;
                gpu.is_outer_cover = node.metrics.is_outer_cover;
                gpu.unit_locked = graph
                    .units
                    .iter()
                    .find(|u| u.unit_id == node.unit_id)
                    .is_some_and(|u| u.locked_indivisible);

                let pv = [
                    node.peel_vector_mm[0] * scale,
                    node.peel_vector_mm[2] * scale,
                    -node.peel_vector_mm[1] * scale,
                ];
                gpu.peel_vec_world = pv;

                let mult = match graph.view_mode {
                    PeelViewMode::Peel => {
                        let base = graph.peel_factor.clamp(0.0, 1.0);
                        if node.peeled {
                            (base * 1.15).max(0.55)
                        } else {
                            base
                        }
                    }
                    PeelViewMode::Full | PeelViewMode::Interior | PeelViewMode::Section => 0.0,
                };
                gpu.target_offset = [pv[0] * mult, pv[1] * mult, pv[2] * mult];
                if snap_peel_instant {
                    gpu.current_offset = gpu.target_offset;
                }
            }
        }
        self.area.redraw(cx);
    }

    /// Smoothly fly the 3D camera to focus on a specific part (triggered by Octos optimization / hotspot fix).
    pub fn focus_on_part(&mut self, cx: &mut Cx, part_id: &str) {
        self.selected_part_id = part_id.to_string();
        if self.scene_mode == SceneMode::Assembly3D {
            if let Some(p) = self.gpu_parts.iter().find(|g| g.part_id == part_id) {
                let c = [
                    p.centroid_world[0] + p.current_offset[0],
                    p.centroid_world[1] + p.current_offset[1],
                    p.centroid_world[2] + p.current_offset[2],
                ];
                let desired_yaw = if c[0] >= 0.0 { -0.48 } else { 0.42 };
                self.cam_target = OrbitCam {
                    yaw: desired_yaw,
                    pitch: 0.36,
                    distance: 5.25,
                    pan_x: (c[0] * 0.45).clamp(-1.2, 1.2),
                    pan_y: (c[1] * 0.45).clamp(-0.9, 1.1),
                };
                self.cam_animating = true;
                self.area.redraw(cx);
            }
        }
    }

    /// Render ALL parts of an indivisible manufacturing unit arranged cleanly on a single build plate / mold bolster!
    #[allow(clippy::too_many_arguments)]
    pub fn sync_adapt_unit_group(
        &mut self,
        cx: &mut Cx,
        unit_id: &str,
        unit_name: &str,
        process_label: &str,
        summary_line: &str,
        cost_line: &str,
        selected_part_id: &str,
        parts: &[&crate::model::PartNode],
        yaw: f32,
        pitch: f32,
        distance: f32,
        pan_x: f32,
        pan_y: f32,
    ) {
        self.scene_mode = SceneMode::AdaptUnit3D;
        self.cam = OrbitCam {
            yaw,
            pitch,
            distance,
            pan_x,
            pan_y,
        };
        self.selected_part_id = selected_part_id.to_string();
        self.unit_group_name = unit_name.to_string();
        self.unit_group_process_label = process_label.to_string();
        self.unit_group_summary_line = summary_line.to_string();
        self.unit_group_cost_line = cost_line.to_string();

        let mut sig = format!("{unit_id}:{}:{process_label}", parts.len());
        for p in parts.iter().take(16) {
            sig.push('|');
            sig.push_str(&p.part_id);
        }
        if self.unit_group_sig != sig {
            self.unit_group_parts.clear();
            let shown: Vec<&crate::model::PartNode> = parts.iter().copied().take(16).collect();
            let n = shown.len().max(1);
            let cols = (n as f32).sqrt().ceil() as usize;
            let rows = n.div_ceil(cols);
            let cell = (3.40 / (cols.max(rows) as f32)).clamp(0.72, 1.55);
            let part_fit = cell * 0.78;

            for (idx, p) in shown.iter().enumerate() {
                let Some(orig) = TriMesh::read_meshbin(Path::new(&p.meshbin_path)) else {
                    continue;
                };
                let (olo, ohi) = orig.bbox();
                let ocx = 0.5 * (olo[0] + ohi[0]);
                let ocy = 0.5 * (olo[1] + ohi[1]);
                let oz0 = olo[2];
                let sx = (ohi[0] - olo[0]).max(1.0);
                let sy = (ohi[1] - olo[1]).max(1.0);
                let sz = (ohi[2] - olo[2]).max(0.5);
                let span = sx.max(sy).max(sz).max(4.0);
                let s = part_fit / span;

                let mut verts = Vec::with_capacity(orig.positions.len() * 8);
                let mut local_pts: Vec<[f32; 3]> = Vec::with_capacity(orig.positions.len());
                let mut lo = [f32::INFINITY; 3];
                let mut hi = [f32::NEG_INFINITY; 3];
                let mut max_y = 0.2f32;
                for (vi, &pt) in orig.positions.iter().enumerate() {
                    let wx = (pt[0] - ocx) * s;
                    let wy = (pt[2] - oz0) * s;
                    let wz = -(pt[1] - ocy) * s;
                    lo[0] = lo[0].min(wx);
                    lo[1] = lo[1].min(wy);
                    lo[2] = lo[2].min(wz);
                    hi[0] = hi[0].max(wx);
                    hi[1] = hi[1].max(wy);
                    hi[2] = hi[2].max(wz);
                    max_y = max_y.max(wy);
                    local_pts.push([wx, wy, wz]);
                    let nrm = orig.normals.get(vi).copied().unwrap_or([0.0, 0.0, 1.0]);
                    verts.extend_from_slice(&[wx, wy, wz, 0.0, nrm[0], nrm[2], -nrm[1], 0.0]);
                }
                if !lo[0].is_finite() {
                    lo = [-0.2, 0.0, -0.2];
                    hi = [0.2, 0.2, 0.2];
                }
                let tri_total = orig.indices.len() / 3;
                let step = (tri_total / 1600).max(1);
                let mut tris_local = Vec::with_capacity(tri_total.min(1600));
                for (ti, tri_idx) in orig.indices.as_chunks::<3>().0.iter().enumerate() {
                    if ti % step != 0 {
                        continue;
                    }
                    let (i0, i1, i2) = (tri_idx[0] as usize, tri_idx[1] as usize, tri_idx[2] as usize);
                    if i0 < local_pts.len() && i1 < local_pts.len() && i2 < local_pts.len() {
                        tris_local.push([local_pts[i0], local_pts[i1], local_pts[i2]]);
                    }
                }
                let geom = Geometry::new(cx);
                geom.update(cx, orig.indices, verts);

                let c = idx % cols;
                let r = idx / cols;
                let ox = (c as f32 - (cols as f32 - 1.0) * 0.5) * cell;
                let oz = (r as f32 - (rows as f32 - 1.0) * 0.5) * cell;
                self.unit_group_parts.push(UnitGroupPart {
                    part_id: p.part_id.clone(),
                    display_name: p.display_name.clone(),
                    geom,
                    plate_offset: [ox, 0.015, oz],
                    top_y: max_y + 0.02,
                    bbox_min: lo,
                    bbox_max: hi,
                    tris_local,
                    color_rgba: p.assigned_process.rgba(),
                });
            }
            self.unit_group_sig = sig;
        } else {
            // Keep colors synced live when process changes
            for ug in &mut self.unit_group_parts {
                if let Some(p) = parts.iter().find(|p| p.part_id == ug.part_id) {
                    ug.color_rgba = p.assigned_process.rgba();
                }
            }
        }
        self.area.redraw(cx);
    }

    pub fn step_peel_animation(&mut self, cx: &mut Cx) -> bool {
        let mut moving = self.zoom_step();
        if self.cam_animating {
            let mut cam_delta = 0.0f32;
            let k = 0.16f32;
            let dyaw = self.cam_target.yaw - self.cam.yaw;
            let dpitch = self.cam_target.pitch - self.cam.pitch;
            let ddist = self.cam_target.distance - self.cam.distance;
            let dpx = self.cam_target.pan_x - self.cam.pan_x;
            let dpy = self.cam_target.pan_y - self.cam.pan_y;
            cam_delta = cam_delta
                .max(dyaw.abs())
                .max(dpitch.abs())
                .max(ddist.abs())
                .max(dpx.abs())
                .max(dpy.abs());
            if cam_delta > 0.004 {
                self.cam.yaw += dyaw * k;
                self.cam.pitch += dpitch * k;
                self.cam.distance += ddist * k;
                self.cam.pan_x += dpx * k;
                self.cam.pan_y += dpy * k;
                moving = true;
            } else {
                self.cam = self.cam_target;
                self.cam_animating = false;
                moving=true;
            }
        }
        if self.scene_mode == SceneMode::Assembly3D {
            for gpu in &mut self.gpu_parts {
                for a in 0..3 {
                    let diff = gpu.target_offset[a] - gpu.current_offset[a];
                    if diff.abs() > 0.002 {
                        gpu.current_offset[a] += diff * 0.24;
                        moving = true;
                    } else if diff!=0. {
                        moving=true;
                        gpu.current_offset[a] = gpu.target_offset[a];
                    }
                }
            }
        }
        if moving {
            self.area.redraw(cx);
        }
        moving
    }

    pub(super) fn upload_assembly_meshes(&mut self, cx: &mut Cx, graph: &AssemblyGraph) {
        self.gpu_parts.clear();
        let ab_center = [
            0.5 * (graph.bbox_min_mm[0] + graph.bbox_max_mm[0]),
            0.5 * (graph.bbox_min_mm[1] + graph.bbox_max_mm[1]),
            0.5 * (graph.bbox_min_mm[2] + graph.bbox_max_mm[2]),
        ];
        let ab_span = (graph.bbox_max_mm[0] - graph.bbox_min_mm[0])
            .max(graph.bbox_max_mm[1] - graph.bbox_min_mm[1])
            .max(graph.bbox_max_mm[2] - graph.bbox_min_mm[2])
            .max(10.0);
        let scale = 2.85 / ab_span;
        self.assembly_center_mm = ab_center;
        self.assembly_scale = scale;

        let map_pt = |p: [f32; 3]| -> [f32; 3] {
            [
                (p[0] - ab_center[0]) * scale,
                (p[2] - ab_center[2]) * scale,
                -(p[1] - ab_center[1]) * scale,
            ]
        };
        let map_dir = |n: [f32; 3]| -> [f32; 3] { [n[0], n[2], -n[1]] };

        for node in &graph.parts {
            let Some(mesh) = TriMesh::read_meshbin(Path::new(&node.meshbin_path)) else {
                continue;
            };
            let mut verts = Vec::with_capacity(mesh.positions.len() * 8);
            let mut w_positions = Vec::with_capacity(mesh.positions.len());
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            for &p in &mesh.positions {
                let wp = map_pt(p);
                for a in 0..3 {
                    lo[a] = lo[a].min(wp[a]);
                    hi[a] = hi[a].max(wp[a]);
                }
                w_positions.push(wp);
            }
            for (i, &wp) in w_positions.iter().enumerate() {
                let wn = map_dir(mesh.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]));
                verts.extend_from_slice(&[wp[0], wp[1], wp[2], 0.0, wn[0], wn[1], wn[2], 0.0]);
            }

            let n_tris = mesh.indices.len() / 3;
            let mut pick_tris = Vec::with_capacity(n_tris);
            for ti in 0..n_tris {
                let i0 = mesh.indices[ti * 3] as usize;
                let i1 = mesh.indices[ti * 3 + 1] as usize;
                let i2 = mesh.indices[ti * 3 + 2] as usize;
                if i0 < w_positions.len() && i1 < w_positions.len() && i2 < w_positions.len() {
                    pick_tris.push([w_positions[i0], w_positions[i1], w_positions[i2]]);
                }
            }

            let geom = Geometry::new(cx);
            geom.update(cx, mesh.indices, verts);
            let cw = map_pt(node.metrics.centroid_mm);

            self.gpu_parts.push(GpuPartMesh {
                part_id: node.part_id.clone(),
                display_name: node.display_name.clone(),
                unit_id: node.unit_id.clone(),
                geom,
                tris_world: pick_tris,
                flex:None,
                finish:None,
                bbox_min: lo,
                bbox_max: hi,
                centroid_world: cw,
                peel_vec_world: [0.0; 3],
                current_offset: [0.0; 3],
                target_offset: [0.0; 3],
                color_rgba: node.rgba_process,
                is_outer_cover: node.metrics.is_outer_cover,
                is_tiny_hardware: node.is_purchased(),
                peeled: node.peeled,
                unit_locked: false,
                fea_stress_ratio: 0.15,
                fea_fos: 5.0,
                fea_sigma_mpa: 5.0,
            });
        }
    }

    pub(super) fn draw_adapt_unit_scene(&mut self, cx: &mut Cx2d) {
        if let Some(bed) = &self.pei_bed_geom {
            self.draw_solid.model = Mat4f::identity();
            self.draw_solid.u_color = vec4(0.16, 0.18, 0.22, 1.0);
            self.draw_solid.u_flags = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, bed);
        }
        for ug in &self.unit_group_parts {
            let sel = if ug.part_id == self.selected_part_id {
                1.0
            } else {
                0.0
            };
            self.draw_solid.model = mat4_translate(
                ug.plate_offset[0],
                ug.plate_offset[1],
                ug.plate_offset[2],
            );
            self.draw_solid.u_color = vec4(
                ug.color_rgba[0],
                ug.color_rgba[1],
                ug.color_rgba[2],
                1.0,
            );
            self.draw_solid.u_flags = vec4(0.0, sel, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, &ug.geom);
        }
    }

    #[inline]
    fn part_model_matrix(&self, part: &GpuPartMesh) -> Mat4f {
        let trans = Mat4f::translation(vec3(
            part.current_offset[0],
            part.current_offset[1],
            part.current_offset[2],
        ));
        if let Some(km) = self.part_kinematic_mats.get(&part.part_id) {
            mat4_mul(&trans, km)
        } else {
            trans
        }
    }

    #[inline]
    pub(super) fn transformed_centroid(
        part: &GpuPartMesh,
        kmats: &std::collections::HashMap<String, Mat4f>,
    ) -> [f32; 3] {
        let c = part.centroid_world;
        let base = if let Some(km) = kmats.get(&part.part_id) {
            let m = &km.v; // column-major 4x4
            [
                m[0] * c[0] + m[4] * c[1] + m[8] * c[2] + m[12],
                m[1] * c[0] + m[5] * c[1] + m[9] * c[2] + m[13],
                m[2] * c[0] + m[6] * c[1] + m[10] * c[2] + m[14],
            ]
        } else {
            c
        };
        [
            base[0] + part.current_offset[0],
            base[1] + part.current_offset[1],
            base[2] + part.current_offset[2],
        ]
    }

    pub(super) fn draw_assembly_scene(&mut self, cx: &mut Cx2d) {
        let plane=self.section_plane();
        let u_cut=plane.map(|p|p.uniform()).unwrap_or_else(||vec4(0.,10.,0.,0.));
        let hits = &self.interference_parts;
        let selection = self.subsystem_selection.as_ref().filter(|s| !s.is_empty() && hits.is_empty());
        let marked = selection.unwrap_or(hits);
        let xray_interference = !marked.is_empty()
            && !self.zone_mode()
            && self.color_mode != ColorCodeMode::StressHeatmap;

        for part in &self.gpu_parts {
            if self.ghosted(&part.part_id) || self.view_mode == PeelViewMode::Interior && part.is_outer_cover {
                continue;
            }
            // In Interference X-Ray mode, draw ONLY the colliding parts as opaque glowing crimson first,
            // then render all non-colliding context parts as semi-transparent X-ray ghosts so internal
            // collisions (e.g. gripper inside chassis cross-beam) shine right through the housing!
            if xray_interference && !marked.contains(&part.part_id) {
                continue;
            }
            let sel = if (self.subsystem_selection.is_none() && part.part_id == self.selected_part_id)
                || marked.contains(&part.part_id)
            {
                1.0
            } else {
                0.0
            };
            self.draw_solid.model = self.part_model_matrix(part);
            let base_col = if xray_interference && selection.is_some() {
                vec4(0.12,0.84,0.63,1.)
            } else if xray_interference {
                vec4(1.0, 0.20, 0.16, 1.0)
            } else {
                vec4(
                    part.color_rgba[0],
                    part.color_rgba[1],
                    part.color_rgba[2],
                    part.color_rgba[3],
                )
            };
            self.draw_solid.u_color = base_col;
            self.draw_solid.u_flags = vec4(0.0, sel, 0.0, 0.0);
            self.draw_solid.u_cut = u_cut;
            if self.zone_mode(){self.draw_solid.u_color=vec4(0.52,0.52,0.50,1.);}
            let fea_on = if !self.zone_mode()
                && self.color_mode == ColorCodeMode::StressHeatmap
                && part.fea_fos > 0.
            {
                1.0
            } else {
                0.0
            };
            self.draw_solid.u_extra = vec4(fea_on, part.fea_stress_ratio, part.fea_fos, 0.0);
            self.draw_solid.draw(cx, &part.geom);
        }

        if xray_interference {
            for part in &self.gpu_parts {
                if self.ghosted(&part.part_id)
                    || marked.contains(&part.part_id)
                {
                    continue;
                }
                self.draw_ghost.model = self.part_model_matrix(part);
                self.draw_ghost.u_clip = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_ghost.u_tint = vec4(0.46, 0.54, 0.68, 0.20);
                self.draw_ghost.draw(cx, &part.geom);
            }
        } else if self.view_mode == PeelViewMode::Interior {
            for part in &self.gpu_parts {
                if !part.is_outer_cover || self.ghosted(&part.part_id) {
                    continue;
                }
                self.draw_ghost.model = self.part_model_matrix(part);
                self.draw_ghost.u_clip = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_ghost.u_tint = vec4(0.54, 0.66, 0.84, 0.24);
                self.draw_ghost.draw(cx, &part.geom);
            }
        } else if let Some(plane)=plane {
            self.draw_section_cap(cx,plane);
            for part in &self.gpu_parts {
                if self.ghosted(&part.part_id){continue;}
                self.draw_ghost.model = self.part_model_matrix(part);
                self.draw_ghost.u_clip = vec4(1.0, u_cut.y, u_cut.x, -u_cut.w);
                self.draw_ghost.u_tint = vec4(0.32, 0.38, 0.48, 0.14);
                self.draw_ghost.draw(cx, &part.geom);
            }
        }
        self.draw_zones(cx,u_cut);
    }

    pub(super) fn draw_adapt_unit_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        let v = &mut self.draw_vec;
        v.begin();
        let mut labels: Vec<(f32, f32, String, u32, f32)> = Vec::new();
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        // Top-Left Unit Array Callout Card (anchored cleanly to group plate center-top inside viewport!)
        if !self.unit_group_parts.is_empty() {
            let p_anchor = [0.0f32, 0.22, 0.0];
            if let Some((ax_raw, ay_raw, _)) = project_to_screen(p_anchor, view, proj, rect) {
                let ax = ax_raw.clamp(ox + 308.0, (ox + rw - 24.0).max(ox + 312.0));
                let ay = ay_raw.clamp(oy + 72.0, (oy + rh - 140.0).max(oy + 80.0));
                draw_callout_card_left(
                    v,
                    &mut labels,
                    ax,
                    ay,
                    ox + 16.0,
                    oy + 76.0,
                    276.0,
                    42.0,
                    0x4ad888,
                    format!(
                        "● 不可分整组排布 · {} ({} 件)",
                        truncate_cn(&self.unit_group_name, 10),
                        self.unit_group_parts.len()
                    ),
                    self.unit_group_summary_line.clone(),
                );
            }
        }

        // Highlight currently focused member inside the unit array (click to focus, double-click to fine-tune!)
        if let Some(sel) = self
            .unit_group_parts
            .iter()
            .find(|u| u.part_id == self.selected_part_id)
        {
            let p_sel = [
                sel.plate_offset[0],
                sel.plate_offset[1] + sel.top_y * 0.65,
                sel.plate_offset[2],
            ];
            if let Some((sx, sy, _)) = project_to_screen(p_sel, view, proj, rect) {
                let bw = 264.0;
                draw_callout_card(
                    v,
                    &mut labels,
                    sx.clamp(ox + 20.0, ox + rw - 20.0),
                    sy.clamp(oy + 64.0, oy + rh - 96.0),
                    (ox + rw - bw - 16.0).max(ox + 260.0),
                    (oy + rh - 142.0).max(oy + 150.0),
                    bw,
                    42.0,
                    0x66bdff,
                    format!("● 当前聚焦：{}", truncate_cn(&sel.display_name, 14)),
                    "单击盘面换件 · 双击直接进入「单件精调」".to_string(),
                );
            }
        }

        // Bottom-Left Combined Unit Telemetry Legend Box
        let lx = ox + 14.0;
        let ly = oy + rh - 118.0;
        draw_legend_box(v, lx, ly, 276.0, 62.0);
        labels.push((
            lx + 10.0,
            ly + 8.0,
            format!("整组联合报价 · {}", self.unit_group_process_label),
            0x74eba6,
            8.0,
        ));
        labels.push((lx + 10.0, ly + 27.0, self.unit_group_summary_line.clone(), 0xd8dce8, 7.6));
        labels.push((lx + 10.0, ly + 44.0, self.unit_group_cost_line.clone(), 0x9ecbff, 7.6));

        v.end(cx);
        self.flush_labels(cx, labels);
    }

    // X-ray annotation only. Reuse the actual draw transform, including
    // joint motion and peel. No inferred face enters the render mesh or picker.
    fn draw_cap_preview(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        let Some((id, faces)) = &self.cap_preview else { return };
        if self.section_plane().is_some() || rect.size.x < 180. || rect.size.y < 140. { return; }
        let Some(part) = self.gpu_parts.iter().find(|p| p.part_id == *id) else { return };
        let placed = mat4_mul(view, &self.part_model_matrix(part));
        let [cx0, cy0, cz0] = self.assembly_center_mm;
        let s = self.assembly_scale;
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let right = ox + rect.size.x as f32;
        let bottom = oy + rect.size.y as f32;
        let v = &mut self.draw_vec;
        v.begin();
        let mut marker = None;
        for t in faces {
            let projected = t.map(|[x,y,z]| {
                project_to_screen([(x-cx0)*s,(z-cz0)*s,-(y-cy0)*s], &placed, proj, rect)
                    .filter(|(u,w,_)| *u>ox+4. && *u<right-4. && *w>oy+4. && *w<bottom-4.)
            });
            let [Some(a),Some(b),Some(c)] = projected else {continue};
            marker.get_or_insert(((a.0+b.0+c.0)/3.,(a.1+b.1+c.1)/3.));
            v.clear();
            v.move_to(a.0,a.1);
            for p in [b,c,a] {v.line_to(p.0,p.1);}
            v.set_color_hex(0xffb646,0.95);
            v.stroke(1.6);
        }
        let mut labels = Vec::new();
        if let Some((x,y)) = marker {
            let u = (if x+152. < right {x+18.} else {x-148.}).clamp(ox+5.,right-135.);
            let w = (y-36.).clamp(oy+58.,bottom-55.);
            v.clear();
            v.circle(x,y,7.);
            v.set_color_hex(0xffce69,1.);
            v.stroke(2.);
            v.clear();
            v.move_to(x,y);
            v.line_to(u+65.,w+12.);
            v.set_color_hex(0xffce69,0.9);
            v.stroke(1.);
            draw_legend_box(v,u,w,130.,24.);
            labels.push((u+7.,w+6.,format!("预览 {} 面 · 未应用", faces.len()),0xffce69,8.));
        }
        v.end(cx);
        self.flush_labels(cx,labels);
    }

    pub(super) fn draw_assembly_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        if self.drag_mode == DragMode::SubBox {
            let (x,y) = (self.down_pos.x as f32,self.down_pos.y as f32);
            let (u,w) = (self.last_pos.x as f32,self.last_pos.y as f32);
            let v = &mut self.draw_vec;
            v.begin();
            v.clear();
            v.move_to(x,y);
            v.line_to(u,y);
            v.line_to(u,w);
            v.line_to(x,w);
            v.line_to(x,y);
            v.set_color_hex(0x43efb5, 0.95);
            v.stroke(1.6);
            v.end(cx);
            return;
        }
        if self.source_only || self.prompt_link.is_some(){return;}
        // A cleared multi-selection must not fall back to the single-part callout.
        if self.subsystem_selection.is_some() {return;}
        // Keep the review label legible above the zoom-level datum pins.
        let zoomed = self.zoom_overlay(cx,rect,view,proj);
        self.draw_cap_preview(cx, rect, view, proj);
        if zoomed {return;}
        // Assembly callouts are anchored to centroids which may have been
        // clipped. Keep the section readable down to compact window sizes.
        if self.section_plane().is_some() || self.assembly_projection == Some(true) {return;}
        let v = &mut self.draw_vec;
        v.begin();
        let mut labels: Vec<(f32, f32, String, u32, f32)> = Vec::new();
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        let mut hud_y = oy + 76.0;
        if !self.interference_parts.is_empty() && rw >= 280.0 {
            let bx = ox + 16.0;
            draw_legend_box(v, bx, hud_y, 268.0, 42.0);
            labels.push((
                bx + 10.0,
                hud_y + 7.0,
                format!("💥 3D 碰撞 X 光透视 · {} 个干涉件", self.interference_parts.len()),
                0xff6a62,
                8.0,
            ));
            labels.push((
                bx + 10.0,
                hud_y + 24.0,
                "高亮红件存在实体重叠 · 点左侧可清除高亮".to_string(),
                0xd8dce8,
                7.4,
            ));
            hud_y += 48.0;
        }
        if let Some((ktitle, ksub)) = &self.kinematic_badge {
            if rw >= 280.0 {
                let bx = ox + 16.0;
                draw_legend_box(v, bx, hud_y, 296.0, 42.0);
                labels.push((bx + 10.0, hud_y + 7.0, truncate_cn(ktitle, 30), 0x48e4e8, 8.0));
                labels.push((bx + 10.0, hud_y + 24.0, truncate_cn(ksub, 44), 0xd8dce8, 7.4));
                hud_y += 48.0;
            }
        }
        if let Some((ptitle, psub)) = &self.pose_fea_badge {
            if rw >= 280.0 {
                let bx = ox + 16.0;
                draw_legend_box(v, bx, hud_y, 344.0, 42.0);
                labels.push((bx + 10.0, hud_y + 7.0, truncate_cn(ptitle, 44), 0xffc456, 8.0));
                labels.push((bx + 10.0, hud_y + 24.0, truncate_cn(psub, 52), 0xe6e8f0, 7.3));
                hud_y += 48.0;
            }
        }
        if let Some((htitle, hsub)) = &self.hardware_stream_badge {
            if rw >= 280.0 {
                let bx = ox + 16.0;
                draw_legend_box(v, bx, hud_y, 356.0, 42.0);
                labels.push((bx + 10.0, hud_y + 7.0, truncate_cn(htitle, 48), 0x52f2a6, 8.0));
                labels.push((bx + 10.0, hud_y + 24.0, truncate_cn(hsub, 48), 0xd8f4e8, 7.3));
                hud_y += 48.0;
            }
        }
        if self.ruler_3d.mode_active && self.ruler_3d.pin_b_scene.is_none() && rw >= 280.0 {
            let bx = ox + 16.0;
            draw_legend_box(v, bx, hud_y, 296.0, 42.0);
            let t = if self.ruler_3d.pin_a_scene.is_some() {
                self.ruler_3d.label.clone()
            } else {
                "📐 3D 标尺测距模式已开启".to_string()
            };
            let s = if self.ruler_3d.pin_a_scene.is_some() {
                self.ruler_3d.sub_label.clone()
            } else {
                "请依次点击 3D 模型表面 2 个点量测距离".to_string()
            };
            labels.push((bx + 10.0, hud_y + 7.0, truncate_cn(&t, 32), 0xffd25a, 8.0));
            labels.push((bx + 10.0, hud_y + 24.0, truncate_cn(&s, 42), 0xe2e6f0, 7.4));
        }

        for &point in &self.ruler_3d.repair_points {
            if let Some((x, y, _)) = project_to_screen(point, view, proj, rect) {
                v.clear();
                v.circle(x, y, 3.3);
                v.set_color_hex(0xff4358, 0.92);
                v.stroke(1.6);
            }
        }
        if let Some(point) = self.ruler_3d.deviation_point {
            if let Some((x, y, _)) = project_to_screen(point, view, proj, rect) {
                v.clear();
                v.circle(x, y, 7.0);
                v.set_color_hex(0xffda52, 1.0);
                v.stroke(2.0);
                labels.push((x + 10.0, y - 10.0, "超差采样点".to_string(), 0xffda52, 8.0));
            }
        }
        // Phase 8: Live 3D Point-to-Point Measurement Ruler Overlay
        if let Some(pa) = self.ruler_3d.pin_a_scene {
            if let Some((ax, ay, _)) = project_to_screen(pa, view, proj, rect) {
                v.clear();
                v.circle(ax, ay, 6.2);
                v.set_color_hex(0xffc842, 0.96);
                v.stroke(2.0);
                v.clear();
                v.circle(ax, ay, 3.0);
                v.set_color_hex(0xfff1b8, 1.0);
                v.fill();
                labels.push((ax + 9.0, ay - 10.0, "P1".to_string(), 0xffd86b, 7.8));

                if let Some(pb) = self.ruler_3d.pin_b_scene {
                    if let Some((bx2, by2, _)) = project_to_screen(pb, view, proj, rect) {
                        v.clear();
                        v.move_to(ax, ay);
                        v.line_to(bx2, by2);
                        v.set_color_hex(0xffc842, 0.95);
                        v.stroke(2.4);

                        v.clear();
                        v.circle(bx2, by2, 6.2);
                        v.set_color_hex(0xffc842, 0.96);
                        v.stroke(2.0);
                        v.clear();
                        v.circle(bx2, by2, 3.0);
                        v.set_color_hex(0xfff1b8, 1.0);
                        v.fill();
                        labels.push((bx2 + 9.0, by2 - 10.0, "P2".to_string(), 0xffd86b, 7.8));

                        let mx = 0.5 * (ax + bx2);
                        let my = 0.5 * (ay + by2);
                        let bw = 204.0f32;
                        let bh = 38.0f32;
                        let card_x = (mx - bw * 0.5).clamp(ox + 16.0, (ox + rw - bw - 16.0).max(ox + 16.0));
                        let card_y = (my - bh - 12.0).clamp(oy + 76.0, (oy + rh - bh - 72.0).max(oy + 76.0));
                        draw_legend_box(v, card_x, card_y, bw, bh);
                        labels.push((card_x + 9.0, card_y + 5.0, self.ruler_3d.label.clone(), 0xffd86b, 8.2));
                        labels.push((card_x + 9.0, card_y + 21.0, self.ruler_3d.sub_label.clone(), 0xe0e4ef, 7.3));
                    }
                }
            }
        } else if let Some((o, ex, ey, ez, dims)) = self.ruler_3d.bbox_caliper {
            // Phase 8: Live 3D Bounding-Box X×Y×Z Caliper Dimension Lines with High-Contrast Pill Labels
            if let Some((ox2, oy2, _)) = project_to_screen(o, view, proj, rect) {
                for (end_pt, hex, axis_lbl, val, off_x, off_y) in [
                    (ex, 0xff7b73, "X", dims[0], 10.0f32, 6.0f32),
                    (ey, 0x62f2a2, "Y", dims[1], -34.0, -20.0),
                    (ez, 0x72c2ff, "Z", dims[2], -74.0, -6.0),
                ] {
                    if let Some((px, py, _)) = project_to_screen(end_pt, view, proj, rect) {
                        v.clear();
                        v.move_to(ox2, oy2);
                        v.line_to(px, py);
                        v.set_color_hex(hex, 0.98);
                        v.stroke(2.4);
                        v.clear();
                        v.circle(px, py, 3.8);
                        v.set_color_hex(hex, 1.0);
                        v.fill();
                        let txt = format!("{axis_lbl} {val:.1}mm");
                        let pw = 72.0f32;
                        let ph = 16.0f32;
                        let lx = (0.5 * (ox2 + px) + off_x).clamp(ox + 10.0, ox + rw - pw - 10.0);
                        let ly = (0.5 * (oy2 + py) + off_y).clamp(oy + 68.0, oy + rh - 76.0);
                        draw_legend_box(v, lx, ly, pw, ph);
                        labels.push((lx + 6.0, ly + 2.0, txt, hex, 7.6));
                    }
                }
                v.clear();
                v.circle(ox2, oy2, 4.0);
                v.set_color_hex(0xffffff, 0.98);
                v.fill();
            }
        }

        if self.allocate_mode {
            // LD-18: Clean Top-1 & Top-2 Pareto Cost Callout Cards in clear left/right air!
            for (rank, (uid, title, sub, hex)) in self.top_pareto_callouts.iter().enumerate() {
                if let Some(part) = self.gpu_parts.iter().find(|p| p.unit_id == *uid) {
                    let p_w = [
                        part.centroid_world[0] + part.current_offset[0],
                        part.centroid_world[1] + part.current_offset[1],
                        part.centroid_world[2] + part.current_offset[2],
                    ];
                    if let Some((ax, ay, _)) = project_to_screen(p_w, view, proj, rect) {
                        let bw = 208.0f32;
                        let bh = 42.0f32;
                        let (bx, by) = if rank == 0 {
                            (ox + 16.0, oy + rh * 0.44)
                        } else {
                            ((ox + rw - bw - 16.0).max(ox + 260.0), oy + rh * 0.54)
                        };
                        draw_callout_card(
                            v,
                            &mut labels,
                            ax,
                            ay,
                            bx,
                            by,
                            bw,
                            bh,
                            *hex,
                            title.clone(),
                            sub.clone(),
                        );
                    }
                }
            }
        } else {
            // LD-16: Clean Peel Callout (Top-Left clear air since Assembly Tree moved to Left Workbench!)
            if self.interference_parts.is_empty()
                && self.kinematic_badge.is_none()
                && self.pose_fea_badge.is_none()
                && !self.ruler_3d.mode_active
                && self.view_mode == PeelViewMode::Peel
                && self.peel_factor > 0.08
            {
                if let Some(cover) = self
                    .gpu_parts
                    .iter()
                    .filter(|p| p.peeled || (p.is_outer_cover && vec3_len(p.current_offset) > 0.06))
                    .max_by(|a, b| {
                        let ya = a.centroid_world[1] + a.current_offset[1];
                        let yb = b.centroid_world[1] + b.current_offset[1];
                        ya.partial_cmp(&yb).unwrap_or(std::cmp::Ordering::Equal)
                    })
                {
                    let p_base = cover.centroid_world;
                    let p_lifted = [
                        p_base[0] + cover.current_offset[0],
                        p_base[1] + cover.current_offset[1],
                        p_base[2] + cover.current_offset[2],
                    ];
                    if let (Some((x0, y0, _)), Some((x1, y1, _))) = (
                        project_to_screen(p_base, view, proj, rect),
                        project_to_screen(p_lifted, view, proj, rect),
                    ) {
                        v.clear();
                        v.move_to(x0, y0);
                        v.line_to(x1, y1);
                        v.set_color_hex(0x66bdff, 0.88);
                        v.stroke(1.8);
                        v.clear();
                        v.circle(x0, y0, 3.8);
                        v.set_color_hex(0x66bdff, 0.92);
                        v.fill();
                        if rw >= 420.0 {
                            draw_callout_card_left(
                                v,
                                &mut labels,
                                x1,
                                y1,
                                ox + 16.0,
                                oy + 76.0,
                                214.0,
                                42.0,
                                0x66bdff,
                                "● 点击动感掀开 · 直视内部件".to_string(),
                                "平滑抬升外罩 · 内部支架与垫片可点选".to_string(),
                            );
                        }
                    }
                }
            }

            // Show why this particular component failed, including a displacement-only failure.
            if self.color_mode == ColorCodeMode::StressHeatmap && rw >= 264.0 && rh >= 72.0 {
                if let Some(wp) = self
                    .gpu_parts
                    .iter()
                    .find(|p| p.part_id == self.fea_summary.weakest_part_id)
                {
                    let p_world = [
                        wp.centroid_world[0] + wp.current_offset[0],
                        wp.centroid_world[1] + wp.current_offset[1],
                        wp.centroid_world[2] + wp.current_offset[2],
                    ];
                    if let Some((ax, ay, _)) = project_to_screen(p_world, view, proj, rect) {
                        let bw = 248.0f32;
                        let bh = 42.0f32;
                        let bx = (ox + rw - bw - 16.0).max(ox + 8.0);
                        let by = (oy + rh - 142.0).max(oy + 8.0);
                        let hex = if !self.fea_summary.complete {
                            if self.fea_summary.risk_count > 0 { 0xf44e4a } else { 0xf2b544 }
                        } else if self.fea_summary.all_safe {
                            0x4ad888
                        } else {
                            0xf44e4a
                        };
                        let title = if !self.fea_summary.complete {
                            format!("局部静载 · 已算 {} 件（整机未验证）", self.fea_summary.parts.len())
                        } else {
                            self.fea_summary
                                .critical_check()
                                .unwrap_or_else(|| format!("逐件静载 · {}", self.fea_summary.label()))
                        };
                        let sub=format!("{} · {:.2}× · {:.1} MPa",truncate_cn(&wp.display_name,14),
                                    wp.fea_fos,wp.fea_sigma_mpa);
                        draw_callout_card(v, &mut labels, ax, ay, bx, by, bw, bh, hex, title, sub);
                    }
                }
            } else if rw >= 420.0 && (self.cap_preview.is_none() || !self.interference_parts.is_empty()) {
                if let Some(fp) = self
                    .gpu_parts
                    .iter()
                    .find(|p| p.part_id == self.selected_part_id)
                    .or_else(|| self.gpu_parts.iter().find(|p| p.is_tiny_hardware))
                {
                    let p_world = Self::transformed_centroid(fp, &self.part_kinematic_mats);
                    if let Some((ax, ay, _)) = project_to_screen(p_world, view, proj, rect) {
                        let bw = 216.0f32;
                        let bh = 42.0f32;
                        let bx = (ox + rw - bw - 16.0).max(ox + 260.0);
                        let by = (oy + rh - 142.0).max(oy + 160.0);
                        let is_hit = self.interference_parts.contains(&fp.part_id);
                        let (accent_hex, title, sub) = if is_hit {
                            (
                                0xff5a52,
                                format!("💥 {} · 动态碰撞件", truncate_cn(&fp.display_name, 13)),
                                "红显实体存在碰撞干涉 · 可微调限位".to_string(),
                            )
                        } else if fp.is_tiny_hardware {
                            (
                                0x58dd92,
                                format!("● {} · 外购件", truncate_cn(&fp.display_name, 12)),
                                "双击试算自制 · 保留外购选择".to_string(),
                            )
                        } else {
                            (
                                0x58dd92,
                                format!("● {} · 已选中", truncate_cn(&fp.display_name, 14)),
                                "双击下钻 · Esc 返回上一级".to_string(),
                            )
                        };
                        draw_callout_card(v, &mut labels, ax, ay, bx, by, bw, bh, accent_hex, title, sub);
                    }
                }
            }

            // Bottom-Left Compact Color Legend Card (only in 1 Import; 2 Allocate has bar below!)
            let lx = ox + 14.0;
            let lw = 188.0;
            let lh = if self.color_mode == ColorCodeMode::Progress { 82.0 } else { 92.0 };
            let ly = oy + rh - lh - 58.0;
            draw_legend_box(v, lx, ly, lw, lh);

            match self.color_mode {
                ColorCodeMode::Process => {
                    labels.push((lx + 10.0, ly + 8.0, "整机六工艺染色".to_string(), 0xd4d8e4, 8.0));
                    let items: [(u32, &str, f32, f32); 6] = [
                        (0x42b878, "注塑开模", 10.0, 29.0),
                        (0x4b8ef0, "CNC 机加", 98.0, 29.0),
                        (0x26d0ce, "SLS 尼龙", 10.0, 48.0),
                        (0xe88430, "FDM 打印", 98.0, 48.0),
                        (0x9b72ee, "光敏 SLA", 10.0, 67.0),
                        (0x9ea6b5, "外购标准", 98.0, 67.0),
                    ];
                    for (hex, text, dx, dy) in items {
                        v.clear();
                        v.rounded_rect(lx + dx, ly + dy + 2.0, 8.0, 8.0, 2.0);
                        v.set_color_hex(hex, 0.96);
                        v.fill();
                        labels.push((lx + dx + 12.0, ly + dy, text.to_string(), 0xc4cad6, 7.8));
                    }
                }
                ColorCodeMode::Progress => {
                    labels.push((lx + 10.0, ly + 8.0, "整机定型进展染色".to_string(), 0xd4d8e4, 8.0));
                    for (hex, text, dy) in [
                        (0x42b878, "已定型 · 锁定工艺", 29.0),
                        (0xe88430, "权衡中 · 对比选项", 47.0),
                        (0x858c9b, "待定 · 尚未评估", 64.0),
                    ] {
                        v.clear();
                        v.rounded_rect(lx + 10.0, ly + dy + 2.0, 8.0, 8.0, 2.0);
                        v.set_color_hex(hex, 0.96);
                        v.fill();
                        labels.push((lx + 22.0, ly + dy, text.to_string(), 0xc4cad6, 7.8));
                    }
                }
                ColorCodeMode::CostHeatmap => {
                    labels.push((lx + 10.0, ly + 8.0, "整机成本热力分布".to_string(), 0xd4d8e4, 8.0));
                    for (hex, text, dy) in [
                        (0xf25c47, "Top 1 成本核心 (>35%)", 29.0),
                        (0xf0ad3d, "次级成本驱动 (16-35%)", 47.0),
                        (0x57b8dc, "中低占比 (<16%)", 64.0),
                    ] {
                        v.clear();
                        v.rounded_rect(lx + 10.0, ly + dy + 2.0, 8.0, 8.0, 2.0);
                        v.set_color_hex(hex, 0.96);
                        v.fill();
                        labels.push((lx + 22.0, ly + dy, text.to_string(), 0xc4cad6, 7.8));
                    }
                }
                ColorCodeMode::Material => {
                    labels.push((lx + 10.0, ly + 8.0, "实体原色 PBR 材质".to_string(), 0xd4d8e4, 8.0));
                    labels.push((lx + 10.0, ly + 31.0, "点击外壳平滑掀开".to_string(), 0xaeb5c4, 7.8));
                    labels.push((lx + 10.0, ly + 50.0, "双击下钻 · L3 再双击改模".to_string(), 0xaeb5c4, 7.8));
                    labels.push((lx + 10.0, ly + 69.0, "支持缩放至最小垫片".to_string(), 0x72dc9a, 7.8));
                }
                ColorCodeMode::StressHeatmap => {
                    let hdr = if !self.fea_summary.complete && !self.fea_summary.parts.is_empty() {
                        format!(
                            "局部 {:.2} kg · 已算 {} 件（灰=未算）",
                            self.fea_summary.load_kg,
                            self.fea_summary.parts.len()
                        )
                    } else {
                        format!("逐件 {:.2} kg · {:.2}×",self.fea_summary.load_kg,self.fea_summary.target)
                    };
                    labels.push((
                        lx + 10.0,
                        ly + 8.0,
                        hdr,
                        0xd4d8e4,
                        7.9,
                    ));
                    for (hex, text, dy) in [
                        (0x2884f4, "蓝绿 · 余量充足", 29.0),
                        (0xf2b838, "黄 · 接近限值", 48.0),
                        (0xf63c3e, "红 · 强度或变形超限", 67.0),
                    ] {
                        v.clear();
                        v.rounded_rect(lx + 10.0, ly + dy + 2.0, 8.0, 8.0, 2.0);
                        v.set_color_hex(hex, 0.96);
                        v.fill();
                        labels.push((lx + 22.0, ly + dy, text.to_string(), 0xc4cad6, 7.7));
                    }
                }
            }
        }

        v.end(cx);
        self.flush_labels(cx, labels);
    }
}
