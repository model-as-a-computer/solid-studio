//! Full-scale inspection replays exactly the mesh sample map used to solve
//! part clearances. Magnification is a static visual aid, never input to
//! contact, tolerance or release decisions. Both picking and drawing use
//! the same transformed triangles.
use super::*;
use solid_domain::fit_field::ManufacturingField;
type Point = [f32; 3];

pub(super) struct Finish {
    revision: String,
    factor: f32,
    mesh: Option<snap_view::Flex>,
}

fn mapped(
    mesh: &TriMesh,
    field: &ManufacturingField,
    factor: f32,
    center: Point,
    scale: f32,
) -> Option<Vec<[Point; 3]>> {
    let mut source = Vec::with_capacity(mesh.tri_count());
    if mesh.indices.len() % 3 != 0 || mesh.indices.is_empty() {
        return None;
    }
    for index in mesh.indices.chunks_exact(3) {
        let mut tri = [[0.; 3]; 3];
        for i in 0..3 {
            tri[i] = mesh.positions.get(index[i] as usize)?.map(f64::from);
        }
        source.push(tri);
    }
    let (finished, _) = field.surface(&source, factor as f64).ok()?;
    let convert = |p: [f64; 3]| snap_view::dir(std::array::from_fn(|i| p[i] - center[i] as f64), scale);
    Some(finished.into_iter().map(|t| t.map(convert)).collect())
}

pub(super) fn update(
    cx: &mut Cx,
    gpu: &mut GpuPartMesh,
    fit: &PhysicalFitState,
    path: &str,
    center: Point,
    scale: f32,
) {
    let factor = fit.scale();
    if gpu
        .finish
        .as_ref()
        .is_some_and(|f| f.factor == factor && f.revision == fit.revision)
    {
        return;
    }
    let Some(field) = fit.fields.get(&gpu.part_id) else {
        gpu.finish = None;
        return;
    };
    if field.max_motion_mm == 0. {
        gpu.finish = None;
        return;
    }
    let surface =
        TriMesh::read_meshbin(Path::new(path)).and_then(|m| mapped(&m, field, factor, center, scale));
    let mesh = surface.map(|tris| {
        let mut m = gpu
            .finish
            .take()
            .and_then(|f| f.mesh)
            .unwrap_or_else(|| snap_view::Flex::new(cx));
        m.tris = tris;
        snap_view::upload(cx, &mut m);
        m
    });
    gpu.finish = Some(Finish {
        revision: fit.revision.clone(),
        factor,
        mesh,
    });
}

pub(super) fn active<'a>(part: &'a GpuPartMesh, fit: &PhysicalFitState) -> Option<&'a snap_view::Flex> {
    if fit.snap_mode {
        return part
            .flex
            .as_ref()
            .filter(|_| fit.snap.as_ref().is_some_and(|s| s.part_id == part.part_id));
    }
    if !fit.predicted() {
        return None;
    }
    let current = part
        .finish
        .as_ref()
        .filter(|h| h.revision == fit.revision && h.factor == fit.scale())?;
    current.mesh.as_ref()
}

pub(super) fn legend(
    v: &mut DrawVector,
    labels: &mut Vec<(f32, f32, String, u32, f32)>,
    fit: &PhysicalFitState,
    parts: &[GpuPartMesh],
    rect: Rect,
    view: &Mat4f,
    proj: &Mat4f,
) {
    if fit.pair_count.is_none_or(|n| n == 0) && fit.frames == 0 {
        return;
    }
    let (ox, oy) = (rect.pos.x as f32, rect.pos.y as f32);
    let peak = fit.fields.values().fold(0f64, |v, f| v.max(f.max_motion_mm));
    let incomplete = fit.predicted()
        && (parts.len() != fit.fields.len()
            || parts.iter().any(|p| {
                fit.fields
                    .get(&p.part_id)
                    .is_none_or(|f| f.max_motion_mm > 0. && active(p, fit).is_none())
            }));
    let factor = fit.scale();
    let cyan = 0x7deadf;
    let (text, color) = if incomplete {
        ("部分变形面未能显示 · 检查网格".to_string(), 0xff997c)
    } else if factor > 1. {
        // Show edges of the original CAD surface for an overlay comparison.
        // Budget the wireframe independently of collision mesh resolution.
        let stride = parts
            .iter()
            .map(|p| p.tris_world.len())
            .sum::<usize>()
            .div_ceil(1200)
            .max(1);
        v.clear();
        for p in parts.iter().filter(|p| active(p, fit).is_some()) {
            for tri in p.tris_world.iter().step_by(stride) {
                let mut prev = false;
                for &point in [tri[0], tri[1], tri[2], tri[0]].iter() {
                    if let Some((x, y, _)) = project_to_screen(point, view, proj, rect) {
                        if prev {
                            v.line_to(x, y)
                        } else {
                            v.move_to(x, y)
                        }
                        prev = true;
                    } else {
                        prev = false;
                    }
                }
            }
        }
        v.set_color_hex(cyan, 0.35);
        v.stroke(0.9);
        (format!("青线名义 · 形变 ×5 · 实际估值最大 {peak:.3} mm"), cyan)
    } else if fit.predicted() {
        (format!("预计成品 ×1 · 最大位移 {peak:.3} mm"), cyan)
    } else if !fit.unavailable.is_empty() {
        ("名义几何 · 成品变形待核".into(), 0xffbd69)
    } else {
        ("名义几何 · 原始姿态与尺寸".into(), 0xb7c6ee)
    };
    draw_legend_box(v, ox + 16., oy + 41., 278., 26.);
    labels.push((ox + 25., oy + 48., text, color, 8.));
}
