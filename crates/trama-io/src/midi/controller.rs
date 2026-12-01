// SPDX-License-Identifier: GPL-3.0-or-later

//! MIDI controllers of any model: keyboards, pads that send notes, and
//! boxes of knobs, faders, pedals and buttons.
//!
//! The adapter knows no layout. It reads what the MIDI says, on whatever
//! channel it comes:
//!
//! - a note on is a [`Control::Key`] pressed with its velocity, and a note
//!   off, or a note on with velocity 0, is its release;
//! - a control change is a [`Control::Knob`] that moves from 0.0 to 1.0,
//!   pressed when it reaches 64 and released when it falls below, so a
//!   button or a pedal that sends 127 and 0 presses and releases;
//! - pitch bend is a [`Control::Bend`] from -1.0 to 1.0, 0.0 at its center.
//!
//! Everything else (clock, aftertouch, program changes, system exclusive)
//! is ignored. It never sends anything back: a controller has no lights.

use midir::MidiInputConnection;
use trama_protocol::midi::{PITCH_BEND_CENTER, PITCH_BEND_MAX};
use trama_protocol::{Action, Channel, Control, DeviceId, Input, MidiMessage};

use crate::error::Result;

/// The control change value from which a knob counts as pressed.
const PRESSED_FROM: u8 = 64;

/// Turns a controller's MIDI into controls. It remembers which knobs are
/// pressed, so each press and release is said once.
#[derive(Clone, Debug, Default)]
pub struct Translator {
    /// For each channel, a bit per control number.
    pressed: [u128; 16],
}

impl Translator {
    pub fn new() -> Translator {
        Translator::default()
    }

    /// Passes `out` every control and what it did, for every message in
    /// `bytes`. A knob's press or release comes before its move.
    pub fn translate(&mut self, bytes: &[u8], mut out: impl FnMut(Control, Action)) {
        for message in MidiMessage::parse_all(bytes) {
            match message {
                MidiMessage::NoteOn {
                    channel,
                    note,
                    velocity,
                } => out(
                    Control::Key { channel, note },
                    Action::Press {
                        velocity: f32::from(velocity) / 127.0,
                    },
                ),
                MidiMessage::NoteOff { channel, note, .. } => {
                    out(Control::Key { channel, note }, Action::Release);
                }
                MidiMessage::ControlChange {
                    channel,
                    controller,
                    value,
                } => {
                    let knob = Control::Knob {
                        channel,
                        number: controller,
                    };
                    if let Some(action) = self.press(channel, controller, value) {
                        out(knob, action);
                    }
                    out(
                        knob,
                        Action::Move {
                            value: f32::from(value) / 127.0,
                        },
                    );
                }
                MidiMessage::PitchBend { channel, value } => out(
                    Control::Bend { channel },
                    Action::Move {
                        value: bend_amount(value),
                    },
                ),
                MidiMessage::Clock
                | MidiMessage::Start
                | MidiMessage::Continue
                | MidiMessage::Stop => {}
            }
        }
    }

    /// The press or release a knob's new `value` makes, if it makes one.
    fn press(&mut self, channel: Channel, number: u8, value: u8) -> Option<Action> {
        let bits = &mut self.pressed[usize::from(channel.index())];
        let bit = 1u128 << number;
        let was = *bits & bit != 0;
        let is = value >= PRESSED_FROM;
        if is {
            *bits |= bit;
        } else {
            *bits &= !bit;
        }
        match (was, is) {
            (false, true) => Some(Action::Press { velocity: 1.0 }),
            (true, false) => Some(Action::Release),
            _ => None,
        }
    }
}

/// A pitch bend value as an amount from -1.0 to 1.0, the inverse of
/// [`MidiMessage::pitch_bend`].
fn bend_amount(value: u16) -> f32 {
    let offset = f32::from(value.min(PITCH_BEND_MAX)) - f32::from(PITCH_BEND_CENTER);
    if offset >= 0.0 {
        offset / f32::from(PITCH_BEND_MAX - PITCH_BEND_CENTER)
    } else {
        offset / f32::from(PITCH_BEND_CENTER)
    }
}

/// A MIDI controller, read on a thread of the MIDI library.
pub struct MidiController {
    _input: MidiInputConnection<()>,
    port: String,
}

impl MidiController {
    /// Connects to the input port called `port`, or else the first whose
    /// name contains it (ignoring case), and passes `on_input` every
    /// control of it that moves, as an [`Input`] from `device`.
    pub fn connect<F>(device: DeviceId, port: &str, mut on_input: F) -> Result<MidiController>
    where
        F: FnMut(Input) + Send + 'static,
    {
        let mut translator = Translator::new();
        let (input, port) = super::connect_input(port, move |bytes| {
            translator.translate(bytes, |control, action| {
                on_input(Input {
                    device,
                    control,
                    action,
                });
            });
        })?;
        Ok(MidiController {
            _input: input,
            port,
        })
    }

    /// The full name of the port it is connected to.
    pub fn port(&self) -> &str {
        &self.port
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CH1: Channel = Channel::ONE;

    fn read(translator: &mut Translator, bytes: &[u8]) -> Vec<(Control, Action)> {
        let mut read = Vec::new();
        translator.translate(bytes, |control, action| read.push((control, action)));
        read
    }

    fn key(note: u8) -> Control {
        Control::Key { channel: CH1, note }
    }

    fn knob(number: u8) -> Control {
        Control::Knob {
            channel: CH1,
            number,
        }
    }

    #[test]
    fn notes_are_keys_pressed_with_their_velocity() {
        let mut translator = Translator::new();
        assert_eq!(
            read(&mut translator, &[0x90, 60, 127]),
            [(key(60), Action::Press { velocity: 1.0 })]
        );
        assert_eq!(
            read(&mut translator, &[0x80, 60, 64]),
            [(key(60), Action::Release)]
        );
        assert_eq!(
            read(&mut translator, &[0x90, 60, 0]),
            [(key(60), Action::Release)],
            "a note on with velocity 0 is a release"
        );
        let channel = Channel::from_number(10).unwrap();
        assert_eq!(
            read(&mut translator, &[0x99, 36, 0]),
            [(Control::Key { channel, note: 36 }, Action::Release)],
            "each key is on its channel"
        );
    }

    #[test]
    fn control_changes_are_knobs_that_press_past_the_middle() {
        let mut translator = Translator::new();
        assert_eq!(
            read(&mut translator, &[0xB0, 74, 0]),
            [(knob(74), Action::Move { value: 0.0 })]
        );
        assert_eq!(
            read(&mut translator, &[0xB0, 74, 63]),
            [(
                knob(74),
                Action::Move {
                    value: 63.0 / 127.0
                }
            )]
        );
        assert_eq!(
            read(&mut translator, &[0xB0, 74, 64]),
            [
                (knob(74), Action::Press { velocity: 1.0 }),
                (
                    knob(74),
                    Action::Move {
                        value: 64.0 / 127.0
                    }
                )
            ]
        );
        assert_eq!(
            read(&mut translator, &[0xB0, 74, 127]),
            [(knob(74), Action::Move { value: 1.0 })],
            "pressed once"
        );
        assert_eq!(
            read(&mut translator, &[0xB0, 74, 10]),
            [
                (knob(74), Action::Release),
                (
                    knob(74),
                    Action::Move {
                        value: 10.0 / 127.0
                    }
                )
            ]
        );
    }

    #[test]
    fn a_pedal_presses_and_releases() {
        let mut translator = Translator::new();
        let actions = |bytes: &[u8], translator: &mut Translator| {
            read(translator, bytes)
                .into_iter()
                .map(|(_, action)| action)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            actions(&[0xB0, 64, 127], &mut translator),
            [Action::Press { velocity: 1.0 }, Action::Move { value: 1.0 }]
        );
        assert_eq!(
            actions(&[0xB0, 64, 0], &mut translator),
            [Action::Release, Action::Move { value: 0.0 }]
        );
        assert_eq!(
            actions(&[0xB1, 64, 127], &mut translator),
            [Action::Press { velocity: 1.0 }, Action::Move { value: 1.0 }],
            "the same number on another channel is another knob"
        );
    }

    #[test]
    fn the_pitch_bend_wheel_rests_at_zero() {
        let mut translator = Translator::new();
        let bend = |bytes: &[u8], translator: &mut Translator| match read(translator, bytes)[..] {
            [(Control::Bend { channel }, Action::Move { value })] if channel == CH1 => value,
            _ => panic!("a bend"),
        };
        assert_eq!(bend(&[0xE0, 0x00, 0x40], &mut translator), 0.0);
        assert_eq!(bend(&[0xE0, 0x7F, 0x7F], &mut translator), 1.0);
        assert_eq!(bend(&[0xE0, 0x00, 0x00], &mut translator), -1.0);
        for amount in [-0.5, 0.25, 0.75] {
            let message = MidiMessage::pitch_bend(CH1, amount);
            let value = bend(message.encode().as_bytes(), &mut translator);
            assert!((value - amount).abs() < 0.001, "{amount}: {value}");
        }
    }

    #[test]
    fn every_message_of_a_packet_is_read() {
        let mut translator = Translator::new();
        assert_eq!(
            read(&mut translator, &[0xB0, 1, 20, 0xB0, 1, 21, 0x90, 62, 127]),
            [
                (
                    knob(1),
                    Action::Move {
                        value: 20.0 / 127.0
                    }
                ),
                (
                    knob(1),
                    Action::Move {
                        value: 21.0 / 127.0
                    }
                ),
                (key(62), Action::Press { velocity: 1.0 })
            ]
        );
    }

    #[test]
    fn what_a_controller_does_not_play_is_ignored() {
        let mut translator = Translator::new();
        for bytes in [
            &[0xF8][..],
            &[0xFA],
            &[0xFE],
            &[0xC0, 5],
            &[0xD0, 40],
            &[0xA0, 60, 40],
            &[0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7],
        ] {
            assert_eq!(read(&mut translator, bytes), [], "{bytes:02X?}");
        }
    }
}
