// SPDX-License-Identifier: GPL-3.0-or-later

//! The sampler module: pads of a grid and notes of sequencers and
//! keyboards play its engine half, pads light up with what they hold, and
//! the samples on its pads are checked and read back.

use trama_core::modules::keyboard::KeyboardSettings;
use trama_core::modules::sampler::{PadSample, Region, SamplerState};
use trama_core::modules::step_sequencer::StepSequencerSettings;
use trama_core::{
    Connection, Core, DeviceKind, MAIN_CLOCK, ModuleSettings, ModuleState, Output, PatchError,
    Point, Zone,
};
use trama_protocol::midi::CC_ALL_NOTES_OFF;
use trama_protocol::{
    Action, Channel, Color, Control, DeviceId, EngineCommand, Input, Light, MidiMessage, ModuleId,
    NodeKind, Notification, SamplerMode, SamplerSettings,
};

fn device(name: &str) -> DeviceId {
    DeviceId::new(name).unwrap()
}

fn module(name: &str) -> ModuleId {
    ModuleId::new(name).unwrap()
}

fn engine_commands(out: &[Output]) -> Vec<EngineCommand> {
    out.iter()
        .filter_map(|o| match o {
            Output::Engine(command) => Some(*command),
            Output::Notify(_) => None,
        })
        .collect()
}

fn lights(out: &[Output]) -> Vec<(Control, Light)> {
    out.iter()
        .filter_map(|o| match o {
            Output::Notify(Notification::Light { control, light, .. }) => Some((*control, *light)),
            _ => None,
        })
        .collect()
}

fn pad(row: u8, column: u8, action: Action) -> Input {
    Input {
        device: device("grid"),
        control: Control::Pad { row, column },
        action,
    }
}

/// A sampler `drums` of 4 × 4 pads on the bottom-left of a grid, played
/// by a sequencer `seq` too, into both sides of the sound card.
fn core(settings: SamplerSettings) -> Core {
    let mut core = Core::new(120.0);
    core.add_device(device("grid"), DeviceKind::Grid).unwrap();
    core.add_module(module("drums"), ModuleSettings::Sampler(settings))
        .unwrap();
    core.add_module(
        module("seq"),
        ModuleSettings::StepSequencer(StepSequencerSettings::default()),
    )
    .unwrap();
    let zone = Point::Pads {
        device: device("grid"),
        zone: Zone {
            row: 0,
            column: 0,
            rows: 4,
            columns: 4,
        },
    };
    for (from, to) in [
        (zone, Point::module(module("drums"), "pads")),
        (Point::module(module("drums"), "pads"), zone),
        (
            Point::module(module("seq"), "notes"),
            Point::module(module("drums"), "notes"),
        ),
        (
            Point::module(MAIN_CLOCK, "clock"),
            Point::module(module("seq"), "clock"),
        ),
        (
            Point::module(module("drums"), "out_left"),
            Point::AudioOut(0),
        ),
        (
            Point::module(module("drums"), "out_right"),
            Point::AudioOut(1),
        ),
    ] {
        core.connect(Connection::new(from, to)).unwrap();
    }
    core
}

fn state(core: &Core) -> SamplerState {
    match core.module_state(module("drums")) {
        Some(ModuleState::Sampler(state)) => state,
        other => panic!("not a sampler: {other:?}"),
    }
}

#[test]
fn its_engine_half_is_a_sampler_node_played_by_the_sequencer() {
    let mut core = core(SamplerSettings::default());
    let node = core.node(module("drums")).unwrap();
    let patch = core.take_engine_patch().unwrap();
    assert!(
        patch
            .graph
            .nodes
            .iter()
            .any(|n| n.id == node && n.kind == NodeKind::Sampler(SamplerSettings::default()))
    );
    let jacks: Vec<u16> = patch.graph.cables.iter().map(|c| c.from.index).collect();
    assert_eq!(jacks, [0, 1], "left and right");
    assert_eq!(patch.step_players[0].nodes, vec![node]);
}

#[test]
fn a_pad_plays_its_note_from_the_root() {
    let mut core = core(SamplerSettings::default());
    core.start();
    let node = core.node(module("drums")).unwrap();
    // Row 2, column 3, from 0: pad 2 × 4 + 3 = 11.
    let out = core.handle_input(&pad(2, 3, Action::Press { velocity: 1.0 }));
    assert_eq!(
        engine_commands(&out),
        [EngineCommand::PlayMidi {
            node,
            message: MidiMessage::NoteOn {
                channel: Channel::ONE,
                note: 36 + 11,
                velocity: 127,
            },
        }]
    );
    let out = core.handle_input(&pad(2, 3, Action::Release));
    assert!(matches!(
        engine_commands(&out)[..],
        [EngineCommand::PlayMidi {
            message: MidiMessage::NoteOff { note: 47, .. },
            ..
        }]
    ));
}

#[test]
fn a_keyboard_plays_it_and_letting_go_of_the_notes_releases_them() {
    let mut core = core(SamplerSettings::default());
    core.start();
    core.add_module(
        module("kb"),
        ModuleSettings::Keyboard(KeyboardSettings::default()),
    )
    .unwrap();
    let from = Point::module(module("kb"), "notes");
    let to = Point::module(module("drums"), "notes");
    core.connect(Connection::new(from, to)).unwrap();
    let node = core.node(module("drums")).unwrap();
    let out = core.disconnect(&from, &to).unwrap();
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
}

#[test]
fn pads_light_up_with_what_they_hold_and_while_pressed() {
    let mut core = core(SamplerSettings::default());
    core.start();
    let out = core
        .set_samples(module("drums"), &[(5, Some(Region::whole("kick.wav")))])
        .unwrap();
    // Pad 5 is row 1, column 1.
    assert_eq!(
        lights(&out),
        [(Control::Pad { row: 1, column: 1 }, Light::solid(Color::Dim))]
    );
    let out = core.handle_input(&pad(1, 1, Action::Press { velocity: 0.5 }));
    assert_eq!(
        lights(&out),
        [(
            Control::Pad { row: 1, column: 1 },
            Light::solid(Color::White)
        )]
    );
    let out = core.handle_input(&pad(0, 0, Action::Press { velocity: 0.5 }));
    assert_eq!(
        lights(&out),
        [(
            Control::Pad { row: 0, column: 0 },
            Light::solid(Color::White)
        )]
    );
    let out = core.handle_input(&pad(0, 0, Action::Release));
    assert_eq!(
        lights(&out),
        [(Control::Pad { row: 0, column: 0 }, Light::OFF)],
        "an empty pad goes dark again"
    );
}

#[test]
fn every_pad_of_a_melodic_sampler_lights_up_with_its_sample() {
    let mut core = core(SamplerSettings {
        mode: SamplerMode::Melodic,
        ..SamplerSettings::default()
    });
    core.start();
    let out = core
        .set_samples(module("drums"), &[(0, Some(Region::whole("vox.aif")))])
        .unwrap();
    assert_eq!(lights(&out).len(), 16);
    assert!(matches!(
        core.set_samples(module("drums"), &[(1, Some(Region::whole("vox.aif")))]),
        Err(PatchError::InvalidSample { .. })
    ));
}

#[test]
fn samples_are_checked_and_read_back() {
    let mut core = core(SamplerSettings::default());
    let chop = |pad: u8| {
        (
            pad,
            Some(Region {
                file: "break.flac".into(),
                start: u64::from(pad) * 100,
                end: Some(u64::from(pad) * 100 + 100),
            }),
        )
    };
    core.set_samples(module("drums"), &[chop(0), chop(1), chop(2)])
        .unwrap();
    // A change that cannot be made leaves every pad as it was.
    let wrong = [
        (3, Some(Region::whole("snare.wav"))),
        (16, Some(Region::whole("snare.wav"))),
    ];
    assert!(matches!(
        core.set_samples(module("drums"), &wrong),
        Err(PatchError::InvalidSample { .. })
    ));
    let backwards = Region {
        file: "break.flac".into(),
        start: 100,
        end: Some(100),
    };
    assert!(
        core.set_samples(module("drums"), &[(3, Some(backwards))])
            .is_err()
    );
    assert!(matches!(
        core.set_samples(module("seq"), &[(0, None)]),
        Err(PatchError::NotASampler(_))
    ));
    core.set_samples(module("drums"), &[(1, None)]).unwrap();

    let state = state(&core);
    let pads: Vec<u8> = state.pads.iter().map(|p| p.pad).collect();
    assert_eq!(pads, [0, 2]);
    assert_eq!(state.pads[1].region.start, 200);

    // Added again as it was described, it is the same sampler.
    let mut again = Core::new(120.0);
    again
        .restore_module(module("drums"), ModuleState::Sampler(state.clone()))
        .unwrap();
    assert_eq!(
        again.module_state(module("drums")),
        Some(ModuleState::Sampler(state))
    );
}

#[test]
fn a_state_with_a_pad_twice_or_settings_that_cannot_play_is_refused() {
    let mut core = Core::new(120.0);
    let twice = SamplerState {
        settings: SamplerSettings::default(),
        pads: vec![
            PadSample {
                pad: 0,
                region: Region::whole("a.wav"),
            },
            PadSample {
                pad: 0,
                region: Region::whole("b.wav"),
            },
        ],
    };
    assert!(
        core.restore_module(module("drums"), ModuleState::Sampler(twice))
            .is_err()
    );
    let beyond_midi = SamplerSettings {
        root: 100,
        rows: 8,
        columns: 8,
        ..SamplerSettings::default()
    };
    assert!(
        core.add_module(module("drums"), ModuleSettings::Sampler(beyond_midi))
            .is_err()
    );
}

#[test]
fn its_level_moves_over_a_knob_and_is_kept() {
    let mut core = core(SamplerSettings::default());
    let node = core.node(module("drums")).unwrap();
    let out = core.handle_command(trama_protocol::Command {
        module: module("drums"),
        input: "level",
        cell: None,
        action: Action::Move { value: -9.0 },
    });
    assert_eq!(
        engine_commands(&out),
        [EngineCommand::SetSamplerLevel { node, level: -9.0 }]
    );
    assert_eq!(state(&core).settings.level, -9.0);
    let span = core
        .ports(module("drums"))
        .unwrap()
        .iter()
        .find(|p| p.name == "level")
        .and_then(|p| p.span)
        .unwrap();
    assert_eq!((span.low, span.high), (-60.0, 6.0));
}
