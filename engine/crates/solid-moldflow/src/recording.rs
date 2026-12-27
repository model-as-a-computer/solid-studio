//! Read-only playback of the local SM3D/SMFD study format. A projected
//! arrival fraction is neither a volume sample nor a production clearance.
use super::reference;
#[path = "recording/comparison.rs"]
pub mod comparison;
use sha2::{Digest, Sha256};
use solid_domain::{Native3dCandidateReport, Native3dReconciliationReport};
use solid_geometry::registration;
use std::{fs, path::Path};

pub const FILE_NAME: &str = "reconciliation_3d.json";

pub struct Plot {
    pub values: Vec<[f32; 3]>,
    pub extent: [[f32; 2]; 3],
    pub unfilled: usize,
}

pub struct Study {
    pub report: Native3dReconciliationReport,
    pub xyz_mm: Vec<[f32; 3]>,
    pub topology: registration::Topology,
    pub minimum_mm: [f32; 3],
    pub maximum_mm: [f32; 3],
    pub fields: Vec<Plot>,
    // These references were quoted by the original author. There is no
    // claim that either measurement was made on the current machine.
    pub factory_g0_tonnes: Option<f64>,
    pub estimate_g1_tonnes: Option<f64>,
}

fn payload(path: &str, expected: &str) -> Result<Vec<u8>, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if format!("{:x}", Sha256::digest(&bytes)) != expected {
        return Err("File changed during study validation".to_owned());
    }
    Ok(bytes)
}

fn triple(bytes: &[u8]) -> [f32; 3] {
    std::array::from_fn(|i| f32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()))
}

impl Plot {
    fn from_record(c: &Native3dCandidateReport, vertices: usize) -> Result<Self, String> {
        let bytes = payload(&c.mfield_path, &c.mfield_sha256)?;
        if bytes.len() != 32 + vertices * 12 {
            return Err("Different field and mesh sizes".into());
        }
        let mut extent = [[f32::MAX, f32::MIN]; 3];
        let mut unfilled = 0;
        let mut values = Vec::with_capacity(vertices);
        for bytes in bytes[32..].chunks_exact(12) {
            let mut row = triple(bytes);
            if row[0] < 0. {
                unfilled += 1;
            } else {
                row[0] *= c.fill_time_s as f32;
                for (i, v) in row.iter().enumerate() {
                    if !v.is_finite() {
                        return Err("Invalid field value".into());
                    }
                    extent[i][0] = extent[i][0].min(*v);
                    extent[i][1] = extent[i][1].max(*v);
                }
            }
            values.push(row);
        }
        if values.len() == unfilled {
            return Err("No sampled front reached this mesh".into());
        }
        Ok(Self {
            values,
            extent,
            unfilled,
        })
    }
}

impl Study {
    /// Opening an archive is strictly a read. Never create a fallback report
    /// when the user selected a missing, stale, or unsupported study.
    pub fn load(file: &Path) -> Result<Self, String> {
        if file.file_name().is_none_or(|f| f != FILE_NAME)
            || !file
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= 4_194_304)
        {
            return Err("Select an existing reconciliation_3d.json".into());
        }
        let raw = fs::read(file).map_err(|e| e.to_string())?;
        let values: serde_json::Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
        let mut report = reference::load(
            file.parent().unwrap_or(Path::new(".")),
            &reference::selection(None)?,
            false,
        )?;
        if raw != fs::read(file).map_err(|e| e.to_string())? {
            return Err("Study changed during import".into());
        }
        report
            .candidates
            .sort_by(|a, b| a.candidate_id.cmp(&b.candidate_id));
        let raw_mesh = payload(&report.meshbin_path, &report.meshbin_sha256)?;
        let vertices = report.meshbin_triangles * 3;
        if vertices == 0 || raw_mesh.len() != 12 + 24 * vertices {
            return Err("Missing study geometry".into());
        }
        let mut minimum_mm = [f32::MAX; 3];
        let mut maximum_mm = [f32::MIN; 3];
        let mut xyz_mm = Vec::with_capacity(vertices);
        for vertex in raw_mesh[12..].chunks_exact(24) {
            let p = triple(vertex).map(|m| m * 1000.);
            for (i, v) in p.iter().enumerate() {
                if !v.is_finite() {
                    return Err("Non-finite model coordinate".into());
                }
                minimum_mm[i] = minimum_mm[i].min(*v);
                maximum_mm[i] = maximum_mm[i].max(*v);
            }
            xyz_mm.push(p);
        }
        if (0..3).any(|i| minimum_mm[i] >= maximum_mm[i]) {
            return Err("Invalid reference bounds".into());
        }
        let topology = registration::inspect(
            &xyz_mm
                .chunks_exact(3)
                .map(|p| [p[0], p[1], p[2]])
                .collect::<Vec<_>>(),
        )?;
        let fields = report
            .candidates
            .iter()
            .map(|c| Plot::from_record(c, vertices))
            .collect::<Result<_, _>>()?;
        let quoted = |key: &str| values[key]["peak_clamping_ton"].as_f64().filter(|v| *v > 0.);
        let factory_g0_tonnes = if values["factory_pptx_baseline"]["candidate"] == "G0" {
            quoted("factory_pptx_baseline")
        } else {
            None
        };
        Ok(Self {
            report,
            xyz_mm,
            topology,
            minimum_mm,
            maximum_mm,
            fields,
            factory_g0_tonnes,
            estimate_g1_tonnes: quoted("layer1_fast_flow_g1"),
        })
    }
    pub fn time(&self, i: usize, frame: usize) -> (f64, Option<f64>) {
        let c = &self.report.candidates[i];
        if c.timeline.is_empty() {
            return (c.fill_time_s * frame.min(100) as f64 / 100., None);
        }
        if frame == 0 {
            return (0., None);
        }
        let sample = &c.timeline[frame.min(c.timeline.len()) - 1];
        (sample.time_s, Some(sample.fill_pct))
    }
    pub fn steps(&self, i: usize) -> usize {
        let n = self.report.candidates[i].timeline.len();
        if n == 0 {
            100
        } else {
            n
        }
    }
}
