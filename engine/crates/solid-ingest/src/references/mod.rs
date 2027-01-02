//! An older CAD assembly or supplier list is evidence for comparison only.
//! It never changes the production graph, purchases or approved dimensions.
pub(crate) mod storage;
pub mod matching;
mod workbook;
use crate::assembly;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
};
use storage::{checked, digest_ok, install};

/// Preserve the directory structure needed for the URDF's relative URLs.
pub struct SourceSet {
    pub source: PathBuf,
    pub files: BTreeMap<PathBuf, (PathBuf, String)>,
}

impl SourceSet {
    pub fn collect(path: &Path, prefix: &Path) -> std::result::Result<Self, String> {
        let src = fs::canonicalize(path).map_err(|e| e.to_string())?;
        let urdf = src
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("urdf") || e.eq_ignore_ascii_case("xml"));
        let refs = if urdf {
            crate::assembly::referenced_files(&src).map_err(|e| e.to_string())?
        } else {
            vec![]
        };
        let mut common = src.parent().ok_or("Source parent missing")?;
        // A directory source is exactly the ordered, direct STL members
        // used for ingestion and hashing. Never copy unrelated neighbours.
        let mut paths = if src.is_dir() {
            let members = assembly::stl_files(&src).map_err(|e| e.to_string())?;
            if members.is_empty() {
                return Err("No STL files in source directory".into());
            }
            members
        } else {
            vec![src.clone()]
        };
        let mut absolute = Vec::new();
        for (uri, asset) in refs {
            let file = fs::canonicalize(asset).map_err(|e| e.to_string())?;
            if let Some(local) = assembly::archived_absolute(&uri) {
                absolute.push((local, file));
                continue;
            }
            while !file.starts_with(common) {
                common = common.parent().ok_or("No common source root")?;
            }
            paths.push(file);
        }
        let rel = |file: &Path| prefix.join(file.strip_prefix(common).expect("checked common root"));
        let mut files = BTreeMap::new();
        for file in paths {
            let sha = crate::sha256_file(&file).map_err(|e| e.to_string())?.1;
            files.insert(rel(&file), (file, sha));
        }
        let source = rel(&src);
        for (local, file) in absolute {
            let sha = crate::sha256_file(&file).map_err(|e| e.to_string())?.1;
            let target = source.parent().ok_or("Missing URDF parent")?.join(local);
            if files.insert(target, (file, sha)).is_some() {
                return Err("Conflicting archived URDF asset paths".into());
            }
        }
        Ok(Self { source, files })
    }
}

/// Workbook entries keep the source row. No material substitution or joining
/// by similarity is performed, even for a plausible historical part name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub urdf_link: String,
    /// Keep blank cells distinct from explicit zero use in a variant.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub quantities: BTreeMap<String, Option<u32>>,
    pub origin: String,
    pub quantity: Option<u32>,
    pub material: String,
    pub comment: String,
    pub geometry_sha256: Option<String>,
    pub attention: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    pub source: PathBuf,
    pub files: BTreeMap<PathBuf, String>,
    pub rows: Vec<Row>,
    pub sheets: Vec<String>,
    pub digest: String,
}

fn extension(file: &Path) -> String {
    file.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

pub fn supports(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "step" | "stp" | "3mf" | "urdf" | "xls" | "xlsx"
    )
}

pub fn spreadsheet(path: &Path) -> bool {
    matches!(extension(path).as_str(), "xls" | "xlsx")
}

fn cache() -> PathBuf {
    solid_domain::resolve_solidworks_home().join("out/brief_cache")
}

impl Reference {
    pub fn label(&self) -> String {
        self.source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    pub fn relative(&self) -> PathBuf {
        Path::new("01_brief/references").join(&self.digest)
    }

    fn identity(&self) -> Result<String, String> {
        use sha2::{Digest, Sha256};
        let bytes = serde_json::to_vec(&(&self.source, &self.files)).map_err(|e| e.to_string())?;
        Ok(format!("{:x}", Sha256::digest(bytes)))
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.files.contains_key(&self.source)
            || !supports(&self.source)
            || self.digest != self.identity()?
            || !digest_ok(&self.digest)
            || self.files.iter().any(|(rel, sha)| {
                rel.as_os_str().is_empty()
                    || rel.components().any(|c| !matches!(c, Component::Normal(_)))
                    || !digest_ok(sha)
            })
        {
            return Err("参考文件路径或版本标识无效".into());
        }
        Ok(())
    }

    pub fn restore(&self, root: &Path) -> Result<(), String> {
        self.validate()?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        for (relative, sha) in &self.files {
            let original = root.join(self.relative()).join(relative);
            if !original.canonicalize().is_ok_and(|p| p == original) {
                return Err(format!("参考资料缺失或路径已变更 · {}", relative.display()));
            }
            install(&original, &cache().join(sha), sha)?;
        }
        Ok(())
    }

    // ProjectManager resolves each output with its normal sandbox mapper.
    pub fn archive_files(&self) -> Result<Vec<(PathBuf, PathBuf, String)>, String> {
        self.validate()?;
        let mut files = Vec::new();
        for (relative, sha) in &self.files {
            let file = cache().join(sha);
            checked(&file, sha)?;
            files.push((file, self.relative().join(relative), sha.clone()));
        }
        Ok(files)
    }

    pub fn collect(input: &Path) -> Result<Self, String> {
        if !supports(input) || !input.is_file() {
            return Err("请选择 XLS、XLSX、STEP / STP、3MF 或 URDF 参考文件".into());
        }
        let set = SourceSet::collect(input, Path::new(""))?;
        let mut reference = Self {
            source: set.source,
            files: BTreeMap::new(),
            sheets: vec![],
            rows: vec![],
            digest: String::new(),
        };
        for (rel, (src, sha)) in &set.files {
            install(src, &cache().join(sha), sha)?;
            reference.files.insert(rel.clone(), sha.clone());
        }
        reference.digest = reference.identity()?;
        reference.validate()?;
        if spreadsheet(input) {
            let ext = extension(input);
            let stored = cache().join(&reference.files[&reference.source]);
            let (rows, sheets) = std::panic::catch_unwind(|| workbook::read(&stored, &ext))
                .map_err(|_| "无法读取损坏的工作簿")??;
            reference.rows = rows;
            reference.sheets = sheets;
        } else {
            let (_, _, parts) = assembly::read_cad_geometry(input, &cache()).map_err(|e| e.to_string())?;
            for part in parts {
                let m = assembly::compute_part_metrics(&part.triangles_mm, &part.part_id, "");
                let [x, y, z] = m.bbox_size_mm;
                let caution = if !m.is_watertight {
                    "开口边界，需检查"
                } else if m.is_thin_shell {
                    "薄壳候选，需复核"
                } else {
                    "封闭网格"
                };
                reference.rows.push(Row {
                    name: part.part_id,
                    description: part.display_name,
                    urdf_link: String::new(),
                    quantities: BTreeMap::new(),
                    origin: part.parent_id.unwrap_or_else(|| "根节点".into()),
                    quantity: Some(1),
                    material: String::new(),
                    comment: format!("{x:.2} × {y:.2} × {z:.2} mm · {caution}"),
                    attention: !m.is_watertight || m.is_thin_shell,
                    geometry_sha256: m.geometry_sha256,
                });
            }
            for (path, sha) in set.files.values() {
                checked(path, sha)?;
            }
        }
        if reference.rows.is_empty() {
            return Err("参考资料没有可核对的记录".into());
        }
        Ok(reference)
    }
}

pub fn validate_set(items: &[Reference]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for reference in items {
        reference.validate()?;
        if !ids.insert(&reference.digest) {
            return Err(format!("已包含相同资料 · {}", reference.label()));
        }
    }
    Ok(())
}

pub fn export_file(source: &Path, target: &Path, sha: &str) -> Result<(), String> {
    install(source, target, sha)
}
