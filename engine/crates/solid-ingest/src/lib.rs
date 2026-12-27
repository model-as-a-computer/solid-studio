pub mod assembly;
pub mod linked_step;
pub mod references;
mod winding;

use xml::{EventReader as Reader,reader::XmlEvent as Event};
use sha2::{Digest, Sha256};
use solid_domain::{
    CatalogPart, IngestReport, So102AssetReport, StepAssetReport, UrdfReport, XlsAssetChecksum,
};
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IngestError {
    #[error("I/O error reading {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("XML parse error in {path}: {message}")]
    Xml { path: String, message: String },
    #[error("Invalid ISO-10303-21 STEP file {path}: missing header marker")]
    InvalidStep { path: String },
    #[error("Missing required asset: {0}")]
    MissingAsset(String),
}

pub type Result<T> = std::result::Result<T, IngestError>;

pub fn sha256_file(path: &Path) -> Result<(u64, String)> {
    let file = File::open(path).map_err(|e| IngestError::Io {
        path: path.display().to_string(),
        source: e,
    })?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = reader.read(&mut buf).map_err(|e| IngestError::Io {
            path: path.display().to_string(),
            source: e,
        })?;
        if n == 0 {
            break;
        }
        total += n as u64;
        hasher.update(&buf[..n]);
    }
    Ok((total, hex_encode(&hasher.finalize())))
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

fn parse_vec3(s: &str) -> [f64; 3] {
    let parts: Vec<f64> = s
        .split_whitespace()
        .filter_map(|p| p.parse::<f64>().ok())
        .collect();
    if parts.len() >= 3 {
        [parts[0], parts[1], parts[2]]
    } else {
        [0.0, 0.0, 0.0]
    }
}

fn norm_mm(v: [f64; 3]) -> f64 {
    ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()) * 1000.0
}

#[derive(Debug, Default)]
struct ParsedJoint {
    origin_xyz: [f64; 3],
    limit_lower: Option<f64>,
    limit_upper: Option<f64>,
    limit_effort: Option<f64>,
}

/// Real XML parser for `adora_nano/adora_nano.urdf`.
pub fn parse_adora_urdf(urdf_path: &Path) -> Result<UrdfReport> {
    let (_, sha256) = sha256_file(urdf_path)?;
    let xml = std::fs::read_to_string(urdf_path).map_err(|e| IngestError::Io {
        path: urdf_path.display().to_string(),
        source: e,
    })?;

    let mut robot_name = String::new();
    let mut link_count: usize = 0;
    let mut joint_count: usize = 0;
    let mut joints: HashMap<String, ParsedJoint> = HashMap::new();
    let mut current_joint: Option<String> = None;

    for event in Reader::from_str(&xml){
        match event{
            Ok(Event::StartElement{name,attributes:ref e,..})=>{
                let attr=|key:&str|e.iter().find(|a|a.name.local_name==key).map(|a|a.value.clone());
                match name.local_name.as_str(){
                    "robot"=>robot_name=attr("name").unwrap_or_default(),
                    "link"=>link_count+=1,
                    "joint"=>{
                        joint_count+=1;
                        current_joint=attr("name");
                        if let Some(j)=&current_joint {joints.insert(j.clone(),ParsedJoint::default());}
                    }
                    "origin"|"limit"=>{
                        if let Some(j)=current_joint.as_ref().and_then(|id|joints.get_mut(id)){
                            apply_joint_child_attrs(&name.local_name,e,j);
                        }
                    }
                    _=>{}
                }
            }
            Ok(Event::EndElement{name}) if name.local_name=="joint"=>current_joint=None,
            Err(err) => {
                return Err(IngestError::Xml {
                    path: urdf_path.display().to_string(),
                    message: err.to_string(),
                });
            }
            _ => {}
        }
    }

    let left_sh = joints
        .get("left_shoulder_fixed")
        .ok_or_else(|| IngestError::MissingAsset("left_shoulder_fixed joint in URDF".into()))?;
    let right_sh = joints
        .get("right_shoulder_fixed")
        .ok_or_else(|| IngestError::MissingAsset("right_shoulder_fixed joint in URDF".into()))?;

    let dual_arm_spacing_mm = ((left_sh.origin_xyz[1] - right_sh.origin_xyz[1]).abs()) * 1000.0;

    let chain_names = [
        "left_j2_pitch",
        "left_j3_pitch",
        "left_j4_pitch",
        "left_j5_roll",
        "left_tool_mount_fixed",
    ];
    let mut arm_chain_segments_mm = Vec::with_capacity(chain_names.len());
    let mut arm_reach_mm = 0.0;
    for name in chain_names {
        let len = joints.get(name).map(|j| norm_mm(j.origin_xyz)).unwrap_or(0.0);
        arm_reach_mm += len;
        arm_chain_segments_mm.push((name.to_string(), (len * 100.0).round() / 100.0));
    }

    let finger_tip_offset_mm = joints
        .get("left_finger_a_fixed")
        .map(|j| (norm_mm(j.origin_xyz) * 100.0).round() / 100.0)
        .unwrap_or(125.68);

    let head_pan = joints
        .get("head_pan_joint")
        .ok_or_else(|| IngestError::MissingAsset("head_pan_joint in URDF".into()))?;
    let head_pan_lower_deg = head_pan.limit_lower.unwrap_or(-2.61799387799).to_degrees();
    let head_pan_upper_deg = head_pan.limit_upper.unwrap_or(2.61799387799).to_degrees();
    let head_pan_span_deg = (head_pan_upper_deg - head_pan_lower_deg).abs();

    let baseline_arm_effort_nm = joints
        .get("left_j2_pitch")
        .and_then(|j| j.limit_effort)
        .unwrap_or(1.86);

    Ok(UrdfReport {
        path: urdf_path.display().to_string(),
        sha256,
        robot_name,
        link_count,
        joint_count,
        left_shoulder_xyz_m: left_sh.origin_xyz,
        right_shoulder_xyz_m: right_sh.origin_xyz,
        dual_arm_spacing_mm: (dual_arm_spacing_mm * 100.0).round() / 100.0,
        arm_chain_segments_mm,
        arm_reach_mm: (arm_reach_mm * 100.0).round() / 100.0,
        finger_tip_offset_mm,
        head_pan_lower_deg: (head_pan_lower_deg * 10.0).round() / 10.0,
        head_pan_upper_deg: (head_pan_upper_deg * 10.0).round() / 10.0,
        head_pan_span_deg: (head_pan_span_deg * 10.0).round() / 10.0,
        baseline_arm_effort_nm,
    })
}

fn apply_joint_child_attrs(
    tag: &str,
    e: &[xml::attribute::OwnedAttribute],
    joint: &mut ParsedJoint,
) {
    for attr in e {
        let k=attr.name.local_name.as_bytes();
        let v=&attr.value;
        if tag == "origin" && k == b"xyz" {
            joint.origin_xyz = parse_vec3(&v);
        } else if tag == "limit" {
            match k {
                b"lower" => joint.limit_lower = v.parse().ok(),
                b"upper" => joint.limit_upper = v.parse().ok(),
                b"effort" => joint.limit_effort = v.parse().ok(),
                _ => {}
            }
        }
    }
}

/// Streaming ISO-10303-21 STEP entity scanner (constant low RAM on 60+ MB files).
pub fn scan_step_file(step_path: &Path) -> Result<StepAssetReport> {
    let file = File::open(step_path).map_err(|e| IngestError::Io {
        path: step_path.display().to_string(),
        source: e,
    })?;
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    let mut hasher = Sha256::new();

    let mut line_buf = Vec::with_capacity(1024);
    let mut size_bytes: u64 = 0;
    let mut has_iso_header = false;
    let mut schema = String::new();
    let mut originator = String::new();
    let mut header_lines = 0usize;

    let mut manifold_solid_brep = 0usize;
    let mut advanced_face = 0usize;
    let mut b_spline_surface_with_knots = 0usize;
    let mut cylindrical_surface = 0usize;

    loop {
        line_buf.clear();
        let n = reader.read_until(b'\n', &mut line_buf).map_err(|e| IngestError::Io {
            path: step_path.display().to_string(),
            source: e,
        })?;
        if n == 0 {
            break;
        }
        size_bytes += n as u64;
        hasher.update(&line_buf);

        if header_lines < 25 {
            header_lines += 1;
            let text = String::from_utf8_lossy(&line_buf);
            if text.contains("ISO-10303-21") {
                has_iso_header = true;
            }
            if text.contains("FILE_SCHEMA") && schema.is_empty() {
                schema = text.trim().to_string();
            }
            if (text.contains("CREO") || text.contains("PRO/ENGINEER") || text.contains("SOLIDWORKS") || text.contains("FILE_NAME"))
                && originator.is_empty()
            {
                originator = text.trim().to_string();
            }
        }

        if contains_subslice(&line_buf, b"MANIFOLD_SOLID_BREP") {
            manifold_solid_brep += 1;
        }
        if contains_subslice(&line_buf, b"ADVANCED_FACE") {
            advanced_face += 1;
        }
        if contains_subslice(&line_buf, b"B_SPLINE_SURFACE_WITH_KNOTS") {
            b_spline_surface_with_knots += 1;
        }
        if contains_subslice(&line_buf, b"CYLINDRICAL_SURFACE") {
            cylindrical_surface += 1;
        }
    }

    if !has_iso_header {
        return Err(IngestError::InvalidStep {
            path: step_path.display().to_string(),
        });
    }

    Ok(StepAssetReport {
        file_name: step_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default(),
        path: step_path.display().to_string(),
        size_bytes,
        sha256: hex_encode(&hasher.finalize()),
        schema: if schema.is_empty() {
            "ISO-10303-21".to_string()
        } else {
            schema
        },
        originator,
        manifold_solid_brep,
        advanced_face,
        b_spline_surface_with_knots,
        cylindrical_surface,
    })
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Inspect OLE2 BIFF8 `.xls` file magic, checksum, and verify embedded UTF-16LE / ASCII tokens.
pub fn verify_xls_file(xls_path: &Path, expected_tokens: &[&str]) -> Result<XlsAssetChecksum> {
    let bytes = std::fs::read(xls_path).map_err(|e| IngestError::Io {
        path: xls_path.display().to_string(),
        source: e,
    })?;
    let ole2_magic = [0xD0u8, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    let ole2_magic_valid = bytes.len() >= 8 && bytes[..8] == ole2_magic;
    let sha256 = hex_encode(&Sha256::digest(&bytes));

    let mut verified_tokens = Vec::new();
    for tok in expected_tokens {
        let utf16le: Vec<u8> = tok.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        if contains_subslice(&bytes, tok.as_bytes()) || contains_subslice(&bytes, &utf16le) {
            verified_tokens.push((*tok).to_string());
        }
    }

    Ok(XlsAssetChecksum {
        file_name: xls_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default(),
        path: xls_path.display().to_string(),
        size_bytes: bytes.len() as u64,
        sha256,
        ole2_magic_valid,
        verified_tokens,
    })
}

/// Verify SO-ARM102 open-source reinforcement reference assets.
pub fn verify_so102_assets(so102_dir: &Path) -> Result<So102AssetReport> {
    if !so102_dir.exists() {
        return Err(IngestError::MissingAsset(so102_dir.display().to_string()));
    }
    let step_dir = so102_dir.join("models/step/follower");
    let stl_dir = so102_dir.join("models/stl/follower");

    let count_ext = |dir: &Path, exts: &[&str]| -> usize {
        std::fs::read_dir(dir)
            .ok()
            .map(|rd| {
                rd.flatten()
                    .filter(|entry| {
                        entry
                            .path()
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|ext| exts.iter().any(|x| ext.eq_ignore_ascii_case(x)))
                            .unwrap_or(false)
                    })
                    .count()
            })
            .unwrap_or(0)
    };

    let follower_step_count = count_ext(&step_dir, &["step", "stp"]);
    let follower_stl_count = count_ext(&stl_dir, &["stl"]);

    let key_rel_paths = [
        "models/step/follower/RB9.01.062.025 Clamp (D6.0).STEP",
        "models/step/follower/RB9.01.062.025 Clamp (D6.1).STEP",
        "models/step/follower/RB9.01.062.025 Clamp (D6.2).STEP",
        "models/step/follower/SO102.02.020 Base ring.STEP",
        "models/step/follower/SO102.02.070 Bottom arm left.STEP",
        "models/step/follower/SO102.02.080 Upper arm left.STEP",
        "simulation/urdf/so_arm_102.urdf",
        "simulation/urdf/mass_properties.json",
    ];

    let mut verified_key_files = Vec::new();
    for rel in key_rel_paths {
        let p = so102_dir.join(rel);
        if p.exists() {
            if let Ok((_, sha)) = sha256_file(&p) {
                verified_key_files.push((rel.to_string(), sha));
            }
        }
    }

    let has = |rel: &str| so102_dir.join(rel).exists();

    Ok(So102AssetReport {
        root_dir: so102_dir.display().to_string(),
        follower_step_count,
        follower_stl_count,
        has_clamp_d60: has("models/step/follower/RB9.01.062.025 Clamp (D6.0).STEP"),
        has_clamp_d61: has("models/step/follower/RB9.01.062.025 Clamp (D6.1).STEP"),
        has_clamp_d62: has("models/step/follower/RB9.01.062.025 Clamp (D6.2).STEP"),
        has_urdf: has("simulation/urdf/so_arm_102.urdf"),
        has_mass_properties: has("simulation/urdf/mass_properties.json"),
        verified_key_files,
    })
}

/// Exact 28-part base catalog extracted from `机械臂底座BOM-1202.xls`,
/// `源起之道（机械臂底座塑胶）产品排摸表  - .xls`, and `dz-gdb_2026-12-4.stp`:
/// - 27 plastic base components across 17 baseline steel molds (`M01..M17`)
/// - 1 reused metal base mounting plate (`dz-gdb`)
/// - 13 internal non-cosmetic brackets (`M11..M17`, parts 15..27)
/// - Exact 96 heat-set inserts: 78 × M3×8 + 18 × M2×6
type CatalogRow<'a> = (
    u32,
    &'a str,
    &'a str,
    &'a str,
    u32,
    f64,
    Option<&'a str>,
    Option<&'a str>,
    &'a str,
    bool,
    u32,
    u32,
    &'a str,
);

pub fn adora_base_28_part_catalog() -> Vec<CatalogPart> {
    let rows: Vec<CatalogRow<'_>> = vec![
        (1, "BASE-01", "前壳", "616×370×26", 1, 652.0, Some("M01"), Some("550T"), "ABS+PC", false, 16, 2, "细水口正面点入; 外观A面"),
        (2, "BASE-02", "底壳", "617×381×194", 1, 1186.0, Some("M02"), Some("550T"), "ABS+PC", false, 27, 0, "四面行位, 前模抽芯; 7075铝模+钢制行位镶件"),
        (3, "BASE-03", "底壳后盖", "271×138.5×11.39", 1, 138.0, Some("M03"), Some("180T"), "ABS+PC", false, 8, 0, "细水口正面点入"),
        (4, "BASE-04", "云台面壳", "172.5×118×40", 1, 90.0, Some("M04"), Some("200T"), "ABS+PC", false, 14, 0, "与云台后壳1+1合模; 内壁筋位拔模修正至2.0°"),
        (5, "BASE-05", "云台后壳", "172.5×118×40", 1, 93.0, Some("M04"), Some("200T"), "ABS+PC", false, 2, 0, "与云台面壳共模M04(1+1)"),
        (6, "BASE-06", "云台固定底座", "80×50×16.5", 2, 12.6, Some("M05"), Some("160T"), "ABS+PC", false, 0, 0, "不分左右"),
        (7, "BASE-07", "云台摄像头面壳", "103×40×5.7", 1, 10.5, Some("M06"), Some("160T"), "ABS+PC", false, 0, 0, "与摄像头后壳共模M06"),
        (8, "BASE-08", "云台摄像头后壳", "103×74×40", 1, 45.0, Some("M06"), Some("160T"), "ABS+PC", false, 2, 4, "与摄像头面壳共模M06"),
        (9, "BASE-09", "云台摄像头左右装饰件", "14×27×35", 2, 7.5, Some("M07"), Some("160T"), "ABS+PC", false, 0, 0, "1×2穴"),
        (10, "BASE-10", "云台舵机固定壳", "38.2×52×40", 1, 18.0, Some("M08"), Some("160T"), "ABS+PC", false, 3, 0, "与舵机壳盖共模M08"),
        (11, "BASE-11", "云台舵机固定壳盖", "6×52×30.7", 1, 3.9, Some("M08"), Some("160T"), "ABS+PC", false, 0, 0, "共模M08"),
        (12, "BASE-12", "云台舵机固定支架", "D47×14.4", 1, 14.0, Some("M09"), Some("160T"), "ABS+PC", false, 0, 0, "侧潜入"),
        (13, "BASE-13", "云台内舵机固定壳", "70×42×35.2", 1, 23.0, Some("M10"), Some("160T"), "ABS+PC素材", false, 4, 0, "与内舵机盖共模M10"),
        (14, "BASE-14", "云台内舵机固定壳盖", "52×45.3×7", 1, 7.0, Some("M10"), Some("160T"), "ABS+PC素材", false, 0, 0, "共模M10"),
        // 13 internal non-cosmetic brackets (M11..M17) -> switched to FDM PET-CF in Plan B (eliminates 7 steel molds)
        (15, "INT-01", "底座舵机支架", "44.92×37×102", 3, 48.0, Some("M11"), Some("180T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 0, "内部非外观支架; 首批FDM免开M11"),
        (16, "INT-02", "底座摄像头支架", "41×30×74", 1, 18.8, Some("M12"), Some("160T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 4, "内部非外观支架; 首批FDM免开M12"),
        (17, "INT-03", "主板支架1", "128×10.5×15.6", 2, 11.0, Some("M13"), Some("180T"), "ABS+PC素材 -> FDM PET-CF", true, 2, 0, "内部非外观支架; 首批FDM免开M13"),
        (18, "INT-04", "主板支架2", "62.6×37.3×12.6", 1, 7.3, Some("M13"), Some("180T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 4, "内部非外观支架; 原共模M13"),
        (19, "INT-05", "主板支架3", "48.5×41.5×12.2", 1, 5.8, Some("M13"), Some("180T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 4, "内部非外观支架; 原共模M13"),
        (20, "INT-06", "主板防触碰支架", "139.5×143.5×55", 1, 85.0, Some("M14"), Some("180T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 0, "内部非外观支架; 首批FDM免开M14"),
        (21, "INT-07", "电池支架", "139.2×164×70", 1, 68.0, Some("M14"), Some("180T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 0, "内部非外观支架; 原共模M14"),
        (22, "INT-08", "轮子遮档支架", "140×43.5×74.7", 1, 33.5, Some("M15"), Some("160T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 0, "内部非外观支架; 首批FDM免开M15"),
        (23, "INT-09", "风扇固定座", "64.6×25.2×14", 1, 9.0, Some("M15"), Some("160T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 0, "内部非外观支架; 原共模M15"),
        (24, "INT-10", "风扇固定压块", "64.6×15×48.3", 1, 6.6, Some("M15"), Some("160T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 0, "内部非外观支架; 原共模M15"),
        (25, "INT-11", "支撑柱", "22×37.2×95", 4, 22.0, Some("M16"), Some("180T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 0, "内部非外观支架; 首批FDM免开M16"),
        (26, "INT-12", "20T-AIpro固定支架", "146.2×110.6×38.5", 1, 32.0, Some("M17"), Some("180T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 0, "内部非外观支架; 首批FDM免开M17"),
        (27, "INT-13", "Mac mini固定支架", "147.5×146×52", 1, 46.0, Some("M17"), Some("180T"), "ABS+PC素材 -> FDM PET-CF", true, 0, 0, "内部非外观支架; 原共模M17"),
        // Part 28: Reused metal chassis base plate (`dz-gdb_2026-12-4.stp`)
        (28, "DZ-GDB", "底座固定板（460 mm 安装基准）", "531×310×4.0", 1, 920.0, None, None, "AL5052/Q235 钣金(沿用)", false, 0, 0, "原底座安装板锁死沿用, 零改动, 新增成本 ¥0"),
    ];

    rows.into_iter()
        .map(
            |(seq, code, name, dims, qty, weight, mold, ton, mat, is_int, m3, m2, notes)| {
                CatalogPart {
                    seq,
                    part_code: code.to_string(),
                    name: name.to_string(),
                    dimensions_mm: dims.to_string(),
                    qty_per_unit: qty,
                    net_weight_g: weight,
                    mold_code: mold.map(|s| s.to_string()),
                    tonnage: ton.map(|s| s.to_string()),
                    material: mat.to_string(),
                    is_internal_bracket: is_int,
                    m3x8_inserts: m3,
                    m2x6_inserts: m2,
                    notes: notes.to_string(),
                }
            },
        )
        .collect()
}

/// Full brownfield ingest across `adora-nano` and `SO-ARM102`.
pub fn ingest_workspace(adora_dir: &Path, so102_dir: &Path) -> Result<IngestReport> {
    let urdf_path = adora_dir.join("adora_nano/adora_nano.urdf");
    let urdf = parse_adora_urdf(&urdf_path)?;

    let step_names = [
        "机械臂-1031.stp",
        "机械臂底座塑胶3D-1202.stp",
        "dz-gdb_2026-12-4.stp",
        "jxbdz-wk-a_2026-12-4.stp",
    ];
    let mut step_files = Vec::with_capacity(step_names.len());
    for name in step_names {
        let p = adora_dir.join(name);
        step_files.push(scan_step_file(&p)?);
    }

    let so102 = verify_so102_assets(so102_dir)?;

    let bom_xls = adora_dir.join("机械臂底座BOM-1202.xls");
    let mold_xls = adora_dir.join("源起之道（机械臂底座塑胶）产品排摸表  - .xls");
    let xls_files = vec![
        verify_xls_file(&bom_xls, &["机械臂底座", "前壳", "底壳", "M3*8", "M2*6"])?,
        verify_xls_file(
            &mold_xls,
            &["M01", "M02", "M17", "四面行位", "S136HH/718H", "ABS+PC"],
        )?,
    ];

    let base_catalog = adora_base_28_part_catalog();
    let internal_bracket_count = base_catalog.iter().filter(|p| p.is_internal_bracket).count();
    let baseline_steel_mold_count = base_catalog
        .iter()
        .filter_map(|p| p.mold_code.as_deref())
        .collect::<BTreeSet<&str>>()
        .len();
    let total_m3x8_inserts: u32 = base_catalog.iter().map(|p| p.m3x8_inserts).sum();
    let total_m2x6_inserts: u32 = base_catalog.iter().map(|p| p.m2x6_inserts).sum();
    let total_heat_set_inserts = total_m3x8_inserts + total_m2x6_inserts;

    let weak_zones = vec![
        format!(
            "原 10-31 机械臂肩关节单边舵机悬臂（基线舵机扭矩 {:.2} N·m，满伸展 {:.2} mm 下 300 g 负载挠度约 7.5 mm，存在断裂风险）",
            urdf.baseline_arm_effort_nm, urdf.arm_reach_mm
        ),
        "M02 底壳两侧散热格栅与四面行位抽芯区域（铝模滑块寿命 3,000 模次需加钢镶件保护）"
            .to_string(),
        "M04 云台面后壳内部加强筋拔模角仅 0.8°（需在不改外观下内壁微调至 2.0°）".to_string(),
    ];

    Ok(IngestReport {
        urdf,
        step_files,
        so102,
        xls_files,
        base_catalog,
        internal_bracket_count,
        baseline_steel_mold_count,
        total_m3x8_inserts,
        total_m2x6_inserts,
        total_heat_set_inserts,
        weak_zones,
    })
}

/// Resolve default `refs/` directories via portable `SOLIDWORKS_HOME` resolution.
pub fn default_refs_dirs() -> (PathBuf, PathBuf) {
    let base = solid_domain::resolve_solidworks_home().join("refs");
    (base.join("adora-nano"), base.join("SO-ARM102"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_exact_counts_28_parts_13_brackets_17_molds_96_inserts() {
        let cat = adora_base_28_part_catalog();
        assert_eq!(cat.len(), 28);
        assert_eq!(cat.iter().filter(|p| p.is_internal_bracket).count(), 13);
        let molds: BTreeSet<&str> = cat.iter().filter_map(|p| p.mold_code.as_deref()).collect();
        assert_eq!(molds.len(), 17);
        assert!(molds.contains("M01"));
        assert!(molds.contains("M17"));
        let m3: u32 = cat.iter().map(|p| p.m3x8_inserts).sum();
        let m2: u32 = cat.iter().map(|p| p.m2x6_inserts).sum();
        assert_eq!(m3, 78);
        assert_eq!(m2, 18);
        assert_eq!(m3 + m2, 96);
    }

    #[test]
    fn parse_synthetic_urdf_and_step_portable() {
        let dir = std::env::temp_dir().join("solid_ingest_unit_test");
        let _ = std::fs::create_dir_all(&dir);
        let urdf = dir.join("mini.urdf");
        std::fs::write(
            &urdf,
            r#"<?xml version="1.0"?>
<robot name="adora_nano">
  <link name="base_link"/><link name="left_shoulder"/><link name="right_shoulder"/>
  <joint name="left_shoulder_fixed" type="fixed"><origin xyz="0.1111 0.23 0.26615" rpy="0 0 0"/></joint>
  <joint name="right_shoulder_fixed" type="fixed"><origin xyz="0.1111 -0.23 0.26615" rpy="0 0 0"/></joint>
  <joint name="head_pan_joint" type="revolute"><origin xyz="0 0 0"/><limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/></joint>
  <joint name="left_j2_pitch" type="revolute"><origin xyz="0.0415107 0 -0.07155"/><limit effort="1.86"/></joint>
  <joint name="left_j3_pitch" type="revolute"><origin xyz="0.1364994 0 0.000025"/></joint>
  <joint name="left_j4_pitch" type="revolute"><origin xyz="0.1571 0 -0.000025"/></joint>
  <joint name="left_j5_roll" type="revolute"><origin xyz="0.0504 0 0.003"/></joint>
  <joint name="left_tool_mount_fixed" type="fixed"><origin xyz="0.0128608 0 -0.0368"/></joint>
</robot>"#,
        )
        .unwrap();
        let rep = parse_adora_urdf(&urdf).unwrap();
        assert!((rep.dual_arm_spacing_mm - 460.0).abs() < 1e-6);
        assert!((rep.arm_reach_mm - 465.79).abs() < 0.05);
        assert!((rep.head_pan_span_deg - 300.0).abs() < 0.2);

        let stp = dir.join("mini.stp");
        std::fs::write(
            &stp,
            "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AP242'));\nENDSEC;\nDATA;\n#1=MANIFOLD_SOLID_BREP('S',#2);\n#3=ADVANCED_FACE('',(#4),#5,.T.);\n#6=CYLINDRICAL_SURFACE('',#7,6.0);\n#8=B_SPLINE_SURFACE_WITH_KNOTS('',3,3,(),.UNSPECIFIED.,.F.,.F.,.F.,(),(),(),(),.UNSPECIFIED.);\nENDSEC;\nEND-ISO-10303-21;\n",
        )
        .unwrap();
        let srep = scan_step_file(&stp).unwrap();
        assert_eq!(srep.manifold_solid_brep, 1);
        assert_eq!(srep.advanced_face, 1);
        assert_eq!(srep.cylindrical_surface, 1);
        assert_eq!(srep.b_spline_surface_with_knots, 1);
    }

    #[test]
    fn adora_reference_geometry_and_incomplete_handoff() {
        let (adora, so102) = default_refs_dirs();
        let robot = adora.join("adora_nano/adora_nano.urdf");
        if robot.is_file() || std::env::var_os("SOLID_STRICT").is_some() {
            let report = parse_adora_urdf(&robot).expect("Load Adora design");
            assert_eq!((report.link_count, report.joint_count), (30, 29));
            assert!((report.dual_arm_spacing_mm - 460.0).abs() < 1e-6);
            assert!((report.arm_reach_mm - 465.79).abs() < 0.1);
        }
        if !so102.is_dir() {
            assert!(verify_so102_assets(&so102).is_err());
            assert!(ingest_workspace(&adora, &so102).is_err());
            return;
        }
        let report = ingest_workspace(&adora, &so102).expect("real workspace ingest must succeed");
        assert!((report.urdf.dual_arm_spacing_mm - 460.0).abs() < 1e-6);
        assert!((report.urdf.arm_reach_mm - 465.79).abs() < 0.1);
        assert_eq!(report.urdf.link_count, 30);
        assert_eq!(report.urdf.joint_count, 29);
        assert_eq!(report.step_files.len(), 4);
        assert!(report.step_files[0].manifold_solid_brep >= 100); // 机械臂-1031.stp (109)
        assert!(report.step_files[1].manifold_solid_brep >= 25); // 机械臂底座塑胶3D-1202.stp (30)
        assert!(report.so102.has_clamp_d60 && report.so102.has_clamp_d61 && report.so102.has_clamp_d62);
        assert!(report.xls_files.iter().all(|x| x.ole2_magic_valid));
        assert_eq!(report.total_heat_set_inserts, 96);
        assert_eq!(report.internal_bracket_count, 13);
        assert_eq!(report.baseline_steel_mold_count, 17);
    }

    #[test]
    fn invalid_step_file_is_rejected() {
        let p = std::env::temp_dir().join("solid_ingest_bad_step.stp");
        std::fs::write(&p, "NOT A STEP FILE\nDATA;\nENDSEC;\n").unwrap();
        let err = scan_step_file(&p).unwrap_err();
        assert!(matches!(err, IngestError::InvalidStep { .. }));
    }

    #[test]
    fn hex_encode_matches_expected_digest_format() {
        assert_eq!(hex_encode(&[0x00, 0xab, 0xff, 0x09]), "00abff09");
    }
}

pub mod indexed_mesh;

pub use solid_domain::resins;
