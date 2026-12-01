// SPDX-License-Identifier: GPL-3.0-or-later

//! The kinds of device the patch knows, and what each offers to
//! connections. A kind is never a model: every grid offers pads, whatever
//! its maker.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    /// Pads in rows and columns, buttons beside the rows, a few buttons by
    /// name, and a light on each of them.
    Grid,
    /// Buttons, sticks and triggers by name, without lights.
    Gamepad,
    /// A MIDI input that plays notes and follows MIDI clock.
    MidiSynth,
    /// Keys, knobs and a pitch bend wheel that send MIDI, of any model,
    /// without lights.
    MidiController,
}

impl DeviceKind {
    pub const ALL: [DeviceKind; 4] = [
        DeviceKind::Grid,
        DeviceKind::Gamepad,
        DeviceKind::MidiSynth,
        DeviceKind::MidiController,
    ];

    /// As project files and commands write it.
    pub fn name(self) -> &'static str {
        match self {
            DeviceKind::Grid => "grid",
            DeviceKind::Gamepad => "gamepad",
            DeviceKind::MidiSynth => "midi-synth",
            DeviceKind::MidiController => "midi-controller",
        }
    }

    pub fn from_name(name: &str) -> Option<DeviceKind> {
        DeviceKind::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// Pads and the buttons beside its rows.
    pub fn has_pads(self) -> bool {
        self == DeviceKind::Grid
    }

    /// Controls called by a name, such as `south` or `up`.
    pub fn has_named_controls(self) -> bool {
        matches!(self, DeviceKind::Grid | DeviceKind::Gamepad)
    }

    /// Keys, knobs and pitch bend wheels, by their MIDI channel and number.
    pub fn has_midi_controls(self) -> bool {
        self == DeviceKind::MidiController
    }

    pub fn has_lights(self) -> bool {
        self == DeviceKind::Grid
    }

    pub fn has_midi_input(self) -> bool {
        self == DeviceKind::MidiSynth
    }
}

impl fmt::Display for DeviceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
