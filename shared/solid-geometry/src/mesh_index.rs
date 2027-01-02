//! Shared triangle bounds for milling clearance and shell contact checks.
use crate::{Point, Triangle};
use makepad_csg_math::{dvec3, Vec3d};

pub(crate) fn v(p: Point) -> Vec3d {
    dvec3(p[0] as f64, p[1] as f64, p[2] as f64)
}
fn components(p: Vec3d) -> [f64; 3] {
    [p.x, p.y, p.z]
}

pub(crate) type Face = [Vec3d; 3];

#[derive(Clone, Copy)]
pub(crate) struct Box3 {
    lo: Vec3d,
    hi: Vec3d,
}
impl Box3 {
    fn cover(&mut self, p: Vec3d) {
        self.lo = self.lo.min(p);
        self.hi = self.hi.max(p);
    }
    pub(crate) fn support(self, n: Vec3d) -> Vec3d {
        dvec3(
            if n.x > 0. { self.hi.x } else { self.lo.x },
            if n.y > 0. { self.hi.y } else { self.lo.y },
            if n.z > 0. { self.hi.z } else { self.lo.z },
        )
    }
    pub(crate) fn meets(self, origin: Vec3d, dir: Vec3d, r: f64) -> bool {
        let p = components(self.lo - origin);
        let q = components(self.hi - origin);
        let d = components(dir);
        let mut near = 0.0_f64;
        let mut far = f64::INFINITY;
        for j in 0..3 {
            if d[j].abs() < 1e-12 {
                if p[j] > r || q[j] < -r {
                    return false;
                }
            } else {
                let a = (p[j] - r) / d[j];
                let b = (q[j] + r) / d[j];
                near = near.max(a.min(b));
                far = far.min(a.max(b));
                if near > far {
                    return false;
                }
            }
        }
        true
    }
}
pub(crate) struct Node {
    pub(crate) bbox: Box3,
    pub(crate) first: usize,
    pub(crate) end: usize,
    pub(crate) children: Option<[usize; 2]>,
}
pub(crate) struct Index {
    pub(crate) faces: Vec<Face>,
    pub(crate) order: Vec<usize>,
    pub(crate) nodes: Vec<Node>,
}
impl Index {
    pub(crate) fn new(mesh: &[Triangle]) -> Self {
        let mut tree = Self {
            faces: mesh.iter().map(|t| t.map(v)).collect(),
            order: (0..mesh.len()).collect(),
            nodes: vec![],
        };
        tree.build(0, mesh.len());
        tree
    }
    fn build(&mut self, first: usize, end: usize) -> usize {
        let p = self.faces[self.order[first]][0];
        let mut bbox = Box3 { lo: p, hi: p };
        for &i in &self.order[first..end] {
            for p in self.faces[i] {
                bbox.cover(p);
            }
        }
        let node = self.nodes.len();
        self.nodes.push(Node {
            bbox,
            first,
            end,
            children: None,
        });
        if end - first > 8 {
            let s = bbox.hi - bbox.lo;
            let k = if s.x >= s.y.max(s.z) {
                0
            } else if s.y >= s.z {
                1
            } else {
                2
            };
            let mid = (first + end) / 2;
            let center = |idx: usize| {
                let [a, b, c] = self.faces[idx];
                components(a + b + c)[k]
            };
            self.order[first..end].select_nth_unstable_by(mid - first, |&a, &b| {
                center(a).total_cmp(&center(b)).then(a.cmp(&b))
            });
            let children = [self.build(first, mid), self.build(mid, end)];
            self.nodes[node].children = Some(children);
        }
        node
    }
}

// All closed contacts count, including points and coincident planar
// patches. Project relative to a vertex to avoid world-origin dependence.
const CONTACT_MM: f64 = 1e-7;
fn overlaps(a: Face, b: Face) -> bool {
    let edges = |p: Face| [p[1] - p[0], p[2] - p[1], p[0] - p[2]];
    let (u, w) = (edges(a), edges(b));
    let na = u[0].cross(u[1]);
    let nb = w[0].cross(w[1]);
    let separated = |axis: Vec3d| {
        let offset = axis.length() * CONTACT_MM;
        let range = |p: Face| {
            let [x, y, z] = p.map(|q| (q - a[0]).dot(axis));
            (x.min(y).min(z), x.max(y).max(z))
        };
        let (l0, h0) = range(a);
        let (l1, h1) = range(b);
        h0 + offset < l1 || h1 + offset < l0
    };
    // Face normals and cross products of edges separate non-coplanar
    // triangles. In-plane normals also separate disjoint coplanar ones.
    if separated(na) || separated(nb) {
        return false;
    }
    for i in 0..3 {
        if separated(na.cross(u[i])) || separated(nb.cross(w[i])) {
            return false;
        }
        if w.iter().any(|&e| separated(u[i].cross(e))) {
            return false;
        }
    }
    true
}

impl Index {
    pub(crate) fn touches(&self, other: &[Triangle]) -> bool {
        self.contact(other, false).is_some()
    }
    pub(crate) fn contact(&self, other: &[Triangle], same_mesh: bool) -> Option<(usize, usize)> {
        self.find_pair(other, same_mesh, CONTACT_MM, |a, b| {
            overlaps(a, b).then_some(())
        })
        .map(|(indices, _)| indices)
    }

    pub(crate) fn find_pair<T>(
        &self,
        other: &[Triangle],
        same_mesh: bool,
        pad: f64,
        check: impl Fn(Face, Face) -> Option<T>,
    ) -> Option<((usize, usize), T)> {
        self.visit_pairs(other, same_mesh, pad, |_, _, a, b| check(a, b))
    }

    // Preserve the source indices when collecting the full set of constraints.
    pub(crate) fn self_contacts(
        &self,
        mesh: &[Triangle],
        limit: usize,
    ) -> Result<Vec<(usize, usize)>, String> {
        let mut pairs = Vec::new();
        let overflow = self.visit_pairs(mesh, true, CONTACT_MM, |i, j, a, b| {
            if overlaps(a, b) {
                if pairs.len() >= limit {
                    return Some(());
                }
                pairs.push((i, j));
            }
            None
        });
        if overflow.is_some() {
            return Err("非邻面接触过多".into());
        }
        pairs.sort_unstable();
        Ok(pairs)
    }

    fn visit_pairs<T>(
        &self,
        other: &[Triangle],
        same_mesh: bool,
        pad: f64,
        mut check: impl FnMut(usize, usize, Face, Face) -> Option<T>,
    ) -> Option<((usize, usize), T)> {
        let mut todo = Vec::new();
        for (k, t) in other.iter().enumerate() {
            let face = t.map(v);
            let mut area = Box3 {
                lo: face[0],
                hi: face[0],
            };
            area.cover(face[1]);
            area.cover(face[2]);
            todo.push(0_usize);
            while let Some(i) = todo.pop() {
                let n = &self.nodes[i];
                let p = components(area.lo - n.bbox.hi);
                let q = components(n.bbox.lo - area.hi);
                if (0..3).any(|k| p[k] > pad || q[k] > pad) {
                    continue;
                }
                if let Some(pair) = n.children {
                    todo.extend(pair);
                } else {
                    for &j in &self.order[n.first..n.end] {
                        let a = self.faces[j];
                        if same_mesh && (j <= k || a.iter().any(|p| face.contains(p))) {
                            continue;
                        }
                        if let Some(result) = check(j, k, a, face) {
                            return Some(((j, k), result));
                        }
                    }
                }
            }
        }
        None
    }
}
#[test]
fn in_plane_crossings_and_endpoints_count_as_contact() {
    let a = [[0., 0., 0.], [5., 0., 0.], [0., 5., 0.]].map(v);
    assert!(overlaps(
        a,
        [[3., 3., 0.], [-1., 1., 0.], [1., -1., 0.]].map(v)
    ));
    assert!(overlaps(
        a,
        [[1., 1., 0.], [2., 2., 1.], [3., 3., 1.]].map(v)
    ));
    assert!(!overlaps(
        a,
        [[3., 3., 0.], [3., 5., 0.], [5., 3., 0.]].map(v)
    ));
}
