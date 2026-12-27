use std::path::Path;

/// Transform the REAL `adora_nano.urdf` directly:
/// - Preserves exact 460.0 mm dual-arm shoulder spacing (`y=+0.23`, `y=-0.23`) and exact 10-31 link lengths
/// - Adds `cnc_alu_6061_anodized` material & applies it to CNC 6061 reinforced shoulder + upper_arm links
/// - Upgrades arm actuator joints (`left_j1_yaw..left_j5_roll`, `right_j1_yaw..right_j5_roll`)
///   from baseline `effort="1.86"` (STS3215) to `effort="4.90"` (STS3250 50 kg·cm)
/// - Keeps head pan/tilt, wheels, gripper, and chassis ballast completely untouched
pub fn transform_adora_urdf(src_urdf_path: &Path, dst_urdf_path: &Path) -> Result<(), String> {
    let raw = std::fs::read_to_string(src_urdf_path)
        .map_err(|e| format!("Failed reading source URDF {}: {}", src_urdf_path.display(), e))?;

    let transformed = transform_urdf_xml(&raw);
    if let Some(parent) = dst_urdf_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(dst_urdf_path, transformed).map_err(|e| e.to_string())
}

pub fn transform_urdf_xml(raw: &str) -> String {
    let cnc_links = [
        "left_shoulder",
        "right_shoulder",
        "left_upper_arm",
        "right_upper_arm",
    ];
    let sts3250_joints = [
        "left_j1_yaw",
        "left_j2_pitch",
        "left_j3_pitch",
        "left_j4_pitch",
        "left_j5_roll",
        "right_j1_yaw",
        "right_j2_pitch",
        "right_j3_pitch",
        "right_j4_pitch",
        "right_j5_roll",
    ];

    let mut out = String::with_capacity(raw.len() + 2048);
    let mut current_link: Option<String> = None;
    let mut current_joint: Option<String> = None;
    let mut material_injected = false;

    for line in raw.lines() {
        let trimmed = line.trim();

        // Inject upgrade provenance comment & CNC 6061-T6 material right after <robot ...>
        if !material_injected && trimmed.starts_with("<robot ") {
            out.push_str(line);
            out.push('\n');
            out.push_str("  <!-- UPGRADED BY solid-engine (Plan B): SO-ARM102 dual-side bearing ring + CNC 6061-T6 shoulder/upper_arm + STS3250 4.90 N*m; 460.0 mm spacing & 10-31 arm reach strictly preserved. -->\n");
            out.push_str("  <material name=\"cnc_alu_6061_anodized\">\n");
            out.push_str("    <color rgba=\"0.74 0.78 0.84 1\"/>\n");
            out.push_str("  </material>\n");
            material_injected = true;
            continue;
        }

        if trimmed.starts_with("<link ") {
            current_link = extract_attr(trimmed, "name");
        } else if trimmed == "</link>" {
            current_link = None;
        }

        if trimmed.starts_with("<joint ") {
            current_joint = extract_attr(trimmed, "name");
        } else if trimmed == "</joint>" {
            current_joint = None;
        }

        let mut new_line = line.to_string();

        // Update visual material of CNC 6061-T6 reinforced links
        if let Some(ref link) = current_link {
            if cnc_links.contains(&link.as_str()) && trimmed.starts_with("<material name=") {
                let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
                new_line = format!("{}<material name=\"cnc_alu_6061_anodized\"/>", indent);
            }
        }

        // Upgrade arm joint actuator limit to STS3250 (4.90 N*m)
        if let Some(ref joint) = current_joint {
            if sts3250_joints.contains(&joint.as_str())
                && trimmed.starts_with("<limit ")
                && new_line.contains("effort=\"1.86\"")
            {
                new_line = new_line.replace("effort=\"1.86\"", "effort=\"4.90\"");
            }
        }

        out.push_str(&new_line);
        out.push('\n');
    }

    out
}

fn extract_attr(line: &str, attr: &str) -> Option<String> {
    let needle = format!("{}=\"", attr);
    let start = line.find(&needle)? + needle.len();
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}
