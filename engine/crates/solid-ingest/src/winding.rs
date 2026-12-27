//! Normalize only triangle directions on a connected, closed, orientable shell.
//! Vertices and face indices stay fixed. Open edges, non-manifold joins, and
//! multiple shells (which can be intentional voids) are never guessed.
use std::collections::HashMap;

type Triangle = [[f64; 3]; 3];
type Vertex = [u64; 3];

fn key(p: [f64; 3]) -> Vertex {
    p.map(|x| if x == 0.0 { 0 } else { x.to_bits() })
}

pub(crate) fn orient_single_shell(tris: &mut [Triangle]) -> usize {
    if tris.len() < 4 || tris.len() % 2 != 0 {
        return 0;
    }
    let mut edges: HashMap<(Vertex, Vertex), (usize, bool)> = HashMap::with_capacity(tris.len() * 3 / 2);
    let mut neighbors = vec![[(usize::MAX, false); 3]; tris.len()];
    let mut counts = vec![0; tris.len()];
    for (i, t) in tris.iter().enumerate() {
        let [a, b, c] = t.map(key);
        for (x, y) in [(a, b), (b, c), (c, a)] {
            if x == y {
                return 0;
            }
            let direction = x < y;
            let edge = if direction { (x, y) } else { (y, x) };
            let other = edges.entry(edge).or_insert((i, direction));
            if other.0 == i {
                continue;
            }
            if other.0 == usize::MAX {
                return 0;
            }
            let mismatch = other.1 == direction;
            for (f, n) in [(i, other.0), (other.0, i)] {
                neighbors[f][counts[f]] = (n, mismatch);
                counts[f] += 1;
            }
            other.0 = usize::MAX;
        }
    }
    if counts.iter().any(|n| *n != 3) {
        return 0;
    }
    drop(edges);
    let mut flips = vec![None; tris.len()];
    flips[0] = Some(false);
    let mut stack = vec![0];
    while let Some(i) = stack.pop() {
        for (j, odd) in neighbors[i] {
            let flip = flips[i].unwrap() ^ odd;
            match flips[j] {
                Some(value) if value != flip => return 0,
                None => {
                    flips[j] = Some(flip);
                    stack.push(j);
                }
                _ => {}
            }
        }
    }
    let origin = tris[0][0];
    let mut six_volume = 0.;
    for (t, flip) in tris.iter().zip(&flips) {
        let Some(reverse) = flip else { return 0 };
        let [a, b, c] = t.map(|p| [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]]);
        let value = a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]);
        six_volume += if *reverse { -value } else { value };
    }
    if !six_volume.is_finite() || six_volume.abs() < 1e-9 {
        return 0;
    }
    let mut changes = 0;
    for (t, flip) in tris.iter_mut().zip(flips) {
        if flip.unwrap() != (six_volume < 0.) {
            t.swap(1, 2);
            changes += 1;
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembly::make_box_triangles;
    #[test]
    fn orient_preserves_vertices_and_rejects_open_or_ambiguous_shells() {
        let solid = make_box_triangles([10., 12., 3.]);
        let mut mixed = solid.clone();
        for i in [0, 4, 6, 7, 11] {
            mixed[i].swap(1, 2);
        }
        let mut open = mixed[2..].to_vec();
        assert_eq!(orient_single_shell(&mut open), 0);
        assert_eq!(open, &mixed[2..]);
        let mut repeated = mixed.clone();
        repeated.extend_from_slice(&solid[..2]);
        assert_eq!(orient_single_shell(&mut repeated), 0);
        let mut nested = solid.clone();
        nested.extend(make_box_triangles([8., 10., 1.]).into_iter().map(|mut t| {
            t.swap(1, 2);
            t
        }));
        let before = nested.clone();
        assert_eq!(orient_single_shell(&mut nested), 0);
        assert_eq!(nested, before);
        assert_eq!(orient_single_shell(&mut mixed), 5);
        assert_eq!(mixed, solid);
        assert_eq!(orient_single_shell(&mut mixed), 0);
    }
}
