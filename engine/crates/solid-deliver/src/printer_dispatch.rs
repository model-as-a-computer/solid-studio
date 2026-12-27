//! Offline print inspection and virtual queue. Every queued plate is matched
//! to a validated manifest, its exact G-code, profile and revision.

use serde::{Deserialize, Serialize};
use solid_domain::PrinterDispatchJobReport;
use solid_occt::dfm_mesh::{read_triangles_mm, summarize_tris};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

struct PrinterProfileSpec {
    id: &'static str,
    name: &'static str,
    build_volume_mm: [f64; 3],
    layer_height_mm: f64,
    is_sla: bool,
}

fn resolve_profile(profile: &str) -> PrinterProfileSpec {
    match profile.trim().to_ascii_lowercase().as_str() {
        "klipper_voron" | "voron" | "klipper" => PrinterProfileSpec {
            id: "klipper_voron",
            name: "Klipper Voron 2.4 300 (300×300×300 mm FDM)",
            build_volume_mm: [300.0, 300.0, 300.0],
            layer_height_mm: 0.20,
            is_sla: false,
        },
        "formlabs_form4" | "form4" => PrinterProfileSpec {
            id: "formlabs_form4",
            name: "Formlabs Form 4 MSLA (200×125×210 mm 405nm)",
            build_volume_mm: [200.0, 125.0, 210.0],
            layer_height_mm: 0.05,
            is_sla: true,
        },
        "uniontech_sla" | "uniontech" => PrinterProfileSpec {
            id: "uniontech_sla",
            name: "UnionTech Lite600 Industrial Laser SLA (600×600×400 mm 355nm)",
            build_volume_mm: [600.0, 600.0, 400.0],
            layer_height_mm: 0.05,
            is_sla: true,
        },
        _ => PrinterProfileSpec {
            id: "bambu_x1c",
            name: "Bambu Lab X1-Carbon (256×256×256 mm FDM)",
            build_volume_mm: [256.0, 256.0, 256.0],
            layer_height_mm: 0.20,
            is_sla: false,
        },
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedJobEntry {
    job_id: String,
    #[serde(default)]
    file_sha256: String,
    #[serde(default)]
    file_size_bytes: u64,
    timestamp_unix: u64,
    file_path: String,
    printer_profile: String,
    effective_mode: String,
    status: String,
    progress_pct: f64,
    layer_count: u32,
    estimated_duration_min: f64,
    estimated_material_g: f64,
}

/// P0-06: Strictly parse EVERY `G0`/`G1` move (supporting `G90`/`G91`, `M82`/`M83`, `G92`),
/// returning `(abs_min_mm, abs_max_mm, span_dims_mm, layers, dur_min, grams, valid_extrusion_moves)`.
/// Rejects comments-only / zero-extrusion G-code cleanly!
#[derive(Debug)]
pub(crate) struct GcodeAudit {
    pub lo: [f64; 3],
    pub hi: [f64; 3],
    pub model_lo: [f64; 3],
    pub model_hi: [f64; 3],
    pub layers: u32,
    pub minutes: f64,
    pub grams: f64,
    pub moves: usize,
}

impl GcodeAudit {
    fn dims(&self) -> [f64; 3] {
        [
            round2(self.model_hi[0] - self.model_lo[0]),
            round2(self.model_hi[1] - self.model_lo[1]),
            round2(self.model_hi[2]),
        ]
    }
    pub fn fits(&self, volume: [f64; 3]) -> bool {
        self.moves > 0 && (0..3).all(|i| self.lo[i] >= -0.01 && self.hi[i] <= volume[i] + 0.01)
    }
}

fn parse_minutes(text: &str) -> Option<f64> {
    let mut minutes = 0.;
    for item in text.split(';').next()?.split_whitespace() {
        let unit = item.chars().last()?;
        let v = item.strip_suffix(unit)?.parse::<f64>().ok()?;
        minutes += v * match unit {
            'd' => 1440.,
            'h' => 60.,
            'm' => 1.,
            's' => 1. / 60.,
            _ => return None,
        };
    }
    if minutes > 0. && minutes.is_finite() {
        Some(minutes)
    } else {
        None
    }
}

pub(crate) fn inspect_gcode_file(path: &Path) -> Result<GcodeAudit, String> {
    use std::io::BufRead;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut input = std::io::BufReader::new(file);
    let mut model_lo = [f64::INFINITY; 3];
    let mut model_hi = [f64::NEG_INFINITY; 3];
    let mut part_extrusion = true;
    let mut width = 0.0;
    let mut minutes = None;
    let mut weight = None;
    let mut printed_z = std::collections::BTreeSet::new();
    let mut min_v = [f64::INFINITY; 3];
    let mut max_v = [f64::NEG_INFINITY; 3];
    let mut cur = [0.0_f64; 3];
    let mut cur_e = 0.0_f64;
    let mut off = [0.0_f64; 3];
    let mut reported_layers = None;
    let mut total_e_mm = 0.0_f64;
    let mut move_count = 0usize;
    let mut extrusion_moves = 0usize;
    let mut rel_xyz = false;
    let mut rel_e = false;

    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let s = line.trim();
        if let Some(feature) = s.strip_prefix("; FEATURE: ") {
            part_extrusion = ![
                "Custom",
                "Skirt",
                "Brim",
                "Support",
                "Prime tower",
                "Wipe tower",
            ]
            .iter()
            .any(|p| feature.starts_with(p));
        } else if let Some(w) = s.strip_prefix("; LINE_WIDTH: ") {
            width = w.parse::<f64>().map_err(|_| "Invalid line width")?;
            if !width.is_finite() || !(0.0..=10.).contains(&width) {
                return Err("Invalid line width".into());
            }
        } else if let Some(t) = s.strip_prefix("; model printing time: ") {
            minutes = parse_minutes(t);
        } else if let Some(w) = s.strip_prefix("; total filament weight [g] : ") {
            weight = w.parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.);
        } else if let Some(n) = s.strip_prefix("; total layer number: ") {
            reported_layers = Some(n.parse::<u32>().map_err(|_| "Invalid layer count")?);
        }
        let code = s.split(';').next().unwrap_or("").trim();
        if code.is_empty() {
            continue;
        }
        let mut toks = code.split_whitespace();
        let Some(cmd) = toks.next() else {
            continue;
        };
        match cmd {
            "G90" => {
                rel_xyz = false;
                continue;
            }
            "G91" => {
                rel_xyz = true;
                continue;
            }
            "M83" => {
                rel_e = true;
                continue;
            }
            "M82" => {
                rel_e = false;
                continue;
            }
            "G92" => {
                for tok in toks {
                    if let Some(v) = tok.strip_prefix('X').and_then(|n| n.parse::<f64>().ok()) {
                        off[0] = cur[0] - v;
                    } else if let Some(v) =
                        tok.strip_prefix('Y').and_then(|n| n.parse::<f64>().ok())
                    {
                        off[1] = cur[1] - v;
                    } else if let Some(v) =
                        tok.strip_prefix('Z').and_then(|n| n.parse::<f64>().ok())
                    {
                        off[2] = cur[2] - v;
                    } else if let Some(v) =
                        tok.strip_prefix('E').and_then(|n| n.parse::<f64>().ok())
                    {
                        cur_e = v;
                    }
                }
                continue;
            }
            "G0" | "G1" => {
                let prev = cur;
                let mut had_xyz = false;
                let mut de = 0.0_f64;
                for tok in toks {
                    if let Some(v) = tok.strip_prefix('X').and_then(|n| n.parse::<f64>().ok()) {
                        cur[0] = if rel_xyz { cur[0] + v } else { v + off[0] };
                        min_v[0] = min_v[0].min(cur[0]);
                        max_v[0] = max_v[0].max(cur[0]);
                        had_xyz = true;
                    } else if let Some(v) =
                        tok.strip_prefix('Y').and_then(|n| n.parse::<f64>().ok())
                    {
                        cur[1] = if rel_xyz { cur[1] + v } else { v + off[1] };
                        min_v[1] = min_v[1].min(cur[1]);
                        max_v[1] = max_v[1].max(cur[1]);
                        had_xyz = true;
                    } else if let Some(v) =
                        tok.strip_prefix('Z').and_then(|n| n.parse::<f64>().ok())
                    {
                        cur[2] = if rel_xyz { cur[2] + v } else { v + off[2] };
                        min_v[2] = min_v[2].min(cur[2]);
                        max_v[2] = max_v[2].max(cur[2]);
                        had_xyz = true;
                    } else if let Some(v) =
                        tok.strip_prefix('E').and_then(|n| n.parse::<f64>().ok())
                    {
                        if rel_e {
                            de = v;
                        } else {
                            de = v - cur_e;
                            cur_e = v;
                        }
                    }
                }
                if cur.iter().any(|v| !v.is_finite()) || !de.is_finite() {
                    return Err("Non-finite motion command".into());
                }
                if had_xyz {
                    move_count += 1;
                    if de > 0.0 {
                        total_e_mm += de;
                        extrusion_moves += 1;
                        printed_z.insert((cur[2] * 10000.).round() as i64);
                        if part_extrusion {
                            for i in 0..3 {
                                let half = if i < 2 { width / 2. } else { 0. };
                                let start = if move_count == 1 { cur[i] } else { prev[i] };
                                model_lo[i] = model_lo[i].min(cur[i].min(start) - half);
                                model_hi[i] = model_hi[i].max(cur[i].max(start) + half);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if extrusion_moves == 0 || model_lo.iter().any(|v| !v.is_finite()) {
        return Err("No printable model extrusions".into());
    }
    let layers = printed_z.len() as u32;
    if reported_layers.is_some_and(|n| n != layers) {
        return Err(format!("G-code layer count mismatch ({layers} printed)"));
    }
    let grams = round2(weight.unwrap_or(total_e_mm / 1000. * 2.98));
    Ok(GcodeAudit {
        lo: min_v,
        hi: max_v,
        model_lo,
        model_hi,
        layers,
        minutes: round2(minutes.unwrap_or(0.)),
        grams,
        moves: extrusion_moves,
    })
}

/// A standalone preview may inspect an unissued artifact. It can never
/// append to the queue, even when requested by an older caller.
pub fn printer_dispatch_job(
    file_path: &Path,
    printer_profile: &str,
    mode: &str,
    endpoint_url: Option<&str>,
    jobs_db_override: Option<&Path>,
) -> Result<PrinterDispatchJobReport, String> {
    if !mode.trim().eq_ignore_ascii_case("dry_run") {
        return Err("Missing package manifest".into());
    }
    dispatch_checked(
        file_path,
        printer_profile,
        mode,
        endpoint_url,
        jobs_db_override,
        None,
    )
}

#[derive(Debug, Clone, Copy)]
pub struct Receipt<'a> {
    pub manifest: &'a Path,
    pub sha256: &'a str,
    pub revision: &'a str,
}

/// The only public entry point for persistent jobs, shared by CLI and MCP.
pub fn dispatch_released(
    file_path: &Path,
    printer_profile: &str,
    mode: &str,
    endpoint_url: Option<&str>,
    jobs_db_override: Option<&Path>,
    receipt: Receipt<'_>,
) -> Result<PrinterDispatchJobReport, String> {
    let approved = crate::release::verify_job(
        receipt.manifest,
        receipt.sha256,
        receipt.revision,
        file_path,
        printer_profile,
    )?;
    dispatch_checked(
        file_path,
        printer_profile,
        mode,
        endpoint_url,
        jobs_db_override,
        Some(&approved),
    )
}

/// Bind an issued job to the exact G-code in the reviewed plate across both
/// inventory verification and queue persistence.
fn dispatch_checked(
    file_path: &Path,
    printer_profile: &str,
    mode: &str,
    endpoint_url: Option<&str>,
    jobs_db_override: Option<&Path>,
    approved_sha256: Option<&str>,
) -> Result<PrinterDispatchJobReport, String> {
    if !mode.trim().eq_ignore_ascii_case("dry_run") && approved_sha256.is_none() {
        return Err("Missing verified G-code".into());
    }
    if !file_path.is_file() {
        return Err(format!(
            "Print file does not exist: {}",
            file_path.display()
        ));
    }
    let (file_size_bytes, file_sha256) =
        solid_ingest::sha256_file(file_path).map_err(|e| e.to_string())?;
    if approved_sha256.is_some_and(|digest| digest != file_sha256) {
        return Err("Print file changed after plate approval".into());
    }
    if file_size_bytes == 0 {
        return Err(format!("Print file is empty: {}", file_path.display()));
    }

    if !matches!(
        printer_profile.trim().to_ascii_lowercase().as_str(),
        "bambu_x1c"
            | "bambu"
            | "x1c"
            | "klipper_voron"
            | "voron"
            | "klipper"
            | "formlabs_form4"
            | "form4"
            | "uniontech_sla"
            | "uniontech"
    ) {
        return Err(format!("Unknown printer profile: {printer_profile}"));
    }
    let spec = resolve_profile(printer_profile);
    let ext = file_path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    if (spec.is_sla && ext != "stl") || (!spec.is_sla && ext != "gcode") {
        return Err(format!("Printer {} cannot accept .{} jobs", spec.id, ext));
    }
    let (
        part_dims_mm,
        layer_count,
        estimated_duration_min,
        estimated_material_g,
        fits_build_volume,
    ) = if ext == "gcode" {
        let audit = inspect_gcode_file(file_path)?;
        (
            audit.dims(),
            audit.layers,
            audit.minutes,
            audit.grams,
            audit.fits(spec.build_volume_mm),
        )
    } else {
        let tris = read_triangles_mm(file_path)?;
        let sum = summarize_tris(&tris);
        let dims = [
            round2(sum.dims_mm[0]),
            round2(sum.dims_mm[1]),
            round2(sum.dims_mm[2]),
        ];
        let layers = ((dims[2] / spec.layer_height_mm).ceil() as u32).max(1);
        let vol_cm3 = sum.volume_cm3.max(1.5);
        let grams = round2(vol_cm3 * if spec.is_sla { 1.18 } else { 0.48 * 1.25 });
        let dur_min = round2(if spec.is_sla {
            layers as f64 * 0.14 + 12.0
        } else {
            grams * 1.55 + 8.0
        });
        let fits = dims[0] <= spec.build_volume_mm[0]
            && dims[1] <= spec.build_volume_mm[1]
            && dims[2] <= spec.build_volume_mm[2];
        (dims, layers, dur_min, grams, fits)
    };

    let req_mode = match mode.trim().to_ascii_lowercase().as_str() {
        "dry_run" => "dry_run",
        "lan_endpoint" => "lan_endpoint",
        "virtual_queue" => "virtual_queue",
        _ => return Err(format!("Unknown queue mode: {mode}")),
    };

    // Legacy lan_endpoint requests are virtual. Do not resolve names or
    // contact any host. No printer protocol acknowledgement is available.
    let _ = endpoint_url;
    let endpoint_reachable = false;
    let effective_mode = if req_mode == "dry_run" {
        "dry_run"
    } else {
        "virtual_queue"
    };

    let status = if !fits_build_volume {
        "rejected_build_volume"
    } else if effective_mode == "dry_run" {
        "dry_run_validated"
    } else {
        "queued"
    };

    let jobs_db_path = jobs_db_override
        .map(PathBuf::from)
        .unwrap_or_else(|| solid_domain::resolve_solidworks_home().join("out/print_bay/jobs.json"));
    if let Some(parent) = jobs_db_path.parent().filter(|_| status == "queued") {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    // Each desktop uses its own engine. Serialize append + rename across
    // processes with a separate inode that survives replacing jobs.json.
    let _guard = if status == "queued" {
        let mut lock = jobs_db_path.as_os_str().to_owned();
        lock.push(".lock");
        let target = std::path::Path::new(&lock);
        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        solid_domain::storage::checked_child(
            parent,
            Path::new(target.file_name().ok_or("Missing queue name")?),
        )?;
        let guard = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock)
            .map_err(|e| e.to_string())?;
        guard.lock().map_err(|e| e.to_string())?;
        Some(guard)
    } else {
        None
    };
    let mut queue: Vec<PersistedJobEntry> = if jobs_db_path.is_file() {
        let data = std::fs::read(&jobs_db_path).map_err(|e| e.to_string())?;
        serde_json::from_slice(&data).map_err(|e| format!("Queue history is invalid: {e}"))?
    } else {
        Vec::new()
    };

    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    let ts = elapsed.as_secs();
    let job_id = format!(
        "job_{}_{}_{}",
        elapsed.as_nanos(),
        std::process::id(),
        queue.len() + 1
    );

    if status == "queued" {
        if solid_ingest::sha256_file(file_path).map_err(|e| e.to_string())?
            != (file_size_bytes, file_sha256.clone())
        {
            return Err("Print job changed during verification".into());
        }
        queue.push(PersistedJobEntry {
            job_id: job_id.clone(),
            file_sha256: file_sha256.clone(),
            file_size_bytes,
            timestamp_unix: ts,
            file_path: file_path.display().to_string(),
            printer_profile: spec.id.to_string(),
            effective_mode: effective_mode.to_string(),
            status: status.to_string(),
            progress_pct: 0.0,
            layer_count,
            estimated_duration_min,
            estimated_material_g,
        });
        let bytes = serde_json::to_vec_pretty(&queue).map_err(|e| e.to_string())?;
        solid_domain::storage::atomic_write(&jobs_db_path, &bytes).map_err(|e| e.to_string())?;
    }

    Ok(PrinterDispatchJobReport {
        job_id,
        file_sha256,
        file_path: file_path.display().to_string(),
        file_size_bytes,
        printer_profile: spec.id.to_string(),
        printer_name: spec.name.to_string(),
        requested_mode: req_mode.to_string(),
        effective_mode: effective_mode.to_string(),
        endpoint_reachable,
        build_volume_mm: spec.build_volume_mm,
        part_dims_mm,
        fits_build_volume,
        layer_count,
        estimated_duration_min,
        estimated_material_g,
        status: status.to_string(),
        progress_pct: 0.0,
        jobs_db_path: jobs_db_path.display().to_string(),
        queue_depth: queue.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn append_fixture(
        path: &Path,
        profile: &str,
        mode: &str,
        endpoint: Option<&str>,
        db: Option<&Path>,
    ) -> Result<PrinterDispatchJobReport, String> {
        let digest = solid_ingest::sha256_file(path).unwrap().1;
        dispatch_checked(path, profile, mode, endpoint, db, Some(&digest))
    }

    #[test]
    fn unissued_file_is_limited_to_preview() {
        let tmp = std::env::temp_dir().join(format!("unissued_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let gc = tmp.join("part.gcode");
        std::fs::write(
            &gc,
            "M83\n;LAYER:0\nG1 X10 Y10 Z0.2 E1.2\nG1 X70 Y40 Z0.2 E4.5\n",
        )
        .unwrap();
        let db = tmp.join("queue/jobs.json");
        for mode in ["virtual_queue", "lan_endpoint"] {
            assert!(printer_dispatch_job(&gc, "bambu_x1c", mode, None, Some(&db)).is_err());
            assert!(dispatch_checked(&gc, "bambu_x1c", mode, None, Some(&db), None).is_err());
        }
        let preview = printer_dispatch_job(&gc, "bambu_x1c", "dry_run", None, Some(&db)).unwrap();
        assert_eq!(preview.status, "dry_run_validated");
        assert!(!db.parent().unwrap().exists());
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn independent_virtual_writers_preserve_each_others_receipts() {
        let tmp = std::env::temp_dir().join(format!("print_queue_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let gc = tmp.join("bracket.gcode");
        std::fs::write(
            &gc,
            "M83\n;LAYER:0\nG1 X10 Y10 Z0.2 E1.2\nG1 X70 Y40 Z0.2 E4.5\n",
        )
        .unwrap();
        let db = tmp.join("jobs.json");
        let count = 8;
        let gate = std::sync::Arc::new(std::sync::Barrier::new(count));
        let workers = (0..count)
            .map(|_| {
                let (gc, db, gate) = (gc.clone(), db.clone(), gate.clone());
                std::thread::spawn(move || {
                    gate.wait();
                    append_fixture(&gc, "bambu_x1c", "virtual_queue", None, Some(&db)).unwrap()
                })
            })
            .collect::<Vec<_>>();
        let results = workers
            .into_iter()
            .map(|w| w.join().unwrap())
            .collect::<Vec<_>>();
        let saved = std::fs::read(&db).unwrap();
        let history: Vec<PersistedJobEntry> = serde_json::from_slice(&saved).unwrap();
        assert_eq!(history.len(), count);
        let mut ids = std::collections::HashSet::new();
        for result in results {
            let item = &history[result.queue_depth - 1];
            assert!(ids.insert(item.job_id.clone()));
            assert_eq!(item.job_id, result.job_id);
            assert_eq!(item.file_sha256, result.file_sha256);
            assert_eq!(item.file_size_bytes, result.file_size_bytes);
            assert_eq!(item.file_sha256, solid_ingest::sha256_file(&gc).unwrap().1);
        }
        let _ = append_fixture(&gc, "bambu_x1c", "dry_run", None, Some(&db)).unwrap();
        assert_eq!(std::fs::read(&db).unwrap(), saved);
        std::fs::write(&db, b"[").unwrap();
        assert!(append_fixture(&gc, "bambu_x1c", "virtual_queue", None, Some(&db)).is_err());
        assert_eq!(std::fs::read(&db).unwrap(), b"[");
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn printer_dispatch_validates_gcode_and_persists_virtual_queue() {
        let tmp = std::env::temp_dir().join(format!("solid_dispatch_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let gc = tmp.join("bracket.gcode");
        std::fs::write(
            &gc,
            "M83\n;LAYER:0\nG1 X10 Y10 Z0.2 E1.2\nG1 X70 Y40 Z0.2 E4.5\n;LAYER:1\nG1 X70 Y40 Z12.4 E28.0\n",
        )
        .unwrap();
        let db = tmp.join("jobs.json");

        assert!(dispatch_checked(
            &gc,
            "bambu_x1c",
            "virtual_queue",
            None,
            Some(&db),
            Some("wrong")
        )
        .is_err());
        assert!(!db.exists());
        let rep = append_fixture(&gc, "bambu_x1c", "virtual_queue", None, Some(&db))
            .expect("dispatch must succeed");
        assert!(rep.fits_build_volume);
        assert_eq!(rep.effective_mode, "virtual_queue");
        assert_eq!(rep.status, "queued");
        assert_eq!(rep.queue_depth, 1);
        assert!(db.is_file());

        // A legacy LAN request stays offline and virtual
        let rep2 = append_fixture(
            &gc,
            "klipper_voron",
            "lan_endpoint",
            Some("http://127.0.0.1:1"),
            Some(&db),
        )
        .expect("lan fallback must succeed");
        assert!(!rep2.endpoint_reachable);
        assert_eq!(rep2.effective_mode, "virtual_queue");
        assert_eq!(rep2.queue_depth, 2);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
