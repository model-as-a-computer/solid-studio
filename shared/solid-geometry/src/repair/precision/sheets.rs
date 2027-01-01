//! Explicit reconstruction of a supplied *surface* as a sheet with a
//! specified thickness. Keep closed components and repairable seams intact.
use super::*;

/// Some visual meshes are offset per facet, breaking both ends of a seam.
/// Match only oppositely directed rims. A cluster may move to its centroid
/// only while *all* of its original vertices stay inside the displacement
/// budget. Never collapse an edge of an input triangle.
pub(super) fn sew(soup: &mut IndexedSoup, adj: &Incidence, radius: f64) -> usize {
    if radius < 0.0001 {
        return 0;
    }
    let mut bins = HashMap::<QKey, Vec<Edge>>::new();
    let mut pairs = Vec::new();
    let key = |i: usize| soup.verts[i].map(|x| (f64::from(x) / (2. * radius)).floor() as i64);
    for (a, b) in boundary(adj) {
        let f = soup.faces[adj[&(a, b)][0]];
        let (a, b) = if sides(f).contains(&(a, b)) {
            (a, b)
        } else {
            (b, a)
        };
        let p = v(soup.verts[a]);
        let q = v(soup.verts[b]);
        for cell in cells(key(a)) {
            let Some(candidates) = bins.get(&cell) else {
                continue;
            };
            for &(d, c) in candidates {
                if a == d || b == c {
                    continue;
                }
                let e = v(soup.verts[c]);
                let h = v(soup.verts[d]);
                let distance = p.distance(e).max(q.distance(h));
                if distance <= 2. * radius
                    && (q - p).dot(h - e) > 0.95 * p.distance(q) * e.distance(h)
                {
                    pairs.push((distance, [a, b, c, d]));
                }
            }
        }
        bins.entry(key(b)).or_default().push((a, b));
    }
    pairs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut owner: Vec<_> = (0..soup.verts.len()).collect();
    let mut groups: Vec<_> = owner.iter().map(|&i| vec![i]).collect();
    let mut used = HashSet::new();
    let mut merged = 0;
    let mut points = soup.verts.clone();
    for (_, pair) in pairs {
        let [a, b, c, d] = pair;
        if used.contains(&(a, b)) || used.contains(&(d, c)) {
            continue;
        }
        let [i, j, k, l] = pair.map(|p| owner[p]);
        if i == l || j == k {
            continue;
        }
        let merge = |u: usize, w: usize| {
            if u == w {
                return Some(points[u]);
            }
            if groups[u]
                .iter()
                .any(|&x| groups[w].iter().any(|&y| adj.contains_key(&edge(x, y))))
            {
                return None;
            }
            let members = groups[u].iter().chain(&groups[w]);
            let center = members
                .clone()
                .fold(dvec3(0., 0., 0.), |p, &x| p + v(soup.verts[x]))
                * (1. / (groups[u].len() + groups[w].len()) as f64);
            members
                .clone()
                .all(|&x| v(soup.verts[x]).distance(center) <= radius)
                .then_some([center.x as f32, center.y as f32, center.z as f32])
        };
        let (Some(p), Some(q)) = (merge(i, k), merge(j, l)) else {
            continue;
        };
        if q_key_strict(p) == q_key_strict(q) {
            continue;
        }
        for (u, w, point) in [(i, k, p), (j, l, q)] {
            if u != w {
                points[u] = point;
                for x in std::mem::take(&mut groups[w]) {
                    owner[x] = u;
                    groups[u].push(x);
                }
                merged += 1;
            }
        }
        used.extend([(a, b), (d, c)]);
    }
    soup.verts = points;
    for f in &mut soup.faces {
        *f = f.map(|i| owner[i]);
    }
    merged
}

/// Process disconnected components independently. A candidate may omit
/// a patch only if the final global bidirectional bound certifies coverage.
pub(super) fn repair_patches(
    soup: &mut IndexedSoup,
    thickness: Option<f64>,
    max_edges: usize,
    limit: f64,
) -> Result<(usize, usize), String> {
    let adj = incidence(soup);
    let mut done = vec![false; soup.faces.len()];
    let mut output = Vec::new();
    let mut rebuilt = 0;
    let mut omitted = 0;
    let mut pending = Vec::new();
    for start in 0..soup.faces.len() {
        if done[start] {
            continue;
        }
        let mut group = vec![start];
        done[start] = true;
        let mut i = 0;
        let mut open = 0;
        while i < group.len() {
            let f = soup.faces[group[i]];
            for (a, b) in sides(f) {
                let fs = &adj[&edge(a, b)];
                if fs.len() == 1 {
                    open += 1;
                }
                for &j in fs {
                    if !done[j] {
                        done[j] = true;
                        group.push(j);
                    }
                }
            }
            i += 1;
        }
        // Two triangulations of a planar face can be joined around the
        // entire perimeter. Such a double cover encloses zero volume.
        // Keep one orientation as the reference for the requested sheet.
        {
            let [a, b, c] = soup.faces[start].map(|i| v(soup.verts[i]));
            let normal = (b - a).cross(c - a);
            if normal.length() < 1e-11 {
                return Err("薄片含退化面".into());
            }
            let normal = normal.normalize();
            let planar = group.iter().all(|&i| {
                soup.faces[i]
                    .iter()
                    .all(|&j| (v(soup.verts[j]) - a).dot(normal).abs() < 1e-9)
            });
            if !planar && open == 0 {
                output.extend(group.into_iter().map(|i| soup.faces[i]));
                continue;
            }
            if planar && thickness.is_some() {
                let oriented = |i: usize| {
                    let [p, q, r] = soup.faces[i].map(|j| v(soup.verts[j]));
                    (q - p).cross(r - p).dot(normal)
                };
                let sign = if group.iter().map(|&i| oriented(i)).sum::<f64>() < 0. {
                    -1.
                } else {
                    1.
                };
                group.retain(|&i| oriented(i) * sign > 0.);
            }
        }
        let mut patch = IndexedSoup {
            verts: Vec::new(),
            faces: Vec::new(),
        };
        let mut ids = HashMap::new();
        for i in group {
            patch.faces.push(soup.faces[i].map(|j| {
                *ids.entry(j).or_insert_with(|| {
                    let k = patch.verts.len();
                    patch.verts.push(soup.verts[j]);
                    k
                })
            }));
        }
        if open == 0 || !can_cap(&mut patch, max_edges, thickness.map(|_| limit)) {
            if thickness.is_some() {
                pending.push(patch);
            } else {
                omitted += 1;
            }
            continue;
        }
        let base = soup.verts.len();
        soup.verts.extend(patch.verts);
        output.extend(patch.faces.into_iter().map(|f| f.map(|j| j + base)));
    }
    soup.faces = output;
    if let Some(t) = thickness.filter(|_| !pending.is_empty()) {
        let reference = if soup.faces.is_empty() {
            None
        } else {
            Some(deviation::Coverage::new(
                soup.to_triangles(),
                limit - t * 0.5,
            )?)
        };
        for mut patch in pending {
            if reference
                .as_ref()
                .is_some_and(|c| c.covers(&patch.to_triangles()))
            {
                omitted += 1;
                continue;
            }
            offset_patch(&mut patch, t)?;
            rebuilt += 1;
            let base = soup.verts.len();
            soup.verts.extend(patch.verts);
            soup.faces
                .extend(patch.faces.into_iter().map(|f| f.map(|j| j + base)));
        }
    }
    Ok((rebuilt, omitted))
}

fn can_cap(patch: &mut IndexedSoup, max_edges: usize, limit: Option<f64>) -> bool {
    if patch.faces.len() < 3 {
        return false;
    }
    let old = patch.faces.len();
    let mut ok = fill_boundaries(patch, max_edges, true, None).is_ok();
    if ok {
        let tris = patch.to_triangles();
        let d = diagnose_mesh(&tris);
        ok = d.is_watertight
            && d.duplicate_triangles == 0
            && d.degenerate_triangles == 0
            && limit.is_none_or(|t| verify_surface_deviation(&tris[..old], &tris, t).is_ok());
    }
    if !ok {
        patch.faces.truncate(old);
    }
    ok
}

fn offset_patch(patch: &mut IndexedSoup, thickness: f64) -> Result<(), String> {
    let n = patch.verts.len();
    let mut sum = vec![dvec3(0., 0., 0.); n];
    let mut total = dvec3(0., 0., 0.);
    let mut normals = Vec::new();
    for &f in &patch.faces {
        let [a, b, c] = f.map(|j| v(patch.verts[j]));
        let normal = (b - a).cross(c - a);
        if normal.length() < 1e-11 {
            return Err("薄片含退化面".into());
        }
        for j in f {
            sum[j] = sum[j] + normal.normalize();
        }
        normals.push(normal.normalize());
        total = total + normal;
    }
    let adj = incidence(patch);
    let direction = if total.length() > 1e-11 {
        total.normalize()
    } else {
        normals[0]
    };
    let planar = normals.iter().all(|p| p.dot(direction) > 0.98);
    let mut verts = Vec::with_capacity(2 * n);
    for sign in [1., -1.] {
        for (j, &q) in patch.verts.iter().enumerate() {
            let normal = if planar {
                direction
            } else {
                if sum[j].length() < 1e-11 {
                    return Err("薄片相邻法向抵消，无法确定厚度方向".into());
                }
                sum[j].normalize()
            };
            let p = v(q) + normal * (thickness * 0.5 * sign);
            verts.push([p.x as f32, p.y as f32, p.z as f32]);
        }
    }
    let mut faces = Vec::with_capacity(2 * patch.faces.len());
    for &[a, b, c] in &patch.faces {
        faces.extend([[a, b, c], [a + n, c + n, b + n]]);
        for (i, j) in sides([a, b, c]) {
            if adj[&edge(i, j)].len() == 1 {
                faces.extend([[j, i, i + n], [j, i + n, j + n]]);
            }
        }
    }
    patch.verts = verts;
    patch.faces = faces;
    Ok(())
}
