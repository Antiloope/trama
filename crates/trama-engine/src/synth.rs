// SPDX-License-Identifier: GPL-3.0-or-later

//! Synths on the audio thread: Trama's own instrument, a node of the audio
//! graph that plays the notes it is sent.
//!
//! - Notes reach a synth on exact samples. Step players queue theirs as
//!   their clock reaches them, and notes played live arrive at the start
//!   of a block; the synth renders up to each one, plays it, and goes on.
//! - Each voice mixes two oscillators and noise, sends them through a
//!   filter that an envelope of its own opens, and shapes them with a
//!   loudness envelope. One LFO moves every voice's pitch, as deep as the
//!   modulation wheel says, and its cutoff.
//! - Every number glides to a new value over the engine's ramp time, so a
//!   knob never clicks; so do the pitch bend and modulation wheels.
//! - Its voices and its queue of notes are made when it is prepared, off
//!   the audio thread. A synth with the same id in the next patch takes
//!   over its voices, so notes keep sounding across a swap.

use trama_dsp::math::{decibels_to_gain, exp2, note_frequency};
use trama_dsp::{
    Adsr, AdsrSettings, FilterMode as DspFilterMode, Lfo, Noise, Oscillator, Ramp, Svf, Voices,
    Waveform as DspWaveform,
};
use trama_protocol::midi::{CC_ALL_NOTES_OFF, CC_MODULATION, PITCH_BEND_CENTER};
use trama_protocol::{FilterMode, MidiMessage, SynthParam, SynthSettings, Waveform};

use crate::RAMP_SECONDS;

/// The most notes, wheels and pedals a synth keeps waiting in one block.
/// More are dropped.
const MAX_EVENTS: usize = 256;

/// How far the pitch bend wheel bends, all the way up or down.
const BEND_SEMITONES: f32 = 2.0;

const CC_SUSTAIN: u8 = 64;
const CC_ALL_SOUND_OFF: u8 = 120;

const PARAMS: usize = SynthParam::ALL.len();

#[derive(Clone, Copy, Debug)]
struct Event {
    at: u64,
    message: MidiMessage,
}

#[derive(Clone, Copy, Debug)]
struct Voice {
    note: f32,
    /// From 0.0 to 1.0.
    velocity: f32,
    osc1: Oscillator,
    osc2: Oscillator,
    noise: Noise,
    filter: Svf,
    loudness: Adsr,
    /// Opens the filter.
    shape: Adsr,
}

impl Voice {
    fn release(&mut self) {
        self.loudness.release();
        self.shape.release();
    }
}

pub(crate) struct Synth {
    /// Where every setting is going.
    settings: SynthSettings,
    /// Every number of `settings`, by [`SynthParam::index`], gliding to it.
    values: [Ramp; PARAMS],
    voices: Vec<Voice>,
    allocation: Voices,
    /// Waiting to be played, by sample; those on the same sample in the
    /// order they came.
    events: Vec<Event>,
    lfo: Lfo,
    /// In semitones.
    bend: Ramp,
    /// The modulation wheel, from 0.0 to 1.0.
    modulation: Ramp,
    sustain: bool,
    ramp_frames: u32,
}

impl Synth {
    /// A silent synth, with every voice and every place in its queue made
    /// now.
    pub(crate) fn new(settings: SynthSettings, sample_rate: u32) -> Synth {
        let envelope = |attack, decay, sustain, release| {
            Adsr::new(
                sample_rate,
                AdsrSettings {
                    attack,
                    decay,
                    sustain,
                    release,
                },
            )
        };
        let voices = (0..usize::from(settings.voices.max(1)))
            .map(|index| Voice {
                note: 0.0,
                velocity: 0.0,
                osc1: Oscillator::new(sample_rate),
                osc2: Oscillator::new(sample_rate),
                noise: Noise::new(index as u32 + 1),
                filter: Svf::new(sample_rate),
                loudness: envelope(
                    settings.attack,
                    settings.decay,
                    settings.sustain,
                    settings.release,
                ),
                shape: envelope(
                    settings.filter_attack,
                    settings.filter_decay,
                    settings.filter_sustain,
                    settings.filter_release,
                ),
            })
            .collect::<Vec<_>>();
        // Filled and emptied, so the system has provided the memory before
        // the audio thread writes to it.
        let mut events = vec![
            Event {
                at: 0,
                message: MidiMessage::Clock,
            };
            MAX_EVENTS
        ];
        events.clear();
        Synth {
            settings,
            values: SynthParam::ALL.map(|param| Ramp::at(settings.get(param))),
            allocation: Voices::new(voices.len()),
            voices,
            events,
            lfo: Lfo::new(sample_rate),
            bend: Ramp::at(0.0),
            modulation: Ramp::at(0.0),
            sustain: false,
            ramp_frames: (f64::from(sample_rate) * RAMP_SECONDS).round() as u32,
        }
    }

    /// Before this synth replaces `old`: it plays on what `old` was
    /// playing, voice by voice, and every number glides from where it was
    /// in `old` to where it goes now.
    pub(crate) fn continue_from(&mut self, old: &mut Synth) {
        for (value, previous) in self.values.iter_mut().zip(&old.values) {
            let target = value.target();
            *value = Ramp::at(previous.value());
            value.glide_to(target, self.ramp_frames);
        }
        for (voice, previous) in self.voices.iter_mut().zip(&old.voices) {
            *voice = *previous;
        }
        self.allocation.continue_from(&old.allocation);
        self.lfo = old.lfo;
        self.bend = old.bend;
        self.modulation = old.modulation;
        self.sustain = old.sustain;
        for event in old.events.drain(..) {
            self.queue(event.at, event.message);
        }
    }

    /// Sets `param`, gliding to it if it is a number.
    pub(crate) fn set(&mut self, param: SynthParam, value: f32) {
        if value.is_nan() {
            return;
        }
        self.settings.set(param, value);
        self.values[param.index()].glide_to(self.settings.get(param), self.ramp_frames);
    }

    /// Plays `message` when the master clock reaches sample `at`, or at
    /// once if it already has. Returns false, and drops it, when the queue
    /// is full.
    pub(crate) fn queue(&mut self, at: u64, message: MidiMessage) -> bool {
        if self.events.len() == self.events.capacity() {
            return false;
        }
        let place = self
            .events
            .iter()
            .rposition(|event| event.at <= at)
            .map_or(0, |found| found + 1);
        self.events.insert(place, Event { at, message });
        true
    }

    /// Writes into `out` the piece of a block that starts at sample
    /// `start` of the master clock, playing every note due in it on its
    /// sample.
    pub(crate) fn run(&mut self, out: &mut [f32], start: u64) {
        let mut done = 0;
        let mut played = 0;
        while done < out.len() {
            let now = start + done as u64;
            while let Some(event) = self.events.get(played) {
                if event.at > now {
                    break;
                }
                let message = event.message;
                self.play(message);
                played += 1;
            }
            let until = self.events.get(played).map_or(out.len(), |event| {
                ((event.at - start) as usize).min(out.len())
            });
            self.render(&mut out[done..until]);
            done = until;
        }
        self.events.drain(..played);
    }

    fn play(&mut self, message: MidiMessage) {
        let Synth {
            voices, allocation, ..
        } = self;
        let release = |voice: usize| voices[voice].release();
        match message {
            MidiMessage::NoteOn { note, velocity, .. } if velocity > 0 => {
                let index = allocation.press(note);
                let voice = &mut voices[index];
                // A voice that fell silent starts afresh; one taken from
                // another note goes on from where it was, so it does not
                // click.
                if voice.loudness.is_idle() {
                    voice.osc1.reset();
                    voice.osc2.reset();
                    voice.filter.reset();
                }
                voice.note = f32::from(note);
                voice.velocity = f32::from(velocity.min(127)) / 127.0;
                voice.loudness.start();
                voice.shape.start();
            }
            MidiMessage::NoteOn { note, .. } | MidiMessage::NoteOff { note, .. } => {
                if let Some(voice) = allocation.release(note, self.sustain) {
                    voices[voice].release();
                }
            }
            MidiMessage::ControlChange {
                controller, value, ..
            } => match controller {
                CC_MODULATION => {
                    let amount = f32::from(value.min(127)) / 127.0;
                    self.modulation.glide_to(amount, self.ramp_frames);
                }
                CC_SUSTAIN => {
                    let down = value >= 64;
                    if self.sustain && !down {
                        allocation.let_go(release);
                    }
                    self.sustain = down;
                }
                CC_ALL_NOTES_OFF | CC_ALL_SOUND_OFF => {
                    allocation.release_all(release);
                    self.sustain = false;
                }
                _ => {}
            },
            MidiMessage::PitchBend { value, .. } => {
                let offset = f32::from(value) - f32::from(PITCH_BEND_CENTER);
                let semitones =
                    (offset / f32::from(PITCH_BEND_CENTER)).clamp(-1.0, 1.0) * BEND_SEMITONES;
                self.bend.glide_to(semitones, self.ramp_frames);
            }
            _ => {}
        }
    }

    fn render(&mut self, out: &mut [f32]) {
        let Synth {
            settings,
            values,
            voices,
            allocation,
            lfo,
            bend,
            modulation,
            ..
        } = self;
        let osc1 = waveform(settings.osc1);
        let osc2 = waveform(settings.osc2);
        let filter = filter_mode(settings.filter);
        for sample in out.iter_mut() {
            let mut now = [0.0; PARAMS];
            for (value, ramp) in now.iter_mut().zip(values.iter_mut()) {
                *value = ramp.advance();
            }
            let get = |param: SynthParam| now[param.index()];
            let lfo = lfo.next(get(SynthParam::LfoRate));
            let pitch_shift =
                bend.advance() + lfo * get(SynthParam::Vibrato) * modulation.advance();
            let cutoff_shift = lfo * get(SynthParam::LfoFilter);
            let loudness = AdsrSettings {
                attack: get(SynthParam::Attack),
                decay: get(SynthParam::Decay),
                sustain: get(SynthParam::Sustain),
                release: get(SynthParam::Release),
            };
            let shape = AdsrSettings {
                attack: get(SynthParam::FilterAttack),
                decay: get(SynthParam::FilterDecay),
                sustain: get(SynthParam::FilterSustain),
                release: get(SynthParam::FilterRelease),
            };
            let mix = get(SynthParam::Mix);
            let mut sum = 0.0;
            for voice in voices.iter_mut() {
                if voice.loudness.is_idle() {
                    continue;
                }
                voice.loudness.set(loudness);
                voice.shape.set(shape);
                let pitch = voice.note + pitch_shift;
                let width = get(SynthParam::PulseWidth);
                let first = voice.osc1.next(osc1, note_frequency(pitch), width);
                let second =
                    voice
                        .osc2
                        .next(osc2, note_frequency(pitch + get(SynthParam::Detune)), width);
                let source = first * (1.0 - mix)
                    + second * mix
                    + voice.noise.sample() * get(SynthParam::Noise);
                let octaves = get(SynthParam::FilterEnv) * voice.shape.advance() + cutoff_shift;
                let cutoff = get(SynthParam::Cutoff) * exp2(octaves);
                let filtered =
                    voice
                        .filter
                        .process(source, filter, cutoff, get(SynthParam::Resonance));
                sum += filtered * voice.loudness.advance() * voice.velocity;
            }
            *sample = sum * decibels_to_gain(get(SynthParam::Level));
        }
        for (index, voice) in voices.iter().enumerate() {
            if voice.loudness.is_idle() {
                allocation.silenced(index);
            }
        }
    }
}

fn waveform(waveform: Waveform) -> DspWaveform {
    match waveform {
        Waveform::Sine => DspWaveform::Sine,
        Waveform::Triangle => DspWaveform::Triangle,
        Waveform::Saw => DspWaveform::Saw,
        Waveform::Pulse => DspWaveform::Pulse,
    }
}

fn filter_mode(mode: FilterMode) -> DspFilterMode {
    match mode {
        FilterMode::Lowpass => DspFilterMode::Lowpass,
        FilterMode::Highpass => DspFilterMode::Highpass,
        FilterMode::Bandpass => DspFilterMode::Bandpass,
    }
}

#[cfg(test)]
mod tests {
    use trama_protocol::Channel;

    use super::*;

    const RATE: u32 = 48_000;

    fn note_on(note: u8) -> MidiMessage {
        MidiMessage::NoteOn {
            channel: Channel::ONE,
            note,
            velocity: 127,
        }
    }

    fn note_off(note: u8) -> MidiMessage {
        MidiMessage::NoteOff {
            channel: Channel::ONE,
            note,
            velocity: 0,
        }
    }

    fn sine() -> SynthSettings {
        SynthSettings {
            osc1: Waveform::Sine,
            mix: 0.0,
            cutoff: 20_000.0,
            filter_env: 0.0,
            resonance: 0.0,
            attack: 0.001,
            sustain: 1.0,
            release: 0.01,
            level: 0.0,
            ..SynthSettings::default()
        }
    }

    fn render(synth: &mut Synth, start: u64, frames: usize) -> Vec<f32> {
        let mut out = vec![f32::NAN; frames];
        synth.run(&mut out, start);
        out
    }

    #[test]
    fn it_is_silent_until_a_note_and_starts_on_its_sample() {
        let mut synth = Synth::new(sine(), RATE);
        assert!(render(&mut synth, 0, 512).iter().all(|&s| s == 0.0));
        assert!(synth.queue(700, note_on(69)));
        let out = render(&mut synth, 512, 512);
        let first = out.iter().position(|&s| s != 0.0).unwrap();
        assert_eq!(first, 700 - 512 + 1, "a sine starts at 0.0");
    }

    #[test]
    fn notes_in_the_queue_keep_the_order_of_their_samples() {
        let mut synth = Synth::new(sine(), RATE);
        synth.queue(300, note_off(60));
        synth.queue(100, note_on(60));
        synth.queue(300, note_on(64));
        let order: Vec<u64> = synth.events.iter().map(|e| e.at).collect();
        assert_eq!(order, [100, 300, 300]);
        assert_eq!(synth.events[1].message, note_off(60));
    }

    #[test]
    fn a_full_queue_drops_what_comes_after() {
        let mut synth = Synth::new(sine(), RATE);
        for at in 0..MAX_EVENTS as u64 {
            assert!(synth.queue(at, note_on(60)));
        }
        assert!(!synth.queue(0, note_on(61)));
    }

    #[test]
    fn a_released_note_fades_out_and_frees_its_voice() {
        let mut synth = Synth::new(sine(), RATE);
        synth.queue(0, note_on(69));
        render(&mut synth, 0, 4800);
        synth.queue(4800, note_off(69));
        let out = render(&mut synth, 4800, 4800);
        assert!(out[..100].iter().any(|s| s.abs() > 0.5));
        assert!(out[4000..].iter().all(|&s| s == 0.0));
        assert_eq!(synth.allocation.note(0), None);
    }

    #[test]
    fn the_sustain_pedal_holds_a_released_note() {
        let mut synth = Synth::new(sine(), RATE);
        let pedal = |value| MidiMessage::ControlChange {
            channel: Channel::ONE,
            controller: CC_SUSTAIN,
            value,
        };
        synth.queue(0, note_on(69));
        synth.queue(0, pedal(127));
        synth.queue(100, note_off(69));
        let held = render(&mut synth, 0, 9600);
        assert!(held[9000..].iter().any(|s| s.abs() > 0.5), "still sounding");
        synth.queue(9600, pedal(0));
        let after = render(&mut synth, 9600, 4800);
        assert!(
            after[4000..].iter().all(|&s| s == 0.0),
            "let go with the pedal"
        );
    }

    #[test]
    fn a_param_glides_to_its_new_value() {
        let mut synth = Synth::new(sine(), RATE);
        synth.set(SynthParam::Level, -6.0);
        assert_eq!(synth.values[SynthParam::Level.index()].target(), -6.0);
        assert_eq!(synth.values[SynthParam::Level.index()].value(), 0.0);
        render(&mut synth, 0, 480);
        assert_eq!(synth.values[SynthParam::Level.index()].value(), -6.0);
        synth.set(SynthParam::Cutoff, f32::NAN);
        assert_eq!(synth.settings.cutoff, 20_000.0);
    }

    #[test]
    fn a_swap_keeps_the_notes_sounding() {
        let mut old = Synth::new(sine(), RATE);
        old.queue(0, note_on(69));
        let before = render(&mut old, 0, 480);
        let mut new = Synth::new(
            SynthSettings {
                level: -6.0,
                ..sine()
            },
            RATE,
        );
        new.continue_from(&mut old);
        let after = render(&mut new, 480, 480);
        // The sine goes on where it was, without a jump.
        assert!(
            (after[0] - before[479]).abs() < 0.1,
            "{} {}",
            before[479],
            after[0]
        );
        assert_eq!(new.allocation.note(0), Some(69));
    }
}
