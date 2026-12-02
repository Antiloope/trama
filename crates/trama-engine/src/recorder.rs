// SPDX-License-Identifier: GPL-3.0-or-later

//! Recorders: nodes of the audio graph that send on what reaches them, as
//! it came, and copy it to a tape.
//!
//! A tape is a lock-free queue of pieces, each a few milliseconds of what
//! the recorder heard, stamped with the sample of the master clock it
//! starts on, and of marks. A recorder copies every sample, whatever its
//! takes do: it marks the sample each take starts, pauses, resumes and
//! stops on, and the samples other commands took effect on, and the
//! tape's reader, outside the engine, keeps what the marks say. A mark
//! comes before the piece that holds its sample.
//!
//! A tape is made, and every page of it written to once, when its
//! recorder joins the patch, off the audio thread. A recorder in the next
//! patch keeps its tape, so a take goes on while the patch changes. A
//! piece that finds the tape full is lost, and the reader sees the gap in
//! the samples the pieces start on.

use rtrb::{Consumer, Producer, RingBuffer};
use trama_protocol::{NodeId, TakeAction};

use crate::graph::MAX_FRAMES;
use crate::patch::Outbox;

/// The frames of a piece of tape.
pub const PIECE_FRAMES: usize = 256;

/// How much a tape holds before its reader must have read it.
const TAPE_SECONDS: usize = 8;

/// What a mark on a tape says happened on its sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapeMark {
    Take(TakeAction),
    /// [`EngineCommand::MarkTapes`](trama_protocol::EngineCommand::MarkTapes)
    /// with this id.
    Commands(u32),
}

/// A few milliseconds of what a recorder heard, or a mark.
#[derive(Clone, Copy)]
pub struct TapePiece {
    /// The sample of the master clock its first frame was heard on, or
    /// the sample of its mark.
    pub start: u64,
    /// A mark holds no frames.
    pub mark: Option<TapeMark>,
    frames: usize,
    channels: usize,
    samples: [f32; PIECE_FRAMES * 2],
}

impl TapePiece {
    const EMPTY: TapePiece = TapePiece {
        start: 0,
        mark: None,
        frames: 0,
        channels: 1,
        samples: [0.0; PIECE_FRAMES * 2],
    };

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Interleaved, as many channels as its recorder has. Never a sample
    /// that is not a number: those are silence, as on the sound card.
    pub fn samples(&self) -> &[f32] {
        &self.samples[..self.frames * self.channels]
    }
}

/// The tape of the recorder `node`, to read outside the engine.
pub struct Tape {
    pub node: NodeId,
    pub channels: u8,
    pub sample_rate: u32,
    pieces: Consumer<TapePiece>,
}

impl Tape {
    /// The next piece or mark, if there is one yet.
    pub fn read(&mut self) -> Option<TapePiece> {
        self.pieces.pop().ok()
    }

    /// Whether its recorder left the engine, and nothing more will come
    /// once it is read to the end.
    pub fn is_done(&self) -> bool {
        self.pieces.is_abandoned()
    }
}

/// A new tape for a recorder of `channels` channels, and the end its
/// recorder writes to.
pub(crate) fn tape(node: NodeId, channels: u8, sample_rate: u32) -> (Producer<TapePiece>, Tape) {
    let capacity = sample_rate as usize * TAPE_SECONDS / PIECE_FRAMES + 1;
    let (mut producer, mut consumer) = RingBuffer::new(capacity);
    // The audio thread writes into it, so the system must have provided
    // its memory already.
    for _ in 0..capacity {
        let _ = producer.push(TapePiece::EMPTY);
    }
    while consumer.pop().is_ok() {}
    let tape = Tape {
        node,
        channels,
        sample_rate,
        pieces: consumer,
    };
    (producer, tape)
}

pub(crate) struct Recorder {
    channels: usize,
    /// `None` until it is given one, or takes over the tape of the
    /// recorder it replaces.
    tape: Option<Producer<TapePiece>>,
    /// The piece being filled.
    piece: Box<TapePiece>,
}

impl Recorder {
    pub(crate) fn new(channels: u8) -> Recorder {
        Recorder {
            channels: usize::from(channels),
            tape: None,
            piece: Box::new(TapePiece {
                channels: usize::from(channels),
                ..TapePiece::EMPTY
            }),
        }
    }

    pub(crate) fn channels(&self) -> u8 {
        self.channels as u8
    }

    pub(crate) fn give_tape(&mut self, tape: Producer<TapePiece>) {
        self.tape = Some(tape);
    }

    /// Marks its tape with `mark` at sample `at`, the start of a block.
    pub(crate) fn mark(&mut self, mark: TapeMark, at: u64, out: &mut Outbox) {
        let Some(tape) = self.tape.as_mut() else {
            return;
        };
        let piece = TapePiece {
            start: at,
            mark: Some(mark),
            ..TapePiece::EMPTY
        };
        if tape.push(piece).is_err() {
            out.dropped += 1;
        }
    }

    /// Before this recorder replaces `old`: one without a tape of its own
    /// goes on with `old`'s, and with the piece it was filling.
    pub(crate) fn continue_from(&mut self, old: &mut Recorder) {
        if self.tape.is_none() && old.channels == self.channels {
            self.tape = old.tape.take();
            std::mem::swap(&mut self.piece, &mut old.piece);
        }
    }

    /// Sends what its input jacks gathered out of its output jacks, and
    /// copies `len` frames of it, heard from sample `start` on, to the
    /// tape. `gathered` and `outputs` hold a buffer of [`MAX_FRAMES`] per
    /// jack, end to end.
    pub(crate) fn run(
        &mut self,
        gathered: &[f32],
        outputs: &mut [f32],
        len: usize,
        start: u64,
        out: &mut Outbox,
    ) {
        let channels = self.channels;
        for channel in 0..channels {
            outputs[channel * MAX_FRAMES..][..len]
                .copy_from_slice(&gathered[channel * MAX_FRAMES..][..len]);
        }
        let Some(tape) = self.tape.as_mut() else {
            return;
        };
        let mut done = 0;
        while done < len {
            let piece = &mut *self.piece;
            if piece.frames > 0 && piece.start + piece.frames as u64 != start + done as u64 {
                send(tape, piece, out);
            }
            if piece.frames == 0 {
                piece.start = start + done as u64;
            }
            let take = (PIECE_FRAMES - piece.frames).min(len - done);
            for channel in 0..channels {
                let from = &gathered[channel * MAX_FRAMES + done..][..take];
                let into = piece.samples[piece.frames * channels + channel..]
                    .iter_mut()
                    .step_by(channels);
                for (into, &sample) in into.zip(from) {
                    *into = if sample.is_finite() { sample } else { 0.0 };
                }
            }
            piece.frames += take;
            done += take;
            if piece.frames == PIECE_FRAMES {
                send(tape, piece, out);
            }
        }
    }
}

/// Puts `piece` on `tape`, or loses it if the tape is full, and starts a
/// new one.
fn send(tape: &mut Producer<TapePiece>, piece: &mut TapePiece, out: &mut Outbox) {
    if tape.push(*piece).is_err() {
        out.dropped += 1;
    }
    piece.frames = 0;
}
