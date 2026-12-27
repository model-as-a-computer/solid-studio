//! Make a portable copy of a verified release. The archive and its unpacked
//! inventory are siblings in the same staged directory and are published
//! together. Reopen every entry before returning its digest.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs::File, io::BufWriter, path::Path};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

pub(crate) fn write(
    input: &Path,
    output: &Path,
    files: &[Value],
    manifest_hash: &str,
) -> Result<String, String> {
    let mut entries = BTreeMap::from([("manifest.json", manifest_hash)]);
    for f in files {
        let name = f["relative_path"].as_str().ok_or("缺少文件名")?;
        if entries
            .insert(name, f["sha256"].as_str().ok_or("缺少摘要")?)
            .is_some()
        {
            return Err("ZIP 清单包含重复名称".into());
        }
    }
    let err = |e: std::io::Error| e.to_string();
    let mut zip = ZipWriter::new(BufWriter::new(File::create_new(output).map_err(err)?));
    for path in entries.keys() {
        let mut src = File::open(input.join(path)).map_err(err)?;
        let size = src.metadata().map_err(err)?.len();
        let stored = path.ends_with(".3mf") || path.ends_with(".ctb") || path.ends_with(".pdf");
        let method = if stored {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let options = SimpleFileOptions::default()
            .compression_method(method)
            .large_file(size > u32::MAX as u64);
        zip.start_file(*path, options).map_err(|e| e.to_string())?;
        std::io::copy(&mut src, &mut zip).map_err(err)?;
    }
    zip.finish()
        .map_err(|e| e.to_string())?
        .into_inner()
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(err)?;
    let mut read = ZipArchive::new(File::open(output).map_err(err)?).map_err(|e| e.to_string())?;
    if read.len() != entries.len() {
        return Err("ZIP 文件数量不符".into());
    }
    for (path, expected) in entries {
        let mut file = read.by_name(path).map_err(|e| e.to_string())?;
        let mut h = Sha256::new();
        let size = std::io::copy(&mut file, &mut h).map_err(err)?;
        if size != file.size() || format!("{:x}", h.finalize()) != expected {
            return Err(format!("ZIP 内容与清单不符 · {path}"));
        }
    }
    crate::cad_loader::file_digest(output)
}
