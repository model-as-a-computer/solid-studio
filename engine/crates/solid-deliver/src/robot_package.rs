//! Versioned robot handoff for the process-specific exporter.
use crate::process_deliverables::{record_validated_file, sanitize_slug};
use solid_domain::fit_evidence::FitEvidence;
use solid_domain::{AssemblyGraph, ProcessDeliverableFile};
use solid_ingest::assembly::criteria::{Profile, Record};
use solid_ingest::assembly::urdf_package::{self, Report};
use solid_occt::dfm_mesh::{read_triangles_mm, write_binary_stl};
use std::{collections::BTreeMap, fs, path::Path};

/// Keep the acceptance record beside the engineering evidence so that
/// the robot directory can also be handed to a simulator on its own.
pub(crate) fn evaluate(
    root: &Path,
    asm: &AssemblyGraph,
    requested: Option<&serde_json::Value>,
    report: Option<&Report>,
    fit: &FitEvidence,
    files: &mut Vec<ProcessDeliverableFile>,
) -> Result<Option<Record>, String> {
    let source = Path::new(&asm.source_path);
    let profile = if let Some(data) = requested.filter(|p| !p.is_null()) {
        Some(serde_json::from_value::<Profile>(data.clone()).map_err(|e| e.to_string())?)
    } else {
        Profile::discover(source, &fit.source_sha256)?
    };
    let Some(profile) = profile else { return Ok(None) };
    let record = profile.evaluate(source, report.ok_or("Robot criteria without a robot")?, fit)?;
    let file = root.join("07_assembly/acceptance.json");
    let data = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
    fs::write(&file, &data).map_err(|e| e.to_string())?;
    files.push(record_validated_file(
        root,
        &file,
        "assembly",
        "ACCEPTANCE",
        fs::read(&file).map_err(|e| e.to_string())? == data,
        format!(
            "{} v{} · {} checks, {} failed, {} unverified",
            profile.name,
            profile.version,
            record.checks.len(),
            record.failed,
            record.unverified
        ),
    )?);
    Ok(Some(record))
}

pub(crate) fn issue(
    root: &Path,
    asm: &AssemblyGraph,
    revision: Option<&str>,
    source_sha256: &str,
    files: &mut Vec<ProcessDeliverableFile>,
) -> Result<Option<Report>, String> {
    if asm.source_format != "urdf" {
        return Ok(None);
    }
    let source = Path::new(&asm.source_path);
    let name = format!("{}.urdf", sanitize_slug(&asm.assembly_name));
    let folder = root.join("07_assembly/robot");
    let report = urdf_package::export(
        source,
        &folder,
        &name,
        |id| {
            let member = asm
                .parts
                .iter()
                .find(|p| p.part_id == id)
                .ok_or_else(|| format!("Unassigned robot link visual {id}"))?;
            read_triangles_mm(Path::new(&member.meshbin_path))
        },
        write_binary_stl,
    )?;
    let assigned = asm
        .parts
        .iter()
        .map(|p| (&p.part_id, p.assigned_process.as_str()))
        .collect::<BTreeMap<_, _>>();
    if assigned.len() != report.parts.len() || report.parts.len() != asm.parts.len() {
        return Err("Robot package and part inventory differ".into());
    }
    files.push(record_validated_file(
        root,
        &folder.join(&name),
        "assembly",
        "URDF",
        true,
        format!(
            "Reimported {} link visuals and {} joints. SI, zero configuration.",
            report.parts.len(),
            report.joints
        ),
    )?);
    for (path, digest) in &report.assets {
        let row = record_validated_file(
            root,
            &folder.join(path),
            "assembly",
            "URDF_ASSET",
            true,
            "Resolved local robot asset".into(),
        )?;
        if &row.sha256 != digest {
            return Err(format!("Changed robot asset {path}"));
        }
        files.push(row);
    }
    let document = serde_json::json!({
        "revision":revision,"source_sha256":source_sha256,"members":assigned,
        "robot":report,"frame":"URDF zero configuration", "positions_unit":"mm",
        "scope":"Verified joint definitions, local references and world-space visual geometry. Edited links retain supplied inertia and collision proxies for review."
    });
    let metadata = folder.join("kinematics.json");
    let bytes = serde_json::to_vec_pretty(&document).map_err(|e| e.to_string())?;
    fs::write(&metadata, &bytes).map_err(|e| e.to_string())?;
    files.push(record_validated_file(
        root,
        &metadata,
        "assembly",
        "KINEMATICS",
        fs::read(&metadata).map_err(|e| e.to_string())? == bytes,
        "Geometry and topology round trip, including pending collision and inertia reviews".into(),
    )?);
    Ok(Some(report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use solid_ingest::assembly::{
        export_sm3d_v2_mm, load_universal_assembly, read_cad_geometry, source_sha256,
    };
    use std::path::PathBuf;

    fn temp(s: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("robot_handoff_{s}_{}", std::process::id()));
        if dir.is_dir() {
            fs::remove_dir_all(&dir).unwrap()
        }
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn portable_rotated_robot_reimports_after_visual_edit_and_move() {
        let dir = temp("edited");
        let urdf = dir.join("assembly.urdf");
        fs::write(
            &urdf,
            r#"<robot name="example"><link name="root"><visual><geometry>
            <box size="0.005 0.006 0.012"/></geometry></visual></link></robot>"#,
        )
        .unwrap();
        let (_, _, raw) = read_cad_geometry(&urdf, &dir).unwrap();
        let proxy = dir.join("proxy.stl");
        let asset = dir.join("arm.stl");
        write_binary_stl(&raw[0].triangles_mm, &asset).unwrap();
        fs::copy(&asset, &proxy).unwrap();
        fs::write(
            &urdf,
            r#"<robot name="A &amp; B">
        <link name="root"><visual><geometry><box size=".1 .05 .03"/></geometry></visual></link>
        <joint name="turn" type="revolute"><parent link="root"/><child link="arm"/>
          <origin xyz="0 .23 0" rpy=".5 -.6 1"/><axis xyz="0 1 0"/>
          <limit lower="-1.1" upper="2.2" effort="400" velocity=".2"/></joint>
        <link name="arm">
          <inertial><mass value=".25"/><inertia ixx="1" ixy="0" ixz="0" iyy="1" iyz="0" izz="1"/></inertial>
          <visual><origin xyz=".04 -.03 .02" rpy=".5 -.1 2"/>
            <geometry><mesh filename="arm.stl" scale="-.002 .001 .001"/></geometry>
            <material name="finish"><color rgba=".3 .6 .1 1"/></material>
          </visual>
          <collision><geometry><mesh filename="proxy.stl" scale=".001 .001 .001"/></geometry></collision>
        </link></robot>"#,
        )
        .unwrap();
        let digest = source_sha256(&urdf).unwrap();
        let a = load_universal_assembly(&urdf, 11, &dir.join("cache"), None)
            .unwrap()
            .assembly;
        let mut files = Vec::new();
        let first = issue(&dir.join("first"), &a, Some("r1"), &digest, &mut files)
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                first.links,
                first.joints,
                first.inertial_links,
                first.collision_shapes
            ),
            (2, 1, 1, 1)
        );
        assert_eq!(first.joint_positions_mm["turn"], [0., 230., 0.]);
        assert_eq!(first.motion.available.len(), 1);
        assert!(first.parts.iter().all(|m| !m.revised));
        assert_eq!(files.len(), 3, "two identical meshes must share a single asset");
        assert!(first.inertia_review.is_empty());
        for p in &a.parts {
            let path = Path::new(&p.meshbin_path);
            let mut mesh = read_triangles_mm(path).unwrap();
            for q in mesh.iter_mut().flatten() {
                q[0] += 1.25
            }
            export_sm3d_v2_mm(&mesh, path).unwrap();
        }
        files.clear();
        let out = dir.join("updated");
        let next = issue(&out, &a, Some("r2"), &digest, &mut files).unwrap().unwrap();
        assert_eq!(next.motion, first.motion);
        assert_eq!(next.collision_review, ["arm"]);
        assert_eq!(next.inertia_review, ["arm"]);
        assert!(next
            .parts
            .iter()
            .all(|m| m.revised && m.max_vertex_error_mm < 0.0001));
        assert_eq!(files.len(), 5);
        assert!(files.iter().all(|f| f.validated));
        assert_eq!(source_sha256(&urdf).unwrap(), digest);
        let mut collision = fs::read(&proxy).unwrap();
        collision[0] = collision[0].wrapping_add(1);
        fs::write(&proxy, collision).unwrap();
        assert_ne!(source_sha256(&urdf).unwrap(), digest);
        fs::remove_file(&proxy).unwrap();
        assert!(source_sha256(&urdf).is_err());
        fs::remove_file(&asset).unwrap();
        let moved = dir.join("other");
        fs::rename(out, moved.clone()).unwrap();
        let u = moved.join("07_assembly/robot").join(&next.urdf);
        assert_eq!(read_cad_geometry(&u, &dir).unwrap().2.len(), 2);
        assert!(source_sha256(&u).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn available_robot_reimports_every_visual_and_nonvisual_asset() {
        let path = solid_domain::resolve_solidworks_home().join("refs/adora-nano/adora_nano/adora_nano.urdf");
        if !path.is_file() {
            return;
        }
        let dir = temp("real");
        let asm = load_universal_assembly(&path, 200, &dir.join("cache"), None)
            .unwrap()
            .assembly;
        let mut files = Vec::new();
        let robot = issue(
            &dir.join("files"),
            &asm,
            Some("r1"),
            &source_sha256(&path).unwrap(),
            &mut files,
        )
        .unwrap()
        .unwrap();
        assert_eq!(robot.parts.len(), 28);
        assert!(robot.parts.iter().all(|m| !m.revised));
        assert!(robot.collision_shapes > 0 && robot.inertial_links > 0 && robot.joints > 0);
        assert_eq!(files.len(), robot.assets.len() + 2);
        assert!(files.iter().all(|f| f.validated));
        fs::remove_dir_all(dir).unwrap();
    }
}
