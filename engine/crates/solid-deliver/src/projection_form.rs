//! Each projection is one reusable vector Form XObject. Both the context
//! view and its 4x enlargement reference exactly the same paths. The clip
//! and placement transform live on the page alongside readable callouts.
use super::{PdfCanvas, ProjEdge2d};
use flate2::{write::ZlibEncoder, Compression};
use std::{collections::BTreeSet, fmt::Write as _, io::Write};

#[derive(Default)]
pub(super) struct Forms(Vec<Vec<u8>>);

pub(super) const SIDE: f64 = 166.;

impl Forms {
    pub fn iter(&self) -> impl Iterator<Item = &[u8]> {
        self.0.iter().map(Vec::as_slice)
    }
    pub fn register(&mut self, lines: impl Iterator<Item = [f64; 4]>, side: f64) -> Result<usize, String> {
        let mut paths = BTreeSet::new();
        for line in lines {
            if line
                .iter()
                .any(|x| !x.is_finite() || *x < -0.0001 || *x > side + 0.0001)
            {
                return Err("Projection outside drawing frame".into());
            }
            // Deduplicate coincident lines at one thousandth of a point.
            let [x, y, u, v] = line.map(|x| (x * 1000.).round() as i32);
            if (x, y) == (u, v) {
                continue;
            }
            paths.insert(if (x, y) < (u, v) {
                [x, y, u, v]
            } else {
                [u, v, x, y]
            });
        }
        if paths.is_empty() {
            return Err("No drawable projection paths".into());
        }
        let mut raw = String::with_capacity(paths.len() * 32);
        raw.push_str("0.001 0 0 0.001 0 0 cm\n");
        let mut count = 0;
        for [x, y, u, v] in paths {
            writeln!(raw, "{x} {y} m {u} {v} l").unwrap();
            count += 1;
            if count % 128 == 0 {
                raw.push_str("S\n")
            }
        }
        if count % 128 != 0 {
            raw.push_str("S\n")
        }
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(raw.as_bytes()).map_err(|e| e.to_string())?;
        let bytes = encoder.finish().map_err(|e| e.to_string())?;
        let mut body=format!("<< /Type /XObject /Subtype /Form /BBox [0 0 {side:.3} {side:.3}] /Resources << >> /Filter /FlateDecode /Length {} >>\nstream\n",bytes.len()).into_bytes();
        body.extend_from_slice(&bytes);
        body.extend_from_slice(b"\nendstream");
        self.0.push(body);
        Ok(self.0.len() - 1)
    }

    pub fn overview(
        &mut self,
        edges: &[ProjEdge2d],
        scale: f64,
        cu: f64,
        cv: f64,
    ) -> Result<[Option<usize>; 2], String> {
        let mut forms = [None; 2];
        for (i, visible) in [false, true].into_iter().enumerate() {
            let paths = edges.iter().filter(|e| e.visible == visible).map(|e| {
                [
                    125. + (e.u0 - cu) * scale,
                    125. + (e.v0 - cv) * scale,
                    125. + (e.u1 - cu) * scale,
                    125. + (e.v1 - cv) * scale,
                ]
            });
            if edges.iter().any(|e| e.visible == visible) {
                forms[i] = Some(self.register(paths, 250.)?);
            }
        }
        Ok(forms)
    }
}

impl PdfCanvas {
    pub(super) fn place_projection(
        &mut self,
        id: usize,
        style: ([f64; 3], f64, bool),
        xy: [f64; 2],
        crop: Option<[f32; 2]>,
    ) {
        self.forms.insert(id);
        let ([r, g, b], width, dashed) = style;
        let [x, y] = xy;
        let (left, bottom, scale) = if let Some([u, v]) = crop {
            writeln!(self.stream, "q {x:.3} {y:.3} {SIDE} {SIDE} re W n").unwrap();
            (
                x + SIDE * (0.5 - 4. * u as f64),
                y + SIDE * (0.5 - 4. * (1. - v as f64)),
                4.,
            )
        } else {
            self.stream.push_str("q\n");
            (x, y, 1.)
        };
        // Form coordinates are integers in thousandths of a point.
        // Stroke widths and dash lengths are measured in the same space.
        let factor = 1000. / scale;
        let dash = if dashed {
            format!("{} {}", 3. * factor, 2. * factor)
        } else {
            String::new()
        };
        writeln!(
            self.stream,
            "{r} {g} {b} RG {:.4} w [{dash}] 0 d {scale} 0 0 {scale} {left:.4} {bottom:.4} cm /V{id} Do Q",
            width * factor
        )
        .unwrap();
    }
}
