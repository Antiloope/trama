// SPDX-License-Identifier: GPL-3.0-or-later

//! A state-variable filter: low-pass, high-pass or band-pass, with
//! resonance, whose cutoff can move every sample without clicking or
//! going unstable.
//!
//! It is the trapezoidal state-variable filter Andrew Simper described
//! (Cytomic, "Solving the continuous SVF equations using trapezoidal
//! integration"), which keeps its shape up to near half the sample rate.

use crate::math::{flush_denormal, tan_pi};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterMode {
    /// Lets through what is below the cutoff.
    Lowpass,
    /// Lets through what is above it.
    Highpass,
    /// Lets through what is around it.
    Bandpass,
}

/// The lowest cutoff, in Hz.
const LOWEST_CUTOFF: f32 = 10.0;

/// The highest cutoff, as a part of the sample rate: just below half of
/// it, where the filter's maths stops holding.
const HIGHEST_CUTOFF: f32 = 0.45;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Svf {
    seconds_per_sample: f32,
    /// What its two integrators hold between samples.
    state: [f32; 2],
}

impl Svf {
    pub fn new(sample_rate: u32) -> Svf {
        Svf {
            seconds_per_sample: 1.0 / sample_rate.max(1) as f32,
            state: [0.0; 2],
        }
    }

    /// Forgets what it was ringing with, as a filter that was never played.
    pub fn reset(&mut self) {
        self.state = [0.0; 2];
    }

    /// Filters one sample. `cutoff` is in Hz, kept from 10 Hz to just
    /// below half the sample rate; `resonance` goes from 0.0, no peak, to
    /// 1.0, a peak that nearly rings on its own. The band-pass peak is as
    /// loud as what goes in, whatever the resonance.
    pub fn process(&mut self, input: f32, mode: FilterMode, cutoff: f32, resonance: f32) -> f32 {
        let highest = HIGHEST_CUTOFF / self.seconds_per_sample;
        let cutoff = cutoff.clamp(LOWEST_CUTOFF, highest);
        let g = tan_pi(cutoff * self.seconds_per_sample);
        // From a damping of 2 (Q 0.5) down to 0.02 (Q 50).
        let k = 2.0 - 1.98 * resonance.clamp(0.0, 1.0);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let [ic1, ic2] = self.state;
        let v3 = input - ic2;
        let band = a1 * ic1 + a2 * v3;
        let low = ic2 + a2 * ic1 + a3 * v3;
        self.state = [
            flush_denormal(2.0 * band - ic1),
            flush_denormal(2.0 * low - ic2),
        ];
        match mode {
            FilterMode::Lowpass => low,
            FilterMode::Highpass => input - k * band - low,
            FilterMode::Bandpass => k * band,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::sin_turns;

    const RATE: u32 = 48_000;

    /// How loud a sine at `frequency` comes out, once the filter settles.
    fn response(mode: FilterMode, cutoff: f32, resonance: f32, frequency: f32) -> f32 {
        let mut filter = Svf::new(RATE);
        let mut peak = 0.0_f32;
        for i in 0..RATE {
            let input = sin_turns(i as f32 * frequency / RATE as f32);
            let output = filter.process(input, mode, cutoff, resonance);
            if i > RATE / 2 {
                peak = peak.max(output.abs());
            }
        }
        peak
    }

    #[test]
    fn a_lowpass_lets_the_lows_through_and_cuts_the_highs() {
        assert!((response(FilterMode::Lowpass, 1000.0, 0.0, 50.0) - 1.0).abs() < 0.01);
        // Two octaves above, a 12 dB per octave slope takes about 24 dB.
        assert!(response(FilterMode::Lowpass, 1000.0, 0.0, 4000.0) < 0.08);
    }

    #[test]
    fn a_highpass_does_the_opposite() {
        assert!(response(FilterMode::Highpass, 1000.0, 0.0, 50.0) < 0.01);
        assert!((response(FilterMode::Highpass, 1000.0, 0.0, 15_000.0) - 1.0).abs() < 0.02);
    }

    #[test]
    fn a_bandpass_peaks_at_its_cutoff_as_loud_as_its_input() {
        let peak = response(FilterMode::Bandpass, 1000.0, 0.8, 1000.0);
        assert!((peak - 1.0).abs() < 0.02, "{peak}");
        assert!(response(FilterMode::Bandpass, 1000.0, 0.8, 4000.0) < 0.2);
    }

    #[test]
    fn resonance_raises_a_peak_at_the_cutoff() {
        let flat = response(FilterMode::Lowpass, 1000.0, 0.0, 1000.0);
        let resonant = response(FilterMode::Lowpass, 1000.0, 0.9, 1000.0);
        assert!(resonant > 4.0 * flat, "{flat} then {resonant}");
    }

    #[test]
    fn a_cutoff_moving_every_sample_stays_stable() {
        let mut filter = Svf::new(RATE);
        for i in 0..RATE {
            let sweep = 20.0 + 20_000.0 * sin_turns(i as f32 / 997.0).abs();
            let input = if i % 100 < 50 { 1.0 } else { -1.0 };
            let output = filter.process(input, FilterMode::Lowpass, sweep, 1.0);
            assert!(
                output.is_finite() && output.abs() < 100.0,
                "{output} at {i}"
            );
        }
    }
}
