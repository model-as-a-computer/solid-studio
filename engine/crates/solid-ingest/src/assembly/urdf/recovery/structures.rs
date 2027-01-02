//! Review large residual surfaces independently of repeat retrieval.
use super::*;
use completion::{validation, Solid};
use repair::structure;
mod patterns;
use std::collections::{BTreeSet, HashMap};

#[derive(Serialize, Deserialize)]
pub struct Structure {
    pub previous_proposal: bool,
    pub original_edges: usize,
    pub attached: Vec<usize>,
    pub attached_faces: usize,
    pub joined: Option<Joined>,
    pub support: Vec<String>,
    pub inferred_faces: usize,
    pub supported: Option<Candidate>,
    pub target: String,
    pub patch_no: usize,
    pub start: usize,
    pub faces: usize,
    pub span_mm: f64,
    pub audit: structure::Audit,
    pub walls: Vec<Band>,
    pub circles: Vec<patterns::Circle>,
    pub steps: Vec<patterns::Step>,
    pub failure: Option<String>,
    pub candidate: Option<Candidate>,
}
#[derive(Serialize, Deserialize)]
pub struct Joined {
    pub file: String,
    pub sha256: String,
}
#[derive(Serialize, Deserialize)]
pub struct Candidate {
    pub file: String,
    pub sha256: String,
    pub volume_mm3: f64,
    pub deviation: Option<repair::SurfaceDeviation>,
    pub changed: usize,
    pub touching: Vec<String>,
    pub axial_peers: Vec<String>,
    pub max_diameter_change_mm: f64,
    pub max_endpoint_change_mm: f64,
    pub preview_world_mm: Vec<Triangle>,
}

type Vertex = [u32; 3];
type Rim = BTreeSet<(Vertex, Vertex)>;

// Same visual and exact IEEE coordinates only. Complementary interface
// facets on opposite solids have opposite winding and distinct source IDs.
fn rim(mesh: &[Triangle]) -> Rim {
    let mut result = Rim::new();
    for t in mesh {
        let [a, b, c] = t.map(|p| p.map(|v| if v == 0. { 0 } else { v.to_bits() }));
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if !result.remove(&(v, u)) && !result.insert((u, v)) {
                return Rim::new();
            }
        }
    }
    result
}

struct Piece<'a> {
    no: usize,
    faces: &'a [Triangle],
    rim: Rim,
}
fn attach(raw: &[Triangle], pieces: &[Piece<'_>], row: &mut Structure) -> Vec<Triangle> {
    let mut mesh = raw.to_vec();
    let initial = rim(raw);
    row.original_edges = repair::diagnose_mesh(raw).open_edges;
    let indices = continuations(&initial, pieces);
    for i in indices {
        row.attached.push(pieces[i].no);
        mesh.extend_from_slice(pieces[i].faces);
    }
    row.attached_faces = mesh.len() - raw.len();
    mesh
}
fn continuations(initial: &Rim, pieces: &[Piece<'_>]) -> Vec<usize> {
    let mut need: Rim = initial.iter().map(|&(a, b)| (b, a)).collect();
    if need.is_empty() {
        return vec![];
    }
    let mut supply = HashMap::<_, Vec<usize>>::new();
    for (i, p) in pieces.iter().enumerate() {
        for &e in &p.rim {
            supply.entry(e).or_default().push(i);
        }
    }
    // Walk only forced continuations. A face may introduce a new edge
    // only when another source patch supplies its reverse. Never reuse
    // a consumed edge or attach a free-standing closed shell.
    let mut sealed = Rim::new();
    let mut used = BTreeSet::new();
    let mut added = Vec::new();
    for _ in 0..256 {
        let next = need.iter().find_map(|e| {
            let mut viable = supply.get(e)?.iter().copied().filter(|i| {
                !used.contains(i)
                    && pieces[*i].rim.iter().all(|&(a, b)| {
                        !sealed.contains(&(a, b))
                            && !need.contains(&(b, a))
                            && (need.contains(&(a, b))
                                || supply
                                    .get(&(b, a))
                                    .is_some_and(|v| v.iter().any(|j| !used.contains(j))))
                    })
            });
            let pick = viable.next()?;
            viable.next().is_none().then_some(pick)
        });
        let Some(i) = next else { break };
        used.insert(i);
        added.push(i);
        for &(a, b) in &pieces[i].rim {
            if need.remove(&(a, b)) {
                sealed.insert((a, b));
                sealed.insert((b, a));
            } else {
                need.insert((b, a));
            }
        }
    }
    // Keep only complete islands. Partial walks must not influence a
    // subsequent independent gap check.
    let mut discard = Rim::new();
    for &(a, b) in &need {
        if !initial.contains(&(b, a)) {
            discard.insert((b, a));
        }
    }
    loop {
        let before = added.len();
        added.retain(|&i| {
            if pieces[i].rim.is_disjoint(&discard) {
                return true;
            }
            for &(a, b) in &pieces[i].rim {
                discard.insert((b, a));
            }
            false
        });
        if before == added.len() {
            break;
        }
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_unambiguous_opposed_source_pieces_can_complete_a_loop() {
        let f = as_mesh(&crate::assembly::make_box_triangles([48., 20., 8.]));
        let source = rim(&f[2..]);
        let piece = |i: usize| Piece {
            no: i + 1,
            faces: &f[i..i + 1],
            rim: rim(&f[i..i + 1]),
        };
        let pair = [piece(0), piece(1)];
        assert_eq!(continuations(&source, &pair).len(), 2);
        assert!(continuations(&source, &pair[..1]).is_empty());
        assert!(continuations(&source, &[piece(0), piece(1), piece(1)]).is_empty());
        let reverse = f[1];
        let back = [[reverse[2], reverse[1], reverse[0]]];
        assert!(continuations(
            &source,
            &[
                piece(0),
                Piece {
                    no: 3,
                    faces: &back,
                    rim: rim(&back)
                }
            ]
        )
        .is_empty());
    }
    fn bores() -> Vec<Band> {
        (0..6)
            .map(|i| {
                let theta = std::f64::consts::TAU * i as f64 / 6.;
                Band {
                    first_face: i,
                    bore: true,
                    diameter_mm: 5.5,
                    length_mm: 6.,
                    center_mm: [29. * theta.sin(), 29. * theta.cos(), 0.],
                    axis: [0., 0., 1.],
                    trimmed: false,
                    faces: 32,
                    max_radial_error_mm: 0.,
                }
            })
            .collect()
    }
    #[test]
    fn reject_caps_across_either_end_of_a_bore() {
        let mut bore = bores().remove(0);
        let cap = |z| [[[-3., 26., z], [3., 26., z], [0., 32., z]]];
        assert!(structure::blocks_bore(&cap(3.), &bore));
        assert!(structure::blocks_bore(&cap(-3.), &bore));
        assert!(!structure::blocks_bore(&cap(4.), &bore));
        assert!(!structure::blocks_bore(&cap(0.), &bores()[2]));
        bore.bore = false;
        assert!(!structure::blocks_bore(&cap(0.), &bore));
    }
    #[test]
    fn complete_circle_and_steps_survive_axis_reversal() {
        let mut holes = bores();
        let c = patterns::circles(&holes);
        assert_eq!(c.len(), 1);
        assert!((c[0].pitch_diameter_mm - 58.).abs() < 1e-8);
        assert!(patterns::circles(&holes[1..]).is_empty());
        let mut outer = holes[0].clone();
        outer.first_face = 18;
        outer.diameter_mm = 8.;
        outer.center_mm[2] = 6.;
        holes.push(outer);
        assert_eq!(patterns::steps(&holes).len(), 1);
        let mut other = holes.clone();
        other[6].axis[2] = -1.;
        assert!(preserve(&holes, &other).is_ok());
        other[6].center_mm[0] += 0.08;
        assert!(patterns::steps(&other).is_empty());
        assert!(preserve(&holes, &other).is_err());
        other = holes.clone();
        other[2].diameter_mm += 0.09;
        assert!(preserve(&holes, &other).is_err());
        other = holes.clone();
        other.push(holes[0].clone());
        assert!(preserve(&holes, &other).is_err());
    }
}

pub(super) fn inspect(
    parts: &[Part],
    links: &[Link],
    joints: &[Joint],
    solids: &[Solid],
    residuals: &[(String, Vec<Triangle>)],
    pairs: &[AxialPair],
    dest: &Path,
) -> Result<Vec<Structure>, String> {
    let mut rows = Vec::new();
    let anchors = completion::anchors(links, joints);
    let link_by_id = parts
        .iter()
        .map(|p| (p.id.as_str(), p.link.as_str()))
        .collect::<HashMap<_, _>>();
    for (index, p) in parts.iter().enumerate() {
        if p.closed_candidate
            || (p.self_contact.is_none() && p.patch_sizes.is_empty())
            || p.topology.triangle_count < 64
        {
            continue;
        }
        let mesh = as_mesh(
            &crate::assembly::parse_stl_triangles(&fs::read(dest.join(&p.file)).map_err(err)?)
                .map_err(err)?,
        );
        let frame = p.world_frame(links)?;
        let mut start = 0;
        let single = [mesh.len()];
        let sizes = if p.patch_sizes.is_empty() {
            &single[..]
        } else {
            &p.patch_sizes[..]
        };
        let mut pieces = Vec::new();
        let mut at = 0;
        for (i, &n) in sizes.iter().enumerate() {
            let faces = mesh.get(at..at + n).ok_or("零散面序错误")?;
            if n <= 256 {
                let (lo, hi) = solid_geometry::bounds(faces)?;
                if n < 64 || (0..3).all(|k| hi[k] - lo[k] < 40.) {
                    pieces.push(Piece {
                        no: i + 1,
                        faces,
                        rim: rim(faces),
                    });
                }
            }
            at += n;
        }
        let mut reserved = HashMap::new();
        if !pieces.is_empty() {
            let mut cursor = 0;
            for &n in sizes {
                let chunk = &mesh[cursor..cursor + n];
                cursor += n;
                if n < 64 {
                    continue;
                }
                let (lo, hi) = solid_geometry::bounds(chunk)?;
                if (0..3).all(|k| hi[k] - lo[k] < 40.) {
                    continue;
                }
                for i in continuations(&rim(chunk), &pieces) {
                    *reserved.entry(pieces[i].no).or_insert(0usize) += 1;
                }
            }
        }
        for (n, &faces) in sizes.iter().enumerate() {
            let offset = start;
            start += faces;
            if faces < 64 {
                continue;
            }
            let raw = mesh.get(offset..start).ok_or("结构件面序错误")?;
            let (lo, hi) = solid_geometry::bounds(raw)?;
            let span_mm = (0..3).map(|i| (hi[i] - lo[i]) as f64).fold(0., f64::max);
            if span_mm < 40.0 {
                continue;
            }
            let patch_no = if p.patch_sizes.is_empty() { 0 } else { n + 1 };
            let previous_proposal = p.repair_proposal.is_some()
                || p.patch_trials
                    .iter()
                    .any(|t| t.patch_no == patch_no && t.proposal.is_some());
            let mut row = Structure {
                target: p.id.clone(),
                patch_no,
                start: offset,
                faces,
                span_mm,
                previous_proposal,
                original_edges: 0,
                attached: vec![],
                attached_faces: 0,
                audit: Default::default(),
                walls: p
                    .walls
                    .iter()
                    .filter(|w| (offset..start).contains(&w.first_face))
                    .cloned()
                    .collect(),
                circles: Vec::new(),
                steps: Vec::new(),
                failure: None,
                candidate: None,
                joined: None,
                support: vec![],
                inferred_faces: 0,
                supported: None,
            };
            row.circles = patterns::circles(&row.walls);
            row.steps = patterns::steps(&row.walls);
            let mut joined = attach(raw, &pieces, &mut row);
            if row.attached.iter().any(|a| reserved.get(a) != Some(&1)) {
                row.attached.clear();
                row.attached_faces = 0;
                joined.truncate(raw.len());
            }
            if row.attached_faces > 0 {
                let d = repair::diagnose_mesh(&joined);
                if d.open_edges >= row.original_edges
                    || d.non_manifold_edges > 0
                    || d.flipped_edges > 0
                    || d.shell_count != 1
                {
                    row.attached.clear();
                    row.attached_faces = 0;
                    joined.truncate(raw.len());
                } else {
                    let file = format!("joined/body-{:05}-p{patch_no:04}.stl", index + 1);
                    fs::create_dir_all(dest.join("joined")).map_err(err)?;
                    let data = interop::export_stl_binary(
                        &joined,
                        "Studio | observed facets only | not for manufacture",
                        1.,
                    )?;
                    if as_mesh(&crate::assembly::parse_stl_triangles(&data).map_err(err)?) != joined
                    {
                        return Err("拼接面回读不一致".into());
                    }
                    fs::write(dest.join(&file), data).map_err(err)?;
                    let sha256 = crate::sha256_file(&dest.join(&file)).map_err(err)?.1;
                    row.joined = Some(Joined { file, sha256 });
                }
            }
            let evidence = |caps: &[Triangle]| {
                let mut found = Vec::new();
                for (id, link, _, other) in solids {
                    if *link == p.link && repair::supports_patch(other, caps) {
                        found.push(id.clone())
                    }
                }
                if let Some(a) = anchors.get(&p.link) {
                    for (id, other) in residuals {
                        let Some(b) = link_by_id.get(id.as_str()).and_then(|l| anchors.get(*l))
                        else {
                            continue;
                        };
                        if let Some(mirror) = completion::mirror(a, b) {
                            let reflected =
                                caps.iter().map(|&t| mirror.apply(t)).collect::<Vec<_>>();
                            if repair::supports_patch(other, &reflected) {
                                found.push(id.clone());
                            }
                        }
                    }
                }
                found
            };
            match propose(&joined, &mut row, frame, solids, pairs, evidence) {
                Ok((mut c, bytes)) => {
                    let folder = if c.deviation.is_some() {
                        "structures"
                    } else {
                        "supported"
                    };
                    fs::create_dir_all(dest.join(folder)).map_err(err)?;
                    c.file = format!("{folder}/body-{:05}-p{patch_no:04}.stl", index + 1);
                    fs::write(dest.join(&c.file), bytes).map_err(err)?;
                    c.sha256 = crate::sha256_file(&dest.join(&c.file)).map_err(err)?.1;
                    if c.deviation.is_some() {
                        row.candidate = Some(c)
                    } else {
                        row.supported = Some(c)
                    }
                }
                Err(e) => row.failure = Some(e),
            }
            rows.push(row);
        }
    }
    rows.sort_by(|a, b| b.span_mm.total_cmp(&a.span_mm));
    Ok(rows)
}

// Match both ends, allowing reversed axis parametrisation. A concentric
// counterbore or another nearby instance cannot satisfy two observations.
fn preserve(before: &[Band], after: &[Band]) -> Result<(f64, f64), String> {
    let mut used = vec![false; after.len()];
    let mut aligned = Vec::new();
    let mut diameter = 0f64;
    let mut end = 0f64;
    for a in before {
        let mut choices = Vec::new();
        for (i, b) in after.iter().enumerate() {
            let d = (a.diameter_mm - b.diameter_mm).abs();
            if used[i] || a.bore != b.bore || d > 0.05 {
                continue;
            }
            let dot = (0..3).map(|k| a.axis[k] * b.axis[k]).sum::<f64>();
            if dot.abs() < 0.99999 {
                continue;
            }
            let offset = [-0.5, 0.5]
                .into_iter()
                .map(|sign| {
                    (0..3)
                        .map(|k| {
                            (a.center_mm[k] - b.center_mm[k]
                                + sign
                                    * (a.length_mm * a.axis[k]
                                        - dot.signum() * b.length_mm * b.axis[k]))
                                .powi(2)
                        })
                        .sum::<f64>()
                        .sqrt()
                })
                .fold(0., f64::max);
            if offset <= 0.05 {
                choices.push((i, d, offset));
            }
        }
        if choices.len() != 1 {
            return Err(format!(
                "圆柱面 Ø{:.4} mm 端点或直径未唯一复现",
                a.diameter_mm
            ));
        }
        let (i, d, offset) = choices[0];
        used[i] = true;
        let mut w = after[i].clone();
        w.first_face = a.first_face;
        aligned.push(w);
        diameter = diameter.max(d);
        end = end.max(offset);
    }
    let steps = patterns::steps(&aligned);
    for p in patterns::steps(before) {
        if !steps
            .iter()
            .any(|q| p.small_face == q.small_face && p.large_face == q.large_face)
        {
            return Err("原同轴台阶孔未复现".into());
        }
    }
    let circles = patterns::circles(&aligned);
    for p in patterns::circles(before) {
        if !circles.iter().any(|q| {
            p.member_faces == q.member_faces
                && (p.pitch_diameter_mm - q.pitch_diameter_mm).abs() <= 0.05
        }) {
            return Err("原等距孔圈未复现".into());
        }
    }
    Ok((diameter, end))
}

fn propose(
    raw: &[Triangle],
    row: &mut Structure,
    frame: Mat4,
    solids: &[Solid],
    pairs: &[AxialPair],
    evidence: impl FnOnce(&[Triangle]) -> Vec<String>,
) -> Result<(Candidate, Vec<u8>), String> {
    let result = structure::review_mesh(raw, &mut row.audit)?;
    let bytes = interop::export_stl_binary(&result, "Studio | structure review | local mm", 1.)?;
    let stored = as_mesh(&crate::assembly::parse_stl_triangles(&bytes).map_err(err)?);
    if stored != result {
        return Err("结构件 STL 回读不一致".into());
    }
    let volume_mm3 = validation::check(&stored)?;
    let world: Vec<_> = stored
        .iter()
        .map(|t| {
            t.map(|p| {
                frame
                    .transform_point(p.map(|x| x as f64 * 0.001))
                    .map(|x| (x * 1000.) as f32)
            })
        })
        .collect();
    row.inferred_faces = world.len().saturating_sub(raw.len());
    let deviation =
        match repair::verify_surface_deviation(raw, &stored, repair::DEFAULT_PRECISION_MM) {
            Ok(d) => Some(d),
            Err(e) if row.joined.is_some() && (1..=8).contains(&row.inferred_faces) => {
                // Validate retained faces independently. The new faces can
                // only support a separate hypothesis, never a precision pass.
                repair::verify_surface_deviation(
                    raw,
                    &stored[..raw.len()],
                    repair::DEFAULT_PRECISION_MM,
                )?;
                row.support = evidence(&world[raw.len()..]);
                if row.support.is_empty() {
                    return Err(e);
                }
                row.failure = Some(e);
                None
            }
            Err(e) => return Err(e),
        };
    validation::check(&world)?;
    if row
        .walls
        .iter()
        .any(|w| structure::blocks_bore(&world[raw.len()..], w))
    {
        return Err("补面会横穿原孔轴线".into());
    }
    let (max_diameter_change_mm, max_endpoint_change_mm) =
        preserve(&row.walls, &interfaces::measure_walls(&world, true))?;
    let axial_peers =
        validation::recheck_axes(&row.target, row.start..row.start + row.faces, &world, pairs)?;
    let changed: Vec<_> = world
        .iter()
        .enumerate()
        .filter_map(|(i, t)| (i >= row.faces || raw.get(i) != stored.get(i)).then_some(*t))
        .collect();
    if changed.is_empty() {
        return Err("无重建面".into());
    }
    let touching = validation::contacts(&changed, solids, &row.target)?;
    Ok((
        Candidate {
            file: String::new(),
            sha256: String::new(),
            volume_mm3,
            deviation,
            changed: changed.len(),
            touching,
            axial_peers,
            max_diameter_change_mm,
            max_endpoint_change_mm,
            preview_world_mm: if changed.len() <= 256 {
                changed
            } else {
                vec![]
            },
        },
        bytes,
    ))
}
