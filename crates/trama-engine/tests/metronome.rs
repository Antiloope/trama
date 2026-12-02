// SPDX-License-Identifier: GPL-3.0-or-later

//! A metronome in a running engine: its clicks land on the samples of its
//! clock's beats, in step with the clock's MIDI, and follow its tempo and
//! its transport.

use std::time::Instant;

use trama_engine::{Engine, EngineConfig, EngineError};
use trama_protocol::{
    ClockDescription, EngineCommand, EngineEvent, EnginePatch, GraphDescription, ModuleId, NodeId,
    NodeKind,
};

const SAMPLE_RATE: u32 = 48_000;
/// At 120 BPM and 48 kHz a beat is 24 000 samples.
const BEAT: u64 = 24_000;
const CLOCK: ModuleId = match ModuleId::new("clock") {
    Some(id) => id,
    None => panic!("not a name"),
};
const METRONOME: NodeId = NodeId(7);

fn patch(clock: Option<ModuleId>) -> EnginePatch {
    let mut graph = GraphDescription::new();
    let click = graph.add(
        METRONOME,
        NodeKind::Metronome {
            accent: true,
            clock,
        },
    );
    let output = graph.add(NodeId(100), NodeKind::AudioOutput { channel: 0 });
    graph.connect(click.jack(0), output.jack(0));
    EnginePatch {
        graph,
        clocks: vec![ClockDescription {
            id: CLOCK,
            bpm: 120.0,
            beats_per_bar: 4,
            midi_to: Vec::new(),
        }],
        step_players: Vec::new(),
    }
}

fn engine() -> Engine {
    let mut engine = Engine::new(EngineConfig::new(SAMPLE_RATE));
    engine.controller.set_patch(&patch(Some(CLOCK))).unwrap();
    engine
}

/// Renders `frames` mono frames in blocks of `block`.
fn render(engine: &mut Engine, frames: usize, block: usize) -> Vec<f32> {
    let mut all = Vec::new();
    let mut buffer = vec![0.0_f32; block];
    while all.len() < frames {
        let len = block.min(frames - all.len());
        engine
            .processor
            .process(&[], 0, &mut buffer[..len], 1, Instant::now());
        all.extend_from_slice(&buffer[..len]);
    }
    all
}

fn beats(engine: &mut Engine) -> Vec<(u64, bool)> {
    let mut beats = Vec::new();
    while let Some(event) = engine.controller.next_event() {
        if let EngineEvent::Beat {
            downbeat,
            at_sample,
            ..
        } = event
        {
            beats.push((at_sample, downbeat));
        }
    }
    beats
}

/// The first sample at or after `from` that is not silent.
fn first_sound(sound: &[f32], from: usize) -> usize {
    from + sound[from..].iter().position(|&s| s != 0.0).unwrap()
}

#[test]
fn it_is_silent_until_its_clock_plays() {
    let mut engine = engine();
    assert!(render(&mut engine, 4096, 512).iter().all(|&s| s == 0.0));
    assert!(beats(&mut engine).is_empty());
}

#[test]
fn it_clicks_on_the_beats_of_a_playing_clock() {
    let mut engine = engine();
    render(&mut engine, 1000, 250);
    engine
        .controller
        .send(EngineCommand::Play { clock: CLOCK })
        .unwrap();
    // The clock starts on the next block, at sample 1000.
    let sound = render(&mut engine, 4 * BEAT as usize + 5000, 480);
    let started = 1000;
    let found = beats(&mut engine);
    assert_eq!(
        found,
        [
            (started, true),
            (started + BEAT, false),
            (started + 2 * BEAT, false),
            (started + 3 * BEAT, false),
            (started + 4 * BEAT, true),
        ]
    );
    for &(at, _) in &found {
        let at = at as usize - 1000;
        assert_eq!(
            first_sound(&sound, at),
            at + 1,
            "a click starts at its beat"
        );
    }
}

#[test]
fn a_faster_tempo_brings_the_beats_closer() {
    let mut engine = engine();
    engine
        .controller
        .send(EngineCommand::Play { clock: CLOCK })
        .unwrap();
    engine
        .controller
        .send(EngineCommand::SetTempo {
            clock: CLOCK,
            bpm: 240.0,
        })
        .unwrap();
    render(&mut engine, 4 * 12_000 + 100, 512);
    let at: Vec<u64> = beats(&mut engine).iter().map(|&(at, _)| at).collect();
    assert_eq!(at, [0, 12_000, 24_000, 36_000, 48_000]);
}

#[test]
fn stopping_the_clock_stops_the_clicks_and_playing_starts_a_new_bar() {
    let mut engine = engine();
    engine
        .controller
        .send(EngineCommand::Play { clock: CLOCK })
        .unwrap();
    render(&mut engine, 30_000, 500);
    assert_eq!(beats(&mut engine).len(), 2);
    engine
        .controller
        .send(EngineCommand::Stop { clock: CLOCK })
        .unwrap();
    let silence = render(&mut engine, 60_000, 500);
    assert!(silence[10_000..].iter().all(|&s| s == 0.0));
    assert!(beats(&mut engine).is_empty());

    engine
        .controller
        .send(EngineCommand::Play { clock: CLOCK })
        .unwrap();
    render(&mut engine, 1000, 500);
    assert_eq!(beats(&mut engine), [(90_000, true)]);
}

#[test]
fn a_swap_goes_on_with_the_beat_it_was_on() {
    let mut engine = engine();
    engine
        .controller
        .send(EngineCommand::Play { clock: CLOCK })
        .unwrap();
    render(&mut engine, 10_000, 500);
    engine.controller.set_patch(&patch(Some(CLOCK))).unwrap();
    render(&mut engine, 60_000, 500);
    let found = beats(&mut engine);
    assert_eq!(
        found,
        [(0, true), (BEAT, false), (2 * BEAT, false)],
        "no beat is repeated or lost across the swap"
    );
}

#[test]
fn a_metronome_without_a_clock_stays_silent() {
    let mut engine = Engine::new(EngineConfig::new(SAMPLE_RATE));
    engine.controller.set_patch(&patch(None)).unwrap();
    engine
        .controller
        .send(EngineCommand::Play { clock: CLOCK })
        .unwrap();
    assert!(render(&mut engine, 30_000, 500).iter().all(|&s| s == 0.0));
}

#[test]
fn a_clock_the_patch_lacks_is_refused() {
    let mut engine = Engine::new(EngineConfig::new(SAMPLE_RATE));
    let other = ModuleId::new("other").unwrap();
    let error = engine
        .controller
        .set_patch(&patch(Some(other)))
        .unwrap_err();
    assert_eq!(
        error,
        EngineError::UnknownMetronomeClock {
            metronome: METRONOME,
            clock: other
        }
    );
}
