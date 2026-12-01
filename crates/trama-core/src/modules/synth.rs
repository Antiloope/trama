// SPDX-License-Identifier: GPL-3.0-or-later

//! A synth: Trama's own instrument. It plays the notes that reach it and
//! sends its sound to `out`.
//!
//! Inputs: `notes`, from step sequencers and keyboards, and one control
//! input for each [`SynthParam`], named after it (`cutoff`, `attack`...),
//! in the parameter's own unit. A choice (`osc1`, `osc2`, `filter`) takes
//! the number of an option, counted from 0, and a press moves it to the
//! next one. Output: `out` (audio). Its engine half is a synth node of the
//! audio graph, whose settings it keeps.

use trama_protocol::midi::CC_ALL_NOTES_OFF;
use trama_protocol::{
    Action, Cell, Channel, EngineCommand, MAX_VOICES, MidiMessage, NodeId, NodeKind, SynthParam,
    SynthSettings,
};

use crate::module::{Effects, EngineHalf, Module, Port, PortKind};
use crate::modules::ModuleState;
use crate::patch::Curve;

pub(crate) struct Synth {
    node: NodeId,
    settings: SynthSettings,
    ports: Vec<Port>,
}

/// What a control's whole travel covers on the input of `param`, when its
/// connection has no map of its own.
fn knob(param: SynthParam) -> (f32, f32, Curve) {
    use Curve::{Exponential, Linear};
    match param {
        SynthParam::Detune => (-12.0, 12.0, Linear),
        SynthParam::PulseWidth => (0.05, 0.95, Linear),
        SynthParam::Cutoff => (20.0, 20_000.0, Exponential),
        SynthParam::FilterEnv => (-8.0, 8.0, Linear),
        SynthParam::FilterAttack
        | SynthParam::FilterDecay
        | SynthParam::FilterRelease
        | SynthParam::Attack
        | SynthParam::Decay
        | SynthParam::Release => (0.001, 5.0, Exponential),
        SynthParam::LfoRate => (0.1, 20.0, Exponential),
        SynthParam::LfoFilter => (0.0, 4.0, Linear),
        SynthParam::Vibrato => (0.0, 2.0, Linear),
        SynthParam::Level => (-60.0, 6.0, Linear),
        // Choices, and what goes from 0.0 to 1.0, take all of it.
        _ => {
            let (low, high) = param.limits();
            (low, high, Linear)
        }
    }
}

impl Synth {
    pub(crate) fn new(node: NodeId, settings: SynthSettings) -> Result<Synth, &'static str> {
        if !(1..=MAX_VOICES).contains(&settings.voices) {
            return Err("a synth has 1 to 16 voices");
        }
        if settings.out_of_range().is_some() {
            return Err("a setting is not a number, or outside its range");
        }
        let mut ports = vec![Port::input("notes", PortKind::Notes, true)];
        ports.extend(SynthParam::ALL.map(|param| {
            let (low, high, curve) = knob(param);
            Port::input(param.name(), PortKind::Control, false).ranged(low, high, curve)
        }));
        ports.push(Port::output("out", PortKind::Audio));
        Ok(Synth {
            node,
            settings,
            ports,
        })
    }

    fn change(&mut self, param: SynthParam, value: f32, out: &mut Effects) {
        let before = self.settings.get(param);
        self.settings.set(param, value);
        let now = self.settings.get(param);
        if now != before {
            out.engine(EngineCommand::SetSynth {
                node: self.node,
                param,
                value: now,
            });
        }
    }
}

impl Module for Synth {
    fn ports(&self) -> &[Port] {
        &self.ports
    }

    fn describe(&self) -> ModuleState {
        ModuleState::Synth(self.settings)
    }

    fn receive(&mut self, input: &str, _cell: Option<Cell>, action: Action, out: &mut Effects) {
        let Some(param) = SynthParam::from_name(input) else {
            return;
        };
        match action {
            Action::Move { value } => self.change(param, value, out),
            Action::Press { .. } if !param.choices().is_empty() => {
                let options = param.choices().len() as f32;
                let next = (self.settings.get(param) + 1.0) % options;
                self.change(param, next, out);
            }
            _ => {}
        }
    }

    fn engine_half(&self) -> EngineHalf {
        EngineHalf::Node(NodeKind::Synth(self.settings))
    }

    fn take_preset(&mut self, state: &ModuleState, _out: &mut Effects) -> bool {
        match state {
            ModuleState::Synth(settings) if settings.is_valid() => {
                self.settings = *settings;
                true
            }
            _ => false,
        }
    }

    fn shutdown(&mut self, out: &mut Effects) {
        out.engine(EngineCommand::PlayMidi {
            node: self.node,
            message: MidiMessage::ControlChange {
                channel: Channel::ONE,
                controller: CC_ALL_NOTES_OFF,
                value: 0,
            },
        });
    }
}
