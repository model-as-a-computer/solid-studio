//! Rebuild from a frozen set of mutually matched measurements only.
//! A reverse triangle on a closed neighbour may witness a missing contact
//! face. Its presence never turns an over-limit patch into a precision pass.
use super::*;
use decision::Witness;
use repair::DEFAULT_PRECISION_MM as EPS;

#[derive(Serialize, Deserialize, Clone)]
pub struct Seat {
    pub id: String,
    pub face_zero_based: usize,
    pub triangle_world_mm: Triangle,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Audit {
    pub seat: Option<Seat>,
    pub previous_failure: String,
    pub measured_upper_mm: Option<f64>,
    pub failure: Option<String>,
}

pub(super) struct Measured {
    raw: Vec<Triangle>,
    world: Vec<Triangle>,
    frame: Mat4,
    extra: Option<(Triangle, Seat)>,
}
fn in_world(t: Triangle, frame: Mat4) -> Triangle {
    t.map(|p| {
        frame
            .transform_point(p.map(|x| x as f64 * 0.001))
            .map(|x| (x * 1000.) as f32)
    })
}

fn opposite(a: Triangle, b: Triangle) -> bool {
    (0..3).any(|j| {
        (0..3).all(|i| {
            let p = a[i];
            let q = b[(j + 3 - i) % 3];
            (0..3)
                .map(|k| (p[k] as f64 - q[k] as f64).powi(2))
                .sum::<f64>()
                <= 1e-8
        })
    })
}

fn seat(obs: Observation<'_>, solids: &[Solid]) -> Option<(Triangle, Seat)> {
    let mut found = None;
    for f in repair::triangular_rims(obs.local) {
        let t = in_world(f, obs.frame);
        // Require a real disk, not an almost collinear boundary chain.
        if area(&t) < 0.001 {
            continue;
        }
        for (id, link, (lo, hi), mesh) in solids {
            if id == obs.id
                || link != obs.link_id
                || t.iter()
                    .any(|p| (0..3).any(|k| p[k] < lo[k] - 0.0001 || p[k] > hi[k] + 0.0001))
            {
                continue;
            }
            for (i, &mate) in mesh.iter().enumerate() {
                if opposite(t, mate) {
                    if found.is_some() {
                        return None;
                    }
                    found = Some((
                        f,
                        Seat {
                            id: id.clone(),
                            face_zero_based: i,
                            triangle_world_mm: mate,
                        },
                    ));
                }
            }
        }
    }
    found
}

impl Measured {
    pub(super) fn new(obs: Observation<'_>, solids: &[Solid]) -> Self {
        let extra = seat(obs, solids);
        let mut world = obs.patch.to_vec();
        if let Some((_, s)) = &extra {
            let [a, b, c] = s.triangle_world_mm;
            world.push([a, c, b]);
        }
        Self {
            raw: obs.local.to_vec(),
            world,
            frame: obs.frame,
            extra,
        }
    }
}

pub(super) fn propose(
    t: &mut Transfer,
    obs: &Measured,
    others: &BTreeMap<(&str, usize), &Measured>,
    solids: &[Solid],
    pairs: &[AxialPair],
    audit: &mut Audit,
) -> Result<(Reconstruction, Vec<u8>), String> {
    let rebuilt = repair::retile_seams(&obs.raw, obs.extra.as_ref().map(|v| v.0))?;
    let world: Vec<_> = rebuilt.iter().map(|&f| in_world(f, obs.frame)).collect();
    let proof = repair::verify_surface_deviation(&obs.world, &world, EPS)?;
    audit.measured_upper_mm = Some(proof.upper_bound_mm);
    let d = t.decision.as_ref().unwrap();
    let mut votes = Vec::new();
    let mut first = None;
    for r in &d.repeats {
        let Some(other) = others.get(&(r.id.as_str(), r.patch_no)) else {
            continue;
        };
        if obs.extra.is_some() != other.extra.is_some() {
            return Err("重复位置的邻面证据不一致".into());
        }
        let guide: Vec<_> = other.world.iter().map(|&f| r.pose.apply(f)).collect();
        let delta = repair::verify_surface_deviation(&world, &guide, EPS)
            .map_err(|e| format!("{} #{} · {e}", r.id, r.patch_no))?;
        votes.push(Witness {
            id: r.id.clone(),
            patch_no: r.patch_no,
            placement: r.pose,
            upper_mm: delta.upper_bound_mm,
        });
        if first.is_none() {
            first = Some((r, guide, delta))
        }
    }
    if votes.len() < 2 || votes.len() + 1 != others.len() {
        return Err("同组异位实测复核不完整".into());
    }
    let (r, guide, delta) = first.unwrap();
    let mode = if obs.extra.is_some() {
        validation::Mode::SupportedInterface
    } else {
        validation::Mode::Seam
    };
    let (mut result, bytes) = validation::review(
        t, &obs.raw, obs.frame, &guide, solids, pairs, &rebuilt, mode,
    )?;
    let tree = Closest::new(&guide)?;
    let mut distances = Vec::new();
    for f in &obs.world[..obs.raw.len()] {
        for p in [f[0], f[1], f[2], centroid(f)] {
            distances.push(tree.on_surface(p)?.0)
        }
    }
    distances.sort_by(f64::total_cmp);
    let measured = Closest::new(&obs.world[..obs.raw.len()])?;
    let mut peak = 0f64;
    let mut covered = 0.;
    for tri in &guide {
        let distance = measured.on_surface(centroid(tri))?.0;
        peak = peak.max(distance);
        if distance <= 0.2 {
            covered += area(tri);
        }
    }
    t.worst_mm = *distances.last().unwrap();
    t.p95_mm = distances[(distances.len() - 1) * 95 / 100];
    t.donor_area_mm2 = guide.iter().map(area).sum();
    t.reverse_peak_mm = peak;
    t.supported_fraction = covered / t.donor_area_mm2;
    t.placement = r.pose;
    t.donor = r.id.clone();
    result.reference_delta = delta;
    let peer = r.patch_no;
    let d = t.decision.as_mut().unwrap();
    d.peer_patch = Some(peer);
    d.witnesses = votes;
    d.outcome = if result.original_delta.is_some() {
        "同组重铺通过原面复核"
    } else {
        "邻件支持 · 仅假设"
    }
    .into();
    t.reason = None;
    Ok((result, bytes))
}

pub(super) fn rebuild(
    transfers: &mut [Transfer],
    observations: &BTreeMap<usize, Measured>,
    solids: &[Solid],
    pairs: &[AxialPair],
    parts: &HashMap<&String, &Part>,
    dest: &Path,
) -> Result<(), String> {
    let mut groups = BTreeMap::<usize, Vec<usize>>::new();
    for (i, t) in transfers.iter().enumerate() {
        if let Some(g) = t.decision.as_ref().and_then(|d| d.group) {
            groups.entry(g).or_default().push(i)
        }
    }
    for members in groups.values() {
        let keys: Vec<_> = members
            .iter()
            .map(|&i| (transfers[i].target.clone(), transfers[i].patch_no))
            .collect();
        let mut frozen = BTreeMap::new();
        for ((id, no), i) in keys.iter().zip(members) {
            if let Some(m) = observations.get(i) {
                frozen.insert((id.as_str(), *no), m);
            }
        }
        if frozen.len() != members.len() {
            continue;
        }
        for &i in members {
            let t = &mut transfers[i];
            if t.reconstruction.is_some() {
                continue;
            }
            let obs = &observations[&i];
            let mut audit = Audit {
                seat: obs.extra.as_ref().map(|e| e.1.clone()),
                previous_failure: t.reason.clone().unwrap_or_default(),
                ..Default::default()
            };
            match propose(t, obs, &frozen, solids, pairs, &mut audit) {
                Ok((mut r, bytes)) => {
                    fs::create_dir_all(dest.join("hypotheses")).map_err(err)?;
                    r.file = format!(
                        "hypotheses/v{:03}-p{:04}.stl",
                        parts[&t.target].visual_no, t.patch_no
                    );
                    fs::write(dest.join(&r.file), bytes).map_err(err)?;
                    r.sha256 = crate::sha256_file(&dest.join(&r.file)).map_err(err)?.1;
                    t.reconstruction = Some(r);
                }
                Err(e) => {
                    t.reason = Some(format!("拓扑重构未通过 · {e}"));
                    audit.failure = Some(e);
                }
            }
            t.decision.as_mut().unwrap().retile = Some(audit);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_opposed_same_link_face_may_witness_a_gap() {
        let mut mesh = as_mesh(&crate::assembly::make_box_triangles([1.; 3]));
        let missing = mesh.remove(0);
        let obs = Observation {
            id: "target",
            link_id: "fixed",
            patch_no: 1,
            start: 0,
            local: &mesh,
            patch: &mesh,
            frame: Mat4::identity(),
        };
        let mut below = as_mesh(&crate::assembly::make_box_triangles([1.; 3]));
        for p in below.iter_mut().flatten() {
            p[2] -= 1.
        }
        let mut neighbor = (
            "seat".to_string(),
            "fixed".to_string(),
            solid_geometry::bounds(&below).unwrap(),
            below,
        );
        let (face, witness) = seat(obs, std::slice::from_ref(&neighbor)).unwrap();
        assert!(opposite(missing, witness.triangle_world_mm));
        assert!(!opposite(missing, face));
        assert!(seat(obs, &[neighbor.clone(), neighbor.clone()]).is_none());
        neighbor.1 = "moving".into();
        assert!(seat(obs, std::slice::from_ref(&neighbor)).is_none());
        neighbor.1 = "fixed".into();
        neighbor.3[witness.face_zero_based].swap(0, 1);
        assert!(seat(obs, std::slice::from_ref(&neighbor)).is_none());
        neighbor.3[witness.face_zero_based].swap(0, 1);
        neighbor.3[witness.face_zero_based][0][0] += 0.001;
        assert!(seat(obs, &[neighbor]).is_none());
    }
}
