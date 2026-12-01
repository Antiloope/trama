// SPDX-License-Identifier: GPL-3.0-or-later

//! `Input`: something happened on a device.

use crate::midi::Channel;
use crate::name::{DeviceId, Name};

/// A control on a device, named by what kind of control it is rather than by
/// the model it is on, so a connection works with every device of the same
/// kind.
///
/// - Grid controllers report their pads as [`Control::Pad`], the buttons
///   beside the rows as [`Control::RowButton`], and their arrow buttons as
///   `up`, `down`, `left` and `right`.
/// - Gamepads use the Xbox layout's positions: `south` (A), `east`,
///   `north`, `west`, `dpad_up`, `left_bumper`, `start`, the sticks
///   `left_stick_x` and `left_stick_y`, the triggers `left_trigger` and
///   `right_trigger`, and so on.
/// - MIDI controllers of any model report what their MIDI says: keys
///   ([`Control::Key`]), control changes ([`Control::Knob`]) and the pitch
///   bend wheel ([`Control::Bend`]), each on its channel. Notes and control
///   numbers are MIDI's own, 0 to 127.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    /// A pad on a grid, counted from the bottom-left corner, starting at 0.
    Pad { row: u8, column: u8 },
    /// The button beside row `row` of a grid, counted like pads.
    RowButton { row: u8 },
    /// A key, or a pad that sends a note: pressed with a velocity and
    /// released.
    Key { channel: Channel, note: u8 },
    /// A knob, fader, pedal or button that sends a control change. It moves
    /// from 0.0 to 1.0, and is pressed when it goes past the middle and
    /// released when it comes back, so a button or a pedal presses too.
    Knob { channel: Channel, number: u8 },
    /// A pitch bend wheel: it moves from -1.0 to 1.0, and rests at 0.0.
    Bend { channel: Channel },
    /// Any other control, by name. A button sends presses and releases; a
    /// stick (-1.0 to 1.0) or a trigger (0.0 to 1.0) sends moves, and a
    /// trigger that also clicks sends both. A control that only one model
    /// has keeps that model's label, such as `capture`.
    Named(Name),
}

impl Control {
    /// The control called `name`, for names written in the code.
    ///
    /// # Panics
    ///
    /// If `name` is not a valid [`Name`]; in a constant, that is a compile
    /// error.
    pub const fn named(name: &str) -> Control {
        match Name::new(name) {
            Some(name) => Control::Named(name),
            None => panic!("not a name"),
        }
    }

    /// The values it sends as it moves, from one end of its travel to the
    /// other: -1.0 to 1.0 for a pitch bend wheel and a stick's axis, named
    /// `…stick_x` or `…stick_y`; 0.0 to 1.0 for everything else.
    pub fn travel(&self) -> (f32, f32) {
        let bipolar = match self {
            Control::Bend { .. } => true,
            Control::Named(name) => {
                let name = name.as_str();
                name.ends_with("stick_x") || name.ends_with("stick_y")
            }
            _ => false,
        };
        if bipolar { (-1.0, 1.0) } else { (0.0, 1.0) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Pressed, with a velocity between 0.0 and 1.0 (1.0 for buttons that
    /// do not sense velocity).
    Press {
        velocity: f32,
    },
    Release,
    Move {
        value: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    pub device: DeviceId,
    pub control: Control,
    pub action: Action,
}
