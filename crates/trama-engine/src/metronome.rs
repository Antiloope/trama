// SPDX-License-Identifier: GPL-3.0-or-later

//! Metronomes on the audio thread: a node of the audio graph that clicks on
//! every beat of the clock it follows.
//!
//! - It works out where the beats of its clock fall in each block, the way
//!   a looper finds the bars, so every click starts on the exact sample of
//!   its beat and never drifts from the clock.
//! - A click is a short sine that dies away. The first beat of a bar is
//!   higher and louder when the metronome accents.
//! - It reports each beat and the end of its click
//!   ([`EngineEvent::Beat`], [`EngineEvent::BeatEnded`]), so something can
//!   light up with it.
//! - A metronome with the same id in the next patch takes over, so a click
//!   rings on across a swap.

use trama_dsp::{Oscillator, Waveform};
use trama_protocol::{EngineEvent, NodeId};

use crate::PULSES_PER_QUARTER;
use crate::looper::Moment;
use crate::patch::Outbox;

/// How far rounding may put a phase before the beat it is on, in beats.
const PHASE_TOLERANCE: f64 = 1e-9;

const BEAT_HZ: f32 = 1000.0;
const DOWNBEAT_HZ: f32 = 1500.0;
const BEAT_LEVEL: f32 = 0.3;
const DOWNBEAT_LEVEL: f32 = 0.5;

/// The time a click takes to fall to about a third of its level.
const DECAY_SECONDS: f32 = 0.012;

/// Below this level a click is over.
const SILENT: f32 = 1e-4;

/// How long what shows a beat stays lit: under half a beat even at the
/// fastest tempo.
const FLASH_SECONDS: f64 = 0.08;

pub(crate) struct Metronome {
    id: NodeId,
    accent: bool,
    /// Its clock's place in the patch's clocks.
    clock: Option<usize>,
    oscillator: Oscillator,
    frequency: f32,
    level: f32,
    /// How much of the click is left, from 1.0 to 0.0.
    envelope: f32,
    decay: f32,
    /// The last beat it clicked on, counted from the clock's start.
    last_beat: Option<i64>,
    /// Frames before the light of the last beat goes dark; 0 when dark.
    flash_left: u32,
    flash_frames: u32,
}

impl Metronome {
    pub(crate) fn new(
        id: NodeId,
        accent: bool,
        clock: Option<usize>,
        sample_rate: u32,
    ) -> Metronome {
        Metronome {
            id,
            accent,
            clock,
            oscillator: Oscillator::new(sample_rate),
            frequency: BEAT_HZ,
            level: BEAT_LEVEL,
            envelope: 0.0,
            decay: 1.0 - 1.0 / (DECAY_SECONDS * sample_rate.max(1) as f32),
            last_beat: None,
            flash_left: 0,
            flash_frames: (f64::from(sample_rate) * FLASH_SECONDS).round() as u32,
        }
    }

    /// Before this metronome replaces `old`: it goes on with the click
    /// `old` was playing, and the beat it last clicked on.
    pub(crate) fn continue_from(&mut self, old: &Metronome) {
        self.oscillator = old.oscillator;
        self.frequency = old.frequency;
        self.level = old.level;
        self.envelope = old.envelope;
        self.last_beat = old.last_beat;
        self.flash_left = old.flash_left;
    }

    /// Writes into `out` the piece of a block that starts at sample
    /// `moment.piece_start`, with a click on each beat that falls in it.
    pub(crate) fn run(&mut self, out: &mut [f32], moment: &Moment<'_>, events: &mut Outbox) {
        let len = out.len();
        let start = moment.piece_start;
        let timing = self
            .clock
            .and_then(|index| moment.clocks.get(index).copied())
            .filter(|timing| timing.playing);
        let Some(timing) = timing else {
            self.last_beat = None;
            self.render(out, 0, start, events);
            return;
        };
        let per_beat = f64::from(PULSES_PER_QUARTER);
        let beats_per_bar = ((timing.pulses_per_bar / per_beat).round() as i64).max(1);
        let phase_at = |frame: usize| {
            timing.phase
                + (start + frame as u64 - moment.block_start) as f64 * timing.pulses_per_sample
        };
        // A clock that went back to its start stopped and started again in
        // between.
        if let Some(last) = self.last_beat {
            if phase_at(0) < (last as f64 - 0.5) * per_beat {
                self.last_beat = None;
            }
        }
        let mut cursor = 0;
        while cursor < len {
            let phase = phase_at(cursor);
            let mut beat = (phase / per_beat - PHASE_TOLERANCE).ceil() as i64;
            if let Some(last) = self.last_beat {
                beat = beat.max(last + 1);
            }
            let frames =
                ((beat as f64 * per_beat - phase) / timing.pulses_per_sample - 1e-6).ceil();
            let boundary = cursor
                .checked_add(frames.max(0.0) as usize)
                .filter(|&frame| frame < len);
            let end = boundary.unwrap_or(len);
            self.render(&mut out[cursor..end], cursor, start, events);
            if let Some(frame) = boundary {
                let downbeat = beat.rem_euclid(beats_per_bar) == 0;
                self.begin(beat, downbeat, start + frame as u64, events);
            }
            cursor = end;
        }
    }

    fn begin(&mut self, beat: i64, downbeat: bool, at: u64, events: &mut Outbox) {
        self.last_beat = Some(beat);
        let accented = downbeat && self.accent;
        (self.frequency, self.level) = if accented {
            (DOWNBEAT_HZ, DOWNBEAT_LEVEL)
        } else {
            (BEAT_HZ, BEAT_LEVEL)
        };
        self.oscillator.reset();
        self.envelope = 1.0;
        self.flash_left = self.flash_frames.max(1);
        events.event(EngineEvent::Beat {
            node: self.id,
            downbeat,
            at_sample: at,
        });
    }

    /// Writes the click as it dies away into `out`, which starts `offset`
    /// frames into a piece that starts at sample `start`.
    fn render(&mut self, out: &mut [f32], offset: usize, start: u64, events: &mut Outbox) {
        for (index, sample) in out.iter_mut().enumerate() {
            *sample = if self.envelope > 0.0 {
                let tone = self.oscillator.next(Waveform::Sine, self.frequency, 0.5);
                let value = tone * self.envelope * self.level;
                self.envelope *= self.decay;
                if self.envelope < SILENT {
                    self.envelope = 0.0;
                }
                value
            } else {
                0.0
            };
            if self.flash_left > 0 {
                self.flash_left -= 1;
                if self.flash_left == 0 {
                    events.event(EngineEvent::BeatEnded {
                        node: self.id,
                        at_sample: start + (offset + index) as u64,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rtrb::{Consumer, RingBuffer};
    use trama_protocol::MidiOut;

    use super::*;
    use crate::looper::ClockTiming;

    const RATE: u32 = 48_000;
    /// 120 BPM at 48 kHz: a pulse every 1000 samples.
    const PULSES_PER_SAMPLE: f64 = 0.001;
    const BAR: f64 = 96.0;

    struct Rig {
        metronome: Metronome,
        outbox: Outbox,
        events: Consumer<EngineEvent>,
        _midi: Consumer<MidiOut>,
    }

    fn rig(accent: bool) -> Rig {
        let (events_tx, events) = RingBuffer::new(256);
        let (midi_tx, midi) = RingBuffer::new(8);
        Rig {
            metronome: Metronome::new(NodeId(1), accent, Some(0), RATE),
            outbox: Outbox {
                events: events_tx,
                midi: midi_tx,
                dropped: 0,
            },
            events,
            _midi: midi,
        }
    }

    /// Runs `blocks` blocks of `frames` frames of a clock that started at
    /// sample 0 and plays, from sample `from`.
    fn play(rig: &mut Rig, from: u64, blocks: u64, frames: usize) -> Vec<f32> {
        let mut all = Vec::new();
        for block in 0..blocks {
            let start = from + block * frames as u64;
            let timing = [ClockTiming {
                playing: true,
                phase: start as f64 * PULSES_PER_SAMPLE,
                pulses_per_sample: PULSES_PER_SAMPLE,
                pulses_per_bar: BAR,
            }];
            let moment = Moment {
                block_start: start,
                piece_start: start,
                clocks: &timing,
                latency: 0,
            };
            let mut out = vec![f32::NAN; frames];
            rig.metronome.run(&mut out, &moment, &mut rig.outbox);
            all.extend(out);
        }
        all
    }

    fn events(rig: &mut Rig) -> Vec<EngineEvent> {
        let mut all = Vec::new();
        while let Ok(event) = rig.events.pop() {
            all.push(event);
        }
        all
    }

    fn beats(events: &[EngineEvent]) -> Vec<(u64, bool)> {
        events
            .iter()
            .filter_map(|event| match event {
                EngineEvent::Beat {
                    downbeat,
                    at_sample,
                    ..
                } => Some((*at_sample, *downbeat)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn it_clicks_on_the_exact_sample_of_every_beat() {
        let mut rig = rig(true);
        // A beat is 24 pulses: 24 000 samples. Five beats, in blocks that
        // never line up with them.
        let sound = play(&mut rig, 0, 230, 500);
        let found = beats(&events(&mut rig));
        let at: Vec<u64> = found.iter().map(|&(at, _)| at).collect();
        assert_eq!(at, [0, 24_000, 48_000, 72_000, 96_000]);
        for &at in &at {
            assert_eq!(sound[at as usize], 0.0, "a sine starts at 0.0");
            assert!(
                sound[at as usize + 1..at as usize + 40]
                    .iter()
                    .any(|&s| s != 0.0)
            );
        }
        assert!(
            sound[10_000..24_000].iter().all(|&s| s == 0.0),
            "between clicks"
        );
    }

    #[test]
    fn the_first_beat_of_a_bar_is_the_downbeat() {
        let mut rig = rig(true);
        play(&mut rig, 0, 100, 1024);
        let found = beats(&events(&mut rig));
        let flags: Vec<bool> = found.iter().map(|&(_, downbeat)| downbeat).collect();
        assert_eq!(flags, [true, false, false, false, true]);
    }

    #[test]
    fn an_accent_makes_the_downbeat_louder() {
        let peak = |sound: &[f32], at: usize| {
            sound[at..at + 2000]
                .iter()
                .fold(0.0_f32, |peak, s| peak.max(s.abs()))
        };
        let mut accenting = rig(true);
        let sound = play(&mut accenting, 0, 100, 1024);
        assert!(peak(&sound, 0) > peak(&sound, 24_000) * 1.4);

        let mut plain = rig(false);
        let sound = play(&mut plain, 0, 100, 1024);
        assert_eq!(peak(&sound, 0), peak(&sound, 24_000));
    }

    #[test]
    fn a_click_is_the_same_at_any_block_size() {
        let mut small = rig(true);
        let mut large = rig(true);
        let first = play(&mut small, 0, 960, 100);
        let second = play(&mut large, 0, 30, 3200);
        assert_eq!(first, second);
    }

    #[test]
    fn the_flash_ends_a_while_after_its_beat() {
        let mut rig = rig(true);
        play(&mut rig, 0, 100, 1024);
        let all = events(&mut rig);
        assert_eq!(
            &all[..2],
            [
                EngineEvent::Beat {
                    node: NodeId(1),
                    downbeat: true,
                    at_sample: 0
                },
                EngineEvent::BeatEnded {
                    node: NodeId(1),
                    at_sample: 3839
                },
            ]
        );
    }

    #[test]
    fn a_stopped_clock_is_silent_and_starts_again_from_the_first_beat() {
        let mut rig = rig(true);
        play(&mut rig, 0, 40, 1024);
        events(&mut rig);

        let stopped = [ClockTiming::default()];
        let moment = Moment {
            block_start: 40_960,
            piece_start: 40_960,
            clocks: &stopped,
            latency: 0,
        };
        let mut out = vec![f32::NAN; 40_000];
        rig.metronome.run(&mut out, &moment, &mut rig.outbox);
        assert!(out[20_000..].iter().all(|&s| s == 0.0));

        // The clock plays again from its first pulse.
        let timing = [ClockTiming {
            playing: true,
            phase: 0.0,
            pulses_per_sample: PULSES_PER_SAMPLE,
            pulses_per_bar: BAR,
        }];
        let moment = Moment {
            block_start: 100_000,
            piece_start: 100_000,
            clocks: &timing,
            latency: 0,
        };
        let mut out = vec![0.0; 256];
        rig.metronome.run(&mut out, &moment, &mut rig.outbox);
        assert_eq!(beats(&events(&mut rig)), [(100_000, true)]);
    }

    #[test]
    fn without_a_clock_it_is_silent() {
        let (events_tx, _events) = RingBuffer::new(8);
        let (midi_tx, _midi) = RingBuffer::new(8);
        let mut outbox = Outbox {
            events: events_tx,
            midi: midi_tx,
            dropped: 0,
        };
        let mut metronome = Metronome::new(NodeId(1), true, None, RATE);
        let moment = Moment {
            block_start: 0,
            piece_start: 0,
            clocks: &[],
            latency: 0,
        };
        let mut out = vec![f32::NAN; 512];
        metronome.run(&mut out, &moment, &mut outbox);
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn a_swap_keeps_the_click_and_the_beat() {
        let mut old = rig(true);
        play(&mut old, 0, 1, 100);
        events(&mut old);
        let mut new = Metronome::new(NodeId(1), true, Some(0), RATE);
        new.continue_from(&old.metronome);
        old.metronome = new;
        let sound = play(&mut old, 100, 1, 100);
        assert!(sound.iter().any(|&s| s != 0.0), "the click rings on");
        assert!(
            beats(&events(&mut old)).is_empty(),
            "and does not click again"
        );
    }
}
