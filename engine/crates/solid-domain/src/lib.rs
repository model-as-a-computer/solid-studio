//! Shared project records, geometry metadata and engineering evidence.
//! Domain modules re-export their public types here for existing clients.

/// A short label of at most this many Unicode scalar values. Keep the full
/// identifier for equality checks and evidence verification.
pub fn prefix(value: &str, count: usize) -> &str {
    value
        .char_indices()
        .nth(count)
        .map_or(value, |(n, _)| &value[..n])
}

#[test]
fn id_labels_handle_empty_short_and_multibyte_input() {
    assert_eq!(prefix("𐐀零一", 2), "𐐀零");
    assert_eq!(prefix("", 12), "");
    assert_eq!(prefix("abcd", 10), "abcd");
    assert_eq!(prefix("0ab1234", 3), "0ab");
}

pub mod chat;
pub mod materials;
pub use materials::{MaterialEntry50, MaterialLibraryResponse, PolymerMaterial};
pub mod drawing;
pub mod layer_strength;
pub mod pricing;
pub mod procurement;
pub mod release_index;
pub mod storage;
pub use solid_geometry;
pub use solid_geometry::timestamp::utc_timestamp;
/// ADR-15 Real Makepad Fab Slicer (`SBD1`) Bead Role Counts.
pub use solid_geometry::{FabBeadRoleCounts, FabSliceBeadsReport};

pub mod resins;

pub mod coolant;
mod cooling_evidence;
pub mod fit_evidence;
pub mod fit_field;
pub mod mold_inputs;

mod design;
pub use design::*;
mod reference;
pub use reference::*;
mod zoom;
pub use zoom::*;
mod cad;
pub use cad::*;
mod flow;
pub use flow::*;
mod printing;
pub use printing::*;
mod assembly;
pub use assembly::*;
mod delivery;
pub use delivery::*;
mod process;
pub use process::*;
mod molding;
pub use molding::*;
mod structural;
pub use structural::*;
mod optimization;
pub use optimization::*;
mod fit;
pub use fit::*;

/// Shared spelling of component filenames in the issued inventory. The producer
/// refuses collisions before writing, including case and punctuation variants.
pub fn delivery_slug(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = s.trim_matches('_');
    if trimmed.is_empty() {
        "part".to_string()
    } else {
        trimmed.to_string()
    }
}

/// ADR-14 Portable workspace root resolution (`SOLIDWORKS_HOME`):
/// 1. SOLID_WORKSPACE, SOLIDWORKS_HOME or legacy SOLIDWORKS_ROOT
/// 2. `<current_exe_dir>/..` (if `projects/` or `out/` exists next to `bin/`) or `<current_exe_dir>/../..` (for `<root>/out/bin/`)
/// 3. `$HOME/home/solidworks` (if exists — user local Apple Silicon Mac)
/// 4. `$HOME/solidworks` (M3 studio host fallback)
pub fn resolve_solidworks_home() -> std::path::PathBuf {
    for var in ["SOLID_WORKSPACE", "SOLIDWORKS_HOME", "SOLIDWORKS_ROOT"] {
        if let Ok(val) = std::env::var(var) {
            let p = std::path::PathBuf::from(val.trim());
            if !val.trim().is_empty() && p.exists() {
                return p;
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            if let Some(p1) = exe_dir.parent() {
                if p1.join("projects").is_dir() || p1.join("out").is_dir() {
                    return p1.to_path_buf();
                }
                if let Some(p2) = p1.parent() {
                    if p2.join("projects").is_dir() || p2.join("out").is_dir() {
                        return p2.to_path_buf();
                    }
                }
            }
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_owned());
    let local_mac = std::path::PathBuf::from(&home).join("home/solidworks");
    if local_mac.exists() {
        return local_mac;
    }
    std::path::PathBuf::from(&home).join("solidworks")
}

pub mod adora_reference;
pub use adora_reference::resolve_adora_visual_meshes_dir;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_defaults_have_no_machine_constraints_or_study() {
        let brief = DesignBrief::default();
        let c = &brief.constraints;
        assert!(brief.project_name.is_empty() && brief.intent_text.is_empty());
        assert!(brief.enabled_processes.is_empty() && brief.ingest_report.is_none());
        assert!(c.servo_model.is_empty() && !c.exterior_restyling_forbidden);
        assert_eq!(
            (
                c.arm_length_locked_mm,
                c.base_spacing_locked_mm,
                c.min_payload_g
            ),
            (0., 0., 0.)
        );
        assert_eq!(c.initial_batch, 200);
        assert!(default_spatial_zones().is_empty());
        let viewport = ViewportControlState::default();
        assert!(viewport.candidate_id.is_empty());
        assert_eq!(viewport.field_mode, "solid");
        assert_eq!(viewport.playback_ratio, 0.);
    }

    #[test]
    fn hard_constraints_for_explicit_example_match_prd() {
        let c = adora_reference::constraints();
        assert!((c.base_spacing_locked_mm - 460.0).abs() < 1e-6);
        assert!(c.exterior_restyling_forbidden);
        assert_eq!(c.servo_model, "STS3250");
        assert!((c.servo_stall_torque_nm - 4.90).abs() < 1e-6);
        assert!((c.min_payload_g - 300.0).abs() < 1e-6);
        assert!((c.max_deflection_mm - 3.5).abs() < 1e-6);
        assert_eq!(c.initial_batch, 200);
        assert_eq!(c.scale_batch_min, 1000);
        assert_eq!(c.scale_batch_max, 5000);
    }

    #[test]
    fn manufacturing_process_loose_parsing_and_display() {
        assert_eq!(
            ManufacturingProcess::from_str_loose("alu_steel_insert"),
            Some(ManufacturingProcess::AluMoldSteelInsert)
        );
        assert_eq!(
            ManufacturingProcess::from_str_loose("718H"),
            Some(ManufacturingProcess::SteelMold718H)
        );
        assert_eq!(
            ManufacturingProcess::from_str_loose("cnc6061"),
            Some(ManufacturingProcess::Cnc6061)
        );
        assert_eq!(
            ManufacturingProcess::from_str_loose("pet-cf"),
            Some(ManufacturingProcess::FdmPetCf)
        );
        assert_eq!(ManufacturingProcess::from_str_loose("unknown_proc"), None);
        assert_eq!(
            ManufacturingProcess::AluMoldSteelInsert.display_zh(),
            "铝模+钢镶件"
        );
    }

    #[test]
    fn reference_spatial_zones_cover_all_three_semantics() {
        let zones = adora_reference::spatial_zones();
        assert_eq!(zones.len(), 3);
        assert!(zones
            .iter()
            .any(|z| z.kind == ZoneKind::Preserve && z.locked));
        assert!(zones.iter().any(|z| z.kind == ZoneKind::Avoid && z.locked));
        assert!(zones.iter().any(|z| z.kind == ZoneKind::Grow && !z.locked));
    }

    #[test]
    fn design_brief_serde_json_roundtrip() {
        let brief = adora_reference::brief();
        let json = serde_json::to_string(&brief).unwrap();
        let decoded: DesignBrief = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.project_name, brief.project_name);
        assert_eq!(decoded.enabled_processes.len(), 4);
    }
}
