use crate::EngineSession;
use solid_deliver::mdo_advisor::resolve_assembly_for_v30;
use solid_domain::{
    AssemblyContactFitReport, AssemblyDeformedFitReport, AssemblyMonteCarloYieldReport,
    DatumLockAndOffsetReport,
};
use solid_moldflow::assembly_fit::{
    assembly_monte_carlo_yield, assembly_simulate_contact_fit, assembly_verify_deformed_fit,
};
use solid_moldflow::datum_lock::{datum_lock_and_offset, DatumLockRequest, SpatialPinInput};
use std::path::Path;

impl EngineSession {
    /// Tool 61 (`ADR-22`): `datum_lock_and_offset` — Pure-geometry coaxial H7 bore / flange / insert / snap-fit lock.
    pub fn datum_lock_and_offset(
        &self,
        project_dir: Option<&Path>,
        assembly_path: Option<&Path>,
        spatial_pins: &[SpatialPinInput],
    ) -> Result<DatumLockAndOffsetReport, String> {
        let (asm, src) = resolve_assembly_for_v30(
            project_dir,
            assembly_path,
            self.assembly.as_ref(),
            200,
            "datum_lock",
        )?;
        let pdir = project_dir.or(self.projects.active_root.as_deref());
        datum_lock_and_offset(&DatumLockRequest {
            assembly: &asm,
            source_path: &src,
            project_dir: pdir,
            spatial_pins,
        })
    }

    /// Tool 62 (`ADR-23` L1): `assembly_verify_deformed_fit` — Deformed 3D static interference + non-datum relief.
    pub fn assembly_verify_deformed_fit(
        &self,
        project_dir: Option<&Path>,
        assembly_path: Option<&Path>,
        auto_compensate: bool,
    ) -> Result<AssemblyDeformedFitReport, String> {
        let (asm, src) = resolve_assembly_for_v30(
            project_dir,
            assembly_path,
            self.assembly.as_ref(),
            200,
            "deformed_fit",
        )?;
        assembly_verify_deformed_fit(&asm, &src, auto_compensate)
    }

    /// Tool 63 (`ADR-23` L2): `assembly_monte_carlo_yield` — 1,000-trial 3D tolerance stackup batch yield + Cpk.
    pub fn assembly_monte_carlo_yield(
        &self,
        project_dir: Option<&Path>,
        assembly_path: Option<&Path>,
        trials: usize,
        seed: u64,
    ) -> Result<AssemblyMonteCarloYieldReport, String> {
        let (asm, src) = resolve_assembly_for_v30(
            project_dir,
            assembly_path,
            self.assembly.as_ref(),
            200,
            "mc_yield",
        )?;
        assembly_monte_carlo_yield(&asm, &src, trials, seed)
    }

    /// Tool 64 (`ADR-23` L3): `assembly_simulate_contact_fit` — Snap-fit force + assembled/exploded/24-frame path audit.
    pub fn assembly_simulate_contact_fit(
        &self,
        project_dir: Option<&Path>,
        assembly_path: Option<&Path>,
        load_kg: f64,
        intermediate_frames: usize,
    ) -> Result<AssemblyContactFitReport, String> {
        self.contact_path(
            project_dir,
            assembly_path,
            load_kg,
            intermediate_frames,
            None,
            None,
            None,
            "conformal",
        )
    }

    pub fn contact_path(
        &self,
        project_dir: Option<&Path>,
        assembly_path: Option<&Path>,
        load_kg: f64,
        intermediate_frames: usize,
        translations: Option<&std::collections::BTreeMap<String, [f64; 3]>>,
        programs: Option<&solid_moldflow::mechanics::Programs>,
        joint: Option<&str>,
        cooling: &str,
    ) -> Result<AssemblyContactFitReport, String> {
        if translations.is_some() && joint.is_some() {
            return Err("Choose a joint or a set of translations for one sweep".into());
        }
        if !(8..=48).contains(&intermediate_frames) || !(0.0..=20.0).contains(&load_kg) {
            return Err("Expected 8 to 48 intermediate frames and a load of 0 to 20 kg".into());
        }
        let (asm, src) = resolve_assembly_for_v30(
            project_dir,
            assembly_path,
            self.assembly.as_ref(),
            200,
            "contact_fit",
        )?;
        if cooling == "conformal" && joint.is_none() && translations.is_none() && programs.is_none()
        {
            return assembly_simulate_contact_fit(&asm, &src, load_kg, intermediate_frames);
        }
        let deltas = solid_moldflow::assembly_fit::drift::solve(&asm, programs, load_kg)?;
        solid_moldflow::assembly_fit::audit_assembly(
            &asm,
            &src,
            load_kg,
            intermediate_frames,
            translations,
            &deltas,
            programs,
            joint,
            cooling,
            None,
        )
    }
}
