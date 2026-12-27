//! SBD1 decoding, playback and filament accounting.
use super::*;

/// A decoded SBD1 move. Expand the v1 wire ordinal to preserve dense layers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BeadSeg {
    pub p0: [f32; 3],
    pub p1: [f32; 3],
    pub width_mm: f32,
    pub height_mm: f32,
    pub layer_idx: u16,
    pub move_in_layer: u32,
    pub role: u8,
    pub kind: u8,
    pub speed_mm_s: u16,
}

#[derive(Clone, Debug, Default)]
pub struct BeadsFile {
    pub version: u32,
    pub layer_count: u32,
    pub layer_height_mm: f32,
    pub nozzle_mm: f32,
    pub bbox_min: [f32; 3],
    pub bbox_max: [f32; 3],
    // The viewport, active preview and cache all read the same immutable path.
    // A large stream can contain millions of moves.
    pub segments: std::sync::Arc<Vec<BeadSeg>>,
    pub layer_move_counts: Vec<u32>,
    pub(crate) ordered_layers: bool,
}

impl BeadsFile {
    pub const MAGIC: &'static [u8; 4] = b"SBD1";
    pub const HEADER_BYTES: usize = 48;
    pub const RECORD_BYTES: usize = 40;

    pub fn recompute_layer_counts(&mut self) {
        let n = self.layer_count.max(1) as usize;
        self.layer_move_counts = vec![0; n];
        self.ordered_layers = self
            .segments
            .windows(2)
            .all(|p| p[0].layer_idx <= p[1].layer_idx);
        for seg in self.segments.iter() {
            let li = (seg.layer_idx as usize).min(n - 1);
            let m = seg.move_in_layer.saturating_add(1);
            if m > self.layer_move_counts[li] {
                self.layer_move_counts[li] = m;
            }
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut buf =
            Vec::with_capacity(Self::HEADER_BYTES + self.segments.len() * Self::RECORD_BYTES);
        buf.extend_from_slice(Self::MAGIC);
        buf.extend_from_slice(&self.version.to_le_bytes());
        buf.extend_from_slice(&self.layer_count.to_le_bytes());
        buf.extend_from_slice(&(self.segments.len() as u32).to_le_bytes());
        buf.extend_from_slice(&self.layer_height_mm.to_le_bytes());
        buf.extend_from_slice(&self.nozzle_mm.to_le_bytes());
        for c in self.bbox_min {
            buf.extend_from_slice(&c.to_le_bytes());
        }
        for c in self.bbox_max {
            buf.extend_from_slice(&c.to_le_bytes());
        }
        for seg in self.segments.iter() {
            for c in seg.p0 {
                buf.extend_from_slice(&c.to_le_bytes());
            }
            for c in seg.p1 {
                buf.extend_from_slice(&c.to_le_bytes());
            }
            buf.extend_from_slice(&seg.width_mm.to_le_bytes());
            buf.extend_from_slice(&seg.height_mm.to_le_bytes());
            buf.extend_from_slice(&seg.layer_idx.to_le_bytes());
            buf.extend_from_slice(&(seg.move_in_layer.min(u16::MAX as u32) as u16).to_le_bytes());
            buf.push(seg.role);
            buf.push(seg.kind);
            buf.extend_from_slice(&seg.speed_mm_s.to_le_bytes());
        }
        buf
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::HEADER_BYTES || &bytes[0..4] != Self::MAGIC {
            return None;
        }
        let rd_u32 = |o: usize| -> Option<u32> {
            Some(u32::from_le_bytes(bytes.get(o..o + 4)?.try_into().ok()?))
        };
        let rd_f32 = |o: usize| -> Option<f32> {
            Some(f32::from_le_bytes(bytes.get(o..o + 4)?.try_into().ok()?))
        };
        let rd_u16 = |o: usize| -> Option<u16> {
            Some(u16::from_le_bytes(bytes.get(o..o + 2)?.try_into().ok()?))
        };

        let version = rd_u32(4)?;
        let layer_count = rd_u32(8)?;
        let bead_count = rd_u32(12)? as usize;
        let layer_height_mm = rd_f32(16)?;
        let nozzle_mm = rd_f32(20)?;
        let bbox_min = [rd_f32(24)?, rd_f32(28)?, rd_f32(32)?];
        let bbox_max = [rd_f32(36)?, rd_f32(40)?, rd_f32(44)?];

        let expected = Self::HEADER_BYTES + bead_count * Self::RECORD_BYTES;
        if bytes.len() != expected
            || version != 1
            || bead_count == 0
            || layer_count == 0
            || layer_count > u16::MAX as u32 + 1
            || layer_count as usize > bead_count
            || !layer_height_mm.is_finite()
            || layer_height_mm <= 0.
            || !nozzle_mm.is_finite()
            || nozzle_mm <= 0.
            || (0..3).any(|i| {
                !bbox_min[i].is_finite() || !bbox_max[i].is_finite() || bbox_min[i] > bbox_max[i]
            })
        {
            return None;
        }
        let mut segments = Vec::with_capacity(bead_count);
        let mut layer_move_counts = vec![0u32; layer_count as usize];
        let mut ordered_layers = true;
        let mut last_layer = 0;
        for i in 0..bead_count {
            let o = Self::HEADER_BYTES + i * Self::RECORD_BYTES;
            let layer_idx = rd_u16(o + 32)?;
            ordered_layers &= layer_idx >= last_layer;
            last_layer = layer_idx;
            let next = layer_move_counts.get_mut(layer_idx as usize)?;
            // V1 caps the stored counter, never the number of 40-byte
            // records. The order within this layer gives the exact index.
            let move_in_layer = *next;
            if rd_u16(o + 34)? as u32 != move_in_layer.min(u16::MAX as u32) {
                return None;
            }
            *next = next.checked_add(1)?;
            segments.push(BeadSeg {
                p0: [rd_f32(o)?, rd_f32(o + 4)?, rd_f32(o + 8)?],
                p1: [rd_f32(o + 12)?, rd_f32(o + 16)?, rd_f32(o + 20)?],
                width_mm: rd_f32(o + 24)?,
                height_mm: rd_f32(o + 28)?,
                layer_idx,
                move_in_layer,
                role: bytes[o + 36],
                kind: bytes[o + 37],
                speed_mm_s: rd_u16(o + 38)?,
            });
        }
        if segments.iter().any(|s| {
            s.layer_idx as u32 >= layer_count
                || !s.width_mm.is_finite()
                || !s.height_mm.is_finite()
                || s.width_mm < 0.
                || s.height_mm < 0.
                || s.p0.iter().chain(&s.p1).any(|v| !v.is_finite())
        }) {
            return None;
        }
        Some(Self {
            version,
            layer_count,
            layer_height_mm,
            nozzle_mm,
            bbox_min,
            bbox_max,
            segments: std::sync::Arc::new(segments),
            layer_move_counts,
            ordered_layers,
        })
    }

    pub fn load_file(path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        Self::from_bytes(&bytes)
    }

    /// Narrow the draw loop to the requested layer in the ordered planner
    /// stream. Retain the layer filter for older interleaved SBD1 files.
    pub(crate) fn draw_ranges(&self, layer_idx: u16) -> (&[BeadSeg], &[BeadSeg]) {
        let all = self.segments.as_slice();
        if !self.ordered_layers {
            return (all, all);
        }
        let first = all.partition_point(|seg| seg.layer_idx < layer_idx);
        let count = self
            .layer_move_counts
            .get(layer_idx as usize)
            .copied()
            .unwrap_or(0) as usize;
        (&all[..first], &all[first..(first + count).min(all.len())])
    }

    /// Support interfaces may introduce extra Z levels. The nominal profile
    /// height is not a layer coordinate. Ignore travel and retraction lifts.
    pub fn extrusion_z_mm(&self, layer_1based: u32) -> Option<f32> {
        let li = u16::try_from(layer_1based.checked_sub(1)?).ok()?;
        self.draw_ranges(li)
            .1
            .iter()
            .find(|s| s.layer_idx == li && s.kind == 0)
            .map(|s| s.p1[2])
    }

    pub fn moves_in_layer(&self, layer_1based: u32) -> u32 {
        let idx = layer_1based.saturating_sub(1) as usize;
        self.layer_move_counts.get(idx).copied().unwrap_or(1).max(1)
    }
}

#[derive(Clone, Debug, Default)]
pub struct BeadRoleCounts {
    pub outer_wall: usize,
    pub inner_wall: usize,
    pub infill: usize,
    pub support: usize,
    pub travel: usize,
    pub top_bottom: usize,
}

#[derive(Clone, Debug, Default)]
pub struct FabSliceSummary {
    pub part_id: String,
    pub beads_path: PathBuf,
    pub beads_sha256: String,
    pub gcode_3mf_path: Option<PathBuf>,
    pub layer_count: u32,
    pub total_moves: usize,
    pub layer_height_mm: f32,
    pub nozzle_mm: f32,
    pub infill_pct: f32,
    pub infill_pattern: String,
    pub filament_g: f64,
    pub print_time_min: f64,
    pub material_cost_cny: f64,
    pub has_overhang_supports: bool,
    pub slicer_engine: String,
    pub role_counts: BeadRoleCounts,
}

impl FabSliceSummary {
    pub fn usage(&self) -> solid_geometry::printing::Usage {
        solid_geometry::printing::Usage::Fdm {
            minutes: self.print_time_min,
            filament_g: self.filament_g,
            material_cny: self.material_cost_cny,
        }
    }
}
