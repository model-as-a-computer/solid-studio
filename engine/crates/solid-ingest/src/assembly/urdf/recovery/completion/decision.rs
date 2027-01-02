//! Distinguish disagreement at the gap from a tessellation difference on
//! material already measured. No votes from a generated mesh or the target.
use super::*;
use repair::DEFAULT_PRECISION_MM as EPS;
use std::cell::OnceCell;

pub(super) type Hit<'a> = (f64, f64, &'a String, Placement, &'a Vec<Triangle>, f64);

#[derive(Default, Serialize, Deserialize)]
pub struct Decision {
    pub initial_donor: String,
    pub tied: usize,
    pub blocked: Vec<Obstruction>,
    pub supported_poses: usize,
    pub agreeing_poses: usize,
    pub repeat_instances: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repeats: Vec<Repeat>,
    #[serde(default)]
    pub group: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retile: Option<joint::Audit>,
    pub peer_patch: Option<usize>,
    pub witnesses: Vec<Witness>,
    pub outcome: String,
}

#[derive(Serialize, Deserialize)]
pub struct Repeat {
    pub id: String,
    pub patch_no: usize,
    pub pose: Placement,
    pub sampled_peak_mm: f64,
}

// Complete linkage prevents a chain A ~ B ~ C from silently asserting
// A ~ C. Require at least three different measured patches. This grouping
// is a review aid and does not change the result of the shape search.
pub(super) fn group_repeats(transfers: &mut [Transfer]) {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, t) in transfers.iter().enumerate() {
        let Some(d) = &t.decision else { continue };
        if d.repeats.len() < 2 {
            continue;
        }
        let names = |a: &Decision, b: &Transfer| {
            a.repeats
                .iter()
                .any(|r| r.id == b.target && r.patch_no == b.patch_no)
        };
        let slot = groups.iter_mut().find(|g| {
            g.iter().all(|&j| {
                let b = &transfers[j];
                names(d, b) && b.decision.as_ref().is_some_and(|e| names(e, t))
            })
        });
        if let Some(g) = slot {
            g.push(i);
        } else {
            groups.push(vec![i]);
        }
    }
    for (number, group) in groups.into_iter().filter(|g| g.len() >= 3).enumerate() {
        for i in group {
            transfers[i].decision.as_mut().unwrap().group = Some(number + 1);
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Obstruction {
    pub donor: String,
    pub placement: Placement,
    pub neighbor: String,
    pub point_mm: Point,
    pub depth_mm: f64,
}

#[derive(Serialize, Deserialize)]
pub struct Witness {
    pub id: String,
    pub patch_no: usize,
    pub placement: Placement,
    pub upper_mm: f64,
}

fn inside_box(p: Point, (a, b): (Point, Point), pad: f32) -> bool {
    (0..3).all(|k| p[k] >= a[k] - pad && p[k] <= b[k] + pad)
}

struct Neighbor<'a> {
    part: &'a Solid,
    tree: OnceCell<Closest>,
}

// Only a positive penetration witness on material away from the measured
// surface can eliminate a pose. Tangency and an empty AABB are inconclusive.
fn obstruction(
    hit: &Hit<'_>,
    mesh: &[Triangle],
    observed: &Closest,
    neighbors: &[Neighbor<'_>],
) -> Result<Option<Obstruction>, String> {
    let (lo, hi) = solid_geometry::bounds(mesh)?;
    for neighbor in neighbors {
        let (id, _, bounds, tris) = neighbor.part;
        if (0..3).any(|k| bounds.0[k] > hi[k] || bounds.1[k] < lo[k]) {
            continue;
        }
        for t in mesh {
            for q in [centroid(t), t[0], t[1], t[2]] {
                if !inside_box(q, *bounds, -(EPS as f32)) || observed.on_surface(q)?.0 <= EPS {
                    continue;
                }
                if neighbor.tree.get().is_none() {
                    let _ = neighbor.tree.set(Closest::new(tris)?);
                }
                let depth = neighbor.tree.get().unwrap().interior_depth(q)?;
                if depth > EPS {
                    return Ok(Some(Obstruction {
                        donor: hit.2.clone(),
                        placement: hit.3,
                        neighbor: id.clone(),
                        point_mm: q,
                        depth_mm: depth,
                    }));
                }
            }
        }
    }
    Ok(None)
}

fn aligned(hit: &Hit<'_>) -> Vec<Triangle> {
    hit.4.iter().map(|&t| hit.3.apply(t)).collect()
}
fn evidence(hit: &Hit<'_>, mesh: &[Triangle], surface: &Closest) -> Result<(f64, f64), String> {
    let mut covered = 0.;
    let mut peak = 0f64;
    for t in mesh {
        let d = surface.on_surface(centroid(t))?.0;
        peak = peak.max(d);
        if d <= 0.2 {
            covered += area(t);
        }
    }
    Ok((covered / hit.5, peak))
}
fn assign(t: &mut Transfer, hit: &Hit<'_>, e: (f64, f64)) {
    t.p95_mm = hit.0;
    t.worst_mm = hit.1;
    t.donor.clone_from(hit.2);
    t.placement = hit.3;
    t.donor_area_mm2 = hit.5;
    t.supported_fraction = e.0;
    t.reverse_peak_mm = e.1;
}

// Check *all* the proposed triangles against each remaining guide.
// The reciprocal samples veto an additional feature over the opening.
fn agrees(
    guide: &[Triangle],
    caps: &[Triangle],
    observed: &Closest,
    lid: &Closest,
) -> Result<bool, String> {
    if !repair::supports_patch(guide, caps) {
        return Ok(false);
    }
    for t in guide {
        for q in [centroid(t), t[0], t[1], t[2]] {
            let old = observed.on_surface(q)?.0;
            if old > EPS {
                let new = lid.on_surface(q)?.0;
                if new > EPS && new < old {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

pub(super) fn resolve(
    t: &mut Transfer,
    obs: Observation<'_>,
    surface: &Closest,
    hits: &[Hit<'_>],
    solids: &[Solid],
    pairs: &[AxialPair],
) -> Result<Option<Vec<u8>>, String> {
    let tied: Vec<_> = hits
        .iter()
        .filter(|h| h.0 <= t.p95_mm + 0.01 && h.1 <= t.worst_mm + 0.025)
        .collect();
    let mut d = Decision {
        initial_donor: t.donor.clone(),
        tied: tied.len(),
        ..Decision::default()
    };
    let mut result = None;
    let mut last = None;
    // Bound the cost of highly repetitive input. Never truncate a vote to
    // manufacture uniqueness. Withholding is always a valid result.
    if tied.len() > 128 {
        d.outcome = "竞争姿态过多，保留分歧".into();
    } else {
        let neighbors: Vec<_> = solids
            .iter()
            .filter(|s| s.0 != obs.id)
            .map(|part| Neighbor {
                part,
                tree: OnceCell::new(),
            })
            .collect();
        let mut live = Vec::new();
        let mut best = None;
        for h in tied {
            let guide = aligned(h);
            if let Some(witness) = obstruction(h, &guide, surface, &neighbors)? {
                d.blocked.push(witness);
                continue;
            }
            live.push(h);
            let e = evidence(h, &guide, surface)?;
            if e.0 >= 0.5 && validation::sufficient(h.0, h.1, t.observed_area_mm2 / h.5, e.0) {
                d.supported_poses += 1;
                if best.is_none() {
                    best = Some((h, e, guide));
                }
            }
        }
        d.outcome = if let Some((h, e, guide)) = best {
            assign(t, h, e);
            match validation::reconstruct(t, obs.local, obs.frame, &guide, solids, pairs) {
                Ok((r, bytes)) if !r.preview_world_mm.is_empty() => {
                    let caps = &r.preview_world_mm;
                    let lid = Closest::new(caps)?;
                    for alt in &live {
                        if agrees(&aligned(alt), caps, surface, &lid)? {
                            d.agreeing_poses += 1;
                        }
                    }
                    if d.agreeing_poses == live.len() {
                        t.reconstruction = Some(r);
                        result = Some(bytes);
                        if live.len() == 1 {
                            "装配排除后单解"
                        } else {
                            "剩余姿态补面一致"
                        }
                    } else {
                        "缺口预测不一致"
                    }
                }
                Ok(_) => "补面规模超出消歧范围",
                Err(failure) => {
                    last = Some(failure);
                    "闭合或复检未通过"
                }
            }
        } else if live.is_empty() {
            "全部姿态检出穿插"
        } else {
            "闭合参照支持不足"
        }
        .into();
    }
    if result.is_none() {
        t.reason = Some(format!(
            "竞争预测不一致 · {}{}",
            d.outcome,
            last.map(|s| format!(" · {s}")).unwrap_or_default()
        ));
    }
    t.decision = Some(d);
    Ok(result)
}

pub(super) struct Peer<'a> {
    id: &'a String,
    patch: usize,
    mesh: &'a [Triangle],
    shape: Shape,
    tree: OnceCell<Closest>,
}

pub(super) fn peer_index<'a>(
    parts: &[Part],
    residuals: &'a [(String, Vec<Triangle>)],
) -> Result<Vec<Peer<'a>>, String> {
    let mut peers = Vec::new();
    let by_id: HashMap<_, _> = parts.iter().map(|p| (&p.id, p)).collect();
    for (id, world) in residuals {
        let mut start = 0;
        for (i, &n) in by_id[id].patch_sizes.iter().enumerate() {
            let mesh = &world[start..start + n];
            start += n;
            if n < 4 {
                continue;
            }
            let shape = Shape::new(mesh)?;
            if shape.area < 1. || shape.extent.iter().any(|&x| x < 0.1) {
                continue;
            }
            let diag = repair::diagnose_mesh(mesh);
            if diag.open_edges > 0
                && diag.shell_count == 1
                && diag.degenerate_triangles == 0
                && diag.duplicate_triangles == 0
                && diag.non_manifold_edges == 0
            {
                peers.push(Peer {
                    id,
                    patch: i + 1,
                    mesh,
                    shape,
                    tree: OnceCell::new(),
                });
            }
        }
    }
    Ok(peers)
}

// A small hole can pass a distance test against its own rim. Require
// projected interior samples on measured material, not just nearby edges.
fn spans(guide: &[Triangle], caps: &[Triangle]) -> Result<bool, String> {
    if caps.is_empty() || !repair::supports_patch(guide, caps) {
        return Ok(false);
    }
    let index = Closest::new(guide)?;
    let sub =
        |a: Point, b: Point| -> [f64; 3] { std::array::from_fn(|i| a[i] as f64 - b[i] as f64) };
    let dot = |a: [f64; 3], b: [f64; 3]| (0..3).map(|k| a[k] * b[k]).sum::<f64>();
    for t in caps {
        let c = centroid(t);
        for q in std::iter::once(c).chain(
            t.iter()
                .map(|v| std::array::from_fn(|k| (c[k] + v[k]) * 0.5)),
        ) {
            let (dist, _, i) = index.on_surface(q)?;
            let [a, b, d] = guide[i];
            let (u, v, w) = (sub(b, a), sub(d, a), sub(q, a));
            let cross = |p: [f64; 3], q: [f64; 3]| -> [f64; 3] {
                std::array::from_fn(|k| {
                    p[(k + 1) % 3] * q[(k + 2) % 3] - p[(k + 2) % 3] * q[(k + 1) % 3]
                })
            };
            let n = cross(u, v);
            let m = cross(sub(t[1], t[0]), sub(t[2], t[0]));
            if dot(n, m) <= 0.95 * (dot(n, n) * dot(m, m)).sqrt() {
                return Ok(false);
            }
            let (uu, vv, uv) = (dot(u, u), dot(v, v), dot(u, v));
            let det = uu * vv - uv * uv;
            if dist > EPS || det <= 1e-24 {
                return Ok(false);
            }
            let s = (vv * dot(u, w) - uv * dot(v, w)) / det;
            let r = (uu * dot(v, w) - uv * dot(u, w)) / det;
            if s < -1e-5 || r < -1e-5 || r + s > 1.00001 {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn apart(a: Point, b: Point) -> bool {
    (0..3).any(|k| (a[k] - b[k]).abs() > 0.5)
}

// A weak solid match may identify the wrong family. Seek strictly closer,
// near-complete measured repeats. Never override a credible conflicting
// solid, or count a second pose of one physical observation as a vote.
pub(super) fn cross_check(
    t: &mut Transfer,
    obs: Observation<'_>,
    peers: &[Peer<'_>],
    solids: &[Solid],
    pairs: &[AxialPair],
) -> Result<Option<Vec<u8>>, String> {
    let d = t.decision.as_mut().unwrap();
    if d.supported_poses != 0 || d.tied == d.blocked.len() || d.tied > 128 {
        return Ok(None);
    }
    let b = Shape::new(obs.patch)?;
    let mut repeats = Vec::new();
    for other in peers {
        let a = &other.shape;
        if (other.id == obs.id && other.patch == obs.patch_no)
            || !apart(a.center, b.center)
            || !(0.97..=1.03).contains(&(a.area / b.area))
        {
            continue;
        }
        let mut best = None;
        for p in placements(a, &b, None) {
            if (0..3).any(|k| (a.extent[p.axes[k]] - b.extent[k]).abs() > 0.1) {
                continue;
            }
            if other.tree.get().is_none() {
                let _ = other.tree.set(Closest::new(other.mesh)?);
            }
            let tree = other.tree.get().unwrap();
            let Some((_, w)) = score(tree, obs.patch, p, (obs.patch.len() / 24).max(1)) else {
                continue;
            };
            if w > EPS {
                continue;
            }
            let Some((q, w)) = score(tree, obs.patch, p, 1) else {
                continue;
            };
            if w <= EPS
                && q + 0.01 < t.p95_mm
                && best.as_ref().is_none_or(|&(x, y, _)| (q, w) < (x, y))
            {
                best = Some((q, w, p));
            }
        }
        if let Some((q, w, p)) = best {
            repeats.push((q, w, p, other));
        }
    }
    repeats.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut centers = Vec::new();
    repeats.retain(|r| {
        let c = r.3.shape.center;
        if centers.iter().any(|&p| !apart(c, p)) {
            return false;
        }
        centers.push(c);
        true
    });
    d.repeat_instances = repeats.len();
    if repeats.len() < 2 || repeats.len() > 64 {
        return Ok(None);
    }
    let mut guides = Vec::new();
    let surface = Closest::new(obs.patch)?;
    for &(q, w, p, other) in &repeats {
        let guide: Vec<_> = other.mesh.iter().map(|&tri| p.apply(tri)).collect();
        let mut peak = w;
        for tri in &guide {
            for v in [tri[0], tri[1], tri[2], centroid(tri)] {
                peak = peak.max(surface.on_surface(v)?.0);
            }
            if peak > EPS {
                break;
            }
        }
        if peak <= EPS {
            d.repeats.push(Repeat {
                id: other.id.clone(),
                patch_no: other.patch,
                pose: p,
                sampled_peak_mm: peak,
            });
        }
        guides.push((q, w, p, other, guide));
    }
    let mut last = None;
    let seam = repair::subdivide_seams(obs.local);
    for &(q, w, p, other, ref guide) in &guides {
        let hit = (q, w, other.id, p, guide, other.shape.area);
        let e = evidence(&hit, guide, &surface)?;
        let mut trial = Transfer {
            target: t.target.clone(),
            patch_no: t.patch_no,
            first_face_zero_based: t.first_face_zero_based,
            input_faces: t.input_faces,
            donor: other.id.clone(),
            placement: p,
            observed_area_mm2: b.area,
            donor_area_mm2: other.shape.area,
            p95_mm: q,
            worst_mm: w,
            supported_fraction: e.0,
            reverse_peak_mm: e.1,
            open_edges: t.open_edges,
            alternatives: t.alternatives,
            reason: None,
            reconstruction: None,
            decision: None,
        };
        let attempt = match &seam {
            Ok(result) => validation::review(
                &trial,
                obs.local,
                obs.frame,
                guide,
                solids,
                pairs,
                result,
                validation::Mode::Seam,
            ),
            Err(_) => validation::reconstruct(&trial, obs.local, obs.frame, guide, solids, pairs),
        };
        let (r, bytes) = match attempt {
            Err(err) => {
                last = Some(match &seam {
                    Ok(_) => err,
                    Err(e) => format!("{e} · {err}"),
                });
                break;
            }
            Ok(pair) => pair,
        };
        let caps = &r.preview_world_mm;
        if seam.is_err() && !spans(guide, caps)? {
            continue;
        }
        let full = if let Ok(local) = &seam {
            local
                .iter()
                .map(|t| {
                    t.map(|p| {
                        obs.frame
                            .transform_point(p.map(|x| x as f64 * 0.001))
                            .map(|x| (x * 1000.) as f32)
                    })
                })
                .collect()
        } else {
            let mut full = obs.patch.to_vec();
            full.extend_from_slice(caps);
            full
        };
        let mut votes = Vec::new();
        for &(_, _, pose, peer, ref mesh) in &guides {
            let Ok(delta) = repair::verify_surface_deviation(&full, mesh, EPS) else {
                // A measured repeat that actually disagrees vetoes the transfer.
                last = Some("重复残片整面偏差未获证明".into());
                votes.clear();
                break;
            };
            if seam.is_ok() || spans(mesh, caps)? {
                votes.push(Witness {
                    id: peer.id.clone(),
                    patch_no: peer.patch,
                    placement: pose,
                    upper_mm: delta.upper_bound_mm,
                });
            }
        }
        if votes.len() < 2 {
            break;
        }
        d.witnesses = votes;
        d.peer_patch = Some(other.patch);
        d.outcome = if seam.is_ok() {
            "重复结构验证接缝修整"
        } else {
            "多处实测残片交叉支持"
        }
        .into();
        trial.reconstruction = Some(r);
        trial.decision = t.decision.take();
        *t = trial;
        return Ok(Some(bytes));
    }
    if let Some(err) = last {
        d.outcome = "重复残片复检未通过".into();
        t.reason = Some(format!("{} · {err}", d.outcome));
    } else {
        d.outcome = "缺口缺少独立覆盖".into();
        t.reason = Some(d.outcome.clone());
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uncertain(id: &str) -> Transfer {
        Transfer {
            target: id.into(),
            patch_no: 1,
            first_face_zero_based: 0,
            input_faces: 13,
            donor: "weak".into(),
            placement: Placement {
                axes: [0, 1, 2],
                signs: [1.; 3],
                offset_mm: [0.; 3],
                reflected: false,
                joint_mirror: false,
            },
            observed_area_mm2: 6.,
            donor_area_mm2: 8.,
            p95_mm: 0.15,
            worst_mm: 0.18,
            supported_fraction: 0.6,
            reverse_peak_mm: 0.2,
            open_edges: 3,
            alternatives: 2,
            decision: Some(Decision {
                initial_donor: "weak".into(),
                tied: 3,
                ..Default::default()
            }),
            reason: Some("闭合参照支持不足".into()),
            reconstruction: None,
        }
    }

    #[test]
    fn a_chain_of_similar_parts_does_not_make_a_repeat_group() {
        let mut transfers = ["A", "B", "C", "D"].map(uncertain);
        for (t, links) in transfers
            .iter_mut()
            .zip([["B", "D"], ["A", "C"], ["B", "D"], ["A", "C"]])
        {
            for id in links {
                t.decision.as_mut().unwrap().repeats.push(Repeat {
                    id: id.into(),
                    patch_no: 1,
                    pose: t.placement,
                    sampled_peak_mm: 0.01,
                });
            }
        }
        group_repeats(&mut transfers);
        assert!(transfers
            .iter()
            .all(|t| t.decision.as_ref().unwrap().group.is_none()));
        for (i, id) in [(0, "C"), (2, "A")] {
            let t = &mut transfers[i];
            t.decision.as_mut().unwrap().repeats.push(Repeat {
                id: id.into(),
                patch_no: 1,
                pose: t.placement,
                sampled_peak_mm: 0.01,
            });
        }
        group_repeats(&mut transfers);
        assert_eq!(
            transfers.map(|t| t.decision.unwrap().group),
            [Some(1), Some(1), Some(1), None]
        );
    }

    #[test]
    fn only_spatially_distinct_measured_peers_can_confirm_a_seam() {
        let mut patch = as_mesh(&crate::assembly::make_box_triangles([1.; 3]));
        let [a, b, c] = patch.remove(0);
        let m = std::array::from_fn(|i| (a[i] + b[i]) * 0.5);
        patch.extend([[a, m, c], [m, b, c]]);
        let obs = Observation {
            id: "target",
            link_id: "part",
            patch_no: 1,
            start: 0,
            patch: &patch,
            local: &patch,
            frame: Mat4::identity(),
        };
        let meshes = [2., 2., 4.].map(|dx| {
            patch
                .iter()
                .map(|t| t.map(|[x, y, z]| [x + dx, y, z]))
                .collect::<Vec<_>>()
        });
        let ids = ["A", "B", "C"].map(String::from);
        let peers: Vec<_> = ids
            .iter()
            .zip(&meshes)
            .map(|(id, mesh)| Peer {
                id,
                patch: 1,
                mesh,
                shape: Shape::new(mesh).unwrap(),
                tree: OnceCell::new(),
            })
            .collect();
        let mut t = uncertain("target");
        assert!(cross_check(&mut t, obs, &peers[..2], &[], &[])
            .unwrap()
            .is_none());
        assert_eq!(t.decision.unwrap().repeat_instances, 1);
        let mut t = uncertain("target");
        assert!(
            cross_check(&mut t, obs, &peers, &[], &[])
                .unwrap()
                .is_some(),
            "{:?}",
            t.reason
        );
        assert_eq!(t.decision.unwrap().witnesses.len(), 2);
        let r = t.reconstruction.unwrap();
        assert!(r.original_delta.is_some());
        assert_eq!((r.replaced_faces, r.added_faces), (1, 2));
    }

    #[test]
    fn a_corresponding_mate_does_not_count_as_an_original_precision_pass() {
        fn measured(x: f32, gap: bool) -> joint::Measured {
            let mut mesh = as_mesh(&crate::assembly::make_box_triangles([1.; 3]));
            let mut below = mesh.clone();
            let [a, b, c] = mesh.remove(3);
            let mid = [0., 0.001, 0.5];
            mesh.extend([[a, mid, c], [mid, b, c]]);
            if gap {
                mesh.remove(0);
            }
            for p in mesh.iter_mut().flatten() {
                p[0] += x;
            }
            for p in below.iter_mut().flatten() {
                p[0] += x;
                p[2] -= 1.;
            }
            let solids = [(
                format!("seat{x}"),
                "fixed".to_string(),
                solid_geometry::bounds(&below).unwrap(),
                below,
            )];
            joint::Measured::new(
                Observation {
                    id: "patch",
                    link_id: "fixed",
                    patch_no: 1,
                    start: 0,
                    local: &mesh,
                    patch: &mesh,
                    frame: Mat4::identity(),
                },
                &solids,
            )
        }
        for gap in [true, false] {
            let mut t = uncertain("patch");
            if gap {
                t.input_faces -= 1;
            }
            let a = measured(0., gap);
            let b = measured(3., gap);
            let c = measured(6., gap);
            let mut others = BTreeMap::from([(("patch", 1), &a), (("b", 1), &b), (("c", 1), &c)]);
            for (peer, x) in [("b", 3.), ("c", 6.)] {
                t.decision.as_mut().unwrap().repeats.push(Repeat {
                    id: peer.into(),
                    patch_no: 1,
                    pose: Placement {
                        offset_mm: [-x, 0., 0.],
                        ..t.placement
                    },
                    sampled_peak_mm: 0.,
                });
            }
            let mut audit = joint::Audit::default();
            let (h, bytes) = joint::propose(&mut t, &a, &others, &[], &[], &mut audit).unwrap();
            assert_eq!(h.original_delta.is_none(), gap);
            assert_eq!(h.original_failure.is_some(), gap);
            assert_eq!(t.decision.as_ref().unwrap().witnesses.len(), 2);
            assert!(audit.measured_upper_mm.unwrap() <= 0.05);
            assert!((h.volume_mm3 - 1.).abs() < 1e-6 && !bytes.is_empty());
            others.remove(&("b", 1));
            assert!(joint::propose(&mut t, &a, &others, &[], &[], &mut audit).is_err());
            let conflict = measured(3.2, gap);
            others.insert(("b", 1), &conflict);
            assert!(joint::propose(&mut t, &a, &others, &[], &[], &mut audit).is_err());
        }
    }

    #[test]
    fn a_shared_empty_rim_does_not_supply_measured_area() {
        let [a, b, c, d] = [
            [0., 0., 0.],
            [0.02, 0., 0.],
            [0., 0.02, 0.],
            [0., 0., -0.01],
        ];
        let cap = [[a, b, c]];
        let open = [[a, d, b], [a, c, d], [b, d, c]];
        assert!(repair::supports_patch(&open, &cap));
        assert!(!spans(&open, &cap).unwrap());
        assert!(spans(&cap, &cap).unwrap());
    }
    #[test]
    fn only_the_conflicting_pose_is_removed_when_the_other_lid_is_clear() {
        let full = as_mesh(&crate::assembly::make_box_triangles([10., 12., 14.]));
        let mut patch = full.clone();
        let [a, b, c] = patch.remove(2);
        let d = patch.remove(2)[2];
        let mut alt = patch.clone();
        let m = [0., 0., 9.];
        alt.extend([[a, b, m], [b, c, m], [c, d, m], [d, a, m]]);
        let placement = Placement {
            axes: [0, 1, 2],
            signs: [1.; 3],
            offset_mm: [0.; 3],
            reflected: false,
            joint_mirror: false,
        };
        let names = ["bump".to_string(), "flat".to_string()];
        let hits = [
            (
                0.,
                0.,
                &names[0],
                placement,
                &alt,
                Shape::new(&alt).unwrap().area,
            ),
            (
                0.,
                0.,
                &names[1],
                placement,
                &full,
                Shape::new(&full).unwrap().area,
            ),
        ];
        let mut neighbor = as_mesh(&crate::assembly::make_box_triangles([1.; 3]));
        for v in neighbor.iter_mut().flatten() {
            v[2] += 9.;
        }
        let solids = [(
            "stop".into(),
            "frame".into(),
            solid_geometry::bounds(&neighbor).unwrap(),
            neighbor,
        )];
        let obs = Observation {
            id: "test",
            link_id: "frame",
            patch_no: 1,
            start: 0,
            patch: &patch,
            local: &patch,
            frame: Mat4::identity(),
        };
        let mut t = Transfer {
            target: "test".into(),
            patch_no: 1,
            first_face_zero_based: 0,
            input_faces: patch.len(),
            donor: names[0].clone(),
            placement,
            observed_area_mm2: Shape::new(&patch).unwrap().area,
            donor_area_mm2: hits[0].5,
            p95_mm: 0.,
            worst_mm: 0.,
            supported_fraction: 0.9,
            reverse_peak_mm: 0.,
            open_edges: 4,
            alternatives: 1,
            decision: None,
            reason: None,
            reconstruction: None,
        };
        assert!(resolve(
            &mut t,
            obs,
            &Closest::new(&patch).unwrap(),
            &hits,
            &solids,
            &[]
        )
        .unwrap()
        .is_some());
        let evidence = t.decision.unwrap();
        assert_eq!(evidence.blocked.len(), 1);
        assert_eq!(evidence.blocked[0].neighbor, "stop");
        assert_eq!(evidence.agreeing_poses, 1);
        assert_eq!(t.donor, "flat");
    }
}
