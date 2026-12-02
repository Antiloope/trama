// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline tests of the mixer node: channels reach each side of the main
//! output through their factors, are summed, and go through the main one.

use std::time::Instant;

use trama_engine::{Engine, EngineConfig, EngineError};
use trama_protocol::{
    EngineCommand, EnginePatch, GraphDescription, MAX_GAIN, MAX_MIXER_CHANNELS, MixerSettings,
    NodeId, NodeKind,
};

const SAMPLE_RATE: u32 = 48_000;
/// Ten milliseconds at 48 kHz.
const RAMP: usize = 480;
const MIXER: NodeId = NodeId(50);

fn mixer(stereo: &[bool], to_main: &[[f32; 2]], main: f32) -> MixerSettings {
    let mut settings = MixerSettings {
        channels: stereo.len() as u8,
        stereo: [false; MAX_MIXER_CHANNELS],
        to_main: [[0.0; 2]; MAX_MIXER_CHANNELS],
        main,
    };
    settings.stereo[..stereo.len()].copy_from_slice(stereo);
    settings.to_main[..to_main.len()].copy_from_slice(to_main);
    settings
}

/// The sound card's inputs, one after the other, into the mixer's input
/// jacks, and its main output to outputs 0 and 1.
fn graph(settings: MixerSettings) -> GraphDescription {
    let mut graph = GraphDescription::new();
    let mixer = graph.add(MIXER, NodeKind::Mixer(settings));
    for jack in 0..settings.inputs() {
        let input = graph.add(
            NodeId(u32::from(jack)),
            NodeKind::AudioInput { channel: jack },
        );
        graph.connect(input.jack(0), mixer.jack(jack));
    }
    for side in 0..2 {
        let output = graph.add(
            NodeId(100 + u32::from(side)),
            NodeKind::AudioOutput { channel: side },
        );
        graph.connect(mixer.jack(side), output.jack(0));
    }
    graph
}

fn engine_with(settings: MixerSettings) -> Engine {
    let mut engine = Engine::new(EngineConfig::new(SAMPLE_RATE));
    engine
        .controller
        .set_patch(&EnginePatch::from(graph(settings)))
        .unwrap();
    engine
}

/// Runs `frames` frames with `input` on every one, in blocks of 128, and
/// returns each output frame as left and right.
fn run(engine: &mut Engine, input: &[f32], frames: usize) -> Vec<[f32; 2]> {
    let mut frames_out = Vec::with_capacity(frames);
    let mut done = 0;
    while done < frames {
        let len = (frames - done).min(128);
        let block: Vec<f32> = (0..len).flat_map(|_| input.iter().copied()).collect();
        let mut output = vec![f32::NAN; len * 2];
        engine
            .processor
            .process(&block, input.len(), &mut output, 2, Instant::now());
        frames_out.extend(output.chunks(2).map(|frame| [frame[0], frame[1]]));
        done += len;
    }
    frames_out
}

fn last(engine: &mut Engine, input: &[f32]) -> [f32; 2] {
    run(engine, input, 2 * RAMP)[2 * RAMP - 1]
}

fn send(engine: &mut Engine, command: EngineCommand) {
    engine.controller.send(command).expect("command queue full");
}

fn set_channel(channel: u8, left: f32, right: f32) -> EngineCommand {
    EngineCommand::SetMixerChannel {
        node: MIXER,
        channel,
        left,
        right,
    }
}

#[test]
fn a_mono_channel_reaches_each_side_through_its_own_factor() {
    let mut engine = engine_with(mixer(&[false], &[[0.5, 0.25]], 1.0));
    for frame in run(&mut engine, &[0.8], 1000) {
        assert_eq!(frame, [0.4, 0.2]);
    }
}

#[test]
fn a_stereo_channel_keeps_its_sides_apart() {
    let mut engine = engine_with(mixer(&[true], &[[1.0, 0.5]], 1.0));
    for frame in run(&mut engine, &[0.2, 0.6], 1000) {
        assert_eq!(frame, [0.2, 0.3]);
    }
}

#[test]
fn channels_are_summed_and_then_scaled_by_the_main_output() {
    let settings = mixer(
        &[false, true, false],
        &[[1.0, 1.0], [1.0, 1.0], [0.0, 2.0]],
        0.5,
    );
    let mut engine = engine_with(settings);
    // Jacks: channel 1, channel 2 left and right, channel 3.
    let frame = last(&mut engine, &[0.1, 0.2, 0.3, 0.25]);
    let expected = [(0.1 + 0.2) * 0.5, (0.1 + 0.3 + 0.5) * 0.5];
    for (got, want) in frame.into_iter().zip(expected) {
        assert!((got - want).abs() < 1e-6, "{frame:?}");
    }
}

#[test]
fn a_channel_glides_to_its_new_factors() {
    let mut engine = engine_with(mixer(&[false, false], &[[1.0, 1.0], [1.0, 1.0]], 1.0));
    run(&mut engine, &[1.0, 0.0], 256);
    send(&mut engine, set_channel(0, 0.0, 0.5));
    let output = run(&mut engine, &[1.0, 0.0], 2 * RAMP);
    assert!(
        output[0][0] < 1.0 && output[0][0] > 0.99,
        "starts where it was"
    );
    assert!(
        output[..RAMP].windows(2).all(|w| w[1][0] < w[0][0]),
        "glides"
    );
    assert_eq!(output[RAMP - 1], [0.0, 0.5], "arrives exactly");
    assert!(output[RAMP..].iter().all(|f| *f == [0.0, 0.5]), "and stays");
}

#[test]
fn the_main_output_glides_too() {
    let mut engine = engine_with(mixer(&[false], &[[1.0, 1.0]], 1.0));
    run(&mut engine, &[1.0], 256);
    send(
        &mut engine,
        EngineCommand::SetMixerMain {
            node: MIXER,
            gain: 0.0,
        },
    );
    let output = run(&mut engine, &[1.0], 2 * RAMP);
    assert!(output[0][0] > 0.99);
    assert!(output[RAMP - 1..].iter().all(|f| *f == [0.0, 0.0]));
}

#[test]
fn commands_that_make_no_sense_are_ignored() {
    let mut engine = engine_with(mixer(&[false], &[[0.5, 0.5]], 1.0));
    for command in [
        set_channel(0, f32::NAN, 0.1),
        set_channel(0, 0.1, f32::INFINITY),
        // A channel it does not have.
        set_channel(1, 0.1, 0.1),
        set_channel(200, 0.1, 0.1),
        EngineCommand::SetMixerMain {
            node: MIXER,
            gain: f32::NAN,
        },
        // Not a mixer.
        EngineCommand::SetMixerMain {
            node: NodeId(0),
            gain: 0.0,
        },
        // Not in the graph.
        EngineCommand::SetMixerMain {
            node: NodeId(7),
            gain: 0.0,
        },
    ] {
        send(&mut engine, command);
    }
    assert!(
        run(&mut engine, &[1.0], 1000)
            .iter()
            .all(|f| *f == [0.5, 0.5])
    );
}

#[test]
fn factors_stay_within_range() {
    let mut engine = engine_with(mixer(&[false], &[[1000.0, -3.0]], 1000.0));
    let frame = last(&mut engine, &[0.1]);
    assert!(
        (frame[0] - 0.1 * MAX_GAIN * MAX_GAIN).abs() < 1e-6,
        "{frame:?}"
    );
    assert_eq!(frame[1], 0.0);
}

#[test]
fn swapping_graphs_keeps_the_mixer_where_it_was() {
    let mut engine = engine_with(mixer(&[false], &[[1.0, 1.0]], 1.0));
    run(&mut engine, &[1.0], 256);
    engine
        .controller
        .set_patch(&EnginePatch::from(graph(mixer(
            &[false],
            &[[0.25, 0.25]],
            1.0,
        ))))
        .unwrap();
    let output = run(&mut engine, &[1.0], 2 * RAMP);
    assert!(output[0][0] > 0.99, "no jump from the old level");
    assert_eq!(output[RAMP - 1], [0.25, 0.25]);
}

#[test]
fn bad_mixers_are_refused() {
    let good = mixer(&[false], &[[1.0, 1.0]], 1.0);
    for bad in [
        MixerSettings {
            channels: 0,
            ..good
        },
        MixerSettings {
            channels: MAX_MIXER_CHANNELS as u8 + 1,
            ..good
        },
        MixerSettings {
            main: f32::NAN,
            ..good
        },
    ] {
        let mut graph = GraphDescription::new();
        graph.add(MIXER, NodeKind::Mixer(bad));
        let mut engine = Engine::new(EngineConfig::new(SAMPLE_RATE));
        assert!(matches!(
            engine.controller.set_patch(&EnginePatch::from(graph)),
            Err(EngineError::InvalidMixer(MIXER))
        ));
    }
}
