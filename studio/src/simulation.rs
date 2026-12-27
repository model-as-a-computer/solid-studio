//! Portable, local handoff from a checked revision. This copies only the
//! URDF package and its review, never a machine job or live configuration.
use super::*;
use crate::cad_loader::{digest_bytes, file_digest};
use serde_json::{json, Value};
use solid_ingest::assembly::{
    criteria::{Profile, Record, Verdict},
    motion_joints, referenced_files,
};
use std::{fs, path::Component};

pub type Reply = Receiver<Result<Prepared, String>>;

pub struct Prepared {
    dir: PathBuf,
    dest: PathBuf,
    model: PathBuf,
    revision: String,
    receipt: String,
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if !self.dir.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

fn local(from: PathBuf, dest: &Path, name: &str, file: &Value) -> Result<(), String> {
    if !Path::new(name)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
        || name.is_empty()
        || file["category"] != "assembly"
        || file["validated"] != true
    {
        return Err(format!("仿真文件无效 · {name}"));
    }
    let path = dest.join(name);
    let meta = fs::symlink_metadata(&from).map_err(|e| e.to_string())?;
    if !meta.file_type().is_file() || file["size_bytes"] != meta.len() {
        return Err(format!("文件已变更 · {name}"));
    }
    fs::create_dir_all(path.parent().ok_or("缺少仿真目录")?).map_err(|e| e.to_string())?;
    if path.exists() {
        return Err("重复仿真文件".into());
    }
    fs::copy(&from, &path).map_err(|e| e.to_string())?;
    if file["sha256"] != file_digest(&path)? {
        return Err(format!("仿真文件摘要不符 · {name}"));
    }
    Ok(())
}

fn prepare(
    target: Option<PathBuf>,
    manifest: PathBuf,
    receipt: String,
    revision: String,
    source: PathBuf,
    sha: String,
) -> Result<Prepared, String> {
    let data = fs::read(&manifest).map_err(|e| e.to_string())?;
    if digest_bytes(&data) != receipt {
        return Err("交付清单已更改，请重新生成".into());
    }
    let doc: Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    let root = manifest.parent().ok_or("缺少交付目录")?;
    if doc["revision"] != revision
        || doc["source_sha256"] != sha
        || crate::cad_loader::source_digest(&source)? != sha
    {
        return Err("源模型或交付版本已变化".into());
    }
    let parent = if let Some(path) = target {
        if !path.is_absolute() || !path.is_dir() {
            return Err("请选择已有的本地仿真目录或留空".into());
        }
        path
    } else {
        let dir = paths::out_dir().join("simulation");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        dir
    };
    let parent = parent.canonicalize().map_err(|e| e.to_string())?;
    if parent.starts_with(
        root.parent()
            .unwrap_or(root)
            .canonicalize()
            .map_err(|e| e.to_string())?,
    ) {
        return Err("请选择交付包以外的目标目录".into());
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let status = if doc["all_validated"] == true {
        "verified"
    } else {
        "inspection"
    };
    let slug = format!("{status}-{}-{}-{nonce}", solid_domain::delivery_slug(solid_domain::prefix(&revision, 16)), std::process::id());
    let mut copy = Prepared {
        dir: parent.join(format!(".stage-{slug}")),
        dest: parent.join(&slug),
        revision,
        receipt,
        model: PathBuf::new(),
    };
    // Do not construct a cleanup guard over a directory created by anyone else.
    if let Err(e) = fs::create_dir(&copy.dir) {
        copy.dir.clear();
        return Err(e.to_string());
    }
    let mut index = std::collections::BTreeMap::new();
    let mut count = 0;
    for f in doc["files"].as_array().ok_or("缺少文件清单")? {
        let path = f["relative_path"].as_str().ok_or("缺少文件名")?;
        let kind = f["format"].as_str().ok_or("缺少格式")?;
        if !matches!(kind, "URDF" | "URDF_ASSET" | "KINEMATICS" | "ACCEPTANCE") {
            continue;
        }
        let name = path.strip_prefix("07_assembly/").ok_or("仿真文件路径错误")?;
        if kind == "ACCEPTANCE" {
            if name != "acceptance.json" {
                return Err("验收报告路径错误".into());
            }
        } else if !name.starts_with("robot/") {
            return Err("机器人目录无效".into());
        }
        local(root.join(path), &copy.dir, name, f)?;
        index.insert(name, f["sha256"].clone());
        if kind == "URDF" {
            copy.model = name.into();
            count += 1;
        }
    }
    let model = copy.dir.join(&copy.model);
    let base = copy.dir.join("robot");
    if count != 1
        || !base.join("kinematics.json").is_file()
        || model.parent() != Some(base.as_path())
        || referenced_files(&model)
            .map_err(|e| e.to_string())?
            .iter()
            .any(|(uri, path)| {
                base.join(uri) != *path || !index.contains_key(format!("robot/{uri}").as_str())
            })
        || motion_joints(&model).map_err(|e| e.to_string())?
            != motion_joints(&source).map_err(|e| e.to_string())?
    {
        return Err("仿真模型回读失败，关节或资源不一致".into());
    }
    let summary = json!({"schema":1,"mode":"local_simulation_only","release_status":doc["status"],
        "inspection_only":status=="inspection","revision":copy.revision,
        "source_sha256":sha,"manifest_sha256":copy.receipt,"model":copy.model,
        "release_gates":doc["release_gates"],"files":index});
    fs::write(
        copy.dir.join("handoff.json"),
        serde_json::to_vec_pretty(&summary).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(copy)
}

impl StudioState {
    pub fn robot_source(&self) -> bool {
        self.graph
            .as_ref()
            .is_some_and(|g| g.source_format.eq_ignore_ascii_case("urdf"))
    }

    pub fn begin_handoff(&self, path: Option<PathBuf>) -> Result<Reply, String> {
        let job = self.last_delivery.as_ref().ok_or("请先生成并核对当前版本")?;
        let revision = self.engineering_fingerprint();
        if self.delivery.busy()
            || self.delivery_stale
            || !self.robot_source()
            || revision != self.exported_fingerprint
            || revision.len() != 64
            || !revision.is_ascii()
        {
            return Err("仿真模型版本已过期或正在核对".into());
        }
        let receipt = self.delivery.manifest_sha.clone();
        let manifest = job.manifest_path.clone();
        let source = PathBuf::from(&self.graph.as_ref().ok_or("模型未载入")?.source_path);
        let sha = self.workspace.source_sha256.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(prepare(path, manifest, receipt, revision, source, sha));
        });
        Ok(rx)
    }

    pub fn finish_handoff(&mut self, mut copy: Prepared) -> Result<PathBuf, String> {
        if self.delivery.busy()
            || self.delivery_stale
            || self.last_delivery.is_none()
            || copy.revision != self.exported_fingerprint
            || copy.revision != self.engineering_fingerprint()
            || copy.receipt != self.delivery.manifest_sha
            || copy.dest.exists()
        {
            return Err("设计或目标目录已变化，仿真副本未发布".into());
        }
        fs::rename(&copy.dir, &copy.dest).map_err(|e| e.to_string())?;
        copy.dir.clear();
        let result = copy.dest.join(&copy.model);
        self.push_receipt(format!("已导出本地仿真副本 · {}", result.display()));
        Ok(result)
    }

    pub fn change_criteria(&mut self, path: &Path) -> Result<(), String> {
        if self.saving() || self.delivery.busy() || self.adapting() || self.reviewing_prints() {
            return Err("工程正在提交，请稍候".into());
        }
        let source = Path::new(&self.graph.as_ref().ok_or("请先载入 URDF")?.source_path);
        let profile = Profile::read(path, source, &self.workspace.source_sha256)?;
        if Some(&profile) == self.workspace.criteria.as_ref() {
            return Ok(());
        }
        let name = format!("已应用 {} v{} · 请重新校验", profile.name, profile.version);
        self.push_undo_snapshot();
        self.workspace.criteria = Some(profile);
        self.recompute_dirty_and_stale();
        self.push_receipt(name);
        Ok(())
    }

    fn acceptance(&self) -> Option<&Record> {
        self.last_delivery
            .as_ref()
            .filter(|_| !self.delivery_stale && !self.exporting_in_progress)?
            .acceptance
            .as_ref()
    }

    pub fn criteria_caption(&self) -> String {
        let Some(c) = &self.workspace.criteria else {
            return "未关联专用验收条件 · 可载入 JSON".into();
        };
        let mut parts = Vec::new();
        if let Some(m) = &c.mount {
            parts.push(format!("安装距 {} mm", m.span_mm));
        }
        if let Some(a) = c.arms.first() {
            parts.push(format!("行程 ≥ {}°", a.min_travel_deg));
        }
        if let Some(l) = &c.full_extension {
            parts.push(format!(
                "{} g ≤ {} mm",
                l.min_payload_g,
                l.max_deflection_um as f64 / 1000.
            ));
        }
        if !c.purchases.is_empty() {
            parts.push(format!(
                "外购 {} 件",
                c.purchases.iter().map(|p| p.quantity as u64).sum::<u64>()
            ));
        }
        let heading = if let Some(r) = self.acceptance() {
            format!(
                "{} 项 · {} 失败 · {} 未验证",
                r.checks.len(),
                r.failed,
                r.unverified
            )
        } else {
            format!("{} v{} · 待核对", c.name, c.version)
        };
        format!("{heading}\n{}", parts.join(" · "))
    }
    pub fn criteria_rows(&self) -> Vec<(String, String, String)> {
        let mut rows = Vec::new();
        let Some(c) = &self.workspace.criteria else {
            return rows;
        };
        if let Some(record) = self.acceptance() {
            for v in [Verdict::Failed, Verdict::Unverified, Verdict::Passed] {
                let mark = match v {
                    Verdict::Passed => "通过",
                    Verdict::Unverified => "未验证",
                    Verdict::Failed => "未通过",
                };
                for r in record.checks.iter().filter(|r| r.status == v) {
                    let target = &r.target;
                    let e = &r.evidence;
                    let (name, value) = match r.kind.as_str() {
                        "mount" => (
                            format!("安装距 {} mm", e["measured_mm"]),
                            format!("目标 {} mm", e["required_mm"]),
                        ),
                        "preserve_visual" => (
                            format!("外观 · {target}"),
                            format!("已比对 {} 件", e["issued_visuals"]),
                        ),
                        "joint_sweep" => {
                            let val = if let Some(angle) = e["available_deg"].as_f64() {
                                format!(
                                    "{angle:.2}° / {}° · {} 个姿态",
                                    e["required_deg"], e["tested_poses"]
                                )
                            } else {
                                "缺少运动定义".into()
                            };
                            (target.clone(), val)
                        }
                        "kinematic_reach" => (
                            format!("臂展 · {target}"),
                            e["example_radius_mm"]
                                .as_f64()
                                .map_or_else(|| "运动链待核对".into(), |q| format!("空载示例 {q:.2} mm")),
                        ),
                        "loaded_extension" => (
                            format!("满伸展 · {target}"),
                            format!(
                                "{} g ≤ {} mm",
                                e["required_g"],
                                e["max_deflection_um"].as_f64().unwrap_or_default() / 1000.
                            ),
                        ),
                        "purchase" => (
                            format!("外购 · {target}"),
                            format!("已匹配 {} / {} 件", e["assigned"], e["required"]),
                        ),
                        _ => (target.clone(), "需外部复核".into()),
                    };
                    let note = match r.kind.as_str() {
                        "joint_sweep" => {
                            if e["nominal_and_deformed_clear"].is_null() {
                                "未完成原件及变形件的关节扫掠。角度来自 URDF 上下限。"
                            } else if e["nominal_and_deformed_clear"] == true {
                                "原件及预测变形件扫掠通过。"
                            } else {
                                "扫掠中存在干涉或未覆盖区间。"
                            }
                        }
                        "kinematic_reach" => {
                            "从首轴中心至工具坐标系。自由空间示例不含负载和碰撞，原始臂展需要源文件对照。"
                        }
                        "loaded_extension" => "单件夹具静载与初始位姿的试装漂移都不能替代满伸展整机试验。",
                        "purchase" => "仅计入与规格明确关联的外购成员。未绑定数量不会自动加入采购清单。",
                        "preserve_visual" => "逐三角面对照源 URDF 外观网格，另需核对实物与设计图。",
                        "mount" => "源模型安装点在零位的三维距离，单位 mm。",
                        _ => "请提供独立的工程复核记录。",
                    };
                    rows.push((format!("{mark} · {name}"), value, format!("{target} · {note}")));
                }
            }
        } else {
            let mut row = |title: String, req: String, info: String| rows.push((title, req, info));
            if let Some(m) = &c.mount {
                row("安装距".into(), format!("{} mm", m.span_mm), m.pivots.join(" ↔ "));
            }
            for a in &c.arms {
                row(
                    format!("臂展 · {}", a.tool),
                    a.reference.clone(),
                    a.joints.join(" → "),
                );
                for j in &a.joints {
                    row(
                        j.clone(),
                        format!("行程 ≥ {}°", a.min_travel_deg),
                        "须通过原件与预测变形件扫掠".into(),
                    );
                }
                if let Some(l) = &c.full_extension {
                    row(
                        format!("满伸展 · {}", a.tool),
                        format!(
                            "{} g ≤ {} mm",
                            l.min_payload_g,
                            l.max_deflection_um as f64 / 1000.
                        ),
                        a.reference.clone(),
                    );
                }
            }
            for t in &c.purchases {
                row(
                    format!("外购 · {}", t.spec),
                    format!("目标 {} 件", t.quantity),
                    format!("已关联 {} 件，待核对外购工艺", t.members.len()),
                );
            }
            for t in &c.required_reviews {
                row(t.clone(), "需独立复核".into(), t.clone());
            }
            for t in &c.protected_links {
                row(t.clone(), "保护外观".into(), "对照源模型网格".into());
            }
        }
        rows
    }
}
