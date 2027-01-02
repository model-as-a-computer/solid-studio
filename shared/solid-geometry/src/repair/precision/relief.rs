//! Local re-triangulation for shallow, folded surface detail. This is
//! only called for independently corroborated repeats in URDF review.
//! The measured side walls fix the rim; no offset surface or voxel grid.
use super::*;

fn exposed(s: &IndexedSoup, adj: &Incidence) -> Vec<Edge> {
    boundary(adj)
        .into_iter()
        .map(|(a, b)| {
            let f = s.faces[adj[&(a, b)][0]];
            if sides(f).contains(&(a, b)) {
                (b, a)
            } else {
                (a, b)
            }
        })
        .collect()
}

// Winding for a potential lid, in the original coordinate frame.
// A caller must supply independent evidence before adding such a face.
pub fn triangular_rims(mesh: &[Triangle]) -> Vec<Triangle> {
    let s = IndexedSoup::from_triangles(mesh, default_weld_tol());
    let edges = exposed(&s, &incidence(&s));
    if edges.len() > 96 {
        return vec![];
    }
    let mut result = Vec::new();
    for &(a, b) in &edges {
        if a >= b {
            continue;
        }
        for &(i, c) in &edges {
            if i == b && c > a && edges.contains(&(c, a)) {
                let face = [s.verts[a], s.verts[b], s.verts[c]];
                if tri_area2(&face) > 1e-10 {
                    result.push(face)
                }
            }
        }
    }
    result
}

// Oppositely directed paths must cover each other along their whole
// length. Only allow narrow cracks and T junctions, never bridge an
// unknown opening just because its rim is close to a fitted plane.
fn paired(s: &IndexedSoup, edges: &[Edge]) -> bool {
    const GAP: f64 = 0.002;
    let pos = |i: usize| v(s.verts[i]);
    edges.iter().all(|&(a, b)| {
        let axis = pos(b) - pos(a);
        let len = axis.length();
        let unit = axis * (1. / len);
        let mut ranges = Vec::new();
        for &(d, c) in edges {
            let (u, w) = (pos(c) - pos(a), pos(d) - pos(a));
            let (x, y) = (u.dot(unit), w.dot(unit));
            let (l, r) = (x.max(0.), y.min(len));
            if l >= r {
                continue;
            }
            let gap = |t: f64| (u + (w - u) * ((t - x) / (y - x)) - unit * t).length();
            if gap(l).max(gap(r)) <= GAP {
                ranges.push((l, r))
            }
        }
        ranges.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut end = 0f64;
        for (l, r) in ranges {
            if l > end + 1e-7 {
                break;
            }
            end = end.max(r);
        }
        end >= len - 1e-7
    })
}

// Require one unbranched disk, so this pass cannot erase a second wall,
// interior island or through bore.
fn disk(s: &IndexedSoup, normal: Vec3d) -> Result<Vec<[usize; 3]>, String> {
    let adj = incidence(s);
    let edges = exposed(s, &adj);
    if !(3..=96).contains(&edges.len()) {
        return Err("重铺边界规模不适用".into());
    }
    let next: HashMap<_, _> = edges.iter().copied().collect();
    let mut ring = Vec::new();
    let mut p = edges[0].0;
    for _ in 0..edges.len() {
        if ring.contains(&p) {
            return Err("重铺边界有分支或内环".into());
        }
        ring.push(p);
        p = *next.get(&p).ok_or("重铺边界中断")?;
    }
    if p != ring[0] {
        return Err("重铺边界未闭合".into());
    }
    projected_patch(&s.verts, &ring, &adj, normal)
}

// Preserve measured relief on the disk. A strict interior split cannot
// change the rim or produce a second layer. Prioritize height errors on
// broad triangles and avoid near-edge slivers and reused wall vertices.
fn detail(s: &IndexedSoup, cap: &mut Vec<[usize; 3]>, vertices: &[usize], dir: Vec3d) {
    let fixed: HashSet<_> = s.faces.iter().flatten().copied().collect();
    let pos = |i| v(s.verts[i]);
    let mut next = 0;
    let mut left = 32;
    while next < cap.len() && left > 0 {
        let f = cap[next];
        let [a, b, c] = f.map(pos);
        let n = (b - a).cross(c - a);
        let mut best = None;
        let mut score = 0.;
        let sides = sides(f).map(|(i, j)| {
            let w = dir.cross(pos(j) - pos(i));
            (pos(i), w, w.length())
        });
        for &i in vertices {
            if fixed.contains(&i) {
                continue;
            }
            let p = pos(i);
            let height = (p - a).dot(n).abs() / n.dot(dir);
            if height < 0.001 {
                continue;
            }
            let margin = sides
                .iter()
                .map(|&(q, w, d)| (p - q).dot(w) / d)
                .fold(f64::INFINITY, f64::min);
            if margin >= 0.003 && height * margin > score {
                best = Some(i);
                score = height * margin;
            }
        }
        if let Some(i) = best {
            let [a, b, c] = f;
            cap[next] = [a, b, i];
            cap.extend([[b, c, i], [c, a, i]]);
            left -= 1;
        } else {
            next += 1
        }
    }
}

fn replace_band(
    s: &IndexedSoup,
    k: usize,
    sign: f64,
    level: f64,
    depth: f64,
    require_coverage: bool,
    preserve_detail: bool,
) -> Result<IndexedSoup, String> {
    let mut shell = IndexedSoup {
        verts: s.verts.clone(),
        faces: Vec::new(),
    };
    let mut removed = 0.;
    let mut band = Vec::new();
    let mut vertices = Vec::new();
    for &f in &s.faces {
        let t = f.map(|i| s.verts[i]);
        if t.iter()
            .all(|p| sign * (p[k] as f64 - level) >= -depth - 1e-5)
        {
            removed += tri_area2(&t);
            band.push(t);
            vertices.extend(f);
        } else {
            shell.faces.push(f);
        }
    }
    if shell.faces.len() < 4 || band.len() < 3 {
        return Err("保留侧壁或表层不足".into());
    }
    let mut dir = [0.; 3];
    dir[k] = sign as f32;
    let mut cap = disk(&shell, v(dir))?;
    vertices.sort_unstable();
    vertices.dedup();
    if preserve_detail {
        detail(&shell, &mut cap, &vertices, v(dir));
    }
    let mut area = 0.;
    for f in &cap {
        area += tri_area2(&f.map(|i| s.verts[i]));
    }
    if !(0.9..=1.1).contains(&(area / removed)) {
        return Err("重铺区面积变化过大".into());
    }
    if require_coverage {
        // An unpaired seam is allowed only in a review-only interface
        // hypothesis. Check both directions on the affected band alone;
        // a nearby wall or the mating triangle cannot supply coverage.
        let lid: Vec<_> = cap.iter().map(|f| f.map(|i| s.verts[i])).collect();
        verify_surface_deviation(&band, &lid, 0.025)?;
    }
    shell.faces.extend(cap);
    Ok(shell)
}

fn finish(
    original: &[Triangle],
    shell: &IndexedSoup,
    secondary: bool,
) -> Result<Vec<Triangle>, String> {
    let result = shell.to_triangles();
    let d = diagnose_mesh(&result);
    if !d.is_watertight
        || d.shell_count != 1
        || d.degenerate_triangles + d.duplicate_triangles > 0
        || crate::registration::inspect(&result)?.defects()
    {
        return Err("重铺后拓扑未通过".into());
    }
    if let Some((a, b)) = crate::measure::SurfaceIndex::new(&result)?.non_incident_contact() {
        // A second shallow fold can be on a different wall. Both
        // crossing triangles must lie inside that wall's removal band.
        if secondary {
            let (lo, hi) = crate::bounds(&result)?;
            for k in 0..3 {
                for (sign, end) in [(-1., lo[k]), (1., hi[k])] {
                    let height = result[a]
                        .iter()
                        .chain(&result[b])
                        .map(|p| sign * (end as f64 - p[k] as f64))
                        .fold(0f64, f64::max);
                    if height > 0.025 || hi[k] - lo[k] < 0.1 {
                        continue;
                    }
                    for preserve in [true, false] {
                        for depth in [height, 0.015, 0.02, 0.025] {
                            if depth < height {
                                continue;
                            }
                            if let Ok(other) =
                                replace_band(shell, k, sign, end as f64, depth, false, preserve)
                            {
                                if let Ok(mesh) = finish(original, &other, false) {
                                    return Ok(mesh);
                                }
                            }
                        }
                    }
                }
            }
        }
        return Err(format!("重铺后非邻面相交 {a}/{b}"));
    }
    crate::dfm::volume_mm3(&result)?;
    verify_surface_deviation(original, &result, DEFAULT_PRECISION_MM)?;
    Ok(result)
}

/// The input may contain an independently witnessed mating triangle.
/// The caller also checks against the original *without* that face.
pub fn retile_seams(
    original: &[Triangle],
    interface: Option<Triangle>,
) -> Result<Vec<Triangle>, String> {
    if original.len() > 4096 {
        return Err("超出局部重铺规模".into());
    }
    let mut input = original.to_vec();
    if let Some(f) = interface {
        if !triangular_rims(original).contains(&f) {
            return Err("邻件支持面与边界不符".into());
        }
        input.push(f);
    }
    let original = input.as_slice();
    let (lo, hi) = crate::bounds(original)?;
    let mut s = IndexedSoup::from_triangles(original, default_weld_tol());
    if s.to_triangles() != original {
        return Err("接缝索引会改变原面".into());
    }
    let adj = incidence(&s);
    let edges = exposed(&s, &adj);
    if !(3..=96).contains(&edges.len()) || adj.values().any(|v| v.len() > 2) {
        return Err("开放边或非流形不适用".into());
    }
    let unpaired = !paired(&s, &edges);
    if unpaired && interface.is_none() {
        return Err("开放边缺少反向实测边链".into());
    }
    // Opposite paths can live on two perpendicular sides. Subdivide
    // exact chains first; only fall back to the two-wall pass when all
    // seams close and there is still a measured crossing.
    let on_one_wall = (0..3).any(|k| {
        [lo[k], hi[k]].iter().any(|end| {
            edges
                .iter()
                .all(|&(a, b)| [a, b].iter().all(|&i| (s.verts[i][k] - end).abs() <= 0.025))
        })
    });
    if !on_one_wall {
        if unpaired {
            return Err("缺口跨越多个表面".into());
        }
        let mut split = IndexedSoup {
            verts: s.verts.clone(),
            faces: s.faces.clone(),
        };
        let mut count = edges.len();
        loop {
            let adj = incidence(&split);
            split_junctions(&mut split, &adj, 0.0001);
            let left = boundary(&incidence(&split)).len();
            if left == 0 {
                s = split;
                break;
            }
            if left >= count {
                return Err("跨面接缝无法精确细分".into());
            }
            count = left;
        }
    }
    let mut last = "接缝不在同一浅表层".to_string();
    for k in 0..3 {
        for (sign, end) in [(-1., lo[k]), (1., hi[k])] {
            let above = edges
                .iter()
                .flat_map(|&(a, b)| [a, b])
                .map(|i| sign * (end as f64 - s.verts[i][k] as f64))
                .filter(|d| on_one_wall || *d <= 0.025)
                .reduce(f64::max);
            let Some(above) = above else { continue };
            let h = end as f64 - sign * above;
            if above > 0.025 || hi[k] - lo[k] < 0.1 {
                continue;
            }
            // Try the narrowest band first. Never remove more than
            // half the precision budget in the normal direction.
            for preserve in [true, false] {
                for depth in [0., 0.002, 0.005, 0.008, 0.010, 0.015, 0.020] {
                    if depth + above > 0.025 {
                        break;
                    }
                    match replace_band(&s, k, sign, h, depth, unpaired, preserve)
                        .and_then(|shell| finish(original, &shell, true))
                    {
                        Ok(mesh) if interface.is_none_or(|t| mesh.contains(&t)) => return Ok(mesh),
                        Ok(_) => last = "邻件支持面未保留".into(),
                        Err(e) => last = e,
                    }
                }
            }
        }
    }
    Err(last)
}
