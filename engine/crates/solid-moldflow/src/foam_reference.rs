//! M02 archives use SM3D v1 (metres) and one SMFD sample per
//! triangle vertex. A projection file alone contains no volume history.
use super::*;
use solid_ingest::sha256_file;
use std::collections::BTreeSet;
pub(super) const GRADE: &str = "CHI-MEI WONDERLOY PC-345K (PC+ABS)";
type Report = Native3dReconciliationReport;

pub(super) fn assets() -> PathBuf {
    std::env::var_os("SOLID_FOAM_ASSETS")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            solid_domain::resolve_solidworks_home().join("engine/native/openfoam_crosswlf_tait")
        })
}

pub(super) fn selection(names: Option<&[String]>) -> Result<BTreeSet<String>, String> {
    let all = default_m02_gate_candidates()
        .into_iter()
        .map(|c| c.id)
        .collect::<BTreeSet<_>>();
    let Some(names) = names else { return Ok(all) };
    let requested = names
        .iter()
        .map(|s| s.trim().to_ascii_uppercase())
        .collect::<BTreeSet<_>>();
    if requested.is_empty() || requested.len() != names.len() || !requested.is_subset(&all) {
        return Err("Select distinct candidates from G0 through G3".into());
    }
    Ok(requested)
}

use crate::case_directory as fresh;

fn file(root: &Path, name: &str) -> Result<PathBuf, String> {
    let base = Path::new(name)
        .file_name()
        .ok_or("Reference is missing its local file name")?;
    let path = root.join(base);
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(format!("Missing local data file {}", path.display()));
    }
    Ok(path)
}
fn checked(root: &Path, name: &str, hash: &str) -> Result<PathBuf, String> {
    let path = file(root, name)?;
    if sha256_file(&path).map_err(|e| e.to_string())?.1 != hash {
        return Err(format!("Data digest mismatch for {}", path.display()));
    }
    Ok(path)
}

fn verify_history(c: &Native3dCandidateReport) -> Result<(), String> {
    if c.mu_crosswlf_mean_pa_s <= 0.
        || c.rho_tait_mean_kg_m3 <= 0.
        || c.mesh_cells == 0
        || c.solve_wall_s <= 0.
        || c.timesteps < c.written_frames
        || c.written_frames < 2
        || c.timeline.len() != c.written_frames
        || !c.raw_openfoam_peak_p_mpa.is_some_and(|p| p >= 0.)
        || !c
            .plugin_log_sample
            .iter()
            .any(|s| s.contains("[solidCrossWLFTait]"))
    {
        return Err(format!(
            "Missing volume or material history for {}",
            c.candidate_id
        ));
    }
    let mut time = 0.;
    for pt in &c.timeline {
        if pt.time_s <= time || !(0.0..=100.).contains(&pt.fill_pct) {
            return Err(format!("Invalid volume history in {}", c.candidate_id));
        }
        time = pt.time_s;
    }
    if (time - c.fill_time_s).abs() > 0.01 * c.fill_time_s
        || c.timeline.last().map(|p| p.fill_pct) != c.final_3d_fill_pct
    {
        return Err(format!(
            "Final step and fill summary disagree for {}",
            c.candidate_id
        ));
    }
    Ok(())
}

pub(super) fn load(root: &Path, requested: &BTreeSet<String>, fresh_run: bool) -> Result<Report, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let path = file(&root, "reconciliation_3d.json")?;
    let mut rep: Report = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if rep.part_id != "M02_bottom_shell"
        || rep.resin != GRADE
        || !matches!(rep.schema_version.as_str(), "1.3" | "1.4")
    {
        return Err("The report does not match this reference mesh and resin".into());
    }
    let sampled = rep.schema_version == "1.4" && rep.source_kind == "native_sampled_fields";
    let estimate = rep.solver_used == "portable_surface_estimate"
        && matches!(
            rep.source_kind.as_str(),
            "reference_surface_estimate" | "synthetic_example"
        );
    if (!estimate
        && (rep.solver_used != "compressibleInterFoam + libsolidCrossWLFTait.dylib"
            || rep.wmake_plugin_sha256.len() != 64
            || !rep.wmake_plugin_sha256.bytes().all(|c| c.is_ascii_hexdigit())))
        || (fresh_run && !sampled)
    {
        return Err("No matching solver or material plugin record. Recompute the study.".into());
    }
    let mesh = checked(&root, &rep.meshbin_path, &rep.meshbin_sha256)?;
    let header = validate_meshbin(&mesh)?;
    if header.num_triangles as usize != rep.meshbin_triangles {
        return Err("Wrong triangle count for the recorded shell".into());
    }
    if !estimate {
        if let Some(source) = crate::default_moldflow_asset_paths().1 {
            // Regenerated normals may differ between readers. Require the
            // full ordered position stream at SM3D's f32 precision.
            let original = load_m02_shell_mesh(Some(&source))?;
            let raw = std::fs::read(&mesh).map_err(|e| e.to_string())?;
            let equal = original
                .triangles
                .iter()
                .flatten()
                .zip(raw[12..].chunks_exact(24))
                .all(|(&i, p)| {
                    original.vertices_mm[i as usize]
                        .iter()
                        .enumerate()
                        .all(|(j, x)| ((x / 1000.) as f32).to_le_bytes() == p[j * 4..j * 4 + 4])
                });
            if !equal || original.triangles.len() != rep.meshbin_triangles {
                return Err("Reference geometry disagrees with the field vertices".into());
            }
        }
    }
    rep.meshbin_path = mesh.display().to_string();
    let mut seen = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for c in &mut rep.candidates {
        let id = &c.candidate_id;
        let gate_count = match id.as_str() {
            "G0" => 3,
            "G1" => 4,
            "G2" => 2,
            "G3" => 5,
            _ => return Err("Unknown candidate in archive".into()),
        };
        if !seen.insert(id.clone())
            || c.gates_mm.len() != gate_count
            || c.num_gates != gate_count
            || c.gates_mm
                .iter()
                .flatten()
                .any(|n| !n.is_finite() || n.abs() > 10_000.)
        {
            return Err(format!("Invalid candidate or gate count for {id}"));
        }
        let f = checked(&root, &c.mfield_path, &c.mfield_sha256)?;
        if !paths.insert(f.clone()) {
            return Err("Two candidates claim one field".into());
        }
        let m = validate_mfield(&f)?;
        if m.version != if sampled { 2 } else { 1 }
            || m.size_bytes != c.mfield_size_bytes
            || m.num_gates as usize != c.num_gates
            || m.num_vertices as usize != rep.meshbin_triangles * 3
            || m.total_fill_time_s != c.fill_time_s as f32
            || m.peak_clamping_ton != c.peak_clamping_ton.unwrap_or_default() as f32
            || m.peak_temp_c != c.peak_temp_c as f32
            || m.cycle_time_s != c.cycle_time_s.unwrap_or_default() as f32
        {
            return Err(format!("The field header disagrees with {id}"));
        }
        if sampled && (c.peak_clamping_ton.is_some() || c.cycle_time_s.is_some()) {
            return Err("The flow simulation does not measure cycle time or machine clamp".into());
        }
        c.mfield_path = f.display().to_string();
        // The old packaged reference embedded unrelated fixed quotes.
        c.robot_tco_cny = None;
        c.m02_piece_cost_cny = None;
        c.mold_upfront_delta_cny = None;
        c.front_weld_eliminated = None;
        c.alu_7075_shots = None;
        if estimate {
            if c.final_3d_fill_pct.is_some()
                || c.raw_openfoam_peak_p_mpa.is_some()
                || c.written_frames != 0
                || c.timesteps != 0
                || c.mesh_cells != 0
                || !c.timeline.is_empty()
            {
                return Err("A preview cannot establish volume history".into());
            }
        } else {
            verify_history(c)?
        }
    }
    if !requested.is_subset(&seen) {
        return Err("Missing requested candidate in archive".into());
    }
    rep.candidates.retain(|c| requested.contains(&c.candidate_id));
    rep.executed_now = fresh_run;
    // The legacy "agreement" score used fixed reference numbers rather
    // than an independently supplied factory measurement and live solve.
    rep.layer1_vs_3d_match_pct = None;
    rep.recommended_id.clear();
    if estimate {
        rep.limitations = vec!["Preview only. No volume solver ran.".into()];
    } else {
        rep.source_kind = if sampled {
            "native_sampled_fields"
        } else {
            "archived_calibrated_projection"
        }
        .into();
        rep.limitations=vec!["The fluid properties in the reference transport model are constant. The Cross-WLF and Tait function object evaluates derived fields only.".into()];
        if !sampled {
            rep.limitations.push(
                "Calibrated SMFD values are distinct from raw OpenFOAM pressure and temperature.".into(),
            );
        }
        rep.limitations
            .push("No independent factory comparison was verified.".into());
        if rep
            .candidates
            .iter()
            .any(|c| c.final_3d_fill_pct.is_none_or(|v| v < 100.))
        {
            rep.limitations.push(
                "Reported polymer volume fraction is incomplete. Review the terminal time and mold volume."
                    .into(),
            );
        }
    }
    Ok(rep)
}

pub(super) fn execute(
    root: &Path,
    env: &NativeOpenFoamEnv,
    selection: &BTreeSet<String>,
) -> Result<Report, String> {
    if !env.available {
        return Err(format!("Fresh OpenFOAM solve unavailable ({}). Check SOLID_FOAM_APP, SOLID_FOAM_CLI and SOLID_OPENFOAM_PLUGIN.",env.detection));
    }
    let cli = env
        .openfoam_cli_path
        .as_ref()
        .ok_or("Missing native OpenFOAM CLI")?;
    let plugin = env
        .wmake_plugin_path
        .as_ref()
        .map(Path::new)
        .ok_or("Missing prebuilt Cross-WLF/Tait library")?;
    let runner = assets().join("run_m02_3d_batch.py");
    if !runner.is_file() {
        return Err("Missing M02 batch runner".into());
    }
    let stl = crate::default_moldflow_asset_paths()
        .1
        .ok_or("A fresh solve needs the reference shell source")?;
    let shell = load_m02_shell_mesh(Some(&stl))?;
    let dir = fresh(root, "native")?;
    let mesh = dir.join("m02_pure_shell.meshbin");
    export_m02_meshbin(&shell, &mesh)?;
    let digest = sha256_file(&mesh).map_err(|e| e.to_string())?.1;
    let plugin_digest = sha256_file(plugin).map_err(|e| e.to_string())?.1;
    // Direct argv only. The runner creates a fresh case under this run's
    // directory and supplies its explicit CLI and plugin to every child.
    let status = Command::new("python3")
        .arg("-B")
        .arg(&runner)
        .env("SOLID_FOAM_OUT", &dir)
        .env("SOLID_FOAM_CLI", cli)
        .env("SOLID_OPENFOAM_PLUGIN", plugin)
        .env(
            "SOLID_FOAM_APP",
            env.openfoam_app_path.as_deref().unwrap_or_default(),
        )
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!(
            "Native solve failed ({status}), review {}",
            dir.display()
        ));
    }
    let rep = load(&dir, selection, true)?;
    if rep.meshbin_sha256 != digest || rep.wmake_plugin_sha256 != plugin_digest {
        return Err("Runner returned different geometry or material library".into());
    }
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampled_fields_distinguish_unfilled_vertices_from_molded_material() {
        let root = fresh(&std::env::temp_dir(), "solid-field").unwrap();
        let path = root.join("m02_g1_field.mfield");
        let mut bytes = b"SMFD".to_vec();
        for n in [2u32, 3, 4] {
            bytes.extend_from_slice(&n.to_le_bytes());
        }
        for v in [
            2.8f32, 0., 235., 0., 0.25, 235., 1.2, -1., 75., -0.005, 0.25, 235., 1.2,
        ] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(&path, &bytes).unwrap();
        let hash = sha256_file(&path).unwrap().1;
        assert_eq!(checked(&root, "old/m02_g1_field.mfield", &hash).unwrap(), path);
        let hdr = validate_mfield(&path).unwrap();
        assert_eq!(
            (hdr.version, hdr.num_gates, hdr.num_vertices, hdr.size_bytes),
            (2, 4, 3, 68)
        );
        for (offset, bad) in [
            (20, 1f32),
            (28, 7.),
            (44, -0.5),
            (44, 1.1),
            (48, -300.),
            (52, f32::NAN),
        ] {
            let mut invalid = bytes.clone();
            invalid[offset..offset + 4].copy_from_slice(&bad.to_le_bytes());
            std::fs::write(&path, invalid).unwrap();
            assert!(checked(&root, "m02_g1_field.mfield", &hash).is_err());
            assert!(validate_mfield(&path).is_err());
        }
        bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
        bytes[20..24].copy_from_slice(&60f32.to_le_bytes());
        bytes[28..32].copy_from_slice(&8f32.to_le_bytes());
        bytes[52..56].copy_from_slice(&0f32.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();
        assert!(validate_mfield(&path).is_err());
        bytes[44..48].copy_from_slice(&1f32.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        assert!(validate_mfield(&path).is_ok());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn measured_fill_requires_corresponding_timeline_and_diagnostics() {
        let mut c: Native3dCandidateReport = serde_json::from_value(serde_json::json!({
            "candidate_id":"G1","name":"sample","runner_kind":"hot","num_gates":4,"gates_mm":[],
            "mesh_cells":2,"solve_wall_s":1.3,"timesteps":7,"written_frames":2,
            "mu_crosswlf_mean_pa_s":19,"rho_tait_mean_kg_m3":1085,"fill_time_s":2.8,
            "peak_cavity_pressure_mpa":1.2,"peak_temp_c":235,"final_3d_fill_pct":50,
            "raw_openfoam_peak_p_mpa":1.2,"plugin_log_sample":["[solidCrossWLFTait] sampled"],
            "timeline":[{"time_s":1.4,"fill_pct":35},{"time_s":2.8,"fill_pct":50}],
            "mfield_path":"g1.mfield","mfield_size_bytes":68,"mfield_sha256":""
        }))
        .unwrap();
        assert!(verify_history(&c).is_ok());
        c.timeline[1].time_s = 1.4;
        assert!(verify_history(&c).is_err());
        c.timeline[1].time_s = 2.8;
        c.final_3d_fill_pct = Some(99.5);
        assert!(verify_history(&c).is_err());
        c.final_3d_fill_pct = Some(50.);
        c.plugin_log_sample.clear();
        assert!(verify_history(&c).is_err());
    }
}
