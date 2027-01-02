//! Face adjacency across unambiguous manifold edges. A shared vertex or
//! four-way edge must not fuse two closed parts. Retain ambiguous surfaces.
use super::Faces;
use std::collections::HashMap;

pub(super) struct Piece {
    pub faces: Faces,
    /// Contiguous face counts in the residual STL, in source encounter order.
    pub patch_sizes: Vec<usize>,
}

pub(super) fn split(mesh: Faces) -> Vec<Piece> {
    fn root(parents: &mut [usize], mut id: usize) -> usize {
        while parents[id] != id {
            parents[id] = parents[parents[id]];
            id = parents[id];
        }
        id
    }
    let mut parent: Vec<_> = (0..mesh.len()).collect();
    let mut vertices = HashMap::new();
    let mut faces = Vec::with_capacity(mesh.len());
    for t in &mesh {
        let ids = t.map(|v| {
            let next = vertices.len();
            *vertices
                .entry(v.map(|x| if x == 0. { 0 } else { x.to_bits() }))
                .or_insert(next)
        });
        faces.push(ids);
    }
    drop(vertices);
    let blocks = closed_runs(&faces, &mesh);
    let mut edges = HashMap::new();
    for (index, ids) in faces.into_iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (ids[k], ids[(k + 1) % 3]);
            if a == b {
                continue;
            }
            let edge = edges
                .entry((blocks[index], a.min(b), a.max(b)))
                .or_insert((index, index, 0usize));
            edge.1 = index;
            edge.2 += 1;
        }
    }
    for &(a, b, count) in edges.values() {
        if count == 2 {
            let left = root(&mut parent, a);
            parent[left] = root(&mut parent, b);
        }
    }
    drop(edges);
    let mut groups = HashMap::<_, Faces>::new();
    let mut order = Vec::new();
    for (i, tri) in mesh.into_iter().enumerate() {
        let group = groups.entry(root(&mut parent, i)).or_default();
        if group.is_empty() {
            order.push(root(&mut parent, i));
        }
        group.push(tri);
    }
    // Recheck each component on its own. A four-way contact edge can
    // become a normal two-face edge after separating its incident shells.
    let mut residual = Piece {
        faces: Vec::new(),
        patch_sizes: Vec::new(),
    };
    let mut shells = Vec::new();
    for key in order {
        let g = groups.remove(&key).unwrap();
        if g.len() >= 4 && g.len() % 2 == 0 && closed(&g) {
            shells.push(g);
        } else {
            residual.patch_sizes.push(g.len());
            residual.faces.extend(g);
        }
    }
    let mut pieces: Vec<_> = crate::assembly::stl::group_shells(shells)
        .into_iter()
        .map(|faces| Piece {
            faces,
            patch_sizes: Vec::new(),
        })
        .collect();
    if !residual.faces.is_empty() {
        pieces.push(residual);
    }
    pieces
}

// Some CAD exporters concatenate bodies, duplicating coincident mating
// faces. A repeated boundary parity suggests a complete shell interval.
// Never accept a hash match as proof: check every edge, then run adjacency,
// cavity grouping and solid validation as usual. Unmatched faces all stay
// in block zero, so an interleaved export still uses geometric adjacency.
fn closed_runs(faces: &[[usize; 3]], mesh: &Faces) -> Vec<usize> {
    use std::hash::{Hash, Hasher};
    let mut blocks = vec![0; faces.len()];
    let mut state = 0u64;
    let mut seen = HashMap::from([(state, 0usize)]);
    let mut first = 0;
    let mut budget = faces.len().saturating_mul(3);
    for (i, ids) in faces.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (ids[k], ids[(k + 1) % 3]);
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (a.min(b), a.max(b)).hash(&mut h);
            state ^= h.finish();
        }
        let end = i + 1;
        let Some(start) = seen.insert(state, end) else {
            continue;
        };
        if start < first || end - start < 4 || end - start > budget {
            continue;
        }
        budget -= end - start;
        if closed(&mesh[start..end]) {
            blocks[start..end].fill(end);
            first = end;
        }
    }
    blocks
}

fn closed(mesh: &[[[f64; 3]; 3]]) -> bool {
    let mut edges = HashMap::new();
    for t in mesh {
        let v = t.map(|p| p.map(|x| if x == 0. { 0 } else { x.to_bits() }));
        for k in 0..3 {
            let (a, b) = (v[k], v[(k + 1) % 3]);
            if a == b {
                return false;
            }
            *edges.entry((a.min(b), a.max(b))).or_insert(0usize) += 1;
        }
    }
    edges.values().all(|&c| c == 2)
}
