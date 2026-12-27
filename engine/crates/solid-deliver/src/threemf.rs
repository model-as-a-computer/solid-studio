use std::collections::HashMap;
use std::f64::consts::PI;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[derive(Debug, Clone)]
pub struct TriangleMesh {
    pub name: String,
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[usize; 3]>,
}

impl TriangleMesh {
    /// Verify closed watertight 2-manifold topology: every directed half-edge `(u,v)` has an exact
    /// opposite half-edge `(v,u)` and strictly positive enclosed volume.
    pub fn verify_watertight_manifold(&self) -> Result<(f64, i64), String> {
        if self.vertices.is_empty() || self.triangles.is_empty() {
            return Err(format!("Mesh '{}' is empty", self.name));
        }
        let mut directed: HashMap<(usize, usize), usize> = HashMap::new();
        let mut signed_vol6 = 0.0;
        for &[a, b, c] in &self.triangles {
            if a == b || b == c || c == a {
                return Err(format!("Degenerate triangle in '{}'", self.name));
            }
            for &(u, v) in &[(a, b), (b, c), (c, a)] {
                *directed.entry((u, v)).or_insert(0) += 1;
            }
            let va = self.vertices[a];
            let vb = self.vertices[b];
            let vc = self.vertices[c];
            let cross = [
                vb[1] * vc[2] - vb[2] * vc[1],
                vb[2] * vc[0] - vb[0] * vc[2],
                vb[0] * vc[1] - vb[1] * vc[0],
            ];
            signed_vol6 += va[0] * cross[0] + va[1] * cross[1] + va[2] * cross[2];
        }
        for (&(u, v), &cnt) in &directed {
            if cnt != 1 {
                return Err(format!(
                    "Non-manifold edge ({},{}) count={} in '{}'",
                    u, v, cnt, self.name
                ));
            }
            if directed.get(&(v, u)).copied().unwrap_or(0) != 1 {
                return Err(format!(
                    "Open boundary edge ({},{}) in '{}'",
                    u, v, self.name
                ));
            }
        }
        let vol = signed_vol6 / 6.0;
        if vol <= 0.0 {
            return Err(format!(
                "Non-positive volume {:.3} in '{}'",
                vol, self.name
            ));
        }
        let v_cnt = self.vertices.len() as i64;
        let e_cnt = (directed.len() / 2) as i64;
        let f_cnt = self.triangles.len() as i64;
        Ok((vol, v_cnt - e_cnt + f_cnt))
    }
}

/// Build a watertight closed manifold stepped L-bracket (genus-0, Euler χ=2) representing an
/// internal structural bracket with base flange + upright rib wall.
pub fn build_watertight_bracket(name: &str, lx: f64, ly: f64, lz: f64) -> TriangleMesh {
    // Stepped L-profile extruded along Y (0..ly):
    // 6-vertex 2D polygon in XZ plane (CCW when viewed from -Y looking toward +Y -> outward normals!)
    let flange_t = (lz * 0.22).clamp(3.2, 8.0);
    let wall_t = (lx * 0.26).clamp(3.2, 10.0);
    let poly_xz: [[f64; 2]; 6] = [
        [0.0, 0.0],
        [lx, 0.0],
        [lx, flange_t],
        [wall_t, flange_t],
        [wall_t, lz],
        [0.0, lz],
    ];
    let n = poly_xz.len();
    let mut vertices = Vec::with_capacity(n * 2);
    // Front face y = 0 (indices 0..n)
    for &[x, z] in &poly_xz {
        vertices.push([x, 0.0, z]);
    }
    // Back face y = ly (indices n..2n)
    for &[x, z] in &poly_xz {
        vertices.push([x, ly, z]);
    }

    let mut triangles = Vec::new();
    // Front cap y = 0 (normal = -Y): since poly_xz is CCW in XZ (X right, Z up),
    // cross((x1-x0, 0, z1-z0), (x2-x0, 0, z2-z0)) has Y = (z1-z0)(x2-x0) - (x1-x0)(z2-z0) < 0 (points -Y!).
    // Decompose L-shape cleanly into 4 convex triangles without diagonals leaving polygon:
    // Base rectangle (0,1,2,3) -> (0,1,2), (0,2,3); Upright rectangle (0,3,4,5) -> (0,3,4), (0,4,5)
    let cap_tris = [[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 5]];
    for [a, b, c] in cap_tris {
        triangles.push([a, b, c]); // y = 0 face (normal -Y)
        triangles.push([n + a, n + c, n + b]); // y = ly face (normal +Y)
    }

    // Perimeter quads along extrusion (outward normals)
    for i in 0..n {
        let j = (i + 1) % n;
        let f0 = i;
        let f1 = j;
        let b0 = n + i;
        let b1 = n + j;
        // Outward normal for CCW polygon going f0->f1 in XZ and f0->b0 in +Y:
        // (f1-f0) x (b0-f0) points outward! Check edge 0->1 (+X) x (+Y) = +Z? Wait:
        // Edge 0->1 is (+X), outward normal for bottom z=0 is -Z!
        // (+X) x (+Y) = +Z (inward!), so we need (b0-f0) x (f1-f0) = (+Y) x (+X) = -Z (outward!).
        triangles.push([f0, b0, b1]);
        triangles.push([f0, b1, f1]);
    }

    TriangleMesh {
        name: name.to_string(),
        vertices,
        triangles,
    }
}

/// Build a watertight annular tolerance clamp ring (genus-1, Euler χ=0) with exact inner bore
/// diameter `bore_diam_mm` (`6.0`, `6.1`, `6.2` mm) for SO-102 carbon rod fit testing.
pub fn build_watertight_bore_coupon(
    name: &str,
    outer_r_mm: f64,
    bore_diam_mm: f64,
    height_mm: f64,
    segments: usize,
) -> TriangleMesh {
    let inner_r = bore_diam_mm * 0.5;
    let seg = segments.max(16);
    let mut vertices = Vec::with_capacity(seg * 4);
    // Ring layout:
    // 0..seg: outer bottom (z=0)
    // seg..2*seg: outer top (z=h)
    // 2*seg..3*seg: inner bottom (z=0)
    // 3*seg..4*seg: inner top (z=h)
    for &(r, z) in &[
        (outer_r_mm, 0.0),
        (outer_r_mm, height_mm),
        (inner_r, 0.0),
        (inner_r, height_mm),
    ] {
        for i in 0..seg {
            let ang = (i as f64) * 2.0 * PI / (seg as f64);
            vertices.push([r * ang.cos(), r * ang.sin(), z]);
        }
    }

    let ob = |i: usize| i % seg;
    let ot = |i: usize| seg + (i % seg);
    let ib = |i: usize| 2 * seg + (i % seg);
    let it = |i: usize| 3 * seg + (i % seg);

    let mut triangles = Vec::with_capacity(seg * 8);
    for i in 0..seg {
        let j = (i + 1) % seg;
        // Outer cylindrical wall (outward normal +r): (ob_i, ob_j, ot_j), (ob_i, ot_j, ot_i)
        triangles.push([ob(i), ob(j), ot(j)]);
        triangles.push([ob(i), ot(j), ot(i)]);
        // Inner bore wall (outward normal points inward toward axis -r): reverse winding
        triangles.push([ib(i), it(j), ib(j)]);
        triangles.push([ib(i), it(i), it(j)]);
        // Top annulus z = h (normal +Z): CCW outer, CW inner
        triangles.push([ot(i), ot(j), it(j)]);
        triangles.push([ot(i), it(j), it(i)]);
        // Bottom annulus z = 0 (normal -Z): reverse
        triangles.push([ob(i), ib(j), ob(j)]);
        triangles.push([ob(i), ib(i), ib(j)]);
    }

    TriangleMesh {
        name: name.to_string(),
        vertices,
        triangles,
    }
}

#[derive(Debug, Clone)]
pub struct PlateItem {
    pub mesh: TriangleMesh,
    pub tx_mm: f64,
    pub ty_mm: f64,
    pub tz_mm: f64,
    pub footprint_x_mm: f64,
    pub footprint_y_mm: f64,
    pub height_z_mm: f64,
}

#[test]
fn packing_rejects_invalid_or_oversized_z() {
    for height in [0.,-1.,f64::NAN,f64::INFINITY,300.] {
        assert!(pack_brackets_on_256_plate(&[("bad",10.,12.,height)]).is_err());
    }
}

/// Deterministic MaxRects 2D shelf packing onto a 256×256 mm build plate with zero overlap.
pub fn pack_brackets_on_256_plate(specs: &[(&str, f64, f64, f64)]) -> Result<Vec<PlateItem>, String> {
    let plate_w = 256.0_f64;
    let plate_h = 256.0_f64;
    let margin = 5.0_f64;
    let gap = 4.0_f64;

    for &(name,a,b,c) in specs {
        if [a,b,c].into_iter().any(|d| !d.is_finite() || d <= 0. || d > 256.) {
            return Err(format!("Invalid or oversized bracket dimensions for {name}"));
        }
    }
    // Orient each part with its two smallest dimensions on XY.
    let mut oriented: Vec<(&str, f64, f64, f64)> = specs
        .iter()
        .map(|&(name, a, b, c)| {
            let mut d = [a, b, c];
            d.sort_by(f64::total_cmp);
            (name, d[1], d[0], d[2])
        })
        .collect();
    oriented.sort_by(|a, b| (b.1 * b.2).total_cmp(&(a.1 * a.2)));

    let mut free: Vec<(f64, f64, f64, f64)> =
        vec![(margin, margin, plate_w - 2.0 * margin, plate_h - 2.0 * margin)];
    let mut placed = Vec::with_capacity(oriented.len());

    for (name, pw, ph, pz) in oriented {
        let mut best: Option<(f64, f64, f64, f64, f64)> = None;
        for &(fx, fy, fw, fh) in &free {
            for &(rw, rh) in &[(pw, ph), (ph, pw)] {
                if rw <= fw + 1e-6 && rh <= fh + 1e-6 {
                    let score = (fw - rw).min(fh - rh);
                    if best.map(|b| score < b.0).unwrap_or(true) {
                        best = Some((score, fx, fy, rw, rh));
                    }
                }
            }
        }
        let (_, x, y, rw, rh) =
            best.ok_or_else(|| format!("Failed to pack '{}' onto 256x256 plate", name))?;

        let mesh = build_watertight_bracket(name, rw, rh, pz);
        mesh.verify_watertight_manifold()?;
        placed.push(PlateItem {
            mesh,
            tx_mm: (x * 100.0).round() / 100.0,
            ty_mm: (y * 100.0).round() / 100.0,
            tz_mm: 0.0,
            footprint_x_mm: rw,
            footprint_y_mm: rh,
            height_z_mm: pz,
        });

        let (rx1, ry1, rx2, ry2) = (x, y, x + rw + gap, y + rh + gap);
        let mut next_free = Vec::new();
        for &(fx, fy, fw, fh) in &free {
            let (fx2, fy2) = (fx + fw, fy + fh);
            if rx1 >= fx2 || rx2 <= fx || ry1 >= fy2 || ry2 <= fy {
                next_free.push((fx, fy, fw, fh));
            } else {
                if rx1 > fx {
                    next_free.push((fx, fy, rx1 - fx, fh));
                }
                if rx2 < fx2 {
                    next_free.push((rx2, fy, fx2 - rx2, fh));
                }
                if ry1 > fy {
                    next_free.push((fx, fy, fw, ry1 - fy));
                }
                if ry2 < fy2 {
                    next_free.push((fx, ry2, fw, fy2 - ry2));
                }
            }
        }
        let mut pruned = Vec::new();
        for (i, &a) in next_free.iter().enumerate() {
            if a.2 < 5.0 || a.3 < 5.0 {
                continue;
            }
            let contained = next_free.iter().enumerate().any(|(j, &b)| {
                i != j
                    && b.0 <= a.0 + 1e-6
                    && b.1 <= a.1 + 1e-6
                    && b.0 + b.2 >= a.0 + a.2 - 1e-6
                    && b.1 + b.3 >= a.1 + a.3 - 1e-6
            });
            if !contained {
                pruned.push(a);
            }
        }
        free = pruned;
    }

    Ok(placed)
}

/// Write a real, standards-compliant OPC `.3mf` archive.
pub fn write_3mf_file(
    out_path: &Path,
    title: &str,
    material_profile: &str,
    items: &[PlateItem],
) -> Result<(), String> {
    write_profiled_3mf(out_path, title, material_profile, items, None)
}

use solid_moldflow::powder::{Input,Tray};
pub fn write_powder_3mf(out_path:&Path, title:&str, tray:&Tray, parts:&[Input])->Result<(),String>{
    tray.validate()?;
    let mut items=Vec::new();
    for p in &tray.placements {
        let part=parts.iter().find(|s|s.id==p.part_id && s.material==p.material).ok_or("Powder member or grade changed")?;
        let [tx_mm,ty_mm,tz_mm]=p.translation_mm;
        let [footprint_x_mm,footprint_y_mm,height_z_mm]:[f64;3]=std::array::from_fn(|i|p.bounds_max_mm[i]-p.bounds_min_mm[i]);
        let mut mesh=TriangleMesh{name:part.id.clone(),vertices:vec![],triangles:vec![]};
        let mut ids=HashMap::new();
        for t in &part.mesh {
            let tri=t.map(|v|*ids.entry(v.map(|x|if x==0.{0}else{x.to_bits()})).or_insert_with(||{
                let n=mesh.vertices.len();mesh.vertices.push(v);n
            }));
            mesh.triangles.push(tri);
        }
        items.push(PlateItem{mesh,tx_mm,ty_mm,tz_mm,footprint_x_mm,footprint_y_mm,height_z_mm});
    }
    let meta=serde_json::to_value(tray).map_err(|e|e.to_string())?;
    write_profiled_3mf(out_path,title,&tray.material,&items,Some(meta))?;
    verify_powder_3mf(out_path,tray,parts)
}

pub fn verify_powder_3mf(file:&Path,tray:&Tray,parts:&[Input])->Result<(),String>{
    tray.validate()?;
    let mut zip=zip::ZipArchive::new(File::open(file).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    let entry = zip.by_name("Metadata/print_profile.json").map_err(|e|e.to_string())?;
    let json = String::from_utf8(solid_domain::storage::read_capped(entry, 8 * 1024 * 1024)?)
        .map_err(|e|e.to_string())?;
    let actual:Tray=serde_json::from_str(&json).map_err(|e|e.to_string())?;
    actual.validate()?;
    if json!=serde_json::to_string_pretty(&serde_json::to_value(tray).map_err(|e|e.to_string())?).map_err(|e|e.to_string())? {
        return Err("Powder profile or escape report changed during export".into())
    }
    drop(zip);
    let loaded=solid_ingest::assembly::read_powder_objects(file).map_err(|e|e.to_string())?;
    if loaded.len()!=actual.placements.len(){return Err("Powder build object count mismatch".into())}
    for (p,object) in actual.placements.iter().zip(loaded){
        if object.base_name!=p.material{return Err(format!("Powder object material mismatch for {}",p.part_id))}
        if (0..3).any(|k|(p.translation_mm[k]-object.translation_mm[k]).abs()>1e-7){
            return Err(format!("Powder transformation mismatch for {}",p.part_id))
        }
        let artifact=object.mesh;
        let input=parts.iter().find(|m|m.id==p.part_id && m.material==p.material).ok_or("Powder member missing")?;
        if artifact.display_name!=p.part_id || artifact.triangles_mm.len()!=input.mesh.len(){
            return Err(format!("Wrong powder object {}",p.part_id))
        }
        let mut lo=[f64::INFINITY;3];let mut hi=[f64::NEG_INFINITY;3];
        for (a,b) in artifact.triangles_mm.iter().flatten().zip(input.mesh.iter().flatten()){
            for k in 0..3{
                if (a[k]-b[k]-p.translation_mm[k]).abs()>1e-6{return Err(format!("Powder transformation mismatch for {}",p.part_id))}
                lo[k]=lo[k].min(a[k]);hi[k]=hi[k].max(a[k]);
            }
        }
        if (0..3).any(|k|(lo[k]-p.bounds_min_mm[k]).abs()>1e-6 || (hi[k]-p.bounds_max_mm[k]).abs()>1e-6){
            return Err(format!("Powder geometry outside documented bounds for {}",p.part_id))
        }
        solid_moldflow::powder::verify_screen(p,&object.untransformed_mm)?;
    }
    Ok(())
}

fn write_profiled_3mf(out_path:&Path, title:&str, material_profile:&str,
                      items:&[PlateItem], profile:Option<serde_json::Value>) -> Result<(),String> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = File::create(out_path).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    // 1. [Content_Types].xml
    let content_types = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
  <Default Extension="json" ContentType="application/json"/>
</Types>
"#;
    zip.start_file("[Content_Types].xml", opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(content_types.as_bytes())
        .map_err(|e| e.to_string())?;

    // 2. _rels/.rels
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>
"#;
    zip.start_file("_rels/.rels", opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(rels.as_bytes()).map_err(|e| e.to_string())?;

    // 3. 3D/3dmodel.model (3MF Core Spec)
    let mut model = String::with_capacity(64 * 1024);
    model.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    model.push_str("<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n");
    model.push_str(&format!("  <metadata name=\"Title\">{}</metadata>\n", xml_escape(title)));
    model.push_str("  <metadata name=\"Application\">solid-engine sw-engine 0.1.0</metadata>\n");
    model.push_str(&format!(
        "  <metadata name=\"Description\">{}</metadata>\n",
        xml_escape(material_profile)
    ));
    model.push_str("  <resources>\n");
    // 3MF Core base materials bind a homogeneous grade at the object
    // level. Display colour is solely for the consumer's viewer.
    let object_property=if profile.is_some(){
        let pid=items.len()+1;
        let color=if material_profile==solid_moldflow::powder::GF{"#9AA7B0FF"}else{"#F4F1E9FF"};
        model.push_str(&format!("    <basematerials id=\"{pid}\"><base name=\"{}\" displaycolor=\"{color}\"/></basematerials>\n",xml_escape(material_profile)));
        format!(" pid=\"{pid}\" pindex=\"0\"")
    }else{String::new()};

    for (idx, item) in items.iter().enumerate() {
        let obj_id = idx + 1;
        model.push_str(&format!(
            "    <object id=\"{}\" name=\"{}\" type=\"model\"{object_property}>\n      <mesh>\n        <vertices>\n",
            obj_id,
            xml_escape(&item.mesh.name)
        ));
        for v in &item.mesh.vertices {
            model.push_str(&format!(
                "          <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>\n",
                v[0], v[1], v[2]
            ));
        }
        model.push_str("        </vertices>\n        <triangles>\n");
        for t in &item.mesh.triangles {
            model.push_str(&format!(
                "          <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n",
                t[0], t[1], t[2]
            ));
        }
        model.push_str("        </triangles>\n      </mesh>\n    </object>\n");
    }

    model.push_str("  </resources>\n  <build>\n");
    for (idx, item) in items.iter().enumerate() {
        let obj_id = idx + 1;
        // 3MF affine transform matrix (3x4 row-major: m00 m01 m02 m10 m11 m12 m20 m21 m22 tx ty tz)
        model.push_str(&format!(
            "    <item objectid=\"{}\" transform=\"1 0 0 0 1 0 0 0 1 {} {} {}\"/>\n",
            obj_id, item.tx_mm, item.ty_mm, item.tz_mm
        ));
    }
    model.push_str("  </build>\n</model>\n");

    zip.start_file("3D/3dmodel.model", opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(model.as_bytes()).map_err(|e| e.to_string())?;

    // 4. Metadata/print_profile.json
    let meta = profile.unwrap_or_else(||serde_json::json!({
        "plate_mm": [256, 256, 256],
        "printer_profile": "Bambu Lab X1C / P1S",
        "material": "PET-CF (Carbon Fiber Reinforced PET)",
        "layer_height_mm": 0.20,
        "wall_loops": 4,
        "sparse_infill_density_pct": 35,
        "sparse_infill_pattern": "gyroid",
        "nozzle_temp_c": 285,
        "bed_temp_c": 85,
        "object_count": items.len(),
        "title": title,
    }));
    zip.start_file("Metadata/print_profile.json", opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(serde_json::to_string_pretty(&meta).unwrap().as_bytes())
        .map_err(|e| e.to_string())?;

    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod powder_tests{
    use super::*;
    fn changed_model(src:&Path,out:&Path,needle:&str,replacement:&str){
        use std::io::Read;
        let mut input=zip::ZipArchive::new(File::open(src).unwrap()).unwrap();
        let mut zip=ZipWriter::new(File::create(out).unwrap());
        let mut changed=false;
        for i in 0..input.len(){
            let mut file=input.by_index(i).unwrap();
            let mut text=String::new();
            file.read_to_string(&mut text).unwrap();
            zip.start_file(file.name(),SimpleFileOptions::default()).unwrap();
            if file.name()=="3D/3dmodel.model"{
                assert!(text.contains(needle),"{needle}");
                text=text.replacen(needle,replacement,1);
                changed=true;
            }
            zip.write_all(text.as_bytes()).unwrap();
        }
        assert!(changed);
        zip.finish().unwrap();
    }

    #[test]
    fn powder_reader_rejects_changed_build_and_grade(){
        let mut mesh=vec![];
        solid_moldflow::bvh_undercut::append_box_tris(&mut mesh,[-10.,22.,0.],[18.,62.,7.]);
        let parts=vec![Input{id:"bracket".into(),material:"PA12".into(),mesh}];
        let tray=solid_moldflow::powder::plan(&parts).unwrap().remove(0);
        let file=std::env::temp_dir().join(format!("powder-audit-{}.3mf",std::process::id()));
        write_powder_3mf(&file,"test",&tray,&parts).unwrap();
        let second=file.with_extension("changed.3mf");
        let item=solid_ingest::assembly::read_powder_objects(&file).unwrap().remove(0);
        assert_eq!(item.base_name,"PA12");
        assert_eq!(item.translation_mm,[15.,-17.,5.]);
        assert_eq!(item.untransformed_mm,parts[0].mesh);
        for (needle,replacement) in [
            ("base name=\"PA12\"","base name=\"PA12-GF\""),
            ("pindex=\"0\"","pindex=\"2\""),
            ("pid=\"2\"","pid=\"1\""),
            ("<triangle v1=","<triangle pid=\"1\" p1=\"0\" v1="),
            ("transform=\"1 0","transform=\"0.5 0"),
            (" 15 -17 5\""," 15 -17 6\""),
            ("unit=\"millimeter\"","unit=\"inch\""),
        ]{
            changed_model(&file,&second,needle,replacement);
            assert!(verify_powder_3mf(&second,&tray,&parts).is_err(),"{needle}");
        }
        let mut false_report=tray.clone();
        false_report.placements[0].powder_escape.method="unmeasured".into();
        assert!(write_powder_3mf(&second,"test",&false_report,&parts).unwrap_err().contains("access"));
        std::fs::remove_file(&second).unwrap();
        let mut changed=tray.clone();
        changed.material="PA12-GF".into();
        changed.placements[0].material=changed.material.clone();
        assert!(verify_powder_3mf(&file,&changed,&parts).unwrap_err().contains("profile"));
        let mut wrong=parts.clone();
        wrong[0].mesh[0][0][2]+=0.02;
        assert!(verify_powder_3mf(&file,&tray,&wrong).unwrap_err().contains("transformation"));
        std::fs::remove_file(file).unwrap();
    }
}
