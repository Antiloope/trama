// SPDX-License-Identifier: GPL-3.0-or-later

//! The example projects in `examples/`: they open as they are written, and
//! play what they say, offline, with no sound card and no devices.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use trama::project::file::ProjectFile;
use trama::project::{self, Opened};
use trama_core::{Core, Direction, Output, Point, PortKind, Shape};
use trama_engine::{Engine, EngineConfig};
use trama_protocol::{Action, Command, DeviceId, ModuleId};

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

fn open(name: &str) -> Opened {
    let opened = project::open(&example(name)).unwrap();
    assert!(opened.warnings.is_empty(), "{:?}", opened.warnings);
    opened
}

fn module(name: &str) -> ModuleId {
    ModuleId::new(name).unwrap()
}

/// An engine playing `core`'s patch.
fn engine_with(core: &mut Core) -> Engine {
    let mut engine = Engine::new(EngineConfig::new(48_000));
    let patch = core.take_engine_patch().unwrap();
    engine.controller.set_patch(&patch).unwrap();
    engine
}

/// Sends `engine` what the core asks of it.
fn send(engine: &mut Engine, outputs: Vec<Output>) {
    for output in outputs {
        if let Output::Engine(command) = output {
            engine.controller.send(command).unwrap();
        }
    }
}

/// Runs a block with `input` on every frame and returns the last output
/// frame.
fn last_frame(engine: &mut Engine, input: &[f32], outputs: usize) -> Vec<f32> {
    let frames = 2048;
    let input: Vec<f32> = (0..frames).flat_map(|_| input.iter().copied()).collect();
    let mut output = vec![f32::NAN; frames * outputs];
    engine.processor.process(
        &input,
        input.len() / frames,
        &mut output,
        outputs,
        Instant::now(),
    );
    output[(frames - 1) * outputs..].to_vec()
}

#[test]
fn every_example_reads_back_as_it_is_written_and_does_not_save_itself() {
    for name in ["sequencer", "monitor", "synth"] {
        let folder = example(name);
        let opened = open(name);
        assert!(!opened.autosave, "{name} saves itself");
        let written = fs::read_to_string(project::file_path(&folder)).unwrap();
        assert_eq!(
            ProjectFile::describe(&opened.core, opened.autosave).to_yaml(),
            written,
            "{name}/trama.yaml"
        );
        let gear = fs::read_to_string(project::gear_path(&folder)).ok();
        assert_eq!(opened.gear.to_yaml(), gear, "{name}/gear.yaml");
    }
}

#[test]
fn the_sequencer_plays_a_synth_from_a_grid_and_a_gamepad() {
    let Opened { mut core, gear, .. } = open("sequencer");
    let kinds: Vec<_> = gear
        .entries()
        .iter()
        .map(|(name, entry)| format!("{name} {}", entry.kind_name()))
        .collect();
    assert_eq!(
        kinds,
        [
            "audio-in audio-input",
            "pads grid",
            "synth midi-synth",
            "gamepad gamepad"
        ]
    );
    let synth = DeviceId::new("synth").unwrap();
    let patch = core.take_engine_patch().unwrap();
    assert_eq!(patch.clocks[0].midi_to, vec![synth]);
    assert_eq!(patch.step_players[0].midi_to, vec![synth]);
    assert_eq!(patch.step_players[0].pattern.len(), 8);
    let mut engine = Engine::new(EngineConfig::new(48_000));
    engine.controller.set_patch(&patch).unwrap();
    // 64 pads, 4 scene buttons, play, delete, clear and 4 arrows, lit
    // once Trama starts, and the pitch bend centered.
    assert_eq!(core.start().len(), 64 + 4 + 3 + 4 + 1);
}

#[test]
fn the_sequencer_shares_the_grid_with_a_looper() {
    let Opened { core, .. } = open("sequencer");
    let grid = |id: &str, name: &str| {
        core.ports(module(id))
            .unwrap()
            .iter()
            .find(|p| p.name == name && p.direction == Direction::Input)
            .map(|p| p.shape)
    };
    assert_eq!(
        grid("sequencer", "grid"),
        Some(Shape::Grid {
            rows: 4,
            columns: 8
        })
    );
    assert_eq!(
        grid("looper", "clips"),
        Some(Shape::Grid {
            rows: 4,
            columns: 8
        })
    );
    // Every stereo track records inputs 1 and 2 and plays to outputs 1
    // and 2.
    let looper = core.ports(module("looper")).unwrap();
    let jacks = looper.iter().filter(|p| p.kind == PortKind::Audio).count();
    let cabled = core
        .connections()
        .iter()
        .filter(|c| match (&c.from, &c.to) {
            (Point::AudioIn(channel), _) | (_, Point::AudioOut(channel)) => *channel < 2,
            _ => false,
        })
        .count();
    assert_eq!((jacks, cabled), (8 * 4, 8 * 4));
}

#[test]
fn monitoring_starts_muted() {
    let Opened { mut core, .. } = open("monitor");
    core.start();
    let mut engine = engine_with(&mut core);
    assert_eq!(last_frame(&mut engine, &[0.5, 0.5], 2), vec![0.0, 0.0]);
}

#[test]
fn monitoring_plays_each_input_centred_once_turned_up() {
    let Opened { mut core, .. } = open("monitor");
    let start = core.start();
    let mut engine = engine_with(&mut core);
    send(&mut engine, start);
    for (input, action) in [
        ("mute_1", Action::Press { velocity: 1.0 }),
        ("mute_1", Action::Release),
        ("level_1", Action::Move { value: -6.0 }),
        ("mute_2", Action::Press { velocity: 1.0 }),
        ("mute_2", Action::Release),
        ("level_2", Action::Move { value: -6.0 }),
    ] {
        let out = core.handle_command(Command {
            module: module("mix"),
            input,
            cell: None,
            action,
        });
        send(&mut engine, out);
    }
    // The mixer glides to its levels over the first block.
    last_frame(&mut engine, &[0.1, 0.4], 2);
    let last = last_frame(&mut engine, &[0.1, 0.4], 2);
    // Centred, each channel reaches each side 3 dB down.
    let level = 10_f32.powf(-6.0 / 20.0) * std::f32::consts::FRAC_1_SQRT_2;
    for side in last {
        assert!((side - 0.5 * level).abs() < 1e-6, "{side}");
    }

    send(&mut engine, core.shutdown());
    assert_eq!(
        last_frame(&mut engine, &[0.1, 0.4], 2),
        vec![0.0, 0.0],
        "shutting down mutes it"
    );
}

#[test]
fn the_synth_plays_a_bass_line_with_no_gear_at_all() {
    let Opened { mut core, gear, .. } = open("synth");
    assert!(gear.entries().is_empty(), "no devices");
    let start = core.start();
    let mut engine = engine_with(&mut core);
    send(&mut engine, start);
    let silent = last_frame(&mut engine, &[], 2);
    assert_eq!(silent, vec![0.0, 0.0], "it waits for play");
    for action in [Action::Press { velocity: 1.0 }, Action::Release] {
        let out = core.handle_command(Command {
            module: module("clock"),
            input: "play",
            cell: None,
            action,
        });
        send(&mut engine, out);
    }
    let mut loudest = 0.0_f32;
    for _ in 0..24 {
        let frame = last_frame(&mut engine, &[], 2);
        assert_eq!(frame[0], frame[1], "the same on both sides");
        loudest = loudest.max(frame[0].abs());
    }
    assert!(loudest > 0.01, "it plays: {loudest}");
}
