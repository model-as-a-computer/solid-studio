//! Optional, content-addressed source bodies for mesh imports. Preserve only
//! the isolated, re-opened solid. A filename, part order, bounding box or
//! volume match is insufficient to identify a component.
use serde::{Deserialize, Serialize};
use solid_geometry::{dfm, step, Triangle};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub design_sha256: String,
    pub step_sha256: String,
    pub document_sha256: String,
    pub entity: Option<u64>,
    pub instance_path: Vec<u64>,
}

pub type Links = BTreeMap<String, Link>;

use crate::references::storage::{checked, digest_ok, hash, install};

impl Link {
    pub fn relative(&self) -> Result<PathBuf, String> {
        if ![&self.step_sha256, &self.design_sha256, &self.document_sha256]
            .into_iter()
            .all(|s| digest_ok(s))
        {
            return Err("关联 STEP 的版本标识无效".into());
        }
        Ok(Path::new("01_brief")
            .join("linked")
            .join(format!("{}.step", self.step_sha256)))
    }
    fn cache(&self) -> Result<PathBuf, String> {
        Ok(solid_domain::resolve_solidworks_home()
            .join("out/step_cache/links")
            .join(self.relative()?.file_name().ok_or("缺少引用名")?))
    }
    pub fn cached(&self) -> Result<PathBuf, String> {
        let path = self.cache()?;
        checked(&path, &self.step_sha256)?;
        Ok(path)
    }
    pub fn archive(&self, target: &Path) -> Result<(), String> {
        install(&self.cached()?, target, &self.step_sha256)
    }
    pub fn restore(&self, project: &Path) -> Result<(), String> {
        let relative = self.relative()?;
        let file = project.join(relative);
        if !file
            .canonicalize()
            .is_ok_and(|p| project.canonicalize().is_ok_and(|r| p.starts_with(r)))
        {
            return Err("关联 STEP 缺失或不在工程中".into());
        }
        install(&file, &self.cache()?, &self.step_sha256)
    }
}

/// Work in assembly millimetres. Never silently move, rotate or re-scale a
/// replacement solid to force it to match the current manufacturing frame.
pub fn select(source: &Path, mesh: &[Triangle], bin: &Path, cache: &Path) -> Result<Link, String> {
    if !source
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("step") || s.eq_ignore_ascii_case("stp"))
    {
        return Err("请选择 .step 或 .stp 文件".into());
    }
    let document_sha256 = hash(source)?;
    let model = step::tessellate(bin, source, cache, step::DEFAULT_DEFLECTION)?;
    let triangles = mesh
        .iter()
        .map(|t| t.map(|p| p.map(f64::from)))
        .collect::<Vec<_>>();
    let mut matched = None;
    for body in &model.manifest.parts {
        let (Some(file), Some(sha)) = (&body.brep_path, &body.brep_sha256) else {
            continue;
        };
        if !body.brep_valid {
            continue;
        }
        let bytes = fs::read(&body.stl_path).map_err(|e| e.to_string())?;
        let decoded = crate::assembly::parse_stl_triangles(&bytes).map_err(|e| e.to_string())?;
        if !step::equivalent_surfaces(&triangles, &decoded) {
            continue;
        }
        if matched.is_some() {
            return Err("有多个重合的 STEP 实体，请选择单件文件".into());
        }
        let link = Link {
            design_sha256: dfm::digest(mesh),
            step_sha256: sha.clone(),
            document_sha256: document_sha256.clone(),
            entity: body.step_entity,
            instance_path: body.step_instance_path.clone(),
        };
        matched = Some((link, PathBuf::from(file)));
    }
    let (link, isolated) = matched.ok_or("未找到匹配的独立 STEP 实体，请核对零件边界、单位和装配坐标")?;
    if hash(source)? != document_sha256 {
        return Err("源文件在读取时已更改".into());
    }
    install(&isolated, &link.cache()?, &link.step_sha256)?;
    Ok(link)
}
