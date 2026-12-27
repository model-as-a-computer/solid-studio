//! Compare one critical member on the same boundary geometry. The rest of
//! the assembly is a spatial reference and is not a coupled elastic solve.
use super::*;
use solid_domain::{MemberTrace, TraceAlternative};
use solid_geometry::{Point, Triangle};
use solid_moldflow::{bvh_undercut::load_tri_mesh_mm, mechanics::Spec, structural_fea::compare_on_mesh};
use std::collections::BTreeMap;

fn difference(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn length(a: Point) -> f32 {
    dot(a, a).sqrt()
}

fn probe_edges(mesh: &[[[f64; 3]; 3]]) -> Vec<Triangle> {
    // Suppress planar triangulation seams. Subdivide long edges so a
    // bent beam is sampled in the middle as well as at its end nodes.
    let mut edges = BTreeMap::new();
    for tri in mesh {
        let t = tri.map(|p| p.map(|x| x as f32));
        let a = difference(t[1], t[0]);
        let b = difference(t[2], t[0]);
        let cross = [
            a[1] * b[2] - b[1] * a[2],
            a[2] * b[0] - b[2] * a[0],
            a[0] * b[1] - b[0] * a[1],
        ];
        let norm = length(cross);
        if norm < 1e-9 {
            continue;
        }
        let normal = cross.map(|v| v / norm);
        for i in 0..3 {
            let mut pair = [t[i], t[(i + 1) % 3]];
            let mut key = pair.map(|p| p.map(|x| (x * 100000.).round() as i64));
            if key[0] > key[1] {
                key.swap(0, 1);
                pair.swap(0, 1);
            }
            let (n, _, ridge) = edges.entry(key).or_insert((normal, pair, false));
            *ridge |= dot(*n, normal) < 0.985;
        }
    }
    let mut sorted = edges
        .into_values()
        .filter(|v| v.2)
        .map(|(_, [a, b], _)| (length(difference(a, b)), a, b))
        .collect::<Vec<_>>();
    sorted.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut trace = Vec::new();
    let step = sorted.first().map_or(1., |v| (v.0 / 8.).max(0.01));
    for (len, a, b) in sorted {
        if trace.len() >= 256 {
            break;
        }
        let n = ((len / step).ceil() as usize).clamp(1, 8);
        let at = |i: usize| std::array::from_fn(|j| a[j] + (b[j] - a[j]) * i as f32 / (2 * n) as f32);
        for i in 0..n {
            trace.push([at(2 * i), at(2 * i + 1), at(2 * i + 2)]);
        }
    }
    trace
}

pub(super) fn capture(
    asm: &AssemblyGraph,
    study: &Study,
    programs: Option<&Programs>,
) -> Option<MemberTrace> {
    let p = asm
        .parts
        .iter()
        .filter_map(|p| study.get(p, p.assigned_process).map(|r| (p, r.max_disp_mm)))
        .max_by(|a, b| a.1.total_cmp(&b.1))?
        .0;
    let path = Path::new(&p.meshbin_path);
    let mesh = load_tri_mesh_mm(path).ok()?;
    let trace = probe_edges(&mesh.tris);
    if trace.is_empty() {
        return None;
    }
    let spec = Spec::default();
    let spec = programs.and_then(|m| m.get(&p.part_id)).unwrap_or(&spec);
    let processes = study.rows.get(&p.part_id)?.keys().copied().collect::<Vec<_>>();
    let reports = compare_on_mesh(
        &mesh,
        path,
        &p.part_id,
        spec,
        study.force,
        study.target,
        &processes,
        Some(trace.clone()),
    )
    .ok()?;
    let mut alternatives = Vec::new();
    for (k, r) in reports {
        let prior = study.get(p, k)?;
        if r.vertex_displacements_mm.len() != trace.len()
            || (r.max_disp_mm - prior.max_disp_mm).abs() > 1e-7
            || r.vertex_displacements_mm
                .iter()
                .flatten()
                .flatten()
                .any(|v| !v.is_finite())
        {
            continue;
        }
        alternatives.push(TraceAlternative {
            process: k,
            max_disp_mm: r.max_disp_mm,
            displacements_mm: r.vertex_displacements_mm,
        });
    }
    if !alternatives.iter().any(|m| m.process == p.assigned_process) {
        return None;
    }
    Some(MemberTrace {
        part_id: p.part_id.clone(),
        process: p.assigned_process,
        input_edges_mm: trace,
        alternatives,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn box_trace_omits_face_diagonals_and_uses_intermediate_nodes() {
        let t = probe_edges(&solid_ingest::assembly::make_box_triangles([80., 14., 4.]));
        assert!(t.len() > 12);
        for [a, b, c] in t {
            assert_eq!((0..3).filter(|&j| a[j] != c[j]).count(), 1);
            for i in 0..3 {
                assert!((a[i] + c[i] - 2. * b[i]).abs() < 0.001);
            }
        }
    }
}
