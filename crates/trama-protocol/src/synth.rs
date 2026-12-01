// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings of Trama's own synth, as the core describes them and the
//! engine plays them.
//!
//! Each voice has two oscillators and white noise, mixed and sent through
//! a filter, whose cutoff a second envelope moves, and shaped by an
//! envelope of its own. One LFO moves every voice's pitch (vibrato, as
//! deep as the modulation wheel says) and cutoff. Every setting but the
//! number of voices is a [`SynthParam`], which a control can move.

/// The most notes a synth plays at once.
pub const MAX_VOICES: u8 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waveform {
    Sine,
    Triangle,
    Saw,
    Pulse,
}

impl Waveform {
    /// In the order a control choosing one counts them, from 0.
    pub const ALL: [Waveform; 4] = [
        Waveform::Sine,
        Waveform::Triangle,
        Waveform::Saw,
        Waveform::Pulse,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Waveform::Sine => "sine",
            Waveform::Triangle => "triangle",
            Waveform::Saw => "saw",
            Waveform::Pulse => "pulse",
        }
    }

    pub fn from_name(name: &str) -> Option<Waveform> {
        Waveform::ALL.into_iter().find(|w| w.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterMode {
    Lowpass,
    Highpass,
    Bandpass,
}

impl FilterMode {
    /// In the order a control choosing one counts them, from 0.
    pub const ALL: [FilterMode; 3] = [
        FilterMode::Lowpass,
        FilterMode::Highpass,
        FilterMode::Bandpass,
    ];

    pub fn name(self) -> &'static str {
        match self {
            FilterMode::Lowpass => "lowpass",
            FilterMode::Highpass => "highpass",
            FilterMode::Bandpass => "bandpass",
        }
    }

    pub fn from_name(name: &str) -> Option<FilterMode> {
        FilterMode::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// What a control can change on a synth, each in a unit of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SynthParam {
    /// The first oscillator's waveform, counted as in [`Waveform::ALL`].
    Osc1,
    /// The second oscillator's waveform.
    Osc2,
    /// How far the second oscillator is from the first, in semitones.
    Detune,
    /// How much of the second oscillator is heard: 0.0 only the first, 1.0
    /// only the second.
    Mix,
    /// The part of each cycle a pulse wave is high.
    PulseWidth,
    /// How loud the noise is beside the oscillators, 0.0 to 1.0.
    Noise,
    /// The filter's mode, counted as in [`FilterMode::ALL`].
    Filter,
    /// In Hz.
    Cutoff,
    /// 0.0, no peak, to 1.0, a peak that nearly rings on its own.
    Resonance,
    /// How many octaves the filter's envelope moves the cutoff at its
    /// highest; below 0, it moves it down.
    FilterEnv,
    /// The filter envelope's attack, in seconds.
    FilterAttack,
    FilterDecay,
    /// 0.0 to 1.0.
    FilterSustain,
    FilterRelease,
    /// The loudness envelope's attack, in seconds.
    Attack,
    Decay,
    /// 0.0 to 1.0.
    Sustain,
    Release,
    /// How fast the LFO goes, in Hz.
    LfoRate,
    /// How many octaves the LFO moves the cutoff up and down.
    LfoFilter,
    /// How many semitones the LFO moves the pitch up and down with the
    /// modulation wheel all the way up; none with it down.
    Vibrato,
    /// How loud the synth is, in decibels.
    Level,
}

impl SynthParam {
    pub const ALL: [SynthParam; 22] = [
        SynthParam::Osc1,
        SynthParam::Osc2,
        SynthParam::Detune,
        SynthParam::Mix,
        SynthParam::PulseWidth,
        SynthParam::Noise,
        SynthParam::Filter,
        SynthParam::Cutoff,
        SynthParam::Resonance,
        SynthParam::FilterEnv,
        SynthParam::FilterAttack,
        SynthParam::FilterDecay,
        SynthParam::FilterSustain,
        SynthParam::FilterRelease,
        SynthParam::Attack,
        SynthParam::Decay,
        SynthParam::Sustain,
        SynthParam::Release,
        SynthParam::LfoRate,
        SynthParam::LfoFilter,
        SynthParam::Vibrato,
        SynthParam::Level,
    ];

    /// Its place in [`SynthParam::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// As people write it, and as the synth's input that moves it is
    /// called.
    pub fn name(self) -> &'static str {
        match self {
            SynthParam::Osc1 => "osc1",
            SynthParam::Osc2 => "osc2",
            SynthParam::Detune => "detune",
            SynthParam::Mix => "mix",
            SynthParam::PulseWidth => "pulse_width",
            SynthParam::Noise => "noise",
            SynthParam::Filter => "filter",
            SynthParam::Cutoff => "cutoff",
            SynthParam::Resonance => "resonance",
            SynthParam::FilterEnv => "filter_env",
            SynthParam::FilterAttack => "filter_attack",
            SynthParam::FilterDecay => "filter_decay",
            SynthParam::FilterSustain => "filter_sustain",
            SynthParam::FilterRelease => "filter_release",
            SynthParam::Attack => "attack",
            SynthParam::Decay => "decay",
            SynthParam::Sustain => "sustain",
            SynthParam::Release => "release",
            SynthParam::LfoRate => "lfo_rate",
            SynthParam::LfoFilter => "lfo_filter",
            SynthParam::Vibrato => "vibrato",
            SynthParam::Level => "level",
        }
    }

    pub fn from_name(name: &str) -> Option<SynthParam> {
        SynthParam::ALL.into_iter().find(|p| p.name() == name)
    }

    /// The lowest and highest values it takes. A choice counts its options
    /// from 0.
    pub fn limits(self) -> (f32, f32) {
        match self {
            SynthParam::Osc1 | SynthParam::Osc2 => (0.0, (Waveform::ALL.len() - 1) as f32),
            SynthParam::Filter => (0.0, (FilterMode::ALL.len() - 1) as f32),
            SynthParam::Detune => (-48.0, 48.0),
            SynthParam::PulseWidth => (0.01, 0.99),
            SynthParam::Cutoff => (20.0, 20_000.0),
            SynthParam::FilterEnv => (-10.0, 10.0),
            SynthParam::FilterAttack
            | SynthParam::FilterDecay
            | SynthParam::FilterRelease
            | SynthParam::Attack
            | SynthParam::Decay
            | SynthParam::Release => (0.001, 30.0),
            SynthParam::LfoRate => (0.01, 50.0),
            SynthParam::LfoFilter => (0.0, 10.0),
            SynthParam::Vibrato => (0.0, 12.0),
            SynthParam::Level => (-96.0, 12.0),
            SynthParam::Mix
            | SynthParam::Noise
            | SynthParam::Resonance
            | SynthParam::FilterSustain
            | SynthParam::Sustain => (0.0, 1.0),
        }
    }

    /// The names of its options, for a choice; empty for a number.
    pub fn choices(self) -> &'static [&'static str] {
        match self {
            SynthParam::Osc1 | SynthParam::Osc2 => &["sine", "triangle", "saw", "pulse"],
            SynthParam::Filter => &["lowpass", "highpass", "bandpass"],
            _ => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SynthSettings {
    /// How many notes it plays at once, 1 to [`MAX_VOICES`]. A new note
    /// takes the voice of the oldest when every voice sounds.
    pub voices: u8,
    pub osc1: Waveform,
    pub osc2: Waveform,
    pub detune: f32,
    pub mix: f32,
    pub pulse_width: f32,
    pub noise: f32,
    pub filter: FilterMode,
    pub cutoff: f32,
    pub resonance: f32,
    pub filter_env: f32,
    pub filter_attack: f32,
    pub filter_decay: f32,
    pub filter_sustain: f32,
    pub filter_release: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub lfo_rate: f32,
    pub lfo_filter: f32,
    pub vibrato: f32,
    pub level: f32,
}

impl Default for SynthSettings {
    /// Two saws a little apart through a low-pass filter that opens as
    /// each note starts: a plain, bright sound to start from.
    fn default() -> SynthSettings {
        SynthSettings {
            voices: 8,
            osc1: Waveform::Saw,
            osc2: Waveform::Saw,
            detune: 0.1,
            mix: 0.5,
            pulse_width: 0.5,
            noise: 0.0,
            filter: FilterMode::Lowpass,
            cutoff: 1500.0,
            resonance: 0.2,
            filter_env: 2.0,
            filter_attack: 0.005,
            filter_decay: 0.3,
            filter_sustain: 0.3,
            filter_release: 0.3,
            attack: 0.005,
            decay: 0.2,
            sustain: 0.8,
            release: 0.2,
            lfo_rate: 5.0,
            lfo_filter: 0.0,
            vibrato: 0.5,
            level: -12.0,
        }
    }
}

impl SynthSettings {
    /// The value of `param`; a choice's is the number of its option.
    pub fn get(&self, param: SynthParam) -> f32 {
        let choice = |index: Option<usize>| index.unwrap_or(0) as f32;
        match param {
            SynthParam::Osc1 => choice(Waveform::ALL.iter().position(|&w| w == self.osc1)),
            SynthParam::Osc2 => choice(Waveform::ALL.iter().position(|&w| w == self.osc2)),
            SynthParam::Filter => choice(FilterMode::ALL.iter().position(|&m| m == self.filter)),
            SynthParam::Detune => self.detune,
            SynthParam::Mix => self.mix,
            SynthParam::PulseWidth => self.pulse_width,
            SynthParam::Noise => self.noise,
            SynthParam::Cutoff => self.cutoff,
            SynthParam::Resonance => self.resonance,
            SynthParam::FilterEnv => self.filter_env,
            SynthParam::FilterAttack => self.filter_attack,
            SynthParam::FilterDecay => self.filter_decay,
            SynthParam::FilterSustain => self.filter_sustain,
            SynthParam::FilterRelease => self.filter_release,
            SynthParam::Attack => self.attack,
            SynthParam::Decay => self.decay,
            SynthParam::Sustain => self.sustain,
            SynthParam::Release => self.release,
            SynthParam::LfoRate => self.lfo_rate,
            SynthParam::LfoFilter => self.lfo_filter,
            SynthParam::Vibrato => self.vibrato,
            SynthParam::Level => self.level,
        }
    }

    /// Sets `param` to `value`, kept within its limits; a choice takes the
    /// option nearest `value`. A value that is not a number changes
    /// nothing.
    pub fn set(&mut self, param: SynthParam, value: f32) {
        if value.is_nan() {
            return;
        }
        let (low, high) = param.limits();
        let value = value.clamp(low, high);
        let option = value.round() as usize;
        match param {
            SynthParam::Osc1 => self.osc1 = Waveform::ALL[option],
            SynthParam::Osc2 => self.osc2 = Waveform::ALL[option],
            SynthParam::Filter => self.filter = FilterMode::ALL[option],
            SynthParam::Detune => self.detune = value,
            SynthParam::Mix => self.mix = value,
            SynthParam::PulseWidth => self.pulse_width = value,
            SynthParam::Noise => self.noise = value,
            SynthParam::Cutoff => self.cutoff = value,
            SynthParam::Resonance => self.resonance = value,
            SynthParam::FilterEnv => self.filter_env = value,
            SynthParam::FilterAttack => self.filter_attack = value,
            SynthParam::FilterDecay => self.filter_decay = value,
            SynthParam::FilterSustain => self.filter_sustain = value,
            SynthParam::FilterRelease => self.filter_release = value,
            SynthParam::Attack => self.attack = value,
            SynthParam::Decay => self.decay = value,
            SynthParam::Sustain => self.sustain = value,
            SynthParam::Release => self.release = value,
            SynthParam::LfoRate => self.lfo_rate = value,
            SynthParam::LfoFilter => self.lfo_filter = value,
            SynthParam::Vibrato => self.vibrato = value,
            SynthParam::Level => self.level = value,
        }
    }

    /// The first setting that is not a number or falls outside its limits,
    /// if any.
    pub fn out_of_range(&self) -> Option<SynthParam> {
        SynthParam::ALL.into_iter().find(|&param| {
            let (low, high) = param.limits();
            let value = self.get(param);
            !(low..=high).contains(&value)
        })
    }

    /// Whether it can be played: a number of voices it can have, and every
    /// setting within its limits.
    pub fn is_valid(&self) -> bool {
        (1..=MAX_VOICES).contains(&self.voices) && self.out_of_range().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_param_has_a_name_and_its_place() {
        for (index, param) in SynthParam::ALL.into_iter().enumerate() {
            assert_eq!(param.index(), index);
            assert_eq!(SynthParam::from_name(param.name()), Some(param));
        }
        assert!(SynthSettings::default().is_valid());
    }

    #[test]
    fn values_are_kept_within_their_limits() {
        let mut settings = SynthSettings::default();
        settings.set(SynthParam::Cutoff, 1e9);
        assert_eq!(settings.cutoff, 20_000.0);
        settings.set(SynthParam::Cutoff, f32::NAN);
        assert_eq!(settings.cutoff, 20_000.0);
        settings.set(SynthParam::Sustain, -1.0);
        assert_eq!(settings.get(SynthParam::Sustain), 0.0);
    }

    #[test]
    fn a_choice_takes_the_nearest_option() {
        let mut settings = SynthSettings::default();
        settings.set(SynthParam::Osc1, 2.6);
        assert_eq!(settings.osc1, Waveform::Pulse);
        settings.set(SynthParam::Filter, 1.2);
        assert_eq!(settings.filter, FilterMode::Highpass);
        assert_eq!(settings.get(SynthParam::Filter), 1.0);
        assert_eq!(SynthParam::Filter.choices()[1], FilterMode::Highpass.name());
        assert_eq!(SynthParam::Osc1.choices()[3], Waveform::Pulse.name());
    }

    #[test]
    fn settings_out_of_range_are_found() {
        let mut settings = SynthSettings {
            resonance: 2.0,
            ..SynthSettings::default()
        };
        assert_eq!(settings.out_of_range(), Some(SynthParam::Resonance));
        settings.resonance = f32::NAN;
        assert!(!settings.is_valid());
        settings.resonance = 0.5;
        settings.voices = 0;
        assert!(!settings.is_valid());
    }
}
