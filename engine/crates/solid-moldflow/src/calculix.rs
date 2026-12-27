//! Independent linear solve of the HEX8 displacement problem. The thermal
//! eigenstrain enters as its equivalent nodal forces, including cut-cell
//! weights. This deck is for displacement comparison, not stress recovery.
use solid_domain::CalculixComparison;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(super) struct Deck<'a> {
    pub nodes: &'a [[f64; 3]],
    pub elements: &'a [[usize; 8]],
    pub occupied: &'a [f64],
    pub fixed: &'a [usize],
    pub force: &'a [f64],
    pub modulus_mpa: f64,
    pub poisson: f64,
}

impl Deck<'_> {
    fn write(&self, path: &Path) -> Result<(), String> {
        let mut s = String::from(
            "*HEADING\nSolid Studio C3D8I numerical comparison with equivalent nodal forces (N, mm)\n*NODE, NSET=NALL\n",
        );
        for (i, p) in self.nodes.iter().enumerate() {
            writeln!(s, "{}, {:.11E}, {:.11E}, {:.11E}", i + 1, p[0], p[1], p[2]).unwrap();
        }
        s.push_str("*ELEMENT, TYPE=C3D8I, ELSET=EALL\n");
        let mut sections = BTreeMap::<String, Vec<usize>>::new();
        for (i, e) in self.elements.iter().enumerate() {
            write!(s, "{}", i + 1).unwrap();
            for j in e {
                write!(s, ", {}", j + 1).unwrap();
            }
            s.push('\n');
            let modulus = self.modulus_mpa * self.occupied[i];
            sections.entry(format!("{modulus:.11E}")).or_default().push(i + 1);
        }
        for (i, (e, members)) in sections.iter().enumerate() {
            writeln!(s, "*ELSET, ELSET=BR{i}").unwrap();
            for indices in members.chunks(12) {
                writeln!(
                    s,
                    "{}",
                    indices
                        .iter()
                        .map(|n| n.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
                .unwrap();
            }
            writeln!(
                s,
                "*MATERIAL, NAME=MAT{i}\n*ELASTIC\n{e}, {:.9}\n*SOLID SECTION, ELSET=BR{i}, MATERIAL=MAT{i}",
                self.poisson
            )
            .unwrap();
        }
        s.push_str("*BOUNDARY\n");
        for dof in self.fixed {
            let comp = dof % 3 + 1;
            writeln!(s, "{}, {comp}, {comp}, 0.", dof / 3 + 1).unwrap();
        }
        s.push_str("*STEP\n*STATIC\n*CLOAD\n");
        for (dof, &f) in self.force.iter().enumerate() {
            if f != 0. {
                writeln!(s, "{}, {}, {f:.11E}", dof / 3 + 1, dof % 3 + 1).unwrap();
            }
        }
        s.push_str("*NODE PRINT, NSET=NALL\nU\n*NODE FILE\nU\n*END STEP\n");
        std::fs::write(path, s).map_err(|e| e.to_string())
    }
}

fn read_displacements(text: &str, n: usize) -> Result<Vec<f64>, String> {
    let mut rows = text.lines().map(str::trim).filter(|x| !x.is_empty());
    let mut u = vec![0.; n * 3];
    let mut seen = vec![false; n];
    let section = rows
        .find(|s| s.starts_with("displacements (vx,vy,vz) for set NALL and time"))
        .ok_or("CalculiX did not write the requested node set")?;
    if section
        .split_whitespace()
        .last()
        .and_then(|s| s.parse::<f64>().ok())
        != Some(1.)
    {
        return Err("CalculiX did not finish the load step".into());
    }
    for row in rows {
        let mut cols = row.split_whitespace();
        let id = cols
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|i| (1..=n).contains(i))
            .ok_or("Unknown CalculiX node ID")?
            - 1;
        if seen[id] {
            return Err("Duplicate CalculiX node ID".into());
        }
        for v in &mut u[id * 3..id * 3 + 3] {
            *v = cols
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|x| x.is_finite())
                .ok_or("Invalid CalculiX output vector")?;
        }
        if cols.next().is_some() {
            return Err("Extra CalculiX vector components".into());
        }
        seen[id] = true;
    }
    if seen.contains(&false) {
        return Err("Incomplete CalculiX displacement set".into());
    }
    Ok(u)
}

pub(super) fn configured() -> Option<PathBuf> {
    std::env::var_os("SOLID_CCX")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file())
}

fn timeout_seconds(value: Option<&str>) -> Result<u64, String> {
    match value {
        None => Ok(120),
        Some(s) => s.parse().ok().filter(|v| (1..=3600).contains(v))
            .ok_or_else(|| "SOLID_CCX_TIMEOUT_SECS must be between 1 and 3600".into()),
    }
}

pub(super) fn solve(
    program: &Path,
    dir: &Path,
    stem: &str,
    expected: &[f64],
) -> Result<CalculixComparison, String> {
    let timeout = timeout_seconds(std::env::var("SOLID_CCX_TIMEOUT_SECS").ok().as_deref())?;
    let log = dir.join("solver.log");
    let output = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let mut child = Command::new(program)
        .args(["-i", stem])
        .current_dir(dir)
        .env("OMP_NUM_THREADS", "1")
        .env("OPENBLAS_NUM_THREADS", "1")
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(|e| e.to_string())?)
        .stderr(output)
        .spawn()
        .map_err(|e| format!("Cannot start CalculiX: {e}"))?;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(timeout);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if std::time::Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(10))
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match other {
                    Ok(_) => format!("CalculiX timed out after {timeout}s (SOLID_CCX_TIMEOUT_SECS)"),
                    Err(e) => format!("Cannot poll CalculiX: {e}"),
                });
            }
        }
    };
    let out = std::fs::read_to_string(&log).map_err(|e| e.to_string())?;
    let version = out
        .lines()
        .find_map(|s| s.trim().strip_prefix("CalculiX Version "))
        .and_then(|v| v.split(',').next())
        .ok_or("Unknown CalculiX solver response")?;
    if !status.success()
        || !out.contains("Job finished")
        || out.contains("*ERROR")
        || out.contains("*WARNING")
    {
        let reason = out
            .lines()
            .find(|s| s.contains("*ERROR") || s.contains("*WARNING"))
            .unwrap_or("job not completed");
        return Err(format!("CalculiX {status} · {reason}"));
    }
    let data = std::fs::read_to_string(dir.join(format!("{stem}.dat")))
        .map_err(|e| format!("No CalculiX displacement data: {e}"))?;
    let u = read_displacements(&data, expected.len() / 3)?;
    let mut peak = 0f64;
    let mut max_error = 0f64;
    for (v, r) in u.chunks_exact(3).zip(expected.chunks_exact(3)) {
        peak = peak.max(v.iter().map(|x| x * x).sum::<f64>().sqrt());
        let error = (0..3).map(|j| (v[j] - r[j]).powi(2)).sum::<f64>().sqrt();
        if !error.is_finite() {
            return Err("Invalid HEX8 displacement for comparison".into());
        }
        max_error = max_error.max(error);
    }
    // Seven significant digits in *.dat plus an iterative PCG solve.
    let limit = 0.000_001 + peak * 0.001;
    if max_error > limit {
        return Err(format!(
            "HEX8 and CalculiX displacement vectors disagree by {max_error:.7} mm (limit {limit:.7} mm)"
        ));
    }
    Ok(CalculixComparison {
        scope: solid_domain::CALCULIX_SCOPE.into(),
        version: version.into(),
        nodes_checked: u.len() / 3,
        max_vector_error_mm: max_error,
        comparison_limit_mm: limit,
        input_sha256: solid_ingest::sha256_file(&dir.join(format!("{stem}.inp")))
            .map_err(|e| e.to_string())?
            .1,
    })
}

pub(super) fn verify(
    deck: &Deck<'_>,
    expected: &[f64],
    run: Option<bool>,
    export: Option<&Path>,
) -> Result<(Option<String>, Option<CalculixComparison>), String> {
    let program = configured();
    let execute = run.unwrap_or_else(|| std::env::var_os("SOLID_CCX").is_some());
    if execute && program.is_none() {
        return Err("CalculiX was requested but no existing ccx executable was configured".into());
    }
    if !execute && export.is_none() {
        return Ok((None, None));
    }
    let temp = std::env::temp_dir();
    let folder = crate::case_directory(export.unwrap_or(&temp), "warpage")?;
    let path = folder.join("warpage.inp");
    let result = deck.write(&path).and_then(|_| {
        if execute {
            solve(program.as_ref().unwrap(), &folder, "warpage", expected).map(Some)
        } else {
            Ok(None)
        }
    });
    if export.is_none() {
        let _ = std::fs::remove_dir_all(&folder);
    }
    Ok((export.map(|_| path.display().to_string()), result?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_ids_load_and_complete_vectors() {
        let h = "displacements (vx,vy,vz) for set NALL and time 0.1000000E+01\n";
        let good = "2 4.0E-2 5 6\n1 1 -2 3";
        assert_eq!(
            read_displacements(&format!("{h}{good}"), 2).unwrap(),
            vec![1., -2., 3., 0.04, 5., 6.]
        );
        for bad in [
            "1 1 2 3",
            "2 4 5 6\n2 1 2 3",
            "1 1 -2 3\n3 4 5 6",
            "1 1 2 3\n2 NaN 5 6",
            "1 1 2 3\n2 4 5",
        ] {
            assert!(read_displacements(&format!("{h}{bad}"), 2).is_err())
        }
        assert!(read_displacements(&format!("{}{good}", h.replace("E+01", "E+00")), 2).is_err())
    }
}
