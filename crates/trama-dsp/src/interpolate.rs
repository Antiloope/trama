// SPDX-License-Identifier: GPL-3.0-or-later

//! Values between samples.

/// The value between `b` and `c`, `t` of the way (0.0 to 1.0), on the cubic
/// Hermite curve through `a`, `b`, `c` and `d`: smooth, and through every
/// sample it lands on.
pub fn hermite(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    let slope_b = 0.5 * (c - a);
    let slope_c = 0.5 * (d - b);
    let k = b - c;
    let w = slope_b + k;
    let x = w + slope_c + k;
    let y = w + x;
    (((x * t) - y) * t + slope_b) * t + b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_passes_through_its_points() {
        assert_eq!(hermite(0.0, 1.0, 2.0, 3.0, 0.0), 1.0);
        assert!((hermite(0.0, 1.0, 2.0, 3.0, 1.0) - 2.0).abs() < 1e-6);
        assert!((hermite(0.0, 1.0, 2.0, 3.0, 0.5) - 1.5).abs() < 1e-6);
    }
}
