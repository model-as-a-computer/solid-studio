//! Keep direct engine calls subject to the same publication rule as Studio.
//! Only a completed directory is ever visible at the selected output path.

use super::process_deliverables::ExportProcessDeliverablesRequest;
use crate::release::Revision;
use solid_domain::ProcessDeliverablesReport;
use solid_ingest::assembly::source_sha256;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) struct Publication {
    pub stage: PathBuf,
    pub digest: String,
    source: PathBuf,
    output: PathBuf,
}

fn available(path: &Path) -> Result<(), String> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
        Ok(m)
            if m.is_dir()
                && fs::read_dir(path)
                    .map_err(|e| e.to_string())?
                    .next()
                    .is_none() =>
        {
            Ok(())
        }
        _ => Err(format!(
            "Output path is already in use. Choose a new directory for this revision ({})",
            path.display()
        )),
    }
}

impl Publication {
    pub fn begin(
        req: &ExportProcessDeliverablesRequest<'_>,
        revision: Option<&Revision>,
    ) -> Result<Self, String> {
        if !(1..=1_000_000).contains(&req.batch_qty) {
            return Err("Export batch must be between 1 and 1,000,000".into());
        }
        if let Some(r) = revision {
            if req.assembly_path.is_some() || req.active_assembly.is_none() {
                return Err("Studio exports require an active assembly".into());
            }
            if r.settings["batch_qty"] != req.batch_qty {
                return Err("Export batch does not match the approved quantity".into());
            }
        }
        let source = req
            .assembly_path
            .map(Path::to_owned)
            .or_else(|| req.active_assembly.map(|g| PathBuf::from(&g.source_path)))
            .ok_or("Either an assembly path or a loaded assembly is required")?;
        let digest = source_sha256(&source).map_err(|e| e.to_string())?;
        if req.assembly_path.is_none()
            && req.active_assembly.is_some_and(|a| a.loaded_source_sha256 != digest)
        {
            return Err("Source differs from the loaded assembly. Reload before exporting.".into());
        }
        if revision.is_some_and(|r| r.source_sha256 != digest) {
            return Err("The source has changed since approval".into());
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let key = revision.map_or(digest.as_str(), |r| r.revision.as_str());
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid revision identifier".into());
        }
        let name = format!("{}-{}-{nonce}", &key[..16], std::process::id());
        let output = req.out_dir.map(Path::to_owned).unwrap_or_else(|| {
            solid_domain::resolve_solidworks_home()
                .join("out/deliverables")
                .join(&digest)
                .join(&name)
        });
        let parent = output
            .parent()
            .ok_or("Select a dedicated output directory")?;
        available(&output)?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let stage = parent.join(format!(".engine-stage-{name}"));
        fs::create_dir(&stage).map_err(|e| e.to_string())?;
        Ok(Self {
            stage,
            digest,
            source,
            output,
        })
    }

    pub fn finish(
        self,
        mut report: ProcessDeliverablesReport,
    ) -> Result<ProcessDeliverablesReport, String> {
        let rebase = |s: &mut String| -> Result<(), String> {
            if s.is_empty() {
                return Ok(());
            }
            let relative = Path::new(s)
                .strip_prefix(&self.stage)
                .map_err(|_| "Artifact outside staging directory")?;
            *s = self.output.join(relative).display().to_string();
            Ok(())
        };
        for p in [
            &mut report.manifest_path,
            &mut report.bom_csv_path,
            &mut report.mold_report_md_path,
            &mut report.mold_report_html_path,
            &mut report.cnc_setup_sheet_path,
            &mut report.sla_exposure_spec_path,
        ] {
            rebase(p)?;
        }
        if let Some(p) = &mut report.assembly_guide_pdf_path {
            rebase(p)?;
        }
        report.out_dir = self.output.display().to_string();
        self.publish()?;
        Ok(report)
    }

    pub fn publish(mut self) -> Result<(), String> {
        if source_sha256(&self.source).map_err(|e| e.to_string())? != self.digest {
            return Err("The source changed during export. Discarding the generated files.".into());
        }
        available(&self.output)?;
        fs::rename(&self.stage, &self.output)
            .map_err(|e| format!("Could not publish {} ({e})", self.output.display()))?;
        self.stage.clear();
        Ok(())
    }
}

impl Drop for Publication {
    fn drop(&mut self) {
        if !self.stage.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.stage);
        }
    }
}
