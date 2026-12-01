// SPDX-License-Identifier: GPL-3.0-or-later

//! A low-frequency oscillator: a slow sine that moves something else, such
//! as a note's pitch for vibrato or a filter's cutoff.

use crate::math::sin_turns;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lfo {
    /// Where it is in its cycle, from 0.0 to 1.0.
    phase: f32,
    seconds_per_sample: f32,
}

impl Lfo {
    pub fn new(sample_rate: u32) -> Lfo {
        Lfo {
            phase: 0.0,
            seconds_per_sample: 1.0 / sample_rate.max(1) as f32,
        }
    }

    /// The next sample, from -1.0 to 1.0, of a sine at `rate` Hz.
    pub fn next(&mut self, rate: f32) -> f32 {
        let value = sin_turns(self.phase);
        let step = (rate * self.seconds_per_sample).clamp(0.0, 0.5);
        self.phase += step;
        self.phase -= self.phase.floor();
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_round_at_its_rate() {
        let mut lfo = Lfo::new(1000);
        let samples: Vec<f32> = (0..1000).map(|_| lfo.next(4.0)).collect();
        // Four cycles in a second: a peak every 250 samples, the first a
        // quarter of a cycle in.
        assert!((samples[62] - 1.0).abs() < 1e-3);
        assert!((samples[62 + 250] - 1.0).abs() < 1e-3);
        assert!((samples[187] + 1.0).abs() < 1e-3);
    }
}
