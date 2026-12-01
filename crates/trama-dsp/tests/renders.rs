// SPDX-License-Identifier: GPL-3.0-or-later

//! Renders each block to a WAV file in `target/renders/`, to listen to:
//! every waveform sweeping up through the notes, white noise through a
//! filter sweeping down, and a note shaped by an envelope.

use std::path::PathBuf;

use trama_dsp::math::{exp2, note_frequency};
use trama_dsp::{Adsr, AdsrSettings, FilterMode, Noise, Oscillator, Svf, Waveform};

const RATE: u32 = 48_000;

/// Writes `samples` to `target/renders/<name>.wav` and checks that they
/// are numbers no louder than `limit`.
fn render(name: &str, samples: &[f32], limit: f32) {
    for (i, sample) in samples.iter().enumerate() {
        assert!(
            sample.is_finite() && sample.abs() <= limit,
            "{name}: sample {i} is {sample}"
        );
    }
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .unwrap()
        .join("renders");
    std::fs::create_dir_all(&folder).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(folder.join(format!("{name}.wav")), spec).unwrap();
    for &sample in samples {
        writer.write_sample(sample).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn every_waveform_sweeps_up_without_folding_back() {
    for (name, waveform) in [
        ("sine", Waveform::Sine),
        ("triangle", Waveform::Triangle),
        ("saw", Waveform::Saw),
        ("pulse", Waveform::Pulse),
    ] {
        let mut oscillator = Oscillator::new(RATE);
        let seconds = 4;
        let samples: Vec<f32> = (0..RATE * seconds)
            .map(|i| {
                // From MIDI note 24 to note 120, a semitone every 42 ms.
                let note = 24.0 + 96.0 * i as f32 / (RATE * seconds) as f32;
                0.25 * oscillator.next(waveform, note_frequency(note), 0.3)
            })
            .collect();
        render(&format!("dsp-{name}-sweep"), &samples, 0.3);
    }
}

#[test]
fn noise_through_a_resonant_filter_sweeping_down() {
    for (name, mode) in [
        ("lowpass", FilterMode::Lowpass),
        ("highpass", FilterMode::Highpass),
        ("bandpass", FilterMode::Bandpass),
    ] {
        let mut noise = Noise::new(1);
        let mut filter = Svf::new(RATE);
        let seconds = 3;
        let samples: Vec<f32> = (0..RATE * seconds)
            .map(|i| {
                let octaves = 10.0 * i as f32 / (RATE * seconds) as f32;
                let cutoff = 20_000.0 * exp2(-octaves);
                0.2 * filter.process(noise.sample(), mode, cutoff, 0.85)
            })
            .collect();
        render(&format!("dsp-noise-{name}-sweep"), &samples, 1.0);
    }
}

#[test]
fn a_note_rises_holds_and_fades() {
    let mut oscillator = Oscillator::new(RATE);
    let mut envelope = Adsr::new(
        RATE,
        AdsrSettings {
            attack: 0.05,
            decay: 0.3,
            sustain: 0.4,
            release: 0.8,
        },
    );
    envelope.start();
    let samples: Vec<f32> = (0..RATE * 2)
        .map(|i| {
            if i == RATE {
                envelope.release();
            }
            0.3 * envelope.advance() * oscillator.next(Waveform::Saw, 220.0, 0.5)
        })
        .collect();
    render("dsp-envelope", &samples, 0.35);
    assert!(envelope.is_idle(), "it faded out");
}
