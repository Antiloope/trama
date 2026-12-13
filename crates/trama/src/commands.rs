// SPDX-License-Identifier: GPL-3.0-or-later

//! The commands that open, save and build the project, choose its devices,
//! bring in its samples and play its modules' inputs, in the running
//! server. Each is a request
//! of the API; this side reads the command line, makes folders absolute,
//! asks what to do with unsaved changes, and prints the answer.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use clap::{Args, Subcommand, ValueEnum};
use trama::api::{
    Action, AddRequest, Cell, ChannelRequest, ChopRequest, ConfigureRequest, ConnectRequest,
    ControlRequest, DisconnectRequest, ImportRequest, LEARN_TIME, LearnRequest, LoadRequest,
    ProbeRequest, RemoveRequest, RenameRequest, ReplaceRequest, ResampleRequest, SampleRequest,
    SavePresetRequest, SaveRequest, UnloadRequest, UsePresetRequest, UseRequest, describe_devices,
    describe_ports, describe_presets, describe_sample, describe_samples,
};
use trama::client::{Client, Unsaved};
use trama::project::file::{
    ChannelKind, GainEntry, KeyboardEntry, LooperEntry, MetronomeEntry, MixerEntry, Mode,
    ModuleEntry, Play, Press, RecorderEntry, SamplerEntry, SequencerEntry, SynthModuleEntry,
    Timing,
};
use trama::project::gear::{
    AUDIO_IN, AUDIO_OUT, ControllerEntry, DeviceEntry, GridEntry, SynthEntry, SystemDevice,
};
use trama_core::music::parse_note;
use trama_io::midi::synth::PROBE_LENGTH;

/// What to do with unsaved changes when leaving what is open, or opening
/// it again with another sound card.
#[derive(Args, Default)]
pub struct Leaving {
    /// Save them first.
    #[arg(long, conflicts_with = "discard")]
    save: bool,
    /// Lose them.
    #[arg(long)]
    discard: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum OnOff {
    On,
    Off,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum CurveName {
    Linear,
    Exponential,
}

/// A preset to start a module from.
#[derive(Args)]
pub struct FromPreset {
    /// Start from this preset, made for this kind of module: `trama
    /// presets` lists them. The settings given here change it.
    #[arg(long)]
    preset: Option<String>,
}

/// A module to add, with its settings. What is left out takes its default,
/// or the preset's.
#[derive(Subcommand)]
pub enum AddModule {
    /// A step sequencer: a pattern of steps, each a scale degree or a rest.
    StepSequencer {
        name: String,
        #[command(flatten)]
        from: FromPreset,
        /// 1 to 64.
        #[arg(long)]
        steps: Option<u8>,
        /// Scale degrees, one per row of its grid.
        #[arg(long)]
        rows: Option<u8>,
        /// The note of the bottom row: a name such as C2 or F#1, or a MIDI
        /// number.
        #[arg(long, value_parser = parse_root)]
        root: Option<u8>,
        /// major, minor, dorian, phrygian, pentatonic-minor or chromatic.
        #[arg(long)]
        scale: Option<String>,
        /// The length of a step, as a part of a whole note: 16 for
        /// sixteenth notes.
        #[arg(long)]
        rate: Option<u32>,
    },
    /// A gain: audio in, the same audio louder or softer out.
    Gain {
        name: String,
        #[command(flatten)]
        from: FromPreset,
        /// In decibels: 0 leaves the audio as it comes.
        #[arg(long, allow_hyphen_values = true)]
        level: Option<f32>,
        #[arg(long)]
        muted: bool,
    },
    /// A mixer: channels with a level, a pan and a mute each, summed into
    /// a stereo main output with a level and a mute. Move them as inputs:
    /// `trama set <name>.pan_2 -30`, `trama press <name>.mute_1`.
    Mixer {
        name: String,
        #[command(flatten)]
        from: FromPreset,
        /// Each channel, mono or stereo, from the first: `mono,mono,stereo`.
        /// 1 to 16 channels.
        #[arg(long, value_delimiter = ',', value_parser = parse_channel_kind)]
        channels: Option<Vec<ChannelKind>>,
    },
    /// A looper: tracks of clips recorded from audio.
    Looper {
        name: String,
        #[command(flatten)]
        from: FromPreset,
        /// 1 to 16.
        #[arg(long)]
        tracks: Option<u8>,
        /// Clips per track, 1 to 16.
        #[arg(long)]
        scenes: Option<u8>,
        /// Audio channels of each track: 1 or 2.
        #[arg(long)]
        channels: Option<u8>,
        /// Loops that follow no clock and drift apart.
        #[arg(long)]
        free: bool,
        /// The recording time its clips share.
        #[arg(long)]
        seconds: Option<u32>,
        /// A press on the clip a track plays plays it again from its start,
        /// instead of stopping it.
        #[arg(long)]
        restart: bool,
    },
    /// A keyboard: the keys connected to it played as notes, as they are
    /// pressed.
    Keyboard {
        name: String,
        #[command(flatten)]
        from: FromPreset,
        /// The note of the bottom-left pad of a zone connected to its
        /// pads: a name such as C3, or a MIDI number.
        #[arg(long, value_parser = parse_root)]
        root: Option<u8>,
    },
    /// A synth: Trama's own instrument, which plays the notes connected to
    /// its `notes` and sends its sound out of `out`. Its settings are
    /// inputs: `trama set <name>.cutoff 800`.
    Synth {
        name: String,
        #[command(flatten)]
        from: FromPreset,
        /// How many notes it plays at once, 1 to 16.
        #[arg(long)]
        voices: Option<u8>,
    },
    /// A sampler: samples of the project played from its pads and the notes
    /// connected to its `notes`. `trama sample` and `trama chop` put
    /// samples on its pads.
    Sampler {
        name: String,
        #[command(flatten)]
        from: FromPreset,
        /// Rows of pads.
        #[arg(long)]
        rows: Option<u8>,
        /// Columns of pads.
        #[arg(long)]
        columns: Option<u8>,
        /// The note of pad 1, or, with --melodic, the note that plays the
        /// sample as it was recorded: a name such as C2, or a MIDI number.
        #[arg(long, value_parser = parse_root)]
        root: Option<u8>,
        /// Play one sample at the pitch of each note, instead of a sample
        /// per pad.
        #[arg(long)]
        melodic: bool,
        /// Play while the pad or the note is held, instead of the whole
        /// sample.
        #[arg(long)]
        held: bool,
        /// How many samples it plays at once, 1 to 16.
        #[arg(long)]
        voices: Option<u8>,
    },
    /// A recorder: audio in, the same audio out, and takes of it in the
    /// project's recordings/. Press its `record`, `pause` and `keep`:
    /// `trama press <name>.record`.
    Recorder {
        name: String,
        #[command(flatten)]
        from: FromPreset,
        /// Audio channels: 1 or 2.
        #[arg(long)]
        channels: Option<u8>,
        /// How many of the last seconds it heard `keep` keeps; 0 keeps
        /// none.
        #[arg(long)]
        capture: Option<u32>,
    },
    /// A metronome: a click on every beat of the clock connected to its
    /// `clock`, out of `out`, and a light, `beat`, that flashes with it.
    Metronome {
        name: String,
        #[command(flatten)]
        from: FromPreset,
        /// Click and light every beat alike, instead of standing out the
        /// first beat of each bar.
        #[arg(long)]
        no_accent: bool,
    },
}

/// What to do with a preset.
#[derive(Subcommand)]
pub enum PresetAction {
    /// Keep a module's settings, and what was played into it, as a preset
    /// of yours, in place of one of the same name. A looper's recordings
    /// stay in the project.
    Save { module: String, preset: String },
    /// Give a module a preset for its kind while it plays: a synth, a gain
    /// or a keyboard. Other kinds take one when they are added, with
    /// `trama add <kind> <name> --preset <preset>`.
    Use { preset: String, module: String },
}

/// A device to add to the project, with how to recognise it: part of the
/// name the system gives it, as `trama devices` lists it.
#[derive(Subcommand)]
pub enum UseDevice {
    /// A grid controller: pads in rows and columns, with lights.
    Grid {
        name: String,
        /// Its model, which Trama has an adapter for: launchpad-x.
        #[arg(long)]
        model: String,
        /// Part of the name of its MIDI ports. Without it, the name its
        /// model's ports usually have.
        #[arg(long)]
        port: Option<String>,
    },
    /// A MIDI controller of any model: keys, knobs, faders, pedals and a
    /// pitch bend wheel, without lights.
    MidiController {
        name: String,
        /// Part of the name of the MIDI port it sends on.
        #[arg(long)]
        port: String,
    },
    /// A synth with a MIDI input.
    MidiSynth {
        name: String,
        /// Part of the name of its MIDI port.
        #[arg(
            long,
            required_unless_present = "virtual_port",
            conflicts_with = "virtual_port"
        )]
        port: Option<String>,
        /// Create a MIDI port called this, for a program to connect to.
        #[arg(long = "virtual", value_name = "NAME")]
        virtual_port: Option<String>,
        /// The MIDI channel it listens on, 1 to 16: whatever plays it
        /// reaches it there.
        #[arg(long, default_value_t = 1)]
        channel: u8,
    },
    /// A gamepad.
    Gamepad {
        name: String,
        /// Part of the name the system gives it. Without it, any gamepad.
        #[arg(long)]
        device: Option<String>,
    },
    /// The sound card's output, `audio-out`, which is Trama's clock. The
    /// project opens again with it, and the music stops.
    AudioOutput {
        /// Part of its name. Without it, the system's default.
        #[arg(long)]
        device: Option<String>,
        #[command(flatten)]
        leaving: Leaving,
    },
    /// The sound card's input, `audio-in`. The project opens again with
    /// it, and the music stops.
    AudioInput {
        /// Part of its name. Without it, the system's default.
        #[arg(long)]
        device: Option<String>,
        #[command(flatten)]
        leaving: Leaving,
    },
}

pub fn load(client: &Client, folder: &Path, leaving: &Leaving) -> anyhow::Result<()> {
    let folder = absolute(folder)?;
    let opened = leave(client, leaving, |discard| {
        client.load(&LoadRequest {
            folder: folder.display().to_string(),
            discard,
        })
    })?;
    if opened {
        println!("opened {}", folder.display());
    }
    Ok(())
}

pub fn unload(client: &Client, leaving: &Leaving) -> anyhow::Result<()> {
    if leave(client, leaving, |discard| {
        client.unload(&UnloadRequest { discard })
    })? {
        println!("the scratch project is open");
    }
    Ok(())
}

pub fn save(client: &Client, folder: Option<&Path>) -> anyhow::Result<()> {
    let folder = folder.map(absolute).transpose()?;
    client.save(&SaveRequest {
        folder: folder.map(|f| f.display().to_string()),
    })?;
    if let Some(folder) = client.status()?.project.folder {
        println!("saved in {folder}");
    }
    Ok(())
}

pub fn autosave(client: &Client, state: OnOff) -> anyhow::Result<()> {
    let on = matches!(state, OnOff::On);
    client.autosave(on)?;
    println!("autosave {}", if on { "on" } else { "off" });
    Ok(())
}

pub fn add(client: &Client, module: AddModule) -> anyhow::Result<()> {
    let (name, entry) = match module {
        AddModule::StepSequencer {
            name,
            from,
            steps,
            rows,
            root,
            scale,
            rate,
        } => {
            let base = match preset(client, &from, "step-sequencer")? {
                Some(ModuleEntry::StepSequencer(entry)) => entry,
                _ => SequencerEntry::default(),
            };
            let entry = SequencerEntry {
                steps: steps.unwrap_or(base.steps),
                rows: rows.unwrap_or(base.rows),
                root: root.unwrap_or(base.root),
                scale: scale.unwrap_or(base.scale),
                rate: rate.unwrap_or(base.rate),
                ..base
            };
            (name, ModuleEntry::StepSequencer(entry))
        }
        AddModule::Gain {
            name,
            from,
            level,
            muted,
        } => {
            let base = match preset(client, &from, "gain")? {
                Some(ModuleEntry::Gain(entry)) => entry,
                _ => GainEntry::default(),
            };
            let entry = GainEntry {
                level_db: level.unwrap_or(base.level_db),
                muted: muted || base.muted,
            };
            (name, ModuleEntry::Gain(entry))
        }
        AddModule::Mixer {
            name,
            from,
            channels,
        } => {
            let mut entry = match preset(client, &from, "mixer")? {
                Some(ModuleEntry::Mixer(entry)) => entry,
                _ => MixerEntry::default(),
            };
            if let Some(channels) = channels {
                entry.strips.truncate(channels.len());
                entry.channels = channels;
            }
            (name, ModuleEntry::Mixer(entry))
        }
        AddModule::Looper {
            name,
            from,
            tracks,
            scenes,
            channels,
            free,
            seconds,
            restart,
        } => {
            let base = match preset(client, &from, "looper")? {
                Some(ModuleEntry::Looper(entry)) => entry,
                _ => LooperEntry::default(),
            };
            let entry = LooperEntry {
                tracks: tracks.unwrap_or(base.tracks),
                scenes: scenes.unwrap_or(base.scenes),
                channels: channels.unwrap_or(base.channels),
                timing: if free { Timing::Free } else { base.timing },
                seconds: seconds.unwrap_or(base.seconds),
                playing_press: if restart {
                    Press::Restart
                } else {
                    base.playing_press
                },
                clips: Vec::new(),
            };
            (name, ModuleEntry::Looper(entry))
        }
        AddModule::Keyboard { name, from, root } => {
            let base = match preset(client, &from, "keyboard")? {
                Some(ModuleEntry::Keyboard(entry)) => entry,
                _ => KeyboardEntry::default(),
            };
            let entry = KeyboardEntry {
                root: root.unwrap_or(base.root),
                ..base
            };
            (name, ModuleEntry::Keyboard(entry))
        }
        AddModule::Synth { name, from, voices } => {
            let base = match preset(client, &from, "synth")? {
                Some(ModuleEntry::Synth(entry)) => entry,
                _ => SynthModuleEntry::default(),
            };
            let entry = SynthModuleEntry {
                voices: voices.unwrap_or(base.voices),
                ..base
            };
            (name, ModuleEntry::Synth(entry))
        }
        AddModule::Sampler {
            name,
            from,
            rows,
            columns,
            root,
            melodic,
            held,
            voices,
        } => {
            let base = match preset(client, &from, "sampler")? {
                Some(ModuleEntry::Sampler(entry)) => entry,
                _ => SamplerEntry::default(),
            };
            let entry = SamplerEntry {
                rows: rows.unwrap_or(base.rows),
                columns: columns.unwrap_or(base.columns),
                root: root.unwrap_or(base.root),
                mode: if melodic { Mode::Melodic } else { base.mode },
                play: if held { Play::Held } else { base.play },
                voices: voices.unwrap_or(base.voices),
                ..base
            };
            (name, ModuleEntry::Sampler(entry))
        }
        AddModule::Recorder {
            name,
            from,
            channels,
            capture,
        } => {
            let base = match preset(client, &from, "recorder")? {
                Some(ModuleEntry::Recorder(entry)) => entry,
                _ => RecorderEntry::default(),
            };
            let entry = RecorderEntry {
                channels: channels.unwrap_or(base.channels),
                capture: capture.unwrap_or(base.capture),
            };
            (name, ModuleEntry::Recorder(entry))
        }
        AddModule::Metronome {
            name,
            from,
            no_accent,
        } => {
            let base = match preset(client, &from, "metronome")? {
                Some(ModuleEntry::Metronome(entry)) => entry,
                _ => MetronomeEntry::default(),
            };
            let entry = MetronomeEntry {
                accent: base.accent && !no_accent,
            };
            (name, ModuleEntry::Metronome(entry))
        }
    };
    client.add(&AddRequest {
        name: name.clone(),
        module: entry,
    })?;
    println!("added {name}; `trama ports {name}` lists its inputs and outputs");
    Ok(())
}

/// The module the preset `from` names, which must be of `kind`.
fn preset(client: &Client, from: &FromPreset, kind: &str) -> anyhow::Result<Option<ModuleEntry>> {
    let Some(name) = &from.preset else {
        return Ok(None);
    };
    let module = client.preset(name)?.module;
    if module.kind() != kind {
        bail!("{name} is a preset for a {}, not a {kind}", module.kind());
    }
    Ok(Some(module))
}

pub fn presets(client: &Client) -> anyhow::Result<()> {
    print!("{}", describe_presets(&client.presets()?));
    Ok(())
}

pub fn preset_action(client: &Client, action: PresetAction) -> anyhow::Result<()> {
    match action {
        PresetAction::Save { module, preset } => {
            client.save_preset(&SavePresetRequest {
                module: module.clone(),
                preset: preset.clone(),
            })?;
            println!("saved {module} as preset {preset}");
        }
        PresetAction::Use { preset, module } => {
            client.use_preset(&UsePresetRequest {
                preset: preset.clone(),
                module: module.clone(),
            })?;
            println!("{module} plays preset {preset}");
        }
    }
    Ok(())
}

pub fn remove(client: &Client, name: &str, leaving: &Leaving) -> anyhow::Result<()> {
    let mut gone = None;
    let removed = leave(client, leaving, |discard| {
        gone = Some(client.remove(&RemoveRequest {
            name: name.into(),
            discard,
        })?);
        Ok(())
    })?;
    if removed {
        println!("removed {name}");
    }
    for connection in gone.map(|gone| gone.connections).unwrap_or_default() {
        println!("disconnected {connection}");
    }
    Ok(())
}

pub fn devices(client: &Client) -> anyhow::Result<()> {
    print!("{}", describe_devices(&client.devices()?));
    Ok(())
}

pub fn use_device(client: &Client, device: UseDevice) -> anyhow::Result<()> {
    let none = Leaving::default();
    let (name, entry, leaving) = match device {
        UseDevice::Grid { name, model, port } => {
            (name, DeviceEntry::Grid(GridEntry { model, port }), &none)
        }
        UseDevice::MidiSynth {
            name,
            port,
            virtual_port,
            channel,
        } => (
            name,
            DeviceEntry::MidiSynth(SynthEntry {
                port,
                virtual_port,
                channel,
            }),
            &none,
        ),
        UseDevice::MidiController { name, port } => (
            name,
            DeviceEntry::MidiController(ControllerEntry { port }),
            &none,
        ),
        UseDevice::Gamepad { name, device } => {
            (name, DeviceEntry::Gamepad(SystemDevice { device }), &none)
        }
        UseDevice::AudioOutput {
            device,
            ref leaving,
        } => (
            AUDIO_OUT.into(),
            DeviceEntry::AudioOutput(SystemDevice { device }),
            leaving,
        ),
        UseDevice::AudioInput {
            device,
            ref leaving,
        } => (
            AUDIO_IN.into(),
            DeviceEntry::AudioInput(SystemDevice { device }),
            leaving,
        ),
    };
    let added = leave(client, leaving, |discard| {
        client.use_device(&UseRequest {
            name: name.clone(),
            device: entry.clone(),
            discard,
        })
    })?;
    if added {
        print_device(client, &name)?;
    }
    Ok(())
}

pub fn rename(client: &Client, name: &str, to: &str) -> anyhow::Result<()> {
    client.rename(&RenameRequest {
        name: name.into(),
        to: to.into(),
    })?;
    println!("{name} is {to} now");
    Ok(())
}

/// Each of `settings` is `name=value`; a value that reads as JSON (a
/// number, `true`, a list) is that, and any other is text.
pub fn configure(client: &Client, module: &str, settings: &[String]) -> anyhow::Result<()> {
    let mut fields = serde_json::Map::new();
    for setting in settings {
        let (name, value) = setting
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!("\"{setting}\": a setting is name=value"))?;
        let value =
            serde_json::from_str(value).unwrap_or_else(|_| serde_json::Value::String(value.into()));
        fields.insert(name.trim().into(), value);
    }
    client.configure(&ConfigureRequest {
        module: module.into(),
        settings: fields,
    })?;
    println!("{module} has its new settings");
    Ok(())
}

pub fn replace(client: &Client, name: &str, with: &str, leaving: &Leaving) -> anyhow::Result<()> {
    let replaced = leave(client, leaving, |discard| {
        client.replace(&ReplaceRequest {
            name: name.into(),
            with: with.into(),
            discard,
        })
    })?;
    if replaced {
        print_device(client, name)?;
    }
    Ok(())
}

/// From one probe to the next: its note, then a moment of quiet.
const PROBE_GAP: Duration = PROBE_LENGTH.saturating_add(Duration::from_millis(500));

pub fn channel(client: &Client, device: &str, channel: u8) -> anyhow::Result<()> {
    client.channel(&ChannelRequest {
        device: device.into(),
        channel,
    })?;
    println!("{device} listens on channel {channel}");
    Ok(())
}

/// Plays a note on `device` on each of `channels` in turn, a second each,
/// saying which.
pub fn probe(client: &Client, device: &str, channels: &[u8]) -> anyhow::Result<()> {
    let channels = if channels.is_empty() {
        (1..=16).collect()
    } else {
        channels.to_vec()
    };
    for channel in channels {
        println!("channel {channel}");
        client.probe(&ProbeRequest {
            device: device.into(),
            channel,
        })?;
        std::thread::sleep(PROBE_GAP);
    }
    Ok(())
}

/// Says whether device `name` is connected.
fn print_device(client: &Client, name: &str) -> anyhow::Result<()> {
    let devices = client.devices()?.devices;
    match devices.iter().find(|d| d.name == name) {
        Some(device) => {
            let then = match name {
                AUDIO_OUT => "so Trama plays through the system's default",
                AUDIO_IN => "so nothing comes in",
                _ => "it connects when it is there",
            };
            match &device.connected {
                Some(found) => println!("{name} ({}) is connected: {found}", device.kind),
                None => println!(
                    "{name} ({}) is missing: nothing here is {}; {then}",
                    device.kind, device.looks_for
                ),
            }
        }
        None => println!("{name} is in the project"),
    }
    Ok(())
}

pub fn ports(client: &Client, module: &str) -> anyhow::Result<()> {
    print!("{}", describe_ports(&client.ports(module)?));
    Ok(())
}

pub fn connect(
    client: &Client,
    from: &str,
    to: &str,
    map: Option<String>,
    curve: Option<CurveName>,
    no_lights: bool,
) -> anyhow::Result<()> {
    let made = client.connect(&ConnectRequest {
        from: from.into(),
        to: to.into(),
        map,
        curve: curve.map(curve_name),
        lights: !no_lights,
    })?;
    for connection in made.connections {
        println!("connected {connection}");
    }
    Ok(())
}

/// Waits for a control to move and connects it to `to`.
pub fn learn(
    client: &Client,
    to: &str,
    map: Option<String>,
    curve: Option<CurveName>,
    no_lights: bool,
) -> anyhow::Result<()> {
    let input = to.split_once('.').and_then(|(module, input)| {
        let ports = client.ports(module).ok()?;
        ports.inputs.into_iter().find(|p| p.name == input)
    });
    // Without such an input, the server says what is wrong.
    let seconds = LEARN_TIME.as_secs();
    match input {
        Some(input) if input.keyboard => println!(
            "Press a key to connect every key of its channel to {to} within {seconds} seconds..."
        ),
        Some(input) if input.grid.is_some() => println!(
            "Press two pads at opposite corners of the zone, two buttons beside rows, or the \
             first and last of a range of keys, within {seconds} seconds..."
        ),
        Some(_) => println!("Move the control to connect to {to} within {seconds} seconds..."),
        None => {}
    }
    let made = client.learn(&LearnRequest {
        to: to.into(),
        map,
        curve: curve.map(curve_name),
        lights: !no_lights,
    })?;
    for connection in made.connections {
        println!("connected {connection}");
    }
    Ok(())
}

pub fn disconnect(client: &Client, from: &str, to: &str, no_lights: bool) -> anyhow::Result<()> {
    let gone = client.disconnect(&DisconnectRequest {
        from: from.into(),
        to: to.into(),
        lights: !no_lights,
    })?;
    for connection in gone.connections {
        println!("disconnected {connection}");
    }
    Ok(())
}

pub fn connections(client: &Client) -> anyhow::Result<()> {
    let connections = client.connections()?.connections;
    if connections.is_empty() {
        println!("nothing is connected");
    }
    for connection in connections {
        println!("{connection}");
    }
    Ok(())
}

/// Presses and releases `target`, as a button would.
pub fn press(client: &Client, target: &str) -> anyhow::Result<()> {
    let named = control_target(target)?;
    for action in [Action::Press { velocity: 1.0 }, Action::Release] {
        client.control(&named.request(action))?;
    }
    println!("pressed {target}");
    Ok(())
}

/// Gives `target` a value in its own range, as a knob would.
pub fn set(client: &Client, target: &str, value: f32) -> anyhow::Result<()> {
    if !value.is_finite() {
        bail!("{value} is not a value an input takes");
    }
    client.control(&control_target(target)?.request(Action::Move { value }))?;
    println!("set {target} to {value}");
    Ok(())
}

/// A module's input, and the cell or note of it a command presses or sets.
#[derive(Debug, PartialEq)]
struct Target {
    module: String,
    input: String,
    cell: Option<Cell>,
    note: Option<u8>,
}

impl Target {
    fn request(&self, action: Action) -> ControlRequest {
        ControlRequest {
            module: self.module.clone(),
            input: self.input.clone(),
            cell: self.cell,
            note: self.note,
            action,
        }
    }
}

/// What `target` names: `module.input`, `module.input:row,column` for a
/// cell of an input shaped like a grid, or `module.input:note` for a key
/// of one shaped like a keyboard. The server says whether the module has
/// that input and the cell or note fits.
fn control_target(target: &str) -> anyhow::Result<Target> {
    let written = || {
        anyhow!(
            "{target:?}: a module's input is written module.input, such as clock.play, a cell \
             of a grid module.input:row,column, such as sequencer.grid:3,1, and a key of a \
             keyboard module.input:note, such as kb.keys:60"
        )
    };
    let (module, rest) = target.split_once('.').ok_or_else(written)?;
    let (input, cell, note) = match rest.split_once(':') {
        None => (rest, None, None),
        Some((input, place)) => match place.split_once(',') {
            Some((row, column)) => {
                let number = |n: &str| n.trim().parse::<u8>().ok().filter(|n| *n >= 1);
                let cell = Cell {
                    row: number(row).ok_or_else(written)?,
                    column: number(column).ok_or_else(written)?,
                };
                (input, Some(cell), None)
            }
            None => {
                let note = place.trim().parse::<u8>().map_err(|_| written())?;
                (input, None, Some(note))
            }
        },
    };
    if module.is_empty() || input.is_empty() {
        return Err(written());
    }
    Ok(Target {
        module: module.into(),
        input: input.into(),
        cell,
        note,
    })
}

pub fn import(client: &Client, paths: &[PathBuf]) -> anyhow::Result<()> {
    let paths = paths
        .iter()
        .map(|path| absolute(path).map(|path| path.display().to_string()))
        .collect::<anyhow::Result<_>>()?;
    let reply = client.import(&ImportRequest { paths })?;
    let width = reply
        .samples
        .iter()
        .map(|s| s.file.len())
        .max()
        .unwrap_or(0);
    for sample in &reply.samples {
        println!("{:<width$}  {}", sample.file, describe_sample(sample));
    }
    for skipped in &reply.skipped {
        println!("skipped {}: {}", skipped.path, skipped.reason);
    }
    match reply.samples.len() {
        0 => println!("nothing imported"),
        1 => println!("1 sample in the project's samples"),
        n => println!("{n} samples in the project's samples"),
    }
    Ok(())
}

pub fn samples(client: &Client) -> anyhow::Result<()> {
    print!("{}", describe_samples(&client.samples()?));
    Ok(())
}

/// Puts `file`, or the part of it between `seconds`, on a pad, or empties
/// the pad without a `file`.
pub fn sample(
    client: &Client,
    module: &str,
    file: Option<&str>,
    pad: Option<u8>,
    seconds: (Option<f64>, Option<f64>),
) -> anyhow::Result<()> {
    let (start, end) = match (file, seconds) {
        (Some(file), (start, end)) if start.is_some() || end.is_some() => {
            let rate = client
                .samples()?
                .samples
                .into_iter()
                .find(|s| s.file == file)
                .map(|s| s.sample_rate)
                .ok_or_else(|| {
                    anyhow!("the project has no sample {file}: trama samples lists them")
                })?;
            let frame = |seconds: Option<f64>| -> anyhow::Result<Option<u64>> {
                seconds
                    .map(|seconds| {
                        if seconds.is_finite() && seconds >= 0.0 {
                            Ok((seconds * f64::from(rate)).round() as u64)
                        } else {
                            Err(anyhow!("{seconds} is no time in a sample"))
                        }
                    })
                    .transpose()
            };
            (frame(start)?, frame(end)?)
        }
        _ => (None, None),
    };
    client.sample(&SampleRequest {
        module: module.into(),
        pad,
        file: file.map(Into::into),
        start,
        end,
    })?;
    let place = pad.map_or_else(|| module.to_string(), |pad| format!("{module} pad {pad}"));
    match file {
        Some(file) => println!("{place} plays {file}"),
        None => println!("{place} is empty"),
    }
    Ok(())
}

pub fn chop(
    client: &Client,
    module: &str,
    file: &str,
    slices: Option<u8>,
    first: Option<u8>,
) -> anyhow::Result<()> {
    client.chop(&ChopRequest {
        module: module.into(),
        file: file.into(),
        slices,
        first,
    })?;
    println!("{file} is spread over the pads of {module}");
    Ok(())
}

/// Makes the clip `clip`, written `looper.clips:scene,track`, a sample on
/// a pad of `sampler`.
pub fn resample(client: &Client, clip: &str, sampler: &str, pad: Option<u8>) -> anyhow::Result<()> {
    let written =
        || anyhow!("{clip:?}: a clip is written looper.clips:scene,track, such as loops.clips:1,2");
    let target = control_target(clip).map_err(|_| written())?;
    let Some(cell) = target.cell.filter(|_| target.input == "clips") else {
        return Err(written());
    };
    let made = client.resample(&ResampleRequest {
        looper: target.module.clone(),
        scene: cell.row,
        track: cell.column,
        sampler: sampler.into(),
        pad,
    })?;
    let place = pad.map_or_else(|| sampler.to_string(), |pad| format!("{sampler} pad {pad}"));
    println!("{} made from {clip}; {place} plays it", made.file);
    Ok(())
}

/// Runs `request`, which leaves what is open, discarding its changes if it
/// is told to. When the server refuses because of unsaved changes, asks
/// what to do with them. Returns whether it left.
fn leave(
    client: &Client,
    leaving: &Leaving,
    mut request: impl FnMut(bool) -> anyhow::Result<()>,
) -> anyhow::Result<bool> {
    if leaving.save {
        client
            .save(&SaveRequest::default())
            .context("saving first")?;
    }
    let error = match request(leaving.discard) {
        Ok(()) => return Ok(true),
        Err(error) => error,
    };
    let Some(Unsaved(reason)) = error.downcast_ref::<Unsaved>() else {
        return Err(error);
    };
    if !io::stdin().is_terminal() {
        bail!("{reason}: say --save or --discard");
    }
    let scratch = client.status()?.project.folder.is_none();
    let answer = if scratch {
        prompt(&format!(
            "{reason}. Type a folder to save it in as a project, d to discard them, \
             or nothing to cancel: "
        ))?
    } else {
        prompt(&format!(
            "{reason}. Save them (s), discard them (d), or cancel (Enter)? "
        ))?
    };
    match answer.as_str() {
        "" => {
            println!("nothing changed");
            Ok(false)
        }
        "d" => request(true).map(|()| true),
        "s" if !scratch => {
            client.save(&SaveRequest::default())?;
            request(false).map(|()| true)
        }
        folder if scratch => {
            let folder = absolute(Path::new(folder))?;
            client.save(&SaveRequest {
                folder: Some(folder.display().to_string()),
            })?;
            println!("saved in {}", folder.display());
            request(false).map(|()| true)
        }
        _ => bail!("{answer:?} is none of the answers; nothing changed"),
    }
}

fn parse_channel_kind(text: &str) -> Result<ChannelKind, String> {
    match text {
        "mono" => Ok(ChannelKind::Mono),
        "stereo" => Ok(ChannelKind::Stereo),
        _ => Err(format!("\"{text}\": a channel is mono or stereo")),
    }
}

fn parse_root(text: &str) -> Result<u8, String> {
    parse_note(text).ok_or_else(|| format!("\"{text}\" is not a note such as C2, F#1 or 36"))
}

fn curve_name(curve: CurveName) -> String {
    match curve {
        CurveName::Linear => "linear",
        CurveName::Exponential => "exponential",
    }
    .into()
}

fn prompt(question: &str) -> anyhow::Result<String> {
    print!("{question}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

/// `folder` from where this command runs: the server runs elsewhere.
fn absolute(folder: &Path) -> anyhow::Result<PathBuf> {
    std::path::absolute(folder).with_context(|| format!("finding {}", folder.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_are_written_module_dot_input_with_a_cell_from_one_or_a_note() {
        let target = |module: &str, input: &str, cell, note| Target {
            module: module.into(),
            input: input.into(),
            cell,
            note,
        };
        assert_eq!(
            control_target("clock.play").unwrap(),
            target("clock", "play", None, None)
        );
        assert_eq!(
            control_target("sequencer.grid:3,1").unwrap(),
            target("sequencer", "grid", Some(Cell { row: 3, column: 1 }), None)
        );
        assert_eq!(
            control_target("kb.keys:0").unwrap(),
            target("kb", "keys", None, Some(0))
        );
        for bad in [
            "clock",
            ".play",
            "clock.",
            "seq.grid:0,1",
            "seq.grid:a,b",
            "kb.keys:C4",
            "kb.keys:-1",
        ] {
            assert!(control_target(bad).is_err(), "{bad}");
        }
    }
}
