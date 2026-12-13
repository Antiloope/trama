// SPDX-License-Identifier: GPL-3.0-or-later

//! A keyboard: the keys and pads connected to it played as notes, the
//! moment they are pressed and released. Its notes leave on channel 1; a
//! synth device puts them on the channel it listens on.
//!
//! Inputs:
//!
//! - `keys`, shaped like a keyboard: each key reaches the cell of its own
//!   note and plays that note, with its velocity, until it is released;
//! - `pads`, a grid: the bottom-left pad plays `root`, each pad to the
//!   right a semitone higher and each row up a fourth (five semitones)
//!   higher, as on a bass or a guitar; its light output lights the pads
//!   that play, the pads of the root's pitch class, and the rest dimly;
//! - `pitch_bend` (-1.0 to 1.0) and `modulation` (0.0 to 1.0), as the
//!   wheels of a keyboard;
//! - `sustain`: held, it holds the notes, as a sustain pedal does.
//!
//! Output: `notes`. Nothing waits for the beat, so it has no engine half;
//! it lets go of every note it holds when it is removed or Trama stops.

use trama_protocol::midi::{CC_MODULATION, PITCH_BEND_CENTER};
use trama_protocol::{Action, Cell, Channel, Color, Light, MidiMessage};

use crate::module::{Effects, Module, Port, PortKind};
use crate::modules::ModuleState;
use crate::modules::step_sequencer::midi_velocity;
use crate::patch::Curve;

/// The control change of the sustain pedal.
const CC_SUSTAIN: u8 = 64;

/// Rows and columns of the `pads` input: room for any zone of pads.
const PADS: u8 = 16;

/// Semitones from a row of pads to the one above.
const ROW_INTERVAL: u16 = 5;

const PORTS: [Port; 7] = [
    Port::input("keys", PortKind::Control, true).keyboard(),
    Port::input("pads", PortKind::Control, true).grid(PADS, PADS),
    Port::input("pitch_bend", PortKind::Control, true).ranged(-1.0, 1.0, Curve::Linear),
    Port::input("modulation", PortKind::Control, true).ranged(0.0, 1.0, Curve::Linear),
    Port::input("sustain", PortKind::Control, true),
    Port::output("notes", PortKind::Notes),
    Port::output("pads", PortKind::Lights).grid(PADS, PADS),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyboardSettings {
    /// The MIDI note of the bottom-left pad.
    pub root: u8,
}

impl Default for KeyboardSettings {
    fn default() -> KeyboardSettings {
        KeyboardSettings { root: 48 }
    }
}

pub(crate) struct Keyboard {
    settings: KeyboardSettings,
    /// A bit per MIDI note that sounds.
    held: u128,
    sustained: bool,
    /// Last pitch bend sent, 0 to 16383.
    pitch_bend: u16,
    /// Last modulation wheel value sent, 0 to 127.
    modulation: u8,
}

impl Keyboard {
    pub(crate) fn new(settings: KeyboardSettings) -> Result<Keyboard, &'static str> {
        if settings.root > 127 {
            return Err("the root is not a MIDI note");
        }
        Ok(Keyboard {
            settings,
            held: 0,
            sustained: false,
            pitch_bend: PITCH_BEND_CENTER,
            modulation: 0,
        })
    }

    /// The note the pad at `cell` plays; `None` above the highest note.
    fn pad_note(&self, cell: Cell) -> Option<u8> {
        let note = u16::from(self.settings.root)
            + u16::from(cell.row) * ROW_INTERVAL
            + u16::from(cell.column);
        u8::try_from(note).ok().filter(|n| *n <= 127)
    }

    fn holds(&self, note: u8) -> bool {
        note <= 127 && self.held & (1 << note) != 0
    }

    fn press(&mut self, note: u8, velocity: f32, out: &mut Effects) {
        if note > 127 {
            return;
        }
        self.held |= 1 << note;
        out.midi(
            "notes",
            MidiMessage::NoteOn {
                channel: Channel::ONE,
                note,
                velocity: midi_velocity(velocity),
            },
        );
    }

    fn release(&mut self, note: u8, out: &mut Effects) {
        if !self.holds(note) {
            return;
        }
        self.held &= !(1 << note);
        out.midi(
            "notes",
            MidiMessage::NoteOff {
                channel: Channel::ONE,
                note,
                velocity: 0,
            },
        );
    }

    fn sustain(&mut self, sustained: bool, out: &mut Effects) {
        if sustained != self.sustained {
            self.sustained = sustained;
            out.midi(
                "notes",
                self.control_change(CC_SUSTAIN, if sustained { 127 } else { 0 }),
            );
        }
    }

    fn bend(&mut self, amount: f32, out: &mut Effects) {
        let message = MidiMessage::pitch_bend(Channel::ONE, amount);
        if let MidiMessage::PitchBend { value, .. } = message {
            if value != self.pitch_bend {
                self.pitch_bend = value;
                out.midi("notes", message);
            }
        }
    }

    fn modulate(&mut self, amount: f32, out: &mut Effects) {
        let value = (amount.clamp(0.0, 1.0) * 127.0).round() as u8;
        if value != self.modulation {
            self.modulation = value;
            out.midi("notes", self.control_change(CC_MODULATION, value));
        }
    }

    fn control_change(&self, controller: u8, value: u8) -> MidiMessage {
        MidiMessage::ControlChange {
            channel: Channel::ONE,
            controller,
            value,
        }
    }
}

impl Module for Keyboard {
    fn ports(&self) -> &[Port] {
        &PORTS
    }

    fn describe(&self) -> ModuleState {
        ModuleState::Keyboard(self.settings)
    }

    fn receive(&mut self, input: &str, cell: Option<Cell>, action: Action, out: &mut Effects) {
        match (input, action, cell) {
            ("keys", Action::Press { velocity }, Some(cell)) => {
                self.press(cell.column, velocity, out);
            }
            ("keys", Action::Release, Some(cell)) => self.release(cell.column, out),
            ("pads", Action::Press { velocity }, Some(cell)) => {
                if let Some(note) = self.pad_note(cell) {
                    self.press(note, velocity, out);
                }
            }
            ("pads", Action::Release, Some(cell)) => {
                if let Some(note) = self.pad_note(cell) {
                    self.release(note, out);
                }
            }
            ("pitch_bend", Action::Move { value }, _) => self.bend(value, out),
            ("modulation", Action::Move { value }, _) => self.modulate(value, out),
            ("sustain", Action::Press { .. }, _) => self.sustain(true, out),
            ("sustain", Action::Release, _) => self.sustain(false, out),
            _ => {}
        }
    }

    fn light(&self, output: &str, cell: Option<Cell>) -> Light {
        let Some(note) = cell
            .filter(|_| output == "pads")
            .and_then(|cell| self.pad_note(cell))
        else {
            return Light::OFF;
        };
        if self.holds(note) {
            Light::solid(Color::White)
        } else if note % 12 == self.settings.root % 12 {
            Light::solid(Color::Purple)
        } else {
            Light::solid(Color::Dim)
        }
    }

    fn start(&mut self, out: &mut Effects) {
        self.pitch_bend = PITCH_BEND_CENTER;
        out.midi("notes", MidiMessage::pitch_bend(Channel::ONE, 0.0));
    }

    fn take_preset(&mut self, state: &ModuleState, out: &mut Effects) -> bool {
        let ModuleState::Keyboard(settings) = state else {
            return false;
        };
        // The pads of the old root would let go of other notes.
        self.shutdown(out);
        self.settings = *settings;
        self.start(out);
        true
    }

    fn shutdown(&mut self, out: &mut Effects) {
        for note in 0..=127 {
            self.release(note, out);
        }
        self.sustain(false, out);
        self.bend(0.0, out);
        self.modulate(0.0, out);
    }
}
