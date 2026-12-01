// SPDX-License-Identifier: GPL-3.0-or-later

//! The sampler, offline: notes from step players and played live, on which
//! sample they sound, on which side, whatever the block size, and how new
//! samples and swaps of the patch reach it.

use std::sync::Arc;
use std::time::Instant;

use trama_engine::{Engine, EngineConfig, EngineError, Pad, Sample};
use trama_protocol::{
    Channel, ClockDescription, EngineCommand, EnginePatch, GraphDescription, MidiMessage, ModuleId,
    NodeId, NodeKind, SamplerSettings, StepNote, StepPlayerDescription,
};

const RATE: u32 = 48_000;
/// At 120 BPM and 48 kHz a sixteenth-note step is 6000 samples.
const STEP: usize = 6000;

const SAMPLER: NodeId = NodeId(1);

fn module(name: &str) -> ModuleId {
    ModuleId::new(name).unwrap()
}

/// The sampler, its left jack to the first channel of the output and its
/// right jack to the second.
fn graph(settings: SamplerSettings) -> GraphDescription {
    let mut graph = GraphDescription::new();
    let sampler = graph.add(SAMPLER, NodeKind::Sampler(settings));
    let left = graph.add(NodeId(100), NodeKind::AudioOutput { channel: 0 });
    let right = graph.add(NodeId(101), NodeKind::AudioOutput { channel: 1 });
    graph.connect(sampler.jack(0), left.jack(0));
    graph.connect(sampler.jack(1), right.jack(0));
    graph
}

/// A clock at 120 BPM and a step player of sixteenth notes, half a step
/// long, playing `pattern` on the sampler.
fn sequenced(pattern: &[Option<u8>]) -> EnginePatch {
    EnginePatch {
        graph: graph(SamplerSettings::default()),
        clocks: vec![ClockDescription {
            id: module("clock"),
            bpm: 120.0,
            beats_per_bar: 4,
            midi_to: Vec::new(),
        }],
        step_players: vec![StepPlayerDescription {
            id: module("seq"),
            clock: module("clock"),
            channel: Channel::ONE,
            pulses_per_step: 6,
            gate_pulses: 3,
            pattern: pattern
                .iter()
                .map(|pitch| {
                    pitch.map(|pitch| StepNote {
                        pitch,
                        velocity: 127,
                    })
                })
                .collect(),
            midi_to: Vec::new(),
            nodes: vec![SAMPLER],
        }],
    }
}

/// A stereo sample whose left side is a sine and whose right side is
/// silent, `frames` long.
fn left_only(frames: usize) -> Arc<Sample> {
    let samples = (0..frames)
        .flat_map(|i| [(i as f32 * 0.01).sin() * 0.5, 0.0])
        .collect();
    Arc::new(Sample::new(2, samples))
}

fn whole(sample: &Arc<Sample>) -> Option<Pad> {
    Some(Pad {
        sample: Arc::clone(sample),
        start: 0,
        end: sample.frames(),
    })
}

/// Runs `frames` frames in blocks of `block`, and returns the left and
/// right channels.
fn run(engine: &mut Engine, frames: usize, block: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut left, mut right) = (Vec::new(), Vec::new());
    while left.len() < frames {
        let mut buffer = vec![0.0; block.min(frames - left.len()) * 2];
        engine
            .processor
            .process(&[], 0, &mut buffer, 2, Instant::now());
        for frame in buffer.chunks(2) {
            left.push(frame[0]);
            right.push(frame[1]);
        }
    }
    (left, right)
}

fn first_sound(samples: &[f32]) -> Option<usize> {
    samples.iter().position(|&s| s != 0.0)
}

#[test]
fn a_step_plays_its_pad_on_its_sample_and_side() {
    let mut engine = Engine::new(EngineConfig::new(RATE));
    // Steps 2 and 4 play pads 2 and 1.
    engine
        .controller
        .set_patch(&sequenced(&[None, Some(37), None, Some(36)]))
        .unwrap();
    let kick = left_only(1000);
    engine
        .controller
        .set_pads(SAMPLER, vec![whole(&kick), whole(&kick)])
        .unwrap();
    engine
        .controller
        .send(EngineCommand::Play {
            clock: module("clock"),
        })
        .unwrap();
    let (left, right) = run(&mut engine, 4 * STEP, 512);
    // A sine starts at 0.0, so the first sound is a frame after the step.
    assert_eq!(first_sound(&left), Some(STEP + 1));
    let after = STEP + 1000;
    assert_eq!(
        first_sound(&left[after..]).map(|i| i + after),
        Some(3 * STEP + 1)
    );
    assert!(right.iter().all(|&s| s == 0.0));
}

#[test]
fn it_sounds_the_same_at_every_block_size() {
    let render = |block| {
        let mut engine = Engine::new(EngineConfig::new(RATE));
        engine
            .controller
            .set_patch(&sequenced(&[Some(36), Some(37), Some(36), None]))
            .unwrap();
        let sample = left_only(9000);
        engine
            .controller
            .set_pads(
                SAMPLER,
                vec![
                    whole(&sample),
                    Some(Pad {
                        sample: Arc::clone(&sample),
                        start: 4000,
                        end: 8000,
                    }),
                ],
            )
            .unwrap();
        engine
            .controller
            .send(EngineCommand::Play {
                clock: module("clock"),
            })
            .unwrap();
        run(&mut engine, 5 * STEP, block).0
    };
    let reference = render(1024);
    assert!(reference.iter().any(|&s| s != 0.0));
    for block in [64, 1000, 4096] {
        assert_eq!(render(block), reference, "blocks of {block}");
    }
}

#[test]
fn a_note_played_live_sounds_at_the_next_block() {
    let mut engine = Engine::new(EngineConfig::new(RATE));
    engine
        .controller
        .set_patch(&EnginePatch::from(graph(SamplerSettings::default())))
        .unwrap();
    engine
        .controller
        .set_pads(SAMPLER, vec![whole(&left_only(4800))])
        .unwrap();
    run(&mut engine, 256, 256);
    engine
        .controller
        .send(EngineCommand::PlayMidi {
            node: SAMPLER,
            message: MidiMessage::NoteOn {
                channel: Channel::ONE,
                note: 36,
                velocity: 127,
            },
        })
        .unwrap();
    let (left, _) = run(&mut engine, 512, 256);
    assert_eq!(first_sound(&left), Some(1));
}

#[test]
fn pads_for_a_sampler_the_patch_lacks_are_ignored() {
    let mut engine = Engine::new(EngineConfig::new(RATE));
    let sample = left_only(4800);
    // Sent before the patch that has the sampler, so nothing plays them.
    engine
        .controller
        .set_pads(SAMPLER, vec![whole(&sample)])
        .unwrap();
    engine
        .controller
        .set_patch(&EnginePatch::from(graph(SamplerSettings::default())))
        .unwrap();
    engine
        .controller
        .send(EngineCommand::PlayMidi {
            node: SAMPLER,
            message: MidiMessage::NoteOn {
                channel: Channel::ONE,
                note: 36,
                velocity: 127,
            },
        })
        .unwrap();
    let held = Arc::downgrade(&sample);
    drop(sample);
    let (left, _) = run(&mut engine, 1024, 256);
    assert!(left.iter().all(|&s| s == 0.0));
    // The controller freed them, and the sample nothing holds any more.
    while engine.controller.next_event().is_some() {}
    assert!(held.upgrade().is_none());
}

#[test]
fn a_swap_keeps_the_pads() {
    let mut engine = Engine::new(EngineConfig::new(RATE));
    let patch = EnginePatch::from(graph(SamplerSettings::default()));
    engine.controller.set_patch(&patch).unwrap();
    engine
        .controller
        .set_pads(SAMPLER, vec![whole(&left_only(4800))])
        .unwrap();
    let louder = EnginePatch::from(graph(SamplerSettings {
        level: 6.0,
        ..SamplerSettings::default()
    }));
    engine.controller.set_patch(&louder).unwrap();
    engine
        .controller
        .send(EngineCommand::PlayMidi {
            node: SAMPLER,
            message: MidiMessage::NoteOn {
                channel: Channel::ONE,
                note: 36,
                velocity: 127,
            },
        })
        .unwrap();
    let (left, _) = run(&mut engine, 1024, 256);
    assert!(left.iter().any(|&s| s != 0.0));
}

#[test]
fn pads_beyond_their_sample_are_refused() {
    let mut engine = Engine::new(EngineConfig::new(RATE));
    let sample = left_only(100);
    let pad = |start, end| {
        Some(Pad {
            sample: Arc::clone(&sample),
            start,
            end,
        })
    };
    for (start, end) in [(0, 101), (50, 50)] {
        assert_eq!(
            engine
                .controller
                .set_pads(SAMPLER, vec![None, pad(start, end)]),
            Err(EngineError::InvalidPad {
                node: SAMPLER,
                pad: 1
            })
        );
    }
}

#[test]
fn a_sampler_that_cannot_play_is_refused() {
    let mut engine = Engine::new(EngineConfig::new(RATE));
    let patch = EnginePatch::from(graph(SamplerSettings {
        rows: 0,
        ..SamplerSettings::default()
    }));
    assert_eq!(
        engine.controller.set_patch(&patch),
        Err(EngineError::InvalidSampler(SAMPLER))
    );
}
