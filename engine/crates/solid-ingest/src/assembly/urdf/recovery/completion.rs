//! Search original, verified solids first. A measured open patch is the
//! unit of observation. No candidate from this pass can seed another one.
use super::*;
use solid_geometry::{registration::Closest, Point};
use std::collections::HashMap;

mod decision;
mod joint;
pub(super) mod validation;
pub use decision::Decision;
// Mesh-to-mesh retrieval window only. The precision repair gate is unchanged.
const WINDOW: f64 = 0.25;
pub(super) type Solid = (String, String, (Point, Point), Vec<Triangle>);

#[derive(Default, Serialize, Deserialize)]
pub struct Search {
    pub residual_groups: usize,
    pub fragments: usize,
    pub considered: usize,
    pub orientations: usize,
    pub transfers: Vec<Transfer>,
}

#[derive(Serialize, Deserialize)]
pub struct Transfer {
    pub target: String,
    pub patch_no: usize,
    pub first_face_zero_based: usize,
    pub input_faces: usize,
    pub donor: String,
    pub placement: Placement,
    pub observed_area_mm2: f64,
    pub donor_area_mm2: f64,
    pub p95_mm: f64,
    pub worst_mm: f64,
    pub supported_fraction: f64,
    pub reverse_peak_mm: f64,
    pub open_edges: usize,
    pub alternatives: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    pub reason: Option<String>,
    pub reconstruction: Option<Reconstruction>,
}

#[derive(Serialize, Deserialize)]
pub struct Reconstruction {
    pub file: String,
    pub sha256: String,
    pub added_faces: usize,
    #[serde(default)]
    pub replaced_faces: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview_world_mm: Vec<Triangle>,
    pub volume_mm3: f64,
    pub reference_delta: repair::SurfaceDeviation,
    pub original_delta: Option<repair::SurfaceDeviation>,
    pub original_failure: Option<String>,
    pub axial_peers: Vec<String>,
    pub touching: Vec<String>,
}
impl Transfer {
    pub fn method(&self) -> &'static str {
        if self.reconstruction.is_some()
            && self.decision.as_ref().is_some_and(|d| d.retile.is_some())
        {
            return "重复组拓扑重构";
        }
        if self
            .decision
            .as_ref()
            .is_some_and(|d| d.peer_patch.is_some())
        {
            "残片交叉复核"
        } else if self.placement.joint_mirror {
            "关节镜像"
        } else if self.placement.reflected {
            "镜像检索"
        } else {
            "重复件"
        }
    }
    pub fn status(&self) -> &'static str {
        match &self.reconstruction {
            None => "未生成",
            Some(r) if r.original_delta.is_some() => "双向限内 · 未应用",
            Some(_) => "仅重建假设 · 未应用",
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Placement {
    pub axes: [usize; 3],
    pub signs: Point,
    pub offset_mm: Point,
    pub reflected: bool,
    pub joint_mirror: bool,
}
impl Placement {
    fn forward(self, p: Point) -> Point {
        std::array::from_fn(|k| p[self.axes[k]] * self.signs[k] + self.offset_mm[k])
    }
    fn inverse(self, p: Point) -> Point {
        let mut q = [0.; 3];
        for k in 0..3 {
            q[self.axes[k]] = (p[k] - self.offset_mm[k]) * self.signs[k];
        }
        q
    }
    pub(super) fn apply(self, t: Triangle) -> Triangle {
        let mut t = t.map(|p| self.forward(p));
        if self.reflected {
            t.swap(1, 2);
        }
        t
    }
}

fn centroid(t: &Triangle) -> Point {
    std::array::from_fn(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.)
}
fn area(t: &Triangle) -> f64 {
    let [a, b, c] = t.map(|p| p.map(f64::from));
    let mut sum = 0.;
    for k in 0..3 {
        let i = (k + 1) % 3;
        let j = (k + 2) % 3;
        sum += ((b[i] - a[i]) * (c[j] - a[j]) - (b[j] - a[j]) * (c[i] - a[i])).powi(2);
    }
    sum.sqrt() * 0.5
}

struct Shape {
    center: Point,
    extent: Point,
    area: f64,
}
impl Shape {
    fn new(mesh: &[Triangle]) -> Result<Self, String> {
        let (lo, hi) = solid_geometry::bounds(mesh)?;
        Ok(Self {
            center: std::array::from_fn(|i| (hi[i] + lo[i]) * 0.5),
            extent: std::array::from_fn(|i| hi[i] - lo[i]),
            area: mesh.iter().map(area).sum(),
        })
    }
}

pub(super) struct Anchor {
    origin: Point,
    kind: String,
    axis: Point,
}
pub(super) fn anchors(links: &[Link], joints: &[Joint]) -> HashMap<String, Anchor> {
    let mut map = HashMap::new();
    for j in joints {
        if let Some(l) = links.iter().find(|l| l.name == j.child) {
            let frame = l.world_from_link_m;
            let length = j.axis_local.iter().map(|x| x * x).sum::<f64>().sqrt();
            map.insert(
                l.name.clone(),
                Anchor {
                    origin: std::array::from_fn(|i| (frame[i][3] * 1000.) as f32),
                    axis: std::array::from_fn(|i| {
                        ((0..3).map(|k| frame[i][k] * j.axis_local[k]).sum::<f64>()
                            / length.max(1e-9)) as f32
                    }),
                    kind: j.kind.clone(),
                },
            );
        }
    }
    map
}

pub(super) fn mirror(a: &Anchor, b: &Anchor) -> Option<Placement> {
    if a.kind != b.kind {
        return None;
    }
    let k = (0..3).find(|&k| (a.origin[k] - b.origin[k]).abs() > 1.)?;
    if (0..3).any(|i| i != k && (a.origin[i] - b.origin[i]).abs() > 0.1) {
        return None;
    }
    let mut signs = [1.; 3];
    signs[k] = -1.;
    if a.kind != "fixed"
        && (0..3)
            .map(|i| a.axis[i] * signs[i] * b.axis[i])
            .sum::<f32>()
            .abs()
            < 0.99999
    {
        return None;
    }
    let mut offset_mm = [0.; 3];
    offset_mm[k] = a.origin[k] + b.origin[k];
    Some(Placement {
        axes: [0, 1, 2],
        signs,
        offset_mm,
        reflected: true,
        joint_mirror: true,
    })
}

const AXES: [([usize; 3], f32); 6] = [
    ([0, 1, 2], 1.),
    ([1, 2, 0], 1.),
    ([2, 0, 1], 1.),
    ([1, 0, 2], -1.),
    ([0, 2, 1], -1.),
    ([2, 1, 0], -1.),
];
fn placements(a: &Shape, b: &Shape, sym: Option<Placement>) -> Vec<Placement> {
    let mut out = Vec::new();
    if let Some(p) = sym {
        let c = p.forward(a.center);
        if (0..3).all(|k| (c[k] - b.center[k]).abs() * 2. + b.extent[k] <= a.extent[k] + 1.) {
            out.push(p);
        }
    }
    for (axes, parity) in AXES {
        if (0..3).any(|k| (a.extent[axes[k]] - b.extent[k]).abs() > 0.6) {
            continue;
        }
        for x in [1., -1.] {
            for y in [1., -1.] {
                for z in [1., -1.] {
                    let signs = [x, y, z];
                    let reflected = x * y * z * parity < 0.;
                    let offset_mm =
                        std::array::from_fn(|k| b.center[k] - signs[k] * a.center[axes[k]]);
                    out.push(Placement {
                        axes,
                        signs,
                        offset_mm,
                        reflected,
                        joint_mirror: false,
                    });
                }
            }
        }
    }
    out
}

fn score(model: &Closest, mesh: &[Triangle], p: Placement, step: usize) -> Option<(f64, f64)> {
    let mut dist = Vec::new();
    let mut peak = 0f64;
    for t in mesh.iter().step_by(step) {
        for v in [t[0], t[1], t[2], centroid(t)] {
            let d = model.on_surface(p.inverse(v)).ok()?.0;
            if d > 0.5 {
                return None;
            }
            peak = peak.max(d);
            dist.push(d);
        }
    }
    let k = (dist.len() - 1) * 95 / 100;
    let p95 = *dist.select_nth_unstable_by(k, f64::total_cmp).1;
    (p95 <= 0.2).then_some((p95, peak))
}

type Donor<'a> = (
    &'a String,
    &'a String,
    &'a Vec<Triangle>,
    Shape,
    std::cell::OnceCell<Closest>,
);
struct Catalog<'a> {
    solids: &'a [Solid],
    anchors: HashMap<String, Anchor>,
    donors: Vec<Donor<'a>>,
}
#[derive(Clone, Copy)]
struct Observation<'a> {
    id: &'a str,
    link_id: &'a str,
    patch_no: usize,
    start: usize,
    patch: &'a [Triangle],
    local: &'a [Triangle],
    frame: Mat4,
}
impl<'a> Catalog<'a> {
    fn new(
        parts: &[Part],
        links: &[Link],
        joints: &[Joint],
        solids: &'a [Solid],
    ) -> Result<Self, String> {
        let by_id: HashMap<_, _> = parts.iter().map(|p| (&p.id, p)).collect();
        let anchors = anchors(links, joints);
        let mut donors = Vec::new();
        for (id, link, _, mesh) in solids {
            if by_id[id].small_detail || by_id[id].topology.shell_count != 1 {
                continue;
            }
            donors.push((
                id,
                link,
                mesh,
                Shape::new(mesh)?,
                std::cell::OnceCell::<Closest>::new(),
            ));
        }

        Ok(Self {
            solids,
            anchors,
            donors,
        })
    }

    fn find(
        &self,
        observed: Observation<'_>,
        pairs: &[AxialPair],
        out: &mut Search,
    ) -> Result<Option<(Transfer, Option<Vec<u8>>)>, String> {
        let Observation {
            id,
            link_id,
            patch_no,
            start,
            patch,
            local,
            frame,
        } = observed;
        let n = patch.len();
        if n < 4 {
            return Ok(None);
        }

        let b = Shape::new(patch)?;
        if b.area < 1. || b.extent.iter().any(|&d| d < 0.1) {
            return Ok(None);
        }
        let diag = repair::diagnose_mesh(patch);
        if diag.open_edges == 0
            || diag.shell_count != 1
            || diag.degenerate_triangles != 0
            || diag.duplicate_triangles != 0
        {
            return Ok(None);
        }
        out.considered += 1;
        let mut hits: Vec<decision::Hit<'_>> = Vec::new();
        for (name, link, mesh, a, cache) in &self.donors {
            if name.as_str() == id {
                continue;
            }
            if b.area < a.area * 0.5 || b.area > a.area * 1.03 {
                continue;
            }
            let sym = self
                .anchors
                .get(*link)
                .zip(self.anchors.get(link_id))
                .and_then(|(x, y)| mirror(x, y));
            let transforms = placements(a, &b, sym);
            if transforms.is_empty() {
                continue;
            }
            if cache.get().is_none() {
                let _ = cache.set(Closest::new(mesh)?);
            }
            let tree = cache.get().unwrap();
            for p in transforms {
                out.orientations += 1;
                if score(tree, patch, p, (n / 24).max(1)).is_none() {
                    continue;
                }
                if let Some((p95, peak)) = score(tree, patch, p, 1) {
                    hits.push((p95, peak, *name, p, *mesh, a.area));
                }
            }
        }
        if hits.is_empty() {
            return Ok(None);
        }
        let surface = Closest::new(patch)?;
        // Prefer an actual mirrored joint over a marginal improvement
        // obtained by freely shifting the two box centres.
        hits.sort_by(|a, b| {
            // Ignore sub-micron noise when deciding between equivalent
            // poses. Prefer proper rotations in the absence of anchors.
            let rank = |p: Placement, d: f64, w: f64| {
                (
                    (d * 1000.).round() as i32 + if p.joint_mirror { 0 } else { 5 },
                    (w * 1000.).round() as i32,
                    p.reflected,
                )
            };
            rank(a.3, a.0, a.1)
                .cmp(&rank(b.3, b.0, b.1))
                .then(a.0.total_cmp(&b.0))
                .then(a.1.total_cmp(&b.1))
        });
        for &(p95_mm, worst_mm, name, placement, mesh, donor_area_mm2) in &hits {
            let mut supported = 0.;
            let mut reverse_peak_mm = 0f64;
            for t in mesh {
                let q = placement.apply(*t);
                let d = surface.on_surface(centroid(&q))?.0;
                if d <= 0.2 {
                    supported += area(t);
                }
                reverse_peak_mm = reverse_peak_mm.max(d);
            }
            let supported_fraction = supported / donor_area_mm2;
            if supported_fraction < 0.5 {
                continue;
            }
            let mut transfer = Transfer {
                target: id.to_owned(),
                patch_no,
                first_face_zero_based: start,
                input_faces: n,
                donor: name.clone(),
                placement,
                observed_area_mm2: b.area,
                donor_area_mm2,
                p95_mm,
                worst_mm,
                supported_fraction,
                reverse_peak_mm,
                open_edges: diag.open_edges,
                alternatives: hits.len() - 1,
                decision: None,
                reason: None,
                reconstruction: None,
            };
            let aligned: Vec<_> = mesh.iter().map(|&t| placement.apply(t)).collect();
            let ambiguous = hits.iter().any(|&(d, w, _, p, g, _)| {
                if d > p95_mm + 0.01 || w > worst_mm + 0.025 {
                    return false;
                }
                if std::ptr::eq(mesh, g)
                    && p.axes == placement.axes
                    && p.signs == placement.signs
                    && (0..3).all(|i| (p.offset_mm[i] - placement.offset_mm[i]).abs() < 0.02)
                {
                    return false;
                }
                let other: Vec<_> = g.iter().map(|&t| p.apply(t)).collect();
                repair::verify_surface_deviation(&aligned, &other, repair::DEFAULT_PRECISION_MM)
                    .is_err()
            });
            if ambiguous {
                let bytes = decision::resolve(
                    &mut transfer,
                    observed,
                    &surface,
                    &hits,
                    self.solids,
                    pairs,
                )?;
                return Ok(Some((transfer, bytes)));
            } else {
                match validation::reconstruct(&transfer, local, frame, &aligned, self.solids, pairs)
                {
                    Ok((r, bytes)) => {
                        transfer.reconstruction = Some(r);
                        return Ok(Some((transfer, Some(bytes))));
                    }
                    Err(msg) => transfer.reason = Some(msg),
                }
            }
            return Ok(Some((transfer, None)));
        }
        Ok(None)
    }
}

pub(super) fn search(
    parts: &[Part],
    links: &[Link],
    joints: &[Joint],
    solids: &[Solid],
    residuals: &[(String, Vec<Triangle>)],
    pairs: &[AxialPair],
    dest: &Path,
) -> Result<Search, String> {
    let mut out = Search {
        residual_groups: residuals.len(),
        ..Default::default()
    };

    let by_id: HashMap<_, _> = parts.iter().map(|p| (&p.id, p)).collect();
    let catalog = Catalog::new(parts, links, joints, solids)?;
    let peers = decision::peer_index(parts, residuals)?;
    let mut observations = BTreeMap::new();
    for (id, world) in residuals {
        let target = by_id[id];
        let frame = target.world_frame(links)?;
        let local = as_mesh(
            &crate::assembly::parse_stl_triangles(&fs::read(dest.join(&target.file)).map_err(err)?)
                .map_err(err)?,
        );
        if local.len() != world.len() {
            return Err("残片面序已变化".into());
        }
        let mut end = 0;
        for (i, &n) in target.patch_sizes.iter().enumerate() {
            let start = end;
            end += n;
            out.fragments += 1;

            let observation = Observation {
                id,
                link_id: &target.link,
                patch_no: i + 1,
                start,
                patch: &world[start..end],
                local: &local[start..end],
                frame,
            };
            if let Some((mut transfer, mut bytes)) = catalog.find(observation, pairs, &mut out)? {
                if bytes.is_none() && transfer.decision.is_some() {
                    bytes =
                        decision::cross_check(&mut transfer, observation, &peers, solids, pairs)?;
                    if bytes.is_none()
                        && transfer
                            .decision
                            .as_ref()
                            .is_some_and(|d| d.repeats.len() >= 2)
                    {
                        observations.insert(
                            out.transfers.len(),
                            joint::Measured::new(observation, solids),
                        );
                    }
                }
                if let (Some(r), Some(bytes)) = (&mut transfer.reconstruction, bytes) {
                    fs::create_dir_all(dest.join("hypotheses")).map_err(err)?;
                    r.file = format!("hypotheses/v{:03}-p{:04}.stl", target.visual_no, i + 1);
                    fs::write(dest.join(&r.file), bytes).map_err(err)?;
                    r.sha256 = crate::sha256_file(&dest.join(&r.file)).map_err(err)?.1;
                }
                out.transfers.push(transfer);
            }
        }
    }
    decision::group_repeats(&mut out.transfers);
    joint::rebuild(
        &mut out.transfers,
        &observations,
        solids,
        pairs,
        &by_id,
        dest,
    )?;
    Ok(out)
}

mod holdout;
pub use holdout::evaluate_masked;
