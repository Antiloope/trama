// SPDX-License-Identifier: GPL-3.0-or-later

//! The modules Trama ships.
//!
//! Every project has one [`clock`], its main clock, which the modules that
//! follow a tempo follow once their `clock` input is connected to it. Step
//! sequencers, metronomes, gains, loopers, keyboards, synths, samplers and
//! recorders are added as needed, each with settings of its own.

pub mod clock;
pub mod gain;
pub mod keyboard;
pub mod looper;
pub mod metronome;
pub mod recorder;
pub mod sampler;
pub mod step_sequencer;
pub mod synth;

use gain::GainSettings;
use keyboard::KeyboardSettings;
use looper::{LooperSettings, LooperState};
use metronome::MetronomeSettings;
use recorder::RecorderSettings;
use sampler::SamplerState;
use step_sequencer::{StepSequencerSettings, StepSequencerState};
use trama_protocol::{SamplerSettings, SynthSettings};

/// What kind of module to add, and how to set it up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModuleSettings {
    StepSequencer(StepSequencerSettings),
    Gain(GainSettings),
    Looper(LooperSettings),
    Keyboard(KeyboardSettings),
    Synth(SynthSettings),
    Sampler(SamplerSettings),
    Recorder(RecorderSettings),
    Metronome(MetronomeSettings),
}

/// A module as it is: its settings and what was played into it, but not
/// what it is doing right now. A module added with the state another one
/// had is the same module, stopped.
#[derive(Clone, Debug, PartialEq)]
pub enum ModuleState {
    /// The main clock: its tempo.
    Clock {
        bpm: f64,
    },
    StepSequencer(StepSequencerState),
    /// A gain's settings are all it has: its level and whether it is muted.
    Gain(GainSettings),
    Looper(LooperState),
    /// A keyboard's settings are all it has: its channel.
    Keyboard(KeyboardSettings),
    /// A synth's settings are all it has.
    Synth(SynthSettings),
    Sampler(SamplerState),
    /// A recorder's settings are all it has: its takes are on disk.
    Recorder(RecorderSettings),
    /// A metronome's settings are all it has.
    Metronome(MetronomeSettings),
}

impl ModuleState {
    /// What kind of module it is, as people call it: `clock`,
    /// `step-sequencer`, `gain`, `looper`, `keyboard`, `synth`, `sampler`,
    /// `recorder`, `metronome`.
    pub fn kind(&self) -> &'static str {
        match self {
            ModuleState::Clock { .. } => "clock",
            ModuleState::StepSequencer(_) => "step-sequencer",
            ModuleState::Gain(_) => "gain",
            ModuleState::Looper(_) => "looper",
            ModuleState::Keyboard(_) => "keyboard",
            ModuleState::Synth(_) => "synth",
            ModuleState::Sampler(_) => "sampler",
            ModuleState::Recorder(_) => "recorder",
            ModuleState::Metronome(_) => "metronome",
        }
    }
}

impl From<ModuleSettings> for ModuleState {
    /// A new module, with nothing played into it.
    fn from(settings: ModuleSettings) -> ModuleState {
        match settings {
            ModuleSettings::StepSequencer(settings) => {
                ModuleState::StepSequencer(StepSequencerState::from(settings))
            }
            ModuleSettings::Gain(settings) => ModuleState::Gain(settings),
            ModuleSettings::Looper(settings) => ModuleState::Looper(LooperState::from(settings)),
            ModuleSettings::Keyboard(settings) => ModuleState::Keyboard(settings),
            ModuleSettings::Synth(settings) => ModuleState::Synth(settings),
            ModuleSettings::Sampler(settings) => ModuleState::Sampler(SamplerState::from(settings)),
            ModuleSettings::Recorder(settings) => ModuleState::Recorder(settings),
            ModuleSettings::Metronome(settings) => ModuleState::Metronome(settings),
        }
    }
}
