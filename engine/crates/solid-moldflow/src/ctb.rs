//! CTB version 2, 1-bit exposure masks using the published RLE7 layout.
//! Field reference https://github.com/cbiffle/catibo/blob/master/doc/cbddlp-ctb.adoc
//! Only files written for the generic Studio review profile are accepted.
//! A file round trip does not certify a resin, printer or exposure recipe.

use crate::sla_slicer::{raster, read_sld1, Sld1FileData, Sld1Rect, SLD1_FLAG_TOP_DOWN_LASER};
use serde::Serialize;
use std::{fs, path::Path};

const HEADER: usize = 112;
const INFO: usize = 64;
const MACHINE: usize = 80;
const LAYER: usize = 36;
const CODE: u32 = 0x12fd0086;
const WIDTH: u32 = raster::RES_X as u32;
const HEIGHT: u32 = raster::RES_Y as u32;
const NAME: &[u8] = b"Solid Studio MSLA 7680x4320 review";
const BOTTOM: u32 = 6;
const OFF: f32 = 0.8;
const FIRST: f32 = 28.;
const NORMAL: f32 = 2.4;

#[derive(Debug, Clone, Serialize)]
pub struct CheckedMasks {
    pub format_version: u32,
    pub resolution: [u32; 2],
    pub layer_count: usize,
    pub pitch_mm: f64,
    pub layer_height_mm: f32,
    pub bottom_layers: u32,
    pub bottom_exposure_s: f32,
    pub normal_exposure_s: f32,
    pub light_off_s: f32,
    pub exposure_pixels: u64,
    pub device_interoperability_verified: bool,
    pub file_bytes: usize,
}

fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn float(b: &mut [u8], at: usize, v: f32) {
    put(b, at, v.to_bits())
}
fn check_profile(s: &Sld1FileData) -> Result<(), String> {
    let h = &s.header;
    if h.flags & SLD1_FLAG_TOP_DOWN_LASER != 0 {
        return Err("Laser vectors require a laser handoff, not a CTB mask".into());
    }
    if h.layer_count == 0
        || h.layer_count as usize != s.layers.len()
        || h.total_rects as usize != s.rects.len()
        || h.physical_layer_count != h.layer_count
        || h.grid_nx != raster::RES_X
        || h.grid_ny != raster::RES_Y
        || h.tile_pitch_mm != raster::PITCH as f32
        || !(0.01..=0.5).contains(&h.layer_height_mm)
    {
        return Err("Incomplete SLD1 stack or incompatible MSLA profile".into());
    }
    // write_masks also accepts an in-memory job. Validate it before
    // selecting the peak layer or rasterizing either thumbnail.
    let mut end = 0usize;
    for layer in &s.layers {
        if layer.rect_offset as usize != end || !layer.area_cm2.is_finite() || layer.area_cm2 < 0. {
            return Err("Invalid SLD1 layer range or area".into());
        }
        end = end.checked_add(layer.rect_count as usize).ok_or("SLD1 exposure overflow")?;
    }
    if end != s.rects.len() || s.rects.iter().any(|r| !valid_rect(r)) {
        return Err("Invalid SLD1 exposure rectangles".into());
    }
    Ok(())
}

fn valid_rect(r: &Sld1Rect) -> bool {
    r.x0 < r.x1 && r.y0 < r.y1 && r.x1 as u32 <= WIDTH && r.y1 as u32 <= HEIGHT
}

fn run(buf: &mut Vec<u8>, light: bool, len: u32) {
    if len == 0 {
        return;
    }
    let value = if light { 0x7f } else { 0 };
    if len == 1 {
        buf.push(value);
        return;
    }
    buf.push(value | 128);
    match len {
        0..=127 => buf.push(len as u8),
        128..=16383 => buf.extend_from_slice(&((len as u16) | 0x8000).to_be_bytes()),
        16384..=2_097_151 => buf.extend_from_slice(&(len | 0xc00000).to_be_bytes()[1..]),
        _ => buf.extend_from_slice(&(len | 0xe0000000).to_be_bytes()),
    }
}

fn layer_pixels(rects: &[Sld1Rect], output: &mut Vec<u8>) -> Result<u64, String> {
    // The on-disk image is one row-major stream, including every black
    // pixel before and after the component. All roles cure at full intensity.
    let mut rows = vec![Vec::<(u16, u16)>::new(); HEIGHT as usize];
    for r in rects {
        if !valid_rect(r) {
            return Err("Invalid exposure rectangle".into());
        }
        for y in r.y0..r.y1 {
            rows[y as usize].push((r.x0, r.x1));
        }
    }
    let mut next = 0u32;
    let mut lit = 0u64;
    for (y, row) in rows.iter_mut().enumerate() {
        row.sort_unstable();
        for &(a, b) in row.iter() {
            let start = y as u32 * WIDTH + a as u32;
            if start < next {
                return Err("SLD1 contains overlapping exposure rectangles".into());
            }
            run(output, false, start - next);
            run(output, true, (b - a) as u32);
            lit += (b - a) as u64;
            next = y as u32 * WIDTH + b as u32;
        }
    }
    run(output, false, WIDTH * HEIGHT - next);
    Ok(lit)
}

fn thumbnail(out: &mut Vec<u8>, w: usize, h: usize, shape: &[Sld1Rect]) -> u32 {
    let offset = out.len();
    out.resize(offset + 32, 0);
    put(out, offset, w as u32);
    put(out, offset + 4, h as u32);
    put(out, offset + 8, (offset + 32) as u32);
    put(out, offset + 12, (w * h * 2) as u32);
    let mut image = vec![0x1084u16; w * h];
    for r in shape {
        let ax = |x: u16| x as usize * w / WIDTH as usize;
        let ay = |y: u16| y as usize * h / HEIGHT as usize;
        for j in ay(r.y0)..=ay(r.y1 - 1) {
            image[j * w + ax(r.x0)..=j * w + ax(r.x1 - 1)].fill(0x9ddf);
        }
    }
    for c in image {
        out.extend_from_slice(&c.to_le_bytes());
    }
    offset as u32
}
fn img(s: &Sld1FileData, i: usize) -> &[Sld1Rect] {
    let l = s.layers[i];
    &s.rects[l.rect_offset as usize..l.rect_offset as usize + l.rect_count as usize]
}
pub fn write_ctb_from_sld1(sld_path: &Path, out: &Path) -> Result<u64, String> {
    let s = read_sld1(sld_path)?;
    Ok(write_masks(&s, out)?.file_bytes as u64)
}
pub fn write_masks(s: &Sld1FileData, out: &Path) -> Result<CheckedMasks, String> {
    check_profile(s)?;
    let dz = s.header.layer_height_mm;
    let n = s.layers.len() as u32;
    let bottom = BOTTOM.min(n);
    let mut b = vec![0u8; HEADER + INFO + MACHINE];
    for (i, v) in [
        (0, CODE),
        (4, 2),
        (48, bottom),
        (52, WIDTH),
        (56, HEIGHT),
        (68, n),
        (80, 1),
        (84, HEADER as u32),
        (88, INFO as u32),
        (92, 1),
        (96, 0x00ff00ff),
        (104, (HEADER + INFO) as u32),
        (108, MACHINE as u32),
    ] {
        put(&mut b, i, v);
    }
    for (i, v) in [
        (8, raster::BED_X as f32),
        (12, raster::BED_Y as f32),
        (16, raster::HEIGHT as f32),
        (28, n as f32 * dz),
        (32, dz),
        (36, NORMAL),
        (40, FIRST),
        (44, OFF),
    ] {
        float(&mut b, i, v);
    }
    let ml = s.layers.iter().map(|l| l.area_cm2 * dz * 0.1).sum::<f32>();
    for (i, v) in [6., 60., 6., 60., 120., ml, ml * 1.1, 0., OFF, OFF]
        .iter()
        .enumerate()
    {
        float(&mut b, HEADER + i * 4, *v);
    }
    put(&mut b, HEADER + 40, bottom);
    let ext = HEADER + INFO;
    put(&mut b, ext + 28, (HEADER + INFO + MACHINE) as u32);
    put(&mut b, ext + 32, NAME.len() as u32);
    put(&mut b, ext + 44, 1);
    put(&mut b, ext + 48, 0x03000000);
    put(&mut b, ext + 52, 0x200);
    b.extend_from_slice(NAME);
    let peak = s
        .layers
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.area_cm2.total_cmp(&b.area_cm2))
        .ok_or("Missing exposure layer")?
        .0;
    let large = thumbnail(&mut b, 400, 300, img(s, peak));
    let small = thumbnail(&mut b, 200, 125, img(s, peak));
    put(&mut b, 60, large);
    put(&mut b, 72, small);
    let table = b.len();
    put(&mut b, 64, table as u32);
    b.resize(table + LAYER * n as usize, 0);
    let mut time = 0.;
    for i in 0..n as usize {
        let rec = table + i * LAYER;
        let exposure = if i < bottom as usize { FIRST } else { NORMAL };
        time += exposure + OFF + 9.;
        float(&mut b, rec, (i + 1) as f32 * dz);
        float(&mut b, rec + 4, exposure);
        float(&mut b, rec + 8, OFF);
        let offset = b.len();
        layer_pixels(img(s, i), &mut b)?;
        if b.len() > u32::MAX as usize {
            return Err("CTB exceeds 32-bit file offsets".into());
        }
        let len = b.len() - offset;
        put(&mut b, rec + 12, offset as u32);
        put(&mut b, rec + 16, len as u32);
    }
    put(&mut b, 76, time.ceil() as u32);
    fs::write(out, b).map_err(|e| e.to_string())?;
    verify_ctb(out, s)
}

/// Decode a full RLE7 plane independently of the rectangle serializer. Keep
/// the half-open lit intervals and require complete coverage including black.
fn decode_plane(data: &[u8], pixels: u32) -> Result<(Vec<(u32, u32)>, u64), String> {
    let mut it = data.iter().copied();
    let mut cursor = 0u32;
    let mut lit = 0u64;
    let mut spans = Vec::<(u32, u32)>::new();
    while let Some(gray) = it.next() {
        let count = if gray < 128 {
            1
        } else {
            let start = it.next().ok_or("Missing CTB run length")?;
            let n = start.leading_ones();
            if n > 3 {
                return Err("Invalid CTB run prefix".into());
            }
            let mut length = (start & (127 >> n)) as u32;
            for _ in 0..n {
                length = (length << 8) | it.next().ok_or("Truncated CTB run")? as u32;
            }
            length
        };
        let end = cursor.checked_add(count).ok_or("CTB plane length overflow")?;
        if count == 0 || end > pixels {
            return Err("Invalid CTB pixel count".into());
        }
        match gray & 127 {
            0 => (),
            127 => {
                lit += count as u64;
                match spans.last_mut() {
                    Some(last) if last.1 == cursor => last.1 = end,
                    _ => spans.push((cursor, end)),
                }
            }
            _ => return Err("Unexpected partial exposure in binary mask".into()),
        }
        cursor = end;
    }
    if cursor != pixels {
        return Err("CTB layer does not fill the display".into());
    }
    Ok((spans, lit))
}

pub fn verify_ctb(path: &Path, s: &Sld1FileData) -> Result<CheckedMasks, String> {
    check_profile(s)?;
    let b = fs::read(path).map_err(|e| e.to_string())?;
    let word = |i: usize| -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            b.get(i..i + 4).ok_or("Truncated CTB field")?.try_into().unwrap(),
        ))
    };
    let mm = |i| word(i).map(f32::from_bits);
    let dz = s.header.layer_height_mm;
    let n = word(68)? as usize;
    let bottom = (n as u32).min(BOTTOM);
    if word(0)? != CODE
        || word(4)? != 2
        || n != s.layers.len()
        || word(52)? != WIDTH
        || word(56)? != HEIGHT
        || mm(8)? != raster::BED_X as f32
        || mm(12)? != raster::BED_Y as f32
        || mm(16)? != raster::HEIGHT as f32
        || mm(28)? != n as f32 * dz
        || mm(32)? != dz
        || mm(36)? != NORMAL
        || mm(40)? != FIRST
        || mm(44)? != OFF
        || word(48)? != bottom
        || word(80)? != 1
        || word(92)? != 1
        || word(96)? != 0x00ff00ff
        || word(100)? != 0
    {
        return Err("CTB profile, layer count or exposure does not match SLD1".into());
    }
    let config = word(84)? as usize;
    let machine = word(104)? as usize;
    let name = word(machine + 28)? as usize;
    if word(88)? != 64
        || word(108)? != 80
        || word(config + 40)? != bottom
        || b.get(name..name + word(machine + 32)? as usize) != Some(NAME)
    {
        return Err("CTB printer or parameters do not match the review profile".into());
    }
    let table = word(64)? as usize;
    for (at, w, h) in [(60, 400, 300), (72, 200, 125)] {
        let i = word(at)? as usize;
        if word(i)? != w
            || word(i + 4)? != h
            || word(i + 12)? != w * h * 2
            || word(i + 8)? as usize + word(i + 12)? as usize > table
        {
            return Err("Invalid preview record".into());
        }
    }
    let mut position = table + n * 36;
    let mut exposure_pixels = 0;
    for i in 0..n {
        let rec = table + i * 36;
        let expected = if i < bottom as usize { FIRST } else { NORMAL };
        if mm(rec)? != (i + 1) as f32 * dz
            || mm(rec + 4)? != expected
            || mm(rec + 8)? != OFF
            || word(rec + 12)? as usize != position
        {
            return Err(format!("CTB layer {} has invalid position or exposure", i + 1));
        }
        let end = position + word(rec + 16)? as usize;
        let (spans, lit) = decode_plane(
            b.get(position..end).ok_or("CTB layer extends beyond file")?,
            WIDTH * HEIGHT,
        )?;
        let mut count = 0u64;
        for rect in img(s, i) {
            for y in rect.y0..rect.y1 {
                let start = y as u32 * WIDTH + rect.x0 as u32;
                let stop = y as u32 * WIDTH + rect.x1 as u32;
                let j = spans.partition_point(|&(_, b)| b <= start);
                if !spans.get(j).is_some_and(|&(a, b)| a <= start && stop <= b) {
                    return Err(format!(
                        "CTB exposure moved or missing on layer {} row {y}",
                        i + 1
                    ));
                }
                count += (stop - start) as u64;
            }
        }
        if count != lit {
            return Err(format!("CTB layer {} has extra exposure", i + 1));
        }
        exposure_pixels += lit;
        position = end;
    }
    if position != b.len() || exposure_pixels == 0 {
        return Err("Empty CTB or trailing data".into());
    }
    Ok(CheckedMasks {
        format_version: word(4)?,
        resolution: [word(52)?, word(56)?],
        layer_count: n,
        pitch_mm: raster::PITCH,
        layer_height_mm: dz,
        bottom_layers: bottom,
        bottom_exposure_s: mm(40)?,
        normal_exposure_s: mm(36)?,
        light_off_s: mm(44)?,
        exposure_pixels,
        device_interoperability_verified: false,
        file_bytes: b.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bvh_undercut::{append_box_tris, TriMeshMm},
        sla_slicer::{slice_sla_tiles_mesh, SlaSliceTilesRequest},
    };

    #[test]
    fn full_mask_stack_rejects_equal_area_translation_and_bad_exposures() {
        let root = std::env::temp_dir().join(format!("solid-ctb-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let mut tris = Vec::new();
        append_box_tris(&mut tris, [0.; 3], [12., 8., 12.]);
        let body = TriMeshMm::from_tris(tris).unwrap();
        let path = root.join("part.sld");
        let out = root.join("part.ctb");
        let req = SlaSliceTilesRequest {
            tilt_deg: 0.,
            hollow_enabled: false,
            drain_holes_enabled: false,
            out_sld_path: Some(path.clone()),
            ..Default::default()
        };
        let report = slice_sla_tiles_mesh(&body, "block", &req).unwrap();
        assert_eq!(report.sliced_layer_count, 240);
        assert_eq!(report.physical_layer_count, 240);
        let mut data = read_sld1(&path).unwrap();
        let x = data.rects[0].x1;
        data.rects[0].x1 = 0;
        assert!(write_masks(&data, &out).is_err());
        data.rects[0].x1 = u16::MAX;
        assert!(write_masks(&data, &out).is_err());
        data.rects[0].x1 = x;
        data.layers[0].rect_offset = u32::MAX;
        assert!(write_masks(&data, &out).is_err());
        data.layers[0].rect_offset = 0;
        let summary = write_masks(&data, &out).unwrap();
        assert_eq!(summary.layer_count, 240);
        assert_eq!(summary.resolution, [7680, 4320]);
        assert!((report.peak_area_cm2 - 0.96).abs() < 0.01);
        let index = data.layers[201].rect_offset as usize;
        data.rects[index].x0 += 1;
        data.rects[index].x1 += 1;
        assert!(verify_ctb(&out, &data).unwrap_err().contains("202"));
        data.rects[index].x0 -= 1;
        data.rects[index].x1 -= 1;
        let original = fs::read(&out).unwrap();
        let mut b = original.clone();
        let table = u32::from_le_bytes(b[64..68].try_into().unwrap()) as usize;
        float(&mut b, table + 36 * 100 + 4, 28.);
        fs::write(&out, b).unwrap();
        assert!(verify_ctb(&out, &data).is_err());
        fs::write(&out, &original[..original.len() - 1]).unwrap();
        assert!(verify_ctb(&out, &data).is_err());
        let mut b = original;
        put(&mut b, 68, 96);
        fs::write(&out, b).unwrap();
        assert!(verify_ctb(&out, &data).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rle7_boundaries_and_truncated_or_empty_runs() {
        for len in [1, 2, 127, 128, 16383, 16384, 2_097_151, 2_097_152, WIDTH * HEIGHT] {
            let mut b = Vec::new();
            run(&mut b, true, len);
            assert_eq!(decode_plane(&b, len).unwrap(), (vec![(0, len)], len as u64));
            b.pop();
            assert!(decode_plane(&b, len).is_err());
        }
        assert!(decode_plane(&[255, 0], 1).is_err());
        assert!(decode_plane(&[255, 240, 1], 1).is_err());
    }
}
