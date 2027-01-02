//! One decoder for standalone files, directory members and URDF visuals.
//! Never return a partial mesh when a later facet or body is incomplete.
use super::{compute_tris_geometry_sha256, IngestError, RawPartMesh, Result};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

type Triangle = [[f64; 3]; 3];
type Body = (String, Vec<Triangle>);

fn invalid(message: impl std::fmt::Display) -> IngestError {
    IngestError::MissingAsset(format!("Invalid STL: {message}"))
}

pub fn stl_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let io = |source| IngestError::Io {
        path: dir.display().to_string(),
        source,
    };
    let mut files = vec![];
    for item in std::fs::read_dir(dir).map_err(io)? {
        let item = item.map_err(io)?;
        let path = item.path();
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("stl"))
        {
            let kind = item.file_type().map_err(io)?;
            if kind.is_dir() {
                continue;
            }
            if !kind.is_file() {
                return Err(invalid(format!(
                    "expected a regular file: {}",
                    path.display()
                )));
            }
            files.push(path);
        }
    }
    files.sort();
    if files.is_empty() {
        return Err(invalid("no STL members in directory"));
    }
    Ok(files)
}

pub(super) fn load_stl_directory(dir: &Path) -> Result<Vec<RawPartMesh>> {
    let mut parts = Vec::new();
    for path in stl_files(dir)? {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("part");
        parts.extend(load_stl_file_parts(&path, stem)?);
    }
    Ok(parts)
}

pub(super) fn load_stl_file_parts(path: &Path, stem: &str) -> Result<Vec<RawPartMesh>> {
    let bytes = std::fs::read(path).map_err(|source| IngestError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let mut bodies = decode(&bytes).map_err(|e| invalid(format!("{} · {e}", path.display())))?;
    if bodies.len() == 1 {
        let (_, mesh) = bodies.pop().unwrap();
        let mut shells = split_connected_components(&mesh);
        if shells.len() == 1 {
            bodies.push((stem.to_owned(), mesh));
        } else {
            bodies.extend(shells.drain(..).map(|s| (String::new(), s)));
        }
    }
    Ok(bodies
        .into_iter()
        .enumerate()
        .map(|(i, (name, triangles_mm))| {
            let part_id = if name.is_empty() {
                format!("{}_part_{:02}", stem, i + 1)
            } else {
                name
            };
            RawPartMesh {
                display_name: part_id.clone(),
                part_id,
                parent_id: None,
                source_mesh_path: path.display().to_string(),
                rgba_material: [0.76, 0.79, 0.84, 1.],
                triangles_mm,
            }
        })
        .collect())
}

pub fn parse_stl_triangles(bytes: &[u8]) -> Result<Vec<Triangle>> {
    let mut bodies = decode(bytes)?;
    if bodies.len() == 1 {
        return Ok(bodies.pop().unwrap().1);
    }
    Ok(bodies.into_iter().flat_map(|(_, tris)| tris).collect())
}

fn decode(bytes: &[u8]) -> Result<Vec<Body>> {
    if let Some(count) = bytes.get(80..84) {
        let n = u32::from_le_bytes(count.try_into().unwrap()) as usize;
        if n.checked_mul(50).and_then(|size| size.checked_add(84)) == Some(bytes.len()) {
            if n == 0 {
                return Err(invalid("empty binary mesh"));
            }
            let mut triangles = Vec::with_capacity(n);
            for record in bytes[84..].chunks_exact(50) {
                let mut tri = [[0.; 3]; 3];
                for (i, chunk) in record[..48].chunks_exact(4).enumerate() {
                    let x = f32::from_le_bytes(chunk.try_into().unwrap());
                    if !x.is_finite() {
                        return Err(invalid("nonfinite binary facet"));
                    }
                    if i >= 3 {
                        tri[i / 3 - 1][i % 3] = x as f64;
                    }
                }
                triangles.push(tri);
            }
            return Ok(vec![(String::new(), triangles)]);
        }
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| invalid("invalid binary length or text encoding"))?;
    if text.contains('\0') {
        return Err(invalid("invalid binary length"));
    }
    ascii(text.trim_start_matches('\u{feff}'))
}

fn vector<'a>(mut words: impl Iterator<Item = &'a str>) -> Option<[f64; 3]> {
    let mut v = [0.; 3];
    for x in &mut v {
        *x = words
            .next()?
            .parse::<f64>()
            .ok()
            .filter(|x| (*x as f32).is_finite())?;
    }
    words.next().is_none().then_some(v)
}

#[derive(Clone, Copy)]
enum State {
    Solid,
    Facet,
    Loop,
    Vertex(usize),
    EndLoop,
    EndFacet,
}

fn ascii(text: &str) -> Result<Vec<Body>> {
    let mut solids = Vec::new();
    let mut name = String::new();
    let mut triangles = Vec::new();
    let mut tri = [[0.; 3]; 3];
    let mut state = State::Solid;
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        let mut words = line.split_whitespace();
        let Some(command) = words.next() else {
            continue;
        };
        let error = || invalid(format!("incomplete or malformed body at line {}", i + 1));
        state = match (state, command.to_ascii_lowercase().as_str()) {
            (State::Solid, "solid") => {
                name = line[command.len()..].trim().to_string();
                State::Facet
            }
            (State::Facet, "facet") => {
                if !words
                    .next()
                    .is_some_and(|s| s.eq_ignore_ascii_case("normal"))
                    || vector(words).is_none()
                {
                    return Err(error());
                }
                State::Loop
            }
            (State::Loop, "outer")
                if words.next().is_some_and(|s| s.eq_ignore_ascii_case("loop"))
                    && words.next().is_none() =>
            {
                State::Vertex(0)
            }
            (State::Vertex(j), "vertex") => {
                tri[j] = vector(words).ok_or_else(error)?;
                if j == 2 {
                    State::EndLoop
                } else {
                    State::Vertex(j + 1)
                }
            }
            (State::EndLoop, "endloop") if words.next().is_none() => State::EndFacet,
            (State::EndFacet, "endfacet") if words.next().is_none() => {
                triangles.push(tri);
                State::Facet
            }
            (State::Facet, "endsolid") => {
                let end = line[command.len()..].trim();
                if triangles.is_empty() || (!end.is_empty() && !name.is_empty() && end != name) {
                    return Err(error());
                }
                solids.push((std::mem::take(&mut name), std::mem::take(&mut triangles)));
                State::Solid
            }
            _ => return Err(error()),
        };
    }
    if solids.is_empty() || !matches!(state, State::Solid) {
        return Err(invalid("incomplete solid or facet at end of file"));
    }
    Ok(solids)
}

// Unitless STL uses the same millimetre convention as the desktop importer.
pub(crate) fn split_connected_components(tris: &[[[f64; 3]; 3]]) -> Vec<Vec<[[f64; 3]; 3]>> {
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
            let bits = |x: f64| if x == 0. { 0 } else { x.to_bits() };
            let key = (bits(p[0]), bits(p[1]), bits(p[2]));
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

    group_shells(groups.into_values().collect())
}

pub(super) fn group_shells(mut comps: Vec<Vec<Triangle>>) -> Vec<Vec<Triangle>> {
    // STL does not label voids. An inward closed shell completely inside
    // another closed body models a cavity, not another item on the BOM.
    if comps.len() > 1 {
        let signed = |g: &Vec<[[f64; 3]; 3]>| {
            let c = g[0][0];
            g.iter()
                .map(|t| {
                    let [a, b, d] = t.map(|p| [p[0] - c[0], p[1] - c[1], p[2] - c[2]]);
                    a[0] * (b[1] * d[2] - b[2] * d[1])
                        + a[1] * (b[2] * d[0] - b[0] * d[2])
                        + a[2] * (b[0] * d[1] - b[1] * d[0])
                })
                .sum::<f64>()
        };
        let vol = comps.iter().map(signed).collect::<Vec<_>>();
        let mut attach = vec![];
        for (i, &v) in vol.iter().enumerate().filter(|(_, v)| **v < 0.) {
            let convert = |g: &Vec<[[f64; 3]; 3]>| {
                g.iter()
                    .map(|t| t.map(|p| p.map(|x| x as f32)))
                    .collect::<Vec<_>>()
            };
            let inner = convert(&comps[i]);
            let enclosing = vol
                .iter()
                .enumerate()
                .filter(|(j, w)| {
                    **w > -v && solid_geometry::dfm::encloses_void(&convert(&comps[*j]), &inner)
                })
                .min_by(|a, b| a.1.total_cmp(b.1));
            if let Some((j, _)) = enclosing {
                attach.push((i, j));
            }
        }
        attach.sort_by_cached_key(|(i, _)| compute_tris_geometry_sha256(&comps[*i]));
        for (i, j) in attach {
            let cavity = std::mem::take(&mut comps[i]);
            comps[j].extend(cavity);
        }
        comps.retain(|v| !v.is_empty());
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
        let c = [
            0.5 * (lo[0] + hi[0]),
            0.5 * (lo[1] + hi[1]),
            0.5 * (lo[2] + hi[2]),
        ];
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
        let lo_q = [
            (lo[0] * 100.0).round() as i64,
            (lo[1] * 100.0).round() as i64,
            (lo[2] * 100.0).round() as i64,
        ];
        let hi_q = [
            (hi[0] * 100.0).round() as i64,
            (hi[1] * 100.0).round() as i64,
            (hi[2] * 100.0).round() as i64,
        ];
        let digest = compute_tris_geometry_sha256(g);
        (lo_q, hi_q, vol_q, g.len(), digest)
    });
    comps
}

#[cfg(test)]
mod tests {
    use super::*;
    const MESH: &str = "solid Base\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid Base\n";
    #[test]
    fn incomplete_second_body_or_malformed_facet_rejects_the_whole_input() {
        assert_eq!(parse_stl_triangles(MESH.as_bytes()).unwrap().len(), 1);
        for body in [
            "solid Arm\nendsolid Arm".into(),
            "garbage".into(),
            MESH.replace("vertex 0 1 0", ""),
            MESH.replace("vertex 0 1 0", "vertex 0 bad 1 0"),
            MESH.replace("vertex 0 1 0", "vertex 0 1 NaN"),
            MESH.replace("endloop", "vertex 0 0 0\nendloop"),
            MESH.replace("endsolid Base", ""),
            MESH.replace("endfacet", ""),
            MESH.split("vertex 0 1").next().unwrap().to_string(),
        ] {
            assert!(
                parse_stl_triangles(format!("{MESH}{body}").as_bytes()).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn folder_and_file_preserve_named_and_disconnected_members() {
        let dir = std::env::temp_dir().join(format!("stl-members-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("pair.stl");
        let ascii = format!("{MESH}{}", MESH.replace("Base", "Arm"));
        let mut binary = vec![0u8; 80];
        binary.extend(2u32.to_le_bytes());
        for x in [0f32, 10.] {
            for v in [0., 0., 1., x, 0., 0., x + 1., 0., 0., x, 1., 0.] {
                binary.extend(v.to_le_bytes());
            }
            binary.extend([0, 0]);
        }
        for bytes in [ascii.as_bytes(), &binary] {
            std::fs::write(&file, bytes).unwrap();
            let direct = load_stl_file_parts(&file, "pair").unwrap();
            let grouped = load_stl_directory(&dir).unwrap();
            assert_eq!((direct.len(), grouped.len()), (2, 2));
            for (a, b) in direct.iter().zip(grouped) {
                assert_eq!(a.part_id, b.part_id);
                assert_eq!(a.triangles_mm, b.triangles_mm);
            }
        }
        binary.pop();
        assert!(parse_stl_triangles(&binary).is_err());
        std::fs::write(dir.join("broken.stl"), b"solid broken").unwrap();
        assert!(load_stl_directory(&dir).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
