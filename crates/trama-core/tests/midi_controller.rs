// SPDX-License-Identifier: GPL-3.0-or-later

//! A MIDI controller's keys, knobs and pitch bend wheel, connected to the
//! inputs of modules, and a keyboard module that plays its keys as notes.

use trama_core::modules::gain::GainSettings;
use trama_core::modules::keyboard::KeyboardSettings;
use trama_core::modules::looper::LooperSettings;
use trama_core::modules::step_sequencer::StepSequencerSettings;
use trama_core::{
    Connection, Core, DeviceKind, Keys, MAIN_CLOCK, ModuleSettings, Output, PatchError, Point,
    Transform, Zone,
};
use trama_protocol::{
    Action, Channel, Color, Control, DeviceId, EngineCommand, Input, Light, MidiMessage, ModuleId,
    Notification,
};

fn device(name: &str) -> DeviceId {
    DeviceId::new(name).unwrap()
}

fn module(name: &str) -> ModuleId {
    ModuleId::new(name).unwrap()
}

fn channel(number: u8) -> Channel {
    Channel::from_number(number).unwrap()
}

fn key(note: u8) -> Control {
    Control::Key {
        channel: Channel::ONE,
        note,
    }
}

fn knob(number: u8) -> Control {
    Control::Knob {
        channel: Channel::ONE,
        number,
    }
}

const BEND: Control = Control::Bend {
    channel: Channel::ONE,
};

fn on_keys(control: Control) -> Point {
    Point::control(device("keys"), control)
}

fn keys(first: u8, last: u8) -> Point {
    Point::Keys {
        device: device("keys"),
        keys: Keys {
            channel: Channel::ONE,
            first,
            last,
        },
    }
}

fn input(control: Control, action: Action) -> Input {
    Input {
        device: device("keys"),
        control,
        action,
    }
}

fn press(control: Control) -> Input {
    input(control, Action::Press { velocity: 1.0 })
}

fn release(control: Control) -> Input {
    input(control, Action::Release)
}

fn turn(control: Control, value: f32) -> Input {
    input(control, Action::Move { value })
}

/// Devices `keys` (a MIDI controller), `pads` (a grid) and `synth` and
/// `lead` (MIDI synths), started.
fn core() -> Core {
    let mut core = Core::new(120.0);
    for (name, kind) in [
        ("keys", DeviceKind::MidiController),
        ("pads", DeviceKind::Grid),
        ("synth", DeviceKind::MidiSynth),
        ("lead", DeviceKind::MidiSynth),
    ] {
        core.add_device(device(name), kind).unwrap();
    }
    core.start();
    core
}

fn connect(core: &mut Core, from: Point, to: Point) {
    core.connect(Connection::new(from, to)).unwrap();
}

fn engine_commands(out: &[Output]) -> Vec<EngineCommand> {
    out.iter()
        .filter_map(|o| match o {
            Output::Engine(command) => Some(*command),
            Output::Notify(_) => None,
        })
        .collect()
}

fn midi(out: &[Output]) -> Vec<(DeviceId, MidiMessage)> {
    out.iter()
        .filter_map(|o| match o {
            Output::Notify(Notification::Midi { device, message }) => Some((*device, *message)),
            _ => None,
        })
        .collect()
}

/// The steps a sequencer announces, with the pitch each now plays.
fn steps(out: &[Output]) -> Vec<(u8, Option<u8>)> {
    out.iter()
        .filter_map(|o| match o {
            Output::Notify(Notification::Step { step, note, .. }) => {
                Some((*step, note.map(|n| n.pitch)))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn keys_knobs_and_the_wheel_reach_any_control_input() {
    let mut core = core();
    let seq = module("seq");
    let monitor = module("monitor");
    core.add_module(
        seq,
        ModuleSettings::StepSequencer(StepSequencerSettings::default()),
    )
    .unwrap();
    core.add_module(monitor, ModuleSettings::Gain(GainSettings::default()))
        .unwrap();
    connect(
        &mut core,
        Point::module(seq, "notes"),
        Point::Midi(device("synth")),
    );
    connect(
        &mut core,
        on_keys(key(36)),
        Point::module(MAIN_CLOCK, "play"),
    );
    core.connect(
        Connection::new(on_keys(knob(74)), Point::module(MAIN_CLOCK, "tempo"))
            .with(Transform::linear((0.0, 1.0), (60.0, 180.0))),
    )
    .unwrap();
    connect(&mut core, on_keys(BEND), Point::module(seq, "pitch_bend"));
    connect(
        &mut core,
        on_keys(knob(1)),
        Point::module(seq, "modulation"),
    );
    connect(&mut core, on_keys(knob(64)), Point::module(monitor, "mute"));

    assert_eq!(
        engine_commands(&core.handle_input(&press(key(36)))),
        [EngineCommand::Play { clock: MAIN_CLOCK }]
    );
    assert_eq!(engine_commands(&core.handle_input(&release(key(36)))), []);
    assert_eq!(
        engine_commands(&core.handle_input(&turn(knob(74), 0.25))),
        [EngineCommand::SetTempo {
            clock: MAIN_CLOCK,
            bpm: 90.0
        }]
    );
    assert_eq!(
        midi(&core.handle_input(&turn(BEND, -1.0))),
        [(device("synth"), MidiMessage::pitch_bend(Channel::ONE, -1.0))]
    );
    assert_eq!(
        midi(&core.handle_input(&turn(knob(1), 1.0))),
        [(
            device("synth"),
            MidiMessage::ControlChange {
                channel: Channel::ONE,
                controller: 1,
                value: 127
            }
        )]
    );
    let node = core.node(monitor).unwrap();
    assert_eq!(
        engine_commands(&core.handle_input(&press(knob(64)))),
        [EngineCommand::SetMuted { node, muted: true }],
        "a pedal presses"
    );
    let other_channel = Control::Key {
        channel: channel(2),
        note: 36,
    };
    assert_eq!(core.handle_input(&press(other_channel)), []);
}

#[test]
fn a_range_of_keys_meets_a_row_or_a_column_from_its_lowest_key() {
    let mut core = core();
    let row = module("row");
    let column = module("column");
    for (id, rows, steps) in [(row, 1, 8), (column, 8, 1)] {
        core.add_module(
            id,
            ModuleSettings::StepSequencer(StepSequencerSettings {
                rows,
                steps,
                ..StepSequencerSettings::default()
            }),
        )
        .unwrap();
    }
    connect(&mut core, keys(48, 55), Point::module(row, "grid"));
    connect(&mut core, keys(60, 67), Point::module(column, "grid"));

    // A row: each key is a step, with the root, C2.
    assert_eq!(steps(&core.handle_input(&press(key(50)))), [(2, Some(36))]);
    // A column: each key is a scale degree of C2 minor on the one step.
    assert_eq!(steps(&core.handle_input(&press(key(62)))), [(0, Some(39))]);
    assert_eq!(
        steps(&core.handle_input(&press(key(56)))),
        [],
        "out of range"
    );

    let looper = module("looper");
    core.add_module(looper, ModuleSettings::Looper(LooperSettings::default()))
        .unwrap();
    for input in ["scenes", "stop"] {
        connect(&mut core, keys(36, 43), Point::module(looper, input));
    }
}

#[test]
fn keys_meet_a_keyboard_a_row_or_a_column_and_nothing_else() {
    let mut core = core();
    let seq = module("seq");
    let kb = module("kb");
    core.add_module(
        seq,
        ModuleSettings::StepSequencer(StepSequencerSettings::default()),
    )
    .unwrap();
    core.add_module(kb, ModuleSettings::Keyboard(KeyboardSettings::default()))
        .unwrap();
    let cannot = |from: Point, to: Point| {
        Err(PatchError::CannotConnect {
            from: Box::new(from),
            to: Box::new(to),
        })
    };
    let grid = Point::module(seq, "grid");
    let play = Point::module(MAIN_CLOCK, "play");
    let kb_keys = Point::module(kb, "keys");
    let pads = Point::Pads {
        device: device("pads"),
        zone: Zone {
            row: 0,
            column: 0,
            rows: 1,
            columns: 8,
        },
    };
    for (from, to) in [
        (keys(36, 43), grid),
        (keys(36, 43), play),
        (on_keys(key(36)), grid),
        (on_keys(key(36)), kb_keys),
        (pads, kb_keys),
    ] {
        assert_eq!(core.connect(Connection::new(from, to)), cannot(from, to));
    }
    let lacks = |device: &str, kind, lacking| {
        Err(PatchError::Lacks {
            device: self::device(device),
            kind,
            lacking,
        })
    };
    assert_eq!(
        core.connect(Connection::new(on_keys(Control::named("south")), play)),
        lacks("keys", DeviceKind::MidiController, "controls by name")
    );
    assert_eq!(
        core.connect(Connection::new(
            Point::control(device("pads"), key(36)),
            play
        )),
        lacks("pads", DeviceKind::Grid, "keys")
    );
    assert_eq!(
        core.connect(Connection::new(
            Point::control(device("pads"), BEND),
            Point::module(seq, "pitch_bend")
        )),
        lacks("pads", DeviceKind::Grid, "pitch bend wheel")
    );
    assert_eq!(
        core.connect(Connection::new(
            Point::module(MAIN_CLOCK, "play"),
            on_keys(key(36))
        )),
        lacks("keys", DeviceKind::MidiController, "lights"),
        "a MIDI controller is never lit"
    );
    assert_eq!(
        core.connect(Connection::new(keys(43, 36), kb_keys)),
        Err(PatchError::InvalidZone)
    );
}

#[test]
fn a_keyboard_plays_a_zone_of_pads_a_fourth_up_each_row() {
    let mut core = core();
    let kb = module("kb");
    core.add_module(kb, ModuleSettings::Keyboard(KeyboardSettings { root: 36 }))
        .unwrap();
    let zone = Point::Pads {
        device: device("pads"),
        zone: Zone {
            row: 4,
            column: 0,
            rows: 4,
            columns: 8,
        },
    };
    connect(&mut core, zone, Point::module(kb, "pads"));
    connect(&mut core, Point::module(kb, "pads"), zone);
    connect(
        &mut core,
        Point::module(kb, "notes"),
        Point::Midi(device("synth")),
    );
    let pad = |row, column, action| Input {
        device: device("pads"),
        control: Control::Pad { row, column },
        action,
    };
    let lit = |out: &[Output]| -> Vec<(Control, Light)> {
        out.iter()
            .filter_map(|o| match o {
                Output::Notify(Notification::Light { control, light, .. }) => {
                    Some((*control, *light))
                }
                _ => None,
            })
            .collect()
    };

    // The zone's bottom-left pad is its row 4; two rows up and three
    // columns right is 36 + 2 × 5 + 3.
    let out = core.handle_input(&pad(6, 3, Action::Press { velocity: 1.0 }));
    assert_eq!(
        midi(&out),
        [(
            device("synth"),
            MidiMessage::NoteOn {
                channel: Channel::ONE,
                note: 49,
                velocity: 127
            }
        )]
    );
    assert_eq!(
        lit(&out),
        [(
            Control::Pad { row: 6, column: 3 },
            Light::solid(Color::White)
        )]
    );
    let out = core.handle_input(&pad(6, 3, Action::Release));
    assert_eq!(
        midi(&out),
        [(
            device("synth"),
            MidiMessage::NoteOff {
                channel: Channel::ONE,
                note: 49,
                velocity: 0
            }
        )]
    );
    assert_eq!(
        lit(&out),
        [(Control::Pad { row: 6, column: 3 }, Light::solid(Color::Dim))]
    );
    assert!(
        midi(&core.handle_input(&pad(3, 0, Action::Press { velocity: 1.0 }))).is_empty(),
        "a pad below the zone plays nothing"
    );
}

#[test]
fn a_keyboard_plays_its_keys_as_notes_on_channel_1() {
    let mut core = core();
    let kb = module("kb");
    core.add_module(kb, ModuleSettings::Keyboard(KeyboardSettings::default()))
        .unwrap();
    connect(&mut core, keys(0, 127), Point::module(kb, "keys"));
    connect(&mut core, on_keys(knob(64)), Point::module(kb, "sustain"));
    connect(&mut core, on_keys(BEND), Point::module(kb, "pitch_bend"));
    connect(
        &mut core,
        Point::module(kb, "notes"),
        Point::Midi(device("synth")),
    );
    let to_synth = |message| [(device("synth"), message)];
    let ch1 = Channel::ONE;

    assert_eq!(
        midi(&core.handle_input(&input(key(60), Action::Press { velocity: 0.5 }))),
        to_synth(MidiMessage::NoteOn {
            channel: ch1,
            note: 60,
            velocity: 64
        })
    );
    assert_eq!(
        midi(&core.handle_input(&press(knob(64)))),
        to_synth(MidiMessage::ControlChange {
            channel: ch1,
            controller: 64,
            value: 127
        })
    );
    assert_eq!(
        midi(&core.handle_input(&turn(BEND, 1.0))),
        to_synth(MidiMessage::pitch_bend(ch1, 1.0))
    );
    assert_eq!(
        midi(&core.handle_input(&release(key(60)))),
        to_synth(MidiMessage::NoteOff {
            channel: ch1,
            note: 60,
            velocity: 0
        })
    );
    assert_eq!(
        midi(&core.handle_input(&release(key(61)))),
        [],
        "a key it never pressed"
    );

    core.handle_input(&press(key(64)));
    let out = core.remove_module(kb).unwrap();
    assert_eq!(
        midi(&out),
        [
            (
                device("synth"),
                MidiMessage::NoteOff {
                    channel: ch1,
                    note: 64,
                    velocity: 0
                }
            ),
            (
                device("synth"),
                MidiMessage::ControlChange {
                    channel: ch1,
                    controller: 64,
                    value: 0
                }
            ),
            (device("synth"), MidiMessage::pitch_bend(ch1, 0.0)),
        ],
        "it leaves nothing hanging"
    );
}

#[test]
fn a_keyboard_split_in_two_plays_each_key_as_its_own_note() {
    let mut core = core();
    for (name, first, last, synth) in [("low", 0, 59, "synth"), ("high", 60, 127, "lead")] {
        let kb = module(name);
        core.add_module(kb, ModuleSettings::Keyboard(KeyboardSettings::default()))
            .unwrap();
        connect(&mut core, keys(first, last), Point::module(kb, "keys"));
        connect(
            &mut core,
            Point::module(kb, "notes"),
            Point::Midi(device(synth)),
        );
    }
    assert_eq!(
        midi(&core.handle_input(&press(key(48)))),
        [(
            device("synth"),
            MidiMessage::NoteOn {
                channel: channel(1),
                note: 48,
                velocity: 127
            }
        )]
    );
    assert_eq!(
        midi(&core.handle_input(&press(key(72)))),
        [(
            device("lead"),
            MidiMessage::NoteOn {
                channel: channel(1),
                note: 72,
                velocity: 127
            }
        )]
    );
}
