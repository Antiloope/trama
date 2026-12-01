// SPDX-License-Identifier: GPL-3.0-or-later

//! Samplers on the audio thread: a node of the audio graph that plays the
//! samples of its pads for the notes it is sent, out of a left and a right
//! jack.
//!
//! - Notes reach a sampler on exact samples, as they reach a synth: step
//!   players queue theirs, notes played live arrive at the start of a
//!   block, and the sampler renders up to each one.
//! - In pads mode, note `root + n` plays pad `n` as it was recorded,
//!   sample for sample. In melodic mode every note plays the first pad's
//!   sample at its own pitch, read between its samples along a cubic
//!   curve, and the pitch bend wheel bends it.
//! - A voice fades in when it starts, fades out over the end of its
//!   region, and fades out when it is let go, played again or taken for
//!   another note, so nothing clicks. Fading voices do not count against
//!   the voices the settings give, which play at once.
//!
//! The samples themselves are [`Sample`]s the controller hands over in a
//! table of [`Pad`]s, apart from the patch. Every voice keeps the sample
//! it plays, so a pad given another sample lets what it played ring on.
//! The controller keeps every sample it handed over until nothing here
//! holds it, so the audio thread never frees one.

use std::sync::Arc;

use trama_dsp::math::{decibels_to_gain, exp2};
use trama_dsp::{Ramp, hermite};
use trama_protocol::midi::{CC_ALL_NOTES_OFF, PITCH_BEND_CENTER};
use trama_protocol::{MidiMessage, SAMPLER_LEVELS, SamplerMode, SamplerPlay, SamplerSettings};

use crate::RAMP_SECONDS;

/// The most notes, wheels and pedals a sampler keeps waiting in one
/// block. More are dropped.
const MAX_EVENTS: usize = 256;

/// How long a voice takes to fade in, so a region that starts in the
/// middle of a sound does not click.
const FADE_IN_SECONDS: f64 = 0.001;

/// How long a voice takes to fade out over the end of its region, or when
/// it makes room for another.
const FADE_OUT_SECONDS: f64 = 0.003;

/// How far the pitch bend wheel bends a melodic sampler, all the way up
/// or down.
const BEND_SEMITONES: f32 = 2.0;

const CC_SUSTAIN: u8 = 64;
const CC_ALL_SOUND_OFF: u8 = 120;

/// Audio for a sampler, at the engine's sample rate.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    channels: usize,
    samples: Vec<f32>,
}

impl Sample {
    /// `samples` of `channels` channels, 1 or 2, interleaved. A last frame
    /// that is not whole is left out.
    pub fn new(channels: u8, mut samples: Vec<f32>) -> Sample {
        let channels = usize::from(channels.clamp(1, 2));
        samples.truncate(samples.len() / channels * channels);
        Sample { channels, samples }
    }

    pub fn channels(&self) -> u8 {
        self.channels as u8
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    /// The left and right samples of frame `frame`, which must be there.
    fn frame(&self, frame: usize) -> (f32, f32) {
        if self.channels == 1 {
            let sample = self.samples[frame];
            (sample, sample)
        } else {
            (self.samples[frame * 2], self.samples[frame * 2 + 1])
        }
    }

    /// The left and right samples at `position`, which may fall between
    /// frames; beyond its first and last frames, those frames.
    fn at(&self, position: f64) -> (f32, f32) {
        let last = self.frames().saturating_sub(1);
        let whole = position.floor();
        let fraction = (position - whole) as f32;
        let frame = (whole.max(0.0) as usize).min(last);
        if fraction == 0.0 {
            return self.frame(frame);
        }
        let [a, b, c, d] = [
            frame.saturating_sub(1),
            frame,
            (frame + 1).min(last),
            (frame + 2).min(last),
        ]
        .map(|frame| self.frame(frame));
        (
            hermite(a.0, b.0, c.0, d.0, fraction),
            hermite(a.1, b.1, c.1, d.1, fraction),
        )
    }
}

/// What a pad plays: frames `start` to `end` (not included) of a sample.
#[derive(Clone, Debug, PartialEq)]
pub struct Pad {
    pub sample: Arc<Sample>,
    pub start: usize,
    pub end: usize,
}

impl Pad {
    /// Whether it plays at least a frame of its sample, and nothing beyond
    /// it.
    pub fn is_valid(&self) -> bool {
        self.start < self.end && self.end <= self.sample.frames()
    }
}

/// A sampler's pads, by pad; in melodic mode, the first is the sample it
/// plays.
pub(crate) type PadTable = Vec<Option<Pad>>;

#[derive(Clone, Copy, Debug)]
struct Event {
    at: u64,
    message: MidiMessage,
}

#[derive(Clone, Debug)]
struct Voice {
    /// `None` while it is silent.
    sample: Option<Arc<Sample>>,
    note: u8,
    /// Where it reads, in frames of its sample.
    position: f64,
    end: usize,
    /// From 0.0 to 1.0.
    velocity: f32,
    envelope: Ramp,
    /// Fading out, for good.
    fading: bool,
    /// Its pad or key is down.
    held: bool,
    /// Its key is up, but the sustain pedal holds it.
    sustained: bool,
    /// When it started, counted in notes.
    started: u64,
}

impl Voice {
    fn silent() -> Voice {
        Voice {
            sample: None,
            note: 0,
            position: 0.0,
            end: 0,
            velocity: 0.0,
            envelope: Ramp::at(0.0),
            fading: false,
            held: false,
            sustained: false,
            started: 0,
        }
    }

    fn playing(&self) -> bool {
        self.sample.is_some() && !self.fading
    }

    fn fade(&mut self, frames: u32) {
        if self.playing() {
            self.fading = true;
            self.envelope.glide_to(0.0, frames);
        }
    }
}

pub(crate) struct Sampler {
    settings: SamplerSettings,
    pads: Box<PadTable>,
    /// Twice as many as the settings give, so voices fading out leave
    /// room for those that play.
    voices: Vec<Voice>,
    /// Waiting to be played, by sample; those on the same sample in the
    /// order they came.
    events: Vec<Event>,
    /// In decibels.
    level: Ramp,
    /// In semitones.
    bend: Ramp,
    sustain: bool,
    notes: u64,
    fade_in: u32,
    fade_out: u32,
    release: u32,
}

impl Sampler {
    /// A silent sampler without samples, with every voice and every place
    /// in its queue made now.
    pub(crate) fn new(settings: SamplerSettings, sample_rate: u32) -> Sampler {
        let frames = |seconds: f64| (f64::from(sample_rate) * seconds).round() as u32;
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
        Sampler {
            settings,
            pads: Box::default(),
            voices: vec![Voice::silent(); usize::from(settings.voices.max(1)) * 2],
            events,
            level: Ramp::at(settings.level),
            bend: Ramp::at(0.0),
            sustain: false,
            notes: 0,
            fade_in: frames(FADE_IN_SECONDS),
            fade_out: frames(FADE_OUT_SECONDS).max(1),
            release: frames(RAMP_SECONDS).max(1),
        }
    }

    /// Takes `pads` and gives back the pads it had, through `pads`.
    pub(crate) fn swap_pads(&mut self, pads: &mut Box<PadTable>) {
        std::mem::swap(&mut self.pads, pads);
    }

    /// Before this sampler replaces `old`: it takes over `old`'s samples
    /// and plays on what it was playing, voice by voice, and its level
    /// glides from where it was to where it goes now.
    pub(crate) fn continue_from(&mut self, old: &mut Sampler) {
        std::mem::swap(&mut self.pads, &mut old.pads);
        for (voice, previous) in self.voices.iter_mut().zip(&mut old.voices) {
            std::mem::swap(voice, previous);
        }
        let target = self.level.target();
        self.level = Ramp::at(old.level.value());
        self.level.glide_to(target, self.release);
        self.bend = old.bend;
        self.sustain = old.sustain;
        self.notes = old.notes;
        for event in old.events.drain(..) {
            self.queue(event.at, event.message);
        }
    }

    /// Glides to `level` decibels. A level that is not a number changes
    /// nothing.
    pub(crate) fn set_level(&mut self, level: f32) {
        if level.is_nan() {
            return;
        }
        let (low, high) = SAMPLER_LEVELS;
        self.settings.level = level.clamp(low, high);
        self.level.glide_to(self.settings.level, self.release);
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

    /// Writes into `left` and `right`, of the same length, the piece of a
    /// block that starts at sample `start` of the master clock, playing
    /// every note due in it on its sample.
    pub(crate) fn run(&mut self, left: &mut [f32], right: &mut [f32], start: u64) {
        let len = left.len().min(right.len());
        let mut done = 0;
        let mut played = 0;
        while done < len {
            let now = start + done as u64;
            while let Some(event) = self.events.get(played) {
                if event.at > now {
                    break;
                }
                let message = event.message;
                self.play(message);
                played += 1;
            }
            let until = self
                .events
                .get(played)
                .map_or(len, |event| ((event.at - start) as usize).min(len));
            self.render(&mut left[done..until], &mut right[done..until]);
            done = until;
        }
        self.events.drain(..played);
    }

    fn play(&mut self, message: MidiMessage) {
        match message {
            MidiMessage::NoteOn { note, velocity, .. } if velocity > 0 => {
                self.note_on(note, velocity);
            }
            MidiMessage::NoteOn { note, .. } | MidiMessage::NoteOff { note, .. } => {
                self.note_off(note);
            }
            MidiMessage::ControlChange {
                controller, value, ..
            } => match controller {
                CC_SUSTAIN => {
                    let down = value >= 64;
                    if self.sustain && !down {
                        for voice in &mut self.voices {
                            if voice.sustained {
                                voice.sustained = false;
                                voice.fade(self.release);
                            }
                        }
                    }
                    self.sustain = down;
                }
                CC_ALL_NOTES_OFF | CC_ALL_SOUND_OFF => {
                    for voice in &mut self.voices {
                        voice.held = false;
                        voice.sustained = false;
                        voice.fade(self.release);
                    }
                    self.sustain = false;
                }
                _ => {}
            },
            MidiMessage::PitchBend { value, .. } => {
                let offset = f32::from(value) - f32::from(PITCH_BEND_CENTER);
                let semitones =
                    (offset / f32::from(PITCH_BEND_CENTER)).clamp(-1.0, 1.0) * BEND_SEMITONES;
                self.bend.glide_to(semitones, self.release);
            }
            _ => {}
        }
    }

    fn note_on(&mut self, note: u8, velocity: u8) {
        let index = match self.settings.mode {
            SamplerMode::Pads => match self.settings.pad_of(note) {
                Some(pad) => pad,
                None => return,
            },
            SamplerMode::Melodic => 0,
        };
        let Some(Some(pad)) = self.pads.get(index) else {
            return;
        };
        let (sample, start, end) = (Arc::clone(&pad.sample), pad.start, pad.end);
        let fade_out = self.fade_out;
        // What this note played starts over.
        for voice in &mut self.voices {
            if voice.note == note {
                voice.fade(fade_out);
            }
        }
        let playing = self.voices.iter().filter(|v| v.playing()).count();
        if playing >= usize::from(self.settings.voices) {
            if let Some(oldest) = self
                .voices
                .iter_mut()
                .filter(|v| v.playing())
                .min_by_key(|v| v.started)
            {
                oldest.fade(fade_out);
            }
        }
        // A silent voice, else the fading one nearest silence: at most half
        // the voices play, so one of them is.
        let slot = self
            .voices
            .iter()
            .position(|v| v.sample.is_none())
            .or_else(|| {
                (0..self.voices.len())
                    .filter(|&voice| !self.voices[voice].playing())
                    .min_by(|&a, &b| {
                        let level = |v: &Voice| v.envelope.value();
                        level(&self.voices[a]).total_cmp(&level(&self.voices[b]))
                    })
            })
            .unwrap_or(0);
        self.notes += 1;
        let mut envelope = Ramp::at(0.0);
        envelope.glide_to(1.0, self.fade_in);
        self.voices[slot] = Voice {
            sample: Some(sample),
            note,
            position: start as f64,
            end,
            velocity: f32::from(velocity.min(127)) / 127.0,
            envelope,
            fading: false,
            held: true,
            sustained: false,
            started: self.notes,
        };
    }

    fn note_off(&mut self, note: u8) {
        let held = self.settings.play == SamplerPlay::Held;
        for voice in &mut self.voices {
            if voice.note != note || !voice.held || !voice.playing() {
                continue;
            }
            voice.held = false;
            if !held {
                continue;
            }
            if self.sustain {
                voice.sustained = true;
            } else {
                voice.fade(self.release);
            }
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let Sampler {
            settings,
            voices,
            level,
            bend,
            fade_out,
            ..
        } = self;
        let melodic = settings.mode == SamplerMode::Melodic;
        let root = f32::from(settings.root);
        let fade_out = f64::from(*fade_out);
        for (left, right) in left.iter_mut().zip(right.iter_mut()) {
            let gain = decibels_to_gain(level.advance());
            let bend = bend.advance();
            let (mut sum_left, mut sum_right) = (0.0, 0.0);
            for voice in voices.iter_mut() {
                let Some(sample) = &voice.sample else {
                    continue;
                };
                let speed = if melodic {
                    f64::from(exp2((f32::from(voice.note) - root + bend) / 12.0))
                } else {
                    1.0
                };
                let frames_left = (voice.end as f64 - voice.position) / speed;
                let tail = (frames_left / fade_out).min(1.0) as f32;
                let loudness = voice.velocity * voice.envelope.advance() * tail;
                let (l, r) = sample.at(voice.position);
                sum_left += l * loudness;
                sum_right += r * loudness;
                voice.position += speed;
                let over = voice.position >= voice.end as f64;
                if over || (voice.fading && voice.envelope.is_silent()) {
                    voice.sample = None;
                }
            }
            *left = sum_left * gain;
            *right = sum_right * gain;
        }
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

    /// A mono sample of `frames` frames, each its own number over a
    /// million, so where a voice reads shows.
    fn ramp(frames: usize) -> Arc<Sample> {
        Arc::new(Sample::new(
            1,
            (0..frames).map(|i| i as f32 / 1_000_000.0).collect(),
        ))
    }

    fn with_pads(settings: SamplerSettings, pads: PadTable) -> Sampler {
        let mut sampler = Sampler::new(settings, RATE);
        sampler.swap_pads(&mut Box::new(pads));
        sampler
    }

    fn render(sampler: &mut Sampler, start: u64, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut left, mut right) = (vec![f32::NAN; frames], vec![f32::NAN; frames]);
        sampler.run(&mut left, &mut right, start);
        (left, right)
    }

    fn whole(sample: &Arc<Sample>) -> Option<Pad> {
        Some(Pad {
            sample: Arc::clone(sample),
            start: 0,
            end: sample.frames(),
        })
    }

    #[test]
    fn a_pad_plays_its_region_from_the_sample_of_its_note() {
        let sample = ramp(10_000);
        let mut sampler = with_pads(
            SamplerSettings::default(),
            vec![
                None,
                Some(Pad {
                    sample: Arc::clone(&sample),
                    start: 1000,
                    end: 2000,
                }),
            ],
        );
        assert!(sampler.queue(100, note_on(37)));
        let (left, right) = render(&mut sampler, 0, 1500);
        assert!(left[..100].iter().all(|&s| s == 0.0));
        assert_eq!(left, right, "a mono sample plays on both sides");
        // Past its fade in, it reads the region frame by frame.
        assert_eq!(left[100 + 500], 1500.0 / 1_000_000.0);
        assert_eq!(left[100 + 600], 1600.0 / 1_000_000.0);
        // It ends with its region, fading over the last frames.
        assert!(left[100 + 990] < 1990.0 / 1_000_000.0);
        assert!(left[100 + 1000..].iter().all(|&s| s == 0.0));
        assert!(sampler.voices.iter().all(|v| v.sample.is_none()));
    }

    #[test]
    fn notes_without_a_pad_or_a_sample_play_nothing() {
        let mut sampler = with_pads(SamplerSettings::default(), vec![whole(&ramp(100))]);
        for note in [35, 37, 52] {
            sampler.queue(0, note_on(note));
        }
        let (left, _) = render(&mut sampler, 0, 100);
        assert!(left.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn one_shot_plays_on_after_the_release_and_held_does_not() {
        for (play, sounding) in [(SamplerPlay::OneShot, true), (SamplerPlay::Held, false)] {
            let settings = SamplerSettings {
                play,
                ..SamplerSettings::default()
            };
            let mut sampler = with_pads(settings, vec![whole(&ramp(48_000))]);
            sampler.queue(0, note_on(36));
            sampler.queue(1000, note_off(36));
            let (left, _) = render(&mut sampler, 0, 4800);
            assert_eq!(left[4000] != 0.0, sounding, "{play:?}");
        }
    }

    #[test]
    fn the_sustain_pedal_holds_a_held_sample() {
        let settings = SamplerSettings {
            play: SamplerPlay::Held,
            ..SamplerSettings::default()
        };
        let pedal = |value| MidiMessage::ControlChange {
            channel: Channel::ONE,
            controller: CC_SUSTAIN,
            value,
        };
        let mut sampler = with_pads(settings, vec![whole(&ramp(48_000))]);
        sampler.queue(0, pedal(127));
        sampler.queue(0, note_on(36));
        sampler.queue(100, note_off(36));
        let (held, _) = render(&mut sampler, 0, 4800);
        assert!(held[4000] != 0.0);
        sampler.queue(4800, pedal(0));
        let (after, _) = render(&mut sampler, 4800, 4800);
        assert!(after[1000..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn a_pad_played_again_starts_over_and_what_it_played_fades_out() {
        let mut sampler = with_pads(SamplerSettings::default(), vec![whole(&ramp(48_000))]);
        sampler.queue(0, note_on(36));
        sampler.queue(1000, note_on(36));
        let (left, _) = render(&mut sampler, 0, 2000);
        // While the first fades, both sound; then only the second, from its
        // start.
        assert_eq!(left[1500], 500.0 / 1_000_000.0);
        let sounding = sampler.voices.iter().filter(|v| v.sample.is_some()).count();
        assert_eq!(sounding, 1);
    }

    #[test]
    fn when_every_voice_plays_the_oldest_makes_room() {
        let settings = SamplerSettings {
            voices: 2,
            ..SamplerSettings::default()
        };
        let sample = ramp(48_000);
        let mut sampler = with_pads(
            settings,
            vec![whole(&sample), whole(&sample), whole(&sample)],
        );
        for (at, note) in [(0, 36), (10, 37), (20, 38)] {
            sampler.queue(at, note_on(note));
        }
        render(&mut sampler, 0, 1000);
        let mut notes: Vec<u8> = sampler
            .voices
            .iter()
            .filter(|v| v.sample.is_some())
            .map(|v| v.note)
            .collect();
        notes.sort_unstable();
        assert_eq!(notes, [37, 38]);
    }

    #[test]
    fn a_melodic_sampler_plays_an_octave_up_twice_as_fast() {
        let settings = SamplerSettings {
            mode: SamplerMode::Melodic,
            root: 60,
            ..SamplerSettings::default()
        };
        let mut sampler = with_pads(settings, vec![whole(&ramp(48_000))]);
        sampler.queue(0, note_on(72));
        sampler.queue(0, note_on(60));
        let (left, _) = render(&mut sampler, 0, 1000);
        // 72 reads frames 0, 2, 4...; 60 reads 0, 1, 2...
        assert!((left[500] - (1000.0 + 500.0) / 1_000_000.0).abs() < 1e-9);
    }

    #[test]
    fn between_frames_it_reads_along_a_curve() {
        let sample = Sample::new(2, vec![0.0, 0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0]);
        assert_eq!(sample.frames(), 4);
        assert_eq!(sample.at(1.0), (1.0, -1.0));
        let (left, right) = sample.at(1.5);
        assert!((left - 1.5).abs() < 1e-6 && (right + 1.5).abs() < 1e-6);
        assert_eq!(sample.at(10.0), (3.0, -3.0));
    }

    #[test]
    fn new_samples_let_what_plays_ring_on() {
        let first = ramp(48_000);
        let mut sampler = with_pads(SamplerSettings::default(), vec![whole(&first)]);
        sampler.queue(0, note_on(36));
        render(&mut sampler, 0, 1000);
        let mut other = Box::new(vec![whole(&ramp(10))]);
        sampler.swap_pads(&mut other);
        assert_eq!(other[0].as_ref().unwrap().sample, first);
        let (left, _) = render(&mut sampler, 1000, 100);
        assert_eq!(left[0], 1000.0 / 1_000_000.0);
    }

    #[test]
    fn a_swap_keeps_the_samples_and_the_voices() {
        let mut old = with_pads(SamplerSettings::default(), vec![whole(&ramp(48_000))]);
        old.queue(0, note_on(36));
        render(&mut old, 0, 1000);
        let mut new = Sampler::new(
            SamplerSettings {
                level: -6.0,
                ..SamplerSettings::default()
            },
            RATE,
        );
        new.continue_from(&mut old);
        assert_eq!((new.level.value(), new.level.target()), (0.0, -6.0));
        assert!(new.pads[0].is_some() && old.pads.is_empty());
        // The voice plays on, at the first step of the level's glide.
        let (left, _) = render(&mut new, 1000, 1);
        assert!((left[0] - 1000.0 / 1_000_000.0).abs() < 1e-5, "{}", left[0]);
    }

    #[test]
    fn the_level_glides_and_keeps_within_its_limits() {
        let mut sampler = Sampler::new(SamplerSettings::default(), RATE);
        sampler.set_level(100.0);
        assert_eq!(sampler.level.target(), 12.0);
        sampler.set_level(f32::NAN);
        assert_eq!(sampler.settings.level, 12.0);
    }
}
