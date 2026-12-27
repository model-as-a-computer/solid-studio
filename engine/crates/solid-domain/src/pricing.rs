//! One planning schedule for allocation, process studies, structural
//! comparisons and delivery. Use measured usage in place of preliminary
//! rates once slicing or a fill study has supplied it.
use crate::mold_inputs::{self as tool, MoldVariant, ToolMetal};
use crate::{MaterialEntry50, PartGeometryMetrics, ProcessKind};
use solid_geometry::{dfm::Method, machining, printing};

/// An open surface has no reliable volume. A rectangular stock estimate
/// uses only the measured extent, never a guessed thickness or a fabricated
/// printable mesh. These metrics have no source, identity or mesh hash.
pub fn stock_estimate(size: [f32; 3]) -> Option<PartGeometryMetrics> {
    let [x, y, z] = size.map(f64::from);
    if ![x, y, z].into_iter().all(|v| v.is_finite() && v > 0.) {
        return None;
    }
    Some(PartGeometryMetrics {
        bbox_min_mm: [0.; 3],
        bbox_max_mm: size,
        bbox_size_mm: size,
        centroid_mm: size.map(|v| v * 0.5),
        volume_cm3: x * y * z / 1000.,
        surface_area_cm2: 2. * (x * y + y * z + z * x) / 100.,
        tri_count: 0,
        overhang_ratio: 0.,
        is_thin_shell: false,
        is_outer_cover: false,
        is_tiny_hardware: false,
        is_watertight: false,
        boundary_edges: 0,
        geometry_sha256: None,
        mesh_sha256: None,
    })
}

/// Return the amortized unit price and the upfront tooling payment in CNY.
/// A tooling rate is per set. Round to cents per member, before aggregation.
pub fn quote(mold: bool, piece: f64, tool: f64, capacity: u32, quantity: f64) -> (f64, f64) {
    let count = if mold {
        tool::sets(capacity, quantity)
    } else {
        1.
    };
    machining::quote(mold, piece, tool * count, quantity)
}

#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub size_mm: [f32; 3],
    pub volume_cm3: f64,
    pub area_cm2: f64,
}

impl From<&PartGeometryMetrics> for Part {
    fn from(m: &PartGeometryMetrics) -> Self {
        Self {
            size_mm: m.bbox_size_mm,
            volume_cm3: m.volume_cm3,
            area_cm2: m.surface_area_cm2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MoldRates {
    pub piece: f64,
    pub tool: f64,
    pub capacity: u32,
}

impl MoldRates {
    pub fn quote(self, qty: f64) -> (f64, f64) {
        quote(true, self.piece, self.tool, self.capacity, qty)
    }
}

pub fn cnc_factor(material: &str) -> Result<f64, String> {
    match material {
        "al_6061_t6_ref" | "al6061" => Ok(1.),
        "al_7075_t6_ref" | "al7075" => Ok(1.28),
        "sus304" => Ok(1.85),
        _ => Err(format!("Unknown CNC material {material}")),
    }
}

impl Part {
    pub fn mold(
        self,
        density_g_cm3: f64,
        price_kg: f64,
        metal: ToolMetal,
        cavities: u8,
        conformal: bool,
        variant: MoldVariant,
    ) -> MoldRates {
        MoldRates {
            piece: tool::budget_piece(self.volume_cm3, density_g_cm3 * price_kg * 0.001, cavities),
            tool: tool::tool_price(
                tool::base_tool(self.size_mm, self.area_cm2),
                metal,
                cavities,
                conformal,
                variant,
            ),
            capacity: metal.capacity(cavities),
        }
    }
    pub fn cnc(
        self,
        method: Method,
        finish_edges: usize,
        material: &str,
    ) -> Result<machining::Estimate, String> {
        Ok(machining::estimate(
            method,
            self.size_mm,
            self.volume_cm3,
            self.area_cm2,
            finish_edges,
            cnc_factor(material)?,
        ))
    }

    /// Compare like-for-like geometric estimates before process-specific
    /// measurements. No launch, purchase or suitability decision is implied.
    pub fn estimate(
        self,
        process: ProcessKind,
        m: &MaterialEntry50,
        qty: u32,
    ) -> Result<f64, String> {
        let n = qty.max(1) as f64;
        let piece = match process {
            ProcessKind::Mold => {
                return Ok(self
                    .mold(
                        m.density_g_cm3,
                        m.cost_cny_per_kg,
                        ToolMetal::Alu7075,
                        1,
                        true,
                        MoldVariant::WithSliders,
                    )
                    .quote(n)
                    .0)
            }
            ProcessKind::Fdm | ProcessKind::Sla => {
                printing::preliminary_with_grade(
                    process == ProcessKind::Sla,
                    self.volume_cm3,
                    self.area_cm2,
                    m.density_g_cm3,
                    m.cost_cny_per_kg,
                )
                .0
            }
            ProcessKind::Cnc => {
                self.cnc(Method::FiveAxis, 0, &m.material_id)?
                    .single_piece_cny
            }
            ProcessKind::SlsMjf => {
                let powder = match m.material_id.as_str() {
                    "pa12_gf" => printing::GF,
                    "pa12" => printing::NYLON,
                    id => return Err(format!("Unknown SLS material {id}")),
                };
                printing::powder_quote(powder, self.volume_cm3.max(0.05), self.area_cm2)?.0
            }
            ProcessKind::StandardHardware => {
                return Err("Purchased members require a supplier rate".into())
            }
        };
        Ok(quote(false, piece, 0., 0, n).0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn member_prices_count_each_charge_once() {
        let part = Part {
            size_mm: [80., 50., 4.],
            volume_cm3: 16.,
            area_cm2: 90.4,
        };
        let rates = part.mold(
            1.12,
            22.,
            ToolMetal::Alu7075,
            2,
            true,
            MoldVariant::WithSliders,
        );
        let q = rates.capacity as f64;
        assert_eq!(rates.quote(q).1, rates.tool);
        assert_eq!(rates.quote(q + 1.).1, 2. * rates.tool);
        assert_eq!(
            rates.quote(q + 1.),
            machining::quote(true, rates.piece, rates.tool * 2., q + 1.)
        );
        assert_eq!(quote(false, 10., 0., 0, 200.), (9.4, 0.));
        assert!(part.cnc(Method::FiveAxis, 0, "tbd").is_err());
    }
}
