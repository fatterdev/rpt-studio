//! Unit conversion (EXECUTIVE-PLAN §3.1 / WP3): **one module** for every
//! importer-side geometry conversion. Integer arithmetic up to the micrometre,
//! then millimetres at exactly 3 decimals. No `f64` asserts: a length is an
//! integer count of micrometres all the way through, so the same source value
//! converts to the same bytes in every importer.

use crate::{CustomSize, Mm, MmSigned, PageSize, PresetSize};

/// Micrometres per millimetre — the conversion quantum (mm at 3 decimals).
pub const UM_PER_MM: i64 = 1_000;

/// Exact rational factors in micrometres per source unit: `num/den`.
/// twip `·25.4/1440`, inch `·25.4`, hundredth of an inch `·25.4/100`,
/// px @96 dpi `·25.4/96`, px @72 dpi `·25.4/72`, cm `·10`, mm `·1`.
pub const TWIP: (i64, i64) = (25_400, 1_440);
pub const INCH: (i64, i64) = (25_400, 1);
pub const HUNDREDTH_INCH: (i64, i64) = (254, 1);
pub const PX96: (i64, i64) = (25_400, 96);
pub const PX72: (i64, i64) = (25_400, 72);
pub const CM: (i64, i64) = (10_000, 1);
pub const MM: (i64, i64) = (1_000, 1);

/// Scales a source length to integer micrometres. The value is quantized to
/// whole millionths of a unit first, then scaled by the exact rational factor
/// in `i128` integer arithmetic (round half away from zero). The result is the
/// millimetre value × 1000 — exact to 3 decimals by construction.
pub fn to_um(value: f64, num: i64, den: i64) -> i64 {
    let micro = (value * 1_000_000.0).round() as i128;
    scale_um(micro, num, den)
}

fn scale_um(micro: i128, num: i64, den: i64) -> i64 {
    let den_total = den as i128 * 1_000_000;
    let half = den_total / 2;
    let product = micro * num as i128;
    let scaled = if product >= 0 {
        (product + half) / den_total
    } else {
        (product - half) / den_total
    };
    scaled as i64
}

/// Micrometres → millimetres (exact: µm is mm × 1000).
pub fn um_to_mm(um: i64) -> f64 {
    um as f64 / UM_PER_MM as f64
}

/// Quantizes an already-millimetre value to the 3-decimal quantum.
pub fn mm_to_um(value: f64) -> i64 {
    to_um(value, MM.0, MM.1)
}

pub fn twip_to_um(value: f64) -> i64 {
    to_um(value, TWIP.0, TWIP.1)
}

pub fn inch_to_um(value: f64) -> i64 {
    to_um(value, INCH.0, INCH.1)
}

pub fn hundredth_inch_to_um(value: f64) -> i64 {
    to_um(value, HUNDREDTH_INCH.0, HUNDREDTH_INCH.1)
}

pub fn px96_to_um(value: f64) -> i64 {
    to_um(value, PX96.0, PX96.1)
}

pub fn px72_to_um(value: f64) -> i64 {
    to_um(value, PX72.0, PX72.1)
}

pub fn cm_to_um(value: f64) -> i64 {
    to_um(value, CM.0, CM.1)
}

/// A non-negative `Mm` at 3-decimal precision from micrometres.
pub fn mm_from_um(um: i64) -> Option<Mm> {
    Mm::from_f64(um_to_mm(um))
}

/// A signed `MmSigned` at 3-decimal precision from micrometres.
pub fn mm_signed_from_um(um: i64) -> Option<MmSigned> {
    MmSigned::from_f64(um_to_mm(um))
}

/// Section height when the source carries no band height: `max(y + height)` of
/// the children, computed in integer micrometres (EXECUTIVE-PLAN §3.1 — a
/// determined value, not a loss). Empty input yields 0.
pub fn max_y_plus_height_mm(items: impl IntoIterator<Item = (f64, f64)>) -> f64 {
    items
        .into_iter()
        .map(|(y, h)| mm_to_um(y) + mm_to_um(h))
        .max()
        .unwrap_or(0)
        .pipe(um_to_mm)
}

trait Pipe: Sized {
    fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}
impl<T> Pipe for T {}

/// Page size in millimetres: the preset name is written **only** when the
/// source size matches the preset in the given orientation within 0.5 mm on
/// both dimensions; otherwise the exact size in mm (3 decimals) is kept. No
/// snap, no landscape swap (EXECUTIVE-PLAN §3.1).
pub fn page_size_mm(width_mm: f64, height_mm: f64) -> PageSize {
    const TOL_UM: i64 = 500; // 0.5 mm
    const PRESETS: [(PresetSize, f64, f64); 4] = [
        (PresetSize::A4, 210.0, 297.0),
        (PresetSize::A5, 148.0, 210.0),
        (PresetSize::Letter, 215.9, 279.4),
        (PresetSize::Legal, 215.9, 355.6),
    ];
    let w = mm_to_um(width_mm);
    let h = mm_to_um(height_mm);
    for (preset, pw, ph) in PRESETS {
        if (w - mm_to_um(pw)).abs() <= TOL_UM && (h - mm_to_um(ph)).abs() <= TOL_UM {
            return PageSize::Preset(preset);
        }
    }
    PageSize::Custom(CustomSize {
        width: Mm::from_f64(um_to_mm(w)).expect("mm_to_um keeps mm non-negative"),
        height: Mm::from_f64(um_to_mm(h)).expect("mm_to_um keeps mm non-negative"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twip_golden_values_at_three_decimals() {
        // 1440 twips = 1 inch = 25.4 mm exactly.
        assert_eq!(twip_to_um(1440.0), 25_400);
        // 1441 twips = 25.4176 mm → 25.418 at 3 decimals.
        assert_eq!(twip_to_um(1441.0), 25_418);
        // 100 twips = 1.7638... mm → 1.764.
        assert_eq!(twip_to_um(100.0), 1_764);
        // Fractional source: 12.75 twips = 0.224895... mm → 225 µm.
        assert_eq!(twip_to_um(12.75), 225);
    }

    #[test]
    fn unit_factors_are_exact() {
        assert_eq!(inch_to_um(1.0), 25_400);
        assert_eq!(hundredth_inch_to_um(100.0), 25_400);
        assert_eq!(px96_to_um(96.0), 25_400);
        assert_eq!(px72_to_um(72.0), 25_400);
        assert_eq!(cm_to_um(1.0), 10_000);
        assert_eq!(mm_to_um(1.0), 1_000);
    }

    #[test]
    fn conversion_is_deterministic_and_signed() {
        // Same input, same integer — the contract every importer relies on.
        assert_eq!(twip_to_um(100.0), twip_to_um(100.0));
        assert_eq!(to_um(-25.4, MM.0, MM.1), -25_400);
        assert_eq!(to_um(-1440.0, TWIP.0, TWIP.1), -25_400);
    }

    #[test]
    fn um_to_mm_is_three_decimals() {
        assert_eq!(um_to_mm(25_400), 25.4);
        assert_eq!(um_to_mm(25_403), 25.403);
        assert_eq!(um_to_mm(-1_764), -1.764);
    }

    #[test]
    fn mm_from_um_builds_typed_lengths() {
        let mm = mm_from_um(25_400).unwrap();
        assert_eq!(mm.as_f64(), 25.4);
        let signed = mm_signed_from_um(-1_764).unwrap();
        assert_eq!(signed.as_f64(), -1.764);
        assert!(mm_from_um(-1).is_none());
    }

    #[test]
    fn preset_only_within_half_millimetre() {
        // Exact A4 in the given orientation → preset.
        assert_eq!(page_size_mm(210.0, 297.0), PageSize::Preset(PresetSize::A4));
        // Within 0.5 mm → still the preset.
        assert_eq!(page_size_mm(210.4, 297.4), PageSize::Preset(PresetSize::A4));
        assert_eq!(page_size_mm(209.5, 297.5), PageSize::Preset(PresetSize::A4));
        // Beyond tolerance → exact custom mm, never snapped.
        let PageSize::Custom(size) = page_size_mm(210.6, 297.0) else {
            panic!("210.6 mm must not snap to A4")
        };
        assert_eq!(size.width.as_f64(), 210.6);
        assert_eq!(size.height.as_f64(), 297.0);
        // Landscape orientation is not a preset match (given-orientation rule).
        let PageSize::Custom(size) = page_size_mm(297.0, 210.0) else {
            panic!("landscape A4 must stay custom")
        };
        assert_eq!(size.width.as_f64(), 297.0);
        assert_eq!(size.height.as_f64(), 210.0);
        // Letter (215.9 × 279.4) and Legal presets still match.
        assert_eq!(
            page_size_mm(215.9, 279.4),
            PageSize::Preset(PresetSize::Letter)
        );
        assert_eq!(
            page_size_mm(215.9, 355.6),
            PageSize::Preset(PresetSize::Legal)
        );
    }

    #[test]
    fn custom_page_size_is_three_decimals() {
        let PageSize::Custom(size) = page_size_mm(100.12345, 50.0) else {
            panic!("expected custom")
        };
        assert_eq!(size.width.as_f64(), 100.123);
        assert_eq!(size.height.as_f64(), 50.0);
    }

    #[test]
    fn section_height_is_max_y_plus_height() {
        let items = [(0.0, 10.0), (12.5, 20.25), (-5.0, 40.0), (100.0, 0.0)];
        // max(10, 32.75, 35, 100) = 100 → 100 mm.
        assert_eq!(max_y_plus_height_mm(items), 100.0);
        assert_eq!(max_y_plus_height_mm(Vec::new()), 0.0);
        // 3-decimal quantum on the sum.
        assert_eq!(max_y_plus_height_mm([(0.0, 0.333_333_3)]), 0.333);
    }
}
