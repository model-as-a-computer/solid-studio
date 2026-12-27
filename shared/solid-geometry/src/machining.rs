//! Comparative CNC estimates. The stock allowance, shop rates and volume
//! tiers are modelling assumptions. Only the volume, area and features come
//! from the component. Rates exclude tax, freight and fixture design.
use super::dfm::Method;

#[derive(Clone, Copy, Debug)]
pub struct Estimate {
    pub stock_mm: [f32; 3],
    pub stock_cm3: f64,
    pub removed_percent: f64,
    pub minute_cycle: f64,
    pub single_piece_cny: f64,
}

pub fn quantity_factor(qty: f64) -> f64 {
    if qty >= 5000. {
        0.74
    } else if qty >= 1000. {
        0.84
    } else if qty >= 200. {
        0.94
    } else {
        1.
    }
}

/// Quote in CNY. Round per member before aggregating the unit, BOM or
/// optimization objective. Tooling is paid once per batch.
pub fn quote(mold: bool, piece: f64, tool: f64, qty: f64) -> (f64, f64) {
    let cents = |v: f64| ((v * 100.) + 1e-8).round() / 100.;
    let rate = if mold { 1. } else { quantity_factor(qty) };
    let paid = cents(tool);
    (cents(rate * piece + paid / qty.max(1.)), paid)
}

pub fn estimate(
    method: Method,
    size: [f32; 3],
    volume_cm3: f64,
    area_cm2: f64,
    extra_finish_edges: usize,
    material_factor: f64,
) -> Estimate {
    let stock_mm = size.map(|x| x + 6.);
    let stock_cm3 = stock_mm.iter().map(|&x| x as f64).product::<f64>() / 1000.;
    let removed = (stock_cm3 - volume_cm3).max(0.);
    let minute_base = (6. + removed * 0.11 + area_cm2 * 0.045) * material_factor;
    let setups = if method == Method::FiveAxis { 1. } else { 2. };
    let (minute_cycle, rate, setup) = match method {
        Method::FiveAxis => (minute_base * 0.88 + 2.5, 3.15, 16.),
        Method::ThreeAxisPreserve if extra_finish_edges > 0 => (
            minute_base + (3.5 + extra_finish_edges as f64 * 0.25) * material_factor,
            1.75,
            8.5,
        ),
        _ => (minute_base, 1.55, 7.5),
    };
    let cost = stock_cm3 * 0.14 * material_factor + minute_cycle * rate + setups * setup;
    Estimate {
        stock_mm,
        stock_cm3,
        removed_percent: 100. * removed / stock_cm3,
        minute_cycle,
        single_piece_cny: (cost * 100.).round() / 100.,
    }
}
