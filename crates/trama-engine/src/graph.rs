// SPDX-License-Identifier: GPL-3.0-or-later

//! Audio graphs ready to run on the audio thread.
//!
//! [`prepare`] checks a [`GraphDescription`] and works out, off the audio
//! thread, everything running it needs: the order of the nodes, a buffer for
//! every output jack, the buffers every input jack sums, the memory of each
//! looper, the voices of each synth and sampler, and the clock each
//! looper and metronome follows. A recorder gets its
//! tape apart, from the controller. Running a prepared graph never
//! allocates, locks or blocks.

use std::collections::VecDeque;
use std::ops::Range;

use rtrb::Producer;
use trama_dsp::Ramp;
use trama_protocol::{
    GraphDescription, MAX_GAIN, MAX_SCENES, MAX_TRACKS, MidiMessage, ModuleId, NodeId, NodeKind,
    SynthParam, TrackAction,
};

use crate::EngineError;
use crate::clips::{ClipAudio, ClipCopy, Progress};
use crate::looper::{Looper, LooperShape, Moment};
use crate::metronome::Metronome;
use crate::mixer::Mixer;
use crate::patch::Outbox;
use crate::recorder::{Recorder, TapeMark, TapePiece};
use crate::sampler::{PadTable, Sampler};
use crate::synth::Synth;

/// The most frames a graph runs at once. Longer blocks run in pieces.
pub(crate) const MAX_FRAMES: usize = 1024;

/// A graph the audio thread can run.
pub(crate) struct PreparedGraph {
    /// In the order they run: every node after the nodes it listens to.
    nodes: Vec<PreparedNode>,
    /// Each node's place in `nodes`, sorted by id, to find it quickly.
    by_id: Vec<(NodeId, usize)>,
    /// One buffer of [`MAX_FRAMES`] per output jack, end to end.
    buffers: Vec<f32>,
    /// For every input jack, the range of `sources` it sums.
    input_jacks: Vec<Range<usize>>,
    /// The output jacks (buffer numbers) that input jacks sum.
    sources: Vec<usize>,
    /// Where each input jack of the running node gathers its sources.
    gathered: Vec<f32>,
}

struct PreparedNode {
    id: NodeId,
    process: Process,
    /// The range of `input_jacks` that belongs to this node.
    inputs: Range<usize>,
    /// The number of this node's first output buffer.
    first_output: usize,
    outputs: usize,
}

enum Process {
    AudioInput { channel: usize },
    AudioOutput { channel: usize },
    Gain(GainState),
    Looper(Box<Looper>),
    Synth(Box<Synth>),
    Sampler(Box<Sampler>),
    Recorder(Box<Recorder>),
    Metronome(Box<Metronome>),
    Mixer(Box<Mixer>),
}

struct GainState {
    gain: f32,
    muted: bool,
    ramp: Ramp,
}

impl GainState {
    fn new(gain: f32, muted: bool) -> GainState {
        let gain = gain.clamp(0.0, MAX_GAIN);
        GainState {
            gain,
            muted,
            ramp: Ramp::at(if muted { 0.0 } else { gain }),
        }
    }

    fn level(&self) -> f32 {
        if self.muted { 0.0 } else { self.gain }
    }
}

/// The interleaved audio around one piece of a block.
pub(crate) struct Frames<'a> {
    pub input: &'a [f32],
    pub input_channels: usize,
    pub output: &'a mut [f32],
    pub output_channels: usize,
    /// The first frame of this piece within the block.
    pub offset: usize,
    /// How many frames this piece has, at most [`MAX_FRAMES`].
    pub len: usize,
}

impl PreparedGraph {
    pub(crate) fn empty() -> PreparedGraph {
        PreparedGraph {
            nodes: Vec::new(),
            by_id: Vec::new(),
            buffers: Vec::new(),
            input_jacks: Vec::new(),
            sources: Vec::new(),
            gathered: Vec::new(),
        }
    }

    /// Sets the gain of node `id`, ramped over `ramp` frames. Does nothing if
    /// `id` is not a gain or `gain` is not a number.
    pub(crate) fn set_gain(&mut self, id: NodeId, gain: f32, ramp: u32) {
        if !gain.is_finite() {
            return;
        }
        if let Some(state) = self.gain_mut(id) {
            state.gain = gain.clamp(0.0, MAX_GAIN);
            let level = state.level();
            state.ramp.glide_to(level, ramp);
        }
    }

    /// Mutes or unmutes node `id`, ramped over `ramp` frames. Does nothing if
    /// `id` is not a gain.
    pub(crate) fn set_muted(&mut self, id: NodeId, muted: bool, ramp: u32) {
        if let Some(state) = self.gain_mut(id) {
            state.muted = muted;
            let level = state.level();
            state.ramp.glide_to(level, ramp);
        }
    }

    /// Sets channel `channel` of the mixer `id`, ramped over `ramp` frames.
    /// Ignored if there is no such mixer.
    pub(crate) fn set_mixer_channel(
        &mut self,
        id: NodeId,
        channel: u8,
        [left, right]: [f32; 2],
        ramp: u32,
    ) {
        if let Some(mixer) = self.mixer_mut(id) {
            mixer.set_channel(channel, left, right, ramp);
        }
    }

    /// Sets the main output of the mixer `id`, ramped over `ramp` frames.
    /// Ignored if there is no such mixer.
    pub(crate) fn set_mixer_main(&mut self, id: NodeId, gain: f32, ramp: u32) {
        if let Some(mixer) = self.mixer_mut(id) {
            mixer.set_main(gain, ramp);
        }
    }

    /// Before this graph replaces `old`: every gain and mixer that `old`
    /// also has starts where it was in `old` and glides to its own levels
    /// over `ramp` frames, so swapping graphs does not click; every looper
    /// that `old` also has takes over its memory, loops and all; every
    /// synth that `old` also has plays on with its voices, every sampler
    /// with its samples and voices, every recorder with its tape, and every
    /// metronome with its click.
    pub(crate) fn continue_from(&mut self, old: &mut PreparedGraph, ramp: u32) {
        for node in &mut self.nodes {
            match &mut node.process {
                Process::Gain(state) => {
                    if let Some(previous) = old.gain(node.id) {
                        state.ramp = Ramp::at(previous.ramp.value());
                        let level = state.level();
                        state.ramp.glide_to(level, ramp);
                    }
                }
                Process::Looper(looper) => {
                    if let Some(previous) = old.looper_mut(node.id) {
                        looper.continue_from(previous);
                    }
                }
                Process::Synth(synth) => {
                    if let Some(previous) = old.synth_mut(node.id) {
                        synth.continue_from(previous);
                    }
                }
                Process::Sampler(sampler) => {
                    if let Some(previous) = old.sampler_mut(node.id) {
                        sampler.continue_from(previous);
                    }
                }
                Process::Recorder(recorder) => {
                    if let Some(previous) = old.recorder_mut(node.id) {
                        recorder.continue_from(previous);
                    }
                }
                Process::Metronome(metronome) => {
                    if let Some(previous) = old.metronome(node.id) {
                        metronome.continue_from(previous);
                    }
                }
                Process::Mixer(mixer) => {
                    if let Some(previous) = old.mixer_mut(node.id) {
                        mixer.continue_from(previous, ramp);
                    }
                }
                _ => {}
            }
        }
    }

    /// Plays `message` on node `id` when the master clock reaches sample
    /// `at`. Returns false if the node had no room left for it; a node
    /// that does not take notes, or is not there, ignores it.
    pub(crate) fn play(&mut self, id: NodeId, at: u64, message: MidiMessage) -> bool {
        let found = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok();
        let Some(found) = found else {
            return true;
        };
        match &mut self.nodes[self.by_id[found].1].process {
            Process::Synth(synth) => synth.queue(at, message),
            Process::Sampler(sampler) => sampler.queue(at, message),
            _ => true,
        }
    }

    /// Whether node `id` is there and takes notes.
    pub(crate) fn takes_notes(&self, id: NodeId) -> bool {
        let found = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok();
        found.is_some_and(|found| {
            matches!(
                self.nodes[self.by_id[found].1].process,
                Process::Synth(_) | Process::Sampler(_)
            )
        })
    }

    /// Sets `param` of the synth `id`. Ignored if there is no such synth.
    pub(crate) fn set_synth(&mut self, id: NodeId, param: SynthParam, value: f32) {
        if let Some(synth) = self.synth_mut(id) {
            synth.set(param, value);
        }
    }

    /// Sets the level of the sampler `id`. Ignored if there is no such
    /// sampler.
    pub(crate) fn set_sampler_level(&mut self, id: NodeId, level: f32) {
        if let Some(sampler) = self.sampler_mut(id) {
            sampler.set_level(level);
        }
    }

    /// Gives the sampler `id` the pads of `pads`, and gives back through
    /// `pads` those it had. Leaves `pads` as it is if there is no such
    /// sampler.
    pub(crate) fn swap_pads(&mut self, id: NodeId, pads: &mut Box<PadTable>) {
        if let Some(sampler) = self.sampler_mut(id) {
            sampler.swap_pads(pads);
        }
    }

    fn sampler_mut(&mut self, id: NodeId) -> Option<&mut Sampler> {
        let found = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        match &mut self.nodes[self.by_id[found].1].process {
            Process::Sampler(sampler) => Some(sampler),
            _ => None,
        }
    }

    fn synth_mut(&mut self, id: NodeId) -> Option<&mut Synth> {
        let found = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        match &mut self.nodes[self.by_id[found].1].process {
            Process::Synth(synth) => Some(synth),
            _ => None,
        }
    }

    /// What track `track` of the looper `id` does next. Ignored if there is
    /// no such looper or track.
    pub(crate) fn queue_track(
        &mut self,
        id: NodeId,
        track: u8,
        action: Option<TrackAction>,
        at: u64,
        latency: u32,
        out: &mut Outbox,
    ) {
        if let Some(looper) = self.looper_mut(id) {
            looper.queue(track, action, at, latency, out);
        }
    }

    pub(crate) fn delete_clip(
        &mut self,
        id: NodeId,
        track: u8,
        scene: u8,
        at: u64,
        out: &mut Outbox,
    ) {
        if let Some(looper) = self.looper_mut(id) {
            looper.delete(track, scene, at, out);
        }
    }

    /// The clock at `clock` among the patch's clocks stopped at sample
    /// `at`: so do the loopers that follow it.
    pub(crate) fn clock_stopped(&mut self, clock: usize, at: u64, out: &mut Outbox) {
        for node in &mut self.nodes {
            if let Process::Looper(looper) = &mut node.process {
                if looper.clock() == Some(clock) {
                    looper.halt(at, out);
                }
            }
        }
    }

    /// The loopers it runs, with their shapes.
    pub(crate) fn loopers(&self) -> Vec<(NodeId, LooperShape)> {
        self.nodes
            .iter()
            .filter_map(|node| match &node.process {
                Process::Looper(looper) => Some((node.id, looper.shape())),
                _ => None,
            })
            .collect()
    }

    /// Puts each of `clips` into its looper, converted to `sample_rate`.
    /// Returns those that are for no looper here, or do not fit.
    pub(crate) fn preload(&mut self, clips: Vec<ClipAudio>, sample_rate: u32) -> Vec<ClipAudio> {
        let mut refused = Vec::new();
        for clip in clips {
            let result = match self.looper_mut(clip.node) {
                Some(looper) => looper.preload(clip, sample_rate),
                None => Err(clip),
            };
            if let Err(clip) = result {
                refused.push(clip);
            }
        }
        refused
    }

    /// Copies up to `budget` more frames of the clip `copy` is for.
    pub(crate) fn copy_clip(&self, copy: &mut ClipCopy, budget: &mut usize) -> Progress {
        let found = self
            .by_id
            .binary_search_by_key(&copy.audio.node, |&(id, _)| id)
            .ok();
        match found.map(|found| &self.nodes[self.by_id[found].1].process) {
            Some(Process::Looper(looper)) => looper.copy(copy, budget),
            _ => Progress::Changed,
        }
    }

    /// The recorders it runs, with their channels.
    pub(crate) fn recorders(&self) -> Vec<(NodeId, u8)> {
        self.nodes
            .iter()
            .filter_map(|node| match &node.process {
                Process::Recorder(recorder) => Some((node.id, recorder.channels())),
                _ => None,
            })
            .collect()
    }

    /// Gives the recorder `id` the tape it copies what it hears to.
    pub(crate) fn give_tape(&mut self, id: NodeId, tape: Producer<TapePiece>) {
        if let Some(recorder) = self.recorder_mut(id) {
            recorder.give_tape(tape);
        }
    }

    /// Marks the tape of the recorder `id` with `mark` at sample `at`.
    /// Returns false if there is no such recorder.
    pub(crate) fn mark(&mut self, id: NodeId, mark: TapeMark, at: u64, out: &mut Outbox) -> bool {
        match self.recorder_mut(id) {
            Some(recorder) => {
                recorder.mark(mark, at, out);
                true
            }
            None => false,
        }
    }

    /// Marks the tape of every recorder with `mark` at sample `at`.
    pub(crate) fn mark_all(&mut self, mark: TapeMark, at: u64, out: &mut Outbox) {
        for node in &mut self.nodes {
            if let Process::Recorder(recorder) = &mut node.process {
                recorder.mark(mark, at, out);
            }
        }
    }

    fn recorder_mut(&mut self, id: NodeId) -> Option<&mut Recorder> {
        let found = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        match &mut self.nodes[self.by_id[found].1].process {
            Process::Recorder(recorder) => Some(recorder),
            _ => None,
        }
    }

    fn metronome(&self, id: NodeId) -> Option<&Metronome> {
        let found = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        match &self.nodes[self.by_id[found].1].process {
            Process::Metronome(metronome) => Some(metronome),
            _ => None,
        }
    }

    fn looper_mut(&mut self, id: NodeId) -> Option<&mut Looper> {
        let found = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        match &mut self.nodes[self.by_id[found].1].process {
            Process::Looper(looper) => Some(looper),
            _ => None,
        }
    }

    fn mixer_mut(&mut self, id: NodeId) -> Option<&mut Mixer> {
        let found = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        match &mut self.nodes[self.by_id[found].1].process {
            Process::Mixer(mixer) => Some(mixer),
            _ => None,
        }
    }

    fn gain(&self, id: NodeId) -> Option<&GainState> {
        let found = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        match &self.nodes[self.by_id[found].1].process {
            Process::Gain(state) => Some(state),
            _ => None,
        }
    }

    fn gain_mut(&mut self, id: NodeId) -> Option<&mut GainState> {
        let found = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        match &mut self.nodes[self.by_id[found].1].process {
            Process::Gain(state) => Some(state),
            _ => None,
        }
    }

    /// Runs every node over one piece of a block, adding what reaches the
    /// output nodes to `frames.output`.
    pub(crate) fn run(&mut self, frames: Frames<'_>, moment: &Moment<'_>, out: &mut Outbox) {
        let Frames {
            input,
            input_channels,
            output,
            output_channels,
            offset,
            len,
        } = frames;
        let PreparedGraph {
            nodes,
            buffers,
            input_jacks,
            sources,
            gathered,
            ..
        } = self;
        for node in nodes.iter_mut() {
            for (slot, jack) in input_jacks[node.inputs.clone()].iter().enumerate() {
                let into = &mut gathered[slot * MAX_FRAMES..][..len];
                into.fill(0.0);
                for &source in &sources[jack.clone()] {
                    let from = &buffers[source * MAX_FRAMES..][..len];
                    for (sum, sample) in into.iter_mut().zip(from) {
                        *sum += sample;
                    }
                }
            }
            let received = &gathered[..len.min(gathered.len())];
            match &mut node.process {
                &mut Process::AudioInput { channel } => {
                    let out = &mut buffers[node.first_output * MAX_FRAMES..][..len];
                    read_channel(input, input_channels, offset, channel, out);
                }
                Process::Gain(state) => {
                    let out = &mut buffers[node.first_output * MAX_FRAMES..][..len];
                    let ramp = &mut state.ramp;
                    for (out, sample) in out.iter_mut().zip(received) {
                        *out = sample * ramp.advance();
                    }
                }
                Process::Looper(looper) => {
                    let jacks = node.outputs * MAX_FRAMES;
                    let outputs = &mut buffers[node.first_output * MAX_FRAMES..][..jacks];
                    looper.run(&gathered[..], outputs, len, moment, out);
                }
                Process::Synth(synth) => {
                    let out = &mut buffers[node.first_output * MAX_FRAMES..][..len];
                    synth.run(out, moment.piece_start);
                }
                Process::Sampler(sampler) => {
                    let jacks = &mut buffers[node.first_output * MAX_FRAMES..][..2 * MAX_FRAMES];
                    let (left, right) = jacks.split_at_mut(MAX_FRAMES);
                    sampler.run(&mut left[..len], &mut right[..len], moment.piece_start);
                }
                Process::Recorder(recorder) => {
                    let jacks = node.outputs * MAX_FRAMES;
                    let outputs = &mut buffers[node.first_output * MAX_FRAMES..][..jacks];
                    recorder.run(&gathered[..], outputs, len, moment.piece_start, out);
                }
                Process::Metronome(metronome) => {
                    let jack = &mut buffers[node.first_output * MAX_FRAMES..][..len];
                    metronome.run(jack, moment, out);
                }
                Process::Mixer(mixer) => {
                    let jacks = &mut buffers[node.first_output * MAX_FRAMES..][..2 * MAX_FRAMES];
                    let (left, right) = jacks.split_at_mut(MAX_FRAMES);
                    mixer.run(&gathered[..], left, right, len);
                }
                &mut Process::AudioOutput { channel } if channel < output_channels => {
                    let start = offset * output_channels + channel;
                    let samples = output
                        .get_mut(start..)
                        .unwrap_or_default()
                        .iter_mut()
                        .step_by(output_channels);
                    for (out, sample) in samples.zip(received) {
                        // Whatever happened upstream, the sound card never
                        // gets a sample that is not a number.
                        if sample.is_finite() {
                            *out += sample;
                        }
                    }
                }
                Process::AudioOutput { .. } => {}
            }
        }
    }
}

/// Copies one channel of interleaved `input`, from frame `offset` on, into
/// `out`. What `input` does not have is silence.
fn read_channel(input: &[f32], channels: usize, offset: usize, channel: usize, out: &mut [f32]) {
    if channel >= channels {
        out.fill(0.0);
        return;
    }
    let samples = input
        .get(offset * channels + channel..)
        .unwrap_or_default()
        .iter()
        .step_by(channels);
    let mut written = 0;
    for (out, sample) in out.iter_mut().zip(samples) {
        *out = *sample;
        written += 1;
    }
    out[written..].fill(0.0);
}

/// Checks `description` and turns it into a graph the audio thread can run.
/// `clocks` are the patch's clocks, which loopers follow. A looper in
/// `running`, the loopers of the patch this one is to replace, is left
/// without memory: the swap moves that looper's in.
pub(crate) fn prepare(
    description: &GraphDescription,
    clocks: &[ModuleId],
    sample_rate: u32,
    running: &[(NodeId, LooperShape)],
) -> Result<PreparedGraph, EngineError> {
    let nodes = &description.nodes;

    let mut by_id: Vec<(NodeId, usize)> = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.id, index))
        .collect();
    by_id.sort_unstable();
    if let Some(pair) = by_id.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(EngineError::DuplicateNode(pair[0].0));
    }
    let index_of = |id: NodeId| {
        by_id
            .binary_search_by_key(&id, |&(id, _)| id)
            .map(|found| by_id[found].1)
            .map_err(|_| EngineError::UnknownNode(id))
    };

    for node in nodes {
        match node.kind {
            NodeKind::Gain { gain, .. } if !gain.is_finite() => {
                return Err(EngineError::InvalidGain(node.id));
            }
            NodeKind::Synth(settings) if !settings.is_valid() => {
                return Err(EngineError::InvalidSynth(node.id));
            }
            NodeKind::Sampler(settings) if !settings.is_valid() => {
                return Err(EngineError::InvalidSampler(node.id));
            }
            NodeKind::Recorder { channels } if !(1..=2).contains(&channels) => {
                return Err(EngineError::InvalidRecorder(node.id));
            }
            NodeKind::Mixer(settings) if !settings.is_valid() => {
                return Err(EngineError::InvalidMixer(node.id));
            }
            NodeKind::Metronome {
                clock: Some(clock), ..
            } if !clocks.contains(&clock) => {
                return Err(EngineError::UnknownMetronomeClock {
                    metronome: node.id,
                    clock,
                });
            }
            NodeKind::Looper {
                tracks,
                scenes,
                channels,
                seconds,
                synced,
                clock,
            } => {
                let fits = (1..=MAX_TRACKS).contains(&usize::from(tracks))
                    && (1..=MAX_SCENES).contains(&usize::from(scenes))
                    && (1..=2).contains(&channels)
                    && seconds > 0
                    && (synced || clock.is_none());
                if !fits {
                    return Err(EngineError::InvalidLooper(node.id));
                }
                if let Some(clock) = clock {
                    if !clocks.contains(&clock) {
                        return Err(EngineError::UnknownLooperClock {
                            looper: node.id,
                            clock,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    // Each cable as (from node, from jack, to node, to jack), by index.
    let mut cables = Vec::with_capacity(description.cables.len());
    for cable in &description.cables {
        let from = index_of(cable.from.node)?;
        let to = index_of(cable.to.node)?;
        if cable.from.index >= nodes[from].kind.outputs() {
            return Err(EngineError::NoSuchJack(cable.from));
        }
        if cable.to.index >= nodes[to].kind.inputs() {
            return Err(EngineError::NoSuchJack(cable.to));
        }
        cables.push((
            from,
            usize::from(cable.from.index),
            to,
            usize::from(cable.to.index),
        ));
    }

    let order = running_order(nodes.len(), &cables)?;

    let mut first_output = vec![0; nodes.len()];
    let mut outputs = 0;
    for &index in &order {
        first_output[index] = outputs;
        outputs += usize::from(nodes[index].kind.outputs());
    }

    let mut prepared_nodes = Vec::with_capacity(nodes.len());
    let mut input_jacks = Vec::new();
    let mut sources = Vec::new();
    let mut most_inputs = 0;
    for &index in &order {
        let node = &nodes[index];
        let jacks = usize::from(node.kind.inputs());
        most_inputs = most_inputs.max(jacks);
        let first_jack = input_jacks.len();
        for jack in 0..jacks {
            let start = sources.len();
            sources.extend(
                cables
                    .iter()
                    .filter(|&&(_, _, to, to_jack)| to == index && to_jack == jack)
                    .map(|&(from, from_jack, _, _)| first_output[from] + from_jack),
            );
            input_jacks.push(start..sources.len());
        }
        prepared_nodes.push(PreparedNode {
            id: node.id,
            process: match node.kind {
                NodeKind::AudioInput { channel } => Process::AudioInput {
                    channel: usize::from(channel),
                },
                NodeKind::AudioOutput { channel } => Process::AudioOutput {
                    channel: usize::from(channel),
                },
                NodeKind::Gain { gain, muted } => Process::Gain(GainState::new(gain, muted)),
                NodeKind::Looper { clock, .. } => {
                    let shape =
                        LooperShape::of(node.kind).ok_or(EngineError::InvalidLooper(node.id))?;
                    let clock = clock.and_then(|clock| clocks.iter().position(|&c| c == clock));
                    let keep = running.contains(&(node.id, shape));
                    Process::Looper(Box::new(Looper::new(
                        node.id,
                        shape,
                        clock,
                        sample_rate,
                        keep,
                    )))
                }
                NodeKind::Synth(settings) => {
                    Process::Synth(Box::new(Synth::new(settings, sample_rate)))
                }
                NodeKind::Sampler(settings) => {
                    Process::Sampler(Box::new(Sampler::new(settings, sample_rate)))
                }
                NodeKind::Recorder { channels } => {
                    Process::Recorder(Box::new(Recorder::new(channels)))
                }
                NodeKind::Mixer(settings) => Process::Mixer(Box::new(Mixer::new(settings))),
                NodeKind::Metronome { accent, clock } => {
                    let clock = clock.and_then(|clock| clocks.iter().position(|&c| c == clock));
                    Process::Metronome(Box::new(Metronome::new(
                        node.id,
                        accent,
                        clock,
                        sample_rate,
                    )))
                }
            },
            inputs: first_jack..input_jacks.len(),
            first_output: first_output[index],
            outputs: usize::from(node.kind.outputs()),
        });
    }

    let mut by_id: Vec<(NodeId, usize)> = prepared_nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.id, index))
        .collect();
    by_id.sort_unstable();

    Ok(PreparedGraph {
        nodes: prepared_nodes,
        by_id,
        buffers: vec![0.0; outputs * MAX_FRAMES],
        input_jacks,
        sources,
        gathered: vec![0.0; most_inputs * MAX_FRAMES],
    })
}

/// Orders the nodes so that each one comes after every node it listens to,
/// keeping the description's order where the cables allow it.
fn running_order(
    nodes: usize,
    cables: &[(usize, usize, usize, usize)],
) -> Result<Vec<usize>, EngineError> {
    let mut waiting_for = vec![0_usize; nodes];
    for &(_, _, to, _) in cables {
        waiting_for[to] += 1;
    }
    let mut ready: VecDeque<usize> = (0..nodes).filter(|&n| waiting_for[n] == 0).collect();
    let mut order = Vec::with_capacity(nodes);
    while let Some(node) = ready.pop_front() {
        order.push(node);
        for &(from, _, to, _) in cables {
            if from == node {
                waiting_for[to] -= 1;
                if waiting_for[to] == 0 {
                    ready.push_back(to);
                }
            }
        }
    }
    if order.len() < nodes {
        return Err(EngineError::Loop);
    }
    Ok(order)
}
