//! Shell erosion and lattice support in the interior sampling grid.
use super::{CELL_EMPTY, CELL_LATTICE, CELL_WALL};

/// 2-pass 2D Chamfer distance transform (in mm) from every solid cell to the nearest empty cell.
fn chamfer_distance_mm(mask: &[u8], nx: usize, ny: usize, pitch: f64) -> Vec<f64> {
    let n = nx * ny;
    let inf = 1e9_f64;
    let mut dist = vec![inf; n];
    for i in 0..n {
        if mask[i] == 0 {
            dist[i] = 0.0;
        }
    }
    let d1 = pitch;
    let d2 = pitch * std::f64::consts::SQRT_2;

    // Forward pass (top-left -> bottom-right)
    for y in 1..ny {
        for x in 1..nx {
            let idx = y * nx + x;
            if dist[idx] == 0.0 {
                continue;
            }
            let mut best = dist[idx];
            best = best.min(dist[idx - 1] + d1);
            best = best.min(dist[idx - nx] + d1);
            best = best.min(dist[idx - nx - 1] + d2);
            if x + 1 < nx {
                best = best.min(dist[idx - nx + 1] + d2);
            }
            dist[idx] = best;
        }
    }

    // Backward pass (bottom-right -> top-left)
    for y in (0..(ny - 1)).rev() {
        for x in (0..(nx - 1)).rev() {
            let idx = y * nx + x;
            if dist[idx] == 0.0 {
                continue;
            }
            let mut best = dist[idx];
            best = best.min(dist[idx + 1] + d1);
            best = best.min(dist[idx + nx] + d1);
            best = best.min(dist[idx + nx + 1] + d2);
            if x > 0 {
                best = best.min(dist[idx + nx - 1] + d2);
            }
            dist[idx] = best;
        }
    }

    dist
}

/// Classify every solid cell into `CELL_WALL`, `CELL_LATTICE` (open-cell hexagonal honeycomb), or `CELL_EMPTY`.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_hollow_and_lattice_grids(
    solid_masks: &[Vec<u8>],
    sliced_layers: usize,
    nx: usize,
    ny: usize,
    grid_min_x: f64,
    grid_min_y: f64,
    tile_pitch_mm: f64,
    slice_dz: f64,
    hollow_enabled: bool,
    wall_thickness_mm: f64,
    lattice_infill: bool,
) -> Vec<Vec<u8>> {
    if !hollow_enabled {
        return solid_masks
            .iter()
            .map(|m| {
                m.iter()
                    .map(|&v| if v != 0 { CELL_WALL } else { CELL_EMPTY })
                    .collect()
            })
            .collect();
    }

    let wall_z_slices = ((wall_thickness_mm / slice_dz).ceil() as usize).max(1);
    // Guarantee at least a 1-cell watertight outer shell even on >200 mm parts where pitch ~ wall_thickness.
    let eff_wall_xy_mm = wall_thickness_mm.max(tile_pitch_mm * 1.05);
    let hex_pitch_mm = (wall_thickness_mm * 3.8)
        .max(tile_pitch_mm * 5.2)
        .clamp(6.5, 18.0);
    let rib_half_w = (tile_pitch_mm * 0.65).max(0.42);

    let mut grids = vec![vec![CELL_EMPTY; nx * ny]; sliced_layers];

    for l in 0..sliced_layers {
        let mask = &solid_masks[l];
        let dist_xy = chamfer_distance_mm(mask, nx, ny, tile_pitch_mm);
        let z_lo = l.saturating_sub(wall_z_slices);
        let z_hi = (l + wall_z_slices).min(sliced_layers - 1);
        let near_global_z_cap = l < wall_z_slices || l + wall_z_slices >= sliced_layers;

        for iy in 1..(ny - 1) {
            let wy = grid_min_y + (iy as f64 + 0.5) * tile_pitch_mm;
            let row = iy * nx;
            for ix in 1..(nx - 1) {
                let idx = row + ix;
                if mask[idx] == 0 {
                    continue;
                }
                let mut is_wall = dist_xy[idx] <= eff_wall_xy_mm + 1e-6 || near_global_z_cap;
                if !is_wall {
                    for sm in solid_masks.iter().take(z_hi + 1).skip(z_lo) {
                        if sm[idx] == 0 {
                            is_wall = true;
                            break;
                        }
                    }
                }
                if is_wall {
                    grids[l][idx] = CELL_WALL;
                } else if lattice_infill && dist_xy[idx] > eff_wall_xy_mm + tile_pitch_mm * 1.05 {
                    let wx = grid_min_x + (ix as f64 + 0.5) * tile_pitch_mm;
                    if is_open_cell_honeycomb_rib(wx, wy, hex_pitch_mm, rib_half_w, tile_pitch_mm) {
                        grids[l][idx] = CELL_LATTICE;
                    }
                }
            }
        }
    }

    grids
}

/// Evaluates a crisp 2D open-cell hexagonal honeycomb lattice rib at `(wx, wy)` in mm.
/// Includes engineered resin-drainage pores at hex wall midpoints so internal cavity resin
/// interconnects cleanly to the Ø4 mm outer-wall drain holes without trapping micro-pockets.
fn is_open_cell_honeycomb_rib(
    wx: f64,
    wy: f64,
    hex_pitch_mm: f64,
    rib_half_w: f64,
    tile_pitch_mm: f64,
) -> bool {
    let sqrt3 = 3.0_f64.sqrt();
    let r = hex_pitch_mm / sqrt3; // circumradius of flat-top hex
                                  // Axial fractional coordinates
    let q_f = (2.0 / 3.0 * wx) / r;
    let r_f = (-1.0 / 3.0 * wx + (sqrt3 / 3.0) * wy) / r;
    let s_f = -q_f - r_f;

    // Cube coordinate rounding to nearest hex center
    let mut rq = q_f.round();
    let mut rr = r_f.round();
    let rs = s_f.round();
    let dq = (rq - q_f).abs();
    let dr = (rr - r_f).abs();
    let ds = (rs - s_f).abs();
    if dq > dr && dq > ds {
        rq = -rr - rs;
    } else if dr > ds {
        rr = -rq - rs;
    }

    let cx = r * 1.5 * rq;
    let cy = r * sqrt3 * (rr + 0.5 * rq);
    let dx = (wx - cx).abs();
    let dy = (wy - cy).abs();

    // Distance from local point to the 3 symmetric flat-top hex half-planes (apothem = hex_pitch_mm / 2)
    let apothem = 0.5 * hex_pitch_mm;
    let d_horiz = (apothem - dy).abs();
    let d_diag = (apothem - (0.5 * dy + 0.5 * sqrt3 * dx)).abs();
    let d_edge = d_horiz.min(d_diag);

    if d_edge > rib_half_w {
        return false;
    }

    // Leave a clean resin-drainage pore at each hex wall midpoint (wide enough for 4-connected air flow
    // while strictly capped to <= 28% of hex side length so ribs stay intact on large parts).
    let pore_half = (tile_pitch_mm * 0.85).max(0.65).min(r * 0.28);
    if d_horiz <= d_diag {
        // Horizontal wall midpoint sits at dx == 0
        dx > pore_half
    } else {
        // Sloped wall midpoint sits along tangent vector `(0.5, -sqrt3/2)` where dot == 0
        let tangent = (0.5 * dx - 0.5 * sqrt3 * dy).abs();
        tangent > pore_half
    }
}
