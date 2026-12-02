// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline tests of recorders: what reaches one goes out as it came, its
//! tape holds every sample it heard, and the engine reports the sample
//! each take starts, pauses, resumes and stops on.

use std::thread;
use std::time::{Duration, Instant};

use trama_engine::{Engine, EngineConfig, EngineError, PIECE_FRAMES, Tape, TapeMark};
use trama_protocol::{
    EngineCommand, EngineEvent, EnginePatch, GraphDescription, NodeId, NodeKind, TakeAction,
};

const SAMPLE_RATE: u32 = 48_000;
const RECORDER: NodeId = NodeId(5);

fn engine() -> Engine {
    Engine::new(EngineConfig::new(SAMPLE_RATE))
}

/// Interleaved noise for `channels` channels, the same on every run.
fn noise(frames: usize, channels: usize) -> Vec<f32> {
    let mut state: u32 = 0x8765_4321;
    (0..frames * channels)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / (1 << 23) as f32 - 1.0
        })
        .collect()
}

/// Every input channel into the recorder `id`, which plays to the output
/// channel of the same number. With `gain`, a gain node in the graph too,
/// so another patch can differ from this one.
fn recording(id: NodeId, channels: u8, gain: bool) -> EnginePatch {
    let mut graph = GraphDescription::new();
    let recorder = graph.add(id, NodeKind::Recorder { channels });
    for c in 0..u16::from(channels) {
        let input = graph.add(
            NodeId(100 + u32::from(c)),
            NodeKind::AudioInput { channel: c },
        );
        let output = graph.add(
            NodeId(200 + u32::from(c)),
            NodeKind::AudioOutput { channel: c },
        );
        graph.connect(input.jack(0), recorder.jack(c));
        graph.connect(recorder.jack(c), output.jack(0));
    }
    if gain {
        graph.add(
            NodeId(300),
            NodeKind::Gain {
                gain: 1.0,
                muted: false,
            },
        );
    }
    EnginePatch::from(graph)
}

/// Runs all of `input` through the engine in blocks of `block` frames and
/// returns everything it output.
fn run(engine: &mut Engine, input: &[f32], channels: usize, block: usize) -> Vec<f32> {
    let frames = input.len() / channels;
    let mut output = vec![f32::NAN; frames * channels];
    let mut start = 0;
    while start < frames {
        let end = (start + block).min(frames);
        engine.processor.process(
            &input[start * channels..end * channels],
            channels,
            &mut output[start * channels..end * channels],
            channels,
            Instant::now(),
        );
        start = end;
    }
    output
}

/// Everything heard on `tape`, and the sample each piece of it starts on.
fn read(tape: &mut Tape) -> (Vec<f32>, Vec<u64>) {
    let mut samples = Vec::new();
    let mut starts = Vec::new();
    while let Some(piece) = tape.read() {
        if piece.mark.is_none() {
            starts.push(piece.start);
            samples.extend_from_slice(piece.samples());
        }
    }
    (samples, starts)
}

/// Everything on `tape`: the marks with their samples, and the pieces of
/// what it heard as their first and last samples.
fn marks(tape: &mut Tape) -> Vec<(u64, Option<TapeMark>, usize)> {
    std::iter::from_fn(|| tape.read())
        .map(|piece| (piece.start, piece.mark, piece.frames()))
        .collect()
}

fn events(engine: &mut Engine) -> Vec<EngineEvent> {
    std::iter::from_fn(|| engine.controller.next_event()).collect()
}

#[test]
fn what_reaches_a_recorder_goes_out_as_it_came() {
    for channels in [1, 2] {
        let input = noise(5000, usize::from(channels));
        for block in [1, 100, 1024, 1500] {
            let mut engine = engine();
            engine
                .controller
                .set_patch(&recording(RECORDER, channels, false))
                .unwrap();
            let output = run(&mut engine, &input, usize::from(channels), block);
            assert_eq!(output, input, "{channels} channels, block {block}");
        }
    }
}

#[test]
fn the_tape_holds_every_sample_from_the_first_block_on() {
    for channels in [1, 2] {
        let frames = 10 * PIECE_FRAMES + 37;
        let input = noise(frames, usize::from(channels));
        for block in [1, 100, 1024, 1500] {
            let mut engine = engine();
            engine
                .controller
                .set_patch(&recording(RECORDER, channels, false))
                .unwrap();
            let mut tapes = engine.controller.take_tapes();
            assert_eq!(tapes.len(), 1);
            assert_eq!(tapes[0].node, RECORDER);
            assert_eq!(tapes[0].channels, channels);
            assert_eq!(tapes[0].sample_rate, SAMPLE_RATE);
            run(&mut engine, &input, usize::from(channels), block);
            let (samples, starts) = read(&mut tapes[0]);
            // A piece goes on the tape once it is full.
            let whole = frames / PIECE_FRAMES * PIECE_FRAMES;
            assert_eq!(
                samples,
                input[..whole * usize::from(channels)],
                "{channels} channels, block {block}"
            );
            let expected: Vec<u64> = (0..frames / PIECE_FRAMES)
                .map(|piece| (piece * PIECE_FRAMES) as u64)
                .collect();
            assert_eq!(starts, expected);
            assert!(!tapes[0].is_done());
        }
    }
}

#[test]
fn a_sample_that_is_not_a_number_is_silence_on_the_tape() {
    let mut engine = engine();
    engine
        .controller
        .set_patch(&recording(RECORDER, 1, false))
        .unwrap();
    let mut tape = engine.controller.take_tapes().pop().unwrap();
    let mut input = vec![0.5; PIECE_FRAMES];
    input[3] = f32::NAN;
    input[4] = f32::INFINITY;
    run(&mut engine, &input, 1, 64);
    let (samples, _) = read(&mut tape);
    assert_eq!(samples[..3], [0.5; 3]);
    assert_eq!(samples[3..5], [0.0; 2]);
    assert_eq!(samples[5..], [0.5; PIECE_FRAMES - 5]);
}

#[test]
fn takes_happen_at_the_start_of_the_next_block() {
    let mut engine = engine();
    engine
        .controller
        .set_patch(&recording(RECORDER, 1, false))
        .unwrap();
    let mut tape = engine.controller.take_tapes().pop().unwrap();
    let silence = vec![0.0; 3 * 400];
    run(&mut engine, &silence, 1, 512);
    for action in [TakeAction::Start, TakeAction::Pause] {
        engine
            .controller
            .send(EngineCommand::Take {
                node: RECORDER,
                action,
            })
            .unwrap();
    }
    engine
        .controller
        .send(EngineCommand::Take {
            node: NodeId(99),
            action: TakeAction::Stop,
        })
        .unwrap();
    engine
        .controller
        .send(EngineCommand::MarkTapes { id: 7 })
        .unwrap();
    run(&mut engine, &silence, 1, 400);
    assert_eq!(
        events(&mut engine),
        [
            EngineEvent::Take {
                node: RECORDER,
                action: TakeAction::Start,
                at_sample: 1200,
            },
            EngineEvent::Take {
                node: RECORDER,
                action: TakeAction::Pause,
                at_sample: 1200,
            },
        ],
        "a node that is no recorder takes nothing"
    );
    // The marks come before the piece that holds their sample.
    let piece = PIECE_FRAMES as u64;
    let mut expected: Vec<(u64, Option<TapeMark>, usize)> =
        (0..4).map(|n| (n * piece, None, PIECE_FRAMES)).collect();
    expected.extend([
        (1200, Some(TapeMark::Take(TakeAction::Start)), 0),
        (1200, Some(TapeMark::Take(TakeAction::Pause)), 0),
        (1200, Some(TapeMark::Commands(7)), 0),
    ]);
    expected.extend((4..9).map(|n| (n * piece, None, PIECE_FRAMES)));
    assert_eq!(marks(&mut tape), expected);
}

#[test]
fn commands_sent_together_take_effect_in_the_same_block() {
    let Engine {
        mut controller,
        mut processor,
        ..
    } = engine();
    controller
        .set_patch(&EnginePatch::from({
            let mut graph = GraphDescription::new();
            graph.add(NodeId(1), NodeKind::Recorder { channels: 1 });
            graph.add(NodeId(2), NodeKind::Recorder { channels: 1 });
            graph
        }))
        .unwrap();
    let rounds = 300;
    let sender = thread::spawn(move || {
        let mut taken = Vec::new();
        for round in 0..rounds {
            let action = if round % 2 == 0 {
                TakeAction::Start
            } else {
                TakeAction::Stop
            };
            let together = [1, 2].map(|node| EngineCommand::Take {
                node: NodeId(node),
                action,
            });
            while controller.send_all(&together).is_err() {
                thread::yield_now();
            }
            thread::sleep(Duration::from_micros(50));
            taken.extend(std::iter::from_fn(|| controller.next_event()));
        }
        let until = Instant::now() + Duration::from_secs(5);
        while taken.len() < 2 * rounds && Instant::now() < until {
            taken.extend(std::iter::from_fn(|| controller.next_event()));
            thread::yield_now();
        }
        taken
    });
    let mut output = [0.0; 16];
    while !sender.is_finished() {
        processor.process(&[], 0, &mut output, 1, Instant::now());
    }
    let taken = sender.join().unwrap();
    assert_eq!(taken.len(), 2 * rounds);
    for pair in taken.chunks(2) {
        let [
            EngineEvent::Take {
                node: NodeId(1),
                at_sample: first,
                ..
            },
            EngineEvent::Take {
                node: NodeId(2),
                at_sample: second,
                ..
            },
        ] = pair
        else {
            panic!("not a pair of takes: {pair:?}");
        };
        assert_eq!(first, second);
    }
}

#[test]
fn commands_that_do_not_all_fit_are_not_sent() {
    let mut engine = engine();
    let mark = EngineCommand::MarkTapes { id: 1 };
    while engine.controller.send(mark).is_ok() {}
    assert_eq!(
        engine.controller.send_all(&[mark]),
        Err(EngineError::QueueFull)
    );
    engine
        .processor
        .process(&[], 0, &mut [0.0; 16], 1, Instant::now());
    assert_eq!(engine.controller.send_all(&[mark, mark]), Ok(()));
}

#[test]
fn a_recorder_keeps_its_tape_while_the_patch_changes() {
    let mut engine = engine();
    engine
        .controller
        .set_patch(&recording(RECORDER, 2, false))
        .unwrap();
    let mut tape = engine.controller.take_tapes().pop().unwrap();
    let input = noise(8 * PIECE_FRAMES, 2);
    let half = input.len() / 2;
    run(&mut engine, &input[..half], 2, 100);
    engine
        .controller
        .set_patch(&recording(RECORDER, 2, true))
        .unwrap();
    assert!(
        engine.controller.take_tapes().is_empty(),
        "the recorder goes on with its tape"
    );
    run(&mut engine, &input[half..], 2, 100);
    let (samples, starts) = read(&mut tape);
    assert_eq!(samples, input);
    assert_eq!(starts.last(), Some(&(7 * PIECE_FRAMES as u64)));

    // Without it, its tape is done once the controller frees the patch
    // that had it.
    engine
        .controller
        .set_patch(&EnginePatch::from(GraphDescription::new()))
        .unwrap();
    run(&mut engine, &input[..2], 2, 1);
    events(&mut engine);
    assert!(tape.is_done());
}

#[test]
fn a_project_opened_again_gives_recorders_new_tapes() {
    let mut engine = engine();
    engine
        .controller
        .set_patch(&recording(RECORDER, 1, false))
        .unwrap();
    let old = engine.controller.take_tapes().pop().unwrap();
    run(&mut engine, &[0.0; 64], 1, 64);
    let refused = engine
        .controller
        .set_patch_with_clips(&recording(RECORDER, 1, false), Vec::new())
        .unwrap();
    assert!(refused.is_empty());
    let mut new = engine.controller.take_tapes().pop().unwrap();
    run(&mut engine, &[0.25; PIECE_FRAMES], 1, 64);
    events(&mut engine);
    assert!(old.is_done());
    let (samples, starts) = read(&mut new);
    assert_eq!(samples, [0.25; PIECE_FRAMES]);
    assert_eq!(starts, [64]);
}

#[test]
fn a_recorder_has_one_or_two_channels() {
    let mut engine = engine();
    for channels in [0, 3] {
        assert_eq!(
            engine
                .controller
                .set_patch(&recording(RECORDER, channels, false)),
            Err(EngineError::InvalidRecorder(RECORDER))
        );
    }
}
