// SPDX-License-Identifier: GPL-3.0-or-later

//! Messages to and from the real-time engine.
//!
//! Everything here is `Copy` and fixed-size, so it can cross the lock-free
//! queues to and from the audio thread without allocating. Clocks and step
//! players are named by the module they belong to; audio nodes, loopers,
//! synths and samplers included, by their [`NodeId`].

use std::time::Instant;

use crate::graph::NodeId;
use crate::midi::MidiMessage;
use crate::name::{DeviceId, ModuleId};
use crate::synth::SynthParam;

pub const MIN_BPM: f64 = 20.0;

pub const MAX_BPM: f64 = 300.0;

/// The longest pattern a step player plays: four bars of sixteenth notes.
pub const MAX_STEPS: usize = 64;

/// The most tracks a looper has.
pub const MAX_TRACKS: usize = 16;

/// The most clips each track of a looper has.
pub const MAX_SCENES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepNote {
    pub pitch: u8,
    /// MIDI velocity, 1 to 127.
    pub velocity: u8,
}

/// What a track of a looper does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackAction {
    /// Record into clip `scene`, emptying it first.
    Record {
        scene: u8,
    },
    /// Play clip `scene` from its start. A track recording that clip stops
    /// recording and plays it; an empty clip stops the track.
    Play {
        scene: u8,
    },
    Stop,
}

/// What a track of a looper is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackState {
    Stopped,
    Playing { scene: u8 },
    Recording { scene: u8 },
}

/// What happens to a recorder's take. The engine only reports the sample
/// it happens on: a recorder copies everything to its tape, and the tape's
/// reader keeps what the takes say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeAction {
    Start,
    Pause,
    Resume,
    Stop,
    /// Keep what the recorder heard before this sample, as a take of its
    /// own.
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EngineCommand {
    /// Start clock `clock` at the beginning of the next block.
    Play {
        clock: ModuleId,
    },
    /// Stop clock `clock` and silence every note the step players that
    /// follow it are holding.
    Stop {
        clock: ModuleId,
    },
    SetTempo {
        clock: ModuleId,
        bpm: f64,
    },
    /// Set what step `step` of step player `player` plays (`None` is a
    /// rest).
    SetStep {
        player: ModuleId,
        step: u8,
        note: Option<StepNote>,
    },
    /// Set the gain node `node` of the running graph to `gain`, a linear
    /// factor kept from 0 to [`MAX_GAIN`](crate::MAX_GAIN). The change is
    /// ramped, so it does not click. Ignored when the graph has no such gain
    /// or `gain` is not a number.
    SetGain {
        node: NodeId,
        gain: f32,
    },
    /// Mute or unmute the gain node `node` of the running graph, ramped like
    /// [`EngineCommand::SetGain`].
    SetMuted {
        node: NodeId,
        muted: bool,
    },
    /// Set how much of channel `channel` (from 0) of the mixer `node` of
    /// the running graph reaches the left and the right of its main
    /// output, linear factors kept from 0 to [`MAX_GAIN`](crate::MAX_GAIN),
    /// ramped like [`EngineCommand::SetGain`]. Ignored when the graph has no
    /// such mixer or channel, or a factor is not a number.
    SetMixerChannel {
        node: NodeId,
        channel: u8,
        left: f32,
        right: f32,
    },
    /// Set the main output of the mixer `node` of the running graph to
    /// `gain`, like [`EngineCommand::SetGain`].
    SetMixerMain {
        node: NodeId,
        gain: f32,
    },
    /// What track `track` of the looper `node` does next: on the next bar
    /// of the clock the looper follows, or at once if it follows none. It
    /// replaces what the track was waiting to do; `None` cancels that.
    QueueTrack {
        node: NodeId,
        track: u8,
        action: Option<TrackAction>,
    },
    /// Empty clip `scene` of track `track` of the looper `node` at once,
    /// stopping the track if it plays or records that clip.
    DeleteClip {
        node: NodeId,
        track: u8,
        scene: u8,
    },
    /// How many samples after the engine computes a sample a sound played
    /// along with it reaches the engine: the sound card's round trip.
    /// Loopers start and end each recording that much later, so a loop
    /// lines up with what was heard.
    SetLatency {
        frames: u32,
    },
    /// Set `param` of the synth `node` of the running graph to `value`, in
    /// the parameter's own unit and kept within its limits. A number
    /// glides there like a gain; a choice changes at once. Ignored when the
    /// graph has no such synth or `value` is not a number.
    SetSynth {
        node: NodeId,
        param: SynthParam,
        value: f32,
    },
    /// Set the level of the sampler `node` of the running graph to
    /// `level`, in decibels, kept within
    /// [`SAMPLER_LEVELS`](crate::SAMPLER_LEVELS). It glides there like a
    /// gain. Ignored when the graph has no such sampler or `level` is not
    /// a number.
    SetSamplerLevel {
        node: NodeId,
        level: f32,
    },
    /// Play `message` on the node `node` of the running graph, which takes
    /// notes, at the start of the next block: a note on or off, the pitch
    /// bend wheel, the modulation wheel (control change 1), the sustain
    /// pedal (64) or all notes off (123), on any channel. Ignored when the
    /// graph has no such node.
    PlayMidi {
        node: NodeId,
        message: MidiMessage,
    },
    /// `action` happens to the take of the recorder `node` at the start of
    /// the next block: the recorder marks its tape there, and
    /// [`EngineEvent::Take`] reports it. Ignored when the graph has no such
    /// recorder.
    Take {
        node: NodeId,
        action: TakeAction,
    },
    /// Every recorder marks its tape with `id` at the start of the next
    /// block, where the commands sent with it in one batch take effect.
    MarkTapes {
        id: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineEvent {
    Started {
        clock: ModuleId,
    },
    Stopped {
        clock: ModuleId,
    },
    /// Sixteenth note `step` of a bar of clock `clock`, from 0, began at
    /// sample `at_sample` of the master clock.
    ClockStep {
        clock: ModuleId,
        step: u8,
        at_sample: u64,
    },
    /// Step `step` of step player `player` began at sample `at_sample` of
    /// the master clock.
    StepStarted {
        player: ModuleId,
        step: u8,
        at_sample: u64,
    },
    /// Track `track` of the looper `node` began `state` at sample
    /// `at_sample` of the master clock.
    Track {
        node: NodeId,
        track: u8,
        state: TrackState,
        at_sample: u64,
    },
    /// Clip `scene` of track `track` of the looper `node` now holds a
    /// recording `frames` long, or is empty (0 frames).
    Clip {
        node: NodeId,
        track: u8,
        scene: u8,
        frames: u64,
        /// The bars the recording lasts, for a looper that follows a
        /// clock; 0 otherwise.
        bars: u32,
    },
    /// `action` happened to the take of the recorder `node` at sample
    /// `at_sample` of the master clock.
    Take {
        node: NodeId,
        action: TakeAction,
        at_sample: u64,
    },
    /// A beat of the clock the metronome `node` follows began at sample
    /// `at_sample` of the master clock; `downbeat` for the first of a bar.
    Beat {
        node: NodeId,
        downbeat: bool,
        at_sample: u64,
    },
    /// The click of the metronome `node` that [`EngineEvent::Beat`]
    /// reported ended at sample `at_sample`: what shows the beat goes dark.
    BeatEnded {
        node: NodeId,
        at_sample: u64,
    },
}

/// Sent through its own queue, straight to the MIDI outputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MidiOut {
    /// Send `message` to device `to` when the master clock reaches
    /// `at_sample`.
    Message {
        to: DeviceId,
        at_sample: u64,
        message: MidiMessage,
    },
    /// The block starting at sample `sample` was computed at `at`. The MIDI
    /// outputs use these to turn sample times into wall-clock times.
    Anchor { sample: u64, at: Instant },
}
