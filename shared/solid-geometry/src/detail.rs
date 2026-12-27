//! The A4 guide and Studio share the same model-space focus and clipped lines.
//! Draw the two squares at the same display size for a true 4x enlargement.
use super::{bounds, dot, normal, Point, Triangle};
use std::collections::BTreeMap;
use std::sync::Arc;

pub type Line = ([f32; 2], [f32; 2]);

#[derive(Clone, Debug)]
pub struct Detail {
    pub plane: &'static str,
    pub overview: Arc<Vec<Line>>,
    pub window: [f32; 2],
    pub enlarged: Vec<Line>,
    pub field_mm: f32,
}

struct Projection {
    plane: &'static str,
    lines: Arc<Vec<Line>>,
    center: Point,
    side: f32,
    u: usize,
    v: usize,
}
impl Projection {
    fn uv(&self, p: Point) -> [f32; 2] {
        [
            0.5 + (p[self.u] - self.center[self.u]) / self.side,
            0.5 - (p[self.v] - self.center[self.v]) / self.side,
        ]
    }
    fn new(mesh: &[Triangle], axis: usize) -> Option<Self> {
        Self::in_frame(mesh, axis, bounds(mesh).ok()?)
    }
    fn in_frame(mesh: &[Triangle], axis: usize, (lo, hi): (Point, Point)) -> Option<Self> {
        let (u, v, plane) = match axis {
            0 => (1, 2, "Y-Z"),
            1 => (0, 2, "X-Z"),
            _ => (0, 1, "X-Y"),
        };
        let side = (hi[u] - lo[u]).max(hi[v] - lo[v]) * 1.08;
        if side <= 0.0001 {
            return None;
        }
        let mut view = Self {
            plane,
            u,
            v,
            center: std::array::from_fn(|i| (lo[i] + hi[i]) / 2.),
            side,
            lines: Arc::new(Vec::new()),
        };
        let key = |p: Point| p.map(|a| if a == 0. { 0 } else { a.to_bits() });
        let mut edges = BTreeMap::new();
        for t in mesh {
            let n = normal(t);
            let length = dot(n, n).sqrt();
            if length < 1e-10 {
                continue;
            }
            let n = n.map(|x| x / length);
            for i in 0..3 {
                let a = t[i];
                let b = t[(i + 1) % 3];
                let ka = key(a);
                let kb = key(b);
                let k = if ka < kb { (ka, kb) } else { (kb, ka) };
                edges
                    .entry(k)
                    .and_modify(|e: &mut (Point, Point, Point, Option<Point>)| e.3 = Some(n))
                    .or_insert((a, b, n, None));
            }
        }
        let mut lines = Vec::new();
        for (_, (a, b, n, other)) in edges {
            if let Some(m) = other {
                if dot(n, m) > 0.94 && !(n[axis] * m[axis] <= 0. && (n[axis] - m[axis]).abs() > 0.00001) {
                    continue;
                }
            }
            let p = view.uv(a);
            let q = view.uv(b);
            if (p[0] - q[0]).hypot(p[1] - q[1]) > 1e-6 {
                lines.push((p, q));
            }
        }
        if lines.is_empty() {
            return None;
        }
        view.lines = Arc::new(lines);
        Some(view)
    }
}

// Parametric clipping also handles a long edge with both endpoints outside.
fn zoom((a, b): Line, center: [f32; 2]) -> Option<Line> {
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for i in 0..2 {
        let d = b[i] - a[i];
        let s = center[i] - a[i];
        if d.abs() < 1e-8 {
            if s.abs() > 0.125 {
                return None;
            }
        } else {
            let l = (s - 0.125) / d;
            let h = (s + 0.125) / d;
            t0 = t0.max(l.min(h));
            t1 = t1.min(l.max(h));
        }
    }
    if t0 >= t1 {
        return None;
    }
    let transform =
        |t: f32| std::array::from_fn(|i| (0.5 + 4. * (a[i] + (b[i] - a[i]) * t - center[i])).clamp(0., 1.));
    Some((transform(t0), transform(t1)))
}

/// One coordinate frame for two distinct components. Project the layers
/// separately so coincident edges from different bodies cannot cancel.
#[derive(Clone, Debug)]
pub struct Pair {
    pub plane: &'static str,
    pub field_mm: f32,
    pub window: [f32; 2],
    pub parent: Option<Detail>,
    pub child: Option<Detail>,
}
pub fn joint(
    parent: &[Triangle],
    child: &[Triangle],
    pivot: Option<Point>,
    axis: Option<Point>,
) -> Result<Option<Pair>, String> {
    if parent.is_empty() && child.is_empty() {
        return Ok(None);
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for mesh in [parent, child] {
        if mesh.is_empty() {
            continue;
        }
        let (min, max) = bounds(mesh)?;
        for i in 0..3 {
            lo[i] = lo[i].min(min[i]);
            hi[i] = hi[i].max(max[i]);
        }
    }
    let center = pivot.unwrap_or_else(|| std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5));
    if !center.iter().all(|p| p.is_finite()) {
        return Err("Invalid joint pivot".into());
    }
    let within = (0..3).all(|i| center[i] >= lo[i] && center[i] <= hi[i]);
    for i in 0..3 {
        lo[i] = lo[i].min(center[i]);
        hi[i] = hi[i].max(center[i]);
    }
    // Look along the dominant motion axis. Use the widest available
    // plane for a fixed connection or a base without a motion axis.
    let dir = axis
        .and_then(|v| (0..3).max_by(|&i, &j| v[i].abs().total_cmp(&v[j].abs())))
        .unwrap_or_else(|| {
            (0..3)
                .min_by(|&i, &j| (hi[i] - lo[i]).total_cmp(&(hi[j] - lo[j])))
                .unwrap()
        });
    let layer = |mesh: &[Triangle]| -> Result<Option<Detail>, String> {
        if mesh.is_empty() {
            return Ok(None);
        }
        let projection = Projection::in_frame(mesh, dir, (lo, hi)).ok_or("No projected joint contour")?;
        let window = projection.uv(center);
        let enlarged = projection
            .lines
            .iter()
            .filter_map(|&line| zoom(line, window))
            .collect();
        Ok(Some(Detail {
            plane: projection.plane,
            overview: projection.lines,
            window,
            enlarged,
            field_mm: projection.side * 0.25,
        }))
    };
    let mut parent = layer(parent)?;
    let mut child = layer(child)?;
    // A pivot in the middle of a broad flat face or hole can leave an
    // empty detail. Widen both fields together until at least one real
    // contour is visible. Keep 4:1 magnification and the original pivot.
    if within && parent.iter().chain(&child).all(|d| d.enlarged.is_empty()) {
        let mut nearest = f32::INFINITY;
        for layer in parent.iter().chain(&child) {
            let [x, y] = layer.window;
            for &([a, b], [c, d]) in layer.overview.iter() {
                let (u, v) = (c - a, d - b);
                let t = (((x - a) * u + (y - b) * v) / (u * u + v * v)).clamp(0., 1.);
                nearest = nearest.min((a + t * u - x).hypot(b + t * v - y));
            }
        }
        if nearest.is_finite() && nearest > 0.125 {
            let ratio = 0.10 / nearest;
            let shift = |p: [f32; 2]| p.map(|x| 0.5 + (x - 0.5) * ratio);
            for layer in parent.iter_mut().chain(&mut child) {
                layer.window = shift(layer.window);
                layer.field_mm /= ratio;
                for (a, b) in Arc::make_mut(&mut layer.overview).iter_mut() {
                    *a = shift(*a);
                    *b = shift(*b);
                }
                layer.enlarged = layer
                    .overview
                    .iter()
                    .filter_map(|&edge| zoom(edge, layer.window))
                    .collect();
            }
        }
    }
    let view = parent.as_ref().or(child.as_ref()).ok_or("Missing joint layers")?;
    Ok(Some(Pair {
        plane: view.plane,
        field_mm: view.field_mm,
        window: view.window,
        parent,
        child,
    }))
}

pub struct Views<'a> {
    mesh: &'a [Triangle],
    planes: [Option<Projection>; 3],
}
impl<'a> Views<'a> {
    pub fn new(mesh: &'a [Triangle]) -> Self {
        Self {
            mesh,
            planes: Default::default(),
        }
    }
    pub fn detail(&mut self, center: Point, axis: Point, radius: f32) -> Option<Detail> {
        if !center.iter().chain(axis.iter()).all(|x| x.is_finite()) || !radius.is_finite() || radius < 0. {
            return None;
        }
        let direction = (0..3).max_by(|&i, &j| axis[i].abs().total_cmp(&axis[j].abs()))?;
        if self.planes[direction].is_none() {
            self.planes[direction] = Projection::new(self.mesh, direction);
        }
        let projection = self.planes[direction].as_ref()?;
        let mut window = projection.uv(center);
        // Keep the local boundary visible on a bore wider than the crop.
        if radius > projection.side / 8. {
            window[0] += radius / projection.side;
        }
        let enlarged: Vec<_> = projection.lines.iter().filter_map(|&e| zoom(e, window)).collect();
        if enlarged.is_empty() {
            return None;
        }
        Some(Detail {
            plane: projection.plane,
            overview: projection.lines.clone(),
            window,
            enlarged,
            field_mm: projection.side / 4.,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn joint_window_has_a_common_scale_and_does_not_move_an_external_pivot() {
        let parent = [[[0., 0., 1.], [8., 0., 1.], [0., 8., 1.]]];
        let child = [[[0., 0., 2.], [8., 0., 2.], [0., 8., 2.]]];
        let view = joint(&parent, &child, Some([4., 4., 1.]), Some([0., 0., 1.]))
            .unwrap()
            .unwrap();
        let a = view.parent.unwrap();
        let b = view.child.unwrap();
        assert_eq!(a.overview, b.overview);
        assert_eq!(a.enlarged, b.enlarged);
        assert_eq!(a.window, [0.5, 0.5]);
        assert_eq!(a.enlarged.len(), 1);
        assert!((view.field_mm - 8. * 1.08 / 4.).abs() < 1e-5);
        let external = joint(&parent, &[], Some([80., 4., 1.]), Some([0., 0., 1.]))
            .unwrap()
            .unwrap();
        assert!(external.window[0] > 0.9 && external.child.is_none());
        assert!(external.parent.unwrap().enlarged.is_empty());
        assert!(joint(&[], &[], None, None).unwrap().is_none());
    }
    #[test]
    fn flat_surface_still_has_a_visible_contour_at_four_times_scale() {
        let (a, b, c, d) = ([0., 0., 0.], [10., 0., 0.], [10., 10., 0.], [0., 10., 0.]);
        let mesh = [[a, b, c], [a, c, d]];
        let view = joint(&[], &mesh, Some([5., 5., 0.]), Some([0., 0., 1.]))
            .unwrap()
            .unwrap();
        let layer = view.child.unwrap();
        assert_eq!(layer.enlarged.len(), 4);
        assert_eq!(layer.window, [0.5, 0.5]);
        let longest = |lines: &[Line]| {
            lines
                .iter()
                .map(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]))
                .fold(0., f32::max)
        };
        assert!((longest(&layer.enlarged) / longest(&layer.overview) - 4.).abs() < 1e-4);
    }
    #[test]
    fn cropped_detail_retains_crossing_edges_and_quadruples_scale() {
        let c = [0.5, 0.5];
        assert_eq!(zoom(([0., 0.5], [1., 0.5]), c), Some(([0., 0.5], [1., 0.5])));
        assert_eq!(
            zoom(([0.5, 0.4375], [0.5, 0.5625]), c),
            Some(([0.5, 0.25], [0.5, 0.75]))
        );
        assert!(zoom(([0.1, 0.1], [0.2, 0.3]), c).is_none());
    }
}
