//! Binary slice stream. Apply the same record bounds to reads and writes.
use super::{
    Sld1FileData, Sld1HatchSeg, Sld1Header, Sld1LayerDesc, Sld1Rect, HATCH_ROLE_LATTICE,
    RECT_ROLE_SUPPORT, SLD1_MAGIC, SLD1_VERSION,
};
use std::{io::Read, path::Path};
pub(super) const MAX_RECTS: usize = 20_000_000;
pub(super) const MAX_HATCHES: usize = 10_000_000;
const MAX_LAYERS: usize = (super::raster::HEIGHT / 0.01) as usize;
const MAX_BYTES: usize = 64 + 32 * MAX_LAYERS + 12 * MAX_RECTS + 20 * MAX_HATCHES;

fn check_counts(layers: usize, rects: usize, hatches: usize) -> Result<(), String> {
    if layers == 0 || layers > MAX_LAYERS || rects > MAX_RECTS || hatches > MAX_HATCHES {
        return Err("SLD1 record counts outside the supported range".into());
    }
    Ok(())
}

/// Write compact binary `SLD1` file according to `V2_6_WIRE_CONTRACT.md` Section 1.
#[allow(clippy::too_many_arguments)]
pub fn write_sld1(
    path: &Path,
    physical_layer_count: u32,
    grid_nx: u16,
    grid_ny: u16,
    tile_pitch_mm: f32,
    layer_height_mm: f32,
    flags: u32,
    bbox_min_mm: [f32; 3],
    bbox_max_mm: [f32; 3],
    layers: &[Sld1LayerDesc],
    rects: &[Sld1Rect],
    hatches: &[Sld1HatchSeg],
) -> Result<Sld1Header, String> {
    let (header, bytes) = encode_sld1(
        physical_layer_count,
        grid_nx,
        grid_ny,
        tile_pitch_mm,
        layer_height_mm,
        flags,
        bbox_min_mm,
        bbox_max_mm,
        layers,
        rects,
        hatches,
    )?;
    publish_sld1(path, &bytes)?;
    Ok(header)
}

pub(super) fn publish_sld1(path: &Path, bytes: &[u8]) -> Result<(), String> {
    solid_domain::storage::atomic_write(path, bytes)
        .map_err(|e| format!("Failed writing SLD1 {}: {}", path.display(), e))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn encode_sld1(
    physical_layer_count: u32,
    grid_nx: u16,
    grid_ny: u16,
    tile_pitch_mm: f32,
    layer_height_mm: f32,
    flags: u32,
    bbox_min_mm: [f32; 3],
    bbox_max_mm: [f32; 3],
    layers: &[Sld1LayerDesc],
    rects: &[Sld1Rect],
    hatches: &[Sld1HatchSeg],
) -> Result<(Sld1Header, Vec<u8>), String> {
    check_counts(layers.len(), rects.len(), hatches.len())?;
    let layer_count = layers.len() as u32;
    let total_rects = rects.len() as u32;
    let total_hatch_segs = hatches.len() as u32;
    let total_bytes = 64usize + (layers.len() * 32) + (rects.len() * 12) + (hatches.len() * 20);
    let mut buf = Vec::with_capacity(total_bytes);

    // 64-byte header
    buf.extend_from_slice(&SLD1_MAGIC);
    buf.extend_from_slice(&SLD1_VERSION.to_le_bytes());
    buf.extend_from_slice(&layer_count.to_le_bytes());
    buf.extend_from_slice(&physical_layer_count.to_le_bytes());
    buf.extend_from_slice(&grid_nx.to_le_bytes());
    buf.extend_from_slice(&grid_ny.to_le_bytes());
    buf.extend_from_slice(&tile_pitch_mm.to_le_bytes());
    buf.extend_from_slice(&layer_height_mm.to_le_bytes());
    buf.extend_from_slice(&flags.to_le_bytes());
    for v in bbox_min_mm {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for v in bbox_max_mm {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    buf.extend_from_slice(&total_rects.to_le_bytes());
    buf.extend_from_slice(&total_hatch_segs.to_le_bytes());
    debug_assert_eq!(buf.len(), 64);

    // Layer directory (`layer_count * 32` bytes)
    for l in layers {
        buf.extend_from_slice(&l.z_mm.to_le_bytes());
        buf.extend_from_slice(&l.thickness_mm.to_le_bytes());
        buf.extend_from_slice(&l.area_cm2.to_le_bytes());
        buf.extend_from_slice(&l.peel_force_n.to_le_bytes());
        buf.extend_from_slice(&l.rect_offset.to_le_bytes());
        buf.extend_from_slice(&l.rect_count.to_le_bytes());
        buf.extend_from_slice(&l.hatch_offset.to_le_bytes());
        buf.extend_from_slice(&l.hatch_count.to_le_bytes());
    }

    // RLE tile rectangles (`total_rects * 12` bytes)
    for r in rects {
        buf.extend_from_slice(&r.x0.to_le_bytes());
        buf.extend_from_slice(&r.y0.to_le_bytes());
        buf.extend_from_slice(&r.x1.to_le_bytes());
        buf.extend_from_slice(&r.y1.to_le_bytes());
        buf.push(r.role);
        buf.extend_from_slice(&[0u8; 3]);
    }

    // Laser border & hatch vectors (`total_hatch_segs * 20` bytes)
    for h in hatches {
        buf.extend_from_slice(&h.x0.to_le_bytes());
        buf.extend_from_slice(&h.y0.to_le_bytes());
        buf.extend_from_slice(&h.x1.to_le_bytes());
        buf.extend_from_slice(&h.y1.to_le_bytes());
        buf.push(h.role);
        buf.extend_from_slice(&[0u8; 3]);
    }

    debug_assert_eq!(buf.len(), total_bytes);
    Ok((
        Sld1Header {
            magic: SLD1_MAGIC,
            version: SLD1_VERSION,
            layer_count,
            physical_layer_count,
            grid_nx,
            grid_ny,
            tile_pitch_mm,
            layer_height_mm,
            flags,
            bbox_min_mm,
            bbox_max_mm,
            total_rects,
            total_hatch_segs,
            size_bytes: total_bytes as u64,
        },
        buf,
    ))
}

/// Validate an `SLD1` binary file's magic, version, exact byte length, and layer directory bounds.
pub fn validate_sld1(path: &Path) -> Result<Sld1Header, String> {
    let parsed = read_sld1(path)?;
    Ok(parsed.header)
}

/// Parse a complete `SLD1` binary file into header, layer directory, RLE rects, and laser hatch vectors.
pub fn read_sld1(path: &Path) -> Result<Sld1FileData, String> {
    let bad = |e| format!("Failed reading SLD1 {}: {}", path.display(), e);
    let file = std::fs::File::open(path).map_err(bad)?;
    let meta = file.metadata().map_err(bad)?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return Err("Expected a bounded regular SLD1 file".into());
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .map_err(bad)?;
    if data.len() < 64 {
        return Err(format!(
            "SLD1 file {} too short: {} bytes (min 64)",
            path.display(),
            data.len()
        ));
    }
    let magic = [data[0], data[1], data[2], data[3]];
    if magic != SLD1_MAGIC {
        return Err(format!(
            "Invalid SLD1 magic in {}: {:?}",
            path.display(),
            magic
        ));
    }
    let version = read_u32(&data, 4);
    if version != SLD1_VERSION {
        return Err(format!(
            "Unsupported SLD1 version {} in {}",
            version,
            path.display()
        ));
    }
    let layer_count = read_u32(&data, 8);
    let physical_layer_count = read_u32(&data, 12);
    let grid_nx = read_u16(&data, 16);
    let grid_ny = read_u16(&data, 18);
    let tile_pitch_mm = read_f32(&data, 20);
    let layer_height_mm = read_f32(&data, 24);
    let flags = read_u32(&data, 28);
    let bbox_min_mm = [
        read_f32(&data, 32),
        read_f32(&data, 36),
        read_f32(&data, 40),
    ];
    let bbox_max_mm = [
        read_f32(&data, 44),
        read_f32(&data, 48),
        read_f32(&data, 52),
    ];
    let total_rects = read_u32(&data, 56);
    let total_hatch_segs = read_u32(&data, 60);

    check_counts(
        layer_count as usize,
        total_rects as usize,
        total_hatch_segs as usize,
    )?;
    let expected = 64usize
        .saturating_add((layer_count as usize).saturating_mul(32))
        .saturating_add((total_rects as usize).saturating_mul(12))
        .saturating_add((total_hatch_segs as usize).saturating_mul(20));
    if data.len() != expected {
        return Err(format!(
            "SLD1 size mismatch in {}: got {} bytes, expected {}",
            path.display(),
            data.len(),
            expected
        ));
    }

    let mut off = 64usize;
    let mut layers = Vec::with_capacity(layer_count as usize);
    for _ in 0..layer_count {
        let desc = Sld1LayerDesc {
            z_mm: read_f32(&data, off),
            thickness_mm: read_f32(&data, off + 4),
            area_cm2: read_f32(&data, off + 8),
            peel_force_n: read_f32(&data, off + 12),
            rect_offset: read_u32(&data, off + 16),
            rect_count: read_u32(&data, off + 20),
            hatch_offset: read_u32(&data, off + 24),
            hatch_count: read_u32(&data, off + 28),
        };
        if (desc.rect_offset as u64) + (desc.rect_count as u64) > (total_rects as u64) {
            return Err(format!(
                "SLD1 rect bounds overflow in {}: off={} count={} total={}",
                path.display(),
                desc.rect_offset,
                desc.rect_count,
                total_rects
            ));
        }
        if (desc.hatch_offset as u64) + (desc.hatch_count as u64) > (total_hatch_segs as u64) {
            return Err(format!(
                "SLD1 hatch bounds overflow in {}: off={} count={} total={}",
                path.display(),
                desc.hatch_offset,
                desc.hatch_count,
                total_hatch_segs
            ));
        }
        layers.push(desc);
        off += 32;
    }

    let mut rects = Vec::with_capacity(total_rects as usize);
    for _ in 0..total_rects {
        rects.push(Sld1Rect {
            x0: read_u16(&data, off),
            y0: read_u16(&data, off + 2),
            x1: read_u16(&data, off + 4),
            y1: read_u16(&data, off + 6),
            role: data[off + 8],
        });
        off += 12;
    }

    let mut hatches = Vec::with_capacity(total_hatch_segs as usize);
    for _ in 0..total_hatch_segs {
        hatches.push(Sld1HatchSeg {
            x0: read_f32(&data, off),
            y0: read_f32(&data, off + 4),
            x1: read_f32(&data, off + 8),
            y1: read_f32(&data, off + 12),
            role: data[off + 16],
        });
        off += 20;
    }

    if layer_count == 0
        || layer_count != physical_layer_count
        || grid_nx == 0
        || grid_ny == 0
        || !tile_pitch_mm.is_finite()
        || tile_pitch_mm <= 0.
        || !(0.01..=0.5).contains(&layer_height_mm)
        || bbox_min_mm
            .iter()
            .chain(&bbox_max_mm)
            .any(|v| !v.is_finite())
        || (0..3).any(|i| bbox_min_mm[i] >= bbox_max_mm[i])
        || flags & !15 != 0
    {
        return Err("Incomplete SLD1 layer stack or invalid dimensions".into());
    }
    let (mut cursor, mut laser) = (0usize, 0usize);
    for (i, desc) in layers.iter().enumerate() {
        if desc.rect_offset as usize != cursor
            || desc.hatch_offset as usize != laser
            || !desc.z_mm.is_finite()
            || !desc.peel_force_n.is_finite()
            || desc.peel_force_n < 0.
            || !desc.area_cm2.is_finite()
            || desc.thickness_mm != layer_height_mm
            || (desc.z_mm - (i as f32 + 0.5) * layer_height_mm).abs() > 0.0001
        {
            return Err(format!("Invalid SLD1 layer directory at {}", i + 1));
        }
        let start = cursor;
        cursor += desc.rect_count as usize;
        laser += desc.hatch_count as usize;
        let mut exposed = 0u64;
        for r in &rects[start..cursor] {
            if r.x0 >= r.x1
                || r.y0 >= r.y1
                || r.x1 > grid_nx
                || r.y1 > grid_ny
                || r.role > RECT_ROLE_SUPPORT
            {
                return Err(format!("Invalid SLD1 rectangle at layer {}", i + 1));
            }
            exposed += (r.x1 - r.x0) as u64 * (r.y1 - r.y0) as u64;
        }
        let area = exposed as f64 * (tile_pitch_mm as f64).powi(2) / 100.;
        if (area - desc.area_cm2 as f64).abs() > 0.000001 * area.max(1.) {
            return Err(format!("SLD1 pixel area mismatch at layer {}", i + 1));
        }
    }
    if cursor != rects.len()
        || laser != hatches.len()
        || hatches.iter().any(|h| {
            h.role > HATCH_ROLE_LATTICE || [h.x0, h.y0, h.x1, h.y1].iter().any(|v| !v.is_finite())
        })
    {
        return Err("Unclaimed or invalid SLD1 records".into());
    }
    Ok(Sld1FileData {
        header: Sld1Header {
            magic,
            version,
            layer_count,
            physical_layer_count,
            grid_nx,
            grid_ny,
            tile_pitch_mm,
            layer_height_mm,
            flags,
            bbox_min_mm,
            bbox_max_mm,
            total_rects,
            total_hatch_segs,
            size_bytes: data.len() as u64,
        },
        layers,
        rects,
        hatches,
    })
}

fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn read_f32(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[test]
fn oversized_layer_or_segment_counts_are_rejected_before_allocation() {
    assert!(check_counts(MAX_LAYERS, MAX_RECTS, MAX_HATCHES).is_ok());
    for (nl, nr, nh) in [
        (0, 0, 0),
        (MAX_LAYERS + 1, 1, 1),
        (1, MAX_RECTS + 1, 1),
        (1, 1, MAX_HATCHES + 1),
    ] {
        assert!(check_counts(nl, nr, nh).is_err());
    }
}
