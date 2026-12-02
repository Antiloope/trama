// SPDX-License-Identifier: GPL-3.0-or-later

//! A metronome: a click on every beat of the clock it follows, and a light
//! that flashes with it.
//!
//! Input: `clock`, the clock to follow. Outputs: `out` (audio), the click,
//! and the light `beat`, which flashes on each beat: green on the first beat
//! of a bar and white on the others when the metronome accents, white on
//! all of them otherwise, and dim between beats. Its engine half is a node
//! of the audio graph, which finds the beats on their exact samples.

use trama_protocol::{Action, Cell, Color, EngineEvent, Light, NodeId};

use crate::module::{Effects, EngineHalf, Module, Port, PortKind};
use crate::modules::ModuleState;

const PORTS: [Port; 3] = [
    Port::input("clock", PortKind::Clock, false),
    Port::output("out", PortKind::Audio),
    Port::output("beat", PortKind::Lights),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetronomeSettings {
    /// Whether the first beat of each bar sounds higher and louder, and
    /// shows in another color.
    pub accent: bool,
}

impl Default for MetronomeSettings {
    fn default() -> MetronomeSettings {
        MetronomeSettings { accent: true }
    }
}

pub(crate) struct Metronome {
    node: NodeId,
    settings: MetronomeSettings,
    /// What the light shows while a beat flashes: whether it is the
    /// accented one. `None` between beats.
    flashing: Option<bool>,
}

impl Metronome {
    pub(crate) fn new(node: NodeId, settings: MetronomeSettings) -> Metronome {
        Metronome {
            node,
            settings,
            flashing: None,
        }
    }
}

impl Module for Metronome {
    fn ports(&self) -> &[Port] {
        &PORTS
    }

    fn describe(&self) -> ModuleState {
        ModuleState::Metronome(self.settings)
    }

    fn receive(&mut self, _input: &str, _cell: Option<Cell>, _action: Action, _out: &mut Effects) {}

    fn engine_event(&mut self, event: EngineEvent, _out: &mut Effects) {
        match event {
            EngineEvent::Beat { node, downbeat, .. } if node == self.node => {
                self.flashing = Some(downbeat && self.settings.accent);
            }
            EngineEvent::BeatEnded { node, .. } if node == self.node => self.flashing = None,
            EngineEvent::Stopped { .. } => self.flashing = None,
            _ => {}
        }
    }

    fn light(&self, output: &str, _cell: Option<Cell>) -> Light {
        match (output, self.flashing) {
            ("beat", Some(true)) => Light::solid(Color::Green),
            ("beat", Some(false)) => Light::solid(Color::White),
            ("beat", None) => Light::solid(Color::Dim),
            _ => Light::OFF,
        }
    }

    fn engine_half(&self) -> EngineHalf {
        EngineHalf::Metronome {
            accent: self.settings.accent,
        }
    }
}
