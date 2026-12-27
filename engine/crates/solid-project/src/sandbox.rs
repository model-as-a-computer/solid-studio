//! Strict project-root filesystem sandboxing & crash-safe atomic file persistence.
//! Check the resolved path and replace the destination with synced bytes.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct SandboxPath {
    pub canonical_root: PathBuf,
    pub rel_posix: String,
    pub abs_path: PathBuf,
}

/// Normalize and strictly validate that `rel_path` stays inside `project_root` without
/// `..`, absolute roots, null bytes, or symlink escapes.
pub fn resolve_sandboxed_path(project_root: &Path, rel_path: &str) -> Result<SandboxPath, String> {
    if rel_path.is_empty() {
        return Err("sandbox_violation: relative path cannot be empty".into());
    }
    if rel_path.contains('\0') {
        return Err("sandbox_violation: null byte in path".into());
    }
    if rel_path.starts_with('/') || rel_path.starts_with('\\') {
        return Err(format!(
            "sandbox_violation: absolute path '{}' is forbidden inside project sandbox",
            rel_path
        ));
    }
    // Reject Windows drive prefix style too
    if rel_path.len() >= 2 && rel_path.as_bytes()[1] == b':' {
        return Err(format!(
            "sandbox_violation: drive-qualified path '{}' is forbidden",
            rel_path
        ));
    }

    let normalized = rel_path.replace('\\', "/");
    solid_domain::storage::check_directory(project_root)?;
    let canonical_root = fs::canonicalize(project_root)
        .map_err(|e| format!("sandbox_error: cannot canonicalize project root: {}", e))?;

    let mut clean_parts: Vec<String> = Vec::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(os) => {
                let s = os.to_string_lossy().to_string();
                if s.is_empty() || s == "." || s == ".." {
                    return Err(format!("sandbox_violation: invalid path segment '{}'", s));
                }
                clean_parts.push(s);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "sandbox_violation: path traversal '{}' is forbidden outside project root",
                    rel_path
                ));
            }
        }
    }

    if clean_parts.is_empty() {
        return Err("sandbox_violation: path resolves to project root itself".into());
    }

    let cur =
        solid_domain::storage::checked_child(&canonical_root, Path::new(&clean_parts.join("/")))
            .map_err(|e| format!("sandbox_violation: {e}"))?;
    Ok(SandboxPath {
        canonical_root,
        rel_posix: clean_parts.join("/"),
        abs_path: cur,
    })
}

/// Validate a sandboxed directory (allowing empty string = project root).
pub fn resolve_sandboxed_dir(project_root: &Path, rel_dir: &str) -> Result<PathBuf, String> {
    let trimmed = rel_dir.trim();
    solid_domain::storage::check_directory(project_root)?;
    if trimmed.is_empty() || trimmed == "." {
        return fs::canonicalize(project_root)
            .map_err(|e| format!("sandbox_error: cannot canonicalize project root: {}", e));
    }
    Ok(resolve_sandboxed_path(project_root, trimmed)?.abs_path)
}

/// Crash-safe atomic write (`temp file in same dir -> flush/sync -> rename`).
pub fn atomic_write_bytes(target: &Path, bytes: &[u8]) -> Result<(), String> {
    solid_domain::storage::atomic_write(target, bytes)
        .map_err(|e| format!("Failed to replace {}: {e}", target.display()))
}

pub(crate) use solid_domain::storage::lock_project;

fn backup(target: &Path) -> Result<Option<PathBuf>, String> {
    let parent = target.parent().ok_or("No parent for project entry")?;
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let backup = parent.join(format!(".solid.rollback.{}.{}", std::process::id(), seq));
    let replaced = match fs::symlink_metadata(target) {
        Ok(meta) if meta.is_file() => {
            if fs::hard_link(target, &backup).is_err() {
                let mut source = File::open(target).map_err(|e| e.to_string())?;
                let mut copy = File::create_new(&backup).map_err(|e| e.to_string())?;
                if let Err(e) = std::io::copy(&mut source, &mut copy)
                    .and_then(|_| copy.set_permissions(meta.permissions()))
                    .and_then(|_| copy.sync_all())
                {
                    let _ = fs::remove_file(&backup);
                    return Err(format!("Could not stage project backup: {e}"));
                }
            }
            true
        }
        Ok(_) => {
            return Err(format!(
                "Expected a regular project file at {}",
                target.display()
            ))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e.to_string()),
    };
    Ok(replaced.then_some(backup))
}

/// Only publish the in-memory manifest after both the file and its audit
/// receipt have succeeded. Keep a sibling backup for failed receipts. A hard
/// link costs no extra copy even for large fields, with a portable fallback.
pub(crate) fn write_with_receipt(
    target: &Path,
    bytes: &[u8],
    receipt: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let prior = backup(target)?;
    let replaced = prior.is_some();
    let backup = prior.unwrap_or_default();
    let result = atomic_write_bytes(target, bytes);
    if result.is_ok() {
        if let Err(reason) = receipt() {
            let restored = if replaced {
                fs::rename(&backup, target)
            } else {
                fs::remove_file(target)
            };
            return match restored {
                Ok(()) => Err(reason),
                Err(e) => Err(format!(
                    "{reason}. Failed to restore {}: {e}. Check {}",
                    target.display(),
                    backup.display()
                )),
            };
        }
    }
    if replaced {
        let _ = fs::remove_file(&backup);
    }
    result
}

/// Append one newline-delimited JSON audit entry to `agent_log/audit.jsonl`.
pub fn append_audit_line(project_root: &Path, json_line: &str) -> Result<(), String> {
    let log_dir = project_root.join("agent_log");
    for path in [&log_dir, &log_dir.join("audit.jsonl")] {
        if path.is_symlink() {
            return Err(format!("Linked audit path at {}", path.display()));
        }
    }
    fs::create_dir_all(&log_dir).map_err(|e| e.to_string())?;
    let log_file = log_dir.join("audit.jsonl");
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_file)
        .map_err(|e| format!("Failed opening audit log {}: {}", log_file.display(), e))?;
    writeln!(f, "{}", json_line).map_err(|e| e.to_string())?;
    f.flush().map_err(|e| e.to_string())
}

/// Sanitize a human project display name into a safe `<SafeName>.solidproj` folder stem.
pub fn sanitize_project_stem(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else if (ch.is_whitespace() || ch == '/' || ch == '.' || ch == '·')
            && !out.ends_with('_')
            && !out.is_empty()
        {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "Untitled_Project".to_string()
    } else {
        trimmed
    }
}

/// Reject self-copy before any directory is created. Resolve the deepest
/// existing ancestor as a missing child can also be inside the source.
pub(crate) fn separate_destination(src: &Path, dest: &Path) -> Result<(), String> {
    let root = fs::canonicalize(src).map_err(|e| e.to_string())?;
    let absolute = std::env::current_dir()
        .map_err(|e| e.to_string())?
        .join(dest);
    if absolute
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err("Parent segments are not permitted in a branch destination".into());
    }
    for parent in absolute.ancestors() {
        match parent.symlink_metadata() {
            Ok(meta) => {
                if !meta.is_dir()
                    || fs::canonicalize(parent)
                        .map_err(|e| e.to_string())?
                        .starts_with(&root)
                {
                    return Err("Choose a new directory outside the source project".into());
                }
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

/// Keep rollback copies until the authoritative manifest and its receipt
/// succeed. An ordinary I/O failure must preserve the previous revision.
#[derive(Default)]
pub(crate) struct FileBatch {
    saved: Vec<(PathBuf, Option<PathBuf>)>,
}
impl FileBatch {
    pub fn put(&mut self, target: &Path, bytes: &[u8]) -> Result<(), String> {
        let prior = backup(target)?;
        self.saved.push((target.to_owned(), prior));
        atomic_write_bytes(target, bytes)
    }
    pub fn commit(mut self) {
        for (_, path) in self.saved.drain(..) {
            if let Some(p) = path {
                let _ = fs::remove_file(p);
            }
        }
    }
}
impl Drop for FileBatch {
    fn drop(&mut self) {
        for (target, prior) in self.saved.drain(..).rev() {
            match prior {
                Some(p) => {
                    let _ = fs::rename(p, target);
                }
                None => {
                    let _ = fs::remove_file(target);
                }
            }
        }
    }
}
