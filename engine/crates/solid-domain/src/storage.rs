//! Shared storage rules for the desktop, engine and document service.
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Read at most one byte beyond the limit so a valid prefix cannot hide
/// trailing data. This also works on a live decompression stream.
pub fn read_capped(source: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    source
        .take(limit.saturating_add(1))
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > limit {
        return Err(format!("Input exceeds the {limit} byte limit"));
    }
    Ok(data)
}

#[test]
fn capped_input_rejects_a_valid_prefix_with_extra_data() {
    assert_eq!(read_capped(&b"{}"[..], 2).unwrap(), b"{}");
    assert!(read_capped(&b"{} "[..], 2).is_err());
}

pub fn sha256_file(path: &Path) -> io::Result<(u64, String)> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let bytes = io::copy(&mut file, &mut digest)?;
    Ok((bytes, format!("{:x}", digest.finalize())))
}

/// Publish complete bytes under one name. Concurrent writers never share a
/// temporary file, even when a cache key or process ID is identical.
pub fn atomic_write(target: &Path, bytes: &[u8]) -> io::Result<()> {
    atomic_write_with(target, |file| file.write_all(bytes))
}

/// Allow CAD bundles to be copied and hashed in one pass without holding
/// the full source or destination in memory.
pub fn atomic_write_with<T>(
    target: &Path,
    write: impl FnOnce(&mut File) -> io::Result<T>,
) -> io::Result<T> {
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Expected file path"))?;
    fs::create_dir_all(parent)?;
    let (temp, mut file) = loop {
        let name = format!(
            ".solid.tmp.{}.{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        );
        let path = parent.join(name);
        match File::create_new(&path) {
            Ok(f) => break (path, f),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = write(&mut file).and_then(|value| file.sync_all().map(|()| value));
    drop(file);
    result
        .and_then(|value| fs::rename(&temp, target).map(|()| value))
        .map_err(|e| {
            let _ = fs::remove_file(&temp);
            e
        })
}

fn normal_entry(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        } // reparse point
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // A file shared with a second name cannot be treated as private
        // project data or safely opened for in-place generation.
        if meta.is_file() && meta.nlink() > 1 {
            return false;
        }
    }
    meta.is_dir() || meta.is_file()
}

pub fn check_directory(dir: &Path) -> Result<(), String> {
    let kind = dir
        .symlink_metadata()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    if !kind.is_dir() || !normal_entry(&kind) {
        return Err(format!("Expected a regular directory at {}", dir.display()));
    }
    Ok(())
}

/// Check existing ancestors without dereferencing links (including broken ones).
/// New leaves are permitted for exports. Unknown metadata fails closed.
pub fn checked_child(root: &Path, rel: &Path) -> Result<PathBuf, String> {
    check_directory(root)?;
    let mut cursor = root.to_owned();
    for part in rel.components() {
        let Component::Normal(name) = part else {
            return Err(format!("Invalid relative path {}", rel.display()));
        };
        let s = name.to_str().ok_or("Path is not UTF-8")?;
        if s.ends_with([' ', '.'])
            || s.contains([':', '\\', '\0'])
            || s.chars().any(char::is_control)
        {
            return Err(format!("Invalid path component {s:?}"));
        }
        cursor.push(name);
        match cursor.symlink_metadata() {
            Ok(m) if !normal_entry(&m) => {
                return Err(format!("Linked or special entry {}", cursor.display()))
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Cannot check {}: {e}", cursor.display())),
        }
    }
    Ok(cursor)
}

/// Reject links anywhere in a project, including ignored directories and
/// absent link targets. Iterative traversal keeps untrusted nesting off the stack.
pub fn check_tree(root: &Path) -> Result<(), String> {
    visit_files(root, |_| Ok(()))
}

pub(crate) fn visit_files(
    root: &Path,
    mut visit: impl FnMut(PathBuf) -> Result<(), String>,
) -> Result<(), String> {
    check_directory(root)?;
    let mut pending = vec![(root.to_owned(), 0)];
    while let Some((dir, depth)) = pending.pop() {
        if depth > 128 {
            return Err("Directory nesting exceeds 128 levels".into());
        }
        for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let p = entry.map_err(|e| e.to_string())?.path();
            let meta = p.symlink_metadata().map_err(|e| e.to_string())?;
            if !normal_entry(&meta) {
                return Err(format!("Linked or special entry {}", p.display()));
            }
            if meta.is_dir() {
                pending.push((p, depth + 1));
            } else {
                visit(p)?;
            }
        }
    }
    Ok(())
}

/// Exact external inputs selected by the desktop, delivered to its private
/// child outside the JSON-RPC channel. Standalone callers have no grants.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct DocumentScope {
    pub source: Option<PathBuf>,
    pub project: Option<PathBuf>,
    pub destination: Option<PathBuf>,
}

/// Locks are released by the OS even when the process terminates mid-save.
/// On Unix the directory is a stable inode across project.json replacements.
/// This also permits branching from a read-only source without writing a marker.
#[derive(Debug)]
pub struct ProjectLock {
    _primary: File,
    #[cfg(unix)]
    _legacy: Option<File>,
}

pub fn lock_project(root: &Path) -> Result<ProjectLock, String> {
    let path = checked_child(root, Path::new(".studio-saving"))?;
    let reserve = |result: io::Result<File>| {
        let file = result.map_err(|e| format!("Cannot open project lock: {e}"))?;
        file.try_lock()
            .map_err(|e| format!("Cannot reserve project {}: {e}", root.display()))?;
        Ok::<_, String>(file)
    };
    #[cfg(unix)]
    {
        let directory = reserve(File::open(root))?;
        // Respect existing marker locks without creating a new file or
        // unlinking a marker another process may still have open.
        let marker = match File::open(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            file => Some(reserve(file)?),
        };
        Ok(ProjectLock {
            _primary: directory,
            _legacy: marker,
        })
    }
    #[cfg(not(unix))]
    {
        let marker = reserve(
            fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path),
        )?;
        Ok(ProjectLock { _primary: marker })
    }
}
