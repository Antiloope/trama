// SPDX-License-Identifier: GPL-3.0-or-later

//! The real-time engine.
//!
//! The engine runs one small block of samples at a time and keeps Trama's
//! master clock by counting them. It runs an [`EnginePatch`]: the engine
//! halves of modules. Clocks send MIDI clock and step players play their
//! patterns, on devices, synths and samplers, all placed on exact samples,
//! and the audio graph, the patch of nodes and cables, turns the sound
//! card's input, its synths and its samplers into its output, recording and
//! playing loops on the way.
//!
//! It is split in two halves that talk through lock-free queues:
//!
//! - the [`EngineController`] lives on a normal thread (the core's): it
//!   sends [`EngineCommand`]s, prepares patches and hands them over, and
//!   reads [`EngineEvent`]s;
//! - the [`EngineProcessor`] lives on the audio thread: it applies what it
//!   receives and computes audio. It never allocates, locks or blocks.
//!
//! Patches are swapped, never built, on the audio thread: the processor
//! hands the patch it stops running back through another queue, and the
//! controller frees it.
//!
//! A third queue carries [`MidiOut`] from the processor straight to the MIDI
//! outputs, because notes and clock must land on the beat. Each message
//! names the device it is for.
//!
//! The loopers' recordings live only in the engine. To save one, the
//! controller asks for a copy, which the processor fills a piece per block
//! and hands back; to load one, a patch is prepared with it in its looper's
//! memory.
//!
//! A recorder sends on what reaches it and copies it to a [`Tape`], which
//! the controller hands out when the recorder joins the patch and which is
//! read outside the engine. Its takes are the reader's: the engine only
//! marks the tape where each starts, pauses, resumes and stops, and where
//! the commands sent with a mark took effect.
//!
//! A sampler's samples come from outside, apart from the patch: the
//! controller hands the processor a table of [`Pad`]s, in the same queue as
//! the patches, and gets the table it replaces back. It keeps every
//! [`Sample`] it handed over until the processor holds it no more, so the
//! audio thread never frees one, even when a voice playing it ends.
//!
//! The engine knows nothing about sound cards or devices: it is just "audio
//! in, audio out", and MIDI for devices it knows only by name. That is what
//! lets tests run it offline.

mod clips;
mod error;
mod graph;
mod looper;
mod metronome;
mod mixer;
mod patch;
mod processor;
mod recorder;
mod sampler;
mod synth;

use std::collections::VecDeque;
use std::sync::Arc;

use clips::ClipCopy;
pub use clips::{ClipAudio, ClipChanged};
pub use error::EngineError;
use looper::{LooperShape, touched};
use patch::PreparedPatch;
pub use processor::EngineProcessor;
pub use recorder::{PIECE_FRAMES, Tape, TapeMark, TapePiece};
use rtrb::{Consumer, Producer, RingBuffer};
use sampler::PadTable;
pub use sampler::{Pad, Sample};
use trama_protocol::{EngineCommand, EngineEvent, EnginePatch, MidiOut, NodeId};

/// MIDI clock pulses per quarter note, fixed by the MIDI standard.
pub const PULSES_PER_QUARTER: u32 = 24;

/// MIDI clock pulses per sixteenth note: a step of a clock's bar.
pub const PULSES_PER_SIXTEENTH: u32 = PULSES_PER_QUARTER / 4;

/// How long a gain takes to reach a new level, so changes do not click,
/// whatever the block size.
pub const RAMP_SECONDS: f64 = 0.010;

/// How the engine is set up. It cannot change while running.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EngineConfig {
    pub sample_rate: u32,
}

impl EngineConfig {
    pub fn new(sample_rate: u32) -> EngineConfig {
        EngineConfig { sample_rate }
    }
}

/// The two halves of a new engine, plus its MIDI queue.
pub struct Engine {
    pub controller: EngineController,
    pub processor: EngineProcessor,
    /// MIDI the processor wants sent, to give to the MIDI outputs.
    pub midi: Consumer<MidiOut>,
}

/// How many messages each queue can hold before new ones are dropped.
const INBOX_QUEUE: usize = 1024;
const EVENT_QUEUE: usize = 1024;
const MIDI_QUEUE: usize = 8192;
/// How many patches and tables of pads can be on their way to the
/// processor or back. The controller never sends more, so the processor
/// always has room to hand back what they replace.
const PATCHES_IN_FLIGHT: usize = 8;
/// How many clips can be on their way to be copied, or back. The
/// controller keeps the rest waiting.
const COPIES_IN_FLIGHT: usize = 16;

/// What crosses to the processor, in the order it was sent. A patch and
/// pads are pointers, so this stays small and fixed-size.
pub(crate) enum ToProcessor {
    Command(EngineCommand),
    Patch(Box<PreparedPatch>),
    /// The pads of the sampler `node` of the running patch.
    Pads {
        node: NodeId,
        pads: Box<PadTable>,
    },
}

/// What the processor hands back to be freed on the controller's thread.
pub(crate) enum Retired {
    Patch(Box<PreparedPatch>),
    Pads(Box<PadTable>),
}

impl Engine {
    /// The processor starts with an empty patch, which outputs silence.
    pub fn new(config: EngineConfig) -> Engine {
        let (inbox_tx, inbox_rx) = RingBuffer::new(INBOX_QUEUE);
        let (retired_tx, retired_rx) = RingBuffer::new(PATCHES_IN_FLIGHT);
        let (event_tx, event_rx) = RingBuffer::new(EVENT_QUEUE);
        let (midi_tx, midi_rx) = RingBuffer::new(MIDI_QUEUE);
        let (copies_tx, copies_rx) = RingBuffer::new(COPIES_IN_FLIGHT);
        let (copied_tx, copied_rx) = RingBuffer::new(COPIES_IN_FLIGHT);
        Engine {
            controller: EngineController {
                inbox: inbox_tx,
                sample_rate: config.sample_rate,
                retired: retired_rx,
                patches_in_flight: 0,
                events: event_rx,
                loopers: Vec::new(),
                recorders: Vec::new(),
                tapes: Vec::new(),
                samples: Vec::new(),
                copies: copies_tx,
                copied: copied_rx,
                copies_in_flight: 0,
                waiting_copies: VecDeque::new(),
            },
            processor: EngineProcessor::new(
                config, inbox_rx, retired_tx, event_tx, midi_tx, copies_rx, copied_tx,
            ),
            midi: midi_rx,
        }
    }
}

/// The half of the engine that lives on a normal thread.
pub struct EngineController {
    sample_rate: u32,
    inbox: Producer<ToProcessor>,
    retired: Consumer<Retired>,
    /// Patches and pads sent whose predecessors have not come back yet.
    patches_in_flight: usize,
    events: Consumer<EngineEvent>,
    /// The loopers of the last patch sent. The processor swaps patches in
    /// the order they are sent, so the next patch replaces that one, and
    /// its loopers take over that one's memory instead of allocating.
    loopers: Vec<(NodeId, LooperShape)>,
    /// The recorders of the last patch sent, with their channels: the
    /// next patch's recorders take over their tapes.
    recorders: Vec<(NodeId, u8)>,
    /// Tapes of new recorders, until they are taken.
    tapes: Vec<Tape>,
    /// Every sample handed to the processor that it may still hold. One
    /// that nothing else holds is freed here.
    samples: Vec<Arc<Sample>>,
    copies: Producer<Box<ClipCopy>>,
    copied: Consumer<Box<ClipCopy>>,
    /// Copies sent that have not come back yet.
    copies_in_flight: usize,
    /// Copies asked for that wait for room in the queue.
    waiting_copies: VecDeque<CopyRequest>,
}

struct CopyRequest {
    node: NodeId,
    track: u8,
    scene: u8,
    channels: u8,
    frames: u64,
    bars: u32,
}

impl EngineController {
    /// The sample rate it runs at, which samples handed to it must have.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Queues `command` for the processor. It takes effect at the start of
    /// the next block, after everything sent before it. Gives the command
    /// back if the queue is full.
    pub fn send(&mut self, command: EngineCommand) -> Result<(), EngineCommand> {
        self.free_retired_patches();
        match self.inbox.push(ToProcessor::Command(command)) {
            Ok(()) => Ok(()),
            Err(rtrb::PushError::Full(_)) => Err(command),
        }
    }

    /// Queues `commands` so that they all take effect at the start of the
    /// same block, after everything sent before them: two recorders told
    /// to start together start on the same sample. Sends none, and says
    /// so, if the queue has no room for them all.
    pub fn send_all(&mut self, commands: &[EngineCommand]) -> Result<(), EngineError> {
        self.free_retired_patches();
        let chunk = self
            .inbox
            .write_chunk_uninit(commands.len())
            .map_err(|_| EngineError::QueueFull)?;
        chunk.fill_from_iter(commands.iter().map(|&c| ToProcessor::Command(c)));
        Ok(())
    }

    /// Prepares `patch` here, off the audio thread, and queues it. The
    /// processor starts running it at the start of the next block, after
    /// everything sent before it; commands sent afterwards reach the new
    /// patch. A new looper's memory is allocated here; one the last patch
    /// had keeps its memory, loops and all.
    pub fn set_patch(&mut self, patch: &EnginePatch) -> Result<(), EngineError> {
        self.free_retired_patches();
        if self.patches_in_flight >= PATCHES_IN_FLIGHT {
            return Err(EngineError::QueueFull);
        }
        let mut prepared = Box::new(patch::prepare(patch, self.sample_rate, &self.loopers)?);
        let running = self.recorders.clone();
        self.give_tapes(&mut prepared, &running);
        self.send_patch(prepared)
    }

    /// Like [`EngineController::set_patch`], but every looper of `patch`
    /// starts with memory of its own, holding `clips`, and every recorder
    /// with a tape of its own, as when a project is opened: nothing
    /// carries over from the patch before. A clip at
    /// another sample rate is converted. Returns the clips that are for no
    /// looper of `patch`, or do not fit in its memory.
    pub fn set_patch_with_clips(
        &mut self,
        patch: &EnginePatch,
        clips: Vec<ClipAudio>,
    ) -> Result<Vec<ClipAudio>, EngineError> {
        self.free_retired_patches();
        if self.patches_in_flight >= PATCHES_IN_FLIGHT {
            return Err(EngineError::QueueFull);
        }
        let mut prepared = Box::new(patch::prepare(patch, self.sample_rate, &[])?);
        let refused = prepared.graph.preload(clips, self.sample_rate);
        self.give_tapes(&mut prepared, &[]);
        self.send_patch(prepared)?;
        Ok(refused)
    }

    /// Gives every recorder of `prepared` that is not in `running` a tape
    /// of its own; those in it take over their tapes in the swap.
    fn give_tapes(&mut self, prepared: &mut PreparedPatch, running: &[(NodeId, u8)]) {
        for (node, channels) in prepared.recorders() {
            if !running.contains(&(node, channels)) {
                let (writer, tape) = recorder::tape(node, channels, self.sample_rate);
                prepared.graph.give_tape(node, writer);
                self.tapes.push(tape);
            }
        }
    }

    /// The tapes of the recorders that joined the patches sent since it was
    /// last asked, to read what they hear. A recorder that leaves the
    /// patch, or is given a new tape, lets go of its old one, which then
    /// says it is done.
    pub fn take_tapes(&mut self) -> Vec<Tape> {
        std::mem::take(&mut self.tapes)
    }

    /// Gives the sampler `node` the pads `pads`, by pad from 0, in place of
    /// those it has, after everything sent before; a sampler that the
    /// patch running then lacks ignores them. What its voices play rings
    /// on. Each sample must be at the engine's sample rate.
    pub fn set_pads(&mut self, node: NodeId, pads: Vec<Option<Pad>>) -> Result<(), EngineError> {
        self.free_retired_patches();
        if let Some(pad) = pads
            .iter()
            .position(|pad| pad.as_ref().is_some_and(|pad| !pad.is_valid()))
        {
            return Err(EngineError::InvalidPad { node, pad });
        }
        if self.patches_in_flight >= PATCHES_IN_FLIGHT {
            return Err(EngineError::QueueFull);
        }
        for pad in pads.iter().flatten() {
            if !self.samples.iter().any(|s| Arc::ptr_eq(s, &pad.sample)) {
                self.samples.push(Arc::clone(&pad.sample));
            }
        }
        let pads = Box::new(pads);
        match self.inbox.push(ToProcessor::Pads { node, pads }) {
            Ok(()) => {
                self.patches_in_flight += 1;
                Ok(())
            }
            Err(rtrb::PushError::Full(_)) => Err(EngineError::QueueFull),
        }
    }

    fn send_patch(&mut self, prepared: Box<PreparedPatch>) -> Result<(), EngineError> {
        let loopers = prepared.loopers();
        let recorders = prepared.recorders();
        match self.inbox.push(ToProcessor::Patch(prepared)) {
            Ok(()) => {
                self.patches_in_flight += 1;
                self.loopers = loopers;
                self.recorders = recorders;
                Ok(())
            }
            Err(rtrb::PushError::Full(_)) => Err(EngineError::QueueFull),
        }
    }

    /// Asks for a copy of clip `scene` of track `track` of the looper
    /// `node`, which the last [`EngineEvent::Clip`] about it said is
    /// `frames` long and lasts `bars` bars. The processor copies it a piece
    /// per block, once nothing is writing into it, so the audio thread is
    /// never held up. The copy comes back through
    /// [`EngineController::next_copy`].
    pub fn copy_clip(
        &mut self,
        node: NodeId,
        track: u8,
        scene: u8,
        frames: u64,
        bars: u32,
    ) -> Result<(), EngineError> {
        let shape = self
            .loopers
            .iter()
            .find(|(id, _)| *id == node)
            .map(|&(_, shape)| shape)
            .ok_or(EngineError::UnknownNode(node))?;
        if frames == 0 {
            return Err(EngineError::EmptyClip { node, track, scene });
        }
        self.waiting_copies.push_back(CopyRequest {
            node,
            track,
            scene,
            channels: shape.channels(),
            frames,
            bars,
        });
        self.send_copies();
        Ok(())
    }

    /// A copy asked for with [`EngineController::copy_clip`], or the clip
    /// it was for if that changed first.
    pub fn next_copy(&mut self) -> Option<Result<ClipAudio, ClipChanged>> {
        let copy = self.copied.pop().ok()?;
        self.copies_in_flight -= 1;
        self.send_copies();
        let ClipCopy { audio, changed, .. } = *copy;
        Some(if changed {
            Err(ClipChanged {
                node: audio.node,
                track: audio.track,
                scene: audio.scene,
            })
        } else {
            Ok(audio)
        })
    }

    /// Whether copies asked for have not all come back.
    pub fn copying(&self) -> bool {
        self.copies_in_flight > 0 || !self.waiting_copies.is_empty()
    }

    fn send_copies(&mut self) {
        while self.copies_in_flight < COPIES_IN_FLIGHT {
            let Some(request) = self.waiting_copies.pop_front() else {
                return;
            };
            let samples = request.frames as usize * usize::from(request.channels);
            let copy = Box::new(ClipCopy {
                audio: ClipAudio {
                    node: request.node,
                    track: request.track,
                    scene: request.scene,
                    channels: request.channels,
                    sample_rate: self.sample_rate,
                    bars: request.bars,
                    // The processor writes into it, so the system must have
                    // provided its memory already.
                    samples: touched(samples),
                },
                frames: request.frames,
                copied: 0,
                changed: false,
            });
            if self.copies.push(copy).is_err() {
                return;
            }
            self.copies_in_flight += 1;
        }
    }

    pub fn next_event(&mut self) -> Option<EngineEvent> {
        self.free_retired_patches();
        self.events.pop().ok()
    }

    fn free_retired_patches(&mut self) {
        while let Ok(retired) = self.retired.pop() {
            match retired {
                Retired::Patch(patch) => drop(patch),
                Retired::Pads(pads) => drop(pads),
            }
            self.patches_in_flight -= 1;
        }
        // Only this thread hands samples over, so one that only this
        // thread holds stays that way.
        self.samples.retain(|sample| Arc::strong_count(sample) > 1);
    }
}
