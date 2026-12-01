// SPDX-License-Identifier: GPL-3.0-or-later

//! An ADSR envelope: how a note rises when it starts (attack), falls to
//! the level it holds (decay, sustain), and fades when it is let go
//! (release), from 0.0 to 1.0.
//!
//! Each stage curves like a capacitor charging, as in analogue synths: the
//! attack aims a little above 1.0 so it arrives in its time, and the decay
//! and release slow down as they near their level. A stage starts from
//! wherever the envelope is, so a note played again before it has faded
//! does not click.

use crate::math::exp2;

/// The shortest a stage lasts, in seconds.
const SHORTEST: f32 = 0.000_5;

/// The attack aims this far above 1.0 ...
const ATTACK_OVERSHOOT: f32 = 0.3;
/// ... so reaching 1.0 from 0.0 takes log2((1 + 0.3) / 0.3) halvings of
/// the distance left.
const ATTACK_HALVINGS: f32 = 2.115_477_3;

/// The decay and release aim this far past their level (-80 dB) ...
const FALL_OVERSHOOT: f32 = 0.000_1;
/// ... so falling the whole way takes log2((1 + 0.0001) / 0.0001)
/// halvings of the distance left.
const FALL_HALVINGS: f32 = 13.287_857;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// How long each stage takes, in seconds, and the level it holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdsrSettings {
    pub attack: f32,
    pub decay: f32,
    /// From 0.0 to 1.0.
    pub sustain: f32,
    pub release: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adsr {
    stage: Stage,
    level: f32,
    sample_rate: f32,
    shape: AdsrSettings,
    /// What each stage multiplies the level by every sample, and adds.
    attack: (f32, f32),
    decay: (f32, f32),
    release: (f32, f32),
}

impl Adsr {
    pub fn new(sample_rate: u32, shape: AdsrSettings) -> Adsr {
        let mut envelope = Adsr {
            stage: Stage::Idle,
            level: 0.0,
            sample_rate: sample_rate.max(1) as f32,
            shape,
            attack: (0.0, 0.0),
            decay: (0.0, 0.0),
            release: (0.0, 0.0),
        };
        envelope.compute(shape);
        envelope
    }

    /// Changes its times and its sustain level. A stage under way goes on
    /// at its new pace.
    pub fn set(&mut self, shape: AdsrSettings) {
        if shape != self.shape {
            self.compute(shape);
        }
    }

    fn compute(&mut self, shape: AdsrSettings) {
        self.shape = shape;
        let sustain = shape.sustain.clamp(0.0, 1.0);
        let pace = |seconds: f32, halvings: f32| {
            let samples = seconds.max(SHORTEST) * self.sample_rate;
            exp2(-halvings / samples)
        };
        let attack = pace(shape.attack, ATTACK_HALVINGS);
        let decay = pace(shape.decay, FALL_HALVINGS);
        let release = pace(shape.release, FALL_HALVINGS);
        self.attack = (attack, (1.0 + ATTACK_OVERSHOOT) * (1.0 - attack));
        self.decay = (decay, (sustain - FALL_OVERSHOOT) * (1.0 - decay));
        self.release = (release, -FALL_OVERSHOOT * (1.0 - release));
    }

    /// A note starts: the attack, from where the envelope is.
    pub fn start(&mut self) {
        self.stage = Stage::Attack;
    }

    /// The note is let go: the release, from where the envelope is.
    pub fn release(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }

    /// Whether it has faded out, or never started.
    pub fn is_idle(&self) -> bool {
        self.stage == Stage::Idle
    }

    /// Whether it is fading out after its note was let go.
    pub fn is_released(&self) -> bool {
        self.stage == Stage::Release
    }

    pub fn level(&self) -> f32 {
        self.level
    }

    /// Moves one sample on, and returns the level then.
    pub fn advance(&mut self) -> f32 {
        let sustain = self.shape.sustain.clamp(0.0, 1.0);
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                let (times, plus) = self.attack;
                self.level = plus + self.level * times;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                let (times, plus) = self.decay;
                self.level = plus + self.level * times;
                if self.level <= sustain {
                    self.level = sustain;
                    self.stage = Stage::Sustain;
                }
            }
            Stage::Sustain => self.level = sustain,
            Stage::Release => {
                let (times, plus) = self.release;
                self.level = plus + self.level * times;
                if self.level <= 0.0 {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 1000;

    fn shape(attack: f32, decay: f32, sustain: f32, release: f32) -> AdsrSettings {
        AdsrSettings {
            attack,
            decay,
            sustain,
            release,
        }
    }

    #[test]
    fn it_rises_falls_holds_and_fades_in_its_times() {
        let mut envelope = Adsr::new(RATE, shape(0.1, 0.2, 0.5, 0.3));
        assert!(envelope.is_idle());
        envelope.start();
        let attack: Vec<f32> = (0..100).map(|_| envelope.advance()).collect();
        assert!(attack.windows(2).all(|w| w[1] > w[0]), "it rises");
        assert!((attack[99] - 1.0).abs() < 0.02, "{}", attack[99]);
        for _ in 0..200 {
            envelope.advance();
        }
        assert!(
            (envelope.level() - 0.5).abs() < 0.01,
            "{}",
            envelope.level()
        );
        for _ in 0..1000 {
            envelope.advance();
        }
        assert_eq!(envelope.level(), 0.5, "it holds");
        envelope.release();
        assert!(envelope.is_released());
        let release: Vec<f32> = (0..300).map(|_| envelope.advance()).collect();
        assert!(release.windows(2).all(|w| w[1] <= w[0]), "it falls");
        assert!(envelope.is_idle(), "faded after {}", envelope.level());
        assert_eq!(envelope.level(), 0.0);
    }

    #[test]
    fn a_new_start_rises_from_where_it_is() {
        let mut envelope = Adsr::new(RATE, shape(0.05, 0.1, 0.8, 1.0));
        envelope.start();
        for _ in 0..200 {
            envelope.advance();
        }
        envelope.release();
        for _ in 0..100 {
            envelope.advance();
        }
        let before = envelope.level();
        envelope.start();
        let after = envelope.advance();
        assert!(
            after > before && after - before < 0.1,
            "{before} to {after}"
        );
    }

    #[test]
    fn a_full_sustain_skips_the_decay() {
        let mut envelope = Adsr::new(RATE, shape(0.01, 1.0, 1.0, 0.1));
        envelope.start();
        for _ in 0..20 {
            envelope.advance();
        }
        assert_eq!(envelope.level(), 1.0);
    }

    #[test]
    fn a_release_before_the_start_does_nothing() {
        let mut envelope = Adsr::new(RATE, shape(0.01, 0.1, 0.5, 0.1));
        envelope.release();
        assert!(envelope.is_idle());
        assert_eq!(envelope.advance(), 0.0);
    }
}
