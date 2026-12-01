// SPDX-License-Identifier: GPL-3.0-or-later

//! Trama's own presets play: each is rendered offline, a short phrase with
//! a chord, to a WAV file in `target/renders/` to listen to.

use std::path::PathBuf;
use std::time::Instant;

use tempfile::tempdir;
use trama::presets::{FACTORY, Presets};
use trama::project::file::ModuleEntry;
use trama_engine::{Engine, EngineConfig};
use trama_protocol::{
    Channel, EngineCommand, EnginePatch, GraphDescription, MidiMessage, NodeId, NodeKind,
};

const RATE: u32 = 48_000;

fn play(engine: &mut Engine, message: MidiMessage) {
    engine
        .controller
        .send(EngineCommand::PlayMidi {
            node: NodeId(1),
            message,
        })
        .unwrap();
}

fn run(engine: &mut Engine, seconds: f32, into: &mut Vec<f32>) {
    let frames = (seconds * RATE as f32) as usize;
    let mut block = [0.0_f32; 512];
    for _ in 0..frames / block.len() {
        engine
            .processor
            .process(&[], 0, &mut block, 1, Instant::now());
        into.extend_from_slice(&block);
    }
}

#[test]
fn every_factory_preset_plays() {
    let folder = tempdir().unwrap();
    let presets = Presets::new(folder.path().to_path_buf());
    let renders = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .unwrap()
        .join("renders");
    std::fs::create_dir_all(&renders).unwrap();
    for (name, _) in FACTORY {
        let ModuleEntry::Synth(entry) = presets.get(name).unwrap().module else {
            panic!("{name} is a synth");
        };
        let mut graph = GraphDescription::new();
        let synth = graph.add(NodeId(1), NodeKind::Synth(entry.settings().unwrap()));
        let output = graph.add(NodeId(2), NodeKind::AudioOutput { channel: 0 });
        graph.connect(synth.jack(0), output.jack(0));
        let mut engine = Engine::new(EngineConfig::new(RATE));
        engine
            .controller
            .set_patch(&EnginePatch::from(graph))
            .unwrap();

        let note = |note, velocity| MidiMessage::NoteOn {
            channel: Channel::ONE,
            note,
            velocity,
        };
        let off = |note| MidiMessage::NoteOff {
            channel: Channel::ONE,
            note,
            velocity: 0,
        };
        let mut samples = Vec::new();
        for pitch in [36, 39, 43, 46] {
            play(&mut engine, note(pitch + 12, 100));
            run(&mut engine, 0.2, &mut samples);
            play(&mut engine, off(pitch + 12));
            run(&mut engine, 0.05, &mut samples);
        }
        for pitch in [60, 63, 67] {
            play(&mut engine, note(pitch, 90));
        }
        run(&mut engine, 1.5, &mut samples);
        for pitch in [60, 63, 67] {
            play(&mut engine, off(pitch));
        }
        run(&mut engine, 2.0, &mut samples);

        let loudest = samples.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
        assert!(loudest > 0.05 && loudest < 1.0, "{name} peaks at {loudest}");
        assert!(
            samples[samples.len() - 512..].iter().all(|&s| s == 0.0),
            "{name} fades out"
        );
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let path = renders.join(format!("preset-{name}.wav"));
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for sample in samples {
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();
    }
}
