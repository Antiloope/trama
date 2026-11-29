// SPDX-License-Identifier: GPL-3.0-or-later

//! What the core says about its patch, so it can be saved and built again:
//! the names in it, the text of its points, and each module as it is.

use trama_core::modules::gain::GainSettings;
use trama_core::modules::looper::{LoopTiming, LooperSettings, LooperState, RecordedClip};
use trama_core::modules::step_sequencer::{Step, StepSequencerSettings, StepSequencerState};
use trama_core::{
    Connection, Core, DeviceKind, MAIN_CLOCK, ModuleSettings, ModuleState, PatchError, Point,
    TextError, Zone,
};
use trama_protocol::{
    Action, Cell, Command, Control, DeviceId, EngineEvent, ModuleId, Name, NodeId,
};

fn module(name: &str) -> ModuleId {
    ModuleId::new(name).unwrap()
}

fn device(name: &str) -> DeviceId {
    DeviceId::new(name).unwrap()
}

fn sequencer() -> ModuleSettings {
    ModuleSettings::StepSequencer(StepSequencerSettings {
        steps: 4,
        rows: 4,
        ..StepSequencerSettings::default()
    })
}

fn looper(timing: LoopTiming) -> ModuleSettings {
    ModuleSettings::Looper(LooperSettings {
        tracks: 2,
        scenes: 2,
        channels: 1,
        timing,
        seconds: 10,
        ..LooperSettings::default()
    })
}

fn press(core: &mut Core, module: ModuleId, input: &'static str, cell: Option<Cell>) {
    core.handle_command(Command {
        module,
        input,
        cell,
        action: Action::Press { velocity: 1.0 },
    });
}

#[test]
fn a_device_and_a_module_never_share_a_name() {
    let mut core = Core::new(120.0);
    core.add_device(device("synth"), DeviceKind::MidiSynth)
        .unwrap();
    core.add_device(device("synth"), DeviceKind::MidiSynth)
        .unwrap();
    assert_eq!(
        core.add_device(device("synth"), DeviceKind::Grid),
        Err(PatchError::NameTaken(Name::new("synth").unwrap())),
        "one name, one device"
    );
    assert_eq!(
        core.add_module(module("synth"), sequencer()),
        Err(PatchError::NameTaken(Name::new("synth").unwrap()))
    );
    core.add_module(module("seq"), sequencer()).unwrap();
    assert_eq!(
        core.add_device(device("seq"), DeviceKind::Grid),
        Err(PatchError::NameTaken(Name::new("seq").unwrap()))
    );
    assert_eq!(
        core.add_device(device("clock"), DeviceKind::Grid),
        Err(PatchError::NameTaken(Name::new("clock").unwrap()))
    );
    for reserved in ["audio-in", "audio-out"] {
        assert_eq!(
            core.add_module(module(reserved), sequencer()),
            Err(PatchError::ReservedName(Name::new(reserved).unwrap()))
        );
        assert_eq!(
            core.add_device(device(reserved), DeviceKind::Grid),
            Err(PatchError::ReservedName(Name::new(reserved).unwrap()))
        );
    }
}

#[test]
fn text_names_the_points_of_the_patch() {
    let mut core = Core::new(120.0);
    core.add_device(device("controller"), DeviceKind::Grid)
        .unwrap();
    core.add_module(module("seq"), sequencer()).unwrap();
    core.add_module(module("loops"), looper(LoopTiming::Free))
        .unwrap();

    assert_eq!(
        core.point("seq.grid"),
        Ok(Point::module(module("seq"), "grid"))
    );
    assert_eq!(
        core.point("loops.out_2"),
        Ok(Point::module(module("loops"), "out_2"))
    );
    assert_eq!(
        core.point("controller.south"),
        Ok(Point::control(
            device("controller"),
            Control::named("south")
        ))
    );
    assert_eq!(
        core.point("controller.midi"),
        Ok(Point::Midi(device("controller")))
    );
    assert_eq!(
        core.point("controller.pads:1-4,1-4"),
        Ok(Point::Pads {
            device: device("controller"),
            zone: Zone {
                row: 0,
                column: 0,
                rows: 4,
                columns: 4
            }
        })
    );
    assert_eq!(core.point("audio-out.2"), Ok(Point::AudioOut(1)));
    assert_eq!(
        core.point("nobody.grid"),
        Err(TextError::Unknown(Name::new("nobody").unwrap()))
    );
    assert_eq!(
        core.point("seq.nothing"),
        Err(TextError::NoSuchPort {
            module: module("seq"),
            port: "nothing".into()
        })
    );
    assert!(matches!(
        core.point("controller.Big"),
        Err(TextError::Syntax { .. })
    ));
}

#[test]
fn connections_print_as_they_are_typed() {
    let mut core = Core::new(120.0);
    core.add_device(device("controller"), DeviceKind::Grid)
        .unwrap();
    core.add_module(module("seq"), sequencer()).unwrap();
    for (from, to) in [
        ("controller.pads:1-4,1-4", "seq.grid"),
        ("seq.grid", "controller.pads:1-4,1-4"),
        ("controller.row_button:1", "clock.play"),
    ] {
        let connection = Connection::new(core.point(from).unwrap(), core.point(to).unwrap());
        core.connect(connection).unwrap();
        assert_eq!(connection.to_string(), format!("{from} -> {to}"));
    }
    let knob = core.point("controller.knob_1").unwrap();
    let tempo = core.point("clock.tempo").unwrap();
    let mapped = Connection::new(knob, tempo).with(trama_core::Transform::exponential(
        (0.0, 1.0),
        (60.0, 180.0),
    ));
    assert_eq!(
        mapped.to_string(),
        "controller.knob_1 -> clock.tempo, map 0..1:60..180, exponential"
    );
}

#[test]
fn controls_that_feed_an_input_get_its_light_back() {
    let mut core = Core::new(120.0);
    core.add_device(device("controller"), DeviceKind::Grid)
        .unwrap();
    core.add_module(module("seq"), sequencer()).unwrap();
    let pads = core.point("controller.pads:1-4,1-4").unwrap();
    let grid = core.point("seq.grid").unwrap();
    assert_eq!(
        core.light_back(&Connection::new(pads, grid)),
        Some(Connection::new(grid, pads))
    );
    let button = core.point("controller.south").unwrap();
    assert_eq!(
        core.light_back(&Connection::new(button, core.point("clock.play").unwrap())),
        Some(Connection::new(core.point("clock.play").unwrap(), button))
    );
    // A sequencer's pitch bend has no light, and a light needs no light.
    let bend = core.point("seq.pitch_bend").unwrap();
    assert_eq!(core.light_back(&Connection::new(button, bend)), None);
    assert_eq!(core.light_back(&Connection::new(grid, pads)), None);

    // A gamepad has no lights to give anything back to.
    core.add_device(device("joy"), DeviceKind::Gamepad).unwrap();
    let south = core.point("joy.south").unwrap();
    let play = core.point("clock.play").unwrap();
    assert_eq!(core.light_back(&Connection::new(south, play)), None);
}

#[test]
fn a_device_offers_what_its_kind_has() {
    let mut core = Core::new(120.0);
    for (name, kind) in [
        ("pads", DeviceKind::Grid),
        ("joy", DeviceKind::Gamepad),
        ("synth", DeviceKind::MidiSynth),
    ] {
        core.add_device(device(name), kind).unwrap();
    }
    core.add_module(module("seq"), sequencer()).unwrap();
    let connect = |core: &mut Core, from: &str, to: &str| {
        let connection = Connection::new(core.point(from).unwrap(), core.point(to).unwrap());
        core.connect(connection)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    for (from, to) in [
        ("pads.pads:1-4,1-4", "seq.grid"),
        ("seq.grid", "pads.pads:1-4,1-4"),
        ("joy.south", "clock.play"),
        ("seq.notes", "synth.midi"),
    ] {
        assert_eq!(connect(&mut core, from, to), Ok(()), "{from} -> {to}");
    }
    for (from, to, reason) in [
        (
            "clock.play",
            "joy.south",
            "joy is a gamepad: it has no lights",
        ),
        (
            "joy.pad:1,1",
            "clock.play",
            "joy is a gamepad: it has no pads",
        ),
        (
            "joy.row_buttons:1-2",
            "seq.clear",
            "joy is a gamepad: it has no buttons beside rows",
        ),
        (
            "seq.notes",
            "pads.midi",
            "pads is a grid: it has no MIDI input",
        ),
        (
            "synth.south",
            "clock.play",
            "synth is a midi-synth: it has no controls by name",
        ),
    ] {
        assert_eq!(
            connect(&mut core, from, to),
            Err(reason.to_string()),
            "{from} -> {to}"
        );
    }
}

#[test]
fn a_device_removed_takes_its_connections_and_lights() {
    let mut core = Core::new(120.0);
    core.add_device(device("pads"), DeviceKind::Grid).unwrap();
    core.add_module(module("seq"), sequencer()).unwrap();
    let pads = core.point("pads.pads:1-1,1-2").unwrap();
    let grid = core.point("seq.grid").unwrap();
    core.connect(Connection::new(pads, grid)).unwrap();
    core.connect(Connection::new(grid, pads)).unwrap();
    let lit = |out: &[trama_core::Output]| {
        out.iter()
            .filter(|o| {
                matches!(
                    o,
                    trama_core::Output::Notify(trama_protocol::Notification::Light { .. })
                )
            })
            .count()
    };
    assert_eq!(lit(&core.start()), 2);
    assert_eq!(
        lit(&core.show_again(device("pads"))),
        2,
        "a device that appears again is lit again"
    );
    assert_eq!(lit(&core.show_again(device("pads"))), 2);
    press(
        &mut core,
        module("seq"),
        "grid",
        Some(Cell { row: 0, column: 0 }),
    );
    let out = core.remove_device(device("pads")).unwrap();
    assert_eq!(lit(&out), 1, "the pad that shows a note is turned off");
    assert!(core.connections().is_empty());
    assert_eq!(core.device_kind(device("pads")), None);
    assert_eq!(
        core.remove_device(device("pads")),
        Err(PatchError::UnknownDevice(device("pads")))
    );
}

#[test]
fn a_sequencer_comes_back_with_its_pattern_and_octave() {
    let mut core = Core::new(120.0);
    let seq = module("seq");
    core.add_module(seq, sequencer()).unwrap();
    press(&mut core, seq, "grid", Some(Cell { row: 2, column: 0 }));
    press(&mut core, seq, "grid", Some(Cell { row: 3, column: 3 }));
    press(&mut core, seq, "octave_down", None);
    let state = core.module_state(seq).unwrap();
    let ModuleState::StepSequencer(StepSequencerState {
        octave, pattern, ..
    }) = &state
    else {
        panic!("a sequencer");
    };
    assert_eq!(*octave, -1);
    assert_eq!(
        pattern,
        &vec![
            Some(Step {
                degree: 2,
                velocity: 127
            }),
            None,
            None,
            Some(Step {
                degree: 3,
                velocity: 127
            })
        ]
    );

    let mut again = Core::new(120.0);
    again.restore_module(seq, state.clone()).unwrap();
    assert_eq!(again.module_state(seq), Some(state));
    assert_eq!(again.state(), core.state());
}

#[test]
fn a_gain_keeps_the_level_it_was_set_to() {
    let mut core = Core::new(120.0);
    let gain = module("monitor");
    core.add_module(gain, ModuleSettings::Gain(GainSettings::default()))
        .unwrap();
    core.handle_command(Command {
        module: gain,
        input: "level",
        cell: None,
        action: Action::Move { value: -7.5 },
    });
    press(&mut core, gain, "mute", None);
    assert_eq!(
        core.module_state(gain),
        Some(ModuleState::Gain(GainSettings {
            level_db: -7.5,
            muted: true
        }))
    );
}

#[test]
fn the_main_clock_tells_its_tempo() {
    let mut core = Core::new(97.0);
    core.handle_command(Command {
        module: MAIN_CLOCK,
        input: "tempo",
        cell: None,
        action: Action::Move { value: 140.0 },
    });
    assert_eq!(
        core.module_state(MAIN_CLOCK),
        Some(ModuleState::Clock { bpm: 140.0 })
    );
    assert_eq!(
        core.restore_module(module("other"), ModuleState::Clock { bpm: 90.0 }),
        Err(PatchError::InvalidSettings {
            module: module("other"),
            reason: "a project has one clock, its main clock"
        })
    );
}

#[test]
fn a_looper_comes_back_knowing_which_clips_hold_a_recording() {
    let mut core = Core::new(120.0);
    let loops = module("loops");
    core.add_module(loops, looper(LoopTiming::Synced)).unwrap();
    let node = core.node(loops).unwrap();
    assert_eq!(core.module_of(node), Some(loops));
    assert_eq!(core.node(MAIN_CLOCK), None);
    for (track, scene, frames, bars) in [(1, 0, 96_000, 1), (0, 1, 192_000, 2), (0, 0, 0, 0)] {
        core.handle_engine_event(EngineEvent::Clip {
            node,
            track,
            scene,
            frames,
            bars,
        });
    }
    let state = core.module_state(loops).unwrap();
    let ModuleState::Looper(LooperState { clips, .. }) = &state else {
        panic!("a looper");
    };
    assert_eq!(
        clips,
        &vec![
            RecordedClip {
                scene: 0,
                track: 1,
                bars: 1
            },
            RecordedClip {
                scene: 1,
                track: 0,
                bars: 2
            }
        ]
    );

    let mut again = Core::new(120.0);
    again.restore_module(loops, state.clone()).unwrap();
    assert_eq!(again.module_state(loops), Some(state));
    assert_ne!(again.node(loops), Some(NodeId(0)));
}

#[test]
fn states_that_cannot_be_are_refused() {
    let mut core = Core::new(120.0);
    let seq = module("seq");
    let too_short = StepSequencerState {
        pattern: vec![None; 2],
        ..StepSequencerState::from(StepSequencerSettings {
            steps: 4,
            ..StepSequencerSettings::default()
        })
    };
    assert!(matches!(
        core.restore_module(seq, ModuleState::StepSequencer(too_short)),
        Err(PatchError::InvalidSettings { .. })
    ));
    let off_the_grid = StepSequencerState {
        pattern: vec![Some(Step {
            degree: 9,
            velocity: 100,
        })],
        ..StepSequencerState::from(StepSequencerSettings {
            steps: 1,
            rows: 8,
            ..StepSequencerSettings::default()
        })
    };
    assert!(matches!(
        core.restore_module(seq, ModuleState::StepSequencer(off_the_grid)),
        Err(PatchError::InvalidSettings { .. })
    ));
    let ModuleSettings::Looper(settings) = looper(LoopTiming::Free) else {
        unreachable!()
    };
    for clip in [
        RecordedClip {
            scene: 5,
            track: 0,
            bars: 0,
        },
        RecordedClip {
            scene: 0,
            track: 0,
            bars: 2,
        },
    ] {
        let state = LooperState {
            settings,
            clips: vec![clip],
        };
        assert!(matches!(
            core.restore_module(module("loops"), ModuleState::Looper(state)),
            Err(PatchError::InvalidSettings { .. })
        ));
    }
}
