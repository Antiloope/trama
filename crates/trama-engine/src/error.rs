// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

use trama_protocol::{Jack, MAX_PADS, MAX_SCENES, MAX_TRACKS, MAX_VOICES, ModuleId, NodeId};

/// Why a patch cannot be prepared, or cannot be sent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EngineError {
    DuplicateNode(NodeId),
    /// A cable names a node the graph does not have.
    UnknownNode(NodeId),
    /// A cable starts at an output jack, or ends at an input jack, that its
    /// node does not have.
    NoSuchJack(Jack),
    Loop,
    /// A gain that is not a number, or infinite.
    InvalidGain(NodeId),
    /// A looper with no tracks or too many, no scenes or too many, other
    /// than one or two channels, or no memory.
    InvalidLooper(NodeId),
    /// A synth with no voices or too many, or a setting that is not a
    /// number or outside its limits.
    InvalidSynth(NodeId),
    /// A sampler with no pads or more than
    /// [`MAX_PADS`](trama_protocol::MAX_PADS), pads beyond MIDI's notes, no
    /// voices or too many, or a level outside its limits.
    InvalidSampler(NodeId),
    /// A recorder of other than one or two channels.
    InvalidRecorder(NodeId),
    /// A mixer with no channels or too many, or a factor that is not a
    /// number.
    InvalidMixer(NodeId),
    /// Pad `pad` (from 0) given to sampler `node` plays no frame of its
    /// sample, or frames beyond it.
    InvalidPad {
        node: NodeId,
        pad: usize,
    },
    /// A looper follows a clock the patch does not have.
    UnknownLooperClock {
        looper: NodeId,
        clock: ModuleId,
    },
    /// A metronome follows a clock the patch does not have.
    UnknownMetronomeClock {
        metronome: NodeId,
        clock: ModuleId,
    },
    /// Two clocks or step players with the same name.
    DuplicateModule(ModuleId),
    /// A clock whose tempo is not a number, or whose bars have no beats.
    InvalidTempo(ModuleId),
    /// A step player follows a clock the patch does not have.
    UnknownClock {
        player: ModuleId,
        clock: ModuleId,
    },
    /// A step player sends its notes to a node the graph does not have, or
    /// that does not take notes.
    NotAnInstrument {
        player: ModuleId,
        node: NodeId,
    },
    /// A step player with no steps, more than
    /// [`MAX_STEPS`](trama_protocol::MAX_STEPS), or steps of no pulses.
    InvalidStepPlayer(ModuleId),
    /// The engine has as many patches waiting as it can hold.
    QueueFull,
    /// A copy was asked for of a clip that holds no recording.
    EmptyClip {
        node: NodeId,
        track: u8,
        scene: u8,
    },
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::DuplicateNode(id) => write!(f, "two nodes have the id {id}"),
            EngineError::UnknownNode(id) => {
                write!(
                    f,
                    "a cable goes to or from node {id}, which is not in the graph"
                )
            }
            EngineError::NoSuchJack(jack) => write!(f, "a cable uses {jack}, which does not exist"),
            EngineError::Loop => f.write_str("the cables form a loop"),
            EngineError::InvalidGain(id) => write!(f, "node {id} has a gain that is not a number"),
            EngineError::InvalidLooper(id) => write!(
                f,
                "looper {id} needs 1 to {MAX_TRACKS} tracks, 1 to {MAX_SCENES} scenes, 1 or 2 \
                 channels and some memory"
            ),
            EngineError::InvalidSynth(id) => write!(
                f,
                "synth {id} needs 1 to {MAX_VOICES} voices and every setting within its limits"
            ),
            EngineError::InvalidSampler(id) => write!(
                f,
                "sampler {id} needs 1 to {MAX_PADS} pads on MIDI notes, 1 to {MAX_VOICES} voices \
                 and a level within its limits"
            ),
            EngineError::InvalidRecorder(id) => write!(f, "recorder {id} needs 1 or 2 channels"),
            EngineError::InvalidMixer(id) => write!(
                f,
                "mixer {id} needs 1 to 16 channels and levels that are numbers"
            ),
            EngineError::InvalidPad { node, pad } => write!(
                f,
                "pad {pad} of sampler {node} plays no frame of its sample, or frames beyond it"
            ),
            EngineError::UnknownLooperClock { looper, clock } => write!(
                f,
                "looper {looper} follows clock {clock}, which is not in the patch"
            ),
            EngineError::UnknownMetronomeClock { metronome, clock } => write!(
                f,
                "metronome {metronome} follows clock {clock}, which is not in the patch"
            ),
            EngineError::DuplicateModule(id) => {
                write!(f, "two clocks or step players are called {id}")
            }
            EngineError::InvalidTempo(id) => {
                write!(
                    f,
                    "clock {id} has a tempo that is not a number, or bars of no beats"
                )
            }
            EngineError::UnknownClock { player, clock } => {
                write!(
                    f,
                    "step player {player} follows clock {clock}, which is not in the patch"
                )
            }
            EngineError::NotAnInstrument { player, node } => write!(
                f,
                "step player {player} sends notes to node {node}, which does not play them"
            ),
            EngineError::InvalidStepPlayer(id) => {
                write!(
                    f,
                    "step player {id} has no steps, too many, or steps of no length"
                )
            }
            EngineError::QueueFull => f.write_str("the engine has too many patches waiting"),
            EngineError::EmptyClip { node, track, scene } => write!(
                f,
                "clip {scene} of track {track} of looper {node} holds no recording"
            ),
        }
    }
}

impl std::error::Error for EngineError {}
