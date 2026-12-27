//! Shared SLS/MJF job used by the desktop and the 3MF writer.
//! One build set per assembly, no scaling or rotation. Bounding box separation
//! is conservative, even for a highly concave solid. Powder access is a
//! sampled geometric screen, not certification of a physical depowdering run.
use crate::sla_slicer::raster::{sections, Grid, Triangle};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
pub const BED: f64 = 350.;
pub const GAP: f64 = 5.;
pub const BORE: f64 = 3.;
pub use solid_geometry::printing::{powder_quote as quote, GF, NYLON};

fn mesh_digest(mesh: &[Triangle]) -> String {
    let t: Vec<_> = mesh
        .iter()
        .map(|t| t.map(|p| p.map(|x| if x == 0. { 0. } else { x as f32 })))
        .collect();
    solid_geometry::dfm::digest(&t)
}

#[derive(Clone, Debug)]
pub struct Input {
    pub id: String,
    pub material: String,
    pub mesh: Vec<Triangle>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Escape {
    pub status: String,
    pub method: String,
    pub minimum_channel_mm: f64,
    pub pitch_mm: f64,
    pub trapped_mm3: f64,
    pub at_source_mm: Option<[f64; 3]>,
}
impl Escape {
    pub fn clear(&self) -> bool {
        self.status == "clear"
    }
    pub fn label(&self) -> &str {
        match self.status.as_str() {
            "clear" => "几何筛查通过",
            "sealed" => "封闭积粉",
            "constricted" => "抽粉通道受限",
            _ => "需复核",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Placement {
    pub part_id: String,
    pub source_mesh_sha256: String,
    pub material: String,
    pub translation_mm: [f64; 3],
    pub source_min_mm: [f64; 3],
    pub bounds_min_mm: [f64; 3],
    pub bounds_max_mm: [f64; 3],
    pub volume_mm3: f64,
    pub spacing_checked: bool,
    pub powder_escape: Escape,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tray {
    pub process: String,
    pub material: String,
    pub tray: usize,
    pub bed_mm: [f64; 3],
    pub min_spacing_mm: f64,
    pub margin_mm: f64,
    pub placements: Vec<Placement>,
}
impl Tray {
    pub fn validate(&self) -> Result<(), String> {
        if self.process != "sls_mjf"
            || self.tray == 0
            || !matches!(self.material.as_str(), GF | NYLON)
            || self.bed_mm != [BED; 3]
            || self.min_spacing_mm != GAP
            || self.margin_mm != GAP
            || self.placements.is_empty()
        {
            return Err("Invalid powder build definition".into());
        }
        let mut ids = HashSet::new();
        for (i, p) in self.placements.iter().enumerate() {
            let e = &p.powder_escape;
            if p.part_id.is_empty()
                || !ids.insert(p.part_id.as_str())
                || p.source_mesh_sha256.len() != 64
                || !p.source_mesh_sha256.bytes().all(|b| b.is_ascii_hexdigit())
                || p.source_min_mm
                    .iter()
                    .chain(&p.translation_mm)
                    .any(|v| !v.is_finite())
                || !p.volume_mm3.is_finite()
                || p.volume_mm3 < 0.
                || e.method.is_empty()
                || e.minimum_channel_mm != BORE
                || !(0.0..=0.5001).contains(&e.pitch_mm)
                || !matches!(
                    e.status.as_str(),
                    "clear" | "sealed" | "constricted" | "review"
                )
                || !e.trapped_mm3.is_finite()
                || e.trapped_mm3 < 0.
                || e.clear()
                    && (p.volume_mm3 <= 0. || e.trapped_mm3 != 0. || e.at_source_mm.is_some())
                || matches!(e.status.as_str(), "sealed" | "constricted")
                    && (e.trapped_mm3 <= 0. || e.at_source_mm.is_none())
                || p.material != self.material
                || !p.spacing_checked
                || !fits(&self.placements[..i], p.bounds_min_mm, p.bounds_max_mm)
                || (0..3).any(|a| {
                    (p.bounds_min_mm[a] - p.translation_mm[a] - p.source_min_mm[a]).abs() > 1e-6
                })
            {
                return Err(format!("Invalid powder placement {}", p.part_id));
            }
        }
        Ok(())
    }
    pub fn clear(&self) -> bool {
        self.placements.iter().all(|p| p.powder_escape.clear())
    }
    pub fn density(&self) -> f64 {
        self.placements.iter().map(|p| p.volume_mm3).sum::<f64>() / (BED * BED * BED) * 100.
    }
}
fn fits(others: &[Placement], lo: [f64; 3], hi: [f64; 3]) -> bool {
    (0..3).all(|a| lo[a] >= GAP - 1e-7 && hi[a] <= BED - GAP + 1e-7 && hi[a] > lo[a])
        && others.iter().all(|p| {
            (0..3).any(|a| {
                hi[a] + GAP <= p.bounds_min_mm[a] + 1e-7 || p.bounds_max_mm[a] + GAP <= lo[a] + 1e-7
            })
        })
}
fn bounds(mesh: &[Triangle]) -> Result<([f64; 3], [f64; 3]), String> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in mesh.iter().flatten() {
        for a in 0..3 {
            if !p[a].is_finite() {
                return Err("Non-finite powder geometry".into());
            }
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    if (0..3).any(|a| hi[a] <= lo[a] || hi[a] - lo[a] > BED - 2. * GAP + 1e-7) {
        return Err("Empty solid or exceeds 340 mm usable powder envelope".into());
    }
    Ok((lo, std::array::from_fn(|a| hi[a] - lo[a])))
}
fn corner(placed: &[Placement], size: [f64; 3]) -> Option<[f64; 3]> {
    let mut anchors = vec![[GAP; 3]];
    for p in placed {
        for a in 0..3 {
            let mut next = p.bounds_min_mm;
            next[a] = p.bounds_max_mm[a] + GAP;
            anchors.push(next);
        }
    }
    anchors.sort_by(|a, b| {
        a[2].total_cmp(&b[2])
            .then(a[1].total_cmp(&b[1]))
            .then(a[0].total_cmp(&b[0]))
    });
    anchors
        .into_iter()
        .find(|lo| fits(placed, *lo, std::array::from_fn(|a| lo[a] + size[a])))
}

pub fn plan(input: &[Input]) -> Result<Vec<Tray>, String> {
    let mut pending = Vec::new();
    let mut ids = HashSet::new();
    for part in input {
        if part.id.is_empty()
            || !ids.insert(part.id.as_str())
            || !matches!(part.material.as_str(), GF | NYLON)
        {
            return Err(format!("Invalid powder grade or member {}", part.id));
        }
        let (lo, size) = bounds(&part.mesh).map_err(|e| format!("{} · {e}", part.id))?;
        pending.push((part, lo, size));
    }
    // Deterministic despite any UI sorting or BOM regrouping.
    pending.sort_by(|(a, _, sa), (b, _, sb)| {
        a.material
            .cmp(&b.material)
            .then(sb[2].total_cmp(&sa[2]))
            .then((sb[0] * sb[1]).total_cmp(&(sa[0] * sa[1])))
            .then(a.id.cmp(&b.id))
    });
    let mut trays: Vec<Tray> = vec![];
    for (part, lo, size) in pending {
        let (volume_mm3, powder_escape) = screen(&part.mesh, lo, size);
        let choice = trays
            .iter()
            .enumerate()
            .filter(|(_, t)| t.material == part.material)
            .find_map(|(i, t)| corner(&t.placements, size).map(|p| (i, p)));
        let (index, base) = choice.unwrap_or_else(|| {
            let i = trays.len();
            trays.push(Tray {
                process: "sls_mjf".into(),
                material: part.material.clone(),
                tray: i + 1,
                bed_mm: [BED; 3],
                min_spacing_mm: GAP,
                margin_mm: GAP,
                placements: vec![],
            });
            (i, [GAP; 3])
        });
        trays[index].placements.push(Placement {
            part_id: part.id.clone(),
            source_mesh_sha256: mesh_digest(&part.mesh),
            material: part.material.clone(),
            translation_mm: std::array::from_fn(|a| base[a] - lo[a]),
            source_min_mm: lo,
            bounds_min_mm: base,
            bounds_max_mm: std::array::from_fn(|a| base[a] + size[a]),
            volume_mm3,
            powder_escape,
            spacing_checked: true,
        });
    }
    for tray in &trays {
        tray.validate()?
    }
    Ok(trays)
}

/// Recompute access from the local coordinates read back out of the
/// 3MF, independently of the producer's profile. Placement and the
/// transformed vertices are checked separately against the selected part.
pub fn verify_screen(p: &Placement, mesh: &[Triangle]) -> Result<(), String> {
    if mesh_digest(mesh) != p.source_mesh_sha256 {
        return Err(format!("Powder geometry digest mismatch for {}", p.part_id));
    }
    let (lo, size) = bounds(mesh)?;
    let (vol, report) = screen(mesh, lo, size);
    if (vol - p.volume_mm3).abs() > 1e-6
        || !report.status.eq(&p.powder_escape.status)
        || report.method != p.powder_escape.method
        || report.minimum_channel_mm != p.powder_escape.minimum_channel_mm
        || (report.pitch_mm - p.powder_escape.pitch_mm).abs() > 1e-10
        || (report.trapped_mm3 - p.powder_escape.trapped_mm3).abs() > 1e-6
        || match (report.at_source_mm, p.powder_escape.at_source_mm) {
            (None, None) => false,
            (Some(a), Some(b)) => (0..3).any(|k| (a[k] - b[k]).abs() > 1e-6),
            _ => true,
        }
    {
        return Err(format!(
            "Powder access differs on the issued geometry for {}",
            p.part_id
        ));
    }
    Ok(())
}

#[path = "powder_spans.rs"]
mod spans;

fn screen(mesh: &[Triangle], lo: [f64; 3], size: [f64; 3]) -> (f64, Escape) {
    let mut report = Escape {
        status: "review".into(),
        method: "".into(),
        minimum_channel_mm: BORE,
        pitch_mm: 0.,
        trapped_mm3: 0.,
        at_source_mm: None,
    };
    let local: Vec<_> = mesh
        .iter()
        .map(|t| t.map(|p| std::array::from_fn(|a| (p[a] - lo[a]) as f32)))
        .collect();
    let volume = match solid_geometry::dfm::volume_mm3(&local) {
        Ok(v) => v,
        Err(e) => {
            report.method = e;
            return (0., report);
        }
    };
    // A manifold rectangular block contains no empty region. Avoid allocating
    // a full machine's worth of voxels for unperforated stock.
    if mesh.len() == 12
        && (size.iter().product::<f64>() - volume).abs() < 1e-6
        && mesh
            .iter()
            .flatten()
            .all(|p| (0..3).all(|a| p[a] == lo[a] || p[a] == lo[a] + size[a]))
    {
        report.status = "clear".into();
        report.method = "closed_block".into();
        return (volume, report);
    }
    let pad = 4.;
    // Keep the original pitch progression for reproducibility. The upper
    // bound limits quantization error even at full machine size.
    let mut pitch = 0.30;
    let mut dims;
    loop {
        dims = size.map(|s| ((s + 2. * pad) / pitch).ceil() as usize);
        if dims.iter().product::<usize>() <= 5_000_000 || pitch >= 0.49999 {
            break;
        }
        pitch += 0.05;
    }
    report.pitch_mm = pitch;
    let origin = lo.map(|x| x - pad);
    let shifted: Vec<Triangle> = mesh
        .iter()
        .map(|t| t.map(|p| std::array::from_fn(|a| p[a] - origin[a])))
        .collect();
    let [nx, ny, nz] = dims;
    let grid = Grid {
        nx,
        ny,
        origin: [0.; 2],
        pitch,
    };
    let result = sections(&shifted, nz, pitch, nz as f64 * pitch).and_then(|bins| {
        let mut solid = spans::Rows::new(dims);
        grid.scan(&bins, |_, _, runs| solid.push(runs))?;
        drop(bins);
        solid.screen(pitch, volume)
    });
    match result {
        Ok((status, count, first)) => {
            report.method = "6-connected exterior and spherical probe / Euclidean distance".into();
            report.status = status.into();
            report.trapped_mm3 = count as f64 * pitch.powi(3);
            report.at_source_mm =
                first.map(|ijk| std::array::from_fn(|a| origin[a] + (ijk[a] as f64 + 0.5) * pitch));
        }
        Err(e) => report.method = e,
    }
    (volume, report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bvh_undercut::append_box_tris;
    use std::collections::VecDeque;
    // Flood six-connected void from a padded outside corner. Distinct labels
    // prevent crossing a diagonal contact at an edge or vertex.
    pub(super) fn exterior(blocked: &[bool], dims: [usize; 3]) -> Vec<bool> {
        let mut seen = vec![false; blocked.len()];
        let mut q = VecDeque::new();
        if !blocked[0] {
            seen[0] = true;
            q.push_back(0usize);
        }
        let [nx, ny, _] = dims;
        let plane = nx * ny;
        while let Some(i) = q.pop_front() {
            let mut visit = |k: usize| {
                if !blocked[k] && !seen[k] {
                    seen[k] = true;
                    q.push_back(k);
                }
            };
            if i % nx != 0 {
                visit(i - 1)
            }
            if i % nx != nx - 1 {
                visit(i + 1)
            }
            if i % plane >= nx {
                visit(i - nx)
            }
            if i % plane < plane - nx {
                visit(i + nx)
            }
            if i >= plane {
                visit(i - plane)
            }
            if i + plane < blocked.len() {
                visit(i + plane)
            }
        }
        seen
    }

    // Squared Euclidean distance on the grid. Each 1D pass takes the lower
    // envelope of parabolas f(i) + (x-i)^2, with no repeated voxel dilation.
    pub(super) fn distance(mask: &[bool], dims: [usize; 3]) -> Vec<f64> {
        let mut d: Vec<f64> = mask.iter().map(|&b| if b { 0. } else { 1e10 }).collect();
        let mut step = 1;
        for len in dims {
            let mut loc = vec![0; len];
            let mut cut = vec![0.; len + 1];
            let mut row = vec![0.; len];
            cut[0] = f64::NEG_INFINITY;
            for base in (0..mask.len()).step_by(step * len) {
                for offset in base..base + step {
                    let mut k = 0;
                    loc[0] = 0;
                    row[0] = d[offset];
                    for i in 1..len {
                        row[i] = d[offset + i * step];
                        let x = i as f64;
                        loop {
                            let j = loc[k];
                            let y = j as f64;
                            let bound = (row[i] - row[j] + x * x - y * y) / (2. * (x - y));
                            if bound > cut[k] {
                                k += 1;
                                loc[k] = i;
                                cut[k] = bound;
                                break;
                            }
                            k -= 1;
                        }
                    }
                    cut[k + 1] = f64::INFINITY;
                    k = 0;
                    for i in 0..len {
                        while cut[k + 1] < (i as f64) {
                            k += 1;
                        }
                        let j = loc[k];
                        let dx = i as f64 - j as f64;
                        d[offset + step * i] = row[j] + dx * dx;
                    }
                }
            }
            step *= len;
        }
        d
    }

    fn cube(id: &str, s: [f64; 3]) -> Input {
        let mut mesh = vec![];
        append_box_tris(&mut mesh, [-4., 2., -7.], [s[0] - 4., s[1] + 2., s[2] - 7.]);
        Input {
            id: id.into(),
            material: GF.into(),
            mesh,
        }
    }
    #[test]
    fn packing_stacks_splits_and_checks_every_placement() {
        let mut v = vec![
            cube("b", [220., 210., 140.]),
            cube("a", [220., 210., 140.]),
            cube("c", [220., 210., 140.]),
            cube("d", [40.; 3]),
        ];
        v[3].material = NYLON.into();
        let mut t = plan(&v).unwrap();
        assert_eq!(t.len(), 3);
        assert!(t.iter().all(Tray::clear));
        let tray = t.iter_mut().find(|s| s.placements.len() == 2).unwrap();
        assert_eq!(tray.placements[0].part_id, "a");
        assert_eq!(tray.placements[1].translation_mm, [9., 3., 157.]);
        tray.placements[1].bounds_min_mm[2] -= 0.1;
        tray.placements[1].translation_mm[2] -= 0.1;
        assert!(tray.validate().is_err());
        assert!(plan(&[cube("x", [348.; 3])]).is_err());
        assert!(plan(&[cube("x", [2.; 3]), cube("x", [2.; 3])]).is_err());
    }
    #[test]
    fn powder_void_probe_distinguishes_open_small_and_sealed() {
        let mut box_part = cube("cavity", [16.; 3]);
        append_box_tris(&mut box_part.mesh, [0., 6., -3.], [8., 14., 5.]);
        for t in &mut box_part.mesh[12..] {
            t.swap(0, 1)
        }
        let t = plan(&[box_part]).unwrap();
        let e = &t[0].placements[0].powder_escape;
        assert_eq!(e.status, "sealed");
        assert!((e.trapped_mm3 - 512.).abs() < 64.);
        for (w, status) in [(1.8, "constricted"), (5., "clear")] {
            let mut mesh = vec![];
            for sign in [-1., 1.] {
                let a = sign * (w / 2. + 2.);
                append_box_tris(&mut mesh, [a - 2., -6., -7.], [a + 2., 6., 7.]);
            }
            let input = Input {
                id: "slots".into(),
                material: GF.into(),
                mesh,
            };
            assert_eq!(
                plan(&[input]).unwrap()[0].placements[0]
                    .powder_escape
                    .status,
                status
            );
        }
        let mut x = cube("broken", [4.; 3]);
        x.mesh.pop();
        assert_eq!(
            plan(&[x]).unwrap()[0].placements[0].powder_escape.status,
            "review"
        );
    }
    #[test]
    fn full_bed_keeps_probe_resolution_and_finds_real_cavities() {
        // Two separated blocks with a full-height, 6 mm open channel.
        let mut part = cube("full", [167., 340., 340.]);
        append_box_tris(&mut part.mesh, [169., 2., -7.], [336., 342., 333.]);
        let trays = plan(&[part.clone()]).unwrap();
        let e = &trays[0].placements[0].powder_escape;
        assert!(e.clear(), "{e:?}");
        assert!((e.pitch_mm - 0.5).abs() < 1e-9);
        let n = part.mesh.len();
        append_box_tris(&mut part.mesh, [10., 10., 10.], [20., 20., 20.]);
        for t in &mut part.mesh[n..] {
            t.swap(0, 1)
        }
        let trays = plan(&[part]).unwrap();
        let e = &trays[0].placements[0].powder_escape;
        assert_eq!(e.status, "sealed");
        assert!((e.trapped_mm3 - 1000.).abs() < 1e-6);
        assert!(e
            .at_source_mm
            .unwrap()
            .iter()
            .all(|&v| v >= 10. && v <= 20.));
    }
    #[test]
    fn distance_matches_brute_force() {
        let dims = [11, 7, 3];
        let m: Vec<_> = (0..231).map(|i| i % 29 == 12 || i == 100).collect();
        let d = distance(&m, dims);
        let coord = |i: usize| [(i % 11) as f64, ((i / 11) % 7) as f64, (i / 77) as f64];
        for (i, x) in d.iter().enumerate() {
            let mut best = f64::INFINITY;
            for j in 0..m.len() {
                if m[j] {
                    let a = coord(i);
                    let b = coord(j);
                    let mut s = 0.;
                    for k in 0..3 {
                        s += (a[k] - b[k]).powi(2)
                    }
                    best = best.min(s);
                }
            }
            assert_eq!(*x, best);
        }
    }
}
