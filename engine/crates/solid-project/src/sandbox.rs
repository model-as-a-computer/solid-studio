//! Strict project-root filesystem sandboxing & crash-safe atomic file persistence.
//! Check the resolved path and replace the destination with synced bytes.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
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
            // A crash while a hard-link backup was live would leave the
            // original with multiple names, which fails project validation.
            let mut source = File::open(target).map_err(|e| e.to_string())?;
            let mut copy = File::create_new(&backup).map_err(|e| e.to_string())?;
            if let Err(e) = std::io::copy(&mut source, &mut copy)
                .and_then(|_| copy.set_permissions(meta.permissions()))
                .and_then(|_| copy.sync_all())
            {
                let _ = fs::remove_file(&backup);
                return Err(format!("Could not stage project backup: {e}"));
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
/// receipt have succeeded. Keep a private sibling copy for failed receipts.
pub(crate) fn write_with_receipt(
    target: &Path,
    bytes: &[u8],
    receipt: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    replace_with_receipt(target, || atomic_write_bytes(target, bytes), |_| receipt())
}

pub(crate) fn copy_with_receipt(
    source: &Path,
    target: &Path,
    receipt: impl FnOnce(&(u64, String)) -> Result<(), String>,
) -> Result<(u64, String), String> {
    replace_with_receipt(
        target,
        || {
            let mut input = File::open(source).map_err(|e| e.to_string())?;
            solid_domain::storage::atomic_write_with(target, |file| {
                stream_file(&mut input, |bytes| file.write_all(bytes))
            })
            .map_err(|e| e.to_string())
        },
        receipt,
    )
}

pub(crate) fn stream_file(
    file: &mut File,
    mut consume: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> std::io::Result<(u64, String)> {
    use sha2::{Digest, Sha256};
    let mut buf = [0; 64 * 1024];
    let mut hasher = Sha256::new();
    let mut size = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        consume(&buf[..n])?;
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok((size, solid_ingest::hex_encode(&hasher.finalize())))
}

fn replace_with_receipt<T>(
    target: &Path,
    replace: impl FnOnce() -> Result<T, String>,
    receipt: impl FnOnce(&T) -> Result<(), String>,
) -> Result<T, String> {
    let prior = backup(target)?;
    let replaced = prior.is_some();
    let backup = prior.unwrap_or_default();
    let result = replace();
    if let Ok(value) = &result {
        if let Err(reason) = receipt(value) {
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

/// The project lock covers the existence check, rename and receipt.
pub(crate) fn rename_with_receipt(
    source: &Path,
    target: &Path,
    receipt: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if target.try_exists().map_err(|e| e.to_string())? {
        return Err(format!("Destination already exists: {}", target.display()));
    }
    fs::create_dir_all(target.parent().ok_or("Missing parent directory")?)
        .map_err(|e| e.to_string())?;
    fs::rename(source, target).map_err(|e| e.to_string())?;
    if let Err(reason) = receipt() {
        fs::rename(target, source).map_err(|e| {
            format!(
                "{reason}. Could not restore {} from {}: {e}",
                source.display(),
                target.display()
            )
        })?;
        return Err(reason);
    }
    Ok(())
}

/// Append one newline-delimited JSON audit entry to `agent_log/audit.jsonl`.
pub fn append_audit_line(project_root: &Path, json_line: &str) -> Result<(), String> {
    fs::create_dir_all(project_root).map_err(|e| e.to_string())?;
    let log_file =
        solid_domain::storage::checked_child(project_root, Path::new("agent_log/audit.jsonl"))?;
    fs::create_dir_all(project_root.join("agent_log")).map_err(|e| e.to_string())?;
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_file)
        .map_err(|e| format!("Failed opening audit log {}: {}", log_file.display(), e))?;
    let line = format!("{json_line}\n");
    f.write_all(line.as_bytes())
        .and_then(|()| f.sync_data())
        .map_err(|e| e.to_string())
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
    /// Install a new immutable, content-addressed attachment. Existing files
    /// are verified by the caller and never replaced with different content.
    pub fn install(&mut self, source: &Path, target: &Path) -> Result<(), String> {
        if target.try_exists().map_err(|e| e.to_string())? {
            return Ok(());
        }
        let mut file = File::open(source).map_err(|e| e.to_string())?;
        solid_domain::storage::atomic_write_with(target, |out| std::io::copy(&mut file, out))
            .map_err(|e| e.to_string())?;
        self.saved.push((target.to_owned(), None));
        Ok(())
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

pub(super) fn create_layout(root: &Path) -> Result<(), String> {
    for name in
        super::STAGE_DIRS
            .into_iter()
            .chain(["03_adapt", "snapshots", "agent_log", ".trash"])
    {
        fs::create_dir_all(root.join(name)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Keep new projects and branches private until their final manifest, inputs,
/// snapshots and receipts agree. The staged bundle keeps the intended filename.
pub(super) fn publish_directory<T>(
    destination: &Path,
    build: impl FnOnce(&Path, &Path) -> super::Result<T>,
) -> super::Result<T> {
    use super::ProjectError;
    let io = |e: std::io::Error| ProjectError::Io(e.to_string());
    let name = destination
        .file_name()
        .ok_or_else(|| ProjectError::InvalidProject("Missing project name".into()))?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(io)?;
    let parent = fs::canonicalize(parent).map_err(io)?;
    let target = parent.join(name);
    let conflict = || ProjectError::DestExists(target.display().to_string());
    match fs::symlink_metadata(&target) {
        Ok(_) => return Err(conflict()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(io(e)),
    }
    let outer = parent.join(format!(".stage-{}", super::fresh_project_id("project")));
    fs::create_dir(&outer).map_err(io)?;
    let stage = outer.join(name);
    let result = (|| {
        fs::create_dir(&stage).map_err(io)?;
        let built = build(&stage, &target)?;
        // On Unix reserve the target with mkdir so concurrent publication
        // cannot replace even an empty directory supplied by another user.
        #[cfg(unix)]
        fs::create_dir(&target).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                conflict()
            } else {
                io(e)
            }
        })?;
        if let Err(e) = fs::rename(&stage, &target) {
            #[cfg(unix)]
            let _ = fs::remove_dir(&target);
            return Err(io(e));
        }
        Ok(built)
    })();
    let _ = fs::remove_dir_all(outer);
    result
}
