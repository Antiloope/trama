// SPDX-License-Identifier: GPL-3.0-or-later

//! The recorder module as a black box: presses in, engine commands and
//! lights out, and the engine's reports back in. No devices or audio
//! needed.

use trama_core::modules::recorder::{MAX_CAPTURE, RecorderSettings};
use trama_core::{
    Connection, Core, DeviceKind, ModuleSettings, ModuleState, Output, PatchError, Point,
};
use trama_protocol::{
    Action, Color, Control, DeviceId, EngineCommand, EngineEvent, Input, Light, LightMode,
    ModuleId, NodeId, NodeKind, Notification, TakeAction, TakeState,
};

fn pads() -> DeviceId {
    DeviceId::new("pads").unwrap()
}

fn module(name: &str) -> ModuleId {
    ModuleId::new(name).unwrap()
}

fn button(row: u8) -> Control {
    Control::RowButton { row }
}

/// The recorder `name`, its `record`, `pause` and `keep` on the buttons
/// beside rows 0, 1 and 2 of a grid, lit back.
fn core_with(name: &str, settings: RecorderSettings) -> Core {
    let mut core = Core::new(120.0);
    core.add_device(pads(), DeviceKind::Grid).unwrap();
    core.add_module(module(name), ModuleSettings::Recorder(settings))
        .unwrap();
    for (row, port) in ["record", "pause", "keep"].into_iter().enumerate() {
        let control = Point::control(pads(), button(row as u8));
        let port = Point::module(module(name), port);
        core.connect(Connection::new(control, port)).unwrap();
        core.connect(Connection::new(port, control)).unwrap();
    }
    core.start();
    core
}

fn core() -> Core {
    core_with("rec", RecorderSettings::default())
}

fn press(core: &mut Core, row: u8) -> Vec<Output> {
    let input = |action| Input {
        device: pads(),
        control: button(row),
        action,
    };
    let mut out = core.handle_input(&input(Action::Press { velocity: 1.0 }));
    out.extend(core.handle_input(&input(Action::Release)));
    out
}

fn takes(out: &[Output]) -> Vec<TakeAction> {
    out.iter()
        .filter_map(|output| match output {
            Output::Engine(EngineCommand::Take { action, .. }) => Some(*action),
            _ => None,
        })
        .collect()
}

fn node(core: &mut Core) -> NodeId {
    let patch = core.take_engine_patch().unwrap();
    patch
        .graph
        .nodes
        .iter()
        .find(|n| matches!(n.kind, NodeKind::Recorder { .. }))
        .unwrap()
        .id
}

/// The engine says it did `action`.
fn done(core: &mut Core, node: NodeId, action: TakeAction) -> Vec<Output> {
    core.handle_engine_event(EngineEvent::Take {
        node,
        action,
        at_sample: 0,
    })
}

fn light(out: &[Output], row: u8) -> Option<Light> {
    out.iter().rev().find_map(|output| match output {
        Output::Notify(Notification::Light { control, light, .. }) if *control == button(row) => {
            Some(*light)
        }
        _ => None,
    })
}

fn told(out: &[Output]) -> Option<TakeState> {
    out.iter().find_map(|output| match output {
        Output::Notify(Notification::Take { state, .. }) => Some(*state),
        _ => None,
    })
}

#[test]
fn record_starts_a_take_and_ends_it() {
    let mut core = core();
    let node = node(&mut core);
    assert_eq!(takes(&press(&mut core, 0)), [TakeAction::Start]);
    let out = done(&mut core, node, TakeAction::Start);
    assert_eq!(told(&out), Some(TakeState::Recording));
    assert_eq!(light(&out, 0), Some(Light::solid(Color::Red)));
    assert_eq!(light(&out, 1), Some(Light::solid(Color::Dim)));
    assert_eq!(takes(&press(&mut core, 0)), [TakeAction::Stop]);
    let out = done(&mut core, node, TakeAction::Stop);
    assert_eq!(told(&out), Some(TakeState::Stopped));
    assert_eq!(light(&out, 0), Some(Light::solid(Color::Dim)));
    assert_eq!(light(&out, 1), Some(Light::OFF));
}

#[test]
fn a_second_press_before_the_engine_answers_ends_the_take() {
    let mut core = core();
    let node = node(&mut core);
    assert_eq!(takes(&press(&mut core, 0)), [TakeAction::Start]);
    assert_eq!(takes(&press(&mut core, 0)), [TakeAction::Stop]);
    assert_eq!(
        told(&done(&mut core, node, TakeAction::Start)),
        Some(TakeState::Recording)
    );
    assert_eq!(
        told(&done(&mut core, node, TakeAction::Stop)),
        Some(TakeState::Stopped)
    );
    assert_eq!(takes(&press(&mut core, 0)), [TakeAction::Start]);
}

#[test]
fn pause_pauses_and_resumes_a_take() {
    let mut core = core();
    let node = node(&mut core);
    assert!(
        takes(&press(&mut core, 1)).is_empty(),
        "there is no take to pause"
    );
    press(&mut core, 0);
    done(&mut core, node, TakeAction::Start);
    assert_eq!(takes(&press(&mut core, 1)), [TakeAction::Pause]);
    let out = done(&mut core, node, TakeAction::Pause);
    assert_eq!(told(&out), Some(TakeState::Paused));
    assert_eq!(
        light(&out, 0),
        Some(Light {
            color: Color::Red,
            mode: LightMode::Flash,
        })
    );
    assert_eq!(light(&out, 1), Some(Light::solid(Color::Yellow)));
    assert_eq!(takes(&press(&mut core, 1)), [TakeAction::Resume]);
    assert_eq!(
        told(&done(&mut core, node, TakeAction::Resume)),
        Some(TakeState::Recording)
    );
    // A paused take ends like any other.
    press(&mut core, 1);
    done(&mut core, node, TakeAction::Pause);
    assert_eq!(takes(&press(&mut core, 0)), [TakeAction::Stop]);
}

#[test]
fn keep_keeps_what_it_heard_whatever_the_take_does() {
    let mut core = core();
    let node = node(&mut core);
    assert_eq!(takes(&press(&mut core, 2)), [TakeAction::Keep]);
    assert_eq!(told(&done(&mut core, node, TakeAction::Keep)), None);
    press(&mut core, 0);
    done(&mut core, node, TakeAction::Start);
    assert_eq!(takes(&press(&mut core, 2)), [TakeAction::Keep]);
    assert_eq!(told(&done(&mut core, node, TakeAction::Keep)), None);
    assert_eq!(takes(&press(&mut core, 0)), [TakeAction::Stop]);
}

#[test]
fn without_a_capture_keep_does_nothing_and_stays_dark() {
    let settings = RecorderSettings {
        capture: 0,
        ..RecorderSettings::default()
    };
    let mut core = core_with("rec", settings);
    let state = core.show_again(pads());
    assert_eq!(light(&state, 2), Some(Light::OFF));
    assert!(takes(&press(&mut core, 2)).is_empty());
}

#[test]
fn one_control_starts_two_recorders_in_the_same_breath() {
    let mut core = core_with("rec", RecorderSettings::default());
    core.add_module(
        module("rec-2"),
        ModuleSettings::Recorder(RecorderSettings::default()),
    )
    .unwrap();
    core.connect(Connection::new(
        Point::control(pads(), button(0)),
        Point::module(module("rec-2"), "record"),
    ))
    .unwrap();
    let out = press(&mut core, 0);
    let nodes: Vec<NodeId> = out
        .iter()
        .filter_map(|output| match output {
            Output::Engine(EngineCommand::Take {
                node,
                action: TakeAction::Start,
            }) => Some(*node),
            _ => None,
        })
        .collect();
    assert_eq!(nodes.len(), 2);
    assert_ne!(nodes[0], nodes[1]);
}

#[test]
fn a_recorder_sends_on_what_reaches_it() {
    let mut core = Core::new(120.0);
    core.add_module(
        module("rec"),
        ModuleSettings::Recorder(RecorderSettings::default()),
    )
    .unwrap();
    for (from, to) in [
        ("audio-in.1", "rec.in_left"),
        ("audio-in.2", "rec.in_right"),
        ("rec.out_left", "audio-out.1"),
        ("rec.out_right", "audio-out.2"),
    ] {
        let from = core.point(from).unwrap();
        let to = core.point(to).unwrap();
        core.connect(Connection::new(from, to)).unwrap();
    }
    let patch = core.take_engine_patch().unwrap();
    let recorder = patch
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Recorder { channels: 2 })
        .unwrap()
        .id;
    let into: Vec<u16> = patch
        .graph
        .cables
        .iter()
        .filter(|c| c.to.node == recorder)
        .map(|c| c.to.index)
        .collect();
    let out_of: Vec<u16> = patch
        .graph
        .cables
        .iter()
        .filter(|c| c.from.node == recorder)
        .map(|c| c.from.index)
        .collect();
    assert_eq!(into, [0, 1]);
    assert_eq!(out_of, [0, 1]);
}

#[test]
fn a_mono_recorder_has_one_input_and_one_output() {
    let mut core = Core::new(120.0);
    let settings = RecorderSettings {
        channels: 1,
        capture: 10,
    };
    core.add_module(module("rec"), ModuleSettings::Recorder(settings))
        .unwrap();
    let audio: Vec<&str> = core
        .ports(module("rec"))
        .unwrap()
        .iter()
        .filter(|p| p.kind == trama_core::PortKind::Audio)
        .map(|p| p.name)
        .collect();
    assert_eq!(audio, ["in", "out"]);
    assert_eq!(
        core.module_state(module("rec")),
        Some(ModuleState::Recorder(settings))
    );
}

#[test]
fn settings_out_of_range_are_refused() {
    let mut core = Core::new(120.0);
    for settings in [
        RecorderSettings {
            channels: 3,
            capture: 10,
        },
        RecorderSettings {
            channels: 1,
            capture: MAX_CAPTURE + 1,
        },
    ] {
        assert!(matches!(
            core.add_module(module("rec"), ModuleSettings::Recorder(settings)),
            Err(PatchError::InvalidSettings { .. })
        ));
    }
}

#[test]
fn stopping_trama_ends_the_take() {
    let mut core = core();
    let node = node(&mut core);
    press(&mut core, 0);
    assert_eq!(takes(&core.shutdown()), [TakeAction::Stop]);
    done(&mut core, node, TakeAction::Start);
    let mut core = core_with("rec", RecorderSettings::default());
    assert!(
        takes(&core.shutdown()).is_empty(),
        "no take, nothing to end"
    );
}

#[test]
fn clients_are_told_what_the_take_does() {
    let core = core();
    assert!(core.state().contains(&Notification::Take {
        module: module("rec"),
        state: TakeState::Stopped,
    }));
}
