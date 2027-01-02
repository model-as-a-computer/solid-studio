//! Local repairs only. Keep existing coordinates as anchors, and never smooth
//! or resample the rest of the part.
use super::*;
use crate::mesh_index::v;
use makepad_csg_math::{dvec3, Vec3d};

pub(super) mod relief;
mod sheets;
pub mod structure;

type Edge = (usize, usize);
type Incidence = HashMap<Edge, Vec<usize>>;

fn edge(a: usize, b: usize) -> Edge {
    (a.min(b), a.max(b))
}
fn sides([a, b, c]: [usize; 3]) -> [Edge; 3] {
    [(a, b), (b, c), (c, a)]
}
fn incidence(soup: &IndexedSoup) -> Incidence {
    let mut adj = Incidence::with_capacity(soup.faces.len() * 2);
    for (i, &face) in soup.faces.iter().enumerate() {
        for (a, b) in sides(face) {
            adj.entry(edge(a, b)).or_default().push(i);
        }
    }
    adj
}

fn boundary(adj: &Incidence) -> Vec<Edge> {
    let mut open: Vec<_> = adj
        .iter()
        .filter_map(|(&e, fs)| (fs.len() == 1).then_some(e))
        .collect();
    open.sort_unstable();
    open
}

pub(super) fn cells([x, y, z]: QKey) -> impl Iterator<Item = QKey> {
    (-1..=1).flat_map(move |i| {
        (-1..=1).flat_map(move |j| {
            (-1..=1).map(move |k| {
                [
                    x.saturating_add(i),
                    y.saturating_add(j),
                    z.saturating_add(k),
                ]
            })
        })
    })
}

/// Retry ambiguous multi-way seams where no one-to-one pairing exists.
/// Only defective edges supply anchors. Do not merge across healthy edges
/// or accumulate drift through a chain of nearby points.
fn stitch_clusters(soup: &mut IndexedSoup, adj: &Incidence, tol: f64) -> usize {
    if tol <= 0.0 {
        return 0;
    }
    let mut ids = Vec::new();
    for (&(a, b), fs) in adj {
        if fs.len() != 2 {
            ids.extend([a, b]);
        }
    }
    ids.sort_unstable();
    ids.dedup();
    let mut anchors: HashMap<QKey, Vec<usize>> = HashMap::new();
    let mut mapped = HashMap::new();
    for i in ids {
        let cell = soup.verts[i].map(|x| (f64::from(x) / tol).floor() as i64);
        let p = v(soup.verts[i]);
        let mut best = None;
        let mut distance = tol;
        for key in cells(cell) {
            let Some(group) = anchors.get(&key) else {
                continue;
            };
            for &j in group {
                let d = p.distance(v(soup.verts[j]));
                if d <= distance && !adj.get(&edge(i, j)).is_some_and(|fs| fs.len() == 2) {
                    (distance, best) = (d, Some(j));
                }
            }
        }
        if let Some(j) = best {
            mapped.insert(i, j);
        } else {
            anchors.entry(cell).or_default().push(i);
        }
    }
    if !mapped.is_empty() {
        for i in soup.faces.iter_mut().flatten() {
            if let Some(&j) = mapped.get(i) {
                *i = j;
            }
        }
        soup.faces.retain(|&[a, b, c]| a != b && a != c && b != c);
        soup.dedup_faces();
    }
    mapped.len()
}

/// Find matching open half-edges across spatial hash cells. Test both ends in
/// Euclidean distance and cap movement by local edge length. Never round the
/// part to a coarser grid, collapse an existing edge, or chain multiple snaps.
fn stitch(soup: &mut IndexedSoup, adj: &Incidence, tol: f64) -> usize {
    if tol <= 0.0 {
        return 0;
    }
    let open = boundary(adj);
    let cell = |i: usize| soup.verts[i].map(|x| (f64::from(x) / tol).floor() as i64);
    let pos = |i: usize| v(soup.verts[i]);
    let mut bins: HashMap<QKey, Vec<Edge>> = HashMap::new();
    for &(a, b) in &open {
        bins.entry(cell(a)).or_default().push((a, b));
        bins.entry(cell(b)).or_default().push((b, a));
    }
    let mut pairs = Vec::new();
    for (a, b) in open {
        let cap = tol.min(pos(a).distance(pos(b)) * 0.02);
        for key in cells(cell(a)) {
            let Some(others) = bins.get(&key) else {
                continue;
            };
            for &(c, d) in others {
                if (a, b) >= edge(c, d)
                    || a == d
                    || b == c
                    || adj.contains_key(&edge(a, c))
                    || adj.contains_key(&edge(b, d))
                {
                    continue;
                }
                let distance = pos(a).distance(pos(c)).max(pos(b).distance(pos(d)));
                if distance <= cap.min(pos(c).distance(pos(d)) * 0.02) {
                    pairs.push((distance, (a, b, c, d)));
                }
            }
        }
    }
    pairs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut mate = HashMap::new();
    let mut used = HashSet::new();
    for (_, (a, b, c, d)) in pairs {
        if used.contains(&(a, b)) || used.contains(&edge(c, d)) {
            continue;
        }
        let matches = [(a, c), (b, d)];
        if matches.iter().any(|&(i, j)| {
            i != j
                && (mate.get(&i).is_some_and(|&m| m != j) || mate.get(&j).is_some_and(|&m| m != i))
        }) {
            continue;
        }
        used.insert((a, b));
        used.insert(edge(c, d));
        for (i, j) in matches {
            if i != j {
                mate.insert(i, j);
                mate.insert(j, i);
            }
        }
    }
    if !mate.is_empty() {
        for i in soup.faces.iter_mut().flatten() {
            if let Some(&j) = mate.get(i) {
                *i = (*i).min(j);
            }
        }
    }
    mate.len() / 2
}

/// Split the long side of a T junction along an existing chain of shorter
/// boundary edges. Search from the endpoint, never across unrelated sheets.
fn split_junctions(soup: &mut IndexedSoup, adj: &Incidence, tol: f64) -> usize {
    let open = boundary(adj);
    let mut neighbors: HashMap<usize, Vec<usize>> = HashMap::new();
    for &(a, b) in &open {
        neighbors.entry(a).or_default().push(b);
        neighbors.entry(b).or_default().push(a);
    }
    let mut touched = HashSet::new();
    let mut count = 0;
    for (a, b) in open {
        let fi = adj[&(a, b)][0];
        if touched.contains(&fi) {
            continue;
        }
        let f = soup.faces[fi];
        let (a, b) = if sides(f).contains(&(a, b)) {
            (a, b)
        } else {
            (b, a)
        };
        let opposite = *f.iter().find(|&&i| i != a && i != b).unwrap();
        let start = v(soup.verts[a]);
        let axis = v(soup.verts[b]) - start;
        let len = axis.length();
        let cap = tol.min(len * 0.01);
        let mut chain = vec![a];
        let mut t = 0.0;
        let mut current = a;
        while current != b && chain.len() <= 512 {
            let mut best = None;
            for &next in &neighbors[&current] {
                if next == opposite || (current == a && next == b) {
                    continue;
                }
                let p = v(soup.verts[next]) - start;
                let along = p.dot(axis) / axis.length_sq();
                if along <= t || along > 1.0 || (p - axis * along).length() > cap {
                    continue;
                }
                if best.is_none_or(|(s, _)| along < s) {
                    best = Some((along, next));
                }
            }
            let Some((s, next)) = best else { break };
            chain.push(next);
            current = next;
            t = s;
        }
        if current == b {
            touched.insert(fi);
            soup.faces[fi] = [a, chain[1], opposite];
            for pair in chain[1..].windows(2) {
                soup.faces.push([pair[0], pair[1], opposite]);
                count += 1;
            }
        }
    }
    count
}

/// Two sides of a crack can both be subdivided, with no complete chain
/// across any single edge. Insert a shared breakpoint on the longer edge
/// first. Each edit has to consume an existing open segment.
fn conform_seams(soup: &mut IndexedSoup, tol: f64) -> usize {
    let mut count = 0;
    for _ in 0..16 {
        let adj = incidence(soup);
        let open = boundary(&adj);
        let mut neighbors = HashMap::<usize, Vec<usize>>::new();
        for &(a, b) in &open {
            neighbors.entry(a).or_default().push(b);
            neighbors.entry(b).or_default().push(a);
        }
        let mut used = HashSet::new();
        for (a, b) in open {
            let fi = adj[&(a, b)][0];
            if used.contains(&fi) {
                continue;
            }
            let f = soup.faces[fi];
            let c = *f.iter().find(|&&i| i != a && i != b).unwrap();
            let pos = |i: usize| v(soup.verts[i]);
            let axis = pos(b) - pos(a);
            let cap = tol.min(0.002).min(axis.length() * 0.01);
            let mut best = None;
            for (u, towards) in [(a, b), (b, a)] {
                for &p in &neighbors[&u] {
                    if p == towards || p == c || adj.contains_key(&edge(c, p)) {
                        continue;
                    }
                    let side = adj[&edge(u, p)][0];
                    if used.contains(&side)
                        || sides(f).contains(&(u, towards))
                            == sides(soup.faces[side]).contains(&(u, p))
                    {
                        continue;
                    }
                    let s = (pos(p) - pos(a)).dot(axis) / axis.length_sq();
                    if s <= 0. || s >= 1. {
                        continue;
                    }
                    let d = (pos(p) - pos(a) - axis * s).length();
                    if d <= cap && best.is_none_or(|(min, _, _)| d < min) {
                        best = Some((d, p, side));
                    }
                }
            }
            if let Some((_, p, side)) = best {
                let (a, b) = if sides(f).contains(&(a, b)) {
                    (a, b)
                } else {
                    (b, a)
                };
                let pair = [[a, p, c], [p, b, c]];
                if pair
                    .iter()
                    .any(|t| tri_area2(&t.map(|j| soup.verts[j])) < 1e-10)
                {
                    continue;
                }
                soup.faces[fi] = pair[0];
                soup.faces.push(pair[1]);
                used.extend([fi, side]);
                count += 1;
            }
        }
        if used.is_empty() {
            break;
        }
    }
    count
}

/// Simplify very short rim edges only when the link condition holds.
/// Prefer the higher-valence endpoint and reject chained collapses or
/// flips of incident triangles. The entire candidate is checked afterwards.
fn simplify_rims(soup: &mut IndexedSoup, limit: f64) -> usize {
    let adj = incidence(soup);
    let mut neighbors = vec![Vec::new(); soup.verts.len()];
    let mut fans = vec![Vec::new(); soup.verts.len()];
    for (i, &f) in soup.faces.iter().enumerate() {
        for (u, w) in sides(f) {
            neighbors[u].push(w);
            neighbors[w].push(u);
            fans[u].push(i);
        }
    }
    let pos = |i| v(soup.verts[i]);
    let mut edges: Vec<_> = boundary(&adj)
        .into_iter()
        .filter_map(|(a, b)| {
            let d = pos(a).distance(pos(b));
            (d <= limit).then_some((d, a, b))
        })
        .collect();
    edges.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut locked = HashSet::new();
    let mut removed = HashSet::new();
    for (_, a, b) in edges {
        if locked.contains(&a) || locked.contains(&b) {
            continue;
        }
        let fi = adj[&(a, b)][0];
        let Some(&c) = soup.faces[fi].iter().find(|&&i| i != a && i != b) else {
            continue;
        };
        if neighbors[a]
            .iter()
            .any(|&i| i != c && neighbors[b].contains(&i))
        {
            continue;
        }
        let mut directions = [(a, b), (b, a)];
        directions.sort_by_key(|&(from, _)| fans[from].len());
        for (from, to) in directions {
            if fans[from].len() < 2 {
                continue;
            }
            let normal = |[x, y, z]: [usize; 3]| (pos(y) - pos(x)).cross(pos(z) - pos(x));
            let moved = |f: [usize; 3]| f.map(|j| if j == from { to } else { j });
            if !fans[from].iter().all(|&id| {
                if id == fi {
                    return true;
                }
                let f = soup.faces[id];
                let n = normal(f);
                let m = normal(moved(f));
                m.length() > 1e-10 && n.dot(m) > 0.
            }) {
                continue;
            }
            for &i in &fans[from] {
                soup.faces[i] = moved(soup.faces[i]);
            }
            removed.insert(fi);
            locked.extend([a, b]);
            locked.extend(neighbors[from].iter().copied());
            locked.extend(neighbors[to].iter().copied());
            break;
        }
    }
    let mut i = 0;
    soup.faces.retain(|_| {
        i += 1;
        !removed.contains(&(i - 1))
    });
    removed.len()
}

/// Retain a projecting triangular ridge with a single attached edge. Inset
/// the foot on one adjoining face, then connect the apex to that foot.
/// This leaves the original ridge and both ends of its attachment fixed.
fn retain_ridge(soup: &mut IndexedSoup, adj: &Incidence, patch: &[usize], limit: f64) -> bool {
    // The second foot uses 20% of the budget. Keep at least four
    // quantization cells between the new seam and the original one.
    if patch.len() > 2 || limit * 0.2 < 4.0 * 0.0001 {
        return false;
    }
    let fi = patch[0];
    let f = soup.faces[fi];
    let Some((u, vv)) = sides(f)
        .into_iter()
        .find(|&(a, b)| adj[&edge(a, b)].len() == 3)
    else {
        return false;
    };
    if sides(f)
        .into_iter()
        .filter(|&(a, b)| adj[&edge(a, b)].len() == 1)
        .count()
        != 3 - patch.len()
    {
        return false;
    }
    let c = *f.iter().find(|&&i| i != u && i != vv).unwrap();
    let mid = (v(soup.verts[u]) + v(soup.verts[vv])) * 0.5;
    let normal = (v(soup.verts[vv]) - v(soup.verts[u])).cross(v(soup.verts[c]) - mid);
    if normal.length() < 1e-10 {
        return false;
    }
    let height = normal.length() / v(soup.verts[u]).distance(v(soup.verts[vv]));
    if height < limit * 0.8 && patch.len() == 1 {
        return false;
    }
    let mut best = None;
    for &id in &adj[&edge(u, vv)] {
        if id == fi {
            continue;
        }
        let g = soup.faces[id];
        if !g.contains(&u) || !g.contains(&vv) {
            continue;
        }
        let d = *g.iter().find(|&&i| i != u && i != vv).unwrap();
        let dir = v(soup.verts[d]) - mid;
        if dir.length() < 1e-10 {
            continue;
        }
        let p = mid + dir * (0.25f64.min(limit.min(height) * 0.4 / dir.length()));
        let q = [p.x as f32, p.y as f32, p.z as f32];
        let score = normal.dot(v(q) - mid).abs() / normal.length();
        if best.is_none_or(|(s, _, _, _)| score > s) {
            best = Some((score, id, d, q));
        }
    }
    let Some((score, id, d, mut q)) = best else {
        return false;
    };
    if score <= 0.00025 {
        if height < 0.05 || limit < 0.01 {
            return false;
        }
        let p = v(q) + normal.normalize() * limit * 0.12;
        q = [p.x as f32, p.y as f32, p.z as f32];
    }
    let (a, b) = if sides(soup.faces[id]).contains(&(u, vv)) {
        (u, vv)
    } else {
        (vv, u)
    };
    let m = soup.verts.len();
    if patch.len() == 2 {
        let fi2 = patch[1];
        let second = soup.faces[fi2];
        let Some(&tip) = second.iter().find(|i| !f.contains(i)) else {
            return false;
        };
        let (u, w) = if second.contains(&b) { (b, c) } else { (c, a) };
        if !second.contains(&u) || !second.contains(&w) {
            return false;
        }
        let axis =
            (v(soup.verts[w]) - v(soup.verts[u])).cross(v(soup.verts[tip]) - v(soup.verts[u]));
        if axis.length() < 1e-10 {
            return false;
        }
        let n = normal.normalize();
        let shift = (n + axis.normalize() * axis.dot(n).signum()).normalize();
        let offset = shift * (v(q) - mid).dot(n).signum() * limit.min(height) * 0.2;
        let p = (v(soup.verts[u]) + v(soup.verts[w])) * 0.5 + offset;
        soup.verts.push(q);
        soup.verts.push([p.x as f32, p.y as f32, p.z as f32]);
        soup.faces[fi2] = [w, u, tip];
        soup.faces.extend([
            [u, m, m + 1],
            [m, w, m + 1],
            [u, m + 1, tip],
            [m + 1, w, tip],
        ]);
        soup.faces.push(if u == b { [m, a, c] } else { [b, m, c] });
    } else {
        soup.verts.push(q);
        soup.faces.extend([[m, a, c], [b, m, c]]);
    }
    soup.faces[id] = [a, m, d];
    soup.faces[fi] = [a, b, c];
    soup.faces.push([m, b, d]);
    true
}

/// A fin can be a whole triangulated strip or an internal partition. Walk
/// manifold patches, removing a spare sheet only if every affected crowded
/// edge is left with an even number of faces (at least two).
fn remove_spare_sheets(
    soup: &mut IndexedSoup,
    adj: &Incidence,
    preserve: bool,
    limit: f64,
) -> (usize, usize, usize) {
    let mut seeds: Vec<_> = adj
        .values()
        .filter(|fs| fs.len() > 2 && fs.len() % 2 == 1)
        .flatten()
        .copied()
        .collect();
    seeds.sort_unstable();
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for seed in seeds {
        if !seen.insert(seed) {
            continue;
        }
        let mut patch = vec![seed];
        let mut crowded = HashMap::<Edge, usize>::new();
        let mut has_open = false;
        let mut i = 0;
        while i < patch.len() {
            for (a, b) in sides(soup.faces[patch[i]]) {
                let e = edge(a, b);
                match adj[&e].as_slice() {
                    [_] => has_open = true,
                    &[u, w] => {
                        let next = if u == patch[i] { w } else { u };
                        if seen.insert(next) {
                            patch.push(next);
                        }
                    }
                    _ => *crowded.entry(e).or_default() += 1,
                }
            }
            i += 1;
        }
        if crowded.iter().all(|(e, &n)| {
            let remaining = adj[e].len() - n;
            remaining >= 2 && remaining % 2 == 0
        }) {
            candidates.push((!has_open, patch, crowded));
        }
    }
    candidates.sort_by_key(|(closed, patch, _)| (*closed, patch.len(), patch[0]));
    let mut resolved = HashSet::new();
    let mut interfaces = Vec::new();
    let mut ridges = 0;
    let mut remove = HashSet::new();
    for (closed, patch, crowded) in candidates {
        if crowded.keys().all(|e| !resolved.contains(e)) {
            let contacts = crowded.len();
            resolved.extend(crowded.into_keys());
            if preserve && (closed || contacts >= 2) {
                for fi in patch {
                    let [a, b, c] = soup.faces[fi];
                    interfaces.push([b, a, c]);
                }
            } else if preserve && retain_ridge(soup, adj, &patch, limit) {
                ridges += 1;
            } else {
                remove.extend(patch);
            }
        }
    }
    if !remove.is_empty() {
        let mut fi = 0;
        soup.faces.retain(|_| {
            fi += 1;
            !remove.contains(&(fi - 1))
        });
    }
    let restored = interfaces.len();
    soup.faces.extend(interfaces);
    (remove.len(), ridges, restored)
}

/// Subdivide only long boundary edges at an existing measured T junction.
/// Preserve every input vertex and winding. Fail closed on holes, crossings
/// or any failed precision check. The T vertex must be within 0.0001 mm.
pub fn subdivide_seams(original: &[Triangle]) -> Result<Vec<Triangle>, String> {
    crate::bounds(original)?;
    let soup = IndexedSoup::from_triangles(original, default_weld_tol());
    if soup.to_triangles() != original {
        return Err("接缝索引会移动原始顶点".into());
    }
    finish_seams(original, soup)
}

fn finish_seams(original: &[Triangle], mut soup: IndexedSoup) -> Result<Vec<Triangle>, String> {
    let mut open = boundary(&incidence(&soup)).len();
    if open == 0 || open > 96 {
        return Err("接缝开放边数量不适用".into());
    }
    while open > 0 {
        let adj = incidence(&soup);
        split_junctions(&mut soup, &adj, 0.0001);
        let remaining = boundary(&incidence(&soup)).len();
        if remaining >= open {
            return Err(format!("长边细分后仍有 {remaining} 条开放边"));
        }
        open = remaining;
    }
    let result = soup.to_triangles();
    let d = diagnose_mesh(&result);
    if d.shell_count != 1
        || !d.is_watertight
        || d.duplicate_triangles != 0
        || d.degenerate_triangles != 0
        || crate::registration::inspect(&result)?.defects()
    {
        return Err(format!(
            "接缝拓扑未通过 · 反向边 {} · 非流形边 {}",
            d.flipped_edges, d.non_manifold_edges
        ));
    }
    if let Some((a, b)) = crate::measure::SurfaceIndex::new(&result)?.non_incident_contact() {
        return Err(format!("接缝细分后非邻面相交 {a}/{b}"));
    }
    crate::dfm::volume_mm3(&result)?;
    verify_surface_deviation(original, &result, DEFAULT_PRECISION_MM)?;
    Ok(result)
}

/// Review-only reconstruction using an independent, placed reference.
/// The window limits the inferred faces relative to that reference. This
/// does not certify the deviation from the input or authorize repair.
pub fn infer_caps(
    observed: &[Triangle],
    reference: &[Triangle],
    window_mm: f64,
) -> Result<Vec<Triangle>, String> {
    crate::bounds(observed)?;
    crate::bounds(reference)?;
    if !window_mm.is_finite() || window_mm <= 0. {
        return Err("参照件距离窗口无效".into());
    }
    let mut soup = IndexedSoup::from_triangles(observed, 0.0001);
    let n = observed.len();
    if soup.to_triangles() != observed || incidence(&soup).values().any(|v| v.len() > 2) {
        return Err("边界重合、退化或非流形，无法保留全部原面".into());
    }
    let support = deviation::Coverage::new(reference.to_vec(), window_mm)?;
    if fill_boundaries(&mut soup, 96, true, Some(&support))? == 0 {
        return Err("未找到开放边界".into());
    }
    let result = soup.to_triangles();
    if result[..n] != *observed || !support.covers(&result[n..]) {
        return Err("补面缺少参照件支持".into());
    }
    let d = diagnose_mesh(&result);
    if !d.is_watertight || d.shell_count != 1 || d.duplicate_triangles != 0
        || d.degenerate_triangles != 0 || crate::registration::inspect(&result)?.defects()
        || crate::measure::SurfaceIndex::new(&result)?.non_incident_contact().is_some()
    {
        return Err("补面未通过单壳闭合与相交检查".into());
    }
    crate::dfm::volume_mm3(&result)?;
    Ok(result)
}

/// Split a directed boundary walk at repeated vertices. This handles holes
/// touching at a vertex without drawing a diagonal between the two loops.
fn fill_boundaries(
    soup: &mut IndexedSoup,
    max_edges: usize,
    spatial: bool,
    reference: Option<&deviation::Coverage>,
) -> Result<usize, String> {
    let mut adj = incidence(soup);
    let mut next: HashMap<usize, Vec<usize>> = HashMap::new();
    for (a, b) in boundary(&adj) {
        let f = soup.faces[adj[&(a, b)][0]];
        let (from, to) = if sides(f).contains(&(a, b)) {
            (b, a)
        } else {
            (a, b)
        };
        next.entry(from).or_default().push(to);
    }
    let mut starts: Vec<_> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut filled = 0;
    for start in starts {
        while !next[&start].is_empty() {
            let mut path = vec![start];
            let mut at = HashMap::from([(start, 0)]);
            while let Some(&cur) = path.last() {
                let w = next
                    .get_mut(&cur)
                    .and_then(Vec::pop)
                    .ok_or("边界无法闭环，拒绝应用")?;
                if let Some(&i) = at.get(&w) {
                    let ring = &path[i..];
                    if ring.len() < 3 || ring.len() > max_edges {
                        return Err(format!(
                            "孔洞有 {} 条边，无法在 {max_edges} 条边限制内重构",
                            ring.len()
                        ));
                    }
                    let patch = match triangulate(&soup.verts, ring, &adj) {
                        Ok(patch)
                            if ring.len() > 96
                                || reference.is_none_or(|r| {
                                    patch.iter().all(|f| r.covers(&[f.map(|i| soup.verts[i])]))
                                }) =>
                        {
                            patch
                        }
                        _ if spatial && ring.len() <= 96 => {
                            spatial_patch(&soup.verts, ring, &adj, reference)?
                        }
                        Ok(patch) => patch,
                        Err(e) => return Err(e),
                    };
                    for f in patch {
                        for (a, b) in sides(f) {
                            adj.entry(edge(a, b)).or_default().push(soup.faces.len());
                        }
                        soup.faces.push(f);
                    }
                    filled += 1;
                    if i == 0 {
                        break;
                    }
                    for x in path.drain(i + 1..) {
                        at.remove(&x);
                    }
                } else {
                    at.insert(w, path.len());
                    path.push(w);
                }
            }
        }
    }
    Ok(filled)
}

/// Ear clipping in the plane normal to the loop's vector area. Test
/// containment in projection but reuse the original 3D rim positions.
/// Reject ambiguous projections and existing diagonals, never use a fan.
fn triangulate(
    verts: &[Point],
    ring: &[usize],
    adj: &Incidence,
) -> Result<Vec<[usize; 3]>, String> {
    let pos = |i: usize| v(verts[i]);
    let origin = pos(ring[0]);
    let mut normal = dvec3(0., 0., 0.);
    let n = ring.len();
    for i in 0..n {
        normal = normal + (pos(ring[i]) - origin).cross(pos(ring[(i + 1) % n]) - origin);
    }
    if normal.length() < 1e-11 {
        return Err("孔洞无法稳定投影，拒绝应用".into());
    }
    let normal = normal * (1.0 / normal.length());
    // A folded but simple rim may cross itself only in the area-normal
    // projection. Try oblique views while keeping the same winding and rim.
    let mut result = projected_patch(verts, ring, adj, normal);
    if result.is_err() {
        let axis = if normal.x.abs() < 0.8 {
            dvec3(1., 0., 0.)
        } else {
            dvec3(0., 1., 0.)
        };
        let u = normal.cross(axis).normalize();
        let w = normal.cross(u);
        for tilt in [u, -u, w, -w, u + w, u - w, w - u, -w - u] {
            if let Ok(patch) = projected_patch(verts, ring, adj, (normal + tilt).normalize()) {
                result = Ok(patch);
                break;
            }
        }
    }
    result.map_err(|e| format!("{e}（{n} 条边）"))
}

fn projected_patch(
    verts: &[Point],
    ring: &[usize],
    adj: &Incidence,
    normal: Vec3d,
) -> Result<Vec<[usize; 3]>, String> {
    let n = ring.len();
    let pos = |i: usize| v(verts[i]);
    let turn = |i, j, k| (pos(j) - pos(i)).cross(pos(k) - pos(i)).dot(normal);
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        for j in i + 2..n {
            let (c, d) = (ring[j], ring[(j + 1) % n]);
            if a == d {
                continue;
            }
            if turn(a, b, c) * turn(a, b, d) <= 0.0 && turn(c, d, a) * turn(c, d, b) <= 0.0 {
                // Disjoint collinear edges may lie on the same supporting line.
                let dir = normal.cross(pos(b) - pos(a)).cross(normal);
                let s = (pos(c) - pos(a)).dot(dir);
                let t = (pos(d) - pos(a)).dot(dir);
                if s.max(t) >= 0.0 && s.min(t) <= (pos(b) - pos(a)).dot(dir) {
                    return Err("孔洞边界投影自交，拒绝应用".into());
                }
            }
        }
    }
    let mut poly = ring.to_vec();
    let mut out = Vec::with_capacity(n - 2);
    while poly.len() >= 3 {
        let m = poly.len();
        let mut ear = None;
        for i in 0..m {
            let a = poly[(i + m - 1) % m];
            let b = poly[i];
            let c = poly[(i + 1) % m];
            if turn(a, b, c) <= 1e-11 || (m > 3 && adj.contains_key(&edge(a, c))) {
                continue;
            }
            if poly.iter().any(|&p| {
                p != a
                    && p != b
                    && p != c
                    && turn(a, b, p) >= -1e-12
                    && turn(b, c, p) >= -1e-12
                    && turn(c, a, p) >= -1e-12
            }) {
                continue;
            }
            ear = Some((i, [a, b, c]));
            break;
        }
        let (i, f) = ear.ok_or("孔洞无法无重叠地三角化，拒绝应用")?;
        out.push(f);
        poly.remove(i);
    }
    Ok(out)
}

// Find a disk of minimum total triangle area directly in 3D. Do not
// introduce an edge already used on a different sheet.
fn spatial_patch(
    verts: &[Point],
    ring: &[usize],
    adj: &Incidence,
    reference: Option<&deviation::Coverage>,
) -> Result<Vec<[usize; 3]>, String> {
    // Search alternative disks by excluding one of the two conflicting
    // triangles. Never commit a partial disk or relax the intersection test.
    let mut queue = VecDeque::from([Vec::<[usize; 3]>::new()]);
    let mut seen = HashSet::new();
    let mut rejected = HashSet::new();
    let mut accepted = HashSet::new();
    let mut error = "三维补面无可用对角线".to_owned();
    for _ in 0..16 {
        let Some(mut excluded) = queue.pop_front() else {
            break;
        };
        excluded.sort_unstable();
        if !seen.insert(excluded.clone()) {
            continue;
        }
        let Ok(patch) = minimum_disk(verts, ring, adj, &excluded, &rejected) else {
            continue;
        };
        if let Some(r) = reference {
            let mut retry = false;
            for &f in &patch {
                if accepted.contains(&f) {
                    continue;
                }
                if r.covers(&[f.map(|i| verts[i])]) {
                    accepted.insert(f);
                } else {
                    rejected.insert(f);
                    retry = true;
                }
            }
            if retry {
                error = "局部补面无法确认在偏差限值内".into();
                seen.remove(&excluded);
                queue.push_front(excluded);
                continue;
            }
        }
        match check_patch(verts, &patch) {
            Ok(()) => return Ok(patch),
            Err(pair) => {
                error = "三维补面自交，拒绝应用".into();
                for f in pair {
                    let mut next = excluded.clone();
                    next.push(f);
                    queue.push_back(next);
                }
            }
        }
    }
    Err(error)
}

fn minimum_disk(
    verts: &[Point],
    ring: &[usize],
    adj: &Incidence,
    excluded: &[[usize; 3]],
    rejected: &HashSet<[usize; 3]>,
) -> Result<Vec<[usize; 3]>, String> {
    let n = ring.len();
    let mut cost = vec![vec![f64::INFINITY; n]; n];
    let mut via = vec![vec![0; n]; n];
    for i in 0..n - 1 {
        cost[i][i + 1] = 0.;
    }
    for len in 2..n {
        for i in 0..n - len {
            let j = i + len;
            if len + 1 != n && adj.contains_key(&edge(ring[i], ring[j])) {
                continue;
            }
            for k in i + 1..j {
                let area = tri_area2(&[i, k, j].map(|p| verts[ring[p]]));
                let face = [ring[i], ring[k], ring[j]];
                if area <= 1e-10 || excluded.contains(&face) || rejected.contains(&face) {
                    continue;
                }
                let sum = cost[i][k] + cost[k][j] + area;
                if sum < cost[i][j] {
                    cost[i][j] = sum;
                    via[i][j] = k;
                }
            }
        }
    }
    if !cost[0][n - 1].is_finite() {
        return Err(format!("三维补面无可用对角线（{n} 条边）"));
    }
    let mut patch = Vec::new();
    let mut stack = vec![(0, n - 1)];
    while let Some((i, j)) = stack.pop() {
        if j == i + 1 {
            continue;
        }
        let k = via[i][j];
        patch.push([ring[i], ring[k], ring[j]]);
        stack.extend([(i, k), (k, j)]);
    }
    Ok(patch)
}

// A disk of low area can still fold back onto itself. Check its edges
// against nonincident faces in 3D, including coplanar overlaps. The
// intersection of a segment and a convex triangle is an interval.
fn check_patch(verts: &[Point], patch: &[[usize; 3]]) -> Result<(), [[usize; 3]; 2]> {
    const EPS: f64 = 1e-10;
    for &face in patch {
        let [a, b, c] = face.map(|i| v(verts[i]));
        let normal = (b - a).cross(c - a).normalize();
        for &other in patch {
            if other == face {
                continue;
            }
            for (i, j) in sides(other) {
                if face.contains(&i) && face.contains(&j) {
                    continue;
                }
                let p = v(verts[i]);
                let q = v(verts[j]);
                let d = (p - a).dot(normal);
                let e = (q - a).dot(normal);
                if (d > EPS && e > EPS) || (d < -EPS && e < -EPS) {
                    continue;
                }
                let (mut lo, mut hi) = (0.0f64, 1.0f64);
                if d.abs() > EPS || e.abs() > EPS {
                    if face.contains(&i) || face.contains(&j) {
                        continue;
                    }
                    lo = (d / (d - e)).clamp(0., 1.);
                    hi = lo;
                }
                for (u, w) in [(a, b), (b, c), (c, a)] {
                    let inward = normal.cross(w - u).normalize();
                    let x = (p - u).dot(inward);
                    let y = (q - u).dot(inward);
                    if x < -EPS && y < -EPS {
                        lo = 2.;
                        break;
                    }
                    if x < -EPS {
                        lo = lo.max(x / (x - y));
                    }
                    if y < -EPS {
                        hi = hi.min(x / (x - y));
                    }
                }
                if lo <= hi + EPS
                    && !(face.contains(&i) && hi <= EPS || face.contains(&j) && lo >= 1. - EPS)
                {
                    return Err([face, other]);
                }
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Plan {
    Local,
    Cluster,
    KeepInterfaces,
    Simplify,
    IsolatePatches,
    Guided,
    Sew,
    RebuildCluster(f64),
    RebuildInterfaces(f64),
}

fn process_plans(process: Option<RepairProcess>) -> Vec<Plan> {
    use Plan::*;
    use RepairProcess::*;
    // First certified candidate wins. Avoid short-edge collapse on tooling
    // and vent-sensitive parts. Never guess a machining or flat-pattern rim.
    match process {
        None => vec![
            Local,
            Cluster,
            KeepInterfaces,
            Simplify,
            IsolatePatches,
            Guided,
            Sew,
        ],
        Some(Fdm) => vec![
            Cluster,
            Guided,
            Local,
            KeepInterfaces,
            Simplify,
            IsolatePatches,
            Sew,
        ],
        Some(Sla) => vec![KeepInterfaces, Guided, Cluster, Sew],
        Some(Sls) => vec![Sew, Cluster, Guided, KeepInterfaces],
        Some(Mold) => vec![KeepInterfaces, Cluster, Guided, Sew, IsolatePatches],
        Some(VacuumCast) => vec![Guided, KeepInterfaces, Sew, Cluster, IsolatePatches],
        Some(Cnc) => vec![KeepInterfaces, Cluster, Sew],
        Some(SheetMetal) => vec![Cluster, KeepInterfaces],
    }
}

pub(super) fn repair(
    tris: &[Triangle],
    before: MeshDefectReport,
    opts: &RepairOptions,
) -> Result<RepairResult, String> {
    let limit = opts.deviation_limit().ok_or("精密修复缺少偏差限值")?;
    let diagonal = v(before.bbox_max_mm).distance(v(before.bbox_min_mm));
    let tol = (diagonal * 0.0002)
        .clamp(0.0001, DEFAULT_PRECISION_MM)
        .min(limit);
    let mut last = String::new();
    let mut topology = None;
    let mut isolated_error = None;
    let mut crossing = false;
    let mut deviation = None;
    let mut plans = process_plans(opts.process);
    if let Some(t) = opts.sheet_thickness_mm {
        plans.extend([Plan::RebuildCluster(t), Plan::RebuildInterfaces(t)]);
    }
    // Each attempt starts from the original coordinates. No tolerance or
    // deviation budget can accumulate between candidates.
    for plan in plans {
        let mut result = match local_repair(tris, &before, opts, tol, limit, plan) {
            Ok(r) if r.after.is_watertight => r,
            Ok(r) => {
                topology = Some(format!(
                    "未水密，开边 {}，非流形边 {}，方向冲突 {}",
                    r.after.open_edges, r.after.non_manifold_edges, r.after.flipped_edges
                ));
                continue;
            }
            Err(e) => {
                crossing |= e.contains("三维补面自交");
                last = e;
                continue;
            }
        };
        if crate::registration::inspect(&result.triangles)?.defects() {
            last = "精确坐标下仍有拓扑缺陷，拒绝应用".into();
            continue;
        }
        match verify_surface_deviation(tris, &result.triangles, limit) {
            Ok(d) => {
                if let Some(process) = opts.process {
                    result
                        .steps_applied
                        .insert(0, format!("{} · {}", process.label(), process.guidance()));
                }
                result.deviation = Some(d);
                return Ok(result);
            }
            Err(e) if matches!(plan, Plan::IsolatePatches) => {
                isolated_error = Some(format!("分区修复未通过 · {e}"));
            }
            Err(e) => deviation = Some(e),
        }
    }
    let mut reason = deviation.or(topology).or(isolated_error).unwrap_or(last);
    if crossing && !reason.contains("三维补面自交") {
        reason.push_str("（另有三维补面自交方案已排除）");
    }
    Err(reason)
}

fn local_repair(
    tris: &[Triangle],
    before: &MeshDefectReport,
    opts: &RepairOptions,
    tol: f64,
    limit: f64,
    plan: Plan,
) -> Result<RepairResult, String> {
    let preserve = !matches!(plan, Plan::Local);
    let cluster = matches!(
        plan,
        Plan::Cluster
            | Plan::Guided
            | Plan::Sew
            | Plan::Simplify
            | Plan::IsolatePatches
            | Plan::RebuildCluster(_)
    );
    let sheet = match plan {
        Plan::RebuildCluster(t) | Plan::RebuildInterfaces(t) => Some(t),
        _ => None,
    };
    let mut soup = IndexedSoup::from_triangles(tris, default_weld_tol());
    let mut dropped = tris.len() - soup.faces.len();
    if !preserve || cluster {
        dropped += soup.dedup_faces();
    }
    let mut adj = incidence(&soup);
    let fragmented = sheet.filter(|_| before.open_edges > before.triangle_count);
    let clustered = if matches!(plan, Plan::Sew) {
        // Match both ends of oppositely directed seams. No offset surfaces.
        sheets::sew(&mut soup, &adj, limit.min(DEFAULT_PRECISION_MM) * 0.9)
    } else if let Some(t) = fragmented {
        sheets::sew(
            &mut soup,
            &adj,
            (limit - t * 0.5) * if cluster { 0.95 } else { 0.5 },
        )
    } else if cluster {
        stitch_clusters(&mut soup, &adj, tol.min(0.005))
    } else {
        0
    };
    if clustered > 0 {
        adj = incidence(&soup);
    }
    let welded = if fragmented.is_some() || matches!(plan, Plan::Sew) {
        0
    } else {
        stitch(&mut soup, &adj, tol)
    };
    if welded > 0 {
        dropped += soup.dedup_faces();
        adj = incidence(&soup);
    }
    let junctions = split_junctions(&mut soup, &adj, tol);
    if junctions > 0 {
        adj = incidence(&soup);
    }
    let (removed, ridges, mut interfaces) = remove_spare_sheets(&mut soup, &adj, preserve, limit);
    drop(adj);
    let mut split = soup.split_non_manifold_pinches();
    let mut flipped = soup.orient_shells_outward();
    let mut junctions = junctions
        + if preserve {
            conform_seams(&mut soup, tol)
        } else {
            0
        };
    let collapsed = if matches!(plan, Plan::Simplify) {
        simplify_rims(&mut soup, limit.min(DEFAULT_PRECISION_MM))
    } else {
        0
    };
    let (sheet_count, omitted) = if matches!(plan, Plan::IsolatePatches) || sheet.is_some() {
        sheets::repair_patches(&mut soup, sheet, opts.max_hole_edges, limit)?
    } else {
        (0, 0)
    };
    let reference = matches!(plan, Plan::Guided | Plan::Sew)
        .then(|| {
            deviation::Coverage::new(
                tris.iter().copied().filter(|t| tri_area2(t) > 0.).collect(),
                limit,
            )
        })
        .transpose()?;
    let cap = |mesh: &mut IndexedSoup| -> Result<usize, String> {
        if sheet.is_none()
            && matches!(
                opts.process,
                Some(RepairProcess::Cnc | RepairProcess::SheetMetal)
            )
        {
            let n = boundary(&incidence(mesh)).len();
            if n > 0 {
                return Err(format!(
                    "缝合后仍有 {n} 条开边，需确认加工孔或裁切轮廓，未自动封闭"
                ));
            }
            return Ok(0);
        }
        fill_boundaries(mesh, opts.max_hole_edges, preserve, reference.as_ref())
    };
    let mut filled = cap(&mut soup)?;
    if filled > 0 {
        flipped += soup.orient_shells_outward();
    }
    if preserve {
        dropped += soup.dedup_faces();
        let prev = soup.faces.len();
        soup.faces
            .retain(|f| tri_area2(&f.map(|i| soup.verts[i])) > 1e-11);
        dropped += prev - soup.faces.len();
        let adj = incidence(&soup);
        let open = adj.values().any(|fs| fs.len() == 1);
        if open || adj.values().any(|fs| fs.len() > 2) {
            split += soup.split_non_manifold_pinches();
            flipped += soup.orient_shells_outward();
            if open {
                junctions += conform_seams(&mut soup, tol);
                filled += cap(&mut soup)?;
            }
        }
    }
    if sheet_count > 0 {
        soup = IndexedSoup::from_triangles(&soup.to_triangles(), default_weld_tol());
        split += soup.split_non_manifold_pinches();
        flipped += soup.orient_shells_outward();
    }
    let flat = discard_collapsed_shells(&mut soup);
    if soup.faces.is_empty() {
        return Err("曲面未围成非零体积，需核对原始实体或指定薄片厚度".into());
    }
    let mut triangles = soup.to_triangles();
    let mut after = diagnose_mesh(&triangles);
    // Re-index at the diagnostic resolution: distinct indices can still
    // coincide after serialization. Only accept strictly improving splits.
    for _ in 0..3 {
        if after.non_manifold_edges == 0 || after.open_edges != 0 {
            break;
        }
        let mut retry = IndexedSoup::from_triangles(&triangles, default_weld_tol());
        if retry.faces.len() != triangles.len() {
            break;
        }
        // A shared partition can have odd incidence after coincident
        // interfaces are deduplicated. Restore its opposite side first.
        let adj = incidence(&retry);
        let (_, _, restored) = remove_spare_sheets(&mut retry, &adj, true, limit);
        let count = retry.split_non_manifold_pinches();
        if count == 0 {
            break;
        }
        let flips = retry.orient_shells_outward();
        let candidate = retry.to_triangles();
        let report = diagnose_mesh(&candidate);
        if report.non_manifold_edges >= after.non_manifold_edges
            || report.open_edges != 0
            || report.flipped_edges > after.flipped_edges
            || report.degenerate_triangles + report.duplicate_triangles != 0
        {
            break;
        }
        if has_collapsed_shell(&candidate) {
            break;
        }
        interfaces += restored;
        split += count;
        flipped += flips;
        triangles = candidate;
        after = report;
    }
    if after.degenerate_triangles != 0 || after.duplicate_triangles != 0 {
        return Err(format!(
            "局部重构产生退化面 {} 或重复面 {}，拒绝应用",
            after.degenerate_triangles, after.duplicate_triangles
        ));
    }
    let mut steps_applied = vec![
        format!("自适应缝合上限 {tol:.6} mm，合并 {welded} 对边界顶点、{clustered} 个多路接点，拆分 {junctions} 处 T 接点"),
        format!("清理 {dropped} 个退化或重复面、{removed} 个冗余片面，分离 {split} 处非流形连接"),
        format!("局部补洞 {filled} 处，调整 {flipped} 次面方向"),
    ];
    if matches!(plan, Plan::Sew) {
        let radius = limit.min(DEFAULT_PRECISION_MM) * 0.9;
        steps_applied.push(format!("反向边配对缝合，顶点位移预算 {radius:.6} mm"));
    }
    if reference.is_some() {
        steps_applied.push("小孔补面按原曲面偏差筛选，整件复核双向偏差".into());
    }
    if interfaces + ridges + flat > 0 {
        steps_applied.push(format!(
            "恢复 {interfaces} 个接触面，保留 {ridges} 处凸脊，剔除 {flat} 个零体积壳"
        ));
    }
    if collapsed > 0 {
        steps_applied.push(format!("合并 {collapsed} 条短边，每条保留一个原端点"));
    }
    if omitted > 0 {
        steps_applied.push(format!(
            "移除 {omitted} 个由其余曲面覆盖的开放片区，已校验双向偏差"
        ));
    }
    let method = if let Some(t) = sheet.filter(|_| sheet_count > 0) {
        steps_applied.push(format!(
            "按名义厚度 {t} mm 重建 {sheet_count} 片曲面，需复核壁厚、体积和壳体连接"
        ));
        "precision_sheet"
    } else {
        "precision"
    };
    Ok(RepairResult {
        triangles,
        before: before.clone(),
        after,
        method: method.into(),
        steps_applied,
        deviation: None,
    })
}

pub(super) fn has_collapsed_shell(tris: &[Triangle]) -> bool {
    let mut soup = IndexedSoup::from_triangles(tris, default_weld_tol());
    discard_collapsed_shells(&mut soup) > 0
}

// A planar double cover can have two incident faces on every edge and
// still enclose no volume. Discard it only on a candidate, which must
// subsequently pass the original-to-repaired surface check too.
fn discard_collapsed_shells(soup: &mut IndexedSoup) -> usize {
    let adj = incidence(soup);
    let mut seen = vec![false; soup.faces.len()];
    let mut drop_faces = HashSet::new();
    let mut count = 0;
    for start in 0..soup.faces.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let origin = v(soup.verts[soup.faces[start][0]]);
        let mut shell = vec![start];
        let mut i = 0;
        let mut sum = 0.;
        let mut abs = 0.;
        let mut closed = true;
        while i < shell.len() {
            let f = soup.faces[shell[i]];
            let [a, b, c] = f.map(|j| v(soup.verts[j]) - origin);
            let vol = a.dot(b.cross(c));
            sum += vol;
            abs += vol.abs();
            for (j, k) in sides(f) {
                let ids = &adj[&edge(j, k)];
                closed &= ids.len() == 2;
                for &id in ids {
                    if !seen[id] {
                        seen[id] = true;
                        shell.push(id);
                    }
                }
            }
            i += 1;
        }
        if closed && sum.abs() <= 1e-12 * abs.max(1.) {
            drop_faces.extend(shell);
            count += 1;
        }
    }
    if count > 0 {
        let mut id = 0;
        soup.faces.retain(|_| {
            id += 1;
            !drop_faces.contains(&(id - 1))
        });
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_rims_retry_conflicting_disks() {
        let adj = Incidence::new();
        let ring = [0, 1, 2, 3, 4, 5];
        let mut seed = 37u32;
        let mut recovered = 0;
        for _ in 0..128 {
            let verts = ring.map(|_| {
                std::array::from_fn(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 24) as f32
                })
            });
            let first = minimum_disk(&verts, &ring, &adj, &[], &HashSet::new()).unwrap();
            if check_patch(&verts, &first).is_ok() {
                continue;
            }
            if let Ok(patch) = spatial_patch(&verts, &ring, &adj, None) {
                assert_eq!(patch.len(), ring.len() - 2);
                assert!(check_patch(&verts, &patch).is_ok());
                recovered += 1;
            }
        }
        assert!(recovered > 0);
    }

    #[test]
    fn deviation_witness_survives_the_worker_error_format() {
        let t = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let other = t.map(|[x, y, _]| [x, y, 1.]);
        let msg = verify_surface_deviation(&[t], &[other], 0.05).unwrap_err();
        let p = deviation_witness(&msg).unwrap();
        assert_eq!(p[2], 0.);
        assert!(deviation_witness("older worker").is_none());
    }

    #[test]
    fn guided_disk_replaces_the_shorter_diagonal_outside_tolerance() {
        let verts = [[0., 0., 0.], [1., 0., 0.], [1., 1., 1.], [0., 1., 0.]];
        let ring = [0, 1, 2, 3];
        let adj = Incidence::new();
        let original = vec![
            [verts[0], verts[1], verts[2]],
            [verts[0], verts[2], verts[3]],
        ];
        let reference = deviation::Coverage::new(original, 0.05).unwrap();
        let first = spatial_patch(&verts, &ring, &adj, None).unwrap();
        assert!(first.iter().all(|f| f.contains(&1) && f.contains(&3)));
        let repaired = spatial_patch(&verts, &ring, &adj, Some(&reference)).unwrap();
        assert!(repaired.iter().all(|f| f.contains(&0) && f.contains(&2)));
        let mut blocked = adj;
        blocked.insert((0, 2), vec![0, 1]);
        assert!(spatial_patch(&verts, &ring, &blocked, Some(&reference)).is_err());
    }

    #[test]
    fn diagnostic_marks_exclude_shared_edges_and_bound_output() {
        let [a, b, c, d] = [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]];
        let mesh = [[a, b, c], [a, c, d]];
        let points = defect_markers(&mesh, 96);
        assert_eq!(points.len(), diagnose_mesh(&mesh).boundary_edges);
        assert!(!points.contains(&[0.5, 0.5, 0.]));
        assert_eq!(
            defect_markers(&mesh, 2),
            defect_markers(&[mesh[1], mesh[0]], 2)
        );
        assert!(defect_markers(&mesh, 0).is_empty());
    }

    #[test]
    fn precision_spatial_patch_keeps_skew_edges_but_rejects_crossing() {
        let mut verts = [[0., 0., 0.], [1., 1., 0.], [1., 0., 0.], [0., 1., 0.]];
        let ring = [0, 1, 2, 3];
        assert!(spatial_patch(&verts, &ring, &Incidence::new(), None).is_err());
        verts[3][2] = 0.2;
        let mut adj = Incidence::new();
        adj.insert((0, 2), vec![0, 1]);
        let patch = spatial_patch(&verts, &ring, &adj, None).unwrap();
        assert_eq!(patch.len(), 2);
        assert!(patch.iter().all(|t| t.contains(&1) && t.contains(&3)));
        adj.insert((1, 3), vec![0, 1]);
        assert!(spatial_patch(&verts, &ring, &adj, None).is_err());
    }
}
