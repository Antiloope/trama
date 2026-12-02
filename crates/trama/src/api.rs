// SPDX-License-Identifier: GPL-3.0-or-later

//! What the server and its clients say to each other, as JSON.
//!
//! - `GET /api/status` answers a [`Status`].
//! - `POST /api/control` takes a [`ControlRequest`]: a press, release or
//!   value for a control input of a module, as a connected button would
//!   send it.
//! - The project: `POST /api/load` ([`LoadRequest`]), `/api/unload`
//!   ([`UnloadRequest`]), `/api/save` ([`SaveRequest`]) and
//!   `/api/autosave` ([`AutosaveRequest`]). Leaving a project with unsaved
//!   changes is refused with 409 until the request says to discard them.
//! - The patch: `POST /api/add` ([`AddRequest`]), `/api/remove`
//!   ([`RemoveRequest`]), `/api/connect` ([`ConnectRequest`]) and
//!   `/api/disconnect` ([`DisconnectRequest`]), which answer the
//!   [`Connections`] they made or removed; `GET /api/connections` answers
//!   every connection, and `GET /api/ports/<module>` a module's [`Ports`].
//!   `POST /api/learn` ([`LearnRequest`]) waits for a control to move and
//!   connects it.
//! - Presets: `GET /api/presets` answers [`PresetList`], and
//!   `GET /api/presets/<name>` a [`PresetReply`], whose module `POST
//!   /api/add` takes; `POST /api/save-preset` ([`SavePresetRequest`])
//!   keeps a module's settings as one of the user's, and
//!   `/api/use-preset` ([`UsePresetRequest`]) gives a preset to a module
//!   that plays.
//! - Samples: `POST /api/import` ([`ImportRequest`]) copies files and
//!   folders into the samples of what is open, and answers an
//!   [`ImportReply`]; `GET /api/samples` answers a [`SampleList`]. `POST
//!   /api/sample` ([`SampleRequest`]) puts a sample, or any part of one, on
//!   a pad of a sampler; `/api/chop` ([`ChopRequest`]) spreads one over its
//!   pads; `/api/resample` ([`ResampleRequest`]) makes a looper's clip a
//!   sample on a pad, and answers a [`ResampleReply`].
//! - The devices: `GET /api/devices` answers [`Devices`], those of the
//!   project and the others there are; `POST /api/use` ([`UseRequest`])
//!   adds one to the project and `/api/replace` ([`ReplaceRequest`]) uses
//!   another in its place. `/api/remove` takes one out.
//! - `GET /api/changes` is a WebSocket. Each message is an [`Event`]: a
//!   snapshot first, then every change, with none lost between them. Every
//!   client gets a new snapshot when another project opens.
//! - `GET /` answers what `trama status` prints, as plain text.
//!
//! Requests answer 204 when they have nothing to say, and 400 with an
//! [`ErrorReply`] when they are refused. Everything counts from 1, as
//! people do: cells, steps, channels; MIDI notes are MIDI's own, 0 to 127.
//! Points are written as [`trama_core::text`] says.
//!
//! The server listens on localhost only, and refuses requests that a web
//! page of another origin sends.

use std::fmt::Write;

use serde::{Deserialize, Serialize};
use trama_protocol::{Notification, TakeState};

use crate::project::file::ModuleEntry;
use crate::project::gear::DeviceEntry;

/// The port the server listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 8726;

/// How long the server waits for a control to move when it learns a
/// connection.
pub const LEARN_TIME: std::time::Duration = std::time::Duration::from_secs(30);

pub const STATUS_PATH: &str = "/api/status";
pub const CONTROL_PATH: &str = "/api/control";
pub const CHANGES_PATH: &str = "/api/changes";
pub const LOAD_PATH: &str = "/api/load";
pub const UNLOAD_PATH: &str = "/api/unload";
pub const SAVE_PATH: &str = "/api/save";
pub const AUTOSAVE_PATH: &str = "/api/autosave";
pub const ADD_PATH: &str = "/api/add";
pub const REMOVE_PATH: &str = "/api/remove";
pub const CONNECT_PATH: &str = "/api/connect";
pub const DISCONNECT_PATH: &str = "/api/disconnect";
pub const CONNECTIONS_PATH: &str = "/api/connections";
pub const LEARN_PATH: &str = "/api/learn";
pub const DEVICES_PATH: &str = "/api/devices";
pub const USE_PATH: &str = "/api/use";
pub const REPLACE_PATH: &str = "/api/replace";
/// Followed by `/` and a module's name.
pub const PORTS_PATH: &str = "/api/ports";
/// Alone, or followed by `/` and a preset's name.
pub const PRESETS_PATH: &str = "/api/presets";
pub const SAVE_PRESET_PATH: &str = "/api/save-preset";
pub const USE_PRESET_PATH: &str = "/api/use-preset";
pub const IMPORT_PATH: &str = "/api/import";
pub const SAMPLES_PATH: &str = "/api/samples";
pub const SAMPLE_PATH: &str = "/api/sample";
pub const CHOP_PATH: &str = "/api/chop";
pub const RESAMPLE_PATH: &str = "/api/resample";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The version of the server.
    pub version: String,
    pub project: Project,
    /// `None` without a sound card, when nothing plays.
    pub sound_card: Option<SoundCard>,
    pub modules: Vec<ModuleInfo>,
    /// The project's devices, the sound card's included.
    pub devices: Vec<DeviceInfo>,
    /// Every connection, as it is typed.
    pub connections: Vec<String>,
    /// What the modules show, as the changes that would bring a client
    /// that has seen none up to date.
    pub state: Vec<Change>,
    pub warnings: Vec<String>,
}

/// What is open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// The project's folder, or `None` for the scratch project.
    pub folder: Option<String>,
    /// Whether what is open differs from what is saved. The scratch
    /// project has changes when it is not empty.
    pub unsaved: bool,
    /// The scratch project always saves itself.
    pub autosave: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleInfo {
    pub name: String,
    /// `clock`, `step-sequencer`, `gain`, `looper`, `keyboard`, `synth`,
    /// `sampler` or `recorder`.
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundCard {
    /// The output, Trama's clock.
    pub name: String,
    pub sample_rate: u32,
    pub channels: u16,
    /// Frames per block, when the server asks for a size instead of the
    /// system's choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_size: Option<u32>,
    /// The input, when the project uses one and it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<SoundInput>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundInput {
    pub name: String,
    pub channels: u16,
    /// On a clock of its own, so resampled to the output's.
    pub resampled: bool,
}

/// A device of the project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub name: String,
    /// `grid`, `midi-synth`, `midi-controller`, `gamepad`, `audio-output`
    /// or `audio-input`.
    pub kind: String,
    /// What `gear.yaml` recognises it by, for people to read.
    pub looks_for: String,
    /// What the system calls the device connected as this one, or `None`
    /// while it is missing.
    pub connected: Option<String>,
}

/// A device that is there and that the project does not use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtherDevice {
    /// What it can be in a project, as [`DeviceInfo::kind`] says.
    pub kind: String,
    /// A grid's model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// What the system calls it: its MIDI port, or its own name.
    pub name: String,
}

/// The project's devices and the others there are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Devices {
    pub devices: Vec<DeviceInfo>,
    pub others: Vec<OtherDevice>,
}

/// Something that changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Transport {
        clock: String,
        playing: bool,
        bpm: f64,
    },
    /// Step `step` of sequencer `module`, from 1, now holds `note`, or a
    /// rest.
    Step {
        module: String,
        step: u8,
        note: Option<Note>,
    },
    /// Sequencer `module` is on step `step`, from 1, or stopped.
    Playhead {
        module: String,
        step: Option<u8>,
    },
    /// What the take of recorder `module` does now.
    Take {
        module: String,
        state: Take,
    },
    /// A recorder's take, or what it kept, is on disk, in `folder`.
    Recorded {
        module: String,
        /// Inside the project's `recordings/`.
        folder: String,
    },
    /// What is open, whether it has unsaved changes, or its autosave.
    Project(Project),
    ModuleAdded(ModuleInfo),
    ModuleRemoved {
        name: String,
    },
    Connected {
        connection: String,
    },
    Disconnected {
        connection: String,
    },
    /// A device joined the project, was connected, went missing or was
    /// replaced.
    Device(DeviceInfo),
    DeviceRemoved {
        name: String,
    },
    /// Pad `pad` of sampler `module`, from 1, now holds `sample`, or is
    /// empty. In melodic mode, pad 1 holds the sample every note plays.
    Pad {
        module: String,
        pad: u8,
        sample: Option<PadSample>,
    },
    /// A sample joined the project's samples.
    SampleAdded(SampleFile),
}

/// What a pad of a sampler plays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadSample {
    /// A sample of the project, by its path inside `samples/`.
    pub file: String,
    /// The first frame it plays, at the file's own sample rate.
    pub start: u64,
    /// The frame it stops before, or `None` for the file's end.
    pub end: Option<u64>,
}

/// What a recorder's take does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Take {
    Stopped,
    Recording,
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// MIDI note number.
    pub pitch: u8,
    /// MIDI velocity, 1 to 127.
    pub velocity: u8,
}

impl Change {
    /// The change a notification shows clients, if it shows them one.
    /// Lights and MIDI are for devices.
    pub fn from_notification(notification: Notification) -> Option<Change> {
        Some(match notification {
            Notification::Transport {
                clock,
                playing,
                bpm,
            } => Change::Transport {
                clock: clock.to_string(),
                playing,
                bpm,
            },
            Notification::Step { module, step, note } => Change::Step {
                module: module.to_string(),
                step: step.saturating_add(1),
                note: note.map(|note| Note {
                    pitch: note.pitch,
                    velocity: note.velocity,
                }),
            },
            Notification::Playhead { module, step } => Change::Playhead {
                module: module.to_string(),
                step: step.map(|step| step.saturating_add(1)),
            },
            Notification::Take { module, state } => Change::Take {
                module: module.to_string(),
                state: match state {
                    TakeState::Stopped => Take::Stopped,
                    TakeState::Recording => Take::Recording,
                    TakeState::Paused => Take::Paused,
                },
            },
            Notification::Light { .. } | Notification::Midi { .. } => return None,
        })
    }
}

/// One message of the changes WebSocket.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// Everything, when the client connects and when another project
    /// opens.
    Snapshot(Status),
    Change(Change),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlRequest {
    pub module: String,
    pub input: String,
    /// The cell, for an input shaped like a grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<Cell>,
    /// The MIDI note, 0 to 127, for an input shaped like a keyboard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<u8>,
    pub action: Action,
}

/// A cell of a grid, counted from 1 from the bottom-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub row: u8,
    pub column: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// `velocity` from 0.0 to 1.0.
    Press {
        velocity: f32,
    },
    Release,
    /// A value in the input's own range, such as BPM for a clock's `tempo`.
    Move {
        value: f32,
    },
}

/// Open the project in `folder`, an absolute path. The music stops.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadRequest {
    pub folder: String,
    /// Leave what is open even if it has unsaved changes, which are lost.
    #[serde(default)]
    pub discard: bool,
}

/// Close the project and go back to an empty scratch project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnloadRequest {
    #[serde(default)]
    pub discard: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveRequest {
    /// Save in this folder, an absolute path, which becomes the open
    /// project. Without one, the open project is saved where it is; the
    /// scratch project needs one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutosaveRequest {
    pub on: bool,
}

/// Add module `name`, as a project file describes one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddRequest {
    pub name: String,
    pub module: ModuleEntry,
}

/// Remove a module, or a device of the project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveRequest {
    pub name: String,
    /// For the sound card, which opens the project again: lose its
    /// unsaved changes.
    #[serde(default)]
    pub discard: bool,
}

/// Add device `name` to the project, as `gear.yaml` describes one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UseRequest {
    pub name: String,
    pub device: DeviceEntry,
    /// For the sound card, which opens the project again: lose its
    /// unsaved changes.
    #[serde(default)]
    pub discard: bool,
}

/// Use, as device `name`, the one the system calls `with` (or part of it),
/// of the same kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplaceRequest {
    pub name: String,
    pub with: String,
    #[serde(default)]
    pub discard: bool,
}

/// Wait for a control of a device of the project to move, and connect it
/// to input `to`. For an input shaped like a grid, wait for two pads, or
/// two buttons beside rows, at opposite corners, or the first and last of
/// a range of keys; for one shaped like a keyboard, a key, to connect
/// every key of its channel. Answers the connections made, or 400 when
/// nothing moved in time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearnRequest {
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<String>,
    #[serde(default = "yes")]
    pub lights: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectRequest {
    pub from: String,
    pub to: String,
    /// A transform: the range the control sends and the range the input
    /// takes, `0..1:60..180`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
    /// `linear` (the default) or `exponential`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<String>,
    /// From controls to a control input, also connect the module's light of
    /// the same name back to them.
    #[serde(default = "yes")]
    pub lights: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisconnectRequest {
    pub from: String,
    pub to: String,
    /// Also disconnect the light that went back to the controls.
    #[serde(default = "yes")]
    pub lights: bool,
}

fn yes() -> bool {
    true
}

/// Connections, as they are typed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connections {
    pub connections: Vec<String>,
}

/// A module's inputs and outputs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ports {
    pub module: ModuleInfo,
    pub inputs: Vec<PortInfo>,
    pub outputs: Vec<PortInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortInfo {
    pub name: String,
    /// `audio`, `control`, `notes`, `lights` or `clock`.
    pub kind: String,
    /// The rows and columns of a port shaped like a grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<(u8, u8)>,
    /// Shaped like a keyboard: a key for each MIDI note.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keyboard: bool,
    /// Whether it takes more than one connection.
    pub several: bool,
    /// For a control input that takes values, what a control's travel
    /// covers when its connection has no map: `20..20000`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<String>,
    /// `exponential`, when the span is covered along that curve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<String>,
}

/// Every preset there is: the user's, and Trama's that none of the user's
/// hides.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetList {
    pub presets: Vec<PresetInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetInfo {
    pub name: String,
    /// The kind of module it is for.
    pub kind: String,
    /// Trama's own, rather than the user's.
    pub factory: bool,
}

/// A preset, with the module it describes, as `POST /api/add` takes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresetReply {
    pub name: String,
    pub factory: bool,
    pub module: ModuleEntry,
}

/// Keep module `module`'s settings as the user's preset `preset`, in place
/// of one there was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavePresetRequest {
    pub module: String,
    pub preset: String,
}

/// Give preset `preset` to module `module`, of its kind, while it plays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsePresetRequest {
    pub preset: String,
    pub module: String,
}

/// Copy files, and every audio file in folders, into the samples of what
/// is open. Each path is absolute.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportRequest {
    pub paths: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportReply {
    /// The samples imported, and those that were there already.
    pub samples: Vec<SampleFile>,
    /// The audio files left out.
    pub skipped: Vec<Skipped>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    pub path: String,
    pub reason: String,
}

/// A sample of the project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampleFile {
    /// Its path inside `samples/`.
    pub file: String,
    pub frames: u64,
    pub sample_rate: u32,
    /// 1 or 2: of a file with more, the first two are played.
    pub channels: u8,
}

/// The project's samples.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampleList {
    pub samples: Vec<SampleFile>,
}

/// Put `file`, from frame `start` to frame `end`, on pad `pad` of the
/// sampler `module`, or empty the pad without a `file`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampleRequest {
    pub module: String,
    /// From 1; a melodic sampler takes none, or 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad: Option<u8>,
    /// A sample of the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// In frames at the file's own sample rate; from its start by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<u64>,
    /// The frame it stops before; the file's end by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
}

/// Spread the sample `file` over the pads of the sampler `module`, in
/// equal slices, from pad `first`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChopRequest {
    pub module: String,
    pub file: String,
    /// Every pad from `first` on by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slices: Option<u8>,
    /// From 1, and 1 by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<u8>,
}

/// Copy clip `scene`, `track` (from 1) of the looper `looper` into the
/// project's samples, and put it on pad `pad` of the sampler `sampler`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResampleRequest {
    pub looper: String,
    pub scene: u8,
    pub track: u8,
    pub sampler: String,
    /// From 1; a melodic sampler takes none, or 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResampleReply {
    /// The sample made, by its path inside `samples/`.
    pub file: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorReply {
    pub error: String,
    /// The request would leave unsaved changes behind (409).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsaved: bool,
}

impl Project {
    /// What `trama status` says is open.
    pub fn describe(&self) -> String {
        let mut text = match &self.folder {
            Some(folder) => folder.clone(),
            None => "the scratch project".into(),
        };
        if self.folder.is_some() && self.unsaved {
            text.push_str(", unsaved changes");
        }
        if !self.autosave {
            text.push_str(", autosave off");
        }
        text
    }
}

/// The sound card's output, in a line: `My Card (48000 Hz, 2 channels)`.
pub fn describe_card(card: &SoundCard) -> String {
    let blocks = card
        .block_size
        .map(|frames| format!(", blocks of {frames} frames"))
        .unwrap_or_default();
    format!(
        "{} ({} Hz, {} channels{blocks})",
        card.name, card.sample_rate, card.channels
    )
}

/// What `trama status` prints for the server at `port`.
pub fn describe(status: &Status, port: u16) -> String {
    let mut text = String::new();
    let mut line = |label: &str, value: &str| {
        let _ = writeln!(text, "  {:<11} {value}", format!("{label}:"));
    };
    line("address", &format!("http://localhost:{port}"));
    line("project", &status.project.describe());
    match &status.sound_card {
        Some(card) => line("sound card", &describe_card(card)),
        None => line("sound card", "none"),
    }
    if let Some(input) = status
        .sound_card
        .as_ref()
        .and_then(|card| card.input.as_ref())
    {
        let clock = if input.resampled {
            ", on a clock of its own, resampled"
        } else {
            ""
        };
        line(
            "audio in",
            &format!("{} ({} channels{clock})", input.name, input.channels),
        );
    }
    let modules: Vec<String> = status
        .modules
        .iter()
        .map(|m| format!("{} ({})", m.name, m.kind))
        .collect();
    line("modules", &modules.join(", "));
    let devices: Vec<String> = status
        .devices
        .iter()
        .map(|d| match d.connected {
            Some(_) => format!("{} ({})", d.name, d.kind),
            None => format!("{} ({}, missing)", d.name, d.kind),
        })
        .collect();
    line(
        "devices",
        &if devices.is_empty() {
            "none".into()
        } else {
            devices.join(", ")
        },
    );
    line(
        "connections",
        &match status.connections.len() {
            0 => "none".into(),
            1 => "1 (trama connections lists it)".into(),
            n => format!("{n} (trama connections lists them)"),
        },
    );
    for change in &status.state {
        match change {
            Change::Transport {
                clock,
                playing,
                bpm,
            } => {
                let transport = if *playing { "playing" } else { "stopped" };
                line(clock, &format!("{transport}, {bpm} BPM"));
            }
            Change::Take { module, state } => line(
                module,
                match state {
                    Take::Stopped => "not recording",
                    Take::Recording => "recording",
                    Take::Paused => "recording, paused",
                },
            ),
            _ => {}
        }
    }
    for warning in &status.warnings {
        line("warning", warning);
    }
    format!("trama {}\n{text}", status.version)
}

/// What `trama devices` prints.
pub fn describe_devices(devices: &Devices) -> String {
    let mut text = String::new();
    if devices.devices.is_empty() {
        text.push_str("The project uses no devices.\n");
    }
    let name_width = devices
        .devices
        .iter()
        .map(|d| d.name.len())
        .max()
        .unwrap_or(0);
    let kind_width = devices
        .devices
        .iter()
        .map(|d| d.kind.len())
        .chain(devices.others.iter().map(|o| o.kind.len()))
        .max()
        .unwrap_or(0);
    for device in &devices.devices {
        let state = match &device.connected {
            Some(name) => format!("connected: {name}"),
            None => format!("missing: {}", device.looks_for),
        };
        let _ = writeln!(
            text,
            "{:<name_width$}  {:<kind_width$}  {state}",
            device.name, device.kind
        );
    }
    if !devices.others.is_empty() {
        text.push_str("\nAlso here, not in the project:\n");
        for other in &devices.others {
            let name = match &other.model {
                Some(model) => format!("{model} {:?}", other.name),
                None => format!("{:?}", other.name),
            };
            let _ = writeln!(text, "  {:<kind_width$}  {name}", other.kind);
        }
    }
    text
}

/// What `trama ports` prints for a module.
pub fn describe_ports(ports: &Ports) -> String {
    let mut text = format!("{} ({})\n", ports.module.name, ports.module.kind);
    for (title, list) in [("inputs", &ports.inputs), ("outputs", &ports.outputs)] {
        if list.is_empty() {
            continue;
        }
        let _ = writeln!(text, "  {title}:");
        let width = list.iter().map(|p| p.name.len()).max().unwrap_or(0);
        for port in list {
            let mut about = port.kind.clone();
            if let Some((rows, columns)) = port.grid {
                let _ = write!(about, ", a grid of {rows} rows and {columns} columns");
            }
            if port.keyboard {
                about.push_str(", a keyboard: a key for each MIDI note");
            }
            if let Some(span) = &port.span {
                let _ = write!(about, ", {span}");
                if let Some(curve) = &port.curve {
                    let _ = write!(about, " {curve}");
                }
            }
            if !port.several {
                about.push_str(", takes one connection");
            }
            let _ = writeln!(text, "    {:<width$}  {about}", port.name);
        }
    }
    text
}

/// What `trama presets` prints.
pub fn describe_presets(list: &PresetList) -> String {
    let name_width = list.presets.iter().map(|p| p.name.len()).max().unwrap_or(0);
    let kind_width = list.presets.iter().map(|p| p.kind.len()).max().unwrap_or(0);
    let mut text = String::new();
    for preset in &list.presets {
        let whose = if preset.factory { "Trama's" } else { "yours" };
        let _ = writeln!(
            text,
            "{:<name_width$}  {:<kind_width$}  {whose}",
            preset.name, preset.kind
        );
    }
    text
}

/// What a sample is, in a line: `2.5 s, stereo, 44100 Hz`.
pub fn describe_sample(sample: &SampleFile) -> String {
    let seconds = sample.frames as f64 / f64::from(sample.sample_rate.max(1));
    let channels = if sample.channels == 1 {
        "mono"
    } else {
        "stereo"
    };
    format!("{seconds:.2} s, {channels}, {} Hz", sample.sample_rate)
}

/// What `trama samples` prints.
pub fn describe_samples(list: &SampleList) -> String {
    if list.samples.is_empty() {
        return "The project has no samples: trama import adds some.\n".into();
    }
    let width = list.samples.iter().map(|s| s.file.len()).max().unwrap_or(0);
    let mut text = String::new();
    for sample in &list.samples {
        let _ = writeln!(text, "{:<width$}  {}", sample.file, describe_sample(sample));
    }
    text
}
