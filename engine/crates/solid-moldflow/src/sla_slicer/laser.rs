//! Contour and scan segments for each exposure layer.
use super::{
    Sld1HatchSeg, CELL_EMPTY, CELL_LATTICE, CELL_WALL, HATCH_ROLE_135, HATCH_ROLE_45,
    HATCH_ROLE_INNER_BORDER, HATCH_ROLE_LATTICE, HATCH_ROLE_OUTER_BORDER,
};

/// Generate real 2D border contours (`OuterBorder`, `InnerBorder`) AND alternating `45°` / `135°`
/// laser galvo hatch scan vectors (`Hatch45`, `Hatch135`, `LatticeScan`) on slice `layer_idx`.
#[allow(clippy::too_many_arguments)]
pub(super) fn generate_layer_borders_and_hatches(
    grid: &[u8],
    vented_air: &[bool],
    layer_idx: usize,
    nx: usize,
    ny: usize,
    grid_min_x: f64,
    grid_min_y: f64,
    pitch: f64,
) -> Vec<Sld1HatchSeg> {
    let mut segs: Vec<Sld1HatchSeg> = Vec::new();

    // 1. Horizontal border segments (top/bottom edges of WallTile cells, collinearly merged).
    for iy in 1..(ny - 1) {
        let y_bot = (grid_min_y + (iy as f64) * pitch) as f32;
        let y_top = (grid_min_y + ((iy + 1) as f64) * pitch) as f32;

        // Bottom edge (transition with `iy - 1`)
        emit_horizontal_border_row(
            grid,
            vented_air,
            nx,
            iy,
            iy - 1,
            y_bot,
            grid_min_x,
            pitch,
            &mut segs,
        );
        // Top edge (transition with `iy + 1`)
        emit_horizontal_border_row(
            grid,
            vented_air,
            nx,
            iy,
            iy + 1,
            y_top,
            grid_min_x,
            pitch,
            &mut segs,
        );
    }

    // 2. Vertical border segments (left/right edges of WallTile cells, collinearly merged).
    for ix in 1..(nx - 1) {
        let x_left = (grid_min_x + (ix as f64) * pitch) as f32;
        let x_right = (grid_min_x + ((ix + 1) as f64) * pitch) as f32;
        emit_vertical_border_col(
            grid,
            vented_air,
            nx,
            ny,
            ix,
            ix - 1,
            x_left,
            grid_min_y,
            pitch,
            &mut segs,
        );
        emit_vertical_border_col(
            grid,
            vented_air,
            nx,
            ny,
            ix,
            ix + 1,
            x_right,
            grid_min_y,
            pitch,
            &mut segs,
        );
    }

    // 3. Alternating 45° (even layers) / 135° (odd layers) internal Laser Hatch Scan Vectors.
    let hatch_stride = 2isize;
    let half_step = 0.45 * pitch;
    if layer_idx.is_multiple_of(2) {
        // 45° scan lines: `ix - iy = d`, stepping `(ix+1, iy+1)` -> `dx == dy > 0` (+45°).
        let d_min = -((ny as isize) - 2);
        let d_max = (nx as isize) - 2;
        let mut d = d_min;
        while d <= d_max {
            let iy_start = (1isize).max(1 - d);
            let iy_end = ((ny as isize) - 2).min((nx as isize) - 2 - d);
            let mut iy = iy_start;
            while iy <= iy_end {
                let ix = iy + d;
                let cell = grid[(iy as usize) * nx + (ix as usize)];
                if cell == CELL_EMPTY {
                    iy += 1;
                    continue;
                }
                let run_start_iy = iy;
                while iy <= iy_end {
                    let c2 = grid[(iy as usize) * nx + ((iy + d) as usize)];
                    if c2 != cell {
                        break;
                    }
                    iy += 1;
                }
                let run_end_iy = iy - 1;
                let run_start_ix = run_start_iy + d;
                let run_end_ix = run_end_iy + d;
                let x0 = grid_min_x + (run_start_ix as f64 + 0.5) * pitch - half_step;
                let y0 = grid_min_y + (run_start_iy as f64 + 0.5) * pitch - half_step;
                let x1 = grid_min_x + (run_end_ix as f64 + 0.5) * pitch + half_step;
                let y1 = grid_min_y + (run_end_iy as f64 + 0.5) * pitch + half_step;
                let role = if cell == CELL_LATTICE {
                    HATCH_ROLE_LATTICE
                } else {
                    HATCH_ROLE_45
                };
                segs.push(Sld1HatchSeg {
                    x0: x0 as f32,
                    y0: y0 as f32,
                    x1: x1 as f32,
                    y1: y1 as f32,
                    role,
                });
            }
            d += hatch_stride;
        }
    } else {
        // 135° scan lines: `ix + iy = s`, stepping `(ix+1, iy-1)` -> `dx == -dy > 0` (-45° / 135°).
        let s_min = 2isize;
        let s_max = (nx as isize) + (ny as isize) - 4;
        let mut s = s_min;
        while s <= s_max {
            let ix_start = (1isize).max(s - ((ny as isize) - 2));
            let ix_end = ((nx as isize) - 2).min(s - 1);
            let mut ix = ix_start;
            while ix <= ix_end {
                let iy = s - ix;
                let cell = grid[(iy as usize) * nx + (ix as usize)];
                if cell == CELL_EMPTY {
                    ix += 1;
                    continue;
                }
                let run_start_ix = ix;
                while ix <= ix_end {
                    let c2 = grid[((s - ix) as usize) * nx + (ix as usize)];
                    if c2 != cell {
                        break;
                    }
                    ix += 1;
                }
                let run_end_ix = ix - 1;
                let run_start_iy = s - run_start_ix;
                let run_end_iy = s - run_end_ix;
                let x0 = grid_min_x + (run_start_ix as f64 + 0.5) * pitch - half_step;
                let y0 = grid_min_y + (run_start_iy as f64 + 0.5) * pitch + half_step;
                let x1 = grid_min_x + (run_end_ix as f64 + 0.5) * pitch + half_step;
                let y1 = grid_min_y + (run_end_iy as f64 + 0.5) * pitch - half_step;
                let role = if cell == CELL_LATTICE {
                    HATCH_ROLE_LATTICE
                } else {
                    HATCH_ROLE_135
                };
                segs.push(Sld1HatchSeg {
                    x0: x0 as f32,
                    y0: y0 as f32,
                    x1: x1 as f32,
                    y1: y1 as f32,
                    role,
                });
            }
            s += hatch_stride;
        }
    }

    segs
}

#[allow(clippy::too_many_arguments)]
fn emit_horizontal_border_row(
    grid: &[u8],
    vented_air: &[bool],
    nx: usize,
    iy: usize,
    nbr_iy: usize,
    y_world: f32,
    grid_min_x: f64,
    pitch: f64,
    segs: &mut Vec<Sld1HatchSeg>,
) {
    let mut ix = 1usize;
    while ix < nx - 1 {
        let cur = grid[iy * nx + ix];
        let nb_idx = nbr_iy * nx + ix;
        if cur == CELL_WALL && grid[nb_idx] == CELL_EMPTY {
            let role = if vented_air[nb_idx] {
                HATCH_ROLE_OUTER_BORDER
            } else {
                HATCH_ROLE_INNER_BORDER
            };
            let x_start = ix;
            ix += 1;
            while ix < nx - 1 {
                let c2 = grid[iy * nx + ix];
                let n2 = nbr_iy * nx + ix;
                if c2 != CELL_WALL || grid[n2] != CELL_EMPTY {
                    break;
                }
                let r2 = if vented_air[n2] {
                    HATCH_ROLE_OUTER_BORDER
                } else {
                    HATCH_ROLE_INNER_BORDER
                };
                if r2 != role {
                    break;
                }
                ix += 1;
            }
            segs.push(Sld1HatchSeg {
                x0: (grid_min_x + (x_start as f64) * pitch) as f32,
                y0: y_world,
                x1: (grid_min_x + (ix as f64) * pitch) as f32,
                y1: y_world,
                role,
            });
        } else {
            ix += 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_vertical_border_col(
    grid: &[u8],
    vented_air: &[bool],
    nx: usize,
    ny: usize,
    ix: usize,
    nbr_ix: usize,
    x_world: f32,
    grid_min_y: f64,
    pitch: f64,
    segs: &mut Vec<Sld1HatchSeg>,
) {
    let mut iy = 1usize;
    while iy < ny - 1 {
        let cur = grid[iy * nx + ix];
        let nb_idx = iy * nx + nbr_ix;
        if cur == CELL_WALL && grid[nb_idx] == CELL_EMPTY {
            let role = if vented_air[nb_idx] {
                HATCH_ROLE_OUTER_BORDER
            } else {
                HATCH_ROLE_INNER_BORDER
            };
            let y_start = iy;
            iy += 1;
            while iy < ny - 1 {
                let c2 = grid[iy * nx + ix];
                let n2 = iy * nx + nbr_ix;
                if c2 != CELL_WALL || grid[n2] != CELL_EMPTY {
                    break;
                }
                let r2 = if vented_air[n2] {
                    HATCH_ROLE_OUTER_BORDER
                } else {
                    HATCH_ROLE_INNER_BORDER
                };
                if r2 != role {
                    break;
                }
                iy += 1;
            }
            segs.push(Sld1HatchSeg {
                x0: x_world,
                y0: (grid_min_y + (y_start as f64) * pitch) as f32,
                x1: x_world,
                y1: (grid_min_y + (iy as f64) * pitch) as f32,
                role,
            });
        } else {
            iy += 1;
        }
    }
}
