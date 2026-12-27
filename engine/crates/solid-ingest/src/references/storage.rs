//! Copy only verified, regular files into immutable per-content locations.
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

pub(crate) fn hash(file: &Path) -> Result<String, String> {
    crate::sha256_file(file)
        .map(|(_, sha)| sha)
        .map_err(|e| e.to_string())
}

pub(crate) fn digest_ok(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(crate) fn checked(file: &Path, sha: &str) -> Result<(), String> {
    if !fs::symlink_metadata(file).is_ok_and(|m| m.is_file()) || hash(file)? != sha {
        return Err(format!("引用文件缺失或发生变化 · {}", file.display()));
    }
    Ok(())
}

/// Staging is in the destination directory, so linking a complete, verified
/// file is atomic. A concurrent identical import is harmless.
pub(crate) fn install(source: &Path, target: &Path, sha: &str) -> Result<(), String> {
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    checked(source, sha)?;
    if target.exists() {
        return checked(target, sha);
    }
    let dir = target.parent().ok_or("文件路径无效")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let temp = dir.join(format!(
        ".source-{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let mut output = fs::File::create_new(&temp).map_err(|e| e.to_string())?;
    let written = (|| {
        let mut input = fs::File::open(source).map_err(|e| e.to_string())?;
        std::io::copy(&mut input, &mut output)
            .and_then(|_| output.sync_all())
            .map_err(|e| e.to_string())?;
        checked(&temp, sha)?;
        match fs::hard_link(&temp, target) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => checked(target, sha),
            Err(e) => Err(e.to_string()),
        }
    })();
    let _ = fs::remove_file(temp);
    written
}
