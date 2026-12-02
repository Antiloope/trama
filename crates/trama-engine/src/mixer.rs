// SPDX-License-Identifier: GPL-3.0-or-later

//! The mixer's engine half: every channel, through the factors that take
//! it to each side of the main output, summed, then the main factor.
//!
//! Each factor glides like a gain's, so a level, a pan or a mute never
//! clicks. The core works the factors out from levels in decibels, pans
//! and mutes; here they are only numbers to multiply by.

use trama_dsp::Ramp;
use trama_protocol::{MAX_GAIN, MAX_MIXER_CHANNELS, MixerSettings};

use crate::graph::MAX_FRAMES;

pub(crate) struct Mixer {
    channels: usize,
    stereo: [bool; MAX_MIXER_CHANNELS],
    /// Channel by channel, the factor to the left and to the right.
    to_main: [[Ramp; 2]; MAX_MIXER_CHANNELS],
    main: Ramp,
}

impl Mixer {
    /// A mixer resting at the factors of `settings`, which
    /// [`MixerSettings::is_valid`] accepts.
    pub(crate) fn new(settings: MixerSettings) -> Mixer {
        let mut to_main = [[Ramp::at(0.0); 2]; MAX_MIXER_CHANNELS];
        for (ramps, factors) in to_main.iter_mut().zip(settings.to_main) {
            for (ramp, factor) in ramps.iter_mut().zip(factors) {
                *ramp = Ramp::at(factor.clamp(0.0, MAX_GAIN));
            }
        }
        Mixer {
            channels: usize::from(settings.channels).min(MAX_MIXER_CHANNELS),
            stereo: settings.stereo,
            to_main,
            main: Ramp::at(settings.main.clamp(0.0, MAX_GAIN)),
        }
    }

    /// Glides channel `channel` to `left` and `right` over `ramp` frames.
    /// Ignored for a channel it does not have or a factor that is not a
    /// number.
    pub(crate) fn set_channel(&mut self, channel: u8, left: f32, right: f32, ramp: u32) {
        let channel = usize::from(channel);
        if channel >= self.channels || !left.is_finite() || !right.is_finite() {
            return;
        }
        let [to_left, to_right] = &mut self.to_main[channel];
        to_left.glide_to(left.clamp(0.0, MAX_GAIN), ramp);
        to_right.glide_to(right.clamp(0.0, MAX_GAIN), ramp);
    }

    /// Glides the main output to `gain` over `ramp` frames. Ignored if
    /// `gain` is not a number.
    pub(crate) fn set_main(&mut self, gain: f32, ramp: u32) {
        if gain.is_finite() {
            self.main.glide_to(gain.clamp(0.0, MAX_GAIN), ramp);
        }
    }

    /// Before this mixer replaces `old`: every factor starts where it was
    /// in `old` and glides to its own over `ramp` frames.
    pub(crate) fn continue_from(&mut self, old: &Mixer, ramp: u32) {
        let pairs = self.to_main.iter_mut().zip(&old.to_main);
        for (ramps, previous) in pairs.take(self.channels.min(old.channels)) {
            for (ramp_now, before) in ramps.iter_mut().zip(previous) {
                let target = ramp_now.target();
                *ramp_now = Ramp::at(before.value());
                ramp_now.glide_to(target, ramp);
            }
        }
        let target = self.main.target();
        self.main = Ramp::at(old.main.value());
        self.main.glide_to(target, ramp);
    }

    /// Mixes `len` frames of `inputs`, one buffer of [`MAX_FRAMES`] per
    /// input jack, into `left` and `right`.
    pub(crate) fn run(&mut self, inputs: &[f32], left: &mut [f32], right: &mut [f32], len: usize) {
        left[..len].fill(0.0);
        right[..len].fill(0.0);
        let mut jack = 0;
        for channel in 0..self.channels {
            let [to_left, to_right] = &mut self.to_main[channel];
            let first = &inputs[jack * MAX_FRAMES..][..len];
            if self.stereo[channel] {
                let second = &inputs[(jack + 1) * MAX_FRAMES..][..len];
                for frame in 0..len {
                    left[frame] += first[frame] * to_left.advance();
                    right[frame] += second[frame] * to_right.advance();
                }
                jack += 2;
            } else {
                for frame in 0..len {
                    left[frame] += first[frame] * to_left.advance();
                    right[frame] += first[frame] * to_right.advance();
                }
                jack += 1;
            }
        }
        for frame in 0..len {
            let main = self.main.advance();
            left[frame] *= main;
            right[frame] *= main;
        }
    }
}
