//! Planning rates in CNY before the shared quantity discount. The service
//! charges are estimates. The minutes, filament and cured volume are from
//! the same slice that produced the toolpath or layer masks.
use serde::{Deserialize, Serialize};

/// Cubic build volume of the current FDM profile, at full scale.
pub const FDM_EDGE_MM: f64 = 256.0;


/// The same simulator presets are used for slicing, price selection,
/// engineering comparisons and archive verification.
#[derive(Clone, Copy, Debug)]
pub struct Filament {
    pub name: &'static str,
    pub material_id: &'static str,
    pub density: &'static str,
    pub density_g_cm3: f64,
    pub hotend: &'static str,
    pub bed: &'static str,
    pub price_per_kg: f64,
}
macro_rules! preset {
    ($name:literal, $id:literal, $density:literal, $nozzle:literal, $bed:literal, $price:literal) => {
        Filament {
            name: $name,
            material_id: $id,
            density: stringify!($density),
            density_g_cm3: $density,
            hotend: stringify!($nozzle),
            bed: stringify!($bed),
            price_per_kg: $price,
        }
    };
}
pub const PLA_PLUS: Filament = preset!("PLA+", "pla_plus", 1.24, 220, 55, 88.);
pub const PETG_CF: Filament = preset!("PETG-CF", "petg_cf", 1.27, 245, 80, 165.);
pub const PA12_CF: Filament = preset!("PA12-CF", "pa12_cf", 1.08, 265, 90, 320.);
pub const PETG: Filament = preset!("PETG", "petg_filament", 1.27, 245, 80, 150.);
pub const FILAMENTS: [Filament; 4] = [PETG_CF, PLA_PLUS, PA12_CF, PETG];

pub fn filament(material: &str) -> Result<Filament, String> {
    FILAMENTS
        .into_iter()
        .find(|f| f.name == material)
        .ok_or_else(|| format!("Unknown filament {material}"))
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "method", rename_all = "snake_case", deny_unknown_fields)]
pub enum Usage {
    Fdm {
        minutes: f64,
        filament_g: f64,
        material_cny: f64,
    },
    Sla {
        resin_cm3: f64,
    },
}

impl Usage {
    pub fn valid(self) -> bool {
        let positive = |x: f64| x.is_finite() && x > 0.;
        match self {
            Self::Fdm {
                minutes,
                filament_g,
                material_cny,
            } => {
                positive(minutes)
                    && filament_g.is_finite()
                    && filament_g >= 0.
                    && material_cny.is_finite()
                    && material_cny >= 0.
            }
            Self::Sla { resin_cm3 } => positive(resin_cm3),
        }
    }
    pub fn mass_g(self) -> f64 {
        match self {
            Self::Fdm { filament_g, .. } => filament_g,
            Self::Sla { resin_cm3 } => resin_cm3 * 1.18,
        }
    }
    pub fn base_cny(self, surface_cm2: f64) -> f64 {
        let amount = match self {
            Self::Fdm {
                minutes,
                material_cny,
                ..
            } => (material_cny + minutes * 0.24).max(3.5),
            Self::Sla { resin_cm3 } => (10. + resin_cm3 * 0.78 + surface_cm2 * 0.06).max(12.),
        };
        ((amount * 100.) + 1e-8).round() / 100.
    }
    pub fn unit_cny(self, surface_cm2: f64, batch: u32) -> f64 {
        super::machining::quote(false, self.base_cny(surface_cm2), 0., batch as f64).0
    }
}

pub const GF: &str = "PA12-GF";
pub const NYLON: &str = "PA12";

/// Per-part comparison in CNY and grams, before the quantity discount.
pub fn powder_quote(grade: &str, volume_cm3: f64, area_cm2: f64) -> Result<(f64, f64), String> {
    let (rate, density, base, min) = match grade {
        GF => (0.44, 1.08, 14., 16.),
        NYLON => (0.36, 1.01, 12., 14.),
        _ => return Err(format!("Unsupported powder grade {grade}")),
    };
    Ok((
        ((base + volume_cm3 * rate + area_cm2 * 0.05).max(min) * 10.).round() / 10.,
        ((volume_cm3 * density).max(2.5) * 10.).round() / 10.,
    ))
}

/// Initial volume/area rates until a member has a validated slice.
pub fn preliminary(resin: bool, vol: f64, area: f64) -> (f64, f64, Option<f64>) {
    preliminary_with_grade(
        resin,
        vol,
        area,
        PETG_CF.density_g_cm3,
        PETG_CF.price_per_kg,
    )
}

/// Estimated deposition is 42% of the solid volume. A validated slice
/// replaces that assumption with the actual material and machine time.
pub fn preliminary_with_grade(
    resin: bool,
    vol: f64,
    area: f64,
    density: f64,
    price_per_kg: f64,
) -> (f64, f64, Option<f64>) {
    let round = |v: f64| (v * 10.).round() / 10.;
    let vol = vol.max(0.05);
    let usage = if resin {
        Usage::Sla { resin_cm3: vol }
    } else {
        let filament_g = (vol * 0.42 * density).max(2.);
        Usage::Fdm {
            filament_g,
            material_cny: filament_g * price_per_kg / 1000.,
            minutes: (vol * 1.28 + area * 0.14).max(8.),
        }
    };
    let minutes = if let Usage::Fdm { minutes, .. } = usage {
        Some(minutes.round())
    } else {
        None
    };
    (
        round(usage.base_cny(area)),
        round(usage.mass_g().max(if resin { 2.5 } else { 2. })),
        minutes,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sliced_prices_use_machine_time_resin_and_batch_once() {
        let job = Usage::Fdm {
            minutes: 75.,
            filament_g: 12.,
            material_cny: 1.98,
        };
        assert_eq!(job.base_cny(0.), 19.98);
        assert_eq!(job.unit_cny(0., 200), 18.78);
        let vat = Usage::Sla { resin_cm3: 18. };
        assert_eq!(vat.base_cny(80.), 28.84);
        assert_eq!(vat.unit_cny(80., 200), 27.11);
        assert!(!Usage::Sla { resin_cm3: -1. }.valid());
    }
}

/// At 90 degrees the longer horizontal axis points upward. This is a rigid
/// quarter turn, so normals, volume and units are preserved. Resolve ties
/// in model coordinates before moving the rotated object onto the plate.
pub fn vertical_axis(span: [f64; 3], deg: u16) -> Result<usize, String> {
    match deg {
        0 => Ok(2),
        90 => Ok(usize::from(span[1] > span[0])),
        _ => Err("Supported FDM orientations are 0 and 90 degrees".into()),
    }
}
