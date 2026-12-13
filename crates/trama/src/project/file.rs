// SPDX-License-Identifier: GPL-3.0-or-later

//! `trama.yaml`: the modules of a project, with their settings and what was
//! played into them, its connections, and whether it saves itself.
//!
//! The file counts from 1, as people do: channels, scale degrees, scenes and
//! tracks. Connections are written as [`trama_core::text`] says, and name
//! devices as `gear.yaml` ([`super::gear`]) calls them. A module's entry is
//! also what the API takes to add one.

use std::fmt;

use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use trama_core::modules::gain::GainSettings;
use trama_core::modules::keyboard::KeyboardSettings;
use trama_core::modules::looper::{
    LoopTiming, LooperSettings, LooperState, PlayingPress, RecordedClip,
};
use trama_core::modules::metronome::MetronomeSettings;
use trama_core::modules::mixer::{MixerChannel, MixerState};
use trama_core::modules::recorder::RecorderSettings;
use trama_core::modules::sampler::{PadSample, Region, SamplerState};
use trama_core::modules::step_sequencer::{Step, StepSequencerSettings, StepSequencerState};
use trama_core::music::Scale;
use trama_core::text::{map, parse_map, split_connection};
use trama_core::{Connection, Core, Curve, MAIN_CLOCK, ModuleState, Transform};
use trama_protocol::{
    Channel, FilterMode, MAX_VOICES, ModuleId, SamplerMode, SamplerPlay, SamplerSettings,
    SynthParam, SynthSettings, Waveform,
};

use std::collections::BTreeMap;

use super::gear::{DeviceEntry, Gear, SynthEntry};

/// The version of the file Trama writes. It reads every version up to it.
pub const VERSION: u32 = 1;

/// The tempo of a project whose file gives its main clock none.
pub const DEFAULT_BPM: f64 = 120.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFile {
    pub version: u32,
    #[serde(default = "yes")]
    pub autosave: bool,
    #[serde(default)]
    pub modules: Modules,
    #[serde(default)]
    pub connections: Vec<ConnectionEntry>,
    /// Where each box sits on the web page's canvas, `[x, y]` by the name
    /// of its device or module.
    #[serde(default, skip_serializing_if = "Layout::is_empty")]
    pub layout: Layout,
}

pub type Layout = BTreeMap<String, [i32; 2]>;

fn yes() -> bool {
    true
}

/// The modules by name, in the order they were added.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Modules(pub Vec<(String, ModuleEntry)>);

/// A module, as a project file and the API write it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ModuleEntry {
    Clock(ClockEntry),
    StepSequencer(SequencerEntry),
    Gain(GainEntry),
    Mixer(MixerEntry),
    Looper(LooperEntry),
    Keyboard(KeyboardEntry),
    Synth(SynthModuleEntry),
    Sampler(SamplerEntry),
    Recorder(RecorderEntry),
    Metronome(MetronomeEntry),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MetronomeEntry {
    /// Whether the first beat of a bar is higher, louder and another color.
    pub accent: bool,
}

impl Default for MetronomeEntry {
    fn default() -> MetronomeEntry {
        MetronomeEntry {
            accent: MetronomeSettings::default().accent,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClockEntry {
    pub bpm: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SequencerEntry {
    pub steps: u8,
    pub rows: u8,
    /// The MIDI note of the bottom row.
    pub root: u8,
    pub scale: String,
    pub rate: u32,
    /// The MIDI channel it played on, in a project from before a synth
    /// device kept the channel it listens on. Opening the project gives it
    /// to the synths the module plays; it is never written.
    #[serde(default, skip_serializing)]
    pub channel: Option<u8>,
    pub octave: i8,
    /// One entry per step, or none for an empty pattern.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pattern: Vec<Option<StepEntry>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepEntry {
    /// The scale degree, 1 for the root: the row of the grid, from the
    /// bottom.
    pub degree: u8,
    #[serde(default = "full_velocity")]
    pub velocity: u8,
}

fn full_velocity() -> u8 {
    100
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GainEntry {
    pub level_db: f32,
    pub muted: bool,
}

/// A mixer: its channels, its main output, and the level, pan and mute of
/// each channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MixerEntry {
    /// 1 to 16.
    pub channels: Vec<ChannelKind>,
    /// The main output's level, in decibels.
    pub level_db: f32,
    pub muted: bool,
    /// Channel by channel, from the first. A channel past the last strip
    /// is at 0 dB, centred and not muted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub strips: Vec<StripEntry>,
}

impl Default for MixerEntry {
    fn default() -> MixerEntry {
        MixerEntry {
            channels: vec![ChannelKind::Mono; 4],
            level_db: 0.0,
            muted: false,
            strips: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChannelKind {
    Mono,
    Stereo,
}

/// What a channel of a mixer is set to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StripEntry {
    /// Decibels.
    pub level_db: f32,
    /// -100 (all left) to 100 (all right).
    pub pan: f32,
    pub muted: bool,
}

impl MixerEntry {
    fn state(&self) -> Result<MixerState, String> {
        if self.strips.len() > self.channels.len() {
            return Err("a mixer has one strip per channel at most".into());
        }
        let strips = self
            .strips
            .iter()
            .copied()
            .chain(std::iter::repeat(StripEntry::default()));
        Ok(MixerState {
            channels: self
                .channels
                .iter()
                .zip(strips)
                .map(|(kind, strip)| MixerChannel {
                    stereo: *kind == ChannelKind::Stereo,
                    level_db: strip.level_db,
                    pan: strip.pan,
                    muted: strip.muted,
                })
                .collect(),
            level_db: self.level_db,
            muted: self.muted,
        })
    }
}

impl From<&MixerState> for MixerEntry {
    fn from(state: &MixerState) -> MixerEntry {
        MixerEntry {
            channels: state
                .channels
                .iter()
                .map(|c| {
                    if c.stereo {
                        ChannelKind::Stereo
                    } else {
                        ChannelKind::Mono
                    }
                })
                .collect(),
            level_db: state.level_db,
            muted: state.muted,
            strips: state
                .channels
                .iter()
                .map(|c| StripEntry {
                    level_db: c.level_db,
                    pan: c.pan,
                    muted: c.muted,
                })
                .collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RecorderEntry {
    /// 1 or 2.
    pub channels: u8,
    /// Seconds.
    pub capture: u32,
}

impl Default for RecorderEntry {
    fn default() -> RecorderEntry {
        let settings = RecorderSettings::default();
        RecorderEntry {
            channels: settings.channels,
            capture: settings.capture,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KeyboardEntry {
    /// The MIDI channel it played on, in a project from before a synth
    /// device kept the channel it listens on. Opening the project gives it
    /// to the synths the module plays; it is never written.
    #[serde(default, skip_serializing)]
    pub channel: Option<u8>,
    /// The MIDI note of the bottom-left pad.
    pub root: u8,
}

impl Default for KeyboardEntry {
    fn default() -> KeyboardEntry {
        KeyboardEntry {
            channel: None,
            root: KeyboardSettings::default().root,
        }
    }
}

/// A synth: its settings, named as its inputs are, in their units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SynthModuleEntry {
    /// 1 to 16.
    pub voices: u8,
    /// sine, triangle, saw or pulse.
    pub osc1: String,
    pub osc2: String,
    /// Semitones.
    pub detune: f32,
    pub mix: f32,
    pub pulse_width: f32,
    pub noise: f32,
    /// lowpass, highpass or bandpass.
    pub filter: String,
    /// Hz.
    pub cutoff: f32,
    pub resonance: f32,
    /// Octaves.
    pub filter_env: f32,
    /// Seconds, as every time here.
    pub filter_attack: f32,
    pub filter_decay: f32,
    pub filter_sustain: f32,
    pub filter_release: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    /// Hz.
    pub lfo_rate: f32,
    /// Octaves.
    pub lfo_filter: f32,
    /// Semitones.
    pub vibrato: f32,
    /// Decibels.
    pub level: f32,
}

impl Default for SynthModuleEntry {
    fn default() -> SynthModuleEntry {
        SynthModuleEntry::from(&SynthSettings::default())
    }
}

impl From<&SynthSettings> for SynthModuleEntry {
    fn from(settings: &SynthSettings) -> SynthModuleEntry {
        SynthModuleEntry {
            voices: settings.voices,
            osc1: settings.osc1.name().into(),
            osc2: settings.osc2.name().into(),
            detune: settings.detune,
            mix: settings.mix,
            pulse_width: settings.pulse_width,
            noise: settings.noise,
            filter: settings.filter.name().into(),
            cutoff: settings.cutoff,
            resonance: settings.resonance,
            filter_env: settings.filter_env,
            filter_attack: settings.filter_attack,
            filter_decay: settings.filter_decay,
            filter_sustain: settings.filter_sustain,
            filter_release: settings.filter_release,
            attack: settings.attack,
            decay: settings.decay,
            sustain: settings.sustain,
            release: settings.release,
            lfo_rate: settings.lfo_rate,
            lfo_filter: settings.lfo_filter,
            vibrato: settings.vibrato,
            level: settings.level,
        }
    }
}

impl SynthModuleEntry {
    /// The settings it describes, or what is wrong with them.
    pub fn settings(&self) -> Result<SynthSettings, String> {
        if !(1..=MAX_VOICES).contains(&self.voices) {
            return Err(format!("voices go from 1 to {MAX_VOICES}"));
        }
        let choice = |param: SynthParam, name: &str| {
            format!(
                "{} is one of {}, not {name:?}",
                param.name(),
                param.choices().join(", ")
            )
        };
        let waveform =
            |param, name: &str| Waveform::from_name(name).ok_or_else(|| choice(param, name));
        let settings = SynthSettings {
            voices: self.voices,
            osc1: waveform(SynthParam::Osc1, &self.osc1)?,
            osc2: waveform(SynthParam::Osc2, &self.osc2)?,
            detune: self.detune,
            mix: self.mix,
            pulse_width: self.pulse_width,
            noise: self.noise,
            filter: FilterMode::from_name(&self.filter)
                .ok_or_else(|| choice(SynthParam::Filter, &self.filter))?,
            cutoff: self.cutoff,
            resonance: self.resonance,
            filter_env: self.filter_env,
            filter_attack: self.filter_attack,
            filter_decay: self.filter_decay,
            filter_sustain: self.filter_sustain,
            filter_release: self.filter_release,
            attack: self.attack,
            decay: self.decay,
            sustain: self.sustain,
            release: self.release,
            lfo_rate: self.lfo_rate,
            lfo_filter: self.lfo_filter,
            vibrato: self.vibrato,
            level: self.level,
        };
        match settings.out_of_range() {
            None => Ok(settings),
            Some(param) => {
                let (low, high) = param.limits();
                Err(format!("{} goes from {low} to {high}", param.name()))
            }
        }
    }
}

/// A sampler: its settings, and what its pads hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SamplerEntry {
    pub rows: u8,
    pub columns: u8,
    /// The MIDI note of pad 1; in melodic mode, the note that plays the
    /// sample as it was recorded.
    pub root: u8,
    pub mode: Mode,
    pub play: Play,
    /// 1 to 16.
    pub voices: u8,
    /// Decibels.
    pub level: f32,
    /// In pads mode, the pads that hold a sample.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pads: Vec<PadEntry>,
    /// In melodic mode, the sample every note plays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample: Option<SampleEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Pads,
    Melodic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Play {
    OneShot,
    Held,
}

/// A pad and the sample it holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PadEntry {
    /// From 1, at the bottom-left, along each row, then up.
    pub pad: u8,
    /// A path inside `samples/`.
    pub file: String,
    /// The first frame it plays, at the file's own sample rate.
    #[serde(default, skip_serializing_if = "is_zero_frame")]
    pub start: u64,
    /// The frame it stops before; without it, the file's end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
}

/// The sample a melodic sampler plays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleEntry {
    pub file: String,
    #[serde(default, skip_serializing_if = "is_zero_frame")]
    pub start: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
}

fn is_zero_frame(frame: &u64) -> bool {
    *frame == 0
}

impl Default for SamplerEntry {
    fn default() -> SamplerEntry {
        SamplerEntry::from(&SamplerState::from(SamplerSettings::default()))
    }
}

impl From<&SamplerState> for SamplerEntry {
    fn from(state: &SamplerState) -> SamplerEntry {
        let settings = state.settings;
        let melodic = settings.mode == SamplerMode::Melodic;
        let mut entry = SamplerEntry {
            rows: settings.rows,
            columns: settings.columns,
            root: settings.root,
            mode: if melodic { Mode::Melodic } else { Mode::Pads },
            play: match settings.play {
                SamplerPlay::OneShot => Play::OneShot,
                SamplerPlay::Held => Play::Held,
            },
            voices: settings.voices,
            level: settings.level,
            pads: Vec::new(),
            sample: None,
        };
        for PadSample { pad, region } in &state.pads {
            let Region { file, start, end } = region.clone();
            if melodic {
                entry.sample = Some(SampleEntry { file, start, end });
            } else {
                entry.pads.push(PadEntry {
                    pad: pad + 1,
                    file,
                    start,
                    end,
                });
            }
        }
        entry
    }
}

impl SamplerEntry {
    /// The sampler it describes, or what is wrong with it.
    pub fn state(&self) -> Result<SamplerState, String> {
        let settings = SamplerSettings {
            rows: self.rows,
            columns: self.columns,
            root: self.root,
            mode: match self.mode {
                Mode::Pads => SamplerMode::Pads,
                Mode::Melodic => SamplerMode::Melodic,
            },
            play: match self.play {
                Play::OneShot => SamplerPlay::OneShot,
                Play::Held => SamplerPlay::Held,
            },
            voices: self.voices,
            level: self.level,
        };
        if let Some(problem) = settings.problem() {
            return Err(problem.into());
        }
        let mut pads = Vec::new();
        match (settings.mode, &self.sample) {
            (SamplerMode::Pads, Some(_)) => {
                return Err("a sampler of pads holds its samples in pads, not sample".into());
            }
            (SamplerMode::Melodic, _) if !self.pads.is_empty() => {
                return Err("a melodic sampler holds one sample, not pads".into());
            }
            (SamplerMode::Melodic, Some(sample)) => pads.push(PadSample {
                pad: 0,
                region: Region {
                    file: sample.file.clone(),
                    start: sample.start,
                    end: sample.end,
                },
            }),
            _ => {}
        }
        for entry in &self.pads {
            pads.push(PadSample {
                pad: entry.pad.checked_sub(1).ok_or("pads count from 1")?,
                region: Region {
                    file: entry.file.clone(),
                    start: entry.start,
                    end: entry.end,
                },
            });
        }
        Ok(SamplerState { settings, pads })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LooperEntry {
    pub tracks: u8,
    pub scenes: u8,
    /// 1 (mono) or 2 (stereo).
    pub channels: u8,
    pub timing: Timing,
    pub seconds: u32,
    pub playing_press: Press,
    /// The clips that hold a recording, whose audio is in `loops/`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<ClipEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Timing {
    Synced,
    Free,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Press {
    Stop,
    Restart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipEntry {
    /// From 1.
    pub scene: u8,
    /// From 1.
    pub track: u8,
    /// For a looper on a clock, the bars it lasts.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bars: u32,
}

fn is_zero(bars: &u32) -> bool {
    *bars == 0
}

/// A connection: `from -> to`, or that with a transform.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ConnectionEntry {
    Plain(String),
    Mapped(MappedEntry),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappedEntry {
    /// `from -> to`.
    pub cable: String,
    /// What the control sends and what the input takes: `0..1:60..180`.
    pub map: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<String>,
}

impl Default for SequencerEntry {
    fn default() -> SequencerEntry {
        SequencerEntry::from(&StepSequencerState::from(StepSequencerSettings::default()))
    }
}

impl Default for LooperEntry {
    fn default() -> LooperEntry {
        LooperEntry::from(&LooperState::from(LooperSettings::default()))
    }
}

impl From<&StepSequencerState> for SequencerEntry {
    fn from(state: &StepSequencerState) -> SequencerEntry {
        let settings = state.settings;
        let empty = state.pattern.iter().all(Option::is_none);
        SequencerEntry {
            steps: settings.steps,
            rows: settings.rows,
            root: settings.root,
            scale: settings.scale.name().into(),
            rate: settings.rate,
            channel: None,
            octave: state.octave,
            pattern: if empty {
                Vec::new()
            } else {
                state
                    .pattern
                    .iter()
                    .map(|step| {
                        step.map(|step| StepEntry {
                            degree: step.degree + 1,
                            velocity: step.velocity,
                        })
                    })
                    .collect()
            },
        }
    }
}

impl From<&LooperState> for LooperEntry {
    fn from(state: &LooperState) -> LooperEntry {
        let settings = state.settings;
        LooperEntry {
            tracks: settings.tracks,
            scenes: settings.scenes,
            channels: settings.channels,
            timing: match settings.timing {
                LoopTiming::Synced => Timing::Synced,
                LoopTiming::Free => Timing::Free,
            },
            seconds: settings.seconds,
            playing_press: match settings.playing_press {
                PlayingPress::Stop => Press::Stop,
                PlayingPress::Restart => Press::Restart,
            },
            clips: state
                .clips
                .iter()
                .map(|clip| ClipEntry {
                    scene: clip.scene + 1,
                    track: clip.track + 1,
                    bars: clip.bars,
                })
                .collect(),
        }
    }
}

impl From<&ModuleState> for ModuleEntry {
    fn from(state: &ModuleState) -> ModuleEntry {
        match state {
            ModuleState::Clock { bpm } => ModuleEntry::Clock(ClockEntry { bpm: *bpm }),
            ModuleState::StepSequencer(state) => ModuleEntry::StepSequencer(state.into()),
            ModuleState::Gain(settings) => ModuleEntry::Gain(GainEntry {
                level_db: settings.level_db,
                muted: settings.muted,
            }),
            ModuleState::Mixer(state) => ModuleEntry::Mixer(state.into()),
            ModuleState::Looper(state) => ModuleEntry::Looper(state.into()),
            ModuleState::Keyboard(settings) => ModuleEntry::Keyboard(KeyboardEntry {
                channel: None,
                root: settings.root,
            }),
            ModuleState::Synth(settings) => ModuleEntry::Synth(settings.into()),
            ModuleState::Sampler(state) => ModuleEntry::Sampler(state.into()),
            ModuleState::Recorder(settings) => ModuleEntry::Recorder(RecorderEntry {
                channels: settings.channels,
                capture: settings.capture,
            }),
            ModuleState::Metronome(settings) => ModuleEntry::Metronome(MetronomeEntry {
                accent: settings.accent,
            }),
        }
    }
}

impl ModuleEntry {
    /// The kind of module it describes, as its `kind` is written.
    pub fn kind(&self) -> &'static str {
        match self {
            ModuleEntry::Clock(_) => "clock",
            ModuleEntry::StepSequencer(_) => "step-sequencer",
            ModuleEntry::Gain(_) => "gain",
            ModuleEntry::Mixer(_) => "mixer",
            ModuleEntry::Looper(_) => "looper",
            ModuleEntry::Keyboard(_) => "keyboard",
            ModuleEntry::Synth(_) => "synth",
            ModuleEntry::Sampler(_) => "sampler",
            ModuleEntry::Recorder(_) => "recorder",
            ModuleEntry::Metronome(_) => "metronome",
        }
    }

    /// The module it describes, or why it describes none.
    pub fn state(&self) -> Result<ModuleState, String> {
        Ok(match self {
            ModuleEntry::Clock(clock) => ModuleState::Clock { bpm: clock.bpm },
            ModuleEntry::StepSequencer(entry) => {
                let scale = Scale::from_name(&entry.scale).ok_or_else(|| {
                    let names: Vec<_> = Scale::ALL.iter().map(|s| s.name()).collect();
                    format!("the scale is one of {}", names.join(", "))
                })?;
                let settings = StepSequencerSettings {
                    steps: entry.steps,
                    rows: entry.rows,
                    root: entry.root,
                    scale,
                    rate: entry.rate,
                };
                let pattern = if entry.pattern.is_empty() {
                    vec![None; usize::from(entry.steps)]
                } else {
                    entry
                        .pattern
                        .iter()
                        .map(|step| {
                            step.map(|step| {
                                Ok(Step {
                                    degree: step
                                        .degree
                                        .checked_sub(1)
                                        .ok_or("scale degrees count from 1")?,
                                    velocity: step.velocity,
                                })
                            })
                            .transpose()
                        })
                        .collect::<Result<_, &str>>()?
                };
                ModuleState::StepSequencer(StepSequencerState {
                    settings,
                    octave: entry.octave,
                    pattern,
                })
            }
            ModuleEntry::Gain(entry) => ModuleState::Gain(GainSettings {
                level_db: entry.level_db,
                muted: entry.muted,
            }),
            ModuleEntry::Mixer(entry) => ModuleState::Mixer(entry.state()?),
            ModuleEntry::Looper(entry) => {
                let settings = LooperSettings {
                    tracks: entry.tracks,
                    scenes: entry.scenes,
                    channels: entry.channels,
                    timing: match entry.timing {
                        Timing::Synced => LoopTiming::Synced,
                        Timing::Free => LoopTiming::Free,
                    },
                    seconds: entry.seconds,
                    playing_press: match entry.playing_press {
                        Press::Stop => PlayingPress::Stop,
                        Press::Restart => PlayingPress::Restart,
                    },
                };
                let clips = entry
                    .clips
                    .iter()
                    .map(|clip| {
                        Ok(RecordedClip {
                            scene: clip.scene.checked_sub(1).ok_or("scenes count from 1")?,
                            track: clip.track.checked_sub(1).ok_or("tracks count from 1")?,
                            bars: clip.bars,
                        })
                    })
                    .collect::<Result<_, &str>>()?;
                ModuleState::Looper(LooperState { settings, clips })
            }
            ModuleEntry::Keyboard(entry) => ModuleState::Keyboard(KeyboardSettings {
                root: Some(entry.root)
                    .filter(|root| *root <= 127)
                    .ok_or("the root is not a MIDI note")?,
            }),
            ModuleEntry::Synth(entry) => ModuleState::Synth(entry.settings()?),
            ModuleEntry::Sampler(entry) => ModuleState::Sampler(entry.state()?),
            ModuleEntry::Recorder(entry) => ModuleState::Recorder(RecorderSettings {
                channels: entry.channels,
                capture: entry.capture,
            }),
            ModuleEntry::Metronome(entry) => ModuleState::Metronome(MetronomeSettings {
                accent: entry.accent,
            }),
        })
    }
}

impl ConnectionEntry {
    fn of(connection: &Connection) -> ConnectionEntry {
        let cable = format!("{} -> {}", connection.from, connection.to);
        match &connection.transform {
            None => ConnectionEntry::Plain(cable),
            Some(transform) => ConnectionEntry::Mapped(MappedEntry {
                cable,
                map: map(transform),
                curve: (transform.curve != Curve::Linear).then(|| transform.curve.name().into()),
            }),
        }
    }

    /// `from -> to`, as the file writes it.
    pub fn cable(&self) -> &str {
        match self {
            ConnectionEntry::Plain(cable) => cable,
            ConnectionEntry::Mapped(entry) => &entry.cable,
        }
    }

    /// The connection it describes in `core`.
    fn connection(&self, core: &Core) -> Result<Connection, String> {
        let (from, to) = split_connection(self.cable())
            .ok_or("a connection is written from -> to, such as seq.notes -> synth.midi")?;
        let mut connection = Connection::new(
            core.point(from).map_err(|e| e.to_string())?,
            core.point(to).map_err(|e| e.to_string())?,
        );
        if let ConnectionEntry::Mapped(entry) = self {
            connection = connection.with(transform(&entry.map, entry.curve.as_deref())?);
        }
        Ok(connection)
    }
}

/// The transform a map and a curve, as a project file or a command write
/// them, describe.
pub fn transform(map: &str, curve: Option<&str>) -> Result<Transform, String> {
    let (from, to) = parse_map(map).ok_or_else(|| {
        format!("{map:?}: a map is the range a control sends and the range the input takes, such as 0..1:60..180")
    })?;
    let curve = match curve {
        None => Curve::Linear,
        Some(name) => Curve::from_name(name)
            .ok_or_else(|| format!("{name:?}: a curve is linear or exponential"))?,
    };
    Ok(Transform { from, to, curve })
}

impl ProjectFile {
    /// What `core` is, as a file.
    pub fn describe(core: &Core, autosave: bool) -> ProjectFile {
        let modules = core
            .modules()
            .filter_map(|id| Some((id.to_string(), ModuleEntry::from(&core.module_state(id)?))))
            .collect();
        ProjectFile {
            version: VERSION,
            autosave,
            modules: Modules(modules),
            connections: core.connections().iter().map(ConnectionEntry::of).collect(),
            layout: Layout::new(),
        }
    }

    pub fn with_layout(self, layout: &Layout) -> ProjectFile {
        ProjectFile {
            layout: layout.clone(),
            ..self
        }
    }

    pub fn to_yaml(&self) -> String {
        // Every value here has a YAML form.
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }

    /// Reads a file, refusing one of a newer version than this Trama.
    pub fn from_yaml(text: &str) -> Result<ProjectFile, String> {
        #[derive(Deserialize)]
        struct Versioned {
            version: Option<u32>,
        }
        let versioned: Versioned =
            serde_yaml_ng::from_str(text).map_err(|error| error.to_string())?;
        match versioned.version {
            None => return Err("it says no version: it starts with `version: 1`".into()),
            Some(version) if version > VERSION => {
                return Err(format!(
                    "it is version {version}, from a newer Trama; this one reads up to version {VERSION}"
                ));
            }
            Some(_) => {}
        }
        serde_yaml_ng::from_str(text).map_err(|error| error.to_string())
    }

    /// Gives each synth of `gear` the channel the keyboards and sequencers
    /// that play it played on, in a project from before a synth kept its
    /// own. Says, in what it returns, where two of them played one synth
    /// on two channels: the synth listens on the first.
    pub fn give_channels_to_synths(&mut self, gear: &mut Gear) -> Vec<String> {
        let mut warnings = Vec::new();
        let mut given: BTreeMap<String, (u8, String)> = BTreeMap::new();
        for (name, entry) in &mut self.modules.0 {
            let channel = match entry {
                ModuleEntry::Keyboard(kb) => kb.channel.take(),
                ModuleEntry::StepSequencer(seq) => seq.channel.take(),
                _ => continue,
            }
            .unwrap_or(Channel::ONE.number());
            if Channel::from_number(channel).is_none() {
                warnings.push(format!(
                    "module {name}: channel {channel} is not a MIDI channel, 1 to 16; it is left out"
                ));
                continue;
            }
            let notes = format!("{name}.notes");
            for entry in &self.connections {
                let Some((from, to)) = split_connection(entry.cable()) else {
                    continue;
                };
                let Some(synth) = to.strip_suffix(".midi") else {
                    continue;
                };
                if from != notes || gear.get(synth).and_then(DeviceEntry::channel).is_none() {
                    continue;
                }
                match given.get(synth) {
                    None => {
                        given.insert(synth.into(), (channel, name.clone()));
                    }
                    Some((first, by)) if *first != channel => warnings.push(format!(
                        "{by} played {synth} on channel {first} and {name} on channel {channel}: \
                         {synth} listens on channel {first}"
                    )),
                    Some(_) => {}
                }
            }
        }
        for (synth, (channel, _)) in given {
            if let Some(DeviceEntry::MidiSynth(entry)) = gear.get(&synth).cloned() {
                if entry.channel == Channel::ONE.number() && channel != entry.channel {
                    let _ = gear.set(
                        &synth,
                        DeviceEntry::MidiSynth(SynthEntry { channel, ..entry }),
                    );
                }
            }
        }
        warnings
    }

    /// The patch it describes, stopped, with the devices of `gear`.
    pub fn build(&self, gear: &Gear) -> Result<Core, String> {
        let mut bpm = DEFAULT_BPM;
        let mut others = Vec::new();
        for (name, entry) in &self.modules.0 {
            let id = ModuleId::new(name).ok_or_else(|| {
                format!(
                    "module {name:?}: a name is 1 to 32 lowercase letters, digits, - and _, \
                     starting with a letter"
                )
            })?;
            match entry {
                ModuleEntry::Clock(clock) if id == MAIN_CLOCK => bpm = clock.bpm,
                _ if id == MAIN_CLOCK => {
                    return Err(format!(
                        "module {MAIN_CLOCK} is the main clock: its kind is clock"
                    ));
                }
                _ => others.push((id, entry)),
            }
        }
        let mut core = Core::new(bpm);
        for (id, entry) in gear.devices() {
            if let Some(kind) = entry.kind() {
                core.add_device(id, kind)
                    .map_err(|error| format!("device {id}: {error}"))?;
            }
        }
        for (id, entry) in others {
            let state = entry
                .state()
                .map_err(|reason| format!("module {id}: {reason}"))?;
            core.restore_module(id, state)
                .map_err(|error| format!("module {id}: {error}"))?;
        }
        for entry in &self.connections {
            let cable = entry.cable();
            let connection = entry
                .connection(&core)
                .map_err(|reason| format!("connection {cable:?}: {reason}"))?;
            core.connect(connection)
                .map_err(|error| format!("connection {cable:?}: {error}"))?;
        }
        Ok(core)
    }
}

impl Serialize for Modules {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, entry) in &self.0 {
            map.serialize_entry(name, entry)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Modules {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Modules, D::Error> {
        struct InOrder;

        impl<'de> Visitor<'de> for InOrder {
            type Value = Modules;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("modules by name")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Modules, A::Error> {
                let mut modules: Vec<(String, ModuleEntry)> = Vec::new();
                while let Some((name, entry)) = map.next_entry::<String, ModuleEntry>()? {
                    if modules.iter().any(|(other, _)| *other == name) {
                        return Err(de::Error::custom(format!("two modules are called {name}")));
                    }
                    modules.push((name, entry));
                }
                Ok(Modules(modules))
            }
        }

        deserializer.deserialize_map(InOrder)
    }
}

#[cfg(test)]
mod tests {
    use trama_core::ModuleSettings;
    use trama_protocol::{Action, Cell, Command};

    use super::*;

    fn module(name: &str) -> ModuleId {
        ModuleId::new(name).unwrap()
    }

    /// A sequencer with a note on, a looper with a loop, a gain and the
    /// connections between them.
    fn core() -> Core {
        let mut core = Core::new(96.0);
        core.add_module(
            module("seq"),
            ModuleSettings::StepSequencer(StepSequencerSettings {
                steps: 4,
                ..StepSequencerSettings::default()
            }),
        )
        .unwrap();
        core.handle_command(Command {
            module: module("seq"),
            input: "grid",
            cell: Some(Cell { row: 2, column: 1 }),
            action: Action::Press { velocity: 0.5 },
        });
        core.restore_module(
            module("loops"),
            ModuleState::Looper(LooperState {
                settings: LooperSettings {
                    tracks: 2,
                    scenes: 2,
                    ..LooperSettings::default()
                },
                clips: vec![RecordedClip {
                    scene: 1,
                    track: 0,
                    bars: 2,
                }],
            }),
        )
        .unwrap();
        core.add_module(
            module("monitor"),
            ModuleSettings::Gain(GainSettings {
                level_db: -6.0,
                muted: true,
            }),
        )
        .unwrap();
        for (from, to) in [
            ("loops.out_1_left", "monitor.in"),
            ("monitor.out", "audio-out.1"),
        ] {
            let connection = Connection::new(core.point(from).unwrap(), core.point(to).unwrap());
            core.connect(connection).unwrap();
        }
        let right = Connection::new(
            core.point("monitor.out").unwrap(),
            core.point("audio-out.2").unwrap(),
        );
        core.connect(right).unwrap();
        core.add_module(
            module("kb"),
            ModuleSettings::Keyboard(KeyboardSettings { root: 36 }),
        )
        .unwrap();
        core.add_module(
            module("lead"),
            ModuleSettings::Synth(SynthSettings {
                voices: 2,
                osc2: Waveform::Triangle,
                filter: FilterMode::Bandpass,
                cutoff: 640.5,
                ..SynthSettings::default()
            }),
        )
        .unwrap();
        core.add_module(
            module("mix"),
            ModuleSettings::Recorder(RecorderSettings {
                channels: 1,
                capture: 60,
            }),
        )
        .unwrap();
        core.add_module(
            module("click"),
            ModuleSettings::Metronome(MetronomeSettings { accent: false }),
        )
        .unwrap();
        for (from, to) in [
            ("clock.clock", "click.clock"),
            ("click.out", "monitor.in"),
            ("kb.notes", "lead.notes"),
            ("lead.out", "monitor.in"),
            ("monitor.out", "mix.in"),
        ] {
            let connection = Connection::new(core.point(from).unwrap(), core.point(to).unwrap());
            core.connect(connection).unwrap();
        }
        core
    }

    #[test]
    fn a_project_reads_back_as_it_was_written() {
        let core = core();
        let file = ProjectFile::describe(&core, false);
        let yaml = file.to_yaml();
        let read = ProjectFile::from_yaml(&yaml).unwrap();
        assert_eq!(read, file);
        let built = read.build(&Gear::default()).unwrap();
        assert_eq!(ProjectFile::describe(&built, false).to_yaml(), yaml);
        assert_eq!(built.state(), core.state());
    }

    #[test]
    fn the_file_counts_from_one() {
        let yaml = ProjectFile::describe(&core(), true).to_yaml();
        for line in [
            "version: 1",
            "autosave: true",
            "  clock:\n    kind: clock\n    bpm: 96.0",
            "kind: step-sequencer",
            "- degree: 3\n      velocity: 64",
            "  kb:\n    kind: keyboard\n    root: 36",
            "  mix:\n    kind: recorder\n    channels: 1\n    capture: 60",
            "  click:\n    kind: metronome\n    accent: false",
            "- clock.clock -> click.clock",
            "- scene: 2\n      track: 1\n      bars: 2",
            "- loops.out_1_left -> monitor.in",
            "- monitor.out -> audio-out.1",
        ] {
            assert!(yaml.contains(line), "{line:?} in:\n{yaml}");
        }
    }

    #[test]
    fn a_short_file_takes_the_defaults() {
        let file = ProjectFile::from_yaml(
            "version: 1\n\
             modules:\n  \
               seq:\n    kind: step-sequencer\n    steps: 16\n  \
               loops:\n    kind: looper\n    timing: free\n\
             connections:\n  \
               - cable: seq.notes -> seq.pitch_bend\n    map: 0..1:60..180\n",
        )
        .unwrap();
        assert!(file.autosave);
        let Some((_, ModuleEntry::StepSequencer(seq))) = file.modules.0.first() else {
            panic!("a sequencer first");
        };
        assert_eq!((seq.steps, seq.rows, seq.channel), (16, 8, None));
        assert!(
            file.build(&Gear::default())
                .err()
                .unwrap()
                .starts_with("connection \"seq.notes -> seq.pitch_bend\": ")
        );
    }

    #[test]
    fn a_midi_controller_s_keys_and_knobs_read_back() {
        let gear = Gear::from_yaml(
            "version: 1\ndevices:\n  keys:\n    kind: midi-controller\n    port: My Keys\n  \
             synth:\n    kind: midi-synth\n    port: My Synth\n",
        )
        .unwrap();
        let yaml = "version: 1\n\
                    autosave: true\n\
                    modules:\n  \
                      clock:\n    kind: clock\n    bpm: 120.0\n  \
                      kb:\n    kind: keyboard\n    root: 48\n\
                    connections:\n\
                    - keys.keys:1 -> kb.keys\n\
                    - keys.knob:1,64 -> kb.sustain\n\
                    - keys.bend:1 -> kb.pitch_bend\n\
                    - kb.notes -> synth.midi\n\
                    - cable: keys.knob:1,74 -> clock.tempo\n  map: 0..1:60..180\n";
        let built = ProjectFile::from_yaml(yaml).unwrap().build(&gear).unwrap();
        assert_eq!(ProjectFile::describe(&built, true).to_yaml(), yaml);
    }

    #[test]
    fn an_old_project_gives_its_modules_channels_to_the_synths_they_play() {
        let mut gear = Gear::from_yaml(
            "version: 1\ndevices:\n  \
               mono:\n    kind: midi-synth\n    port: Mono\n  \
               lead:\n    kind: midi-synth\n    port: Lead\n  \
               drums:\n    kind: midi-synth\n    port: Drums\n",
        )
        .unwrap();
        let mut file = ProjectFile::from_yaml(
            "version: 1\nmodules:\n  \
               kb:\n    kind: keyboard\n    channel: 3\n  \
               seq:\n    kind: step-sequencer\n    channel: 5\n  \
               beat:\n    kind: step-sequencer\n    channel: 1\n\
             connections:\n\
             - kb.notes -> mono.midi\n\
             - seq.notes -> mono.midi\n\
             - seq.notes -> lead.midi\n\
             - beat.notes -> drums.midi\n",
        )
        .unwrap();
        let warnings = file.give_channels_to_synths(&mut gear);
        let channel = |name| {
            gear.get(name)
                .and_then(DeviceEntry::channel)
                .map(Channel::number)
        };
        assert_eq!(channel("mono"), Some(3), "the first to play it");
        assert_eq!(channel("lead"), Some(5));
        assert_eq!(channel("drums"), Some(1));
        assert_eq!(
            warnings,
            ["kb played mono on channel 3 and seq on channel 5: mono listens on channel 3"]
        );
        let again = file.give_channels_to_synths(&mut gear);
        assert!(again.is_empty(), "the channels are given once: {again:?}");
    }

    #[test]
    fn a_module_s_old_channel_is_read_but_never_written() {
        let file = ProjectFile::from_yaml(
            "version: 1\nmodules:\n  kb:\n    kind: keyboard\n    channel: 3\n",
        )
        .unwrap();
        let Some((_, ModuleEntry::Keyboard(kb))) = file.modules.0.first() else {
            panic!("a keyboard");
        };
        assert_eq!(kb.channel, Some(3));
        let built = file.build(&Gear::default()).unwrap();
        let yaml = ProjectFile::describe(&built, true).to_yaml();
        assert!(!yaml.contains("channel"), "{yaml}");
    }

    #[test]
    fn files_that_cannot_be_read_say_why() {
        let newer = ProjectFile::from_yaml("version: 2\n").unwrap_err();
        assert!(newer.contains("newer Trama"), "{newer}");
        assert!(ProjectFile::from_yaml("modules: {}\n").is_err());
        assert!(ProjectFile::from_yaml("version: 1\ncolour: red\n").is_err());
        let twice = ProjectFile::from_yaml(
            "version: 1\nmodules:\n  a:\n    kind: gain\n  a:\n    kind: gain\n",
        );
        assert!(twice.is_err());
        let bad_scale = ProjectFile::from_yaml(
            "version: 1\nmodules:\n  seq:\n    kind: step-sequencer\n    scale: lydian\n",
        )
        .unwrap()
        .build(&Gear::default())
        .err()
        .unwrap();
        assert!(
            bad_scale.starts_with("module seq: the scale is one of"),
            "{bad_scale}"
        );
        let not_main = ProjectFile::from_yaml(
            "version: 1\nmodules:\n  other:\n    kind: clock\n    bpm: 90\n",
        )
        .unwrap()
        .build(&Gear::default())
        .err()
        .unwrap();
        assert!(not_main.contains("one clock"), "{not_main}");
    }

    #[test]
    fn a_mixer_writes_its_channels_and_a_strip_for_each() {
        let yaml = "version: 1\n\
                    autosave: true\n\
                    modules:\n  \
                      clock:\n    kind: clock\n    bpm: 120.0\n  \
                      mix:\n    kind: mixer\n    channels:\n    - mono\n    - stereo\n    \
                      level_db: -3.0\n    muted: false\n    strips:\n    \
                      - level_db: -6.0\n      pan: -50.0\n      muted: true\n    \
                      - level_db: 0.0\n      pan: 0.0\n      muted: false\n\
                    connections:\n\
                    - audio-in.1 -> mix.in_1\n\
                    - mix.out_right -> audio-out.2\n";
        let built = ProjectFile::from_yaml(yaml)
            .unwrap()
            .build(&Gear::default())
            .unwrap();
        assert_eq!(ProjectFile::describe(&built, true).to_yaml(), yaml);
    }

    #[test]
    fn a_mixer_without_strips_starts_at_zero_decibels_centred() {
        let file = ProjectFile::from_yaml(
            "version: 1\nmodules:\n  mix:\n    kind: mixer\n    channels: [stereo, mono]\n    \
             strips:\n    - muted: true\n",
        )
        .unwrap();
        let core = file.build(&Gear::default()).unwrap();
        let Some(ModuleState::Mixer(state)) = core.module_state(module("mix")) else {
            panic!("a mixer");
        };
        assert_eq!(
            state.channels,
            [
                MixerChannel {
                    muted: true,
                    ..MixerChannel::new(true)
                },
                MixerChannel::new(false),
            ]
        );
        assert_eq!((state.level_db, state.muted), (0.0, false));

        let new = ProjectFile::from_yaml("version: 1\nmodules:\n  mix:\n    kind: mixer\n")
            .unwrap()
            .build(&Gear::default())
            .unwrap();
        let Some(ModuleState::Mixer(state)) = new.module_state(module("mix")) else {
            panic!("a mixer");
        };
        assert_eq!(state.channels, [MixerChannel::new(false); 4]);
    }

    #[test]
    fn a_mixer_that_makes_no_sense_says_why() {
        for (body, reason) in [
            (
                "channels: [mono]\n    strips: [{}, {}]",
                "one strip per channel",
            ),
            ("channels: []", "1 to 16 channels"),
            ("channels: [mono]\n    strips: [{pan: 120}]", "-100 to 100"),
        ] {
            let error = ProjectFile::from_yaml(&format!(
                "version: 1\nmodules:\n  mix:\n    kind: mixer\n    {body}\n"
            ))
            .unwrap()
            .build(&Gear::default())
            .err()
            .unwrap();
            assert!(error.contains(reason), "{error}");
        }
        assert!(
            ProjectFile::from_yaml(
                "version: 1\nmodules:\n  mix:\n    kind: mixer\n    channels: [quad]\n"
            )
            .is_err()
        );
    }

    #[test]
    fn transforms_are_saved_with_their_map_and_curve() {
        let mut core = Core::new(120.0);
        core.add_module(
            module("monitor"),
            ModuleSettings::Gain(GainSettings::default()),
        )
        .unwrap();
        let file = ProjectFile {
            connections: vec![ConnectionEntry::Mapped(MappedEntry {
                cable: "monitor.out -> audio-out.1".into(),
                map: "0..1:-60..0".into(),
                curve: Some("exponential".into()),
            })],
            ..ProjectFile::describe(&core, true)
        };
        // A transform only goes on a connection that carries controls.
        assert!(
            file.build(&Gear::default())
                .err()
                .unwrap()
                .contains("transform")
        );
        assert_eq!(
            transform("-1..1:1..-1", None),
            Ok(Transform::linear((-1.0, 1.0), (1.0, -1.0)))
        );
        assert!(transform("0..1:1..2", Some("cubic")).is_err());
    }
}
