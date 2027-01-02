//! Batch OCCT verification via the existing DRAW interpreter. The same
//! checker is used in the producer and on a freshly decoded receipt.
//! Every invocation gets an isolated copy. No filename becomes Tcl code.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub type Segment = ([f64; 2], [f64; 2]);

/// Numerical tolerance accumulated by the kernel when reading a STEP model.
/// This is distinct from a shop tolerance or an H7 fit specification.
pub const MAX_KERNEL_TOL_MM: f64 = 0.01;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inspection {
    pub step_sha256: String,
    pub solids: usize,
    pub shells: usize,
    pub faces: usize,
    pub wires: usize,
    pub edges: usize,
    pub vertices: usize,
    pub topology_valid: bool,
    pub exact_check: bool,
    pub self_intersection_free: bool,
    pub max_kernel_tolerance_mm: f64,
    pub volume_mm3: f64,
    pub surface_mm2: f64,
    pub minimum_mm: [f64; 3],
    pub maximum_mm: [f64; 3],
}

impl Inspection {
    pub fn valid(&self) -> bool {
        self.solids == 1
            && self.shells > 0
            && self.faces > 0
            && self.edges > 0
            && self.wires > 0
            && self.vertices > 0
            && self.topology_valid
            && self.exact_check
            && self.self_intersection_free
            && (0.0..=MAX_KERNEL_TOL_MM).contains(&self.max_kernel_tolerance_mm)
            && self.volume_mm3.is_finite()
            && self.volume_mm3 > 0.
            && self.surface_mm2.is_finite()
            && self.surface_mm2 > 0.
            && (0..3).all(|i| {
                self.maximum_mm[i].is_finite()
                    && self.minimum_mm[i].is_finite()
                    && self.maximum_mm[i] > self.minimum_mm[i]
            })
    }
}

pub struct Projection {
    pub inspection: Inspection,
    pub front: Vec<Segment>,
    pub top: Vec<Segment>,
    pub section: Vec<Segment>,
    pub plane_y_mm: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DrawingProof {
    pub backend: String,
    pub step_sha256: String,
    pub visible_front: usize,
    pub visible_top: usize,
    pub section: usize,
    pub linework_sha256: String,
}

impl Projection {
    pub fn proof(&self) -> DrawingProof {
        // Stable under edge permutation and reversal. Never compare two
        // drawings just by segment count or by their bounding boxes.
        let mut digest = Sha256::new();
        for segments in [&self.front, &self.top, &self.section] {
            let mut rows = segments
                .iter()
                .map(|(p, q)| {
                    let quant = |v: [f64; 2]| v.map(|x| (x * 1e6).round() as i64);
                    let (a, b) = (quant(*p), quant(*q));
                    if a < b {
                        [a, b]
                    } else {
                        [b, a]
                    }
                })
                .collect::<Vec<_>>();
            rows.sort_unstable();
            digest.update((rows.len() as u64).to_le_bytes());
            for row in rows {
                for point in row {
                    for n in point {
                        digest.update(n.to_le_bytes());
                    }
                }
            }
        }
        DrawingProof {
            backend: "occt_hlr_visible_section_mesh_hidden".into(),
            step_sha256: self.inspection.step_sha256.clone(),
            visible_front: self.front.len(),
            visible_top: self.top.len(),
            section: self.section.len(),
            linework_sha256: format!("{:x}", digest.finalize()),
        }
    }
}

struct Work(PathBuf);
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn error(e: impl std::fmt::Display) -> String {
    format!("OCCT DRAW · {e}")
}
pub fn available() -> bool {
    std::env::var_os("SOLID_OCCT_DRAW").is_some_and(|s| Path::new(&s).is_file())
}

fn run(input: &Path, job: &str) -> Result<(Work, String, String), String> {
    let helper = std::env::var_os("SOLID_OCCT_DRAW").ok_or("OCCT DRAW unavailable")?;
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let n = SERIAL.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("solid-brep-{}-{n}", std::process::id()));
    fs::create_dir(&dir).map_err(error)?;
    let folder = Work(dir);
    let target = folder.0.join("input.step");
    fs::copy(input, &target).map_err(error)?;
    let digest = format!("{:x}", Sha256::digest(fs::read(&target).map_err(error)?));
    let stderr = fs::File::create(folder.0.join("draw.log")).map_err(error)?;
    let mut worker = Command::new(helper)
        .current_dir(&folder.0)
        .env("SOLID_DRAW_JOB", job)
        .env("HOME", &folder.0)
        .env("TMPDIR", &folder.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr))
        .spawn()
        .map_err(error)?;
    let start = Instant::now();
    let status = loop {
        match worker.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < Duration::from_secs(90) => {
                std::thread::sleep(Duration::from_millis(15))
            }
            result => {
                let _ = worker.kill();
                let _ = worker.wait();
                return Err(error(
                    result
                        .err()
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| "timed out".into()),
                ));
            }
        }
    };
    if !status.success() {
        let message = fs::read_to_string(folder.0.join("draw.log")).unwrap_or_default();
        let detail = message
            .lines()
            .find(|l| l.starts_with("STEP inspection stopped"))
            .unwrap_or("failed");
        return Err(error(detail.chars().take(200).collect::<String>()));
    }
    let path = folder.0.join("draw.txt");
    if fs::metadata(&path).map_err(error)?.len() > 64 * 1024 * 1024 {
        return Err(error("Projection too large"));
    }
    let text = fs::read_to_string(path).map_err(error)?;
    if !text.ends_with("\ncomplete\n")
        || format!("{:x}", Sha256::digest(fs::read(input).map_err(error)?)) != digest
    {
        return Err(error("Incomplete result or STEP changed during inspection"));
    }
    Ok((folder, text, digest))
}

fn numbers<'a, T: std::str::FromStr, const N: usize>(
    row: Option<&'a str>,
    key: &str,
) -> Result<[T; N], String> {
    let mut words = row.unwrap_or("").split_whitespace();
    if words.next() != Some(key) {
        return Err(error(format!("Missing {key}")));
    }
    let values = words
        .map(|n| n.parse().map_err(|_| error(key)))
        .collect::<Result<Vec<T>, String>>()?;
    values
        .try_into()
        .map_err(|_| error(format!("Invalid {key}")))
}

fn parse<'a>(lines: &mut std::str::Lines<'a>, step_sha256: String) -> Result<Inspection, String> {
    let [solids, shells, faces, wires, edges, vertices] = numbers(lines.next(), "topology")?;
    let checks: [u8; 3] = numbers(lines.next(), "checks")?;
    if checks.iter().any(|&v| v > 1) {
        return Err(error("Unknown check"));
    }
    let physical: [f64; 3] = numbers(lines.next(), "physical")?;
    let bounds: [f64; 6] = numbers(lines.next(), "bounds")?;
    if !physical.iter().chain(&bounds).all(|n| n.is_finite()) {
        return Err(error("Non-finite properties"));
    }
    Ok(Inspection {
        step_sha256,
        solids,
        shells,
        faces,
        wires,
        edges,
        vertices,
        topology_valid: checks[0] == 1,
        exact_check: checks[1] == 1,
        self_intersection_free: checks[2] == 1,
        max_kernel_tolerance_mm: physical[0],
        volume_mm3: physical[1],
        surface_mm2: physical[2],
        minimum_mm: [bounds[0], bounds[1], bounds[2]],
        maximum_mm: [bounds[3], bounds[4], bounds[5]],
    })
}

pub fn inspect(input: &Path) -> Result<Inspection, String> {
    let (_work, text, hash) = run(input, "inspect")?;
    let mut lines = text.lines();
    let report = parse(&mut lines, hash)?;
    if lines.next() != Some("complete") || lines.next().is_some() {
        return Err(error("Unexpected inspection data"));
    }
    Ok(report)
}

pub fn project(input: &Path) -> Result<Projection, String> {
    let data = read_views(input)?;
    if !data.inspection.valid() {
        return Err(error("Invalid or ambiguous drawing source"));
    }
    Ok(data)
}

/// Compare observed extents to kernel bounds when an exact drawing is
/// unavailable. Returns only measurements, never linework or a drawing proof.
/// This cannot establish source validity or substitute for project().
pub fn diagnostic_spans(input: &Path, sha: &str) -> Result<[f64; 3], String> {
    let p = read_views(input)?;
    if p.inspection.step_sha256 != sha
        || p.inspection.solids != 1
        || !p.inspection.topology_valid
        || !p.inspection.self_intersection_free
    {
        return Err(error(
            "Need a single, unchanged topologically valid source for comparison",
        ));
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for (edges, axis) in [(&p.front, 2), (&p.top, 1)] {
        for &(a, b) in edges {
            for [x, v] in [a, b] {
                lo[0] = lo[0].min(x);
                hi[0] = hi[0].max(x);
                lo[axis] = lo[axis].min(v);
                hi[axis] = hi[axis].max(v);
            }
        }
    }
    let dims = std::array::from_fn(|i| hi[i] - lo[i]);
    if dims.iter().any(|v| !v.is_finite() || *v <= 0.) {
        return Err(error("Empty diagnostic projection"));
    }
    Ok(dims)
}

fn read_views(input: &Path) -> Result<Projection, String> {
    let (_work, text, hash) = run(input, "draw")?;
    let mut lines = text.lines();
    let inspection = parse(&mut lines, hash)?;
    let mut data = Projection {
        inspection,
        front: vec![],
        top: vec![],
        section: vec![],
        plane_y_mm: f64::NAN,
    };
    let mut done = false;
    for line in lines {
        if done {
            return Err(error("Trailing projection data"));
        }
        let tag = line.split_whitespace().next().unwrap_or("");
        let (list, axis) = match tag {
            "front" => (&mut data.front, 2),
            "top" => (&mut data.top, 1),
            "section" => (&mut data.section, 2),
            "plane" if data.plane_y_mm.is_nan() => {
                let [y]: [f64; 1] = numbers(Some(line), "plane")?;
                data.plane_y_mm = y;
                continue;
            }
            "complete" if line == "complete" => {
                done = true;
                continue;
            }
            _ => return Err(error("Invalid projection field")),
        };
        let p: [f64; 4] = numbers(Some(line), tag)?;
        for (i, value) in p.iter().enumerate() {
            let ax = if i % 2 == 0 { 0 } else { axis };
            if !value.is_finite()
                || *value < data.inspection.minimum_mm[ax] - 0.01
                || *value > data.inspection.maximum_mm[ax] + 0.01
            {
                return Err(error("Point outside drawing bounds"));
            }
        }
        list.push(([p[0], p[1]], [p[2], p[3]]));
    }
    let middle = (data.inspection.minimum_mm[1] + data.inspection.maximum_mm[1]) / 2.;
    if !done
        || data.front.is_empty()
        || data.top.is_empty()
        || data.section.is_empty()
        || !data.plane_y_mm.is_finite()
        || (data.plane_y_mm - middle).abs() > 1e-5
    {
        return Err(error("Incomplete projection or empty section"));
    }
    Ok(data)
}

/// Select with the kernel's located solids when a source uses a STEP
/// representation that the identity-preserving Part 21 reader cannot split.
/// A separate tessellation must still prove every association.
pub(crate) fn split(input: &Path, count: usize, destination: &Path) -> Result<(), String> {
    let (work, text, _) = run(input, "split")?;
    let [n]: [usize; 1] = numbers(text.lines().next(), "count")?;
    if n != count {
        return Err(error("Inconsistent number of solid occurrences"));
    }
    fs::create_dir(destination).map_err(error)?;
    for i in 1..=count {
        let name = format!("part-{i}.step");
        let path = work.0.join(&name);
        if path.is_file() {
            // The DRAW STEP writer adds the current time, which otherwise
            // makes the same located body acquire a different digest on
            // reimport at another chord tolerance. Only its own generated
            // header gets a fixed epoch. The original file is never edited.
            let mut bytes = fs::read(path).map_err(error)?;
            let prefix = b"FILE_NAME('Open CASCADE Shape Model','";
            if let Some(i) = bytes.windows(prefix.len()).position(|w| w == prefix) {
                let start = i + prefix.len();
                if i < 1000 && bytes.get(start + 19) == Some(&39) {
                    bytes[start..start + 19].copy_from_slice(b"1970-01-01T00:00:00");
                }
            }
            fs::write(destination.join(name), bytes).map_err(error)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_rejects_excess_tolerance_intersection_and_negative_volume() {
        let text = "topology 1 1 6 6 12 8\nchecks 1 1 1\nphysical 1e-7 24 52\nbounds 0 0 0 2 3 4";
        let proof = |s: &str| parse(&mut s.lines(), "box".into()).unwrap().valid();
        assert!(proof(text));
        for (a, b) in [
            ("1e-7", "0.0101"),
            ("24", "-24"),
            ("checks 1 1 1", "checks 1 1 0"),
            ("checks 1 1 1", "checks 1 0 1"),
            ("topology 1", "topology 2"),
        ] {
            assert!(!proof(&text.replace(a, b)), "{b}");
        }
        assert!(parse(&mut text.replace("24", "NaN").lines(), "box".into()).is_err());
    }
}
