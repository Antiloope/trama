// SPDX-License-Identifier: GPL-3.0-or-later

//! The synth, offline: notes from step players and played live, on which
//! sample they sound, what a swap and a stopped clock do to them, and how
//! it sounds.
//!
//! Every render is written to `target/renders/` to listen to. Two of them
//! are compared with the recordings in `tests/snapshots/`, so a change
//! that alters the sound is noticed; when the change is meant, run the
//! tests with `TRAMA_UPDATE_SNAPSHOTS=1` to record them again.

use std::path::{Path, PathBuf};
use std::time::Instant;

use trama_engine::{Engine, EngineConfig, EngineError};
use trama_protocol::midi::{CC_ALL_NOTES_OFF, CC_MODULATION};
use trama_protocol::{
    Channel, ClockDescription, EngineCommand, EnginePatch, FilterMode, GraphDescription,
    MidiMessage, ModuleId, NodeId, NodeKind, StepNote, StepPlayerDescription, SynthParam,
    SynthSettings, Waveform,
};

const RATE: u32 = 48_000;
/// At 120 BPM and 48 kHz a sixteenth-note step is 6000 samples.
const STEP: usize = 6000;

const SYNTH: NodeId = NodeId(1);
const OUTPUT: NodeId = NodeId(100);

/// The most a sample of a render may differ from its recording.
const TOLERANCE: f32 = 1e-3;

fn module(name: &str) -> ModuleId {
    ModuleId::new(name).unwrap()
}

/// A sine with no filter or envelope to speak of, so a note shows on the
/// sample it starts.
fn plain() -> SynthSettings {
    SynthSettings {
        osc1: Waveform::Sine,
        mix: 0.0,
        cutoff: 20_000.0,
        filter_env: 0.0,
        resonance: 0.0,
        attack: 0.001,
        sustain: 1.0,
        release: 0.005,
        level: 0.0,
        ..SynthSettings::default()
    }
}

fn bass() -> SynthSettings {
    SynthSettings {
        voices: 1,
        osc1: Waveform::Saw,
        osc2: Waveform::Pulse,
        detune: -12.0,
        mix: 0.4,
        pulse_width: 0.3,
        cutoff: 250.0,
        resonance: 0.6,
        filter_env: 3.5,
        filter_decay: 0.15,
        filter_sustain: 0.1,
        attack: 0.002,
        decay: 0.3,
        sustain: 0.6,
        release: 0.05,
        level: -6.0,
        ..SynthSettings::default()
    }
}

/// The synth alone, played into the first channel of the output.
fn graph(settings: SynthSettings) -> GraphDescription {
    let mut graph = GraphDescription::new();
    let synth = graph.add(SYNTH, NodeKind::Synth(settings));
    let output = graph.add(OUTPUT, NodeKind::AudioOutput { channel: 0 });
    graph.connect(synth.jack(0), output.jack(0));
    graph
}

/// A clock at 120 BPM and a step player of sixteenth notes, half a step
/// long, playing `pattern` on the synth.
fn sequenced(settings: SynthSettings, pattern: &[Option<u8>]) -> EnginePatch {
    EnginePatch {
        graph: graph(settings),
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
                        velocity: 100,
                    })
                })
                .collect(),
            midi_to: Vec::new(),
            nodes: vec![SYNTH],
        }],
    }
}

fn engine(patch: &EnginePatch) -> Engine {
    let mut engine = Engine::new(EngineConfig::new(RATE));
    engine.controller.set_patch(patch).unwrap();
    engine
}

fn send(engine: &mut Engine, command: EngineCommand) {
    engine.controller.send(command).unwrap();
}

/// Runs `frames` samples in blocks of `block`, and returns them.
fn run(engine: &mut Engine, frames: usize, block: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames);
    while out.len() < frames {
        let mut buffer = vec![0.0; block.min(frames - out.len())];
        engine
            .processor
            .process(&[], 0, &mut buffer, 1, Instant::now());
        out.extend_from_slice(&buffer);
    }
    out
}

fn note_on(note: u8, velocity: u8) -> MidiMessage {
    MidiMessage::NoteOn {
        channel: Channel::ONE,
        note,
        velocity,
    }
}

fn note_off(note: u8) -> MidiMessage {
    MidiMessage::NoteOff {
        channel: Channel::ONE,
        note,
        velocity: 0,
    }
}

fn control(controller: u8, value: u8) -> MidiMessage {
    MidiMessage::ControlChange {
        channel: Channel::ONE,
        controller,
        value,
    }
}

fn first_sound(samples: &[f32]) -> Option<usize> {
    samples.iter().position(|&s| s != 0.0)
}

fn loudest(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |peak, s| peak.max(s.abs()))
}

fn renders() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .unwrap()
        .join("renders")
}

fn write(path: &Path, samples: &[f32], spec: hound::WavSpec) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for &sample in samples {
        match spec.sample_format {
            hound::SampleFormat::Float => writer.write_sample(sample).unwrap(),
            hound::SampleFormat::Int => writer
                .write_sample((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16)
                .unwrap(),
        }
    }
    writer.finalize().unwrap();
}

/// Writes `samples` to `target/renders/<name>.wav`, and checks that they
/// are numbers that fit in a WAV file.
fn render(name: &str, samples: &[f32]) {
    assert!(
        samples.iter().all(|s| s.is_finite() && s.abs() < 1.0),
        "{name} clips"
    );
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    write(&renders().join(format!("{name}.wav")), samples, spec);
}

/// Compares `samples` with the recording `tests/snapshots/<name>.wav`, or
/// records it there with `TRAMA_UPDATE_SNAPSHOTS=1`.
fn snapshot(name: &str, samples: &[f32]) {
    render(name, samples);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(format!("{name}.wav"));
    if std::env::var_os("TRAMA_UPDATE_SNAPSHOTS").is_some() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        write(&path, samples, spec);
        return;
    }
    let mut reader = hound::WavReader::open(&path).unwrap_or_else(|error| {
        panic!(
            "{}: {error}; record it with TRAMA_UPDATE_SNAPSHOTS=1",
            path.display()
        )
    });
    let recorded: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| f32::from(s.unwrap()) / 32767.0)
        .collect();
    assert_eq!(recorded.len(), samples.len(), "{name}: another length");
    let (worst, at) = samples
        .iter()
        .zip(&recorded)
        .map(|(a, b)| (a - b).abs())
        .enumerate()
        .fold(
            (0.0_f32, 0),
            |(worst, at), (i, d)| {
                if d > worst { (d, i) } else { (worst, at) }
            },
        );
    assert!(
        worst <= TOLERANCE,
        "{name} sounds different: off by {worst} at sample {at}, more than {TOLERANCE}. \
         Listen to target/renders/{name}.wav; if the change is meant, record it again with \
         TRAMA_UPDATE_SNAPSHOTS=1"
    );
}

#[test]
fn a_step_player_plays_the_synth_on_the_sample_of_each_step() {
    let mut engine = engine(&sequenced(plain(), &[Some(69), None, Some(81), None]));
    send(
        &mut engine,
        EngineCommand::Play {
            clock: module("clock"),
        },
    );
    let out = run(&mut engine, 4 * STEP, 1000);
    // A sine starts at 0.0, so the note shows one sample after its step.
    assert_eq!(first_sound(&out), Some(1));
    // Half a step later the note is let go, and has faded before the next
    // step, which is a rest.
    assert!(loudest(&out[STEP / 2 + 1000..2 * STEP]) == 0.0);
    assert_eq!(first_sound(&out[2 * STEP..]), Some(1));
}

#[test]
fn the_block_size_does_not_change_the_sound() {
    let pattern = [
        Some(36),
        Some(48),
        None,
        Some(39),
        Some(43),
        None,
        Some(46),
        Some(41),
    ];
    let mut renders = Vec::new();
    for block in [64, 1000, 1024, 4096] {
        let mut engine = engine(&sequenced(bass(), &pattern));
        send(
            &mut engine,
            EngineCommand::Play {
                clock: module("clock"),
            },
        );
        renders.push(run(&mut engine, 8 * STEP, block));
    }
    for other in &renders[1..] {
        assert!(*other == renders[0]);
    }
}

#[test]
fn a_note_played_live_starts_at_the_next_block() {
    let mut engine = engine(&EnginePatch::from(graph(plain())));
    run(&mut engine, 512, 512);
    send(
        &mut engine,
        EngineCommand::PlayMidi {
            node: SYNTH,
            message: note_on(69, 127),
        },
    );
    let out = run(&mut engine, 512, 512);
    assert_eq!(first_sound(&out), Some(1));
    send(
        &mut engine,
        EngineCommand::PlayMidi {
            node: SYNTH,
            message: note_off(69),
        },
    );
    let out = run(&mut engine, 2048, 512);
    assert_eq!(loudest(&out[1024..]), 0.0, "faded out");
}

#[test]
fn notes_for_another_node_are_ignored() {
    let mut engine = engine(&EnginePatch::from(graph(plain())));
    send(
        &mut engine,
        EngineCommand::PlayMidi {
            node: OUTPUT,
            message: note_on(69, 127),
        },
    );
    send(
        &mut engine,
        EngineCommand::SetSynth {
            node: NodeId(7),
            param: SynthParam::Cutoff,
            value: 100.0,
        },
    );
    assert_eq!(loudest(&run(&mut engine, 1024, 512)), 0.0);
}

#[test]
fn a_louder_level_glides_and_is_louder() {
    let mut engine = engine(&EnginePatch::from(graph(plain())));
    send(
        &mut engine,
        EngineCommand::PlayMidi {
            node: SYNTH,
            message: note_on(69, 127),
        },
    );
    let before = loudest(&run(&mut engine, 4800, 4800)[2400..]);
    send(
        &mut engine,
        EngineCommand::SetSynth {
            node: SYNTH,
            param: SynthParam::Level,
            value: -6.0,
        },
    );
    let after = run(&mut engine, 4800, 4800);
    let half = loudest(&after[2400..]);
    assert!((half / before - 0.501).abs() < 0.01, "{before} then {half}");
    // Over the first 10 ms it was on its way.
    assert!(loudest(&after[..100]) > half * 1.5);
}

#[test]
fn a_stopped_clock_lets_the_synth_go_quiet() {
    let mut engine = engine(&sequenced(plain(), &[Some(69)]));
    send(
        &mut engine,
        EngineCommand::Play {
            clock: module("clock"),
        },
    );
    run(&mut engine, 1000, 1000);
    send(
        &mut engine,
        EngineCommand::Stop {
            clock: module("clock"),
        },
    );
    let out = run(&mut engine, 2000, 1000);
    assert_eq!(loudest(&out[1000..]), 0.0);
}

#[test]
fn a_swap_keeps_the_synth_and_its_notes() {
    // Legato: each note lasts until the next.
    let mut held = sequenced(plain(), &[Some(69)]);
    held.step_players[0].gate_pulses = 6;
    let mut engine = engine(&held);
    send(
        &mut engine,
        EngineCommand::Play {
            clock: module("clock"),
        },
    );
    let before = run(&mut engine, 1000, 1000);
    let mut quieter = held.clone();
    quieter.graph = graph(SynthSettings {
        level: -6.0,
        ..plain()
    });
    engine.controller.set_patch(&quieter).unwrap();
    let after = run(&mut engine, 1000, 1000);
    assert!((after[0] - before[999]).abs() < 0.1, "no jump");
    // Half as loud as a velocity of 100 plays it.
    assert!(loudest(&after[500..]) > 0.35, "still playing");

    // A patch without the step player releases its note on the synth.
    let mut alone = quieter.clone();
    alone.step_players.clear();
    engine.controller.set_patch(&alone).unwrap();
    let out = run(&mut engine, 2000, 1000);
    assert_eq!(loudest(&out[1000..]), 0.0);
}

#[test]
fn a_step_player_only_plays_nodes_that_take_notes() {
    let mut patch = sequenced(plain(), &[Some(60)]);
    patch.step_players[0].nodes = vec![OUTPUT];
    let mut engine = Engine::new(EngineConfig::new(RATE));
    assert_eq!(
        engine.controller.set_patch(&patch),
        Err(EngineError::NotAnInstrument {
            player: module("seq"),
            node: OUTPUT
        })
    );
    let mut patch = sequenced(plain(), &[Some(60)]);
    patch.graph = graph(SynthSettings {
        voices: 0,
        ..plain()
    });
    assert_eq!(
        engine.controller.set_patch(&patch),
        Err(EngineError::InvalidSynth(SYNTH))
    );
}

#[test]
fn a_bass_line() {
    let pattern = [
        Some(36),
        Some(48),
        None,
        Some(39),
        Some(43),
        None,
        Some(46),
        Some(41),
    ];
    let mut engine = engine(&sequenced(bass(), &pattern));
    send(
        &mut engine,
        EngineCommand::Play {
            clock: module("clock"),
        },
    );
    // Two bars of the pattern: four seconds.
    let out = run(&mut engine, 4 * RATE as usize, 1024);
    assert!(loudest(&out) > 0.1);
    snapshot("synth-bass-line", &out[..2 * RATE as usize]);
}

#[test]
fn chords_bent_and_held() {
    let pad = SynthSettings {
        osc1: Waveform::Saw,
        osc2: Waveform::Triangle,
        detune: 0.12,
        noise: 0.05,
        filter: FilterMode::Lowpass,
        cutoff: 900.0,
        resonance: 0.3,
        filter_env: 1.5,
        filter_attack: 0.4,
        filter_decay: 0.6,
        attack: 0.15,
        decay: 0.5,
        sustain: 0.7,
        release: 0.6,
        lfo_rate: 5.5,
        lfo_filter: 0.3,
        vibrato: 0.4,
        level: -14.0,
        ..SynthSettings::default()
    };
    let mut engine = engine(&EnginePatch::from(graph(pad)));
    let mut out = Vec::new();
    let mut play = |engine: &mut Engine, messages: &[MidiMessage], seconds: f32| {
        for &message in messages {
            send(
                engine,
                EngineCommand::PlayMidi {
                    node: SYNTH,
                    message,
                },
            );
        }
        out.extend(run(engine, (seconds * RATE as f32) as usize, 512));
    };
    // C minor, held with the pedal, then bent up a tone and shaken with
    // the modulation wheel, then E flat major over it, then all let go.
    play(
        &mut engine,
        &[note_on(60, 100), note_on(63, 90), note_on(67, 80)],
        0.5,
    );
    play(
        &mut engine,
        &[control(64, 127), note_off(60), note_off(63), note_off(67)],
        0.25,
    );
    play(
        &mut engine,
        &[MidiMessage::PitchBend {
            channel: Channel::ONE,
            value: 16383,
        }],
        0.25,
    );
    play(&mut engine, &[control(CC_MODULATION, 127)], 0.5);
    play(
        &mut engine,
        &[note_on(63, 100), note_on(67, 100), note_on(70, 100)],
        0.5,
    );
    play(&mut engine, &[control(CC_ALL_NOTES_OFF, 0)], 1.0);
    assert!(loudest(&out[..RATE as usize]) > 0.05);
    assert!(loudest(&out[out.len() - 100..]) < loudest(&out[..RATE as usize]) / 10.0);
    snapshot("synth-chords", &out[..2 * RATE as usize]);
}
