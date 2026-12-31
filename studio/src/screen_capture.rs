//! Pure-Rust screen snapshot types, PNG callout annotation, and high-res region cropping.
//!
//! Uses Makepad's built-in `makepad_zune_png` decoder and `Cx::encode_rgba_as_png`
//! encoder so the Codex assistant receives:
//! - An annotated full-window PNG with numbered callout boxes (`#1`, `#2`, ...)
//! - Zoomed high-res cropped PNGs for each user-selected screen region/widget

use makepad_widgets::makepad_zune_png::makepad_zune_core::bytestream::ZCursor;
use makepad_widgets::makepad_zune_png::makepad_zune_core::colorspace::ColorSpace;
use makepad_widgets::makepad_zune_png::makepad_zune_core::options::DecoderOptions;
use makepad_widgets::makepad_zune_png::makepad_zune_core::result::DecodingResult;
use makepad_widgets::makepad_zune_png::PngDecoder;
use makepad_widgets::Cx;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize)]
pub struct UiNode {
    pub id: String,
    pub name: String,
    pub interactive: bool,
    pub disabled: bool,
    pub bounds: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unclipped: Option<[f64; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionKind {
    Widget,
    Part3D,
    Region,
}

#[derive(Clone, Debug, Serialize)]
pub struct ScreenSelection {
    pub index: usize,
    pub kind: SelectionKind,
    /// Logical Makepad window coordinates `[x, y, width, height]`.
    pub rect: [f64; 4],
    pub primary_label: String,
    pub hit_widgets: Vec<UiNode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_3d_part: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_3d_world: Option<[f32; 3]>,
}

impl ScreenSelection {
    pub fn chip_label(&self) -> String {
        let mut short: String = self.primary_label.chars().take(18).collect();
        if self.primary_label.chars().count() > 18 {
            short.push('…');
        }
        format!("#{} {}", self.index, short)
    }
}

/// Allocate a fresh temporary folder for a single screen-aware Codex turn and
/// prune older folders so `/tmp` stays compact.
pub fn fresh_capture_dir() -> PathBuf {
    let root = std::env::temp_dir().join("solid-studio-screen-ctx");
    let _ = std::fs::create_dir_all(&root);
    prune_old_dirs(&root, 12);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let dir = root.join(format!("turn-{}-{stamp}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn prune_old_dirs(root: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut dirs: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_dir() {
                return None;
            }
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, e.path()))
        })
        .collect();
    if dirs.len() <= keep {
        return;
    }
    dirs.sort_by_key(|(t, _)| *t);
    let drop_n = dirs.len().saturating_sub(keep);
    for (_, path) in dirs.into_iter().take(drop_n) {
        let _ = std::fs::remove_dir_all(path);
    }
}

/// Wait briefly for `capture_next_frame_to_file` output to be a complete PNG file.
pub fn is_complete_png(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    bytes.len() >= 64
        && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        && bytes.windows(4).rev().take(16).any(|w| w == b"IEND")
}

/// Given a captured raw window PNG and user screen selections:
/// - If `selections` is empty, returns `[raw_png]` unchanged.
/// - Otherwise produces:
///   1) `annotated_full.png` with bold numbered boxes `#1`, `#2`, ...
///   2) Up to 4 high-res padded region crop PNGs (`selection_1.png`, ...).
pub fn prepare_turn_images(
    raw_png: &Path,
    out_dir: &Path,
    window_logical_size: [f64; 2],
    selections: &[ScreenSelection],
) -> Vec<PathBuf> {
    if !raw_png.is_file() {
        return Vec::new();
    }
    if selections.is_empty() {
        return vec![raw_png.to_path_buf()];
    }
    let Ok((w, h, rgba)) = decode_png_to_rgba(raw_png) else {
        return vec![raw_png.to_path_buf()];
    };
    if w == 0 || h == 0 {
        return vec![raw_png.to_path_buf()];
    }

    let logical_w = window_logical_size[0].max(1.0);
    let logical_h = window_logical_size[1].max(1.0);
    let sx = (w as f64) / logical_w;
    let sy = (h as f64) / logical_h;

    let mut out_files = Vec::new();

    // 1. Annotated full-window PNG
    let mut annotated = rgba.clone();
    let palette: [[u8; 4]; 4] = [
        [56, 189, 248, 255],  // #1 cyan
        [52, 211, 153, 255],  // #2 emerald
        [251, 191, 36, 255],  // #3 amber
        [248, 113, 113, 255], // #4 coral
    ];
    for sel in selections {
        let color = palette[(sel.index.saturating_sub(1)) % palette.len()];
        let [rx, ry, rw, rh] = scale_rect(sel.rect, sx, sy, w, h);
        let thick = ((sx.max(sy) * 2.5).round() as usize).clamp(2, 6);
        draw_rect_outline(&mut annotated, w, h, rx, ry, rw, rh, thick, color);
        draw_badge(&mut annotated, w, h, rx, ry, sel.index, color, sx.max(sy));
    }
    let full_path = out_dir.join("annotated_full.png");
    if let Ok(encoded) = Cx::encode_rgba_as_png(w as u32, h as u32, &annotated) {
        if std::fs::write(&full_path, encoded).is_ok() {
            out_files.push(full_path);
        }
    }
    if out_files.is_empty() {
        out_files.push(raw_png.to_path_buf());
    }

    // 2. High-res local region crops (max 4 to keep multimodal payload snappy)
    let pad_x = (36.0 * sx).round() as usize;
    let pad_y = (36.0 * sy).round() as usize;
    let min_crop_w = (160.0 * sx).round() as usize;
    let min_crop_h = (110.0 * sy).round() as usize;
    for sel in selections.iter().take(4) {
        let color = palette[(sel.index.saturating_sub(1)) % palette.len()];
        let [rx, ry, rw, rh] = scale_rect(sel.rect, sx, sy, w, h);
        let mut x0 = rx.saturating_sub(pad_x);
        let mut y0 = ry.saturating_sub(pad_y);
        let mut x1 = (rx + rw + pad_x).min(w);
        let mut y1 = (ry + rh + pad_y).min(h);
        if x1.saturating_sub(x0) < min_crop_w {
            let need = (min_crop_w - x1.saturating_sub(x0)) / 2;
            x0 = x0.saturating_sub(need);
            x1 = (x0 + min_crop_w).min(w);
        }
        if y1.saturating_sub(y0) < min_crop_h {
            let need = (min_crop_h - y1.saturating_sub(y0)) / 2;
            y0 = y0.saturating_sub(need);
            y1 = (y0 + min_crop_h).min(h);
        }
        let cw = x1.saturating_sub(x0);
        let ch = y1.saturating_sub(y0);
        if cw < 8 || ch < 8 {
            continue;
        }
        let mut crop = vec![0u8; cw * ch * 4];
        for row in 0..ch {
            let src_off = ((y0 + row) * w + x0) * 4;
            let dst_off = row * cw * 4;
            crop[dst_off..dst_off + cw * 4]
                .copy_from_slice(&rgba[src_off..src_off + cw * 4]);
        }
        // Subtle 2px inner frame inside the crop marking exact selection boundary
        let inner_x = rx.saturating_sub(x0);
        let inner_y = ry.saturating_sub(y0);
        draw_rect_outline(
            &mut crop,
            cw,
            ch,
            inner_x,
            inner_y,
            rw.min(cw.saturating_sub(inner_x)),
            rh.min(ch.saturating_sub(inner_y)),
            2,
            color,
        );
        let crop_path = out_dir.join(format!("selection_{}.png", sel.index));
        if let Ok(encoded) = Cx::encode_rgba_as_png(cw as u32, ch as u32, &crop) {
            if std::fs::write(&crop_path, encoded).is_ok() {
                out_files.push(crop_path);
            }
        }
    }

    out_files
}

fn decode_png_to_rgba(path: &Path) -> Result<(usize, usize, Vec<u8>), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let opts = DecoderOptions::default().png_set_strip_to_8bit(true);
    let mut dec = PngDecoder::new_with_options(ZCursor::new(&bytes[..]), opts);
    dec.decode_headers().map_err(|e| format!("{e:?}"))?;
    let (w, h) = dec.dimensions().ok_or_else(|| "missing dimensions".to_string())?;
    let cs = dec.colorspace().unwrap_or(ColorSpace::RGBA);
    let raw = match dec.decode().map_err(|e| format!("{e:?}"))? {
        DecodingResult::U8(v) => v,
        DecodingResult::U16(v) => v.into_iter().map(|x| (x >> 8) as u8).collect(),
        _ => return Err("unsupported png bit depth".into()),
    };
    let rgba = match cs {
        ColorSpace::RGBA => raw,
        ColorSpace::RGB => {
            let mut out = Vec::with_capacity(w * h * 4);
            for px in raw.chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        ColorSpace::LumaA => {
            let mut out = Vec::with_capacity(w * h * 4);
            for px in raw.chunks_exact(2) {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        ColorSpace::Luma => {
            let mut out = Vec::with_capacity(w * h * 4);
            for g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return Err(format!("unsupported colorspace {cs:?}")),
    };
    if rgba.len() < w * h * 4 {
        return Err("decoded rgba shorter than expected".into());
    }
    Ok((w, h, rgba))
}

fn scale_rect(rect: [f64; 4], sx: f64, sy: f64, img_w: usize, img_h: usize) -> [usize; 4] {
    let x0 = (rect[0].max(0.0) * sx).round() as usize;
    let y0 = (rect[1].max(0.0) * sy).round() as usize;
    let x1 = ((rect[0] + rect[2]).max(rect[0]) * sx).round() as usize;
    let y1 = ((rect[1] + rect[3]).max(rect[1]) * sy).round() as usize;
    let x0 = x0.min(img_w.saturating_sub(1));
    let y0 = y0.min(img_h.saturating_sub(1));
    let rw = x1.min(img_w).saturating_sub(x0).max(2);
    let rh = y1.min(img_h).saturating_sub(y0).max(2);
    [x0, y0, rw, rh]
}

fn set_px(buf: &mut [u8], w: usize, h: usize, x: usize, y: usize, color: [u8; 4]) {
    if x < w && y < h {
        let off = (y * w + x) * 4;
        buf[off..off + 4].copy_from_slice(&color);
    }
}

fn fill_rect(
    buf: &mut [u8],
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    rw: usize,
    rh: usize,
    color: [u8; 4],
) {
    let y_end = (y + rh).min(h);
    let x_end = (x + rw).min(w);
    for py in y..y_end {
        for px in x..x_end {
            set_px(buf, w, h, px, py, color);
        }
    }
}

fn draw_rect_outline(
    buf: &mut [u8],
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    rw: usize,
    rh: usize,
    thick: usize,
    color: [u8; 4],
) {
    if rw == 0 || rh == 0 {
        return;
    }
    let t = thick.max(1);
    fill_rect(buf, w, h, x, y, rw, t, color);
    fill_rect(buf, w, h, x, (y + rh).saturating_sub(t), rw, t, color);
    fill_rect(buf, w, h, x, y, t, rh, color);
    fill_rect(buf, w, h, (x + rw).saturating_sub(t), y, t, rh, color);
}

fn draw_badge(
    buf: &mut [u8],
    w: usize,
    h: usize,
    rx: usize,
    ry: usize,
    index: usize,
    bg: [u8; 4],
    scale_f: f64,
) {
    let scale = (scale_f.round() as usize).clamp(1, 3) * 2;
    let label = format!("#{index}");
    let glyph_w = 5 * scale;
    let glyph_h = 7 * scale;
    let gap = scale;
    let pad = 2 * scale;
    let bw = pad * 2 + label.len() * glyph_w + label.len().saturating_sub(1) * gap;
    let bh = pad * 2 + glyph_h;
    let bx = rx.min(w.saturating_sub(bw));
    let by = if ry >= bh { ry - bh } else { ry };
    fill_rect(buf, w, h, bx, by, bw, bh, bg);
    let fg = [12, 16, 24, 255];
    for (i, ch) in label.chars().enumerate() {
        let gx = bx + pad + i * (glyph_w + gap);
        let gy = by + pad;
        let bits = glyph_5x7(ch);
        for (row, &mask) in bits.iter().enumerate() {
            for col in 0..5 {
                if (mask >> (4 - col)) & 1 != 0 {
                    fill_rect(buf, w, h, gx + col * scale, gy + row * scale, scale, scale, fg);
                }
            }
        }
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '#' => [0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        _ => [0; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotates_full_frame_and_crops_selected_region_cleanly() {
        let dir = std::env::temp_dir().join(format!(
            "solid-screen-capture-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let raw = dir.join("raw.png");
        let (w, h) = (400usize, 300usize);
        let mut rgba = vec![0u8; w * h * 4];
        for px in rgba.chunks_exact_mut(4) {
            px.copy_from_slice(&[24, 28, 36, 255]);
        }
        let encoded = Cx::encode_rgba_as_png(w as u32, h as u32, &rgba).unwrap();
        std::fs::write(&raw, encoded).unwrap();
        assert!(is_complete_png(&raw));

        let sel = ScreenSelection {
            index: 1,
            kind: SelectionKind::Widget,
            rect: [50.0, 40.0, 80.0, 30.0], // logical 200x150 -> 2x Retina -> [100, 80, 160, 60]
            primary_label: "zoom_rail".into(),
            hit_widgets: vec![],
            hit_3d_part: None,
            hit_3d_world: None,
        };
        let imgs = prepare_turn_images(&raw, &dir, [200.0, 150.0], &[sel]);
        assert_eq!(imgs.len(), 2, "expected annotated full + 1 crop");
        let (fw, fh, fpix) = decode_png_to_rgba(&imgs[0]).unwrap();
        assert_eq!((fw, fh), (400, 300));
        // Top-left pixel of cyan outline at (100, 80) must be bright cyan
        let off = (80 * fw + 100) * 4;
        assert_eq!(&fpix[off..off + 3], &[56, 189, 248]);

        let (cw, ch, _) = decode_png_to_rgba(&imgs[1]).unwrap();
        assert!(cw >= 160 && cw <= 400 && ch >= 110 && ch <= 300);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
