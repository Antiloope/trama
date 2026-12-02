// SPDX-License-Identifier: GPL-3.0-or-later

//! The audio thread must never allocate memory. This test replaces the
//! memory allocator with one that aborts the test if anything allocates
//! inside `assert_no_alloc`.

use std::sync::Arc;
use std::time::Instant;

use assert_no_alloc::{AllocDisabler, assert_no_alloc};
use trama_engine::{Engine, EngineConfig, Pad, Sample};
use trama_protocol::EngineEvent;
use trama_protocol::{
    Channel, ClockDescription, DeviceId, EngineCommand, EnginePatch, GraphDescription,
    MAX_MIXER_CHANNELS, MidiMessage, MixerSettings, ModuleId, NodeId, NodeKind, SamplerMode,
    SamplerPlay, SamplerSettings, StepNote, StepPlayerDescription, SynthParam, SynthSettings,
    TakeAction, TrackAction, TrackState,
};

#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

fn module(name: &str) -> ModuleId {
    ModuleId::new(name).unwrap()
}

fn device(name: &str) -> DeviceId {
    DeviceId::new(name).unwrap()
}

/// Every input channel through a gain to every output channel. The gains
/// have the same ids in every patch, so swaps carry their levels over.
fn graph(channels: u16) -> GraphDescription {
    let mut graph = GraphDescription::new();
    let outputs: Vec<NodeId> = (0..channels)
        .map(|c| {
            graph.add(
                NodeId(100 + u32::from(c)),
                NodeKind::AudioOutput { channel: c },
            )
        })
        .collect();
    for c in 0..channels {
        let input = graph.add(NodeId(u32::from(c)), NodeKind::AudioInput { channel: c });
        let gain = graph.add(
            NodeId(50 + u32::from(c)),
            NodeKind::Gain {
                gain: 0.5,
                muted: false,
            },
        );
        graph.connect(input.jack(0), gain.jack(0));
        for output in &outputs {
            graph.connect(gain.jack(0), output.jack(0));
        }
    }
    graph
}

/// Two clocks and several step players of different lengths and rates.
/// Each round moves things around: a player changes devices or leaves,
/// a clock loses a device, so swaps release notes and send stops.
fn patch(round: u32) -> EnginePatch {
    let devices = [device("bass"), device("lead"), device("drums")];
    let player =
        |id: &str, clock: &str, steps: usize, pulses: u32, to: &[DeviceId]| StepPlayerDescription {
            id: module(id),
            clock: module(clock),
            channel: Channel::from_number(1 + steps as u8 % 16).unwrap(),
            pulses_per_step: pulses,
            gate_pulses: pulses / 2,
            pattern: (0..steps)
                .map(|step| {
                    Some(StepNote {
                        pitch: 40 + step as u8,
                        velocity: 100,
                    })
                })
                .collect(),
            midi_to: to.to_vec(),
            nodes: Vec::new(),
        };
    let mut step_players = vec![
        player("bass", "clock", 8, 6, &devices[..1 + round as usize % 2]),
        player("lead", "clock", 5, 3, &devices[1..2]),
        player("drums", "half", 16, 6, &devices[2..]),
    ];
    if round.is_multiple_of(3) {
        step_players.remove(1);
    }
    EnginePatch {
        graph: graph(2 + (round % 2) as u16),
        clocks: vec![
            ClockDescription {
                id: module("clock"),
                bpm: 174.0,
                beats_per_bar: 4,
                midi_to: devices[..1 + round as usize % 3].to_vec(),
            },
            ClockDescription {
                id: module("half"),
                bpm: 87.0,
                beats_per_bar: 4,
                midi_to: Vec::new(),
            },
        ],
        step_players,
    }
}

#[test]
fn processing_never_allocates() {
    let mut engine = Engine::new(EngineConfig::new(48_000));
    let input = vec![0.25_f32; 512 * 2];
    let mut output = vec![0.0_f32; 512 * 2];
    let mut long_input = vec![0.1_f32; 5000 * 2];
    let mut long_output = vec![0.0_f32; 5000 * 2];
    engine.controller.set_patch(&patch(1)).unwrap();
    for clock in ["clock", "half"] {
        engine
            .controller
            .send(EngineCommand::Play {
                clock: module(clock),
            })
            .unwrap();
    }
    // Patches and commands queued together, so swaps happen inside the
    // test, between commands, while notes are held and gains glide.
    for round in 0..7 {
        engine.controller.set_patch(&patch(round)).unwrap();
        for command in [
            EngineCommand::SetGain {
                node: NodeId(50),
                gain: 0.1 * round as f32,
            },
            EngineCommand::SetMuted {
                node: NodeId(51),
                muted: round % 2 == 0,
            },
            EngineCommand::SetStep {
                player: module("bass"),
                step: round as u8,
                note: None,
            },
            EngineCommand::SetTempo {
                clock: module("half"),
                bpm: 80.0 + f64::from(round),
            },
        ] {
            engine.controller.send(command).unwrap();
        }
    }
    for command in [
        EngineCommand::SetGain {
            node: NodeId(50),
            gain: 0.5,
        },
        EngineCommand::SetMuted {
            node: NodeId(51),
            muted: false,
        },
    ] {
        engine.controller.send(command).unwrap();
    }

    let processor = &mut engine.processor;
    assert_no_alloc(|| {
        // About a minute of audio: enough to fill the MIDI queue, which
        // nobody empties here, so dropping messages is also covered.
        for _ in 0..6000 {
            processor.process(&input, 2, &mut output, 2, Instant::now());
        }
        // Longer than the graph runs at once.
        processor.process(&long_input, 2, &mut long_output, 2, Instant::now());
        long_input[0] = f32::NAN;
        processor.process(&long_input, 2, &mut long_output, 2, Instant::now());
    });
    assert!(processor.dropped_messages() > 0);
    assert!(output.iter().all(|s| *s == 0.25));
    // The controller frees the patches the processor handed back.
    while engine.controller.next_event().is_some() {}
    engine.controller.set_patch(&patch(0)).unwrap();
}

#[test]
fn stopping_never_allocates() {
    let mut engine = Engine::new(EngineConfig::new(48_000));
    let mut output = vec![0.0_f32; 256 * 2];
    engine.controller.set_patch(&patch(1)).unwrap();
    for clock in ["clock", "half"] {
        engine
            .controller
            .send(EngineCommand::Play {
                clock: module(clock),
            })
            .unwrap();
    }
    let processor = &mut engine.processor;
    assert_no_alloc(|| {
        for _ in 0..10 {
            processor.process(&[], 0, &mut output, 2, Instant::now());
        }
    });
    for clock in ["clock", "half"] {
        engine
            .controller
            .send(EngineCommand::Stop {
                clock: module(clock),
            })
            .unwrap();
    }
    let processor = &mut engine.processor;
    assert_no_alloc(|| {
        processor.process(&[], 0, &mut output, 2, Instant::now());
    });
}

/// Two loopers on the first two input channels: one follows the clock,
/// with two stereo tracks that share four seconds of memory, the other
/// follows none and has two seconds.
fn looper_patch() -> EnginePatch {
    let mut graph = GraphDescription::new();
    let inputs: Vec<NodeId> = (0..2)
        .map(|c| graph.add(NodeId(c), NodeKind::AudioInput { channel: c as u16 }))
        .collect();
    let synced = graph.add(
        NodeId(200),
        NodeKind::Looper {
            tracks: 2,
            scenes: 2,
            channels: 2,
            seconds: 4,
            synced: true,
            clock: Some(module("clock")),
        },
    );
    let free = graph.add(
        NodeId(201),
        NodeKind::Looper {
            tracks: 1,
            scenes: 1,
            channels: 1,
            seconds: 2,
            synced: false,
            clock: None,
        },
    );
    let output = graph.add(NodeId(100), NodeKind::AudioOutput { channel: 0 });
    for jack in 0..4 {
        graph.connect(inputs[usize::from(jack % 2)].jack(0), synced.jack(jack));
        graph.connect(synced.jack(jack), output.jack(0));
    }
    graph.connect(inputs[0].jack(0), free.jack(0));
    graph.connect(free.jack(0), output.jack(0));
    EnginePatch {
        graph,
        clocks: vec![ClockDescription {
            id: module("clock"),
            bpm: 174.0,
            beats_per_bar: 4,
            midi_to: Vec::new(),
        }],
        step_players: Vec::new(),
    }
}

#[test]
fn loopers_never_allocate() {
    let mut engine = Engine::new(EngineConfig::new(48_000));
    let input: Vec<f32> = (0..512 * 2).map(|i| (i as f32 * 0.01).sin()).collect();
    let mut output = vec![0.0_f32; 512 * 2];
    engine.controller.set_patch(&looper_patch()).unwrap();
    let queue = |node: u32, track: u8, action: Option<TrackAction>| EngineCommand::QueueTrack {
        node: NodeId(node),
        track,
        action,
    };
    let record = |scene| Some(TrackAction::Record { scene });
    let play = |scene| Some(TrackAction::Play { scene });
    let rounds = [
        vec![
            EngineCommand::SetLatency { frames: 300 },
            EngineCommand::Play {
                clock: module("clock"),
            },
            queue(200, 0, record(0)),
            queue(200, 1, record(1)),
            queue(201, 0, record(0)),
        ],
        vec![
            queue(201, 0, play(0)),
            queue(200, 0, play(0)),
            EngineCommand::SetTempo {
                clock: module("clock"),
                bpm: 90.0,
            },
        ],
        vec![
            EngineCommand::DeleteClip {
                node: NodeId(200),
                track: 1,
                scene: 1,
            },
            queue(201, 0, record(0)),
            queue(200, 0, record(1)),
            queue(200, 1, None),
        ],
        vec![
            EngineCommand::Stop {
                clock: module("clock"),
            },
            queue(201, 0, Some(TrackAction::Stop)),
        ],
    ];
    let mut states = Vec::new();
    let mut copies = Vec::new();
    for (round, commands) in rounds.into_iter().enumerate() {
        for command in commands {
            engine.controller.send(command).unwrap();
        }
        if round == 1 {
            // A swap moves the loopers' memory into the new patch.
            engine.controller.set_patch(&looper_patch()).unwrap();
        }
        let processor = &mut engine.processor;
        assert_no_alloc(|| {
            // Three seconds: the memory fills up.
            for _ in 0..300 {
                processor.process(&input, 2, &mut output, 2, Instant::now());
            }
        });
        while let Some(event) = engine.controller.next_event() {
            match event {
                EngineEvent::Track { node, state, .. } => states.push((node.0, state)),
                // The next rounds copy every clip recorded, while they
                // record and play.
                EngineEvent::Clip {
                    node,
                    track,
                    scene,
                    frames,
                    bars,
                } if frames > 0 => {
                    engine
                        .controller
                        .copy_clip(node, track, scene, frames, bars)
                        .unwrap();
                }
                _ => {}
            }
        }
        while let Some(copy) = engine.controller.next_copy() {
            copies.push(copy.is_ok());
        }
    }
    assert!(output.iter().all(|s| s.is_finite()));
    assert!(copies.contains(&true), "{copies:?}");
    // Both loopers recorded until their memory was full, played, and
    // stopped.
    for node in [200, 201] {
        for state in [
            TrackState::Recording { scene: 0 },
            TrackState::Playing { scene: 0 },
            TrackState::Stopped,
        ] {
            assert!(states.contains(&(node, state)), "{node}: {state:?}");
        }
    }
}

/// Two synths: one played by a step player, with as many voices as the
/// round says, the other played live, with two voices for chords of more
/// notes, so voices are taken from notes that still sound.
fn synth_patch(round: u32) -> EnginePatch {
    let mut graph = GraphDescription::new();
    let output = graph.add(NodeId(100), NodeKind::AudioOutput { channel: 0 });
    let settings = SynthSettings {
        voices: 1 + round as u8 % 4,
        noise: 0.1,
        lfo_filter: 1.0,
        ..SynthSettings::default()
    };
    let played = graph.add(NodeId(300), NodeKind::Synth(settings));
    let live = graph.add(
        NodeId(301),
        NodeKind::Synth(SynthSettings {
            voices: 2,
            ..settings
        }),
    );
    graph.connect(played.jack(0), output.jack(0));
    graph.connect(live.jack(0), output.jack(0));
    EnginePatch {
        graph,
        clocks: vec![ClockDescription {
            id: module("clock"),
            bpm: 300.0,
            beats_per_bar: 4,
            midi_to: Vec::new(),
        }],
        step_players: vec![StepPlayerDescription {
            id: module("seq"),
            clock: module("clock"),
            channel: Channel::ONE,
            pulses_per_step: 3,
            gate_pulses: 2 + round % 2,
            pattern: (0..16)
                .map(|step| {
                    Some(StepNote {
                        pitch: 36 + step * 3,
                        velocity: 90,
                    })
                })
                .collect(),
            midi_to: vec![device("bass")],
            nodes: vec![NodeId(300)],
        }],
    }
}

#[test]
fn synths_never_allocate() {
    let mut engine = Engine::new(EngineConfig::new(48_000));
    let mut output = vec![0.0_f32; 256];
    engine.controller.set_patch(&synth_patch(0)).unwrap();
    engine
        .controller
        .send(EngineCommand::Play {
            clock: module("clock"),
        })
        .unwrap();
    let live = |message| EngineCommand::PlayMidi {
        node: NodeId(301),
        message,
    };
    let control = |controller, value| {
        live(MidiMessage::ControlChange {
            channel: Channel::ONE,
            controller,
            value,
        })
    };
    for round in 0..6_u32 {
        // Every round queues more notes than a block holds, so some are
        // dropped.
        for note in 0..300_u16 {
            let note = (40 + note % 40) as u8;
            engine
                .controller
                .send(live(MidiMessage::NoteOn {
                    channel: Channel::ONE,
                    note,
                    velocity: 100,
                }))
                .unwrap();
        }
        for command in [
            control(64, if round % 2 == 0 { 127 } else { 0 }),
            control(1, 30 * round as u8),
            live(MidiMessage::PitchBend {
                channel: Channel::ONE,
                value: 4000 * round as u16,
            }),
            live(MidiMessage::NoteOff {
                channel: Channel::ONE,
                note: 41,
                velocity: 0,
            }),
            EngineCommand::SetSynth {
                node: NodeId(300),
                param: SynthParam::Cutoff,
                value: 200.0 * (round + 1) as f32,
            },
            EngineCommand::SetSynth {
                node: NodeId(301),
                param: SynthParam::Osc1,
                value: round as f32,
            },
        ] {
            engine.controller.send(command).unwrap();
        }
        if round == 5 {
            engine.controller.send(control(123, 0)).unwrap();
        }
        // A swap keeps both synths, with other voices.
        engine.controller.set_patch(&synth_patch(round)).unwrap();
        let processor = &mut engine.processor;
        assert_no_alloc(|| {
            for _ in 0..200 {
                processor.process(&[], 0, &mut output, 1, Instant::now());
            }
        });
        while engine.controller.next_event().is_some() {}
    }
    assert!(engine.processor.dropped_messages() > 0);
    assert!(output.iter().all(|s| s.is_finite()));
}

/// Two samplers: one of pads, played by a step player on every pad, with
/// as many voices as the round says, the other melodic and played live.
fn sampler_patch(round: u32) -> EnginePatch {
    let mut graph = GraphDescription::new();
    let left = graph.add(NodeId(100), NodeKind::AudioOutput { channel: 0 });
    let right = graph.add(NodeId(101), NodeKind::AudioOutput { channel: 1 });
    let pads = graph.add(
        NodeId(400),
        NodeKind::Sampler(SamplerSettings {
            voices: 1 + round as u8 % 3,
            play: if round.is_multiple_of(2) {
                SamplerPlay::OneShot
            } else {
                SamplerPlay::Held
            },
            ..SamplerSettings::default()
        }),
    );
    let melodic = graph.add(
        NodeId(401),
        NodeKind::Sampler(SamplerSettings {
            mode: SamplerMode::Melodic,
            play: SamplerPlay::Held,
            root: 60,
            voices: 3,
            ..SamplerSettings::default()
        }),
    );
    for sampler in [pads, melodic] {
        graph.connect(sampler.jack(0), left.jack(0));
        graph.connect(sampler.jack(1), right.jack(0));
    }
    EnginePatch {
        graph,
        clocks: vec![ClockDescription {
            id: module("clock"),
            bpm: 300.0,
            beats_per_bar: 4,
            midi_to: Vec::new(),
        }],
        step_players: vec![StepPlayerDescription {
            id: module("seq"),
            clock: module("clock"),
            channel: Channel::ONE,
            pulses_per_step: 3,
            gate_pulses: 2,
            pattern: (0..16)
                .map(|step| {
                    Some(StepNote {
                        pitch: 36 + step,
                        velocity: 100,
                    })
                })
                .collect(),
            midi_to: Vec::new(),
            nodes: vec![NodeId(400)],
        }],
    }
}

/// `frames` of a mono or stereo sample, shared by `pads` pads in slices.
fn sliced(channels: u8, frames: usize, pads: usize) -> Vec<Option<Pad>> {
    let sample = Arc::new(Sample::new(
        channels,
        (0..frames * usize::from(channels))
            .map(|i| (i as f32 * 0.003).sin())
            .collect(),
    ));
    let slice = frames / pads;
    (0..pads)
        .map(|pad| {
            Some(Pad {
                sample: Arc::clone(&sample),
                start: pad * slice,
                end: (pad + 1) * slice,
            })
        })
        .collect()
}

#[test]
fn samplers_never_allocate() {
    let mut engine = Engine::new(EngineConfig::new(48_000));
    let mut output = vec![0.0_f32; 256 * 2];
    engine.controller.set_patch(&sampler_patch(0)).unwrap();
    engine
        .controller
        .send(EngineCommand::Play {
            clock: module("clock"),
        })
        .unwrap();
    let live = |message| EngineCommand::PlayMidi {
        node: NodeId(401),
        message,
    };
    for round in 0..6_u32 {
        // New samples while the old ones play, before and after a swap.
        engine
            .controller
            .set_pads(NodeId(400), sliced(1 + round as u8 % 2, 24_000, 16))
            .unwrap();
        engine
            .controller
            .set_pads(NodeId(401), sliced(2, 48_000, 1))
            .unwrap();
        for note in 0..300_u16 {
            engine
                .controller
                .send(live(MidiMessage::NoteOn {
                    channel: Channel::ONE,
                    note: (48 + note % 24) as u8,
                    velocity: 100,
                }))
                .unwrap();
        }
        for command in [
            live(MidiMessage::ControlChange {
                channel: Channel::ONE,
                controller: 64,
                value: if round % 2 == 0 { 127 } else { 0 },
            }),
            live(MidiMessage::PitchBend {
                channel: Channel::ONE,
                value: 3000 * round as u16,
            }),
            live(MidiMessage::NoteOff {
                channel: Channel::ONE,
                note: 50,
                velocity: 0,
            }),
            EngineCommand::SetSamplerLevel {
                node: NodeId(400),
                level: -3.0 * round as f32,
            },
        ] {
            engine.controller.send(command).unwrap();
        }
        if round == 5 {
            engine
                .controller
                .send(live(MidiMessage::ControlChange {
                    channel: Channel::ONE,
                    controller: 123,
                    value: 0,
                }))
                .unwrap();
        }
        engine.controller.set_patch(&sampler_patch(round)).unwrap();
        let processor = &mut engine.processor;
        assert_no_alloc(|| {
            for _ in 0..200 {
                processor.process(&[], 0, &mut output, 2, Instant::now());
            }
        });
        // The controller frees the pads handed back, and the samples
        // nothing holds any more.
        while engine.controller.next_event().is_some() {}
    }
    assert!(engine.processor.dropped_messages() > 0);
    assert!(output.iter().all(|s| s.is_finite()));
    assert!(output.iter().any(|&s| s != 0.0));
}

/// Two metronomes on the clock, one with an accent, and, every other
/// round, a third that follows no clock.
fn metronome_patch(round: u32) -> EnginePatch {
    let mut graph = GraphDescription::new();
    let output = graph.add(NodeId(100), NodeKind::AudioOutput { channel: 0 });
    for (id, accent) in [(700, true), (701, false)] {
        let click = graph.add(
            NodeId(id),
            NodeKind::Metronome {
                accent,
                clock: Some(module("clock")),
            },
        );
        graph.connect(click.jack(0), output.jack(0));
    }
    if round.is_multiple_of(2) {
        let alone = graph.add(
            NodeId(702),
            NodeKind::Metronome {
                accent: true,
                clock: None,
            },
        );
        graph.connect(alone.jack(0), output.jack(0));
    }
    EnginePatch {
        graph,
        clocks: vec![ClockDescription {
            id: module("clock"),
            bpm: 300.0,
            beats_per_bar: 4,
            midi_to: Vec::new(),
        }],
        step_players: Vec::new(),
    }
}

#[test]
fn metronomes_never_allocate() {
    let mut engine = Engine::new(EngineConfig::new(48_000));
    let mut output = vec![0.0_f32; 256];
    let mut long_output = vec![0.0_f32; 5000];
    engine.controller.set_patch(&metronome_patch(0)).unwrap();
    for round in 0..6_u32 {
        for command in [
            EngineCommand::Play {
                clock: module("clock"),
            },
            EngineCommand::SetTempo {
                clock: module("clock"),
                bpm: 60.0 + 40.0 * f64::from(round),
            },
            EngineCommand::Stop {
                clock: module("clock"),
            },
            EngineCommand::Play {
                clock: module("clock"),
            },
        ] {
            engine.controller.send(command).unwrap();
        }
        engine
            .controller
            .set_patch(&metronome_patch(round))
            .unwrap();
        let processor = &mut engine.processor;
        assert_no_alloc(|| {
            for _ in 0..200 {
                processor.process(&[], 0, &mut output, 1, Instant::now());
            }
            processor.process(&[], 0, &mut long_output, 1, Instant::now());
        });
        while engine.controller.next_event().is_some() {}
    }
    assert!(output.iter().all(|s| s.is_finite()));
    assert!(long_output.iter().any(|&s| s != 0.0));
}

/// A stereo recorder between the inputs and the outputs, and, every other
/// round, a mono one listening to the first input, which then leaves.
fn recorder_patch(round: u32) -> EnginePatch {
    let mut graph = GraphDescription::new();
    let stereo = graph.add(NodeId(600), NodeKind::Recorder { channels: 2 });
    for c in 0..2_u16 {
        let input = graph.add(NodeId(u32::from(c)), NodeKind::AudioInput { channel: c });
        let output = graph.add(
            NodeId(100 + u32::from(c)),
            NodeKind::AudioOutput { channel: c },
        );
        graph.connect(input.jack(0), stereo.jack(c));
        graph.connect(stereo.jack(c), output.jack(0));
    }
    if round.is_multiple_of(2) {
        let mono = graph.add(NodeId(601), NodeKind::Recorder { channels: 1 });
        graph.connect(NodeId(0).jack(0), mono.jack(0));
    }
    EnginePatch::from(graph)
}

#[test]
fn recorders_never_allocate() {
    let mut engine = Engine::new(EngineConfig::new(48_000));
    let input = vec![0.25_f32; 300 * 2];
    let mut output = vec![0.0_f32; 300 * 2];
    let mut long_input = vec![0.1_f32; 5000 * 2];
    let mut long_output = vec![0.0_f32; 5000 * 2];
    for round in 0..6_u32 {
        engine.controller.set_patch(&recorder_patch(round)).unwrap();
        let actions = [
            TakeAction::Start,
            TakeAction::Pause,
            TakeAction::Resume,
            TakeAction::Keep,
            TakeAction::Stop,
        ];
        let together: Vec<EngineCommand> = [600, 601]
            .map(|node| EngineCommand::Take {
                node: NodeId(node),
                action: actions[round as usize % actions.len()],
            })
            .into_iter()
            .chain([EngineCommand::MarkTapes { id: round }])
            .collect();
        engine.controller.send_all(&together).unwrap();
        let processor = &mut engine.processor;
        assert_no_alloc(|| {
            // Nobody reads the tapes here, so they fill up and pieces are
            // lost too.
            for _ in 0..500 {
                processor.process(&input, 2, &mut output, 2, Instant::now());
            }
            long_input[round as usize] = f32::NAN;
            processor.process(&long_input, 2, &mut long_output, 2, Instant::now());
        });
        // The controller frees the patches handed back, and the tapes of
        // the recorders that left.
        while engine.controller.next_event().is_some() {}
        drop(engine.controller.take_tapes());
    }
    assert!(engine.processor.dropped_messages() > 0);
    assert!(output.iter().all(|&s| s == 0.25));
}

/// A mixer of a mono and a stereo channel between the inputs and the
/// outputs, which gains a third channel every other round.
fn mixer_patch(round: u32) -> EnginePatch {
    let mut graph = GraphDescription::new();
    let mut stereo = [false; MAX_MIXER_CHANNELS];
    stereo[1] = true;
    let mixer = graph.add(
        NodeId(800),
        NodeKind::Mixer(MixerSettings {
            channels: 2 + (round % 2) as u8,
            stereo,
            to_main: [[0.7, 0.7]; MAX_MIXER_CHANNELS],
            main: 1.0,
        }),
    );
    let jacks = if round.is_multiple_of(2) { 3 } else { 4 };
    for jack in 0..jacks {
        let input = graph.add(
            NodeId(u32::from(jack)),
            NodeKind::AudioInput { channel: jack % 2 },
        );
        graph.connect(input.jack(0), mixer.jack(jack));
    }
    for side in 0..2_u16 {
        let output = graph.add(
            NodeId(100 + u32::from(side)),
            NodeKind::AudioOutput { channel: side },
        );
        graph.connect(mixer.jack(side), output.jack(0));
    }
    EnginePatch::from(graph)
}

#[test]
fn mixers_never_allocate() {
    let mut engine = Engine::new(EngineConfig::new(48_000));
    let input = vec![0.25_f32; 300 * 2];
    let mut output = vec![0.0_f32; 300 * 2];
    let mut long_input = vec![0.1_f32; 5000 * 2];
    let mut long_output = vec![0.0_f32; 5000 * 2];
    for round in 0..6_u32 {
        engine.controller.set_patch(&mixer_patch(round)).unwrap();
        let level = round as f32 / 4.0;
        let commands: Vec<EngineCommand> = (0..4)
            .map(|channel| EngineCommand::SetMixerChannel {
                node: NodeId(800),
                channel,
                left: level,
                right: 1.0 - level,
            })
            .chain([EngineCommand::SetMixerMain {
                node: NodeId(800),
                gain: 1.0 + level,
            }])
            .collect();
        engine.controller.send_all(&commands).unwrap();
        let processor = &mut engine.processor;
        assert_no_alloc(|| {
            for _ in 0..200 {
                processor.process(&input, 2, &mut output, 2, Instant::now());
            }
            long_input[round as usize] = f32::NAN;
            processor.process(&long_input, 2, &mut long_output, 2, Instant::now());
        });
        while engine.controller.next_event().is_some() {}
    }
    assert!(output.iter().all(|s| s.is_finite()));
    assert!(output.iter().any(|&s| s != 0.0));
}
