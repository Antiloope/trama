// SPDX-License-Identifier: GPL-3.0-or-later

//! Sines, powers of two and what is built on them, computed with
//! arithmetic alone.
//!
//! The system's own `sin` and `exp2` may round their last bit differently
//! from one computer to another, and an oscillator adds up such a bit
//! every sample. These polynomials give the same result everywhere, to
//! within a few parts in ten million of the true value.

use std::f32::consts::{LOG2_10, TAU};

/// 2 to the power `x`. Below 2⁻¹²⁶ it stays at 2⁻¹²⁶, above 2¹²⁷ at 2¹²⁷.
pub fn exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 127.0);
    let whole = (x + 0.5).floor();
    // From -0.5 to 0.5, where the series below is closest.
    let fraction = x - whole;
    let power = 1.0
        + fraction
            * (0.693_147_2
                + fraction
                    * (0.240_226_5
                        + fraction
                            * (0.055_504_11
                                + fraction
                                    * (0.009_618_129
                                        + fraction
                                            * (0.001_333_355_8 + fraction * 0.000_154_035_3)))));
    let scale = f32::from_bits(((whole as i32 + 127) as u32) << 23);
    power * scale
}

/// The sine of `turns` whole turns: `sin(2π · turns)`.
pub fn sin_turns(turns: f32) -> f32 {
    let mut t = turns - turns.floor();
    if t >= 0.5 {
        t -= 1.0;
    }
    // Folded onto the quarter turn either side of 0, where the series
    // below is closest; the sine is symmetric about each quarter.
    if t > 0.25 {
        t = 0.5 - t;
    } else if t < -0.25 {
        t = -0.5 - t;
    }
    let x = t * TAU;
    let x2 = x * x;
    x * (1.0
        + x2 * (-0.166_666_67
            + x2 * (0.008_333_334
                + x2 * (-0.000_198_412_7 + x2 * (2.755_732e-6 + x2 * -2.505_210_8e-8)))))
}

/// `tan(π · x)`, for `x` from 0 to just under 0.5.
pub fn tan_pi(x: f32) -> f32 {
    sin_turns(x * 0.5) / sin_turns(x * 0.5 + 0.25)
}

/// The frequency, in Hz, of MIDI note `note`, which may fall between
/// notes: 69 is A at 440 Hz, and each note is a semitone.
pub fn note_frequency(note: f32) -> f32 {
    440.0 * exp2((note - 69.0) / 12.0)
}

/// `db` decibels as a factor: 0 dB is 1.0, -6 dB about 0.5.
pub fn decibels_to_gain(db: f32) -> f32 {
    exp2(db * (LOG2_10 / 20.0))
}

/// `value`, or 0.0 if it is so small that computing with it would slow
/// the processor down (a subnormal number) and nobody could hear it.
pub fn flush_denormal(value: f32) -> f32 {
    if value.abs() < 1e-20 { 0.0 } else { value }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn powers_of_two_are_close_to_the_true_ones() {
        let mut x = -30.0_f32;
        while x < 30.0 {
            let truth = 2_f64.powf(f64::from(x));
            let error = (f64::from(exp2(x)) - truth).abs() / truth;
            assert!(error < 3e-7, "2^{x}: off by {error}");
            x += 0.0137;
        }
        assert_eq!(exp2(0.0), 1.0);
        assert_eq!(exp2(1.0), 2.0);
        assert_eq!(exp2(-3.0), 0.125);
        assert_eq!(exp2(-1000.0), exp2(-126.0));
    }

    #[test]
    fn sines_are_close_to_the_true_ones() {
        let mut turns = -2.0_f32;
        while turns < 2.0 {
            let truth = (f64::from(turns) * std::f64::consts::TAU).sin();
            let error = (f64::from(sin_turns(turns)) - truth).abs();
            assert!(error < 1e-6, "sin of {turns} turns: off by {error}");
            turns += 0.000_731;
        }
        assert_eq!(sin_turns(0.0), 0.0);
        assert!((sin_turns(0.25) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn tangents_are_close_to_the_true_ones() {
        for x in [0.0001, 0.01, 0.1, 0.25, 0.4, 0.45] {
            let truth = (std::f64::consts::PI * f64::from(x)).tan();
            let error = (f64::from(tan_pi(x)) - truth).abs() / truth;
            assert!(error < 1e-5, "tan(π {x}): off by {error}");
        }
    }

    #[test]
    fn notes_are_tuned_to_a_440() {
        assert_eq!(note_frequency(69.0), 440.0);
        assert_eq!(note_frequency(81.0), 880.0);
        assert!((note_frequency(60.0) - 261.625_58).abs() < 1e-3);
        assert!((note_frequency(69.5) - 452.893).abs() < 1e-2);
    }

    #[test]
    fn decibels_become_factors() {
        assert_eq!(decibels_to_gain(0.0), 1.0);
        assert!((decibels_to_gain(-6.0) - 0.501_187).abs() < 1e-6);
        assert!((decibels_to_gain(20.0) - 10.0).abs() < 1e-5);
    }

    #[test]
    fn tiny_values_become_zero() {
        assert_eq!(flush_denormal(1e-30), 0.0);
        assert_eq!(flush_denormal(-1e-30), 0.0);
        assert_eq!(flush_denormal(1e-6), 1e-6);
    }
}
