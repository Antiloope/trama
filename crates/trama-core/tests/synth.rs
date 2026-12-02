// SPDX-License-Identifier: GPL-3.0-or-later

//! The synth module: sequencers and keyboards play it through connections
//! between modules, controls move its settings over their whole travel,
//! and its engine half is a node of the audio graph.

use trama_core::modules::gain::GainSettings;
use trama_core::modules::keyboard::KeyboardSettings;
use trama_core::modules::step_sequencer::StepSequencerSettings;
use trama_core::{
    Connection, Core, DeviceKind, Keys, MAIN_CLOCK, ModuleSettings, ModuleState, Output,
    PatchError, Point, Transform,
};
use trama_protocol::midi::CC_ALL_NOTES_OFF;
use trama_protocol::{
    Action, Channel, Command, Control, DeviceId, EngineCommand, Input, MidiMessage, ModuleId,
    NodeKind, SynthParam, SynthSettings, Waveform,
};

fn device(name: &str) -> DeviceId {
    DeviceId::new(name).unwrap()
}

fn module(name: &str) -> ModuleId {
    ModuleId::new(name).unwrap()
}

fn knob(number: u8) -> Control {
    Control::Knob {
        channel: Channel::ONE,
        number,
    }
}

fn turn(device_name: &str, control: Control, value: f32) -> Input {
    Input {
        device: device(device_name),
        control,
        action: Action::Move { value },
    }
}

fn engine_commands(out: &[Output]) -> Vec<EngineCommand> {
    out.iter()
        .filter_map(|o| match o {
            Output::Engine(command) => Some(*command),
            Output::Notify(_) => None,
        })
        .collect()
}

/// A synth `bass`, played by a sequencer `seq` on the main clock and a
/// keyboard `kb` on the keys of a MIDI controller, into both sides of the
/// sound card; knobs and a gamepad to move things.
fn core() -> Core {
    let mut core = Core::new(120.0);
    core.add_device(device("keys"), DeviceKind::MidiController)
        .unwrap();
    core.add_device(device("joy"), DeviceKind::Gamepad).unwrap();
    core.add_module(
        module("bass"),
        ModuleSettings::Synth(SynthSettings::default()),
    )
    .unwrap();
    core.add_module(
        module("seq"),
        ModuleSettings::StepSequencer(StepSequencerSettings::default()),
    )
    .unwrap();
    core.add_module(
        module("kb"),
        ModuleSettings::Keyboard(KeyboardSettings::default()),
    )
    .unwrap();
    for (from, to) in [
        (
            Point::module(MAIN_CLOCK, "clock"),
            Point::module(module("seq"), "clock"),
        ),
        (
            Point::module(module("seq"), "notes"),
            Point::module(module("bass"), "notes"),
        ),
        (
            Point::module(module("kb"), "notes"),
            Point::module(module("bass"), "notes"),
        ),
        (Point::module(module("bass"), "out"), Point::AudioOut(0)),
        (Point::module(module("bass"), "out"), Point::AudioOut(1)),
        (
            Point::Keys {
                device: device("keys"),
                keys: Keys {
                    channel: Channel::ONE,
                    first: 0,
                    last: 127,
                },
            },
            Point::module(module("kb"), "keys"),
        ),
    ] {
        core.connect(Connection::new(from, to)).unwrap();
    }
    core
}

fn cutoff_of(out: &[Output]) -> f32 {
    match engine_commands(out)[..] {
        [
            EngineCommand::SetSynth {
                param: SynthParam::Cutoff,
                value,
                ..
            },
        ] => value,
        _ => panic!("one cutoff, got {out:?}"),
    }
}

#[test]
fn its_engine_half_is_a_synth_node_played_by_the_sequencer() {
    let mut core = core();
    let node = core.node(module("bass")).unwrap();
    let patch = core.take_engine_patch().unwrap();
    assert!(
        patch
            .graph
            .nodes
            .iter()
            .any(|n| n.id == node && n.kind == NodeKind::Synth(SynthSettings::default()))
    );
    assert_eq!(patch.graph.cables.len(), 2, "out to both sides");
    assert_eq!(patch.step_players[0].nodes, vec![node]);
    assert!(patch.step_players[0].midi_to.is_empty());
}

#[test]
fn notes_go_from_module_to_module_only_into_notes() {
    let mut core = core();
    assert!(matches!(
        core.connect(Connection::new(
            Point::module(module("seq"), "notes"),
            Point::module(module("bass"), "cutoff"),
        )),
        Err(PatchError::CannotConnect { .. })
    ));
    core.add_module(
        module("level"),
        ModuleSettings::Gain(GainSettings::default()),
    )
    .unwrap();
    assert!(matches!(
        core.connect(Connection::new(
            Point::module(module("seq"), "notes"),
            Point::module(module("level"), "in"),
        )),
        Err(PatchError::CannotConnect { .. })
    ));
    assert!(matches!(
        core.connect(Connection::new(
            Point::module(module("bass"), "out"),
            Point::module(module("bass"), "notes"),
        )),
        Err(PatchError::CannotConnect { .. })
    ));
}

#[test]
fn keys_play_the_synth_at_once() {
    let mut core = core();
    let node = core.node(module("bass")).unwrap();
    // A knob on one of its settings plays nothing on it.
    core.connect(Connection::new(
        Point::control(device("keys"), knob(74)),
        Point::module(module("bass"), "cutoff"),
    ))
    .unwrap();
    core.start();
    let out = core.handle_input(&Input {
        device: device("keys"),
        control: Control::Key {
            channel: Channel::ONE,
            note: 60,
        },
        action: Action::Press { velocity: 1.0 },
    });
    assert_eq!(
        engine_commands(&out),
        [EngineCommand::PlayMidi {
            node,
            message: MidiMessage::NoteOn {
                channel: Channel::ONE,
                note: 60,
                velocity: 127,
            },
        }]
    );
}

#[test]
fn a_knob_covers_the_cutoff_along_a_curve_of_pitch() {
    let mut core = core();
    core.connect(Connection::new(
        Point::control(device("keys"), knob(74)),
        Point::module(module("bass"), "cutoff"),
    ))
    .unwrap();
    let mut at = |value| cutoff_of(&core.handle_input(&turn("keys", knob(74), value)));
    assert_eq!(at(0.0), 20.0);
    assert!((at(1.0) - 20_000.0).abs() < 1.0);
    // Halfway is the middle in octaves, not in hertz.
    assert!((at(0.5) - 632.5).abs() < 1.0);
}

#[test]
fn a_map_takes_the_place_of_the_inputs_own_range() {
    let mut core = core();
    core.connect(
        Connection::new(
            Point::control(device("keys"), knob(74)),
            Point::module(module("bass"), "cutoff"),
        )
        .with(Transform::linear((0.0, 1.0), (100.0, 200.0))),
    )
    .unwrap();
    let out = core.handle_input(&turn("keys", knob(74), 0.5));
    assert_eq!(cutoff_of(&out), 150.0);
}

#[test]
fn a_stick_covers_an_input_from_end_to_end() {
    let mut core = core();
    let stick = Control::named("left_stick_y");
    core.connect(Connection::new(
        Point::control(device("joy"), stick),
        Point::module(module("bass"), "detune"),
    ))
    .unwrap();
    let detune = |out: &[Output]| match engine_commands(out)[..] {
        [EngineCommand::SetSynth { value, .. }] => value,
        _ => panic!("{out:?}"),
    };
    assert_eq!(detune(&core.handle_input(&turn("joy", stick, -1.0))), -12.0);
    assert_eq!(detune(&core.handle_input(&turn("joy", stick, 0.0))), 0.0);
    assert_eq!(detune(&core.handle_input(&turn("joy", stick, 1.0))), 12.0);
}

#[test]
fn a_knob_covers_a_tempo_and_a_level_too() {
    let mut core = core();
    core.add_module(
        module("level"),
        ModuleSettings::Gain(GainSettings::default()),
    )
    .unwrap();
    for (number, to) in [
        (1, Point::module(MAIN_CLOCK, "tempo")),
        (2, Point::module(module("level"), "level")),
    ] {
        core.connect(Connection::new(
            Point::control(device("keys"), knob(number)),
            to,
        ))
        .unwrap();
    }
    let out = core.handle_input(&turn("keys", knob(1), 0.5));
    assert!(
        engine_commands(&out).is_empty(),
        "halfway is 120 BPM, where it was: {out:?}"
    );
    let out = core.handle_input(&turn("keys", knob(1), 1.0));
    assert!(engine_commands(&out).contains(&EngineCommand::SetTempo {
        clock: MAIN_CLOCK,
        bpm: 180.0
    }));
    let out = core.handle_input(&turn("keys", knob(2), 0.0));
    let [EngineCommand::SetGain { gain, .. }] = engine_commands(&out)[..] else {
        panic!("{out:?}");
    };
    assert!((gain - 0.001).abs() < 1e-4, "-60 dB is {gain}");
}

#[test]
fn a_value_set_from_a_command_is_in_the_inputs_own_unit() {
    let mut core = core();
    let out = core.handle_command(Command {
        module: module("bass"),
        input: "cutoff",
        cell: None,
        action: Action::Move { value: 800.0 },
    });
    assert_eq!(cutoff_of(&out), 800.0);
    // Kept within its limits.
    let out = core.handle_command(Command {
        module: module("bass"),
        input: "cutoff",
        cell: None,
        action: Action::Move { value: 1e9 },
    });
    assert_eq!(cutoff_of(&out), 20_000.0);
    let Some(ModuleState::Synth(settings)) = core.module_state(module("bass")) else {
        panic!("a synth");
    };
    assert_eq!(settings.cutoff, 20_000.0);
}

#[test]
fn a_press_moves_a_choice_to_its_next_option() {
    let mut core = core();
    let press = |core: &mut Core| {
        core.handle_command(Command {
            module: module("bass"),
            input: "osc1",
            cell: None,
            action: Action::Press { velocity: 1.0 },
        })
    };
    // From a saw to a pulse, then round to a sine.
    assert_eq!(
        engine_commands(&press(&mut core)),
        [EngineCommand::SetSynth {
            node: core.node(module("bass")).unwrap(),
            param: SynthParam::Osc1,
            value: 3.0
        }]
    );
    press(&mut core);
    let Some(ModuleState::Synth(settings)) = core.module_state(module("bass")) else {
        panic!("a synth");
    };
    assert_eq!(settings.osc1, Waveform::Sine);
}

#[test]
fn disconnecting_what_plays_it_lets_its_notes_go() {
    let mut core = core();
    let node = core.node(module("bass")).unwrap();
    let out = core
        .disconnect(
            &Point::module(module("kb"), "notes"),
            &Point::module(module("bass"), "notes"),
        )
        .unwrap();
    assert_eq!(
        engine_commands(&out),
        [EngineCommand::PlayMidi {
            node,
            message: MidiMessage::ControlChange {
                channel: Channel::ONE,
                controller: CC_ALL_NOTES_OFF,
                value: 0,
            },
        }]
    );
    let patch = core.take_engine_patch().unwrap();
    assert_eq!(
        patch.step_players[0].nodes,
        vec![node],
        "the sequencer still plays it"
    );
}

#[test]
fn a_synth_is_built_again_as_it_was_described() {
    let mut core = core();
    let settings = SynthSettings {
        voices: 3,
        osc2: Waveform::Pulse,
        cutoff: 440.0,
        ..SynthSettings::default()
    };
    core.add_module(module("lead"), ModuleSettings::Synth(settings))
        .unwrap();
    assert_eq!(
        core.module_state(module("lead")),
        Some(ModuleState::Synth(settings))
    );
    for settings in [
        SynthSettings {
            voices: 0,
            ..SynthSettings::default()
        },
        SynthSettings {
            cutoff: f32::NAN,
            ..SynthSettings::default()
        },
    ] {
        assert!(matches!(
            core.add_module(module("bad"), ModuleSettings::Synth(settings)),
            Err(PatchError::InvalidSettings { .. })
        ));
    }
}

#[test]
fn a_preset_changes_a_synth_while_it_plays() {
    let mut core = core();
    let node = core.node(module("bass")).unwrap();
    core.take_engine_patch();
    let preset = ModuleState::Synth(SynthSettings {
        voices: 1,
        cutoff: 300.0,
        ..SynthSettings::default()
    });
    let out = core.use_preset(module("bass"), &preset).unwrap();
    assert!(engine_commands(&out).is_empty(), "no note is cut: {out:?}");
    assert_eq!(core.module_state(module("bass")), Some(preset));
    let patch = core.take_engine_patch().unwrap();
    let synth = patch.graph.nodes.iter().find(|n| n.id == node).unwrap();
    assert!(matches!(synth.kind, NodeKind::Synth(settings) if settings.cutoff == 300.0));
}

#[test]
fn a_preset_is_for_a_module_of_its_own_kind() {
    let mut core = core();
    let gain = ModuleState::Gain(GainSettings::default());
    assert_eq!(
        core.use_preset(module("bass"), &gain),
        Err(PatchError::OtherKind {
            module: module("bass"),
            kind: "synth",
            preset: "gain"
        })
    );
    let sequencer = core.module_state(module("seq")).unwrap();
    assert_eq!(
        core.use_preset(module("seq"), &sequencer),
        Err(PatchError::NoPreset {
            module: module("seq"),
            kind: "step-sequencer"
        })
    );
}

#[test]
fn a_keyboard_given_a_preset_lets_go_of_its_notes_first() {
    let mut core = core();
    let node = core.node(module("bass")).unwrap();
    core.start();
    core.handle_input(&Input {
        device: device("keys"),
        control: Control::Key {
            channel: Channel::ONE,
            note: 60,
        },
        action: Action::Press { velocity: 1.0 },
    });
    let other = ModuleState::Keyboard(KeyboardSettings {
        channel: Channel::from_number(2).unwrap(),
    });
    let out = core.use_preset(module("kb"), &other).unwrap();
    assert!(engine_commands(&out).contains(&EngineCommand::PlayMidi {
        node,
        message: MidiMessage::NoteOff {
            channel: Channel::ONE,
            note: 60,
            velocity: 0,
        },
    }));
    assert_eq!(core.module_state(module("kb")), Some(other));
}
