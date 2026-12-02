// SPDX-License-Identifier: GPL-3.0-or-later

//! The mixer module as a black box: values and presses in, engine commands
//! and lights out. No devices or audio needed.

use trama_core::modules::mixer::{MixerChannel, MixerSettings, MixerState};
use trama_core::{
    Connection, Core, DeviceKind, Direction, ModuleSettings, ModuleState, Output, PatchError,
    Point, PortKind,
};
use trama_protocol::{
    Action, Channel, Color, Command, Control, DeviceId, EngineCommand, Input, Light,
    MAX_MIXER_CHANNELS, MixerSettings as MixerNode, ModuleId, NodeKind, Notification,
};

fn module(name: &str) -> ModuleId {
    ModuleId::new(name).unwrap()
}

fn mix() -> ModuleId {
    module("mix")
}

/// A mono channel, then a stereo one.
fn settings() -> MixerSettings {
    let mut stereo = [false; MAX_MIXER_CHANNELS];
    stereo[1] = true;
    MixerSettings {
        channels: 2,
        stereo,
    }
}

fn core() -> Core {
    let mut core = Core::new(120.0);
    core.add_module(mix(), ModuleSettings::Mixer(settings()))
        .unwrap();
    core.start();
    core
}

fn command(core: &mut Core, input: &'static str, action: Action) -> Vec<Output> {
    core.handle_command(Command {
        module: mix(),
        input,
        cell: None,
        action,
    })
}

fn set(core: &mut Core, input: &'static str, value: f32) -> Vec<Output> {
    command(core, input, Action::Move { value })
}

fn press(core: &mut Core, input: &'static str) -> Vec<Output> {
    let mut out = command(core, input, Action::Press { velocity: 1.0 });
    out.extend(command(core, input, Action::Release));
    out
}

fn engine(out: &[Output]) -> Vec<EngineCommand> {
    out.iter()
        .filter_map(|output| match output {
            Output::Engine(command) => Some(*command),
            _ => None,
        })
        .collect()
}

/// The channel, left and right the one command in `out` sets.
fn channel_set(out: &[Output]) -> (u8, f32, f32) {
    match engine(out)[..] {
        [
            EngineCommand::SetMixerChannel {
                channel,
                left,
                right,
                ..
            },
        ] => (channel, left, right),
        ref other => panic!("{other:?}"),
    }
}

fn main_set(out: &[Output]) -> f32 {
    match engine(out)[..] {
        [EngineCommand::SetMixerMain { gain, .. }] => gain,
        ref other => panic!("{other:?}"),
    }
}

fn state(core: &Core) -> MixerState {
    match core.module_state(mix()) {
        Some(ModuleState::Mixer(state)) => state,
        other => panic!("{other:?}"),
    }
}

fn node(core: &mut Core) -> MixerNode {
    let patch = core.take_engine_patch().unwrap();
    patch
        .graph
        .nodes
        .iter()
        .find_map(|n| match n.kind {
            NodeKind::Mixer(settings) => Some(settings),
            _ => None,
        })
        .unwrap()
}

fn close(got: f32, want: f32) {
    assert!((got - want).abs() < 1e-6, "{got} instead of {want}");
}

#[test]
fn its_ports_follow_its_channels() {
    let core = core();
    let ports = core.ports(mix()).unwrap();
    let named = |direction, kind| -> Vec<&str> {
        ports
            .iter()
            .filter(|p| p.direction == direction && p.kind == kind)
            .map(|p| p.name)
            .collect()
    };
    assert_eq!(
        named(Direction::Input, PortKind::Audio),
        ["in_1", "in_2_left", "in_2_right"]
    );
    assert_eq!(
        named(Direction::Input, PortKind::Control),
        [
            "level_1", "pan_1", "mute_1", "level_2", "pan_2", "mute_2", "level", "mute"
        ]
    );
    assert_eq!(
        named(Direction::Output, PortKind::Audio),
        ["out_left", "out_right"]
    );
    assert_eq!(
        named(Direction::Output, PortKind::Lights),
        ["mute_1", "mute_2", "mute"]
    );
    let span = |name| {
        let port = ports
            .iter()
            .find(|p| p.name == name && p.direction == Direction::Input)
            .unwrap();
        let span = port.span.unwrap();
        (span.low, span.high)
    };
    assert_eq!(span("level_2"), (-60.0, 6.0));
    assert_eq!(span("level"), (-60.0, 6.0));
    assert_eq!(span("pan_1"), (-100.0, 100.0));
}

#[test]
fn a_new_mixer_plays_every_channel_centred_at_zero_decibels() {
    let mut core = core();
    let node = node(&mut core);
    assert_eq!(node.channels, 2);
    assert_eq!(&node.stereo[..2], [false, true]);
    let half_power = std::f32::consts::FRAC_1_SQRT_2;
    close(node.to_main[0][0], half_power);
    close(node.to_main[0][1], half_power);
    assert_eq!(node.to_main[1], [1.0, 1.0]);
    assert_eq!(node.main, 1.0);
}

#[test]
fn its_audio_jacks_go_channel_by_channel() {
    let mut core = core();
    for (input, port) in [(0, "in_1"), (1, "in_2_left"), (2, "in_2_right")] {
        core.connect(Connection::new(
            Point::AudioIn(input),
            Point::module(mix(), port),
        ))
        .unwrap();
    }
    for (port, output) in [("out_left", 0), ("out_right", 1)] {
        core.connect(Connection::new(
            Point::module(mix(), port),
            Point::AudioOut(output),
        ))
        .unwrap();
    }
    let patch = core.take_engine_patch().unwrap();
    let node = core.node(mix()).unwrap();
    let mut into: Vec<u16> = patch
        .graph
        .cables
        .iter()
        .filter(|c| c.to.node == node)
        .map(|c| c.to.index)
        .collect();
    into.sort_unstable();
    assert_eq!(into, [0, 1, 2]);
    let mut from: Vec<u16> = patch
        .graph
        .cables
        .iter()
        .filter(|c| c.from.node == node)
        .map(|c| c.from.index)
        .collect();
    from.sort_unstable();
    assert_eq!(from, [0, 1]);
}

#[test]
fn a_level_sets_its_channel_in_decibels() {
    let mut core = core();
    let (channel, left, right) = channel_set(&set(&mut core, "level_2", -6.0));
    let half = 10_f32.powf(-6.0 / 20.0);
    assert_eq!(channel, 1);
    close(left, half);
    close(right, half);
    assert_eq!(state(&core).channels[1].level_db, -6.0);
    assert!(
        engine(&set(&mut core, "level_2", -6.0)).is_empty(),
        "nothing changed"
    );
}

#[test]
fn a_pan_moves_a_mono_channel_and_balances_a_stereo_one() {
    let mut core = core();
    let (channel, left, right) = channel_set(&set(&mut core, "pan_1", -100.0));
    assert_eq!(channel, 0);
    close(left, 1.0);
    close(right, 0.0);
    let (channel, left, right) = channel_set(&set(&mut core, "pan_2", 50.0));
    assert_eq!(channel, 1);
    close(left, 0.5);
    close(right, 1.0);
}

#[test]
fn a_pan_beyond_its_ends_stops_at_them() {
    let mut core = core();
    set(&mut core, "pan_1", 300.0);
    assert_eq!(state(&core).channels[0].pan, 100.0);
    set(&mut core, "pan_1", f32::NAN);
    assert_eq!(state(&core).channels[0].pan, 100.0, "not a number: ignored");
}

#[test]
fn a_mute_silences_its_channel_and_lights_red_until_pressed_again() {
    let mut core = core();
    set(&mut core, "level_1", -6.0);
    assert_eq!(channel_set(&press(&mut core, "mute_1")), (0, 0.0, 0.0));
    assert!(state(&core).channels[0].muted);

    let level = set(&mut core, "level_1", -12.0);
    assert!(engine(&level).is_empty(), "muted, a level waits");

    let (_, left, _) = channel_set(&press(&mut core, "mute_1"));
    let quarter = 10_f32.powf(-12.0 / 20.0) * std::f32::consts::FRAC_1_SQRT_2;
    close(left, quarter);
}

#[test]
fn the_main_output_has_its_own_level_and_mute() {
    let mut core = core();
    close(main_set(&set(&mut core, "level", -6.0)), 10_f32.powf(-0.3));
    assert_eq!(main_set(&press(&mut core, "mute")), 0.0);
    let state = state(&core);
    assert!(state.muted);
    assert_eq!(state.level_db, -6.0);
    assert_eq!(node(&mut core).main, 0.0);
}

#[test]
fn mutes_light_their_controls() {
    let pads = DeviceId::new("pads").unwrap();
    let mut core = Core::new(120.0);
    core.add_device(pads, DeviceKind::Grid).unwrap();
    core.add_module(mix(), ModuleSettings::Mixer(settings()))
        .unwrap();
    for (row, port) in [(0, "mute_1"), (1, "mute")] {
        let control = Point::control(pads, Control::RowButton { row });
        core.connect(Connection::new(control, Point::module(mix(), port)))
            .unwrap();
        core.connect(Connection::new(Point::module(mix(), port), control))
            .unwrap();
    }
    core.start();
    let light = |out: &[Output], row| {
        out.iter().rev().find_map(|output| match output {
            Output::Notify(Notification::Light { control, light, .. })
                if *control == (Control::RowButton { row }) =>
            {
                Some(*light)
            }
            _ => None,
        })
    };
    let out = core.handle_input(&Input {
        device: pads,
        control: Control::RowButton { row: 0 },
        action: Action::Press { velocity: 1.0 },
    });
    assert_eq!(light(&out, 0), Some(Light::solid(Color::Red)));
    let out = core.handle_input(&Input {
        device: pads,
        control: Control::RowButton { row: 1 },
        action: Action::Press { velocity: 1.0 },
    });
    assert_eq!(light(&out, 1), Some(Light::solid(Color::Red)));
    assert_eq!(light(&out, 0), None, "mute_1 stays as it was");
}

#[test]
fn a_knob_covers_a_level_and_a_pan() {
    let keys = DeviceId::new("keys").unwrap();
    let knob = |number| Control::Knob {
        channel: Channel::ONE,
        number,
    };
    let mut core = Core::new(120.0);
    core.add_device(keys, DeviceKind::MidiController).unwrap();
    core.add_module(mix(), ModuleSettings::Mixer(settings()))
        .unwrap();
    for (number, port) in [(70, "level_1"), (71, "pan_1")] {
        core.connect(Connection::new(
            Point::control(keys, knob(number)),
            Point::module(mix(), port),
        ))
        .unwrap();
    }
    core.start();
    let turn = |core: &mut Core, number, value| {
        core.handle_input(&Input {
            device: keys,
            control: knob(number),
            action: Action::Move { value },
        })
    };
    turn(&mut core, 70, 0.0);
    turn(&mut core, 71, 1.0);
    let channel = state(&core).channels[0];
    assert_eq!((channel.level_db, channel.pan), (-60.0, 100.0));
    turn(&mut core, 71, 0.5);
    assert_eq!(state(&core).channels[0].pan, 0.0);
}

#[test]
fn shutting_down_mutes_the_main_output() {
    let mut core = core();
    assert_eq!(main_set(&core.shutdown()), 0.0);
}

#[test]
fn a_mixer_comes_back_as_it_was() {
    let mut core = core();
    set(&mut core, "level_1", -3.0);
    set(&mut core, "pan_2", -40.0);
    press(&mut core, "mute_2");
    set(&mut core, "level", 2.0);
    let before = state(&core);

    let mut again = Core::new(120.0);
    again
        .restore_module(mix(), ModuleState::Mixer(before.clone()))
        .unwrap();
    assert_eq!(state(&again), before);
}

#[test]
fn a_mixer_that_makes_no_sense_is_refused() {
    let one = MixerChannel::new(false);
    let refused = |state: MixerState| {
        let mut core = Core::new(120.0);
        matches!(
            core.restore_module(mix(), ModuleState::Mixer(state)),
            Err(PatchError::InvalidSettings { .. })
        )
    };
    let good = MixerState {
        channels: vec![one],
        level_db: 0.0,
        muted: false,
    };
    assert!(!refused(good.clone()));
    assert!(refused(MixerState {
        channels: Vec::new(),
        ..good.clone()
    }));
    assert!(refused(MixerState {
        channels: vec![one; 17],
        ..good.clone()
    }));
    assert!(refused(MixerState {
        level_db: f32::NAN,
        ..good.clone()
    }));
    for channel in [
        MixerChannel { pan: 101.0, ..one },
        MixerChannel {
            pan: f32::NAN,
            ..one
        },
        MixerChannel {
            level_db: f32::NAN,
            ..one
        },
    ] {
        assert!(refused(MixerState {
            channels: vec![channel],
            ..good.clone()
        }));
    }
}
