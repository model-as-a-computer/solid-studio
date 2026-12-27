use super::vertical_axis;

/// A rigid quarter turn followed by translation to the middle of the bed.
/// The planner and the unprinted CAD overlay must use the same coordinates,
/// even when supports extend beyond the original part on only one side.
#[derive(Clone, Copy, Debug)]
pub struct BedPlacement {
    axis: usize,
    shift: [f64; 3],
    pub span_mm: [f64; 3],
}

impl BedPlacement {
    pub fn new(lo: [f64; 3], hi: [f64; 3], degrees: u16) -> Result<Self, String> {
        let mut span_mm = std::array::from_fn(|i| hi[i] - lo[i]);
        if span_mm.iter().any(|d| !d.is_finite() || *d <= 0.) {
            return Err("Degenerate or non-finite print mesh".into());
        }
        let axis = vertical_axis(span_mm, degrees)?;
        span_mm.swap(axis, 2);
        let mut placement = Self { axis, shift: [0.; 3], span_mm };
        let center = placement.direction(std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5));
        placement.shift = [128. - center[0], 128. - center[1], -lo[axis]];
        Ok(placement)
    }

    pub fn direction(self, mut v: [f64; 3]) -> [f64; 3] {
        if self.axis != 2 {
            let z = v[self.axis];
            v[self.axis] = -v[2];
            v[2] = z;
        }
        v
    }

    pub fn point(self, p: [f64; 3]) -> [f64; 3] {
        let rotated = self.direction(p);
        std::array::from_fn(|i| rotated[i] + self.shift[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fdm_placement_keeps_full_scale_and_moves_normals_without_translation() {
        let min = [32., -10., 7.];
        let max = [232., 30., 15.];
        let flat = BedPlacement::new(min, max, 0).unwrap();
        assert_eq!(flat.point(min), [28., 108., 0.]);
        assert_eq!(flat.point(max), [228., 148., 8.]);
        let x_up = BedPlacement::new(min, max, 90).unwrap();
        assert_eq!(x_up.span_mm, [8., 40., 200.]);
        assert_eq!(x_up.point(min), [132., 108., 0.]);
        assert_eq!(x_up.point(max), [124., 148., 200.]);
        assert_eq!(x_up.direction([0., 0., 1.]), [-1., 0., 0.]);
        let y_up = BedPlacement::new([0.; 3], [10., 30., 6.], 90).unwrap();
        assert_eq!(y_up.point([5., 0., 3.]), [128., 128., 0.]);
        assert_eq!(y_up.direction([0., 1., 0.]), [0., 0., 1.]);
        assert!(BedPlacement::new(min, max, 45).is_err());
        assert!(BedPlacement::new([0.; 3], [0., 10., 1.], 0).is_err());
    }
}
