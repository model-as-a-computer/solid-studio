//! The print bed, nozzle and unprinted mesh share a single physical frame.
//! A playback tick only changes the current layer. Retain the other GPU
//! geometry until the layer, path, coloring or visibility changes.
use super::{push_oval_bead_tube, BeadColorMode, BeadsFile, Cx, FdmLayerVisibility, Geometry, TriMesh};
use crate::model::BeadSeg;

#[derive(Default, Clone, Copy)]
struct BedView {
    origin: [f32; 3],
    scale: f32,
}

impl BedView {
    fn new(beads: &BeadsFile) -> Self {
        let lo = beads.bbox_min;
        let hi = beads.bbox_max;
        let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max((hi[2] - lo[2]) * 1.15).max(8.);
        Self {
            origin: [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, lo[2].min(0.)],
            scale: 2.55 / span,
        }
    }

    fn world(self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let [cx, cy, base] = self.origin;
        [(x - cx) * self.scale, (z - base) * self.scale, (cy - y) * self.scale]
    }

    fn ghost_vertices(self, mesh: &TriMesh, angle: u16) -> Option<Vec<f32>> {
        let (lo, hi) = mesh.bbox();
        let bed = solid_fab::BedPlacement::new(lo.map(f64::from), hi.map(f64::from), angle).ok()?;
        let mut verts = Vec::with_capacity(8 * mesh.positions.len());
        for (i, p) in mesh.positions.iter().enumerate() {
            let placed = bed.point(p.map(f64::from)).map(|v| v as f32);
            let [x, y, z] = self.world(placed);
            let normal = mesh.normals.get(i).copied().unwrap_or([0., 0., 1.]);
            let [nx, ny, nz] = bed.direction(normal.map(f64::from)).map(|v| v as f32);
            verts.extend_from_slice(&[x, y, z, 0., nx, nz, -ny, 0.]);
        }
        Some(verts)
    }
}

#[derive(Default)]
pub(super) struct BeadScene {
    view: BedView,
    pub history: Option<Geometry>,
    pub current: Option<Geometry>,
    pub ghost: Option<Geometry>,
    pub tip: [f32; 3],
    pub traveling: bool,
    pub support: Option<[f32; 3]>,
    history_support: Option<[f32; 3]>,
}

fn upload(cx: &mut Cx, dest: &mut Option<Geometry>, vertices: Vec<f32>, indices: Vec<u32>) {
    if indices.is_empty() {
        *dest = None;
    } else {
        let geometry = dest.get_or_insert_with(|| Geometry::new(cx));
        geometry.update(cx, indices, vertices);
    }
}

impl BeadScene {
    pub fn load(cx: &mut Cx, beads: &BeadsFile, mesh: Option<TriMesh>, angle: u16) -> Self {
        let mut scene = Self { view: BedView::new(beads), ..Self::default() };
        if let Some(mesh) = mesh {
            if let Some(vertices) = scene.view.ghost_vertices(&mesh, angle) {
                upload(cx, &mut scene.ghost, vertices, mesh.indices);
            }
        }
        scene
    }

    pub fn clip_height(&self, z_mm: f32) -> f32 {
        self.view.world([0., 0., z_mm])[1]
    }

    pub fn update(&mut self, cx: &mut Cx, beads: &BeadsFile, draw: DrawLayer, rebuild_history: bool) {
        let (history, current) = beads.draw_ranges(draw.layer);
        if rebuild_history {
            let prior = draw.batch(self.view, history, false);
            self.history_support = prior.support;
            upload(cx, &mut self.history, prior.vertices, prior.indices);
        }
        let active = draw.batch(self.view, current, true);
        self.tip = active.tip;
        self.traveling = active.traveling;
        self.support = active.support.or(self.history_support);
        upload(cx, &mut self.current, active.vertices, active.indices);
    }
}

pub(super) struct DrawLayer {
    pub layer: u16,
    pub step: u32,
    pub highlight: bool,
    pub visibility: FdmLayerVisibility,
    pub color: BeadColorMode,
}

#[derive(Default)]
struct Batch {
    vertices: Vec<f32>,
    indices: Vec<u32>,
    tip: [f32; 3],
    traveling: bool,
    support: Option<[f32; 3]>,
}

impl DrawLayer {
    fn batch(&self, view: BedView, moves: &[BeadSeg], current: bool) -> Batch {
        let mut batch = Batch::default();
        let vis = self.visibility;
        for seg in moves {
            if current {
                if seg.layer_idx != self.layer || seg.move_in_layer > self.step {
                    continue;
                }
                // Hiding a role or a travel line must not move the nozzle.
                if seg.move_in_layer == self.step {
                    batch.tip = view.world(seg.p1);
                    batch.traveling = seg.kind != 0;
                }
            } else if seg.layer_idx >= self.layer {
                continue;
            }
            if seg.kind != 0 {
                if !current || !vis.show_travel {
                    continue;
                }
            } else {
                match seg.role {
                    0 if !vis.show_outer_wall => continue,
                    1 if !vis.show_inner_wall => continue,
                    2 if !vis.show_infill || seg.layer_idx.saturating_add(14) < self.layer => continue,
                    3 if !vis.show_supports => continue,
                    _ => {}
                }
            }
            let end = view.world(seg.p1);
            if seg.role == 3 && seg.layer_idx.saturating_add(4) >= self.layer {
                batch.support = Some(end);
            }
            let tail = current && self.highlight && seg.kind == 0
                && seg.move_in_layer >= self.step.saturating_sub(3);
            let role = if tail { 7.0 } else { seg.role as f32 };
            let speed = seg.speed_mm_s as f32;
            let metric = match self.color {
                BeadColorMode::Flow => (seg.width_mm * seg.height_mm * speed / 20.).clamp(0., 1.),
                _ => ((speed - 25.) / 220.).clamp(0., 1.),
            };
            push_oval_bead_tube(
                &mut batch.vertices, &mut batch.indices, view.world(seg.p0), end,
                (seg.width_mm * 0.52 * view.scale).max(0.004),
                (seg.height_mm * 0.56 * view.scale).max(0.003),
                role, metric,
            );
        }
        batch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(layer_idx: u16, move_in_layer: u32, role: u8, z: f32) -> BeadSeg {
        BeadSeg {
            p0: [128., 128., z], p1: [129., 128., z], width_mm: 0.4, height_mm: 0.16,
            layer_idx, move_in_layer, kind: u8::from(role == 4), role, speed_mm_s: 120,
        }
    }

    fn fixture(interleaved: bool) -> BeadsFile {
        let mut moves = vec![
            segment(0, 0, 0, 0.16),
            segment(0, 1, 1, 0.16),
            segment(1, 0, 4, 0.64),
            segment(1, 1, 3, 0.28),
            segment(2, 0, 0, 0.32),
        ];
        if interleaved {
            moves.swap(1, 2);
        }
        let stream = BeadsFile {
            version: 1, layer_count: 3, layer_height_mm: 0.16, nozzle_mm: 0.4,
            bbox_min: [127., 126., 0.16], bbox_max: [129., 130., 0.32],
            segments: std::sync::Arc::new(moves), ..Default::default()
        };
        BeadsFile::from_bytes(&stream.to_bytes()).unwrap()
    }

    #[test]
    fn fdm_support_levels_use_real_extrusions_and_filtered_travels_keep_their_tip() {
        for shuffled in [false, true] {
            let beads = fixture(shuffled);
            assert_eq!(beads.extrusion_z_mm(0), None);
            assert_eq!(beads.extrusion_z_mm(2), Some(0.28));
            assert_eq!(beads.extrusion_z_mm(3), Some(0.32));
            assert_eq!(beads.extrusion_z_mm(4), None);
            assert!(std::sync::Arc::ptr_eq(&beads.segments, &beads.clone().segments));
            let camera = BedView::new(&beads);
            let (history, current) = beads.draw_ranges(1);
            if !shuffled {
                assert_eq!((history.len(), current.len()), (2, 2));
            }
            let mut draw = DrawLayer {
                layer: 1, step: 0, color: BeadColorMode::Role, highlight: true,
                visibility: FdmLayerVisibility { show_travel: false, ..Default::default() },
            };
            let prior = draw.batch(camera, history, false);
            let travel = draw.batch(camera, current, true);
            assert!(!prior.vertices.is_empty());
            assert!(travel.vertices.is_empty() && travel.traveling);
            assert_eq!(travel.tip, camera.world([129., 128., 0.64]));
            draw.step = 1;
            let support = draw.batch(camera, current, true);
            assert_eq!(prior.vertices.len(), 2 * support.vertices.len());
            assert_eq!(support.tip, camera.world([129., 128., 0.28]));
            assert_eq!(support.support, Some(support.tip));
            assert!(!support.traveling);
            draw.visibility.show_supports = false;
            let hidden = draw.batch(camera, current, true);
            assert!(hidden.vertices.is_empty() && hidden.support.is_none());
            assert_eq!(hidden.tip, support.tip);
        }
    }

    #[test]
    fn fdm_overlay_shares_path_coordinates_with_supports_and_quarter_turns() {
        let view = BedView { origin: [120., 126., 0.], scale: 0.02 };
        let mesh = TriMesh {
            positions: vec![[10., -20., 3.], [210., 20., 11.], [110., 0., 3.]],
            normals: vec![[0., 0., 1.]; 3],
            indices: vec![0, 1, 2],
        };
        let flat = view.ghost_vertices(&mesh, 0).unwrap();
        assert_eq!(flat[..3], view.world([28., 108., 0.]));
        assert_eq!(flat[8..11], view.world([228., 148., 8.]));
        assert_eq!(flat[16..19], view.world([128., 128., 0.]));
        let turned = view.ghost_vertices(&mesh, 90).unwrap();
        assert_eq!(turned[8..11], view.world([124., 148., 200.]));
        assert_eq!(turned[12..15], [-1., 0., 0.]);
        assert!(view.ghost_vertices(&mesh, 45).is_none());
    }
}
