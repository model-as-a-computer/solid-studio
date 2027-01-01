//! Resolve local mesh references for source and portable robot packages.
use std::path::{Path, PathBuf};
/// Case-insensitive file lookup: fast exact check first, then matches filename case-insensitively
/// in the parent directory (handles `.stl` vs `.STL` and mixed-case asset names cleanly).
fn find_file_case_insensitive(candidate: &Path) -> Option<PathBuf> {
    if candidate.is_file() {
        return Some(candidate.to_path_buf());
    }
    let fname = candidate.file_name()?.to_str()?;
    let parent = candidate.parent()?;
    if !parent.is_dir() {
        return None;
    }
    let entries = std::fs::read_dir(parent).ok()?;
    for ent in entries.flatten() {
        let p = ent.path();
        if p.is_file()
            && ent
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(fname)
        {
            return Some(p);
        }
    }
    None
}

/// Build ordered relative path candidates from a URDF `<mesh filename="...">` attribute,
/// handling `file://`, `package://pkg/...`, triple-slash `package:///foo.stl`, and relative paths.
fn urdf_mesh_rel_candidates(raw: &str) -> (Option<PathBuf>, Vec<String>) {
    let trimmed = raw.trim().trim_matches('\r');
    let cleaned = if let Some(after) = trimmed.strip_prefix("file://") {
        after.trim()
    } else {
        trimmed
    };
    if cleaned.is_empty() {
        return (None, Vec::new());
    }

    let mut abs_cand: Option<PathBuf> = None;
    let mut rels: Vec<String> = Vec::new();
    let mut push_unique = |s: String| {
        if !s.is_empty() && !rels.iter().any(|existing| existing == &s) {
            rels.push(s);
        }
    };

    if let Some(rest) = cleaned.strip_prefix("package://") {
        let after = rest.trim_start_matches('/');
        if !after.is_empty() {
            push_unique(after.to_string());
            if let Some((_, tail)) = after.split_once('/') {
                let tail = tail.trim_start_matches('/');
                if !tail.is_empty() {
                    push_unique(tail.to_string());
                    push_unique(format!("assets/{tail}"));
                    push_unique(format!("meshes/{tail}"));
                }
            }
            push_unique(format!("assets/{after}"));
            push_unique(format!("meshes/{after}"));
        }
    } else {
        let p = Path::new(cleaned);
        if p.is_absolute() {
            abs_cand = Some(p.to_path_buf());
        } else {
            let rel = cleaned.strip_prefix("./").unwrap_or(cleaned);
            push_unique(rel.to_string());
            push_unique(format!("assets/{rel}"));
            push_unique(format!("meshes/{rel}"));
        }
    }
    (abs_cand, rels)
}

/// Preserve the source XML and URI in the source digest, even for absolute
/// filenames. The separate URI directory distinguishes identical basenames.
pub(crate) fn archived_absolute(raw: &str) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let (absolute, _) = urdf_mesh_rel_candidates(raw);
    let path = absolute?;
    let key = format!("{:x}", Sha256::digest(raw.as_bytes()));
    Some(
        Path::new("solid-absolute")
            .join(key)
            .join(path.file_name()?),
    )
}

// Both a principal assembly and a supplementary assembly live under a
// content-addressed project directory. Resolve their dependencies only
// within that directory. A deleted asset cannot fall back to a live copy.
fn source_archive_root(dir: &Path) -> Option<&Path> {
    dir.ancestors().find(|root| {
        let hash = root.file_name().and_then(|s| s.to_str()).unwrap_or("");
        hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && root
                .parent()
                .is_some_and(|p| p.ends_with("01_brief") || p.ends_with("01_brief/references"))
    })
}

/// Resolve URDF mesh and texture names in the same context used for import,
/// archival, hashing and handoff.
pub fn resolve_urdf_mesh_local(urdf_dir: &Path, raw: &str) -> Option<PathBuf> {
    let (abs_cand, rels) = urdf_mesh_rel_candidates(raw);
    let archive = source_archive_root(urdf_dir);
    let find = |path: &Path| {
        let file = find_file_case_insensitive(path)?;
        if let Some(root) = archive {
            if !file
                .canonicalize()
                .ok()?
                .starts_with(root.canonicalize().ok()?)
            {
                return None;
            }
        }
        Some(file)
    };
    if let Some(abs) = abs_cand {
        if archive.is_some() {
            return find(&urdf_dir.join(archived_absolute(raw)?));
        }
        return find(&abs);
    }
    for rel in &rels {
        // Resolve standard ROS package layout (`<pkg>/urdf/robot.urdf` -> `../meshes/...`)
        // lexically against `urdf_dir.parent()` so no `..` component leaks into the resolved path.
        if let Some(tail) = rel.strip_prefix("../") {
            if let Some(parent) = urdf_dir.parent() {
                if let Some(found) = find(&parent.join(tail)) {
                    return Some(found);
                }
            }
        }
    }
    for root in std::iter::once(urdf_dir).chain(urdf_dir.parent()) {
        for rel in &rels {
            if let Some(found) = find(&root.join(rel)) {
                return Some(found);
            }
        }
    }
    None
}
