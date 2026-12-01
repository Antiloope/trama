// SPDX-License-Identifier: GPL-3.0-or-later

//! An oscillator: a sine, a triangle, a saw or a pulse wave, from -1.0 to
//! 1.0, at any frequency.
//!
//! A saw or a pulse jumps, and a triangle turns a sharp corner, which hold
//! more harmonics than a sample rate can carry: the ones above half the
//! sample rate fold back as tones that are out of tune with the note
//! (aliasing). Around each jump and each corner the oscillator smooths
//! the two nearest samples with a short polynomial (PolyBLEP, and PolyBLAMP
//! for corners), which takes most of that away for a few operations a
//! sample.

use crate::math::sin_turns;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waveform {
    Sine,
    Triangle,
    Saw,
    /// High for part of each cycle and low for the rest; half and half is
    /// a square wave.
    Pulse,
}

/// The narrowest and widest a pulse gets.
const PULSE_WIDTHS: (f32, f32) = (0.01, 0.99);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oscillator {
    /// Where it is in its cycle, from 0.0 to 1.0.
    phase: f32,
    seconds_per_sample: f32,
}

impl Oscillator {
    pub fn new(sample_rate: u32) -> Oscillator {
        Oscillator {
            phase: 0.0,
            seconds_per_sample: 1.0 / sample_rate.max(1) as f32,
        }
    }

    /// Starts the next cycle from its beginning, where a sine and a
    /// triangle are at 0.0 and rising.
    pub fn reset(&mut self) {
        self.phase = 0.0;
    }

    /// The next sample of `waveform` at `frequency` Hz, which stops at half
    /// the sample rate. `pulse_width` is the part of each cycle a pulse is
    /// high, from 0.01 to 0.99; the other waveforms ignore it. A pulse is
    /// centered on 0.0 whatever its width, so a narrow one is quieter.
    pub fn next(&mut self, waveform: Waveform, frequency: f32, pulse_width: f32) -> f32 {
        let step = (frequency * self.seconds_per_sample).clamp(0.0, 0.5);
        let t = self.phase;
        let value = match waveform {
            Waveform::Sine => sin_turns(t),
            Waveform::Saw => 2.0 * t - 1.0 - blep(t, step),
            Waveform::Pulse => {
                let width = pulse_width.clamp(PULSE_WIDTHS.0, PULSE_WIDTHS.1);
                let high = if t < width { 1.0 } else { -1.0 };
                let offset = 2.0 * width - 1.0;
                (high + blep(t, step) - blep(wrap(t - width), step) - offset) / (1.0 + offset.abs())
            }
            Waveform::Triangle => {
                // Its lowest corner is a quarter turn after the start, so
                // that it starts at 0.0 rising, like a sine.
                let u = wrap(t + 0.25);
                let naive = 1.0 - 4.0 * (u - 0.5).abs();
                naive + 4.0 * step * (blamp(u, step) - blamp(wrap(u + 0.5), step))
            }
        };
        self.phase = wrap(t + step);
        value
    }
}

/// `t` brought back into 0.0 to 1.0.
fn wrap(t: f32) -> f32 {
    t - t.floor()
}

/// What smooths a jump of 2 at `t` = 0.0 of a wave advancing `step` a
/// sample, at its phase `t`.
fn blep(t: f32, step: f32) -> f32 {
    if step <= 0.0 {
        return 0.0;
    }
    if t < step {
        let x = t / step;
        x + x - x * x - 1.0
    } else if t > 1.0 - step {
        let x = (t - 1.0) / step;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// What smooths a corner at `t` = 0.0 where the slope changes by 2 a
/// sample, for a wave advancing `step` a sample, at its phase `t`.
fn blamp(t: f32, step: f32) -> f32 {
    if step <= 0.0 {
        return 0.0;
    }
    if t < step {
        let x = t / step - 1.0;
        -x * x * x / 3.0
    } else if t > 1.0 - step {
        let x = (t - 1.0) / step + 1.0;
        x * x * x / 3.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn cycle(waveform: Waveform, frequency: f32, samples: usize) -> Vec<f32> {
        let mut oscillator = Oscillator::new(RATE);
        (0..samples)
            .map(|_| oscillator.next(waveform, frequency, 0.5))
            .collect()
    }

    /// How much of `signal`'s power is not at multiples of `frequency`,
    /// in decibels: what aliasing added. `signal` must hold a whole number
    /// of cycles.
    fn aliasing_db(signal: &[f32], frequency: f32) -> f64 {
        let n = signal.len() as f64;
        let total: f64 = signal.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / n;
        let mut harmonic = 0.0;
        let mut k = 1.0;
        while f64::from(frequency) * k < f64::from(RATE) / 2.0 {
            let w = std::f64::consts::TAU * f64::from(frequency) * k / f64::from(RATE);
            let (mut re, mut im) = (0.0, 0.0);
            for (i, &s) in signal.iter().enumerate() {
                re += f64::from(s) * (w * i as f64).cos();
                im -= f64::from(s) * (w * i as f64).sin();
            }
            harmonic += 2.0 * (re * re + im * im) / (n * n);
            k += 1.0;
        }
        10.0 * ((total - harmonic).max(1e-30) / total).log10()
    }

    #[test]
    fn waves_stay_between_minus_one_and_one_and_start_at_their_place() {
        for waveform in [
            Waveform::Sine,
            Waveform::Triangle,
            Waveform::Saw,
            Waveform::Pulse,
        ] {
            let samples = cycle(waveform, 441.0, 4800);
            let peak = samples.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
            assert!(peak <= 1.05, "{waveform:?} reaches {peak}");
        }
        assert_eq!(cycle(Waveform::Sine, 1000.0, 1), [0.0]);
        assert_eq!(cycle(Waveform::Triangle, 1000.0, 1), [0.0]);
    }

    #[test]
    fn a_square_pulse_and_a_saw_have_no_offset() {
        for waveform in [Waveform::Saw, Waveform::Pulse, Waveform::Triangle] {
            // 480 cycles of 100 samples.
            let samples = cycle(waveform, 480.0, 48_000);
            let mean = samples.iter().sum::<f32>() / samples.len() as f32;
            assert!(mean.abs() < 1e-3, "{waveform:?} is off by {mean}");
        }
        let mut oscillator = Oscillator::new(RATE);
        let narrow: Vec<f32> = (0..48_000)
            .map(|_| oscillator.next(Waveform::Pulse, 480.0, 0.1))
            .collect();
        let mean = narrow.iter().sum::<f32>() / narrow.len() as f32;
        assert!(mean.abs() < 1e-3, "a narrow pulse is off by {mean}");
    }

    #[test]
    fn smoothing_keeps_aliasing_far_below_the_note() {
        // 1234 cycles in a second, so harmonics and what folds back both
        // land on whole hertz, apart.
        for (waveform, limit) in [
            (Waveform::Saw, -30.0),
            (Waveform::Pulse, -30.0),
            (Waveform::Triangle, -55.0),
        ] {
            let samples = cycle(waveform, 1234.0, 48_000);
            let smooth = aliasing_db(&samples, 1234.0);
            assert!(smooth < limit, "{waveform:?} aliases at {smooth:.1} dB");
        }
    }

    #[test]
    fn smoothing_aliases_less_than_the_bare_wave() {
        let frequency = 1234.0;
        let step = frequency / RATE as f32;
        let naive_saw: Vec<f32> = (0..48_000)
            .map(|i| 2.0 * wrap(i as f32 * step) - 1.0)
            .collect();
        let naive_triangle: Vec<f32> = (0..48_000)
            .map(|i| 1.0 - 4.0 * (wrap(i as f32 * step + 0.25) - 0.5).abs())
            .collect();
        for (waveform, naive) in [
            (Waveform::Saw, naive_saw),
            (Waveform::Triangle, naive_triangle),
        ] {
            let smooth = aliasing_db(&cycle(waveform, frequency, 48_000), frequency);
            let bare = aliasing_db(&naive, frequency);
            assert!(
                smooth < bare - 10.0,
                "{waveform:?}: {smooth:.1} dB smoothed, {bare:.1} dB bare"
            );
        }
    }
}
