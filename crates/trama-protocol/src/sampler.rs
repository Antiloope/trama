// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings of Trama's sampler, as the core describes them and the
//! engine plays them.
//!
//! A sampler has a grid of pads. Pad `n`, counted from 0 at the
//! bottom-left along each row, is also MIDI note `root + n`. In
//! [`SamplerMode::Pads`] each pad plays a sample of its own as it was
//! recorded; in [`SamplerMode::Melodic`] every note plays one sample, at
//! its own pitch.

use crate::synth::MAX_VOICES;

/// The most pads a sampler has: one per MIDI note.
pub const MAX_PADS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplerMode {
    /// Each pad plays the sample it holds, as it was recorded.
    Pads,
    /// One sample, at the pitch of each note: `root` plays it as it was
    /// recorded.
    Melodic,
}

impl SamplerMode {
    pub const ALL: [SamplerMode; 2] = [SamplerMode::Pads, SamplerMode::Melodic];

    pub fn name(self) -> &'static str {
        match self {
            SamplerMode::Pads => "pads",
            SamplerMode::Melodic => "melodic",
        }
    }

    pub fn from_name(name: &str) -> Option<SamplerMode> {
        SamplerMode::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// How long a sample plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplerPlay {
    /// The whole of it, whenever the pad or the note is let go.
    OneShot,
    /// While the pad or the note is held, or the sustain pedal holds it.
    Held,
}

impl SamplerPlay {
    pub const ALL: [SamplerPlay; 2] = [SamplerPlay::OneShot, SamplerPlay::Held];

    pub fn name(self) -> &'static str {
        match self {
            SamplerPlay::OneShot => "one-shot",
            SamplerPlay::Held => "held",
        }
    }

    pub fn from_name(name: &str) -> Option<SamplerPlay> {
        SamplerPlay::ALL.into_iter().find(|p| p.name() == name)
    }
}

/// The lowest and highest level a sampler takes, in decibels.
pub const SAMPLER_LEVELS: (f32, f32) = (-96.0, 12.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplerSettings {
    /// The rows of its grid of pads; `rows * columns` is at most
    /// [`MAX_PADS`].
    pub rows: u8,
    pub columns: u8,
    /// The MIDI note of the first pad. In melodic mode, the note that
    /// plays the sample as it was recorded.
    pub root: u8,
    pub mode: SamplerMode,
    pub play: SamplerPlay,
    /// How many samples it plays at once, 1 to [`MAX_VOICES`].
    pub voices: u8,
    /// In decibels, within [`SAMPLER_LEVELS`].
    pub level: f32,
}

impl Default for SamplerSettings {
    /// Sixteen pads, from note 36, each playing its sample whole.
    fn default() -> SamplerSettings {
        SamplerSettings {
            rows: 4,
            columns: 4,
            root: 36,
            mode: SamplerMode::Pads,
            play: SamplerPlay::OneShot,
            voices: 8,
            level: 0.0,
        }
    }
}

impl SamplerSettings {
    pub fn pads(&self) -> usize {
        usize::from(self.rows) * usize::from(self.columns)
    }

    /// What is wrong with it, if anything.
    pub fn problem(&self) -> Option<&'static str> {
        let (low, high) = SAMPLER_LEVELS;
        if self.rows == 0 || self.columns == 0 || self.pads() > MAX_PADS {
            Some("a sampler has 1 to 128 pads, in rows and columns")
        } else if usize::from(self.root) + self.pads() > MAX_PADS {
            Some("the root and the pads above it are MIDI notes, 0 to 127")
        } else if !(1..=MAX_VOICES).contains(&self.voices) {
            Some("a sampler has 1 to 16 voices")
        } else if !(low..=high).contains(&self.level) {
            Some("a sampler's level goes from -96 to 12 dB")
        } else {
            None
        }
    }

    pub fn is_valid(&self) -> bool {
        self.problem().is_none()
    }

    /// The pad note `note` plays in pads mode, from 0, if it plays one.
    pub fn pad_of(&self, note: u8) -> Option<usize> {
        let pad = usize::from(note.checked_sub(self.root)?);
        (pad < self.pads()).then_some(pad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_back() {
        for mode in SamplerMode::ALL {
            assert_eq!(SamplerMode::from_name(mode.name()), Some(mode));
        }
        for play in SamplerPlay::ALL {
            assert_eq!(SamplerPlay::from_name(play.name()), Some(play));
        }
    }

    #[test]
    fn pads_are_notes_from_the_root() {
        let settings = SamplerSettings::default();
        assert!(settings.is_valid());
        assert_eq!(settings.pad_of(36), Some(0));
        assert_eq!(settings.pad_of(51), Some(15));
        assert_eq!(settings.pad_of(52), None);
        assert_eq!(settings.pad_of(35), None);
    }

    #[test]
    fn settings_that_cannot_play_are_found() {
        let wrong = |change: fn(&mut SamplerSettings)| {
            let mut settings = SamplerSettings::default();
            change(&mut settings);
            settings.problem().is_some()
        };
        assert!(wrong(|s| s.rows = 0));
        assert!(wrong(|s| (s.rows, s.columns) = (16, 9)));
        assert!(wrong(|s| s.root = 120));
        assert!(wrong(|s| s.voices = 0));
        assert!(wrong(|s| s.level = f32::NAN));
        assert!(!wrong(|s| (s.rows, s.columns, s.root) = (8, 16, 0)));
    }
}
