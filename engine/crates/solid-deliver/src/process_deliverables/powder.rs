use super::*;
use solid_moldflow::powder;

pub(super) struct Summary {
    pub(super) review: Vec<serde_json::Value>,
    pub(super) tray_count: usize,
    pub(super) packed: HashSet<String>,
}
impl Output<'_> {
    pub(super) fn powder(&mut self, sls_parts: &[&PartNode]) -> Result<Summary, String> {
        let asm = self.assembly;
        let revision = self.revision;
        let batch = asm.batch_qty;
        let rates = self.rates;
        let out_dir = self.root;
        let dir_sls = out_dir.join("06_sls_mjf");
        let mut sls_3mf_count = 0;
        let mut powder_review = Vec::new();
        let mut packed = HashSet::new();
        if !self.inspection_only && !sls_parts.is_empty() {
            std::fs::create_dir_all(&dir_sls).map_err(|e| e.to_string())?;
            let mut inputs = Vec::new();
            for p in sls_parts {
                let material = release::powder_grade(revision, &p.part_id).to_string();
                if let Some(r) = revision {
                    let id = &p.part_id;
                    let q = &rates[id][ProcessKind::SlsMjf.as_str()];
                    let (price, _) =
                        powder::quote(&material, p.metrics.volume_cm3, p.metrics.surface_area_cm2)?;
                    if r.settings["powder_materials"][id] != material
                        || q[0].as_f64().is_none_or(|v| (v - price).abs() > 1e-6)
                        || q[1].as_f64() != Some(0.)
                    {
                        return Err(format!(
                            "{id} · Powder grade or price differs from the selected member"
                        ));
                    }
                }
                inputs.push(powder::Input {
                    id: p.part_id.clone(),
                    material,
                    mesh: read_triangles_mm(&part_mesh_path(p))?,
                });
            }
            let plan = powder::plan(&inputs)?;
            let mut checklist=format!(
            "# SLS/MJF 抽粉通道几何筛查 · {}\n\n每台一套，批量 {}。粉箱 350 × 350 × 350 mm，包络间隙和边距均 ≥ 5 mm。\n\n\
            封闭空腔采用外部六邻域连通性检查。Ø3 mm 球形探针估算可达性。结果受采样分辨率影响，仍需供应商复核材料与清粉工艺。\n\n\
            | 箱 | 零件 | 粉材 | 平移 (mm) | 体积 (cm³) | 采样 (mm) | 估算滞留 (mm³) | 结论 |\n\
            |---|---|---|---|---:|---:|---:|---|\n",asm.assembly_name,batch);
            for tray in &plan {
                let tag = if tray.material == powder::GF {
                    "pa12gf"
                } else {
                    "pa12"
                };
                let path = dir_sls.join(format!("sls_mjf_{tag}_nested_{:03}.3mf", tray.tray));
                write_powder_3mf(
                    &path,
                    &format!(
                        "{} SLS/MJF {} tray {}",
                        asm.assembly_name, tray.material, tray.tray
                    ),
                    tray,
                    &inputs,
                )?;
                for p in &tray.placements {
                    self.sources.insert(
                        p.part_id.clone(),
                        crate::datum_audit::Source::Powder(path.clone(), p.translation_mm),
                    );
                    let e = &p.powder_escape;
                    if !packed.insert(p.part_id.clone()) {
                        return Err("Duplicate powder member".into());
                    }
                    if !e.clear() {
                        powder_review.push(serde_json::json!({"part_id":p.part_id,"escape":e}));
                    }
                    let [x, y, z] = p.translation_mm;
                    checklist.push_str(&format!("| {} | {} | {} | {x:.4}, {y:.4}, {z:.4} | {:.3} | {} | {:.3} | {} · {} |\n",
                    tray.tray,p.part_id,p.material,p.volume_mm3*0.001,
                    if e.pitch_mm>0.{format!("{:.2}",e.pitch_mm)}else{"—".into()},e.trapped_mm3,e.label(),e.method));
                }
                sls_3mf_count += 1;
                self.files.push(record_validated_file(out_dir,&path,"sls_mjf","3MF",true,
                format!("Reimported {} powder objects. Transforms, bounds, base material, source mesh, spacing and powder access checked.",tray.placements.len()))?);
            }
            let check = dir_sls.join("sls_powder_escape_checklist.md");
            std::fs::write(&check, &checklist).map_err(|e| e.to_string())?;
            self.files.push(record_validated_file(
                out_dir,
                &check,
                "sls_mjf",
                "MARKDOWN",
                packed.len() == sls_parts.len()
                    && std::fs::read_to_string(&check).map_err(|e| e.to_string())? == checklist,
                format!(
                    "{} builds, {} parts requiring powder review",
                    sls_3mf_count,
                    powder_review.len()
                ),
            )?);
        }
        Ok(Summary {
            review: powder_review,
            tray_count: sls_3mf_count,
            packed: packed,
        })
    }
}
