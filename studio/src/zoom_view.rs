//! Stable assembly-space transform shared by the renderer and the picking ray.
use super::*;
use crate::{state::brief::Context, v3_engine::SpatialCommentPin};
use solid_geometry::Region;
use std::collections::HashSet;

const HOME: [f32; 4] = [0., 0., 0., 1.];
pub(super) struct Zoom {
    ids: HashSet<String>,
    level: u8,
    now: [f32; 4],
    goal: [f32; 4],
    zones: bool,
    marking: bool,
    pins: Vec<SpatialCommentPin>,
}
impl Default for Zoom {
    fn default() -> Self {
        Self {
            ids: HashSet::new(),
            level: 0,
            now: HOME,
            goal: HOME,
            zones: false,
            marking: false,
            pins: vec![],
        }
    }
}

fn anchor(point: [f32; 3], center: [f32; 3], s: f32, offset: [f32; 3]) -> [f32; 3] {
    [
        (point[0] - center[0]) * s + offset[0],
        (point[2] - center[2]) * s + offset[1],
        -(point[1] - center[1]) * s + offset[2],
    ]
}

fn tint(kind: Region) -> Vec4f {
    match kind {
        Region::Grow => vec4(0.19, 0.64, 1., 0.93),
        Region::Avoid => vec4(1., 0.24, 0.16, 0.93),
        _ => vec4(0.10, 0.91, 0.48, 0.93),
    }
}

impl SolidViewport3D {
    pub fn sync_zoom(&mut self, context: Option<Context>, zones: bool, lock: &DatumLockState) {
        let Some(context) = context else {
            self.zoom = Zoom::default();
            return;
        };
        self.zoom.ids = context.ids;
        self.zoom.level = context.level;
        self.zoom.marking = zones && lock.pin_mode_active;
        self.zoom.zones = zones;
        self.zoom.pins = lock
            .pins
            .iter()
            .filter(|p| {
                zones || context.level > 0 && p.region.as_ref().is_some_and(|z| z.kind == Region::Interface)
            })
            .cloned()
            .collect();
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for part in &self.gpu_parts {
            if !self.zoom.ids.contains(&part.part_id) {
                continue;
            }
            for i in 0..3 {
                lo[i] = lo[i].min(part.bbox_min[i] + part.target_offset[i]);
                hi[i] = hi[i].max(part.bbox_max[i] + part.target_offset[i]);
            }
        }
        let span = (0..3).map(|i| hi[i] - lo[i]).fold(0f32, f32::max);
        self.zoom.goal = if context.level == 0 || span <= 0. {
            HOME
        } else {
            [
                (lo[0] + hi[0]) * 0.5,
                (lo[1] + hi[1]) * 0.5,
                (lo[2] + hi[2]) * 0.5,
                (span / 2.85).clamp(0.045, 1.5),
            ]
        };
    }
    pub(super) fn zoom_step(&mut self) -> bool {
        if self.scene_mode != SceneMode::Assembly3D {
            return false;
        }
        let mut changed = false;
        for i in 0..4 {
            let d = self.zoom.goal[i] - self.zoom.now[i];
            if d.abs() > 0.0001 {
                self.zoom.now[i] += d * 0.28;
                changed = true;
            } else if d != 0. {
                // Paint the endpoint. Otherwise the settled view still
                // shows the penultimate transform until another input.
                self.zoom.now[i] = self.zoom.goal[i];
                changed = true;
            }
        }
        changed
    }
    pub(super) fn display_projection(&self, aspect: f32) -> Mat4f {
        if self.scene_mode == SceneMode::Assembly3D && self.assembly_projection == Some(true) {
            return view_cube::orthographic(self.cam.distance * self.zoom.now[3], aspect);
        }
        // In split view the visible width can be much smaller than the
        // height. Keep at least the original horizontal field of view.
        if self.scene_mode == SceneMode::Assembly3D && aspect < 1. {
            let aspect = aspect.max(0.2);
            let vertical = 2. * (18_f32.to_radians().tan() / aspect).atan().to_degrees();
            Mat4f::perspective(vertical, aspect, 0.05, 80.)
        } else {
            self.cam.projection(aspect)
        }
    }
    pub(super) fn display_view(&self) -> Mat4f {
        if self.scene_mode != SceneMode::Assembly3D {
            return self.cam.view();
        }
        view_cube::assembly_matrix(&self.cam, self.zoom.now)
    }
    pub(super) fn ghosted(&self, id: &str) -> bool {
        self.scene_mode == SceneMode::Assembly3D && self.zoom.level > 0 && !self.zoom.ids.contains(id)
    }
    pub(super) fn can_pick_ghost(&self) -> bool {
        self.scene_mode == SceneMode::Assembly3D
            && self.zoom.level > 0
            && !self.painting()
            && !self.source_only
    }
    pub(crate) fn is_zoom_settled(&self) -> bool {
        if self.scene_mode != SceneMode::Assembly3D {
            return true;
        }
        (0..4).all(|i| (self.zoom.goal[i] - self.zoom.now[i]).abs() < 0.002)
    }
    pub(super) fn zone_mode(&self) -> bool {
        self.scene_mode == SceneMode::Assembly3D && self.zoom.zones
    }
    pub(super) fn painting(&self) -> bool {
        self.scene_mode == SceneMode::DatumLock3D && self.datum_lock.pin_mode_active
            || self.scene_mode == SceneMode::Assembly3D && self.zoom.marking
    }
    pub(super) fn point_cut(&self, at: [f32; 3]) -> bool {
        self.section_plane().is_some_and(|plane| plane.clipped(at))
    }

    /// A single unsliced source is not a selectable assembly or a build plate.
    pub fn inspect_source(&mut self, id: &str, cut: bool) {
        self.source_only = true;
        self.inspect_part(id, cut);
    }

    pub fn inspect_part(&mut self, id: &str, cut: bool) {
        self.view_mode = if cut && self.gpu_parts.iter().any(|p| p.part_id == id) {
            PeelViewMode::Section
        } else {
            PeelViewMode::Full
        };
    }

    pub fn surface_screen(&self, id: &str, mm: [f32; 3]) -> Option<[f32; 4]> {
        if self.scene_mode != SceneMode::Assembly3D || self.ghosted(id) || self.painting() {
            return None;
        }
        let part = self.gpu_parts.iter().find(|p| p.part_id == id)?;
        if self.view_mode == PeelViewMode::Interior && part.is_outer_cover {
            return None;
        }
        let at = anchor(
            mm,
            self.assembly_center_mm,
            self.assembly_scale,
            part.current_offset,
        );
        if self.point_cut(at) {
            return None;
        }
        let rect = self.last_rect;
        let (w, h) = (rect.size.x as f32, rect.size.y as f32);
        if w < 260. || h < 222. {
            return None;
        }
        let (sx, sy, _) = project_to_screen(at, &self.display_view(), &self.display_projection(w / h), rect)?;
        let (x, y) = (sx - rect.pos.x as f32, sy - rect.pos.y as f32);
        ((2.0..w - 2.).contains(&x) && (2.0..h - 2.).contains(&y)).then_some([x, y, w, h])
    }

    pub(super) fn draw_prompt_link(&mut self, cx: &mut Cx2d, rect: Rect) {
        let Some([x, y, end, mid]) = self.prompt_link else {
            return;
        };
        if self.scene_mode != SceneMode::Assembly3D {
            return;
        }
        let v = &mut self.draw_vec;
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let (ax, ay) = (ox + x, oy + y);
        v.begin();
        for (color, width) in [(0x12141a, 3.4), (0x98c8ff, 1.35)] {
            v.clear();
            v.move_to(ax, ay);
            v.line_to(ox + end - (end - x).signum() * 12., oy + mid);
            v.line_to(ox + end, oy + mid);
            v.set_color_hex(color, 0.95);
            v.stroke(width);
        }
        v.clear();
        v.circle(ax, ay, 4.);
        v.set_color_hex(0x286dba, 1.);
        v.fill();
        v.clear();
        v.circle(ax, ay, 4.);
        v.set_color_hex(0xffffff, 1.);
        v.stroke(1.5);
        v.end(cx);
    }

    pub(super) fn draw_zones(&mut self, cx: &mut Cx2d, cut: Vec4f) {
        if self.scene_mode != SceneMode::Assembly3D && self.scene_mode != SceneMode::DatumLock3D {
            return;
        }
        if self.scene_mode == SceneMode::Assembly3D && self.zoom.level > 0 {
            for p in &self.gpu_parts {
                if self.zoom.ids.contains(&p.part_id) {
                    continue;
                }
                let [x, y, z] = p.current_offset;
                self.draw_ghost.model = Mat4f::translation(vec3(x, y, z));
                self.draw_ghost.u_tint = vec4(0.53, 0.60, 0.71, 0.15);
                self.draw_ghost.u_clip = vec4(0., 0., 0., 0.);
                self.draw_ghost.draw(cx, &p.geom);
            }
        }
        let pins = if self.scene_mode == SceneMode::Assembly3D {
            &self.zoom.pins
        } else {
            &self.datum_lock.pins
        };
        for pin in pins {
            let Some(zone) = &pin.region else {
                continue;
            };
            if zone.kind == Region::Note || self.ghosted(&pin.part_id) {
                continue;
            }
            let Some(part) = self.gpu_parts.iter().find(|p| p.part_id == pin.part_id) else {
                continue;
            };
            if self.view_mode == PeelViewMode::Interior && part.is_outer_cover {
                continue;
            }
            let [x, y, z] = part.current_offset;
            let pos = anchor(
                zone.xyz,
                self.assembly_center_mm,
                self.assembly_scale,
                part.current_offset,
            );
            self.draw_ghost.model = Mat4f::translation(vec3(x, y, z));
            self.draw_ghost.u_tint = tint(zone.kind);
            let plane = zone.kind == Region::Interface;
            self.draw_ghost.u_clip = vec4(
                if plane { 5. } else { 4. },
                cut.y,
                cut.x,
                if cut.w > 0.5 { -cut.z } else { cut.z },
            );
            self.draw_ghost.u_region = if plane {
                let [a, b, c] = zone.face;
                let e: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
                let f: [f32; 3] = std::array::from_fn(|i| c[i] - a[i]);
                let n: [f32; 3] = std::array::from_fn(|i| {
                    e[(i + 1) % 3] * f[(i + 2) % 3] - e[(i + 2) % 3] * f[(i + 1) % 3]
                });
                let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
                let n = [n[0] / len, n[2] / len, -n[1] / len];
                vec4(n[0], n[1], n[2], n[0] * pos[0] + n[1] * pos[1] + n[2] * pos[2])
            } else {
                vec4(pos[0], pos[1], pos[2], zone.radius_mm * self.assembly_scale)
            };
            self.draw_ghost.draw(cx, &part.geom);
        }
    }
    pub(super) fn zoom_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) -> bool {
        if self.zoom.level == 0 && !self.zone_mode() {
            return false;
        }
        let plane = self.section_plane();
        let mut labels = vec![];
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;
        let v = &mut self.draw_vec;
        v.begin();
        for pin in &self.zoom.pins {
            if !self.zoom.ids.contains(&pin.part_id) {
                continue;
            }
            let Some(z) = &pin.region else {
                continue;
            };
            let Some(p) = self.gpu_parts.iter().find(|p| p.part_id == pin.part_id) else {
                continue;
            };
            let at = anchor(
                z.xyz,
                self.assembly_center_mm,
                self.assembly_scale,
                p.current_offset,
            );
            if plane.is_some_and(|p| p.clipped(at)) {
                continue;
            }
            let Some((x, y, _)) = project_to_screen(at, view, proj, rect) else {
                continue;
            };
            if x < ox + 9. || x > ox + rw - 9. || y < oy + 58. || y > oy + rh - 50. {
                continue;
            }
            let color = match z.kind {
                Region::Avoid => 0xff7260,
                Region::Grow => 0x52b9ff,
                Region::Note => 0xffca6b,
                _ => 0x4bda96,
            };
            v.clear();
            v.circle(x, y, 4.5);
            v.set_color_hex(color, 0.94);
            v.fill();
            v.clear();
            v.circle(x, y, 5.);
            v.set_color_hex(0x102832, 0.86);
            v.stroke(1.);
            if self.zoom.zones && self.zoom.pins.last().is_some_and(|p| p.pin_num == pin.pin_num) && rw > 240.
            {
                let bx = (x + 10.).min(ox + rw - 192.).max(ox + 8.);
                let by = (y - 35.).max(oy + 60.);
                draw_legend_box(v, bx, by, 182., 31.);
                labels.push((
                    bx + 7.,
                    by + 6.,
                    format!(
                        "@{} · F{} · {}",
                        truncate_cn(&pin.part_name, 11),
                        pin.face_id.unwrap_or(0),
                        z.kind.label()
                    ),
                    color,
                    8.,
                ));
            }
        }
        v.end(cx);
        self.flush_labels(cx, labels);
        true
    }
}
