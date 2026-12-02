// SPDX-License-Identifier: GPL-3.0-or-later

//! The metronome module as a black box: the engine's reports about its
//! beats in, a light and an engine patch out. No devices or audio needed.

use trama_core::modules::metronome::MetronomeSettings;
use trama_core::{
    Connection, Core, DeviceKind, MAIN_CLOCK, ModuleSettings, ModuleState, Output, Point,
};
use trama_protocol::{
    Color, Control, DeviceId, EngineEvent, EnginePatch, Light, ModuleId, NodeId, NodeKind,
    Notification,
};

fn pads() -> DeviceId {
    DeviceId::new("pads").unwrap()
}

fn click() -> ModuleId {
    ModuleId::new("click").unwrap()
}

fn pad() -> Control {
    Control::Pad { row: 0, column: 0 }
}

/// A metronome `click` on the main clock, lighting a pad of a grid.
fn core_with(settings: MetronomeSettings) -> Core {
    let mut core = Core::new(120.0);
    core.add_device(pads(), DeviceKind::Grid).unwrap();
    core.add_module(click(), ModuleSettings::Metronome(settings))
        .unwrap();
    core.connect(Connection::new(
        Point::module(MAIN_CLOCK, "clock"),
        Point::module(click(), "clock"),
    ))
    .unwrap();
    core.connect(Connection::new(
        Point::module(click(), "beat"),
        Point::control(pads(), pad()),
    ))
    .unwrap();
    core.start();
    core
}

fn node(core: &mut Core) -> (NodeId, NodeKind) {
    node_in(&core.take_engine_patch().expect("a patch"))
}

fn node_in(patch: &EnginePatch) -> (NodeId, NodeKind) {
    let node = patch
        .graph
        .nodes
        .iter()
        .find(|n| matches!(n.kind, NodeKind::Metronome { .. }))
        .expect("a metronome node");
    (node.id, node.kind)
}

fn light_of(out: &[Output]) -> Option<Light> {
    out.iter().find_map(|o| match o {
        Output::Notify(Notification::Light { control, light, .. }) if *control == pad() => {
            Some(*light)
        }
        _ => None,
    })
}

fn beat(core: &mut Core, node: NodeId, downbeat: bool) -> Vec<Output> {
    core.handle_engine_event(EngineEvent::Beat {
        node,
        downbeat,
        at_sample: 0,
    })
}

fn ended(core: &mut Core, node: NodeId) -> Vec<Output> {
    core.handle_engine_event(EngineEvent::BeatEnded { node, at_sample: 0 })
}

#[test]
fn it_follows_the_clock_connected_to_it() {
    let mut core = core_with(MetronomeSettings::default());
    let (_, kind) = node(&mut core);
    assert_eq!(
        kind,
        NodeKind::Metronome {
            accent: true,
            clock: Some(MAIN_CLOCK)
        }
    );

    let mut alone = Core::new(120.0);
    alone
        .add_module(
            click(),
            ModuleSettings::Metronome(MetronomeSettings::default()),
        )
        .unwrap();
    let (_, kind) = node(&mut alone);
    assert_eq!(
        kind,
        NodeKind::Metronome {
            accent: true,
            clock: None
        }
    );
    assert_eq!(alone.without_clock(), [click()]);
}

#[test]
fn its_click_is_an_audio_output() {
    let mut core = Core::new(120.0);
    core.add_module(
        click(),
        ModuleSettings::Metronome(MetronomeSettings::default()),
    )
    .unwrap();
    core.connect(Connection::new(
        Point::module(click(), "out"),
        Point::AudioOut(1),
    ))
    .unwrap();
    let patch = core.take_engine_patch().unwrap();
    let (id, _) = node_in(&patch);
    let cable = patch.graph.cables.first().expect("a cable");
    assert_eq!((cable.from.node, cable.from.index), (id, 0));
}

#[test]
fn the_light_flashes_with_each_beat_and_the_first_of_a_bar_stands_out() {
    let mut core = core_with(MetronomeSettings::default());
    let (id, _) = node(&mut core);
    assert_eq!(
        light_of(&core.show_again(pads())),
        Some(Light::solid(Color::Dim))
    );

    let out = beat(&mut core, id, true);
    assert_eq!(light_of(&out), Some(Light::solid(Color::Green)));
    let out = ended(&mut core, id);
    assert_eq!(light_of(&out), Some(Light::solid(Color::Dim)));

    let out = beat(&mut core, id, false);
    assert_eq!(light_of(&out), Some(Light::solid(Color::White)));
    let out = ended(&mut core, id);
    assert_eq!(light_of(&out), Some(Light::solid(Color::Dim)));
}

#[test]
fn without_an_accent_every_beat_looks_the_same() {
    let mut core = core_with(MetronomeSettings { accent: false });
    let (id, kind) = node(&mut core);
    assert!(matches!(kind, NodeKind::Metronome { accent: false, .. }));
    let out = beat(&mut core, id, true);
    assert_eq!(light_of(&out), Some(Light::solid(Color::White)));
}

#[test]
fn a_clock_that_stops_darkens_the_light() {
    let mut core = core_with(MetronomeSettings::default());
    let (id, _) = node(&mut core);
    beat(&mut core, id, true);
    let out = core.handle_engine_event(EngineEvent::Stopped { clock: MAIN_CLOCK });
    assert_eq!(light_of(&out), Some(Light::solid(Color::Dim)));
}

#[test]
fn a_beat_of_another_node_changes_nothing() {
    let mut core = core_with(MetronomeSettings::default());
    let out = beat(&mut core, NodeId(9999), true);
    assert_eq!(light_of(&out), None);
}

#[test]
fn it_is_described_as_it_was_added() {
    let mut core = core_with(MetronomeSettings { accent: false });
    assert_eq!(
        core.module_state(click()),
        Some(ModuleState::Metronome(MetronomeSettings { accent: false }))
    );
    assert_eq!(core.module_state(click()).unwrap().kind(), "metronome");
    let _ = core.take_engine_patch();
}
