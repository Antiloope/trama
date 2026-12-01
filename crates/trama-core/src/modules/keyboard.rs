// SPDX-License-Identifier: GPL-3.0-or-later

//! A keyboard: the keys connected to it played as notes on a MIDI channel,
//! the moment they are pressed and released.
//!
//! Inputs:
//!
//! - `keys`, shaped like a keyboard: each key reaches the cell of its own
//!   note and plays that note, with its velocity, until it is released;
//! - `pitch_bend` (-1.0 to 1.0) and `modulation` (0.0 to 1.0), as the
//!   wheels of a keyboard;
//! - `sustain`: held, it holds the notes, as a sustain pedal does.
//!
//! Output: `notes`. Nothing waits for the beat, so it has no engine half;
//! it lets go of every note it holds when it is removed or Trama stops.

use trama_protocol::midi::{CC_MODULATION, PITCH_BEND_CENTER};
use trama_protocol::{Action, Cell, Channel, MidiMessage};

use crate::module::{Effects, Module, Port, PortKind};
use crate::modules::ModuleState;
use crate::modules::step_sequencer::midi_velocity;
use crate::patch::Curve;

/// The control change of the sustain pedal.
const CC_SUSTAIN: u8 = 64;

const PORTS: [Port; 5] = [
    Port::input("keys", PortKind::Control, true).keyboard(),
    Port::input("pitch_bend", PortKind::Control, true).ranged(-1.0, 1.0, Curve::Linear),
    Port::input("modulation", PortKind::Control, true).ranged(0.0, 1.0, Curve::Linear),
    Port::input("sustain", PortKind::Control, true),
    Port::output("notes", PortKind::Notes),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyboardSettings {
    pub channel: Channel,
}

impl Default for KeyboardSettings {
    fn default() -> KeyboardSettings {
        KeyboardSettings {
            channel: Channel::ONE,
        }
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
    pub(crate) fn new(settings: KeyboardSettings) -> Keyboard {
        Keyboard {
            settings,
            held: 0,
            sustained: false,
            pitch_bend: PITCH_BEND_CENTER,
            modulation: 0,
        }
    }

    fn press(&mut self, note: u8, velocity: f32, out: &mut Effects) {
        if note > 127 {
            return;
        }
        self.held |= 1 << note;
        out.midi(
            "notes",
            MidiMessage::NoteOn {
                channel: self.settings.channel,
                note,
                velocity: midi_velocity(velocity),
            },
        );
    }

    fn release(&mut self, note: u8, out: &mut Effects) {
        if note > 127 || self.held & (1 << note) == 0 {
            return;
        }
        self.held &= !(1 << note);
        out.midi(
            "notes",
            MidiMessage::NoteOff {
                channel: self.settings.channel,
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
        let message = MidiMessage::pitch_bend(self.settings.channel, amount);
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
            channel: self.settings.channel,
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
            ("pitch_bend", Action::Move { value }, _) => self.bend(value, out),
            ("modulation", Action::Move { value }, _) => self.modulate(value, out),
            ("sustain", Action::Press { .. }, _) => self.sustain(true, out),
            ("sustain", Action::Release, _) => self.sustain(false, out),
            _ => {}
        }
    }

    fn start(&mut self, out: &mut Effects) {
        self.pitch_bend = PITCH_BEND_CENTER;
        out.midi("notes", MidiMessage::pitch_bend(self.settings.channel, 0.0));
    }

    fn take_preset(&mut self, state: &ModuleState, out: &mut Effects) -> bool {
        let ModuleState::Keyboard(settings) = state else {
            return false;
        };
        // What sounds on the old channel would never be let go.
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
