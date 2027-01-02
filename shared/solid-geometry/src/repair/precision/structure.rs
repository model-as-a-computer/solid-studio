//! Local untangling for structural URDF surfaces. The output is for independent review.
use super::*;
use crate::mesh_index::Index;

/// Disallow a reconstructed lid across the axis of an observed bore,
/// including either mouth. Check triangle interiors as well as the rim.
pub fn blocks_bore(caps: &[Triangle], wall: &crate::brep_step::interfaces::Band) -> bool {
    if !wall.bore {
        return false;
    }
    let [x, y, z] = wall.center_mm;
    let center = dvec3(x, y, z);
    let [x, y, z] = wall.axis;
    let dir = dvec3(x, y, z);
    caps.iter().any(|t| {
        let [a, b, c] = t.map(v);
        let n = (b - a).cross(c - a);
        let q = n.dot(dir);
        if q.abs() < 1e-12 {
            return false;
        }
        let z = (a - center).dot(n) / q;
        if z.abs() > wall.length_mm * 0.5 + 0.05 {
            return false;
        }
        let p = center + dir * z;
        [(a, b), (b, c), (c, a)]
            .into_iter()
            .all(|(u, w)| (w - u).cross(p - u).dot(n) >= -1e-9 * n.length_sq())
    })
}

#[derive(Default, Serialize, Deserialize)]
pub struct Audit {
    pub open_edges: usize,
    pub crossings: usize,
    pub max_separation_mm: f64,
    pub boundary_groups: Vec<(usize, f64)>,
    pub moved_vertices: usize,
    pub max_shift_mm: f64,
    pub filled: usize,
}

fn groups(s: &IndexedSoup, edges: &[Edge]) -> Vec<(usize, f64)> {
    let mut neighbors = HashMap::<usize, Vec<usize>>::new();
    for &(a, b) in edges {
        neighbors.entry(a).or_default().push(b);
        neighbors.entry(b).or_default().push(a);
    }
    let mut seen = HashSet::new();
    let mut groups = Vec::new();
    for &(a, _) in edges {
        if seen.contains(&a) {
            continue;
        }
        let mut stack = vec![a];
        let mut count = 0;
        let mut lo = v(s.verts[a]);
        let mut hi = lo;
        while let Some(i) = stack.pop() {
            if seen.insert(i) {
                lo = lo.min(v(s.verts[i]));
                hi = hi.max(v(s.verts[i]));
                count += neighbors[&i].len();
                stack.extend(neighbors[&i].iter().copied());
            }
        }
        groups.push((count / 2, (hi - lo).length()));
    }
    groups.sort_by(|a, b| b.1.total_cmp(&a.1));
    groups
}

// Minimise the largest vertex correction needed to put two triangles on
// opposite sides of a plane. Orient the normal from the first to the second.
fn separate(a: [Vec3d; 3], b: [Vec3d; 3]) -> (f64, Vec3d, f64) {
    let edges = |[x, y, z]: [Vec3d; 3]| [y - x, z - y, x - z];
    let (u, w) = (edges(a), edges(b));
    let (na, nb) = (u[0].cross(u[1]), w[0].cross(w[1]));
    let mut best = (f64::INFINITY, na, 0.);
    let mut consider = |n: Vec3d| {
        if n.length() < 1e-14 {
            return;
        }
        for sign in [1., -1.] {
            let axis = n * (sign / n.length());
            let hi = a
                .iter()
                .map(|p| p.dot(axis))
                .fold(f64::NEG_INFINITY, f64::max);
            let lo = b.iter().map(|p| p.dot(axis)).fold(f64::INFINITY, f64::min);
            if hi - lo < best.0 {
                best = (hi - lo, axis, (hi + lo) * 0.5)
            }
        }
    };
    consider(na);
    consider(nb);
    for x in u {
        for y in w {
            consider(x.cross(y));
        }
    }
    for i in 0..3 {
        consider(na.cross(u[i]));
        consider(nb.cross(w[i]));
    }
    best
}

fn resolve(s: &mut IndexedSoup, audit: &mut Audit) -> Result<(), String> {
    let initial = s.verts.clone();
    let points = |s: &IndexedSoup, i: usize| s.faces[i].map(|j| v(s.verts[j]));
    let mut last = usize::MAX;
    for step in 0..12 {
        let mesh = s.to_triangles();
        let pairs = Index::new(&mesh).self_contacts(&mesh, 2048)?;
        if step == 0 {
            audit.crossings = pairs.len();
            for &(i, j) in &pairs {
                audit.max_separation_mm = audit
                    .max_separation_mm
                    .max(separate(points(s, i), points(s, j)).0);
            }
        }
        if pairs.is_empty() {
            for f in &s.faces {
                let normal = |p: &[Point]| {
                    let [a, b, c] = f.map(|i| v(p[i]));
                    (b - a).cross(c - a)
                };
                let n = normal(&initial);
                if n.dot(normal(&s.verts)) < 0.2 * n.length_sq() {
                    return Err("局部调整可能翻面".into());
                }
            }
            audit.moved_vertices = s.verts.iter().zip(&initial).filter(|(a, b)| a != b).count();
            return Ok(());
        }
        if step > 4 && pairs.len() >= last {
            return Err(format!("仍有 {} 对非邻面相交", pairs.len()));
        }
        last = pairs.len();
        for (i, j) in pairs {
            let (gap, axis, mid) = separate(points(s, i), points(s, j));
            if gap < -0.0005 {
                continue;
            }
            for (face, sign) in [(i, -1.), (j, 1.)] {
                for k in s.faces[face] {
                    let p = v(s.verts[k]);
                    let dist = 0.001 - sign * (p.dot(axis) - mid);
                    if dist <= 0. {
                        continue;
                    }
                    let q = p + axis * (dist * sign);
                    s.verts[k] = [q.x as f32, q.y as f32, q.z as f32];
                    let shift = (v(s.verts[k]) - v(initial[k])).length();
                    if shift > 0.049 {
                        return Err(format!("分离交叉需移动顶点 {shift:.5} mm"));
                    }
                    audit.max_shift_mm = audit.max_shift_mm.max(shift);
                }
            }
        }
    }
    Err("非邻面分离未收敛".into())
}

pub fn rebuild(raw: &[Triangle], audit: &mut Audit) -> Result<Vec<Triangle>, String> {
    let mesh = review_mesh(raw, audit)?;
    verify_surface_deviation(raw, &mesh, DEFAULT_PRECISION_MM)?;
    Ok(mesh)
}

/// Review geometry only. The caller must verify deviation independently
/// after round trip. Never pass this output directly to a repair command.
pub fn review_mesh(raw: &[Triangle], audit: &mut Audit) -> Result<Vec<Triangle>, String> {
    *audit = Audit::default();
    crate::bounds(raw)?;
    audit.open_edges = diagnose_mesh(raw).open_edges;
    let mut s = IndexedSoup::from_triangles(raw, default_weld_tol());
    if s.to_triangles() != raw {
        return Err("原始面无法无损索引".into());
    }
    let adj = incidence(&s);
    let edges = boundary(&adj);
    audit.open_edges = edges.len();
    audit.boundary_groups = groups(&s, &edges);
    if adj.values().any(|v| v.len() > 2) {
        return Err("存在多重边".into());
    }
    if edges.len() > 512 {
        return Err("开放边数量超出局部重构范围".into());
    }
    resolve(&mut s, audit)?;
    if !edges.is_empty() {
        split_junctions(&mut s, &adj, 0.0001);
        audit.filled = fill_boundaries(&mut s, 96, true, None)?;
    }
    let mesh = s.to_triangles();
    crate::dfm::volume_mm3(&mesh)?;
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dent(depth: f32) -> Vec<Triangle> {
        let a = [0., 0., 0.];
        let b = [40., 0., 0.];
        let c = [0., 40., 0.];
        let d = [40., 40., 0.];
        let up = |[x, y, _]: Point| [x, y, 5.];
        let mut mesh = vec![[a, c, b], [b, c, d]];
        let apex = [12., 13., -depth];
        for (p, q) in [(a, b), (b, d), (d, c), (c, a)] {
            mesh.extend([[p, q, up(q)], [p, up(q), up(p)], [up(p), up(q), apex]]);
        }
        mesh
    }
    #[test]
    fn shallow_crossing_is_removed_without_moving_remote_vertices() {
        let mesh = dent(0.012);
        let mut audit = Audit::default();
        let fixed = rebuild(&mesh, &mut audit).unwrap();
        assert!(audit.crossings > 0 && audit.moved_vertices > 0 && audit.max_shift_mm < 0.05);
        assert!(Index::new(&fixed)
            .self_contacts(&fixed, 1)
            .unwrap()
            .is_empty());
        assert_eq!(fixed[1][2], mesh[1][2]);
        verify_surface_deviation(&mesh, &fixed, DEFAULT_PRECISION_MM).unwrap();
    }
    #[test]
    fn deep_crossings_and_missing_wall_fail_closed() {
        assert!(rebuild(&dent(0.7), &mut Audit::default()).is_err());
        let mut open = dent(-0.5);
        open.remove(2);
        assert!(rebuild(&open, &mut Audit::default()).is_err());
    }
}
