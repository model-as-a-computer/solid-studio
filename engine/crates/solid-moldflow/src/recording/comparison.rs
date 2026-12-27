//! Read-only comparison for the M02 study. Keep the non-manifold archive,
//! a different STEP solid and the factory chart scales as separate sources.
//! Only transfer the gate targets. Never change the size of the STEP part.
use super::{Plot, Study};
use crate::{
    materials_db::resolve_mold_grade,
    pptx::parse_factory_moldflow_pptx,
    surface_fill::{Gate, Solution, Surface},
};
use solid_domain::FactoryPptxReport;
use solid_geometry::{
    registration::{self, Closest, Registration},
    step, Point, Triangle,
};
use std::{path::Path, sync::Arc};

pub struct Tooling {
    pub hash: String,
    pub surface: Surface,
    pub xyz_mm: Vec<Point>,
    pub registration: Registration,
    pub collapsed: usize,
    pub volume_cm3: f64,
    pub targets: Vec<Vec<Gate>>,
    pub offsets: Vec<Vec<f64>>,
}

pub struct Preview {
    pub tool: Arc<Tooling>,
    pub fields: Vec<Plot>,
    pub solutions: Vec<Solution>,
    pub temperatures: [f64; 3],
    pub settings_sha256: Option<String>,
}

impl Study {
    pub fn read_factory(&self, path: &Path) -> Result<FactoryPptxReport, String> {
        let report = parse_factory_moldflow_pptx(path)?;
        let mut recorded: [f64; 3] =
            std::array::from_fn(|i| (self.maximum_mm[i] - self.minimum_mm[i]) as f64);
        let mut quoted = report.part_dims_mm;
        recorded.sort_by(f64::total_cmp);
        quoted.sort_by(f64::total_cmp);
        // The archived open shell excludes the sprue. Allow the report's
        // larger height but require a similar footprint and the same resin.
        if !report.grade_name.eq_ignore_ascii_case("WONDERLOY PC-345K")
            || !report.producer.eq_ignore_ascii_case("CHI-MEI")
            || !matches!(
                report.polymer_type.to_ascii_uppercase().as_str(),
                "PC+ABS" | "PC/ABS"
            )
            || (1..3).any(|k| (quoted[k] - recorded[k]).abs() > 2.)
            || (quoted[0] - recorded[0]).abs() > 0.08 * recorded[0]
        {
            return Err("报告中的牌号或零件尺寸不匹配 M02 档案".into());
        }
        Ok(report)
    }

    pub fn tooling(&self, path: &Path, helper: &Path, cache: &Path) -> Result<Arc<Tooling>, String> {
        let job = step::tessellate(helper, path, cache, 0.08)?;
        let [body] = job.manifest.parts.as_slice() else {
            return Err("仅支持单个 M02 实体".into());
        };
        if !body.brep_valid || !(body.volume_cm3 > 0.) || body.triangle_count > 800_000 {
            return Err("无效或过大的 M02 实体".into());
        }
        let raw = solid_ingest::indexed_mesh::read_mm(Path::new(&body.stl_path))?;
        if raw.len() != body.triangle_count {
            return Err("STEP 三角网格不完整".into());
        }
        // When an OCCT edge collapses to a single point at STL precision
        // it contributes no area. Do not merge close vertices or close holes.
        let faces: Vec<Triangle> = raw
            .into_iter()
            .map(|t| t.map(|v| v.map(|x| x as f32)))
            .filter(|[a, b, c]| a != b && b != c && a != c)
            .collect();
        let collapsed = body.triangle_count - faces.len();
        let reference = self
            .xyz_mm
            .chunks_exact(3)
            .map(|p| [p[0], p[1], p[2]])
            .collect::<Vec<_>>();
        let fit = registration::register(&reference, &faces)?;
        if fit.p95_mm > 0.75 || fit.worst_mm > 12.5 {
            return Err(format!(
                "表面偏差过大 · P95 {:.2} mm · 最大 {:.2} mm",
                fit.p95_mm, fit.worst_mm
            ));
        }
        let mesh = faces
            .into_iter()
            .map(|t| t.map(|p| fit.physical(p)))
            .collect::<Vec<_>>();
        if registration::inspect(&mesh)?.defects() {
            return Err("STEP 网格存在拓扑冲突".into());
        }
        let closest = Closest::new(&mesh)?;
        let surface = Surface::new(mesh)?;
        if (surface.volume_mm3 / (body.volume_cm3 * 1000.) - 1.).abs() > 0.01 {
            return Err("表面体积偏离 STEP 实体超过 1%".into());
        }
        let xyz_mm = surface
            .triangles
            .iter()
            .flat_map(|t| t.map(|j| surface.nodes[j as usize]))
            .collect();
        let mut offsets = vec![];
        let mut targets = vec![];
        for (i, candidate) in self.report.candidates.iter().enumerate() {
            let mut delta = vec![];
            let mut gates = vec![];
            for point in &candidate.gates_mm {
                let (d, point_mm, face) = closest.on_surface(fit.annotation(point.map(|x| x as f32)))?;
                // Nominal M02 diameters from run_m02_3d_batch.py. Its
                // inlet patches share one flow condition (no valve delay).
                if d > 35. {
                    return Err(format!("G{i} 浇口距实体超过 35 mm，无法定位"));
                }
                gates.push(Gate {
                    face,
                    point_mm,
                    diameter_mm: [2.3, 3.5, 4.0, 3.5][i],
                    delay_s: 0.,
                });
                delta.push(d);
            }
            surface.validate(i, &gates)?;
            targets.push(gates);
            offsets.push(delta);
        }
        Ok(Arc::new(Tooling {
            hash: job.manifest.input_sha256,
            surface,
            xyz_mm,
            registration: fit,
            collapsed,
            volume_cm3: body.volume_cm3,
            targets,
            offsets,
        }))
    }
}

impl Tooling {
    pub fn preview(self: &Arc<Self>, report: Option<&FactoryPptxReport>) -> Result<Arc<Preview>, String> {
        let profile = resolve_mold_grade(Some("pc_abs"))?;
        let settings = report.map(|v| [v.melt_temp_c, v.mold_temp_c, v.eject_temp_c]);
        let temperatures =
            settings.unwrap_or([profile.melt_temp_c, profile.mold_temp_c, profile.eject_temp_c]);
        let mut fields = vec![];
        let mut solutions = vec![];
        for (i, gates) in self.targets.iter().enumerate() {
            let solved = self
                .surface
                .solve_with_temperatures("pc_abs", 1, i, gates, settings)?;
            let mut extent = [[f32::MAX, f32::MIN]; 3];
            for row in &solved.scalars {
                for k in 0..3 {
                    if !row[k].is_finite() {
                        return Err("无效表面场".into());
                    }
                    extent[k][0] = extent[k][0].min(row[k]);
                    extent[k][1] = extent[k][1].max(row[k]);
                }
            }
            let values = self
                .surface
                .triangles
                .iter()
                .flat_map(|t| t.map(|k| solved.scalars[k as usize]))
                .collect();
            fields.push(Plot {
                values,
                extent,
                unfilled: 0,
            });
            solutions.push(solved);
        }
        Ok(Arc::new(Preview {
            tool: self.clone(),
            fields,
            solutions,
            temperatures,
            settings_sha256: report.map(|v| v.sha256.clone()),
        }))
    }
}

impl Preview {
    pub fn max_offset(&self, i: usize) -> f64 {
        self.tool.offsets[i].iter().copied().fold(0., f64::max)
    }
    pub fn review_position(&self, i: usize) -> bool {
        self.tool.offsets[i]
            .iter()
            .zip(&self.tool.targets[i])
            .any(|(&offset, g)| offset > 0.5 * g.diameter_mm as f64)
    }
    pub fn time(&self, i: usize, frame: usize) -> (f64, Option<f64>) {
        let fraction = frame.min(100) as f32 / 100.;
        let result = &self.solutions[i];
        let coverage = self.tool.surface.coverage(result, fraction);
        (
            frame.min(100) as f64 / 100. * result.metrics.arrival_max_s,
            Some(coverage as f64 * 100.),
        )
    }
}
