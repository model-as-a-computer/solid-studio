//! Connected air volumes, vents and unsupported islands.
use super::{round2_f32, round3, CELL_EMPTY, CELL_LATTICE, CELL_WALL};
use solid_domain::SlaIslandSpot;
use std::collections::VecDeque;

pub(super) struct SuctionCupAudit {
    pub(super) total_suction_cups: usize,
    pub(super) centers: Vec<(usize, f64, f64, usize)>,
    pub(super) cups_per_layer: Vec<usize>,
    pub(super) suction_area_cm2_per_layer: Vec<f64>,
    pub(super) vented_air: Vec<Vec<bool>>,
}

#[derive(Debug, Clone)]
struct SealedPocket {
    layer: usize,
    centroid_x: usize,
    centroid_y: usize,
}

/// Algorithm 2: Exterior + upward-propagated 4-connected air flood-fill to detect true sealed vacuum traps.
pub(super) fn detect_suction_cups(
    tile_grids: &[Vec<u8>],
    nx: usize,
    ny: usize,
    tile_pitch_mm: f64,
) -> SuctionCupAudit {
    let n_layers = tile_grids.len();
    let n = nx * ny;
    let mut vented_air = vec![vec![false; n]; n_layers];
    let mut cups_per_layer = vec![0usize; n_layers];
    let mut centers = Vec::new();
    let mut suction_area_cm2_per_layer = vec![0.0_f64; n_layers];
    let mut queue: VecDeque<usize> = VecDeque::with_capacity(n / 2);
    let cell_area_cm2 = (tile_pitch_mm * tile_pitch_mm) / 100.0;
    let min_pocket_cells = ((2.0 / (tile_pitch_mm * tile_pitch_mm)).ceil() as usize).max(2);

    for l in 0..n_layers {
        let grid = &tile_grids[l];
        queue.clear();

        // Seed 1: Slice XY perimeter (always open to vat exterior air/resin).
        for ix in 0..nx {
            for iy in [0usize, ny - 1] {
                let idx = iy * nx + ix;
                if grid[idx] == CELL_EMPTY && !vented_air[l][idx] {
                    vented_air[l][idx] = true;
                    queue.push_back(idx);
                }
            }
        }
        for iy in 1..(ny - 1) {
            for ix in [0usize, nx - 1] {
                let idx = iy * nx + ix;
                if grid[idx] == CELL_EMPTY && !vented_air[l][idx] {
                    vented_air[l][idx] = true;
                    queue.push_back(idx);
                }
            }
        }

        // Seed 2: Continuous empty cells directly touching already-vented air on slice `L - 1`.
        // (Slice `0` rests sealed against the solid metal build plate, so no vertical vent from below.)
        if l > 0 {
            for idx in 0..n {
                if grid[idx] == CELL_EMPTY && vented_air[l - 1][idx] && !vented_air[l][idx] {
                    vented_air[l][idx] = true;
                    queue.push_back(idx);
                }
            }
        }

        // 4-connected flood-fill of vented air across empty cells on slice `L`.
        while let Some(cur) = queue.pop_front() {
            let x = cur % nx;
            let y = cur / nx;
            let nbrs = [
                if x > 0 { Some(cur - 1) } else { None },
                if x + 1 < nx { Some(cur + 1) } else { None },
                if y > 0 { Some(cur - nx) } else { None },
                if y + 1 < ny { Some(cur + nx) } else { None },
            ];
            for nb in nbrs.into_iter().flatten() {
                if grid[nb] == CELL_EMPTY && !vented_air[l][nb] {
                    vented_air[l][nb] = true;
                    queue.push_back(nb);
                }
            }
        }

        // Group remaining unvented empty cells into 4-connected sealed suction-cup pockets.
        let mut visited = vec![false; n];
        let mut comp_q: VecDeque<usize> = VecDeque::new();
        for iy in 1..(ny - 1) {
            for ix in 1..(nx - 1) {
                let start = iy * nx + ix;
                if grid[start] != CELL_EMPTY || vented_air[l][start] || visited[start] {
                    continue;
                }
                visited[start] = true;
                comp_q.clear();
                comp_q.push_back(start);
                let mut count = 0usize;
                let (mut sx, mut sy) = (0usize, 0usize);
                while let Some(cur) = comp_q.pop_front() {
                    count += 1;
                    sx += cur % nx;
                    sy += cur / nx;
                    for nb in [cur - 1, cur + 1, cur - nx, cur + nx] {
                        if grid[nb] == CELL_EMPTY && !vented_air[l][nb] && !visited[nb] {
                            visited[nb] = true;
                            comp_q.push_back(nb);
                        }
                    }
                }
                if count >= min_pocket_cells {
                    centers.push((
                        l,
                        sx as f64 / count as f64 + 0.5,
                        sy as f64 / count as f64 + 0.5,
                        count,
                    ));
                    cups_per_layer[l] += 1;
                    suction_area_cm2_per_layer[l] += (count as f64) * cell_area_cm2;
                }
            }
        }
    }

    let total_suction_cups = cups_per_layer.iter().sum();
    SuctionCupAudit {
        total_suction_cups,
        centers,
        cups_per_layer,
        suction_area_cm2_per_layer,
        vented_air,
    }
}

/// Punch up to 2 real Ø4.0 mm (`radius = 2.0 mm`) drain channels through the thinnest outer wall
/// at the lowest sealed suction-cup cavities so exterior air physically vents the trapped cavities.
#[allow(clippy::too_many_arguments)]
pub(super) fn punch_drain_holes(
    tile_grids: &mut [Vec<u8>],
    nx: usize,
    ny: usize,
    grid_min_x: f64,
    grid_min_y: f64,
    tile_pitch_mm: f64,
    slice_dz: f64,
) -> Vec<[f32; 3]> {
    let mut holes: Vec<[f32; 3]> = Vec::new();
    let drain_radius_mm = 2.0_f64; // Ø4.0 mm real drain hole
    let z_half_slices = ((drain_radius_mm / slice_dz).ceil() as usize).max(1);
    let dirs: [(isize, isize); 8] = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];

    // Up to 2 drain holes targeting the lowest slice of the LARGEST 3D-connected vacuum cavities.
    let mut used_dir_idx: Option<usize> = None;
    for hole_slot in 0..2 {
        let audit = detect_suction_cups(tile_grids, nx, ny, tile_pitch_mm);
        let target =
            if let Some(p) = find_largest_3d_cavity_bottom(tile_grids, &audit.vented_air, nx, ny) {
                p
            } else if hole_slot == 1 && !holes.is_empty() {
                // Primary drain hole already vented 100% of suction cups!
                // Place secondary Ø4 mm air-relief balancing vent on the opposite side of the first cavity.
                let prev = holes[0];
                let l_target = (((prev[2] as f64) / slice_dz).floor() as usize)
                    .min(tile_grids.len().saturating_sub(1));
                let cx = (((prev[0] as f64 - grid_min_x) / tile_pitch_mm).floor() as isize)
                    .clamp(1, (nx as isize) - 2) as usize;
                let cy = (((prev[1] as f64 - grid_min_y) / tile_pitch_mm).floor() as isize)
                    .clamp(1, (ny as isize) - 2) as usize;
                SealedPocket {
                    layer: l_target,
                    centroid_x: cx,
                    centroid_y: cy,
                }
            } else {
                break;
            };

        let l0 = target.layer;
        let cx = target.centroid_x;
        let cy = target.centroid_y;

        // Pick shortest exterior exit ray (on hole #2 prefer opposite/different exit direction).
        let mut best_dir = 0usize;
        let mut best_dist = f64::INFINITY;
        let mut best_wall_pt = (cx, cy);
        let mut best_end_pt = (cx, cy);

        for (di, &(dx, dy)) in dirs.iter().enumerate() {
            if hole_slot == 1 && used_dir_idx == Some(di) {
                continue;
            }
            let step_len = ((dx * dx + dy * dy) as f64).sqrt();
            let mut sx = cx as isize;
            let mut sy = cy as isize;
            let mut steps = 0usize;
            let mut wall_hit = None;
            let mut reached_ext = false;
            while sx > 0 && sx < (nx as isize) - 1 && sy > 0 && sy < (ny as isize) - 1 {
                sx += dx;
                sy += dy;
                steps += 1;
                let idx = (sy as usize) * nx + (sx as usize);
                if tile_grids[l0][idx] == CELL_WALL && wall_hit.is_none() {
                    wall_hit = Some((sx as usize, sy as usize));
                }
                if audit.vented_air[l0][idx] {
                    reached_ext = true;
                    break;
                }
            }
            let dist = (steps as f64) * step_len;
            if reached_ext && dist < best_dist {
                best_dist = dist;
                best_dir = di;
                best_wall_pt = wall_hit.unwrap_or((
                    sx.clamp(1, (nx as isize) - 2) as usize,
                    sy.clamp(1, (ny as isize) - 2) as usize,
                ));
                best_end_pt = (
                    sx.clamp(0, (nx as isize) - 1) as usize,
                    sy.clamp(0, (ny as isize) - 1) as usize,
                );
            }
        }

        used_dir_idx = Some(best_dir);

        // Carve a genuine Ø4.0 mm circular-profile drain channel from cavity interior `(cx, cy)`
        // all the way out to `best_end_pt` in exterior air across `z` layers `[l0..=l0+2*z_half]`.
        let ax = grid_min_x + (cx as f64 + 0.5) * tile_pitch_mm;
        let ay = grid_min_y + (cy as f64 + 0.5) * tile_pitch_mm;
        let bx = grid_min_x + (best_end_pt.0 as f64 + 0.5) * tile_pitch_mm;
        let by = grid_min_y + (best_end_pt.1 as f64 + 0.5) * tile_pitch_mm;
        let abx = bx - ax;
        let aby = by - ay;
        let ab_len2 = (abx * abx + aby * aby).max(1e-6);

        let l_start = l0;
        let l_end = (l0 + z_half_slices * 2).min(tile_grids.len() - 1);
        let z_center = ((l_start + l_end) as f64 * 0.5 + 0.5) * slice_dz;
        let eff_rad = drain_radius_mm.max(tile_pitch_mm * 1.15);

        for (l, grid) in tile_grids
            .iter_mut()
            .enumerate()
            .take(l_end + 1)
            .skip(l_start)
        {
            let dz = ((l as f64 + 0.5) * slice_dz - z_center).abs();
            // Always keep full drain width at `l == l_start` so lowest cavity floor vents 100%.
            let r_xy = if l == l_start {
                eff_rad
            } else if dz < eff_rad {
                (eff_rad * eff_rad - dz * dz)
                    .sqrt()
                    .max(tile_pitch_mm * 0.75)
            } else {
                continue;
            };
            let r_xy2 = r_xy * r_xy;
            for iy in 1..(ny - 1) {
                let py = grid_min_y + (iy as f64 + 0.5) * tile_pitch_mm;
                let row = iy * nx;
                for ix in 1..(nx - 1) {
                    if grid[row + ix] == CELL_EMPTY {
                        continue;
                    }
                    let px = grid_min_x + (ix as f64 + 0.5) * tile_pitch_mm;
                    let t = (((px - ax) * abx + (py - ay) * aby) / ab_len2).clamp(0.0, 1.0);
                    let qx = ax + t * abx;
                    let qy = ay + t * aby;
                    let d2 = (px - qx) * (px - qx) + (py - qy) * (py - qy);
                    if d2 <= r_xy2 {
                        grid[row + ix] = CELL_EMPTY;
                    }
                }
            }
        }

        let hole_wx = (grid_min_x + (best_wall_pt.0 as f64 + 0.5) * tile_pitch_mm) as f32;
        let hole_wy = (grid_min_y + (best_wall_pt.1 as f64 + 0.5) * tile_pitch_mm) as f32;
        let hole_wz = (((l0 as f64) + 0.5) * slice_dz) as f32;
        holes.push([
            round2_f32(hole_wx),
            round2_f32(hole_wy),
            round2_f32(hole_wz),
        ]);
    }

    holes
}

/// Find the largest 3D-connected sealed vacuum cavity across `(layer, x, y)` and return the centroid
/// of its lowest slice (`min_layer`) so Ø4 mm drain holes always vent major cavities rather than specks.
fn find_largest_3d_cavity_bottom(
    tile_grids: &[Vec<u8>],
    vented_air: &[Vec<bool>],
    nx: usize,
    ny: usize,
) -> Option<SealedPocket> {
    let n_layers = tile_grids.len();
    let n = nx * ny;
    let mut visited = vec![vec![false; n]; n_layers];
    let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
    let mut best: Option<(usize, SealedPocket)> = None;

    for l0 in 0..n_layers {
        for iy0 in 1..(ny - 1) {
            for ix0 in 1..(nx - 1) {
                let idx0 = iy0 * nx + ix0;
                if tile_grids[l0][idx0] != CELL_EMPTY || vented_air[l0][idx0] || visited[l0][idx0] {
                    continue;
                }
                visited[l0][idx0] = true;
                queue.clear();
                queue.push_back((l0, idx0));

                let mut total_cells = 0usize;
                let mut min_layer = l0;
                let mut min_layer_sum_x = 0usize;
                let mut min_layer_sum_y = 0usize;
                let mut min_layer_cnt = 0usize;

                while let Some((l, idx)) = queue.pop_front() {
                    let x = idx % nx;
                    let y = idx / nx;
                    total_cells += 1;
                    if l < min_layer {
                        min_layer = l;
                        min_layer_sum_x = x;
                        min_layer_sum_y = y;
                        min_layer_cnt = 1;
                    } else if l == min_layer {
                        min_layer_sum_x += x;
                        min_layer_sum_y += y;
                        min_layer_cnt += 1;
                    }

                    // 4-connected XY neighbors
                    for nb in [idx - 1, idx + 1, idx - nx, idx + nx] {
                        if tile_grids[l][nb] == CELL_EMPTY && !vented_air[l][nb] && !visited[l][nb]
                        {
                            visited[l][nb] = true;
                            queue.push_back((l, nb));
                        }
                    }
                    // Z neighbors (`l - 1` and `l + 1`)
                    if l > 0
                        && tile_grids[l - 1][idx] == CELL_EMPTY
                        && !vented_air[l - 1][idx]
                        && !visited[l - 1][idx]
                    {
                        visited[l - 1][idx] = true;
                        queue.push_back((l - 1, idx));
                    }
                    if l + 1 < n_layers
                        && tile_grids[l + 1][idx] == CELL_EMPTY
                        && !vented_air[l + 1][idx]
                        && !visited[l + 1][idx]
                    {
                        visited[l + 1][idx] = true;
                        queue.push_back((l + 1, idx));
                    }
                }

                if total_cells >= 2 && best.as_ref().is_none_or(|(b, _)| total_cells > *b) {
                    best = Some((
                        total_cells,
                        SealedPocket {
                            layer: min_layer,
                            centroid_x: min_layer_sum_x / min_layer_cnt.max(1),
                            centroid_y: min_layer_sum_y / min_layer_cnt.max(1),
                        },
                    ));
                }
            }
        }
    }

    best.map(|(_, p)| p)
}

/// Open 1-cell resin-drainage ports through internal `CELL_LATTICE` ribs whenever a tiny lattice
/// pocket sits adjacent to already-vented cavity air (strictly NEVER modifies outer `CELL_WALL`).
pub(super) fn vent_internal_lattice_micro_pockets(
    tile_grids: &mut [Vec<u8>],
    nx: usize,
    ny: usize,
    tile_pitch_mm: f64,
) {
    for _pass in 0..3 {
        let audit = detect_suction_cups(tile_grids, nx, ny, tile_pitch_mm);
        if audit.total_suction_cups == 0 {
            break;
        }
        let mut opened = false;
        for (l, grid) in tile_grids.iter_mut().enumerate() {
            if audit.cups_per_layer[l] == 0 {
                continue;
            }
            let vented = &audit.vented_air[l];
            let mut to_clear: Vec<usize> = Vec::new();
            for iy in 1..(ny - 1) {
                for ix in 1..(nx - 1) {
                    let idx = iy * nx + ix;
                    if grid[idx] != CELL_LATTICE {
                        continue;
                    }
                    let nbrs = [idx - 1, idx + 1, idx - nx, idx + nx];
                    let touches_vented =
                        nbrs.iter().any(|&nb| grid[nb] == CELL_EMPTY && vented[nb]);
                    let touches_sealed =
                        nbrs.iter().any(|&nb| grid[nb] == CELL_EMPTY && !vented[nb]);
                    if touches_vented && touches_sealed {
                        to_clear.push(idx);
                    }
                }
            }
            if !to_clear.is_empty() {
                opened = true;
                for idx in to_clear {
                    grid[idx] = CELL_EMPTY;
                }
            }
        }
        if !opened {
            break;
        }
    }
}

/// Algorithm 1: Detect unsupported floating islands on slice `L >= 1`
/// (8-connected active components having ZERO 3x3 overlap with active tiles on slice `L - 1`).
pub(super) fn detect_unsupported_islands(
    tile_grids: &[Vec<u8>],
    nx: usize,
    ny: usize,
    grid_min_x: f64,
    grid_min_y: f64,
    tile_pitch_mm: f64,
    slice_dz: f64,
) -> Vec<SlaIslandSpot> {
    let mut islands = Vec::new();
    let n = nx * ny;
    let cell_area_mm2 = tile_pitch_mm * tile_pitch_mm;
    let mut visited = vec![false; n];
    let mut queue: VecDeque<usize> = VecDeque::new();

    for l in 1..tile_grids.len() {
        let cur = &tile_grids[l];
        let prev = &tile_grids[l - 1];
        visited.fill(false);

        for iy in 1..(ny - 1) {
            for ix in 1..(nx - 1) {
                let start = iy * nx + ix;
                if cur[start] == CELL_EMPTY || visited[start] {
                    continue;
                }
                visited[start] = true;
                queue.clear();
                queue.push_back(start);

                let mut supported = false;
                let mut sum_x = 0.0_f64;
                let mut sum_y = 0.0_f64;
                let mut count = 0usize;

                while let Some(idx) = queue.pop_front() {
                    let x = idx % nx;
                    let y = idx / nx;
                    sum_x += grid_min_x + (x as f64 + 0.5) * tile_pitch_mm;
                    sum_y += grid_min_y + (y as f64 + 0.5) * tile_pitch_mm;
                    count += 1;

                    if !supported {
                        'nbr_prev: for dy in -1isize..=1 {
                            let py = (y as isize + dy) as usize;
                            for dx in -1isize..=1 {
                                let px = (x as isize + dx) as usize;
                                if prev[py * nx + px] != CELL_EMPTY {
                                    supported = true;
                                    break 'nbr_prev;
                                }
                            }
                        }
                    }

                    for dy in -1isize..=1 {
                        let ny_i = y as isize + dy;
                        if ny_i <= 0 || ny_i >= (ny as isize) - 1 {
                            continue;
                        }
                        for dx in -1isize..=1 {
                            if dx == 0 && dy == 0 {
                                continue;
                            }
                            let nx_i = x as isize + dx;
                            if nx_i <= 0 || nx_i >= (nx as isize) - 1 {
                                continue;
                            }
                            let nb = (ny_i as usize) * nx + (nx_i as usize);
                            if cur[nb] != CELL_EMPTY && !visited[nb] {
                                visited[nb] = true;
                                queue.push_back(nb);
                            }
                        }
                    }
                }

                if !supported && count > 0 {
                    islands.push(SlaIslandSpot {
                        layer: l,
                        z_mm: round3((l as f64 + 0.5) * slice_dz),
                        x_mm: round3(sum_x / (count as f64)),
                        y_mm: round3(sum_y / (count as f64)),
                        area_mm2: round3((count as f64) * cell_area_mm2),
                    });
                }
            }
        }
    }

    islands
}
