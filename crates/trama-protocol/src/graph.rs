// SPDX-License-Identifier: GPL-3.0-or-later

//! The audio graph as data: nodes and the cables between them.
//!
//! Whoever builds a patch writes a [`GraphDescription`]; the engine checks
//! it and prepares it, off the audio thread, into a graph it can run. It
//! works like a patchbay:
//!
//! - every cable carries one channel of audio, so stereo is two cables;
//! - an output jack can feed any number of cables;
//! - cables that arrive at the same input jack are summed;
//! - cables never form a loop.
//!
//! The author of a description chooses each node's [`NodeId`]. A node with
//! the same id in the next description is the same node, so a gain keeps
//! the level it was at instead of jumping, and a looper its loops.

use std::fmt;

use crate::name::ModuleId;
use crate::sampler::SamplerSettings;
use crate::synth::SynthSettings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u32);

impl NodeId {
    /// This node's jack `index`, counting from 0.
    pub fn jack(self, index: u16) -> Jack {
        Jack { node: self, index }
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// The loudest a gain goes: four times louder, +12 dB.
pub const MAX_GAIN: f32 = 4.0;

/// The most channels a mixer has.
pub const MAX_MIXER_CHANNELS: usize = 16;

/// A mixer as the engine plays it: channels, each mono or stereo, summed
/// into a stereo main output. Each channel's input jacks come after the
/// previous channel's: one for a mono channel, left then right for a
/// stereo one. Its output jacks are the main output's left and right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerSettings {
    /// 1 to [`MAX_MIXER_CHANNELS`].
    pub channels: u8,
    /// Whether each channel is stereo, counting from 0. Those past
    /// `channels` count for nothing.
    pub stereo: [bool; MAX_MIXER_CHANNELS],
    /// How much of each channel reaches the left and the right of the
    /// main output: linear factors from 0 to [`MAX_GAIN`], its level, pan
    /// and mute together.
    pub to_main: [[f32; 2]; MAX_MIXER_CHANNELS],
    /// The main output's level and mute, as one linear factor from 0 to
    /// [`MAX_GAIN`].
    pub main: f32,
}

impl MixerSettings {
    /// Whether its channels are 1 to [`MAX_MIXER_CHANNELS`] and every
    /// factor is a number.
    pub fn is_valid(&self) -> bool {
        (1..=MAX_MIXER_CHANNELS).contains(&usize::from(self.channels))
            && self.main.is_finite()
            && self.to_main.iter().flatten().all(|f| f.is_finite())
    }

    /// How many input jacks it has: one per mono channel, two per stereo
    /// one.
    pub fn inputs(&self) -> u16 {
        self.stereo
            .iter()
            .take(usize::from(self.channels))
            .map(|&stereo| if stereo { 2 } else { 1 })
            .sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NodeKind {
    /// One channel of the sound card's input, counting from 0. A channel the
    /// card does not have is silent.
    AudioInput { channel: u16 },
    /// One channel of the sound card's output, counting from 0. Sound sent
    /// to a channel the card does not have goes nowhere.
    AudioOutput { channel: u16 },
    /// Multiplies what it receives by `gain`, a linear factor from 0 to
    /// [`MAX_GAIN`]. Muted, it sends silence and remembers `gain`.
    Gain { gain: f32, muted: bool },
    /// Records what reaches it into loops and plays them: `tracks` tracks
    /// (1 to [`MAX_TRACKS`](crate::MAX_TRACKS)) of `scenes` clips (1 to
    /// [`MAX_SCENES`](crate::MAX_SCENES)), each of `channels` channels (1
    /// or 2). Its jacks, inputs and outputs alike, go track by track and
    /// channel by channel: jack 0 is the first channel of track 0.
    ///
    /// Its clips share `seconds` seconds of memory. A `synced` looper's
    /// clips last whole bars of its `clock`, follow its tempo and start on
    /// its bars; without a clock its tracks stay stopped, and what they are
    /// asked to do waits for one. A looper that is not synced has no
    /// clock: its clips last as long as they were recorded and start at
    /// once.
    Looper {
        tracks: u8,
        scenes: u8,
        channels: u8,
        seconds: u32,
        synced: bool,
        clock: Option<ModuleId>,
    },
    /// Trama's own synth: it plays the notes it is sent, and sends its
    /// sound out of its one jack. It has no input jacks.
    Synth(SynthSettings),
    /// Trama's sampler: it plays the samples of its pads for the notes it
    /// is sent, out of two jacks, left and right. It has no input jacks;
    /// its samples reach the engine apart from the graph.
    Sampler(SamplerSettings),
    /// Trama's mixer: see [`MixerSettings`].
    Mixer(MixerSettings),
    /// Sends what reaches each of its `channels` input jacks (1 or 2) out
    /// of the output jack of the same number, as it came, and copies it to
    /// a tape that is read outside the engine.
    Recorder { channels: u8 },
    /// A click on every beat of `clock`, out of its one jack, while that
    /// clock plays. With `accent`, the first beat of each bar is higher and
    /// louder. It has no input jacks. Without a clock it is silent.
    Metronome {
        accent: bool,
        clock: Option<ModuleId>,
    },
}

impl NodeKind {
    /// How many input jacks a node of this kind has.
    pub fn inputs(self) -> u16 {
        match self {
            NodeKind::AudioInput { .. }
            | NodeKind::Synth(_)
            | NodeKind::Sampler(_)
            | NodeKind::Metronome { .. } => 0,
            NodeKind::AudioOutput { .. } | NodeKind::Gain { .. } => 1,
            NodeKind::Looper {
                tracks, channels, ..
            } => u16::from(tracks) * u16::from(channels),
            NodeKind::Recorder { channels } => u16::from(channels),
            NodeKind::Mixer(settings) => settings.inputs(),
        }
    }

    /// How many output jacks a node of this kind has.
    pub fn outputs(self) -> u16 {
        match self {
            NodeKind::AudioOutput { .. } => 0,
            NodeKind::AudioInput { .. }
            | NodeKind::Gain { .. }
            | NodeKind::Synth(_)
            | NodeKind::Metronome { .. } => 1,
            NodeKind::Sampler(_) | NodeKind::Mixer(_) => 2,
            NodeKind::Looper {
                tracks, channels, ..
            } => u16::from(tracks) * u16::from(channels),
            NodeKind::Recorder { channels } => u16::from(channels),
        }
    }

    /// Whether it plays notes sent to it, by step players or as
    /// [`EngineCommand::PlayMidi`](crate::EngineCommand::PlayMidi).
    pub fn takes_notes(self) -> bool {
        matches!(self, NodeKind::Synth(_) | NodeKind::Sampler(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
}

/// A jack of a node: an output jack where a cable starts, or an input jack
/// where it ends. Each kind of node numbers its jacks from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Jack {
    pub node: NodeId,
    pub index: u16,
}

impl fmt::Display for Jack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "jack {} of node {}", self.index, self.node)
    }
}

/// One channel of audio from an output jack to an input jack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cable {
    pub from: Jack,
    pub to: Jack,
}

/// A whole patch. The engine runs nodes in the order the cables require,
/// whatever order they are listed in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GraphDescription {
    pub nodes: Vec<Node>,
    pub cables: Vec<Cable>,
}

impl GraphDescription {
    pub fn new() -> GraphDescription {
        GraphDescription::default()
    }

    /// Adds a node and gives its id back, to connect it.
    pub fn add(&mut self, id: NodeId, kind: NodeKind) -> NodeId {
        self.nodes.push(Node { id, kind });
        id
    }

    pub fn connect(&mut self, from: Jack, to: Jack) {
        self.cables.push(Cable { from, to });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jacks_follow_the_kind_of_node() {
        let input = NodeKind::AudioInput { channel: 0 };
        let output = NodeKind::AudioOutput { channel: 0 };
        let gain = NodeKind::Gain {
            gain: 1.0,
            muted: false,
        };
        assert_eq!((input.inputs(), input.outputs()), (0, 1));
        assert_eq!((output.inputs(), output.outputs()), (1, 0));
        assert_eq!((gain.inputs(), gain.outputs()), (1, 1));
        let looper = NodeKind::Looper {
            tracks: 8,
            scenes: 4,
            channels: 2,
            seconds: 60,
            synced: false,
            clock: None,
        };
        assert_eq!((looper.inputs(), looper.outputs()), (16, 16));
        let synth = NodeKind::Synth(SynthSettings::default());
        assert_eq!((synth.inputs(), synth.outputs()), (0, 1));
        assert!(synth.takes_notes() && !gain.takes_notes());
        let sampler = NodeKind::Sampler(SamplerSettings::default());
        assert_eq!((sampler.inputs(), sampler.outputs()), (0, 2));
        assert!(sampler.takes_notes());
        let recorder = NodeKind::Recorder { channels: 2 };
        assert_eq!((recorder.inputs(), recorder.outputs()), (2, 2));
        let metronome = NodeKind::Metronome {
            accent: true,
            clock: None,
        };
        assert_eq!((metronome.inputs(), metronome.outputs()), (0, 1));
        assert!(!metronome.takes_notes());
        let mut stereo = [false; MAX_MIXER_CHANNELS];
        stereo[1] = true;
        stereo[5] = true;
        let mixer = NodeKind::Mixer(MixerSettings {
            channels: 3,
            stereo,
            to_main: [[1.0; 2]; MAX_MIXER_CHANNELS],
            main: 1.0,
        });
        assert_eq!(
            (mixer.inputs(), mixer.outputs()),
            (4, 2),
            "mono, stereo, mono"
        );
        assert!(!mixer.takes_notes());
    }

    #[test]
    fn a_mixer_needs_channels_and_numbers() {
        let mixer = MixerSettings {
            channels: 1,
            stereo: [false; MAX_MIXER_CHANNELS],
            to_main: [[0.5; 2]; MAX_MIXER_CHANNELS],
            main: 1.0,
        };
        assert!(mixer.is_valid());
        assert!(
            !MixerSettings {
                channels: 0,
                ..mixer
            }
            .is_valid()
        );
        assert!(
            !MixerSettings {
                channels: 17,
                ..mixer
            }
            .is_valid()
        );
        assert!(
            !MixerSettings {
                main: f32::NAN,
                ..mixer
            }
            .is_valid()
        );
        let mut to_main = mixer.to_main;
        to_main[15][1] = f32::INFINITY;
        assert!(!MixerSettings { to_main, ..mixer }.is_valid());
    }

    #[test]
    fn a_description_lists_what_was_added() {
        let mut graph = GraphDescription::new();
        let input = graph.add(NodeId(1), NodeKind::AudioInput { channel: 0 });
        let output = graph.add(NodeId(2), NodeKind::AudioOutput { channel: 1 });
        graph.connect(input.jack(0), output.jack(0));
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(
            graph.cables,
            vec![Cable {
                from: Jack {
                    node: NodeId(1),
                    index: 0
                },
                to: Jack {
                    node: NodeId(2),
                    index: 0
                },
            }]
        );
    }
}
