// SPDX-License-Identifier: GPL-3.0-or-later

//! The modules Trama ships.
//!
//! Every project has one [`clock`], its main clock. Step sequencers,
//! gains, loopers and keyboards are added as needed, each with settings of
//! its own.

pub mod clock;
pub mod gain;
pub mod keyboard;
pub mod looper;
pub mod step_sequencer;

use gain::GainSettings;
use keyboard::KeyboardSettings;
use looper::{LooperSettings, LooperState};
use step_sequencer::{StepSequencerSettings, StepSequencerState};

/// What kind of module to add, and how to set it up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModuleSettings {
    StepSequencer(StepSequencerSettings),
    Gain(GainSettings),
    Looper(LooperSettings),
    Keyboard(KeyboardSettings),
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
}

impl ModuleState {
    /// What kind of module it is, as people call it: `clock`,
    /// `step-sequencer`, `gain`, `looper`, `keyboard`.
    pub fn kind(&self) -> &'static str {
        match self {
            ModuleState::Clock { .. } => "clock",
            ModuleState::StepSequencer(_) => "step-sequencer",
            ModuleState::Gain(_) => "gain",
            ModuleState::Looper(_) => "looper",
            ModuleState::Keyboard(_) => "keyboard",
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
        }
    }
}
