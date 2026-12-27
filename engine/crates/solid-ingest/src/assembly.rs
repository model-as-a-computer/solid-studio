//! ADR-15 Universal Zero-Hardcoding CAD Assembly Loader (`.urdf` / `.stl` / `.stp`).
//!
//! Dynamically parses ANY external CAD assembly down to the smallest washer/spacer,
//! computes exact 3D mesh geometry metrics, mathematically derives 5-process quotes
//! (`Mold`, `Cnc`, `Fdm`, `Sla`, `StandardHardware`), computes geometrical Click-to-Peel
//! displacement vectors, bakes world-space millimeter `SM3D` v2 `.meshbin` files per part,
//! and constructs the universal `AssemblyGraph` with zero product-specific hardcoding.

use crate::{IngestError, Result};
use xml::{EventReader as Reader,reader::XmlEvent as Event};
use solid_domain::{
    AssemblyGraph, AssemblyRollup, ColorCodeMode, DecisionState, ManufacturingUnit,
    PartGeometryMetrics, PartNode, PeelViewMode, ProcessKind, ProcessOptionQuote,
};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub const SM3D_MAGIC: &[u8; 4] = b"SM3D";
pub const SM3D_VERSION_MM: u32 = 2;

/// Raw unindexed triangle list in millimeter world coordinates for a single extracted CAD part.
#[derive(Debug, Clone)]
pub struct RawPartMesh {
    pub part_id: String,
    pub display_name: String,
    pub parent_id: Option<String>,
    pub source_mesh_path: String,
    pub rgba_material: [f32; 4],
    pub triangles_mm: Vec<[[f64; 3]; 3]>,
}

impl RawPartMesh {
    /// Measure transformed vertices before packing them into MSH1 / SM3D.
    /// Rounding can hide an open seam or introduce one on the 0.0001 mm grid.
    /// A part may enter fabrication only when both representations are solid.
    pub fn import_metrics(&self) -> PartGeometryMetrics {
        let mut m = compute_part_metrics(&self.triangles_mm, &self.part_id, &self.source_mesh_path);
        if m.is_watertight && m.volume_cm3 > 0.
            && self.triangles_mm.iter().flatten().flatten().any(|&x| (x as f32) as f64 != x)
        {
            let stored: Vec<_> = self.triangles_mm.iter()
                .map(|tri| tri.map(|p| p.map(|x| (x as f32) as f64)))
                .collect();
            let packed = compute_part_metrics(&stored, &self.part_id, &self.source_mesh_path);
            if !packed.is_watertight || packed.volume_cm3 <= 0. {
                m.is_watertight = false;
                m.volume_cm3 = 0.;
                m.boundary_edges = packed.boundary_edges;
            }
        }
        m
    }
}

/// Output of `load_universal_assembly`.
#[derive(Debug, Clone)]
pub struct LoadedAssemblyOutput {
    pub assembly: AssemblyGraph,
    pub assembly_json_path: PathBuf,
    pub meshes_dir: PathBuf,
}

/// Load ANY `.urdf`, `.stl` (single file, multi-shell STL, or directory of `.stl` files),
/// or `.stp`/`.step` file into a universal `AssemblyGraph` and bake per-part `SM3D` v2 `.meshbin` files.
pub fn load_universal_assembly(
    source_path: &Path,
    batch_qty: u32,
    out_dir: &Path,
    assembly_name_override: Option<&str>,
) -> Result<LoadedAssemblyOutput> {
    load_assembly_with_units(source_path,batch_qty,out_dir,assembly_name_override,1.)
}

pub fn load_assembly_with_units(source_path:&Path,batch_qty:u32,out_dir:&Path,assembly_name_override:Option<&str>,stl_unit_mm:f64)->Result<LoadedAssemblyOutput>{
    let before = source_sha256(source_path)?;
    let (format,name,parts)=read_geometry_with_units(source_path,out_dir,stl_unit_mm)?;
    let result = build_graph(source_path,batch_qty,out_dir,assembly_name_override,format,name,parts)?;
    if result.assembly.loaded_source_sha256 != before {
        return Err(IngestError::MissingAsset("Source changed during import. Reload the assembly.".into()));
    }
    Ok(result)
}

/// Materialize the source once in assembly millimetres, without baking a
/// renderer-specific cache or starting a second project.
pub fn read_cad_geometry(source_path:&Path, out_dir:&Path) -> Result<(String,String,Vec<RawPartMesh>)>{
    read_geometry_with_units(source_path,out_dir,1.)
}

pub fn read_geometry_with_units(source_path:&Path, out_dir:&Path, stl_unit_mm:f64) -> Result<(String,String,Vec<RawPartMesh>)>{
    if !source_path.exists() {
        return Err(IngestError::MissingAsset(format!(
            "CAD source path does not exist: {}",
            source_path.display()
        )));
    }
    let (source_format, default_name, mut raw_parts) = if source_path.is_dir() {
        let name = source_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "stl_assembly".to_string());
        let parts = load_stl_directory(source_path)?;
        ("stl_dir".to_string(), name, parts)
    } else {
        let ext = source_path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let stem = source_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "assembly".to_string());
        match ext.as_str() {
            "urdf" | "xml" => {
                let (rname, parts) = load_urdf_assembly(source_path)?;
                (
                    "urdf".to_string(),
                    if rname.is_empty() { stem } else { rname },
                    parts,
                )
            }
            "stl" => {
                let parts = load_stl_file_parts(source_path, &stem)?;
                ("stl".to_string(), stem, parts)
            }
            "stp" | "step" => {
                let parts = load_step_assembly(source_path, out_dir)?;
                ("step".to_string(), stem, parts)
            }
            "3mf" => {
                let parts = load_3mf_assembly(source_path, &stem)?;
                ("3mf".to_string(), stem, parts)
            }
            other => {
                return Err(IngestError::MissingAsset(format!(
                    "Unsupported CAD extension '.{}' for {} (supported: .urdf, .stl, .stp, .step, .3mf, or STL directory)",
                    other,
                    source_path.display()
                )));
            }
        }
    };

    if stl_unit_mm!=1.0 {
        if !matches!(source_format.as_str(),"stl"|"stl_dir") || ![10.,25.4,1000.].contains(&stl_unit_mm){
            return Err(IngestError::MissingAsset("STL scale requires explicit mm, cm, inch or metre units".into()));
        }
        for p in &mut raw_parts{for n in p.triangles_mm.iter_mut().flatten().flatten(){*n*=stl_unit_mm;}}
    }
    let mut ids=std::collections::HashSet::new();
    for (i,p) in raw_parts.iter_mut().enumerate(){
        if p.triangles_mm.is_empty() || p.triangles_mm.iter().flatten().flatten().any(|x|!(*x as f32).is_finite()){
            return Err(IngestError::MissingAsset(format!("Invalid geometry for {}",p.part_id)));
        }
        if source_format!="step" {
            crate::winding::orient_single_shell(&mut p.triangles_mm);
        }
        p.part_id=member_id(&p.part_id,i+1,&mut ids);
    }
    Ok((source_format,default_name,raw_parts))
}

pub fn load_tessellated_assembly(step:&Path,batch:u32,out_dir:&Path,name:&str,manifest:&solid_geometry::step::Manifest)->Result<LoadedAssemblyOutput>{
    let result = build_graph(step,batch,out_dir,None,"step".into(),name.into(),step_parts(manifest)?)?;
    if result.assembly.loaded_source_sha256 != manifest.input_sha256 {
        return Err(IngestError::MissingAsset("STEP changed during tessellation. Reload the file.".into()));
    }
    Ok(result)
}

fn build_graph(source_path:&Path,batch_qty:u32,out_dir:&Path,assembly_name_override:Option<&str>,
    source_format:String,default_name:String,raw_parts:Vec<RawPartMesh>)->Result<LoadedAssemblyOutput>{
    let batch = batch_qty.clamp(1, 1_000_000);
    let meshes_dir = out_dir.join("meshes");
    std::fs::create_dir_all(&meshes_dir).map_err(|e| IngestError::Io {
        path: meshes_dir.display().to_string(),
        source: e,
    })?;
    if raw_parts.is_empty() {
        return Err(IngestError::MissingAsset(format!(
            "No valid 3D mesh geometry found in {}",
            source_path.display()
        )));
    }

    let assembly_name = assembly_name_override
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_name)
        .to_string();

    // Pass 1: Compute assembly-wide bounding box & per-part raw geometric stats.
    let mut asm_min = [f64::MAX; 3];
    let mut asm_max = [f64::MIN; 3];
    let mut preliminary_metrics: Vec<PartGeometryMetrics> = Vec::with_capacity(raw_parts.len());

    for rp in &raw_parts {
        let m = rp.import_metrics();
        for k in 0..3 {
            asm_min[k] = asm_min[k].min(m.bbox_min_mm[k] as f64);
            asm_max[k] = asm_max[k].max(m.bbox_max_mm[k] as f64);
        }
        preliminary_metrics.push(m);
    }

    let asm_center = [
        (asm_min[0] + asm_max[0]) * 0.5,
        (asm_min[1] + asm_max[1]) * 0.5,
        (asm_min[2] + asm_max[2]) * 0.5,
    ];
    let asm_span = [
        (asm_max[0] - asm_min[0]).max(1.0),
        (asm_max[1] - asm_min[1]).max(1.0),
        (asm_max[2] - asm_min[2]).max(1.0),
    ];
    let asm_diag = (asm_span[0].powi(2) + asm_span[1].powi(2) + asm_span[2].powi(2)).sqrt();

    // Pass 2: Finalize `is_outer_cover`, compute peel vectors, bake SM3D v2 `.meshbin`,
    // derive mathematical multi-process quotes, and assign initial ManufacturingUnits.
    let mut parts: Vec<PartNode> = Vec::with_capacity(raw_parts.len());
    let mut unit_buckets: BTreeMap<ProcessKind, Vec<String>> = BTreeMap::new();

    let one_body = raw_parts.len() == 1;
    for (rp, mut metrics) in raw_parts.into_iter().zip(preliminary_metrics) {
        let part_id=rp.part_id.clone();

        let dx = metrics.centroid_mm[0] as f64 - asm_center[0];
        let dy = metrics.centroid_mm[1] as f64 - asm_center[1];
        let dz = metrics.centroid_mm[2] as f64 - asm_center[2];
        let radial = (dx * dx + dy * dy + dz * dz).sqrt();
        metrics.is_outer_cover=outer_cover(&metrics,Some((asm_min.map(|x|x as f32),asm_max.map(|x|x as f32))));

        // Geometrical peel vector: radial away from assembly center + upward Z lift for covers.
        let peel_scale = if one_body {
            0.0
        } else if metrics.is_outer_cover {
            (asm_diag * 0.32).clamp(28.0, 260.0)
        } else if metrics.is_tiny_hardware {
            (asm_diag * 0.12).clamp(10.0, 90.0)
        } else {
            (asm_diag * 0.20).clamp(18.0, 160.0)
        };
        let (ux, uy, uz) = if radial > 1e-3 {
            let lift = if metrics.is_outer_cover { 0.45 } else { 0.18 };
            let nx = dx / radial;
            let ny = dy / radial;
            let nz = (dz / radial) + lift;
            let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
            (nx / nl, ny / nl, nz / nl)
        } else {
            // Centered top/bottom shell: lift cleanly upward along +Z.
            (0.0, 0.0, 1.0)
        };
        let peel_vector_mm = [
            ((ux * peel_scale) * 100.0).round() as f32 / 100.0,
            ((uy * peel_scale) * 100.0).round() as f32 / 100.0,
            ((uz * peel_scale) * 100.0).round() as f32 / 100.0,
        ];

        // Bake world-space millimeter SM3D v2 `.meshbin` for GPU viewport.
        let meshbin_path = meshes_dir.join(format!("{}.meshbin", part_id));
        export_sm3d_v2_mm(&rp.triangles_mm, &meshbin_path)?;

        let (recommended_process, options) = quote_part_options(&metrics, batch);
        let unit_id = default_unit_id(recommended_process);
        unit_buckets
            .entry(recommended_process)
            .or_default()
            .push(part_id.clone());

        let mut node = PartNode {
            part_id,
            display_name: rp.display_name,
            parent_id: rp.parent_id,
            source_mesh_path: rp.source_mesh_path,
            meshbin_path: meshbin_path.display().to_string(),
            unit_id,
            metrics,
            peel_vector_mm,
            peeled: false,
            recommended_process,
            assigned_process: recommended_process,
            decision_state: DecisionState::Pending,
            options,
            rgba_process: recommended_process.rgba(),
            rgba_progress: DecisionState::Pending.rgba(),
            rgba_material: rp.rgba_material,
        };
        node.refresh_colors();
        parts.push(node);
    }

    let mut units: Vec<ManufacturingUnit> = Vec::new();
    for (proc_kind, pids) in unit_buckets {
        units.push(ManufacturingUnit {
            unit_id: default_unit_id(proc_kind),
            display_name: default_unit_name(proc_kind).to_string(),
            locked_indivisible: false,
            process: proc_kind,
            part_ids: pids,
            committed_count: 0,
            total_count: 0,
            unit_cost_cny: 0.0,
            tooling_cost_cny: 0.0,
            deliverable_label: proc_kind.deliverable_label().to_string(),
            deliverable_ready: false,
        });
    }

    let mut assembly = AssemblyGraph {
        schema_version: "2.0".to_string(),
        source_path: source_path.display().to_string(),
        loaded_source_sha256: source_sha256(source_path)?,
        source_format,
        assembly_name,
        batch_qty: batch,
        bbox_min_mm: [asm_min[0] as f32, asm_min[1] as f32, asm_min[2] as f32],
        bbox_max_mm: [asm_max[0] as f32, asm_max[1] as f32, asm_max[2] as f32],
        color_mode: ColorCodeMode::Process,
        view_mode: PeelViewMode::Full,
        peel_factor: 0.0,
        parts,
        units,
        rollup: AssemblyRollup {
            total_parts: 0,
            committed_parts: 0,
            exploring_parts: 0,
            pending_parts: 0,
            progress_pct: 0,
            unit_count: 0,
            locked_atomic_count: 0,
            remaining_by_process: BTreeMap::new(),
            total_unit_cost_cny: 0.0,
            total_tooling_cny: 0.0,
        },
    };
    assembly.recompute_rollup();

    let assembly_json_path = out_dir.join("assembly_graph.json");
    let json_bytes = serde_json::to_vec_pretty(&assembly).map_err(|e| IngestError::Io {
        path: assembly_json_path.display().to_string(),
        source: std::io::Error::other(e.to_string()),
    })?;
    atomic_write(&assembly_json_path, &json_bytes)?;

    Ok(LoadedAssemblyOutput {
        assembly,
        assembly_json_path,
        meshes_dir,
    })
}

/// Prices here include batch discounts and tooling amortization. The
/// desktop works from the same rates before applying its quantity and
/// profile settings. Measured slices and gate studies supersede estimates.
pub fn quote_part_options(m:&PartGeometryMetrics,batch_qty:u32)->(ProcessKind,Vec<ProcessOptionQuote>){
    quote_tooling(m,batch_qty,None)
}

/// A fixed mold family overrides the default startup tool.
pub fn quote_tooling(m:&PartGeometryMetrics,batch_qty:u32,explicit_tool:Option<bool>)
    ->(ProcessKind,Vec<ProcessOptionQuote>){
    let (rec,mut options)=base_options(m,batch_qty,explicit_tool);
    for q in &mut options{
        let mold=q.process==ProcessKind::Mold;
        if mold{
            use solid_domain::mold_inputs::{sets,ToolMetal};
            let metal=if explicit_tool==Some(true){ToolMetal::Steel718H}else{ToolMetal::Alu7075};
            q.tooling_cost_cny*=sets(metal.capacity(1),batch_qty as f64);
        }
        (q.unit_cost_cny,q.tooling_cost_cny)=solid_geometry::machining::quote(
            mold,q.unit_cost_cny,q.tooling_cost_cny,batch_qty as f64);
    }
    (rec,options)
}

/// Return planning prices before quantity discount and amortization. The
/// recommendation itself compares estimates at the requested quantity.
/// There is no name, path or product type in this interface.
pub fn base_options(m:&PartGeometryMetrics,batch_qty:u32,explicit_tool:Option<bool>)
    ->(ProcessKind,Vec<ProcessOptionQuote>){
    use solid_domain::mold_inputs::{base_tool,budget_piece,tool_price,MoldVariant,ToolMetal};
    use solid_geometry::{machining,printing};
    let n=batch_qty.max(1) as f64;
    let steel=explicit_tool.unwrap_or(false);
    let vol=m.volume_cm3.max(0.05);
    let area=m.surface_area_cm2;
    let max_dim=m.bbox_size_mm.into_iter().fold(0.,f32::max) as f64;
    let overhang=m.overhang_ratio as f64;
    let std_mass_g=round2(vol*7.85);
    let std_unit=round2(if vol<0.3{0.05}else{(0.15+vol*0.45).min(12.)});
    let (fdm_unit,fdm_mass_g,minutes)=printing::preliminary(false,vol,area);
    let fdm_time_min=minutes.unwrap_or_default();
    let (sla_unit,sla_mass_g,_)=printing::preliminary(true,vol,area);
    let (sls_unit,sls_mass_g)=printing::powder_quote(printing::GF,vol,area).expect("default powder grade");
    let cnc=machining::estimate(solid_geometry::dfm::Method::FiveAxis,m.bbox_size_mm,m.volume_cm3,area,0,1.);
    let bbox_vol_cm3=cnc.stock_cm3;
    let cnc_mass_g=round2(vol*2.7);
    let cnc_unit=cnc.single_piece_cny;

    let resin=crate::resins::find_resin_by_id("pc_abs");
    let mold_mass_g=m.volume_cm3*resin.density_g_cm3 as f64;
    let material=resin.density_g_cm3 as f64*resin.cost_cny_per_kg as f64*0.001;
    let mold_piece=budget_piece(m.volume_cm3,material,1);
    let metal=if steel{ToolMetal::Steel718H}else{ToolMetal::Alu7075};
    let tools=solid_domain::mold_inputs::sets(metal.capacity(1),n);
    let mold_tooling=tool_price(base_tool(m.bbox_size_mm,area),metal,1,true,MoldVariant::WithSliders);
    let mold_unit=machining::quote(true,mold_piece,mold_tooling*tools,n).0;
    let price=|q|machining::quote(false,q,0.,n).0;
    let fdm=price(fdm_unit);
    let sla=price(sla_unit);
    let powder=price(sls_unit);
    let cnc=price(cnc_unit);
    // A provisional starting process is distinct from the constrained
    // advisor and from approval. Reserve non-desktop builds for review.
    let recommended=if m.is_tiny_hardware{
        ProcessKind::StandardHardware
    }else if (max_dim>=195. && n>=100.) || max_dim>256. ||
        (m.is_thin_shell && mold_unit<=fdm*1.20 && n>=80.){
        ProcessKind::Mold
    }else if !m.is_thin_shell && vol>=8. && max_dim<=200. && overhang<0.22 &&
        cnc<=mold_unit && cnc<=fdm*1.35 && n>=50.{
        ProcessKind::Cnc
    }else if (50..=600).contains(&batch_qty) && max_dim<=340. && vol>=6.
        && powder<=cnc*0.8 && powder<=mold_unit*0.90 && overhang>=0.14{
        ProcessKind::SlsMjf
    }else if max_dim<120. && overhang>0.38 && vol<25. && sla<=fdm*1.35{
        ProcessKind::Sla
    }else{
        [(ProcessKind::Fdm,fdm),(ProcessKind::SlsMjf,powder),
            (ProcessKind::Sla,if max_dim<120.{sla}else{f64::INFINITY}),
            (ProcessKind::Cnc,cnc),(ProcessKind::Mold,mold_unit)]
            .into_iter().min_by(|a,b|a.1.total_cmp(&b.1)).unwrap().0
    };

    let options = vec![
        ProcessOptionQuote {
            steel_tool:explicit_tool,
            process: ProcessKind::Mold,
            label: if steel {
                "注塑开模 (718H 钢模)".to_string()
            } else {
                "注塑开模 (7075 铝模/镶件)".to_string()
            },
            recommended: recommended == ProcessKind::Mold,
            unit_cost_cny: mold_piece,
            tooling_cost_cny: mold_tooling,
            lead_time_label: if steel {
                "25–30 天".to_string()
            } else {
                "12–16 天".to_string()
            },
            print_time_min: None,
            mass_g: mold_mass_g,
            rationale: format!(
                "件费 ¥{:.1} + 模摊 ¥{:.1}（首批 {} 台），适合大壳/大批量",
                mold_piece,
                mold_tooling*tools / n,
                batch_qty
            ),
        },
        ProcessOptionQuote {
            steel_tool:None,
            process: ProcessKind::Cnc,
            label: "CNC 金属机加 (6061-T6)".to_string(),
            recommended: recommended == ProcessKind::Cnc,
            unit_cost_cny: cnc_unit,
            tooling_cost_cny: 0.0,
            lead_time_label: "5–7 天".to_string(),
            print_time_min: None,
            mass_g: cnc_mass_g,
            rationale: format!(
                "零开模费，毛坯包络 {:.1} cm³，适合承力结构与高精度孔位",
                bbox_vol_cm3
            ),
        },
        ProcessOptionQuote {
            steel_tool:None,
            process: ProcessKind::SlsMjf,
            label: "SLS/MJF 尼龙烧结 (PA12-GF)".to_string(),
            recommended: recommended == ProcessKind::SlsMjf,
            unit_cost_cny: sls_unit,
            tooling_cost_cny: 0.0,
            lead_time_label: "3–5 天".to_string(),
            print_time_min: None,
            mass_g: sls_mass_g,
            rationale: format!(
                "零开模费免支撑，单重约 {:.1} g，需核对装箱与清粉",
                sls_mass_g
            ),
        },
        ProcessOptionQuote {
            steel_tool:None,
            process: ProcessKind::Fdm,
            label: "FDM 3D 打印 (PETG / Gyroid)".to_string(),
            recommended: recommended == ProcessKind::Fdm,
            unit_cost_cny: fdm_unit,
            tooling_cost_cny: 0.0,
            lead_time_label: "当日直打".to_string(),
            print_time_min: Some(fdm_time_min),
            mass_g: fdm_mass_g,
            rationale: if max_dim > 256.0 {
                format!("尺寸 {:.0} mm 超出 256 mm 单盘热床，需拆件拼接", max_dim)
            } else {
                format!(
                    "零模费，单件耗材 {:.1} g / {:.0} min，支持 Makepad Fab 直连切片",
                    fdm_mass_g, fdm_time_min
                )
            },
        },
        ProcessOptionQuote {
            steel_tool:None,
            process: ProcessKind::Sla,
            label: "SLA 光敏树脂打印".to_string(),
            recommended: recommended == ProcessKind::Sla,
            unit_cost_cny: sla_unit,
            tooling_cost_cny: 0.0,
            lead_time_label: "1–2 天".to_string(),
            print_time_min: None,
            mass_g: sla_mass_g,
            rationale: format!(
                "表面光洁度高，适合精细曲面与 {:.0}% 悬垂特征",
                overhang * 100.0
            ),
        },
        ProcessOptionQuote {
            steel_tool:None,
            process: ProcessKind::StandardHardware,
            label: "外购标准件 / 紧固件".to_string(),
            recommended: recommended == ProcessKind::StandardHardware,
            unit_cost_cny: std_unit,
            tooling_cost_cny: 0.0,
            lead_time_label: "交期待核".to_string(),
            print_time_min: None,
            mass_g: std_mass_g,
            rationale: if m.is_tiny_hardware {
                format!(
                    "小尺寸候选（体积 {:.2} cm³，最大边 {:.1} mm），需核实采购规格和单价",
                    m.volume_cm3, max_dim
                )
            } else {
                "非标定制件，仅作外购件/沿用成本参考".to_string()
            },
        },
    ];

    (recommended, options)
}

pub fn default_unit_id(p: ProcessKind) -> String {
    format!("unit_{}", p.as_str())
}

pub fn default_unit_name(p: ProcessKind) -> &'static str {
    match p {
        ProcessKind::Mold => "注塑开模单元 (Mold)",
        ProcessKind::Cnc => "CNC 机加单元 (CNC)",
        ProcessKind::SlsMjf => "SLS/MJF 尼龙烧结单元 (SLS/MJF)",
        ProcessKind::Fdm => "FDM 3D 打印单元 (FDM)",
        ProcessKind::Sla => "SLA 光敏单元 (SLA)",
        ProcessKind::StandardHardware => "外购标准件单元 (COTS)",
    }
}

/// Procurement candidates are small, closed parts. An identifier is
/// never evidence of a supplier, a load requirement or a manufacturing role.
pub fn is_hardware(_id:&str,volume_cm3:f64,max_mm:f32,min_mm:f32)->bool{
    volume_cm3>0. && ((volume_cm3<0.8 && max_mm<25.) || (max_mm<18. && min_mm<=4.))
}

pub fn outer_cover(m:&PartGeometryMetrics,assembly:Option<([f32;3],[f32;3])>)->bool{
    if m.is_tiny_hardware {return false}
    let Some((lo,hi))=assembly else{return m.is_thin_shell};
    let dims=[0,1,2].map(|i|(hi[i]-lo[i]).max(1.));
    let span=m.bbox_size_mm.into_iter().fold(0.,f32::max);
    let broad=span>dims[0].max(dims[1])*0.42;
    let at_surface=(0..3).any(|i|(hi[i]-m.bbox_max_mm[i]).min(m.bbox_min_mm[i]-lo[i])<dims[i]*0.14);
    broad && at_surface && (m.is_thin_shell || span>90.)
}

#[test]
fn part_names_do_not_change_the_make_or_buy_screen(){
    for name in ["bearing-mount-insert","pin_casing","m6-bolt","gear","cam","垫片",""]{
        assert!(!is_hardware(name,37.,60.,12.));
        assert!(!is_hardware(name,1.5,36.,6.));
        assert!(is_hardware(name,0.12,10.,1.5));
    }
}

pub fn compute_part_metrics(
    tris_mm: &[[[f64; 3]; 3]],
    part_id: &str,
    _source_path: &str,
) -> PartGeometryMetrics {
    let mut bmin = [f64::MAX; 3];
    let mut bmax = [f64::MIN; 3];
    let mut area_sum = 0.0_f64;
    let mut area_centroid = [0.0_f64; 3];

    for tri in tris_mm {
        let [a, b, c] = *tri;
        for p in [a, b, c] {
            for k in 0..3 {
                bmin[k] = bmin[k].min(p[k]);
                bmax[k] = bmax[k].max(p[k]);
            }
        }
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cr = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let tri_area = 0.5 * (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
        area_sum += tri_area;
        let tc = [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ];
        for k in 0..3 {
            area_centroid[k] += tc[k] * tri_area;
        }
    }

    if tris_mm.is_empty() {
        bmin = [0.0; 3];
        bmax = [0.0; 3];
    }

    let size = [
        (bmax[0] - bmin[0]).max(0.0),
        (bmax[1] - bmin[1]).max(0.0),
        (bmax[2] - bmin[2]).max(0.0),
    ];
    let centroid = if area_sum > 1e-9 {
        [
            area_centroid[0] / area_sum,
            area_centroid[1] / area_sum,
            area_centroid[2] / area_sum,
        ]
    } else {
        [
            (bmin[0] + bmax[0]) * 0.5,
            (bmin[1] + bmax[1]) * 0.5,
            (bmin[2] + bmax[2]) * 0.5,
        ]
    };

    // P1-08: Translation-invariant signed tetrahedral volume (subtract centroid first!)
    // + exact boundary-edge manifold check at 0.0001 mm quantization + geometry digest.
    type QuantPt = (i64, i64, i64);
    let mut signed_vol6 = 0.0_f64;
    let mut edge_counts: HashMap<(QuantPt, QuantPt), (usize,i32)> =
        HashMap::with_capacity(tris_mm.len() * 2);
    let q_pt = |p: [f64; 3]| -> (i64, i64, i64) {
        (
            (p[0] * 10_000.0).round() as i64,
            (p[1] * 10_000.0).round() as i64,
            (p[2] * 10_000.0).round() as i64,
        )
    };
    for tri in tris_mm {
        let a = [tri[0][0] - centroid[0], tri[0][1] - centroid[1], tri[0][2] - centroid[2]];
        let b = [tri[1][0] - centroid[0], tri[1][1] - centroid[1], tri[1][2] - centroid[2]];
        let c = [tri[2][0] - centroid[0], tri[2][1] - centroid[1], tri[2][2] - centroid[2]];
        let bx_cy = b[1] * c[2] - b[2] * c[1];
        let bx_cz = b[2] * c[0] - b[0] * c[2];
        let bx_cx = b[0] * c[1] - b[1] * c[0];
        signed_vol6 += a[0] * bx_cy + a[1] * bx_cz + a[2] * bx_cx;

        let qv = [q_pt(tri[0]), q_pt(tri[1]), q_pt(tri[2])];
        for (e0, e1) in [(qv[0], qv[1]), (qv[1], qv[2]), (qv[2], qv[0])] {
            let key = if e0 <= e1 { (e0, e1) } else { (e1, e0) };
            let edge=edge_counts.entry(key).or_default();
            edge.0+=1;
            edge.1+=if e0<e1 {1}else{-1};
        }
    }
    let boundary_edges=edge_counts.values().filter(|&&c|c!=(2,0)).count();
    let is_watertight=boundary_edges==0 && tris_mm.len()>=4 && signed_vol6>1e-9;

    let z_floor = bmin[2] + 0.5;
    let mut overhang_area=0.;
    for tri in tris_mm {
        let [a, b, c] = *tri;
        let min_tz = a[2].min(b[2]).min(c[2]);
        if min_tz <= z_floor {
            continue;
        }
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cr = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let len = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
        if len > 1e-12 && (cr[2] / len) < -0.707 {
            overhang_area+=0.5*len;
        }
    }

    let surface_area_cm2=area_sum/100.;
    let raw_vol_cm3 = (signed_vol6.abs() / 6.0) / 1000.0;
    let bbox_vol_cm3 = (size[0] * size[1] * size[2]) / 1000.0;
    // Zero denotes an unmeasurable volume. A sheet thickness requires a
    // design decision and may never come from the bounding box.
    let volume_cm3=if is_watertight && raw_vol_cm3<=bbox_vol_cm3+1e-5 {raw_vol_cm3}else{0.};

    let max_dim = size[0].max(size[1]).max(size[2]);
    let min_dim = size[0].min(size[1]).min(size[2]);
    let overhang_ratio=(overhang_area/area_sum.max(1e-9)).clamp(0.,1.) as f32;

    let is_tiny_hardware=is_hardware(part_id,volume_cm3,max_dim as f32,min_dim as f32);
    let is_thin_shell = !is_tiny_hardware
        && ((surface_area_cm2 > 80.0 && (volume_cm3 / surface_area_cm2.max(1e-3)) < 0.42)
            || (max_dim > 130.0 && bbox_vol_cm3 > 100.0 && (volume_cm3 / bbox_vol_cm3) < 0.28));

    let geom_sha = compute_tris_geometry_sha256(tris_mm);

    PartGeometryMetrics {
        bbox_min_mm: [bmin[0] as f32, bmin[1] as f32, bmin[2] as f32],
        bbox_max_mm: [bmax[0] as f32, bmax[1] as f32, bmax[2] as f32],
        bbox_size_mm: [size[0] as f32, size[1] as f32, size[2] as f32],
        centroid_mm: [centroid[0] as f32, centroid[1] as f32, centroid[2] as f32],
        volume_cm3,
        surface_area_cm2,
        tri_count: tris_mm.len(),
        overhang_ratio,
        is_thin_shell,
        is_outer_cover: false,
        is_tiny_hardware,
        is_watertight,
        boundary_edges,
        geometry_sha256: Some(geom_sha),
        mesh_sha256: Some(crate::indexed_mesh::mesh_digest(tris_mm)),
    }
}

/// Deterministic SHA-256 digest of triangle geometry (invariant under triangle reordering).
pub fn compute_tris_geometry_sha256(tris_mm: &[[[f64; 3]; 3]]) -> String {
    use sha2::{Digest, Sha256};
    let mut keys: Vec<[(i64, i64, i64); 3]> = tris_mm
        .iter()
        .map(|t| {
            let mut v = [
                ((t[0][0] * 1000.0).round() as i64, (t[0][1] * 1000.0).round() as i64, (t[0][2] * 1000.0).round() as i64),
                ((t[1][0] * 1000.0).round() as i64, (t[1][1] * 1000.0).round() as i64, (t[1][2] * 1000.0).round() as i64),
                ((t[2][0] * 1000.0).round() as i64, (t[2][1] * 1000.0).round() as i64, (t[2][2] * 1000.0).round() as i64),
            ];
            v.sort_unstable();
            v
        })
        .collect();
    keys.sort_unstable();
    let mut hasher = Sha256::new();
    for tri in keys {
        for (x, y, z) in tri {
            hasher.update(x.to_le_bytes());
            hasher.update(y.to_le_bytes());
            hasher.update(z.to_le_bytes());
        }
    }
    crate::hex_encode(&hasher.finalize())
}

/// Export world-space millimeter triangles to exact `SM3D` `version = 2` binary format (LOSSLESS: zero stride decimation!):
/// `[0..4] "SM3D" | [4..8] u32 version=2 | [8..12] u32 num_triangles | 3*N*(6*f32)`.
pub fn export_sm3d_v2_mm(tris_mm: &[[[f64; 3]; 3]], out_path: &Path) -> Result<usize> {
    // P1-08: NEVER stride-decimate triangles — preserve 100% lossless manifold topology!
    let sampled = tris_mm;

    let ntri = sampled.len();
    let cos_crease = 52.0_f64.to_radians().cos();

    // Quantize vertices on 0.01 mm grid to compute 52-degree smooth crease normals.
    let mut face_normals: Vec<([f64; 3], f64)> = Vec::with_capacity(ntri);
    let mut vert_faces: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(ntri);

    let qkey = |p: [f64; 3]| -> (i32, i32, i32) {
        (
            (p[0] * 100.0).round() as i32,
            (p[1] * 100.0).round() as i32,
            (p[2] * 100.0).round() as i32,
        )
    };

    for (ti, &[a, b, c]) in sampled.iter().enumerate() {
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let nx = u[1] * v[2] - u[2] * v[1];
        let ny = u[2] * v[0] - u[0] * v[2];
        let nz = u[0] * v[1] - u[1] * v[0];
        let area2 = (nx * nx + ny * ny + nz * nz).sqrt();
        let fn_vec = if area2 > 1e-12 {
            [nx / area2, ny / area2, nz / area2]
        } else {
            [0.0, 0.0, 1.0]
        };
        face_normals.push((fn_vec, area2));
        for p in [a, b, c] {
            vert_faces.entry(qkey(p)).or_default().push(ti);
        }
    }

    let mut buf = Vec::with_capacity(12 + ntri * 72);
    buf.extend_from_slice(SM3D_MAGIC);
    buf.extend_from_slice(&SM3D_VERSION_MM.to_le_bytes());
    buf.extend_from_slice(&(ntri as u32).to_le_bytes());

    for (ti, &tri) in sampled.iter().enumerate() {
        let (fn_vec, _) = face_normals[ti];
        for p in tri {
            let mut sx = 0.0_f64;
            let mut sy = 0.0_f64;
            let mut sz = 0.0_f64;
            if let Some(adj) = vert_faces.get(&qkey(p)) {
                for &ati in adj {
                    let (afn, aw) = face_normals[ati];
                    let dot = fn_vec[0] * afn[0] + fn_vec[1] * afn[1] + fn_vec[2] * afn[2];
                    if dot >= cos_crease {
                        sx += afn[0] * aw;
                        sy += afn[1] * aw;
                        sz += afn[2] * aw;
                    }
                }
            }
            let sl = (sx * sx + sy * sy + sz * sz).sqrt();
            let (nx, ny, nz) = if sl > 1e-12 {
                (sx / sl, sy / sl, sz / sl)
            } else {
                (fn_vec[0], fn_vec[1], fn_vec[2])
            };
            for v in [
                p[0] as f32,
                p[1] as f32,
                p[2] as f32,
                nx as f32,
                ny as f32,
                nz as f32,
            ] {
                buf.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    atomic_write(out_path, &buf)?;
    Ok(ntri)
}

// =============================================================================
// Universal Format Parsers: URDF + Multi-Shell STL + Directory + STEP
// =============================================================================

#[derive(Debug, Clone)]
struct UrdfVisualSpec {
    origin_xyz: [f64; 3],
    origin_rpy: [f64; 3],
    mesh_filename: Option<String>,
    mesh_scale: [f64; 3],
    box_size: Option<[f64; 3]>,
    cyl_size: Option<(f64, f64)>,
    sphere_r: Option<f64>,
    material_name: Option<String>,
    inline_rgba: Option<[f32; 4]>,
}

impl Default for UrdfVisualSpec {
    fn default() -> Self {
        Self {
            origin_xyz: [0.0; 3],
            origin_rpy: [0.0; 3],
            mesh_filename: None,
            mesh_scale: [1.0, 1.0, 1.0],
            box_size: None,
            cyl_size: None,
            sphere_r: None,
            material_name: None,
            inline_rgba: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct UrdfJointSpec {
    name:String,
    kind:String,
    axis:[f64;3],
    limits:Option<(f64,f64)>,
    mimic:bool,
    parent: String,
    child: String,
    origin_xyz: [f64; 3],
    origin_rpy: [f64; 3],
}

struct Robot {
    robot_name:String,
    materials:HashMap<String,[f32;4]>,
    link_order:Vec<String>,
    link_visuals:HashMap<String,Vec<UrdfVisualSpec>>,
    joints:Vec<UrdfJointSpec>,
}

fn parse_robot(urdf_path:&Path)->Result<Robot>{
    let xml = std::fs::read_to_string(urdf_path).map_err(|e| IngestError::Io {
        path: urdf_path.display().to_string(),
        source: e,
    })?;

    let mut robot_name = String::new();
    let mut materials: HashMap<String, [f32; 4]> = HashMap::new();
    let mut link_order: Vec<String> = Vec::new();
    let mut link_visuals: HashMap<String, Vec<UrdfVisualSpec>> = HashMap::new();
    let mut joints: Vec<UrdfJointSpec> = Vec::new();

    let mut cur_top_mat: Option<String> = None;
    let mut cur_link: Option<String> = None;
    let mut in_visual = false;
    let mut cur_visual = UrdfVisualSpec::default();
    let mut cur_joint: Option<UrdfJointSpec> = None;

    let mut reader=Reader::from_str(&xml);
    loop {
        match reader.next() {
            Ok(Event::StartElement{name,attributes:ref e,..})=>{
                let tag=name.local_name;
                match tag.as_str() {
                    "robot" => {
                        if let Some(n) = get_attr(e, "name") {
                            robot_name = n;
                        }
                    }
                    "material" => {
                        let mname = get_attr(e, "name");
                        if in_visual {
                            cur_visual.material_name = mname;
                        } else if cur_link.is_none() && cur_joint.is_none() {
                            cur_top_mat = mname;
                        }
                    }
                    "color" => {
                        if let Some(rgba_str) = get_attr(e, "rgba") {
                            let rgba = parse_rgba(&rgba_str);
                            if in_visual {
                                cur_visual.inline_rgba = Some(rgba);
                            } else if let Some(ref m) = cur_top_mat {
                                materials.insert(m.clone(), rgba);
                            }
                        }
                    }
                    "link" => {
                        if let Some(n) = get_attr(e, "name") {
                            if n.is_empty() || link_visuals.contains_key(&n){
                                return Err(IngestError::MissingAsset(format!("Duplicate or empty URDF link {n}")));
                            }
                            link_order.push(n.clone());
                            link_visuals.entry(n.clone()).or_default();
                            cur_link = Some(n);
                        }
                    }
                    "visual" if cur_link.is_some() => {
                        in_visual = true;
                        cur_visual = UrdfVisualSpec::default();
                    }
                    "joint" => {
                        cur_joint = Some(UrdfJointSpec {
                            name:get_attr(e,"name").unwrap_or_default(),
                            kind:get_attr(e,"type").unwrap_or_default(),
                            axis:[1.,0.,0.],limits:None,mimic:false,
                            parent: String::new(),
                            child: String::new(),
                            origin_xyz: [0.0; 3],
                            origin_rpy: [0.0; 3],
                        });
                    }
                    "axis" if cur_joint.is_some() => {
                        if let Some(xyz)=get_attr(e,"xyz"){cur_joint.as_mut().unwrap().axis=parse_vec3(&xyz)?;}
                    }
                    "limit" if cur_joint.is_some() => {
                        let number=|key:&str|get_attr(e,key).and_then(|v|v.parse::<f64>().ok()).filter(|v|v.is_finite());
                        cur_joint.as_mut().unwrap().limits=number("lower").zip(number("upper"));
                    }
                    "mimic" if cur_joint.is_some()=>{cur_joint.as_mut().unwrap().mimic=true;}
                    "origin" => {
                        let xyz = get_attr(e,"xyz").as_deref().map(parse_vec3).transpose()?.unwrap_or([0.;3]);
                        let rpy = get_attr(e,"rpy").as_deref().map(parse_vec3).transpose()?.unwrap_or([0.;3]);
                        if in_visual {
                            cur_visual.origin_xyz = xyz;
                            cur_visual.origin_rpy = rpy;
                        } else if let Some(ref mut j) = cur_joint {
                            j.origin_xyz = xyz;
                            j.origin_rpy = rpy;
                        }
                    }
                    "parent" => {
                        if let (Some(ref mut j), Some(l)) = (&mut cur_joint, get_attr(e, "link")) {
                            j.parent = l;
                        }
                    }
                    "child" => {
                        if let (Some(ref mut j), Some(l)) = (&mut cur_joint, get_attr(e, "link")) {
                            j.child = l;
                        }
                    }
                    "mesh" if in_visual => {
                        cur_visual.mesh_filename = get_attr(e, "filename");
                        if let Some(sc) = get_attr(e, "scale") {
                            cur_visual.mesh_scale = parse_vec3(&sc)?;
                        }
                    }
                    "box" if in_visual => {
                        if let Some(sz) = get_attr(e, "size") {
                            let dims=parse_vec3(&sz)?;
                            if dims.iter().any(|x|*x<=0.){return Err(IngestError::MissingAsset("Invalid URDF box".into()))}
                            cur_visual.box_size=Some(dims);
                        }
                    }
                    "cylinder" if in_visual => {
                        let r = positive_dimension(e,"radius")?;
                        let l = positive_dimension(e,"length")?;
                        cur_visual.cyl_size = Some((r, l));
                    }
                    "sphere" if in_visual => {
                        let r = positive_dimension(e,"radius")?;
                        cur_visual.sphere_r = Some(r);
                    }
                    _ => {}
                }
            }
            Ok(Event::EndElement{name})=>{
                let tag=name.local_name;
                match tag.as_str() {
                    "material" if !in_visual => cur_top_mat = None,
                    "visual" => {
                        if in_visual {
                            if let Some(ref lname) = cur_link {
                                if [cur_visual.mesh_filename.is_some(),cur_visual.box_size.is_some(),
                                    cur_visual.cyl_size.is_some(),cur_visual.sphere_r.is_some()].iter().filter(|v|**v).count()!=1 {
                                    return Err(IngestError::MissingAsset(format!("Expected one geometry in a visual for {lname}")));
                                }
                                link_visuals
                                    .entry(lname.clone())
                                    .or_default()
                                    .push(cur_visual.clone());
                            }
                            in_visual = false;
                        }
                    }
                    "link" => {
                        cur_link = None;
                        in_visual = false;
                    }
                    "joint" => {
                        if let Some(j) = cur_joint.take() {
                            if j.parent.is_empty() || j.child.is_empty(){
                                return Err(IngestError::MissingAsset("URDF joint needs parent and child links".into()));
                            }
                            joints.push(j);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::EndDocument) => break,
            Err(e) => {
                return Err(IngestError::Xml {
                    path: urdf_path.display().to_string(),
                    message: e.to_string(),
                });
            }
            _ => {}
        }
    }

    if cur_link.is_some()||in_visual||cur_joint.is_some()||link_order.is_empty(){
        return Err(IngestError::MissingAsset("Incomplete URDF description".into()));
    }
    Ok(Robot{robot_name,materials,link_order,link_visuals,joints})
}

#[path="joints.rs"]
mod joints;
pub use joints::motion_joints;
#[path="guide.rs"]
pub mod guide;
#[path="urdf_package.rs"]
pub mod urdf_package;
#[path="criteria.rs"]
pub mod criteria;

fn world_frames(link_order:&[String],link_visuals:&HashMap<String,Vec<UrdfVisualSpec>>,joints:&[UrdfJointSpec])
    ->Result<(HashMap<String,String>,HashMap<String,Mat4>)>{
    // Build parent-child FK tree.
    let mut parent_of: HashMap<String, String> = HashMap::new();
    let mut children_of: HashMap<String, Vec<&UrdfJointSpec>> = HashMap::new();
    for j in joints {
        if !link_visuals.contains_key(&j.parent) || !link_visuals.contains_key(&j.child)
            || parent_of.insert(j.child.clone(),j.parent.clone()).is_some(){
            return Err(IngestError::MissingAsset(format!("Invalid URDF joint {} -> {}",j.parent,j.child)));
        }
        children_of.entry(j.parent.clone()).or_default().push(j);
    }

    let mut world_tf: HashMap<String, Mat4> = HashMap::new();
    let mut stack: Vec<(String, Mat4)> = Vec::new();
    for link in link_order {
        if !parent_of.contains_key(link) {
            stack.push((link.clone(), Mat4::identity()));
        }
    }
    while let Some((link, tf)) = stack.pop() {
        world_tf.insert(link.clone(), tf);
        if let Some(ch) = children_of.get(&link) {
            for j in ch {
                let jtf = Mat4::from_xyz_rpy(j.origin_xyz, j.origin_rpy);
                stack.push((j.child.clone(), tf.mul(&jtf)));
            }
        }
    }

    if world_tf.len()!=link_order.len(){
        return Err(IngestError::MissingAsset("Cyclic or unresolved URDF joint".into()));
    }
    Ok((parent_of,world_tf))
}

fn load_urdf_assembly(urdf_path:&Path)->Result<(String,Vec<RawPartMesh>)>{
    let Robot{robot_name,materials,link_order,link_visuals,joints}=parse_robot(urdf_path)?;
    let base_dir=urdf_path.parent().unwrap_or_else(||Path::new("."));
    let (parent_of,world_tf)=world_frames(&link_order,&link_visuals,&joints)?;
    // URDF dimensions and origins are metres. Apply the declared mesh scale
    // before FK and convert world coordinates to millimetres exactly once.
    let mut raw_parts: Vec<RawPartMesh> = Vec::new();
    let mut missing_meshes: Vec<String> = Vec::new();

    for link in &link_order {
        let ltf = world_tf.get(link).copied().unwrap_or_else(Mat4::identity);
        let visuals = match link_visuals.get(link) {
            Some(v) if !v.is_empty() => v,
            _ => continue,
        };
        for (vi, vis) in visuals.iter().enumerate() {
            let vtf = ltf.mul(&Mat4::from_xyz_rpy(vis.origin_xyz, vis.origin_rpy));
            let rgba = vis
                .inline_rgba
                .or_else(|| {
                    vis.material_name
                        .as_ref()
                        .and_then(|m| materials.get(m).copied())
                })
                .unwrap_or([0.74, 0.77, 0.82, 1.0]);

            let (mut tris, src_path) = if let Some(ref fname) = vis.mesh_filename {
                let Some(resolved)=resolve_urdf_mesh_local(base_dir,fname) else {
                    missing_meshes.push(format!("link '{}' -> '{}'", link, fname));
                    continue;
                };
                if !resolved.extension().is_some_and(|s|s.eq_ignore_ascii_case("stl")){
                    return Err(IngestError::MissingAsset(format!("Unsupported mesh for link {link}: {fname} (STL required)")));
                }
                let bytes = std::fs::read(&resolved).map_err(|e| IngestError::Io {
                    path: resolved.display().to_string(),
                    source: e,
                })?;
                let mut t = parse_stl_triangles(&bytes)?;
                if vis.mesh_scale.iter().any(|x|!x.is_finite()||*x==0.){
                    return Err(IngestError::MissingAsset(format!("Invalid mesh scale for {link}")));
                }
                if vis.mesh_scale.iter().product::<f64>()<0. { for tri in &mut t{tri.swap(1,2);} }
                for tri in &mut t {
                    for p in tri.iter_mut() {
                        p[0] *= vis.mesh_scale[0];
                        p[1] *= vis.mesh_scale[1];
                        p[2] *= vis.mesh_scale[2];
                    }
                }
                (t, resolved.display().to_string())
            } else if let Some(sz) = vis.box_size {
                (make_box_triangles(sz), urdf_path.display().to_string())
            } else if let Some((r, l)) = vis.cyl_size {
                (make_cylinder_triangles(r, l, 20), urdf_path.display().to_string())
            } else if let Some(r) = vis.sphere_r {
                (make_sphere_triangles(r), urdf_path.display().to_string())
            } else {
                return Err(IngestError::MissingAsset(format!("Invalid visual geometry on link {link}")));
            };

            if tris.is_empty() {
                return Err(IngestError::MissingAsset(format!("Empty visual on link {link}")));
            }
            for tri in &mut tris {
                for p in tri.iter_mut() {
                    *p = vtf.transform_point(*p).map(|x|x*1000.);
                }
            }

            let part_id = if visuals.len() == 1 {
                link.clone()
            } else {
                format!("{}_v{}", link, vi + 1)
            };
            raw_parts.push(RawPartMesh {
                part_id: part_id.clone(),
                display_name: part_id,
                parent_id: parent_of.get(link).cloned(),
                source_mesh_path: src_path,
                rgba_material: rgba,
                triangles_mm: tris,
            });
        }
    }

    // P0-03: Fail loudly if ANY visual mesh referenced by the URDF is missing!
    if !missing_meshes.is_empty() {
        return Err(IngestError::MissingAsset(format!(
            "E_URDF_MISSING_MESH: URDF {} references {} missing visual mesh(es): {}",
            urdf_path.display(),
            missing_meshes.len(),
            missing_meshes.join(", ")
        )));
    }

    Ok((robot_name, raw_parts))
}

/// Resolve every visual reference locally. Keep the URDF URI in the
/// fingerprint so relocating the same complete package preserves its identity.
pub fn visual_files(path:&Path)->Result<Vec<(String,PathBuf)>>{
    let robot=parse_robot(path)?;
    let dir=path.parent().unwrap_or_else(||Path::new("."));
    let mut files=BTreeMap::new();
    if robot.link_visuals.values().all(|items|items.is_empty()){
        return Err(IngestError::MissingAsset("No URDF visuals".into()));
    }
    for link in robot.link_order {
        for v in &robot.link_visuals[&link] {
            if let Some(name)=&v.mesh_filename{
                let file=resolve_urdf_mesh_local(dir,name)
                    .filter(|f|f.extension().is_some_and(|s|s.eq_ignore_ascii_case("stl")))
                    .ok_or_else(||IngestError::MissingAsset(format!("E_URDF_MISSING_MESH: {link} -> {name}")))?;
                files.insert(name.clone(),file);
            }
        }
    }
    Ok(files.into_iter().collect())
}

/// File closure for portable projects. Collision proxies and texture
/// images affect the handoff even though they are not billable parts.
pub fn referenced_files(path:&Path)->Result<Vec<(String,PathBuf)>>{
    let mut files:BTreeMap<_,_>=visual_files(path)?.into_iter().collect();
    let dir=path.parent().unwrap_or_else(|| Path::new("."));
    let xml=std::fs::read_to_string(path).map_err(|source|IngestError::Io{path:path.display().to_string(),source})?;
    for e in Reader::from_str(&xml){
        let Event::StartElement{name,attributes,..}=e.map_err(|source|IngestError::Xml{path:path.display().to_string(),message:source.to_string()})? else{continue};
        let role=name.local_name.as_str();
        if !matches!(role,"mesh"|"texture"){continue}
        let Some(uri)=get_attr(&attributes,"filename") else{
            if role=="texture"{continue}
            return Err(IngestError::MissingAsset("Mesh without filename".into()))
        };
        if files.contains_key(&uri){continue}
        let file=resolve_urdf_mesh_local(dir,&uri).ok_or_else(||IngestError::MissingAsset(
            format!("E_URDF_MISSING_ASSET: {role} → {uri}")))?;
        let ext=file.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        if !matches!((role,ext.as_str()),("mesh","stl")|("texture","png"|"jpg"|"jpeg")){
            return Err(IngestError::MissingAsset(format!("Unsupported URDF {role}: {uri}")))
        }
        files.insert(uri,file);
    }
    Ok(files.into_iter().collect())
}

pub fn has_local_visuals(urdf:&Path)->bool{referenced_files(urdf).is_ok()}

pub fn source_sha256(path:&Path)->Result<String>{
    use sha2::{Sha256,Digest};
    let mut h=Sha256::new();
    let files:Vec<(String,PathBuf)>=if path.is_dir(){
        h.update(b"solid-stl-dir-v1");
        let f=stl_files(path)?;
        if f.is_empty(){return Err(IngestError::MissingAsset("No STL files".into()))}
        f.into_iter().map(|p|(p.file_name().unwrap_or_default().to_string_lossy().into_owned(),p)).collect()
    }else if path.extension().is_some_and(|e|e.eq_ignore_ascii_case("urdf")||e.eq_ignore_ascii_case("xml")){
        h.update(b"solid-urdf-visuals-v1");
        h.update(crate::sha256_file(path)?.1);
        referenced_files(path)?
    }else{return Ok(crate::sha256_file(path)?.1)};
    for (name,file) in files{
        h.update((name.len() as u64).to_le_bytes());
        h.update(name.as_bytes());
        h.update(crate::sha256_file(&file)?.1);
    }
    Ok(crate::hex_encode(&h.finalize()))
}

pub(crate) fn stl_files(dir:&Path)->Result<Vec<PathBuf>>{
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| IngestError::Io {
            path: dir.display().to_string(),
            source: e,
        })?
        .map(|e|e.map(|e|e.path()).map_err(|source|IngestError::Io{path:dir.display().to_string(),source}))
        .collect::<Result<Vec<_>>>()?.into_iter()
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .map(|e| e.to_string_lossy().eq_ignore_ascii_case("stl"))
                    .unwrap_or(false)
        })
        .collect();
    files.sort();
    Ok(files)
}

fn load_stl_directory(dir: &Path) -> Result<Vec<RawPartMesh>> {
    let files=stl_files(dir)?;
    let mut parts = Vec::new();
    for f in files {
        let stem = f
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "part".to_string());
        let bytes = std::fs::read(&f).map_err(|e| IngestError::Io {
            path: f.display().to_string(),
            source: e,
        })?;
        let tris = parse_stl_triangles(&bytes)?;
        if tris.is_empty(){return Err(IngestError::MissingAsset(format!("Empty STL {}",f.display())))}
        {
            parts.push(RawPartMesh {
                part_id: stem.clone(),
                display_name: stem,
                parent_id: None,
                source_mesh_path: f.display().to_string(),
                rgba_material: [0.76, 0.79, 0.84, 1.0],
                triangles_mm: tris,
            });
        }
    }
    Ok(parts)
}

/// Parse a single `.stl` file (binary or ASCII).
/// - If ASCII STL has multiple named `solid <name> ... endsolid` blocks, preserves each block as its own `PartNode`!
/// - Otherwise detects disconnected manifold shells cleanly so multi-body binary STLs unpack into distinct parts!
fn load_stl_file_parts(path: &Path, stem: &str) -> Result<Vec<RawPartMesh>> {
    let bytes = std::fs::read(path).map_err(|e| IngestError::Io {
        path: path.display().to_string(),
        source: e,
    })?;
    let src_str = path.display().to_string();

    // Try multi-solid ASCII STL first if it is not binary STL.
    if !is_binary_stl(&bytes) {
        if let Ok(text) = std::str::from_utf8(&bytes) {
            let named = parse_ascii_stl_named_solids(text);
            if named.len() > 1 {
                return Ok(named
                    .into_iter()
                    .enumerate()
                    .map(|(i, (name, tris))| {
                        let pid = if name.is_empty() {
                            format!("{}_part_{:02}", stem, i + 1)
                        } else {
                            name
                        };
                        RawPartMesh {
                            part_id: pid.clone(),
                            display_name: pid,
                            parent_id: None,
                            source_mesh_path: src_str.clone(),
                            rgba_material: [0.76, 0.79, 0.84, 1.0],
                            triangles_mm: tris,
                        }
                    })
                    .collect());
            }
        }
    }

    let tris = parse_stl_triangles(&bytes)?;
    if tris.is_empty() {
        return Ok(Vec::new());
    }

    let components = split_connected_components(&tris);
    if components.len() <= 1 {
        return Ok(vec![RawPartMesh {
            part_id: stem.to_string(),
            display_name: stem.to_string(),
            parent_id: None,
            source_mesh_path: src_str,
            rgba_material: [0.76, 0.79, 0.84, 1.0],
            triangles_mm: tris,
        }]);
    }

    Ok(components
        .into_iter()
        .enumerate()
        .map(|(i, comp_tris)| {
            let pid = format!("{}_part_{:02}", stem, i + 1);
            RawPartMesh {
                part_id: pid.clone(),
                display_name: pid,
                parent_id: None,
                source_mesh_path: src_str.clone(),
                rgba_material: [0.76, 0.79, 0.84, 1.0],
                triangles_mm: comp_tris,
            }
        })
        .collect())
}

fn load_step_assembly(step_path: &Path, out_dir:&Path) -> Result<Vec<RawPartMesh>> {
    // Locate native solid-occt-cli (env override, out/bin, or build tree).
    let sw_home = solid_domain::resolve_solidworks_home();
    let occt_bin = std::env::var("SOLID_OCCT_CLI")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            [
                sw_home.join("out/bin/solid-occt-cli"),
                sw_home.join("bin/solid-occt-cli"),
                sw_home.join("engine/tools/solid-occt-cli/build/solid-occt-cli"),
            ]
            .into_iter()
            .find(|p| p.is_file())
        });

    let Some(bin) = occt_bin else {
        // P0-03: NEVER fabricate an 800x800x800 mm 12-triangle dummy cube!
        return Err(IngestError::MissingAsset(format!(
            "E_CAD_IMPORT_FAILED: STEP tessellation for {} requires solid-occt-cli / OCCT runtime (helper binary not found; refusing to synthesize dummy cube geometry)",
            step_path.display()
        )));
    };

    let result=solid_geometry::step::tessellate(&bin,step_path,&out_dir.join("step_tess"),
        solid_geometry::step::DEFAULT_DEFLECTION).map_err(|e| IngestError::MissingAsset(format!("E_CAD_IMPORT_FAILED: {e}")))?;
    step_parts(&result.manifest)
}

/// Decode the same verified tessellation for desktop and engine import.
pub fn step_parts(manifest:&solid_geometry::step::Manifest)->Result<Vec<RawPartMesh>>{
    manifest.parts.iter().map(|part|{
        let bytes=std::fs::read(&part.stl_path).map_err(|source| IngestError::Io{path:part.stl_path.clone(),source})?;
        let triangles_mm=parse_stl_triangles(&bytes)?;
        if triangles_mm.len()!=part.triangle_count {
            return Err(IngestError::MissingAsset(format!("Incomplete STEP mesh: {}",part.part_id)));
        }
        Ok(RawPartMesh{part_id:part.part_id.clone(),display_name:part.name.clone(),parent_id:None,
            source_mesh_path:part.source().to_owned(),rgba_material:[0.76,0.79,0.84,1.0],triangles_mm})
    }).collect()
}

// =============================================================================
// Pure-Rust STL Parsing, Connected-Component Splitting & 4x4 FK Math Helpers
// =============================================================================

fn is_binary_stl(bytes: &[u8]) -> bool {
    if bytes.len() < 84 {
        return false;
    }
    let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    84 + n * 50 == bytes.len()
}

pub fn parse_stl_triangles(bytes: &[u8]) -> Result<Vec<[[f64; 3]; 3]>> {
    if is_binary_stl(bytes) {
        let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        let mut tris = Vec::with_capacity(n);
        for i in 0..n {
            let off = 84 + i * 50 + 12;
            let mut tri = [[0.0_f64; 3]; 3];
            for (v, slot) in tri.iter_mut().enumerate() {
                let vo = off + v * 12;
                slot[0] = f32::from_le_bytes(bytes[vo..vo + 4].try_into().unwrap()) as f64;
                slot[1] = f32::from_le_bytes(bytes[vo + 4..vo + 8].try_into().unwrap()) as f64;
                slot[2] = f32::from_le_bytes(bytes[vo + 8..vo + 12].try_into().unwrap()) as f64;
            }
            tris.push(tri);
        }
        return Ok(tris);
    }

    let text = std::str::from_utf8(bytes).map_err(|_| IngestError::Io {
        path: "<stl>".to_string(),
        source: std::io::Error::other("STL is neither valid binary nor UTF-8 ASCII"),
    })?;
    let mut tris = Vec::new();
    let mut cur = Vec::with_capacity(3);
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("vertex") {
            let vals: Vec<f64> = rest
                .split_whitespace()
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
            if vals.len() == 3 {
                cur.push([vals[0], vals[1], vals[2]]);
            }
        } else if t.starts_with("endfacet") {
            if cur.len() == 3 {
                tris.push([cur[0], cur[1], cur[2]]);
            }
            cur.clear();
        }
    }
    Ok(tris)
}

fn parse_ascii_stl_named_solids(text: &str) -> Vec<(String, Vec<[[f64; 3]; 3]>)> {
    let mut out = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur_tris: Vec<[[f64; 3]; 3]> = Vec::new();
    let mut cur_v: Vec<[f64; 3]> = Vec::with_capacity(3);
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("solid") {
            if cur_name.is_none() {
                cur_name = Some(rest.trim().to_string());
                cur_tris.clear();
            }
        } else if t.starts_with("endsolid") {
            if let Some(name) = cur_name.take() {
                if !cur_tris.is_empty() {
                    out.push((name, std::mem::take(&mut cur_tris)));
                }
            }
        } else if let Some(rest) = t.strip_prefix("vertex") {
            let vals: Vec<f64> = rest
                .split_whitespace()
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
            if vals.len() == 3 {
                cur_v.push([vals[0], vals[1], vals[2]]);
            }
        } else if t.starts_with("endfacet") {
            if cur_v.len() == 3 {
                cur_tris.push([cur_v[0], cur_v[1], cur_v[2]]);
            }
            cur_v.clear();
        }
    }
    if let Some(name) = cur_name {
        if !cur_tris.is_empty() {
            out.push((name, cur_tris));
        }
    }
    out
}

// Unitless STL uses the same millimetre convention as the desktop importer.
fn split_connected_components(
    tris: &[[[f64; 3]; 3]],
) -> Vec<Vec<[[f64; 3]; 3]>> {
    let mut qmap: HashMap<(u64, u64, u64), usize> = HashMap::with_capacity(tris.len());
    let mut parent: Vec<usize> = Vec::with_capacity(tris.len());
    let mut tri_v0: Vec<usize> = Vec::with_capacity(tris.len());

    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    fn union(p: &mut [usize], a: usize, b: usize) {
        let ra = find(p, a);
        let rb = find(p, b);
        if ra != rb {
            p[ra] = rb;
        }
    }

    for tri in tris {
        let mut ids = [0usize; 3];
        for (k, p) in tri.iter().enumerate() {
            // Distinct nearby components must survive even microscopic gaps.
            let bits=|x:f64|if x==0. {0}else{x.to_bits()};
            let key=(bits(p[0]),bits(p[1]),bits(p[2]));
            let id = *qmap.entry(key).or_insert_with(|| {
                let next = parent.len();
                parent.push(next);
                next
            });
            ids[k] = id;
        }
        union(&mut parent, ids[0], ids[1]);
        union(&mut parent, ids[1], ids[2]);
        tri_v0.push(ids[0]);
    }

    let mut groups: HashMap<usize, Vec<[[f64; 3]; 3]>> = HashMap::new();
    for (ti, &v0) in tri_v0.iter().enumerate() {
        let r = find(&mut parent, v0);
        groups.entry(r).or_default().push(tris[ti]);
    }

    let mut comps: Vec<Vec<[[f64; 3]; 3]>> = groups
        .into_values()
        .collect();
    // STL does not label voids. An inward closed shell completely inside
    // another closed body models a cavity, not another item on the BOM.
    if comps.len()>1 {
        let signed=|g:&Vec<[[f64;3];3]>|{
            let c=g[0][0];
            g.iter().map(|t|{
                let [a,b,d]=t.map(|p|[p[0]-c[0],p[1]-c[1],p[2]-c[2]]);
                a[0]*(b[1]*d[2]-b[2]*d[1])+a[1]*(b[2]*d[0]-b[0]*d[2])+a[2]*(b[0]*d[1]-b[1]*d[0])
            }).sum::<f64>()
        };
        let vol=comps.iter().map(signed).collect::<Vec<_>>();
        let mut attach=vec![];
        for (i,&v) in vol.iter().enumerate().filter(|(_,v)|**v<0.){
            let convert=|g:&Vec<[[f64;3];3]>|g.iter().map(|t|t.map(|p|p.map(|x|x as f32))).collect::<Vec<_>>();
            let inner=convert(&comps[i]);
            let enclosing=vol.iter().enumerate().filter(|(j,w)|**w> -v && solid_geometry::dfm::encloses_void(&convert(&comps[*j]),&inner))
                .min_by(|a,b|a.1.total_cmp(b.1));
            if let Some((j,_))=enclosing{attach.push((i,j));}
        }
        attach.sort_by_cached_key(|(i,_)|compute_tris_geometry_sha256(&comps[*i]));
        for (i,j) in attach{let cavity=std::mem::take(&mut comps[i]);comps[j].extend(cavity);}
        comps.retain(|v|!v.is_empty());
    }
    // P0-02: 100% deterministic component ordering invariant under HashMap seed & triangle reordering!
    comps.sort_by_cached_key(|g| {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for t in g {
            for p in t {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        let c = [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1]), 0.5 * (lo[2] + hi[2])];
        let mut v6 = 0.0_f64;
        for t in g {
            let a = [t[0][0] - c[0], t[0][1] - c[1], t[0][2] - c[2]];
            let b = [t[1][0] - c[0], t[1][1] - c[1], t[1][2] - c[2]];
            let d = [t[2][0] - c[0], t[2][1] - c[1], t[2][2] - c[2]];
            v6 += a[0] * (b[1] * d[2] - b[2] * d[1])
                + a[1] * (b[2] * d[0] - b[0] * d[2])
                + a[2] * (b[0] * d[1] - b[1] * d[0]);
        }
        let vol_q = ((v6.abs() / 6000.0) * 1000.0).round() as i64;
        let lo_q = [(lo[0] * 100.0).round() as i64, (lo[1] * 100.0).round() as i64, (lo[2] * 100.0).round() as i64];
        let hi_q = [(hi[0] * 100.0).round() as i64, (hi[1] * 100.0).round() as i64, (hi[2] * 100.0).round() as i64];
        let digest = compute_tris_geometry_sha256(g);
        (lo_q, hi_q, vol_q, g.len(), digest)
    });
    comps
}

fn make_sphere_triangles(r:f64)->Vec<[[f64;3];3]>{
    use std::f64::consts::PI;
    let point=|i:usize,j:usize|{
        if i==0{return [0.,0.,-r]}
        if i==16{return [0.,0.,r]}
        let lat=PI*(i as f64/16.-0.5);
        let lon=PI*(j%32) as f64/16.;
        [r*lat.cos()*lon.cos(),r*lat.cos()*lon.sin(),r*lat.sin()]
    };
    let mut tris=Vec::new();
    for i in 0..16{for j in 0..32{
        let a=point(i,j);let b=point(i,j+1);let c=point(i+1,j+1);let d=point(i+1,j);
        if i>0{tris.push([a,b,c]);}
        if i<15{tris.push([a,c,d]);}
    }}
    tris
}

/// Write a watertight box mesh centered at origin with dimensions `size`.
pub fn make_box_triangles(size: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
    let hx = size[0] * 0.5;
    let hy = size[1] * 0.5;
    let hz = size[2] * 0.5;
    let v = [
        [-hx, -hy, -hz],
        [hx, -hy, -hz],
        [hx, hy, -hz],
        [-hx, hy, -hz],
        [-hx, -hy, hz],
        [hx, -hy, hz],
        [hx, hy, hz],
        [-hx, hy, hz],
    ];
    let idx = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [1, 2, 6],
        [1, 6, 5],
        [3, 0, 4],
        [3, 4, 7],
    ];
    idx.iter().map(|&[a, b, c]| [v[a], v[b], v[c]]).collect()
}

/// Write a watertight closed cylinder centered at origin along Z.
pub fn make_cylinder_triangles(radius: f64, height: f64, segs: usize) -> Vec<[[f64; 3]; 3]> {
    let n = segs.max(8);
    let hz = height * 0.5;
    let mut tris = Vec::with_capacity(n * 4);
    let top_c = [0.0, 0.0, hz];
    let bot_c = [0.0, 0.0, -hz];
    for i in 0..n {
        let a0 = (i as f64 / n as f64) * std::f64::consts::TAU;
        let a1 = (((i + 1) % n) as f64 / n as f64) * std::f64::consts::TAU;
        let b0 = [radius * a0.cos(), radius * a0.sin(), -hz];
        let b1 = [radius * a1.cos(), radius * a1.sin(), -hz];
        let t0 = [radius * a0.cos(), radius * a0.sin(), hz];
        let t1 = [radius * a1.cos(), radius * a1.sin(), hz];
        tris.push([bot_c, b1, b0]);
        tris.push([top_c, t0, t1]);
        tris.push([b0, b1, t1]);
        tris.push([b0, t1, t0]);
    }
    tris
}

#[derive(Debug, Clone, Copy)]
struct Mat4([[f64; 4]; 4]);

impl Mat4 {
    fn identity() -> Self {
        Self([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    fn from_xyz_rpy(xyz: [f64; 3], rpy: [f64; 3]) -> Self {
        let (sr, cr) = rpy[0].sin_cos();
        let (sp, cp) = rpy[1].sin_cos();
        let (sy, cy) = rpy[2].sin_cos();
        Self([
            [cy * cp, cy * sp * sr - sy * cr, cy * sp * cr + sy * sr, xyz[0]],
            [sy * cp, sy * sp * sr + cy * cr, sy * sp * cr - cy * sr, xyz[1]],
            [-sp, cp * sr, cp * cr, xyz[2]],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    fn mul(&self, rhs: &Self) -> Self {
        let mut out = [[0.0; 4]; 4];
        for r in 0..4 {
            for c in 0..4 {
                out[r][c] = self.0[r][0] * rhs.0[0][c]
                    + self.0[r][1] * rhs.0[1][c]
                    + self.0[r][2] * rhs.0[2][c]
                    + self.0[r][3] * rhs.0[3][c];
            }
        }
        Self(out)
    }

    fn transform_point(&self, p: [f64; 3]) -> [f64; 3] {
        [
            self.0[0][0] * p[0] + self.0[0][1] * p[1] + self.0[0][2] * p[2] + self.0[0][3],
            self.0[1][0] * p[0] + self.0[1][1] * p[1] + self.0[1][2] * p[2] + self.0[1][3],
            self.0[2][0] * p[0] + self.0[2][1] * p[1] + self.0[2][2] * p[2] + self.0[2][3],
        ]
    }
}

/// Case-insensitive file lookup: fast exact check first, then matches filename case-insensitively
/// in the parent directory (handles `.stl` vs `.STL` and mixed-case asset names cleanly).
fn find_file_case_insensitive(candidate: &Path) -> Option<PathBuf> {
    if candidate.is_file() {
        return Some(candidate.to_path_buf());
    }
    let fname = candidate.file_name()?.to_str()?;
    let parent = candidate.parent()?;
    if !parent.is_dir() {
        return None;
    }
    let entries = std::fs::read_dir(parent).ok()?;
    for ent in entries.flatten() {
        let p = ent.path();
        if p.is_file() && ent.file_name().to_string_lossy().eq_ignore_ascii_case(fname) {
            return Some(p);
        }
    }
    None
}

/// Build ordered relative path candidates from a URDF `<mesh filename="...">` attribute,
/// handling `file://`, `package://pkg/...`, triple-slash `package:///foo.stl`, and relative paths.
fn urdf_mesh_rel_candidates(raw: &str) -> (Option<PathBuf>, Vec<String>) {
    let trimmed = raw.trim().trim_matches('\r');
    let cleaned = if let Some(after) = trimmed.strip_prefix("file://") {
        after.trim()
    } else {
        trimmed
    };
    if cleaned.is_empty() {
        return (None, Vec::new());
    }

    let mut abs_cand: Option<PathBuf> = None;
    let mut rels: Vec<String> = Vec::new();
    let mut push_unique = |s: String| {
        if !s.is_empty() && !rels.iter().any(|existing| existing == &s) {
            rels.push(s);
        }
    };

    if let Some(rest) = cleaned.strip_prefix("package://") {
        let after = rest.trim_start_matches('/');
        if !after.is_empty() {
            push_unique(after.to_string());
            if let Some((_, tail)) = after.split_once('/') {
                let tail = tail.trim_start_matches('/');
                if !tail.is_empty() {
                    push_unique(tail.to_string());
                    push_unique(format!("assets/{tail}"));
                    push_unique(format!("meshes/{tail}"));
                }
            }
            push_unique(format!("assets/{after}"));
            push_unique(format!("meshes/{after}"));
        }
    } else {
        let p = Path::new(cleaned);
        if p.is_absolute() {
            abs_cand = Some(p.to_path_buf());
        } else {
            let rel = cleaned.strip_prefix("./").unwrap_or(cleaned);
            push_unique(rel.to_string());
            push_unique(format!("assets/{rel}"));
            push_unique(format!("meshes/{rel}"));
        }
    }
    (abs_cand, rels)
}

/// Preserve the source XML and URI in the source digest, even for absolute
/// filenames. The separate URI directory distinguishes identical basenames.
pub(crate) fn archived_absolute(raw: &str) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let (absolute, _) = urdf_mesh_rel_candidates(raw);
    let path = absolute?;
    let key = format!("{:x}", Sha256::digest(raw.as_bytes()));
    Some(Path::new("solid-absolute").join(key).join(path.file_name()?))
}

// Both a principal assembly and a supplementary assembly live under a
// content-addressed project directory. Resolve their dependencies only
// within that directory. A deleted asset cannot fall back to a live copy.
fn source_archive_root(dir: &Path) -> Option<&Path> {
    dir.ancestors().find(|root| {
        let hash = root.file_name().and_then(|s|s.to_str()).unwrap_or("");
        hash.len() == 64 && hash.bytes().all(|b|b.is_ascii_hexdigit())
            && root.parent().is_some_and(|p| p.ends_with("01_brief") || p.ends_with("01_brief/references"))
    })
}

/// Resolve URDF mesh and texture names in the same context used for import,
/// archival, hashing and handoff.
pub fn resolve_urdf_mesh_local(urdf_dir: &Path, raw: &str) -> Option<PathBuf> {
    let (abs_cand, rels) = urdf_mesh_rel_candidates(raw);
    let archive = source_archive_root(urdf_dir);
    let find = |path: &Path| {
        let file = find_file_case_insensitive(path)?;
        if let Some(root) = archive {
            if !file.canonicalize().ok()?.starts_with(root.canonicalize().ok()?) {return None;}
        }
        Some(file)
    };
    if let Some(abs) = abs_cand {
        if archive.is_some() {
            return find(&urdf_dir.join(archived_absolute(raw)?));
        }
        return find(&abs);
    }
    for root in std::iter::once(urdf_dir).chain(urdf_dir.parent()) {
        for rel in &rels {
            if let Some(found) = find(&root.join(rel)) {
                return Some(found);
            }
        }
    }
    None
}

fn get_attr(e: &[xml::attribute::OwnedAttribute], name: &str) -> Option<String> {
    e.iter().find(|a|a.name.local_name==name).map(|a|a.value.clone())
}

#[path="three_mf.rs"]
mod three_mf;
use three_mf::load_3mf_assembly;
pub use three_mf::{read_powder_objects,PowderObject};

fn parse_vec3(s:&str)->Result<[f64;3]>{
    let values=s.split_whitespace().map(|s|s.parse::<f64>()).collect::<std::result::Result<Vec<_>,_>>();
    let values=values.map_err(|_|IngestError::MissingAsset(format!("Invalid URDF vector {s}")))?;
    if values.len()!=3 || values.iter().any(|v|!v.is_finite()){
        return Err(IngestError::MissingAsset(format!("Invalid URDF vector {s}")));
    }
    Ok([values[0],values[1],values[2]])
}

fn positive_dimension(e:&[xml::attribute::OwnedAttribute],name:&str)->Result<f64>{
    get_attr(e,name).and_then(|s|s.parse::<f64>().ok()).filter(|x|x.is_finite()&&*x>0.)
        .ok_or_else(||IngestError::MissingAsset(format!("Missing or invalid URDF {name}")))
}

fn parse_rgba(s: &str) -> [f32; 4] {
    let vals: Vec<f32> = s
        .split_whitespace()
        .filter_map(|x| x.parse::<f32>().ok())
        .collect();
    match vals.len() {
        4.. => [vals[0], vals[1], vals[2], vals[3]],
        3 => [vals[0], vals[1], vals[2], 1.0],
        _ => [0.75, 0.78, 0.84, 1.0],
    }
}

fn member_id(label:&str,index:usize,ids:&mut std::collections::HashSet<String>)->String{
    let base=sanitize_id(label,index);
    let mut id=base.clone();
    let mut n=2;
    while !ids.insert(id.clone()){id=format!("{base}_{n}");n+=1;}
    id
}

// Match the exact ID allocation of read_geometry_with_units, including
// collisions, translated names, and multiple visual elements per link.
fn visual_members(order:&[String],links:&HashMap<String,Vec<UrdfVisualSpec>>)->HashMap<String,Vec<String>>{
    let mut ids=std::collections::HashSet::new();
    let mut out=HashMap::new();
    for link in order {
        let n=links[link].len();
        let names=(1..=n).map(|i|{
            let raw=if n==1{link.clone()}else{format!("{link}_v{i}")};
            member_id(&raw,ids.len()+1,&mut ids)
        }).collect();
        out.insert(link.clone(),names);
    }
    out
}

fn sanitize_id(raw: &str, fallback_idx: usize) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else if ch.is_whitespace() || ch == '.' || ch == '/' {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        format!("part_{:02}", fallback_idx)
    } else {
        trimmed
    }
}

fn atomic_write(target: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| IngestError::Io {
            path: parent.display().to_string(),
            source: e,
        })?;
    }
    let fname = target
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "out.bin".to_string());
    let tmp = target.with_file_name(format!(".{}.tmp", fname));
    std::fs::write(&tmp, bytes).map_err(|e| IngestError::Io {
        path: tmp.display().to_string(),
        source: e,
    })?;
    std::fs::rename(&tmp, target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        IngestError::Io {
            path: target.display().to_string(),
            source: e,
        }
    })
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
#[cfg(test)]
mod tests {
    use super::*;

    fn write_ascii_solid(out: &mut String, name: &str, tris: &[[[f64; 3]; 3]], shift: [f64; 3]) {
        out.push_str(&format!("solid {}\n", name));
        for &[a, b, c] in tris {
            let p0 = [a[0] + shift[0], a[1] + shift[1], a[2] + shift[2]];
            let p1 = [b[0] + shift[0], b[1] + shift[1], b[2] + shift[2]];
            let p2 = [c[0] + shift[0], c[1] + shift[1], c[2] + shift[2]];
            out.push_str("  facet normal 0 0 1\n    outer loop\n");
            out.push_str(&format!("      vertex {:.4} {:.4} {:.4}\n", p0[0], p0[1], p0[2]));
            out.push_str(&format!("      vertex {:.4} {:.4} {:.4}\n", p1[0], p1[1], p1[2]));
            out.push_str(&format!("      vertex {:.4} {:.4} {:.4}\n", p2[0], p2[1], p2[2]));
            out.push_str("    endloop\n  endfacet\n");
        }
        out.push_str(&format!("endsolid {}\n", name));
    }

    #[test]
    fn universal_loader_auto_detects_tiny_washer_and_quotes_synthetic_non_adora_stl() {
        let tmp = std::env::temp_dir().join(format!(
            "solid_v2_synth_stl_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let stl_path = tmp.join("drone_gimbal.stl");
        let mut ascii = String::new();
        // 1. Housing cover (140 x 90 x 45 mm)
        write_ascii_solid(
            &mut ascii,
            "gimbal_housing",
            &make_box_triangles([140.0, 90.0, 45.0]),
            [0.0, 0.0, 22.5],
        );
        // 2. Motor mount bracket (44 x 36 x 18 mm)
        write_ascii_solid(
            &mut ascii,
            "motor_mount",
            &make_box_triangles([44.0, 36.0, 18.0]),
            [0.0, 0.0, 62.0],
        );
        // 3. Tiny M3 washer (10 mm diameter x 1.5 mm thick -> ~0.12 cm^3!)
        write_ascii_solid(
            &mut ascii,
            "m3_washer",
            &make_cylinder_triangles(5.0, 1.5, 16),
            [18.0, 0.0, 72.0],
        );
        std::fs::write(&stl_path, ascii).unwrap();

        let loaded = load_universal_assembly(&stl_path, 200, &tmp.join("out"), None).unwrap();
        assert_eq!(loaded.assembly.parts.len(), 3);
        assert_eq!(loaded.assembly.source_format, "stl");

        let washer = loaded
            .assembly
            .parts
            .iter()
            .find(|p| p.part_id == "m3_washer")
            .expect("washer part must exist");
        assert!(washer.metrics.is_tiny_hardware);
        assert_eq!(washer.recommended_process, ProcessKind::StandardHardware);
        assert!(washer.metrics.volume_cm3 < 0.8);

        for p in &loaded.assembly.parts {
            let mb = std::fs::read(&p.meshbin_path).unwrap();
            assert_eq!(&mb[0..4], b"SM3D");
            assert_eq!(u32::from_le_bytes(mb[4..8].try_into().unwrap()), 2);
            let ntris = u32::from_le_bytes(mb[8..12].try_into().unwrap()) as usize;
            assert_eq!(mb.len(), 12 + ntris * 72);
            assert_eq!(p.options.len(), 6);
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn universal_loader_parses_real_adora_nano_urdf_when_present() {
        let urdf = solid_domain::resolve_solidworks_home()
            .join("refs/adora-nano/adora_nano/adora_nano.urdf");
        if !urdf.is_file() {
            return;
        }
        let tmp = std::env::temp_dir().join(format!(
            "solid_v2_adora_urdf_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let loaded = load_universal_assembly(&urdf, 200, &tmp, None).unwrap();
        assert_eq!(loaded.assembly.source_format, "urdf");
        assert!(
            loaded.assembly.parts.len() >= 20,
            "expected >= 20 URDF visual parts, got {}",
            loaded.assembly.parts.len()
        );
        assert!(loaded.assembly_json_path.is_file());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
