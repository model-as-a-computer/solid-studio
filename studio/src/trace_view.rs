//! Project the same pair of load fields using the active assembly camera,
//! millimetre scale, axes and temporary part offset. Picking and distances
//! are measured on the unwarped model.
use super::*;
use crate::state::TraceView;

impl SolidViewport3D {
    pub fn sync_comparison(&mut self, trace: TraceView) {
        self.comparison = trace;
    }
    pub(super) fn comparison_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        let Some(q) = self.comparison.trace.as_ref() else {
            return;
        };
        let factor = self.comparison.scale();
        if !self.allocate_mode
            || factor == 0.
            || self.ghosted(&q.part)
            || self.view_mode == PeelViewMode::Section
        {
            return;
        }
        let Some(part) = self.gpu_parts.iter().find(|p| p.part_id == q.part) else {
            return;
        };
        if self.view_mode == PeelViewMode::Interior && part.is_outer_cover {
            return;
        }
        let offset = part.current_offset;
        let scale = self.assembly_scale;
        let center = self.assembly_center_mm;
        let project = |p: [f32; 3], d: [f32; 3]| {
            let [x, y, z]: [f32; 3] = std::array::from_fn(|i| (p[i] - center[i] + factor * d[i]) * scale);
            let xyz = [x + offset[0], z + offset[1], -y + offset[2]];
            project_to_screen(xyz, view, proj, rect)
        };
        let v = &mut self.draw_vec;
        let violet = 0xc0a0ff;
        let cyan = 0x59ebf1;
        v.begin();
        for (response, col) in [(&q.before, violet), (&q.after, cyan)] {
            v.clear();
            for (edge, deltas) in q.points.iter().zip(&response.displacements_mm) {
                let mut connected = false;
                for (&p, &d) in edge.iter().zip(deltas) {
                    if let Some((x, y, _)) = project(p, d) {
                        if connected {
                            v.line_to(x, y)
                        } else {
                            v.move_to(x, y)
                        }
                        connected = true;
                    } else {
                        connected = false;
                    }
                }
            }
            v.set_color_hex(col, 0.80);
            v.stroke(if col == violet { 1.8 } else { 1.3 });
        }
        let ox = rect.pos.x as f32 + 16.;
        let oy = (rect.pos.y + rect.size.y) as f32 - 75.;
        draw_legend_box(v, ox, oy, 330., 30.);
        let labels = vec![
            (
                ox + 9.,
                oy + 9.,
                format!("{} · {factor:.0}×", truncate_cn(&q.label, 11)),
                0xd6d8e0,
                7.8,
            ),
            (
                ox + 113.,
                oy + 9.,
                format!("原 {:.4} mm", q.before.max_disp_mm),
                violet,
                7.8,
            ),
            (
                ox + 217.,
                oy + 9.,
                format!("预览 {:.4} mm", q.after.max_disp_mm),
                cyan,
                7.8,
            ),
        ];
        v.end(cx);
        self.flush_labels(cx, labels);
    }
}
