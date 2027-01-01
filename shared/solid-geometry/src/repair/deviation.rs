//! Bidirectional point-to-surface distances in assembly coordinates.
//! Sampling supplies lower bounds. Accept only after bounding the *whole*
//! surface, including the interiors of newly filled holes and removed fins.

use super::{tri_area2, Triangle};
use crate::mesh_index::{v, Face};
use makepad_csg_mesh::bvh::{closest_on_tri, Bvh};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct SurfaceDeviation {
    /// Maxima observed at samples, in the indicated directions.
    pub original_to_repaired_mm: f64,
    pub repaired_to_original_mm: f64,
    /// Conservative upper bound over both triangulated surfaces.
    pub upper_bound_mm: f64,
    pub limit_mm: f64,
    pub samples: usize,
}

#[derive(Default)]
struct Direction {
    measured: f64,
    witness: [f64; 3],
    upper: f64,
    samples: usize,
    refinements: usize,
}

fn key(t: &Triangle) -> [[u32; 3]; 3] {
    let mut k = t.map(|p| p.map(f32::to_bits));
    k.sort_unstable();
    k
}

const FULL_DEPTH: u8 = 18;
const COVERAGE_DEPTH: u8 = 5;

// The worker protocol transports failures as strings. Older workers have no
// witness. A missing or malformed location must never create a viewport pin.
const WITNESS_PREFIX: &str = " 超差采样点 ";
pub fn deviation_witness(reason: &str) -> Option<[f32; 3]> {
    let raw = reason.split_once(WITNESS_PREFIX)?.1.split_once(" mm")?.0;
    let p: [f32; 3] = serde_json::from_str(raw).ok()?;
    p.iter().all(|x| x.is_finite()).then_some(p)
}

fn directed(source: &[Triangle], target: &[Triangle], limit: f64) -> Result<Direction, String> {
    // Identical faces (also after a winding flip) have exactly zero distance.
    // Do not skip a changed face just because all three vertices still exist.
    let keys: HashSet<_> = target.iter().map(key).collect();
    let mut changed = source.iter().filter(|t| !keys.contains(&key(t))).peekable();
    if changed.peek().is_none() {
        return Ok(Direction::default());
    }
    let bvh = Bvh::build(&crate::dfm::indexed(target)?);
    bound_faces(changed, target, &bvh, limit, FULL_DEPTH)
}

/// Reuse a single reference index when testing whether small loose patches
/// are already represented by their intact neighbours. A failed certificate
/// retains the patch. The final whole-part check is always independent.
pub(super) struct Coverage {
    target: Vec<Triangle>,
    bvh: Bvh,
    limit: f64,
}

impl Coverage {
    pub(super) fn new(target: Vec<Triangle>, limit: f64) -> Result<Self, String> {
        let bvh = Bvh::build(&crate::dfm::indexed(&target)?);
        Ok(Self { target, bvh, limit })
    }
    pub(super) fn covers(&self, patch: &[Triangle]) -> bool {
        bound_faces(
            patch.iter(),
            &self.target,
            &self.bvh,
            self.limit,
            COVERAGE_DEPTH,
        )
        .is_ok_and(|d| d.upper.max(d.measured) <= self.limit)
    }
}

fn bound_faces<'a>(
    changed: impl Iterator<Item = &'a Triangle>,
    target: &[Triangle],
    bvh: &Bvh,
    limit: f64,
    max_depth: u8,
) -> Result<Direction, String> {
    let mut result = Direction::default();
    // Closest-point ties on long seams often return a neighbouring facet
    // for every probe. Try the incident faces too, using the exact same
    // three-corner upper bound before spending the refinement budget.
    let mut neighbors: Option<HashMap<[i64; 3], Vec<usize>>> = None;
    let cell = |p: makepad_csg_math::Vec3d| [p.x, p.y, p.z].map(|x| (x / limit).floor() as i64);
    let mut stack: Vec<(Face, u8)> = Vec::new();
    for tri in changed {
        stack.push((tri.map(v), 0));
        while let Some((face, depth)) = stack.pop() {
            let [a, b, c] = face;
            let center = (a + b + c) * (1.0 / 3.0);
            let ab = (a + b) * 0.5;
            let bc = (b + c) * 0.5;
            let ca = (c + a) * 0.5;
            let mut upper = f64::INFINITY;
            for p in [center, a, b, c, ab, bc, ca] {
                let (d, _, idx) = bvh.closest(p).ok_or("无法定位目标曲面")?;
                if !d.is_finite() {
                    return Err("曲面偏差非有限值，拒绝应用".into());
                }
                result.samples += 1;
                if d > result.measured {
                    result.measured = d;
                    result.witness = [p.x, p.y, p.z];
                }
                // Distance to one convex triangle is convex. Its maximum on
                // the source face is bounded by the three corner distances.
                // Distance to the union of target triangles can only be less.
                if upper > limit {
                    let [u, w, z] = target[idx as usize].map(v);
                    let mut bound = 0.0_f64;
                    for q in face {
                        let distance = closest_on_tri(q, u, w, z).distance(q);
                        if !distance.is_finite() {
                            return Err("无法确定曲面偏差上界，拒绝应用".into());
                        }
                        bound = bound.max(distance);
                    }
                    upper = upper.min(bound);
                }
            }
            if max_depth == FULL_DEPTH
                && depth == 0
                && upper > limit
                && result.measured <= limit
                && limit > 0.
            {
                let bins = neighbors.get_or_insert_with(|| {
                    let mut map = HashMap::<_, Vec<usize>>::new();
                    for (i, t) in target.iter().enumerate() {
                        for q in t.map(v) {
                            map.entry(cell(q)).or_default().push(i);
                        }
                    }
                    map
                });
                'search: for key in super::precision::cells(cell(a)) {
                    let Some(candidates) = bins.get(&key) else {
                        continue;
                    };
                    for &i in candidates {
                        let [u, w, z] = target[i].map(v);
                        let mut bound = 0f64;
                        for q in face {
                            let d = closest_on_tri(q, u, w, z).distance(q);
                            if !d.is_finite() {
                                return Err("无法确定曲面偏差上界，拒绝应用".into());
                            }
                            bound = bound.max(d);
                            if bound > limit {
                                break;
                            }
                        }
                        if bound <= limit {
                            upper = bound;
                            break 'search;
                        }
                    }
                }
            }
            if upper <= limit {
                // A sealed slit can be much narrower than an edge. Probe at
                // its own scale even when the safety bound already passes.
                if depth == 0 && upper > 1e-10 && upper > result.measured {
                    for (x, y) in [(a, b), (b, c), (c, a)] {
                        let offset = (y - x) * (0.5 * (upper / x.distance(y)).min(1.0));
                        for p in [x + offset, y - offset] {
                            let (d, _, _) = bvh.closest(p).ok_or("无法定位目标曲面")?;
                            if !d.is_finite() {
                                return Err("无效的曲面偏差".into());
                            }
                            if d > result.measured {
                                result.measured = d;
                                result.witness = [p.x, p.y, p.z];
                            }
                            result.samples += 1;
                        }
                    }
                }
                result.upper = result.upper.max(upper);
            } else if result.measured > limit || depth >= max_depth || result.refinements >= 100_000
            {
                // An inconclusive check is never a pass. Still measure the
                // other direction to provide useful rejection diagnostics.
                result.upper = result.upper.max(upper);
                return Ok(result);
            } else {
                result.refinements += 1;
                for sub in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
                    stack.push((sub, depth + 1));
                }
            }
        }
    }
    Ok(result)
}

pub fn verify_surface_deviation(
    original: &[Triangle],
    repaired: &[Triangle],
    limit_mm: f64,
) -> Result<SurfaceDeviation, String> {
    if !limit_mm.is_finite() || limit_mm < 0.0 {
        return Err("max_deviation_mm 必须为有限非负数".into());
    }
    // Zero-area triangles have no surface and can break closest-point queries.
    let surface = |tris: &[Triangle]| -> Result<Vec<Triangle>, String> {
        crate::bounds(tris)?;
        let faces: Vec<_> = tris
            .iter()
            .copied()
            .filter(|t| tri_area2(t) > 0.0)
            .collect();
        if faces.is_empty() {
            return Err("无有效三角面，无法验证曲面偏差".into());
        }
        Ok(faces)
    };
    let a = surface(original)?;
    let b = surface(repaired)?;
    let fwd = directed(&a, &b, limit_mm)?;
    let rev = directed(&b, &a, limit_mm)?;
    let measured = fwd.measured.max(rev.measured);
    let upper = fwd.upper.max(rev.upper).max(measured);
    if upper > limit_mm {
        let reason = if measured > limit_mm {
            "曲面偏差超限"
        } else {
            "无法确认曲面偏差在限值内"
        };
        let location = if measured > limit_mm {
            let [x, y, z] = if fwd.measured >= rev.measured {
                fwd.witness
            } else {
                rev.witness
            };
            format!("{WITNESS_PREFIX}[{x:.6}, {y:.6}, {z:.6}] mm")
        } else {
            String::new()
        };
        return Err(format!(
            "{reason}，拒绝应用（原面→修复面实测至少 {:.8} mm，修复面→原面实测至少 {:.8} mm，限值 {limit_mm} mm）{location}",
            fwd.measured, rev.measured
        ));
    }
    Ok(SurfaceDeviation {
        original_to_repaired_mm: fwd.measured,
        repaired_to_original_mm: rev.measured,
        upper_bound_mm: upper,
        limit_mm,
        samples: fwd.samples + rev.samples,
    })
}
