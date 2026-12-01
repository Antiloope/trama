// SPDX-License-Identifier: GPL-3.0-or-later

//! A sampler: samples played from pads and notes.
//!
//! Inputs:
//!
//! - `pads`, a grid of `rows` × `columns`: pad `n`, counted from 0 at the
//!   bottom-left along each row and then up, is MIDI note `root + n`. A
//!   press plays it with its velocity, and a release lets it go;
//! - `notes`, from step sequencers and keyboards, which reach its engine
//!   half straight;
//! - `level`, in decibels (a knob covers -60 to +6).
//!
//! Outputs: `out_left` and `out_right` (audio), and the lights of `pads`:
//! off while a pad is empty, dim when it holds a sample, white while it
//! is pressed. In melodic mode every pad plays the one sample, so every
//! pad is lit once there is one.
//!
//! Its engine half is a sampler node of the audio graph. The core knows
//! only which file, and which part of it, each pad holds ([`Region`]): the
//! sound itself reaches the engine apart, and never crosses the core.

use trama_protocol::midi::CC_ALL_NOTES_OFF;
use trama_protocol::{
    Action, Cell, Channel, Color, EngineCommand, Light, MidiMessage, NodeId, NodeKind,
    SAMPLER_LEVELS, SamplerMode, SamplerSettings,
};

use crate::module::{Effects, EngineHalf, Module, Port, PortKind};
use crate::modules::ModuleState;
use crate::modules::step_sequencer::midi_velocity;
use crate::patch::Curve;

/// What a pad plays: frames `start` to `end` (not included) of `file`,
/// counted at the file's own sample rate, or to the file's end without an
/// `end`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// A path inside the project's samples.
    pub file: String,
    pub start: u64,
    pub end: Option<u64>,
}

impl Region {
    /// The whole of `file`.
    pub fn whole(file: impl Into<String>) -> Region {
        Region {
            file: file.into(),
            start: 0,
            end: None,
        }
    }

    fn problem(&self) -> Option<&'static str> {
        if self.file.is_empty() {
            Some("a pad's sample names a file")
        } else if self.end.is_some_and(|end| end <= self.start) {
            Some("a pad's sample ends after it starts")
        } else {
            None
        }
    }
}

/// A pad that holds a sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PadSample {
    /// Counted from 0, like the cells of `pads`.
    pub pad: u8,
    pub region: Region,
}

/// A sampler as it is: its settings, and what each pad holds. In melodic
/// mode only pad 0 holds one, the sample every note plays.
#[derive(Clone, Debug, PartialEq)]
pub struct SamplerState {
    pub settings: SamplerSettings,
    /// By pad.
    pub pads: Vec<PadSample>,
}

impl From<SamplerSettings> for SamplerState {
    /// A sampler with every pad empty.
    fn from(settings: SamplerSettings) -> SamplerState {
        SamplerState {
            settings,
            pads: Vec::new(),
        }
    }
}

pub(crate) struct Sampler {
    node: NodeId,
    settings: SamplerSettings,
    ports: Vec<Port>,
    /// By pad; in melodic mode, one.
    regions: Vec<Option<Region>>,
    /// By pad.
    pressed: Vec<bool>,
}

impl Sampler {
    /// A sampler as `state` describes it.
    pub(crate) fn new(node: NodeId, state: SamplerState) -> Result<Sampler, &'static str> {
        let SamplerState { settings, pads } = state;
        if let Some(problem) = settings.problem() {
            return Err(problem);
        }
        let (rows, columns) = (settings.rows, settings.columns);
        let (low, high) = (-60.0, 6.0);
        let ports = vec![
            Port::input("pads", PortKind::Control, true).grid(rows, columns),
            Port::input("notes", PortKind::Notes, true),
            Port::input("level", PortKind::Control, false).ranged(low, high, Curve::Linear),
            Port::output("out_left", PortKind::Audio),
            Port::output("out_right", PortKind::Audio),
            Port::output("pads", PortKind::Lights).grid(rows, columns),
        ];
        let held = match settings.mode {
            SamplerMode::Pads => settings.pads(),
            SamplerMode::Melodic => 1,
        };
        let mut sampler = Sampler {
            node,
            settings,
            ports,
            regions: vec![None; held],
            pressed: vec![false; settings.pads()],
        };
        let mut seen = vec![false; sampler.regions.len()];
        for PadSample { pad, .. } in &pads {
            if let Some(seen) = seen.get_mut(usize::from(*pad)) {
                if *seen {
                    return Err("a pad holds one sample");
                }
                *seen = true;
            }
        }
        let changes: Vec<(u8, Option<Region>)> = pads
            .into_iter()
            .map(|PadSample { pad, region }| (pad, Some(region)))
            .collect();
        sampler.set(&changes)?;
        Ok(sampler)
    }

    /// Puts on each pad of `changes`, from 0, the region it names, or
    /// empties it. Either every change is made or none.
    pub(crate) fn set(&mut self, changes: &[(u8, Option<Region>)]) -> Result<(), &'static str> {
        let mut regions = self.regions.clone();
        for (pad, region) in changes {
            let Some(slot) = regions.get_mut(usize::from(*pad)) else {
                return Err(match self.settings.mode {
                    SamplerMode::Pads => "the sampler has no such pad",
                    SamplerMode::Melodic => "a melodic sampler holds one sample, on its first pad",
                });
            };
            if let Some(problem) = region.as_ref().and_then(Region::problem) {
                return Err(problem);
            }
            slot.clone_from(region);
        }
        self.regions = regions;
        Ok(())
    }

    fn holds(&self, pad: usize) -> bool {
        match self.settings.mode {
            SamplerMode::Pads => self.regions.get(pad).is_some_and(Option::is_some),
            SamplerMode::Melodic => self.regions[0].is_some(),
        }
    }

    fn play(&self, pad: usize, message: impl Fn(u8) -> MidiMessage, out: &mut Effects) {
        let note = usize::from(self.settings.root) + pad;
        if let Ok(note) = u8::try_from(note) {
            out.engine(EngineCommand::PlayMidi {
                node: self.node,
                message: message(note),
            });
        }
    }
}

impl Module for Sampler {
    fn ports(&self) -> &[Port] {
        &self.ports
    }

    fn describe(&self) -> ModuleState {
        let pads = self
            .regions
            .iter()
            .enumerate()
            .filter_map(|(pad, region)| {
                Some(PadSample {
                    pad: pad as u8,
                    region: region.clone()?,
                })
            })
            .collect();
        ModuleState::Sampler(SamplerState {
            settings: self.settings,
            pads,
        })
    }

    fn receive(&mut self, input: &str, cell: Option<Cell>, action: Action, out: &mut Effects) {
        let pad = cell.map(|cell| {
            usize::from(cell.row) * usize::from(self.settings.columns) + usize::from(cell.column)
        });
        match (input, pad, action) {
            ("pads", Some(pad), Action::Press { velocity }) if pad < self.pressed.len() => {
                self.pressed[pad] = true;
                let velocity = midi_velocity(velocity);
                let note_on = |note| MidiMessage::NoteOn {
                    channel: Channel::ONE,
                    note,
                    velocity,
                };
                self.play(pad, note_on, out);
            }
            ("pads", Some(pad), Action::Release) if pad < self.pressed.len() => {
                self.pressed[pad] = false;
                let note_off = |note| MidiMessage::NoteOff {
                    channel: Channel::ONE,
                    note,
                    velocity: 0,
                };
                self.play(pad, note_off, out);
            }
            ("level", _, Action::Move { value }) if !value.is_nan() => {
                let (low, high) = SAMPLER_LEVELS;
                self.settings.level = value.clamp(low, high);
                out.engine(EngineCommand::SetSamplerLevel {
                    node: self.node,
                    level: self.settings.level,
                });
            }
            _ => {}
        }
    }

    fn light(&self, output: &str, cell: Option<Cell>) -> Light {
        let Some(cell) = cell.filter(|_| output == "pads") else {
            return Light::OFF;
        };
        let pad =
            usize::from(cell.row) * usize::from(self.settings.columns) + usize::from(cell.column);
        if self.pressed.get(pad).copied().unwrap_or(false) {
            Light::solid(Color::White)
        } else if self.holds(pad) {
            Light::solid(Color::Dim)
        } else {
            Light::OFF
        }
    }

    fn engine_half(&self) -> EngineHalf {
        EngineHalf::Node(NodeKind::Sampler(self.settings))
    }

    fn shutdown(&mut self, out: &mut Effects) {
        self.pressed.fill(false);
        out.engine(EngineCommand::PlayMidi {
            node: self.node,
            message: MidiMessage::ControlChange {
                channel: Channel::ONE,
                controller: CC_ALL_NOTES_OFF,
                value: 0,
            },
        });
    }

    fn as_sampler(&mut self) -> Option<&mut Sampler> {
        Some(self)
    }
}
