//! Final virtual print authorization, shared by CLI and MCP.
use super::{inventory_matches, SliceProfile};
use solid_domain::release_index::ReleaseIndex;
use solid_ingest::{assembly::guide::Plan, sha256_file};
use std::path::Path;

fn guide(index: &ReleaseIndex, root: &Path, m: &serde_json::Value) -> Result<(), String> {
    let g = &m["release_gates"][5];
    let plan: Plan = serde_json::from_value(g["sequence"].clone()).map_err(|e| e.to_string())?;
    let bytes = index.read_indexed(
        root,
        "07_assembly/assembly_guide_a4.pdf",
        "assembly",
        "PDF",
        256 * 1024 * 1024,
    )?;
    let table = m["part_processes"].as_object().ok_or("No process table")?;
    if g["sequence_sha256"] != plan.digest()?
        || g["operations"] != plan.extra_pages()
        || plan.ordered_members().count() != table.len()
        || plan
            .ordered_members()
            .collect::<std::collections::HashSet<_>>()
            != table.keys().collect()
        || !solid_domain::drawing::validate_drawing_pdf(&bytes, table.len() + plan.extra_pages())
        || !plan.matches(&bytes, |id| {
            Some(Plan::part_tag(
                id,
                table.get(id)?.as_str()?,
                m["geometry"][id]["slice_mesh_sha256"].as_str()?,
            ))
        })
    {
        return Err("Assembly guide does not match the release".into());
    }
    Ok(())
}

/// Recheck the actual package at queue time. The UI's earlier result cannot
/// authorize a file that was edited or replaced after publication.
pub fn verify_job(
    manifest: &Path,
    sha: &str,
    revision: &str,
    job: &Path,
    profile: &str,
) -> Result<String, String> {
    Ok(checked_plate(manifest, sha, revision, job, profile)?.digest)
}

pub(crate) struct ReviewedPlate {
    pub(crate) digest: String,
    pub(crate) setup: solid_fab::printer_link::VirtualSetup,
    pub(crate) print: solid_fab::printer_link::PrintJob,
    pub(crate) profile: SliceProfile,
    pub(crate) layers: u32,
}

pub(crate) fn checked_plate(
    manifest: &Path,
    sha: &str,
    revision: &str,
    job: &Path,
    profile: &str,
) -> Result<ReviewedPlate, String> {
    use sha2::Digest;

    let (m, actual) = solid_domain::release_index::read_manifest(manifest)?;
    if actual != sha {
        return Err("Manifest identity mismatch".into());
    }
    let root = manifest.parent().ok_or("Missing package")?;
    let index = solid_domain::release_index::audit_manifest(&m)?;
    if m["revision"] != revision || !index.validated {
        return Err("Only a matching verified package can enter the Studio queue".into());
    }
    if !inventory_matches(root, &index.files)? {
        return Err("Package files changed after validation".into());
    }
    index.check_evidence(root, &m)?;
    guide(&index, root, &m)?;
    let files = &index.files;
    // Only released FDM plates have a checked device profile. A supported
    // STL is a reference surface. It has no exposure or internal drain data.
    if profile != "bambu_x1c" || m["inputs"]["settings"]["printer"] != "BambuX1C" {
        return Err("Requested device does not match a released plate profile".into());
    }
    let member = |format: &str, path: &Path| {
        files.iter().find(|f| {
            f.category == "fdm" && f.format == format && root.join(&f.relative_path) == path
        })
    };
    let code = member("GCODE", job).ok_or("Print file missing from approved plate")?;
    let plate_path = job.with_extension("gcode.3mf");
    let plate = member("GCODE_3MF", &plate_path).ok_or("Matching 3MF is missing")?;
    let data = index.read_indexed(
        root,
        &plate.relative_path,
        "fdm",
        "GCODE_3MF",
        solid_fab::MAX_PLATE_BYTES,
    )?;
    let fdm: SliceProfile =
        serde_json::from_value(m["inputs"]["fdm"].clone()).map_err(|e| e.to_string())?;
    let name = job
        .file_stem()
        .and_then(|v| v.to_str())
        .ok_or("Invalid print name")?;
    let id = m["part_processes"]
        .as_object()
        .ok_or("Missing part list")?
        .iter()
        .find_map(|(id, kind)| {
            (kind == "fdm" && solid_domain::delivery_slug(id) == name).then_some(id)
        })
        .ok_or("Plate has no matching FDM member")?;
    if code.relative_path != format!("02_fdm/{name}.gcode") {
        return Err("Plate is outside the released FDM directory".into());
    }
    let (setup, print) = solid_fab::check_virtual_package(
        data,
        name,
        &fdm.filament,
        fdm.nozzle_mm,
        fdm.layer_height_mm,
    )?;
    let program = solid_fab::printer_link::package_gcode(&setup.model, print.job.bytes())?;
    if format!("{:x}", sha2::Sha256::digest(&program)) != code.sha256 {
        return Err("Queued G-code differs from approved 3MF".into());
    }
    let read = crate::printer_dispatch::inspect_gcode_file(job)?;
    if !read.fits([256.; 3])
        || read.layers == 0
        || sha256_file(job).map_err(|e| e.to_string())?.1 != code.sha256
    {
        return Err("Plate no longer matches the measured build envelope".into());
    }
    let sbd = job.with_extension("sbd");
    let proof = member("SBD1", &sbd).ok_or("Missing approved path")?;
    let raw = member("BEADS", &job.with_extension("beads")).ok_or("Missing original slice")?;
    if raw.sha256 != proof.sha256 || raw.size_bytes != proof.size_bytes {
        return Err("SBD1 copy differs from the sliced plate".into());
    }
    let bytes = index.read_indexed(root, &proof.relative_path, "fdm", "SBD1", 512 * 1024 * 1024)?;
    if bytes.len() < 48 || &bytes[0..4] != b"SBD1" {
        return Err("Invalid bead header".into());
    }
    let word = |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    let moves = word(12);
    let reviews = &m["inputs"]["settings"]["fdm_previews"];
    let preview = &reviews[id];
    if word(4) != 1
        || word(8) != read.layers
        || moves == 0
        || word(16) != fdm.layer_height_mm.to_bits()
        || word(20) != fdm.nozzle_mm.to_bits()
        || proof.size_bytes != 48 + 40 * u64::from(moves)
        || (!reviews.is_null()
            && (preview["sha256"] != proof.sha256
                || preview["layers"] != read.layers
                || preview["moves"] != moves))
    {
        return Err("Released beads do not match the profile, program or preview".into());
    }
    let mut first = false;
    for s in bytes[48..].chunks_exact(40) {
        let layer = u16::from_le_bytes([s[32], s[33]]) as u32;
        let coord = |offset: usize| f32::from_le_bytes(s[offset..offset + 4].try_into().unwrap());
        if layer >= read.layers || (0..32).step_by(4).any(|i| !coord(i).is_finite()) {
            return Err("Invalid layer or non-finite bead coordinate".into());
        }
        if layer == 0
            && s[37] == 0
            && matches!(s[36], 0 | 1 | 2 | 5)
            && (coord(20) - fdm.layer_height_mm).abs() < 0.001
        {
            first = true;
        }
    }
    if !first {
        return Err("No model extrusion on the approved first layer".into());
    }
    Ok(ReviewedPlate {
        digest: code.sha256.clone(),
        setup,
        print,
        profile: fdm,
        layers: read.layers,
    })
}
