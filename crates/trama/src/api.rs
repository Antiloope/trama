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
//!   every connection, `GET /api/ports/<module>` a module's [`Ports`],
//!   and `GET /api/modules/<module>` its settings ([`ModuleReply`]), as
//!   `POST /api/add` takes them.
//!   Connecting what is connected already changes its transform.
//!   `POST /api/learn` ([`LearnRequest`]) waits for a control to move and
//!   connects it; a client that cuts the request stops it waiting.
//!   `GET /api/kinds` answers every kind of module with its settings, its
//!   jacks and what it does ([`KindList`]).
//! - The canvas of the web page: `POST /api/layout` ([`Place`]) says where a
//!   box sits; `GET /api/folders?path=` answers the folders in a folder of
//!   this computer ([`FolderList`]), to open and save projects, and
//!   `GET /api/sketch?path=` the boxes of the project in one, read without
//!   opening it ([`Sketch`]). `GET /api/recent` answers the projects
//!   opened or saved lately on this computer ([`RecentList`]).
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
//! - Takes: `GET /api/takes` answers the takes the recorders of what is
//!   open have written ([`TakeList`]).
//! - The devices: `GET /api/devices` answers [`Devices`], those of the
//!   project and the others there are; `POST /api/use` ([`UseRequest`])
//!   adds one to the project and `/api/replace` ([`ReplaceRequest`]) uses
//!   another in its place. `/api/remove` takes one out. `POST
//!   /api/channel` ([`ChannelRequest`]) sets the MIDI channel a synth
//!   listens on, and `/api/probe` ([`ProbeRequest`]) plays it a note on
//!   any channel, to find the one it answers to.
//! - `POST /api/rename` ([`RenameRequest`]) calls a module or a device of
//!   the project by another name, in its connections too, and `POST
//!   /api/configure` ([`ConfigureRequest`]) changes a module's settings;
//!   every client gets a new snapshot after either.
//! - The settings of this computer: `GET /api/settings` answers
//!   [`SettingsReply`], and `POST /api/settings` ([`SettingsRequest`])
//!   changes them and keeps them for the next time the server runs. Another
//!   block size opens the project again with another sound card stream, so
//!   it is refused with 409 when that would lose unsaved changes, as
//!   leaving a project is.
//! - `GET /api/changes` is a WebSocket. Each message is an [`Event`]: a
//!   snapshot first, then every change, with none lost between them. Every
//!   client gets a new snapshot when another project opens.
//! - `GET /` is the web page, which is made of `/trama.css` and the
//!   modules below `/app/`. `GET /design` shows the design system, whose
//!   tokens and parts are served below it, as `/design/tokens.css` and
//!   `/design/parts.js`.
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
use trama_core::{Connection, Curve, Point, Port, PortKind, Shape};
use trama_protocol::{Control, Notification, TakeState};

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
pub const CHANNEL_PATH: &str = "/api/channel";
pub const PROBE_PATH: &str = "/api/probe";
pub const RENAME_PATH: &str = "/api/rename";
pub const CONFIGURE_PATH: &str = "/api/configure";
/// Followed by `/` and a module's name.
pub const PORTS_PATH: &str = "/api/ports";
pub const MODULES_PATH: &str = "/api/modules";
/// Alone, or followed by `/` and a preset's name.
pub const PRESETS_PATH: &str = "/api/presets";
pub const SAVE_PRESET_PATH: &str = "/api/save-preset";
pub const USE_PRESET_PATH: &str = "/api/use-preset";
pub const IMPORT_PATH: &str = "/api/import";
pub const KINDS_PATH: &str = "/api/kinds";
pub const LAYOUT_PATH: &str = "/api/layout";
/// Takes the folder as `?path=`.
pub const FOLDERS_PATH: &str = "/api/folders";
/// Takes the project's folder as `?path=`.
pub const SKETCH_PATH: &str = "/api/sketch";
pub const SAMPLES_PATH: &str = "/api/samples";
pub const SAMPLE_PATH: &str = "/api/sample";
pub const CHOP_PATH: &str = "/api/chop";
pub const RESAMPLE_PATH: &str = "/api/resample";
pub const SETTINGS_PATH: &str = "/api/settings";
pub const TAKES_PATH: &str = "/api/takes";
pub const RECENT_PATH: &str = "/api/recent";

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
    pub connections: Vec<ConnectionInfo>,
    /// Where the boxes of devices and modules sit on the web page's
    /// canvas, for those placed.
    #[serde(default)]
    pub layout: Vec<Place>,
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
    /// `sampler`, `recorder` or `metronome`.
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundCard {
    /// The output, Trama's clock.
    pub name: String,
    pub sample_rate: u32,
    pub channels: u16,
    /// Frames per block, as the server asked for them. Absent when the
    /// sound card would not open with that size and the system's choice
    /// is used.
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
    #[serde(default)]
    pub offers: Offers,
    /// The MIDI channel a synth listens on, 1 to 16; `None` for any other
    /// kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
}

/// What a device offers connections, as its adapter knows it, whether it
/// is connected or missing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offers {
    /// A grid's pads, with a button beside each row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pads: Option<GridSize>,
    /// Controls called by a name, such as `south` or `up`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<String>,
    /// Whether Trama lights its controls.
    #[serde(default)]
    pub lights: bool,
    /// Keys, knobs and pitch bend wheels by MIDI channel and number. Which
    /// ones a device has is not known before they are used.
    #[serde(default)]
    pub midi_controls: bool,
    /// A MIDI input, for notes and MIDI clock.
    #[serde(default)]
    pub midi_input: bool,
    /// Channels of the sound card, for its input and its output.
    #[serde(default)]
    pub channels: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridSize {
    pub rows: u8,
    pub columns: u8,
}

/// A connection, as it is typed and in parts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionInfo {
    /// `from -> to`, then its transform, as `trama connections` prints it.
    pub text: String,
    pub from: PointInfo,
    pub to: PointInfo,
    /// What the control sends and what the input takes: `0..1:60..180`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
    /// `exponential`, when the map is not a straight line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<String>,
}

/// One end of a connection, as it is typed and in parts. Rows, columns and
/// channels count from 1, as in its text; notes and control numbers are
/// MIDI's own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointInfo {
    pub text: String,
    /// The device or module it belongs to; `audio-in` or `audio-out` for
    /// the sound card.
    pub of: String,
    #[serde(flatten)]
    pub part: Part,
}

/// What a point is of its device or module.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case")]
pub enum Part {
    /// An input or an output of a module.
    Port {
        port: String,
    },
    /// A control called by a name.
    Control {
        name: String,
    },
    Pad {
        row: u8,
        column: u8,
    },
    /// A zone: the pads of rows `rows[0]` to `rows[1]` and columns
    /// `columns[0]` to `columns[1]`.
    Pads {
        rows: [u8; 2],
        columns: [u8; 2],
    },
    RowButton {
        row: u8,
    },
    RowButtons {
        rows: [u8; 2],
    },
    Key {
        channel: u8,
        note: u8,
    },
    /// Keys `notes[0]` to `notes[1]` on `channel`.
    Keys {
        channel: u8,
        notes: [u8; 2],
    },
    /// A control change.
    Knob {
        channel: u8,
        number: u8,
    },
    Bend {
        channel: u8,
    },
    /// A device's MIDI input.
    Midi,
    /// A channel of the sound card.
    Channel {
        channel: u16,
    },
}

impl std::fmt::Display for ConnectionInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl From<&Connection> for ConnectionInfo {
    fn from(connection: &Connection) -> ConnectionInfo {
        let transform = connection.transform;
        ConnectionInfo {
            text: connection.to_string(),
            from: PointInfo::from(connection.from),
            to: PointInfo::from(connection.to),
            map: transform.as_ref().map(trama_core::text::map),
            curve: transform
                .filter(|t| t.curve != Curve::Linear)
                .map(|t| t.curve.name().into()),
        }
    }
}

impl From<Point> for PointInfo {
    fn from(point: Point) -> PointInfo {
        let text = point.to_string();
        let of = text.split_once('.').map_or(&*text, |(of, _)| of).into();
        let from_1 = |n: u8| n.saturating_add(1);
        let span = |first: u8, count: u8| [from_1(first), first.saturating_add(count)];
        let part = match point {
            Point::Control { control, .. } => match control {
                Control::Pad { row, column } => Part::Pad {
                    row: from_1(row),
                    column: from_1(column),
                },
                Control::RowButton { row } => Part::RowButton { row: from_1(row) },
                Control::Key { channel, note } => Part::Key {
                    channel: channel.number(),
                    note,
                },
                Control::Knob { channel, number } => Part::Knob {
                    channel: channel.number(),
                    number,
                },
                Control::Bend { channel } => Part::Bend {
                    channel: channel.number(),
                },
                Control::Named(name) => Part::Control {
                    name: name.to_string(),
                },
            },
            Point::Pads { zone, .. } => Part::Pads {
                rows: span(zone.row, zone.rows),
                columns: span(zone.column, zone.columns),
            },
            Point::RowButtons { rows, .. } => Part::RowButtons {
                rows: span(rows.row, rows.count),
            },
            Point::Keys { keys, .. } => Part::Keys {
                channel: keys.channel.number(),
                notes: [keys.first, keys.last],
            },
            Point::Midi(_) => Part::Midi,
            Point::AudioIn(channel) | Point::AudioOut(channel) => Part::Channel {
                channel: channel.saturating_add(1),
            },
            Point::Module { port, .. } => Part::Port { port: port.into() },
        };
        PointInfo { text, of, part }
    }
}

/// Where the box of a device or module sits on the web page's canvas, in
/// pixels from its top-left corner. `POST /api/layout` takes one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub x: i32,
    pub y: i32,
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
    /// The piece of gear it belongs to: the ports and sound card devices
    /// with the same group are one device.
    #[serde(default)]
    pub group: String,
    /// What of the group it is: a port, or a pair of channels. Empty when
    /// the name has nothing besides the group.
    #[serde(default)]
    pub part: String,
    /// Whether it is the system's plumbing, not a device: Trama's own
    /// ports, the MIDI loopback, the sound card's default.
    #[serde(default)]
    pub system: bool,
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
    /// Sequencer `module` is on step `step`, from 1, or stopped; for a
    /// clock, the sixteenth note of its bar.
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
        connection: ConnectionInfo,
    },
    Disconnected {
        connection: ConnectionInfo,
    },
    /// A box moved on the web page's canvas.
    Layout(Place),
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

/// How this computer runs the sound card, and what the page offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsReply {
    /// Frames per audio block now.
    pub block_size: u32,
    /// The block sizes `POST /api/settings` takes.
    pub block_sizes: Vec<u32>,
}

/// Change the settings of this computer. The music stops when that opens
/// the project again with the sound card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsRequest {
    /// Frames per audio block: one of [`SettingsReply::block_sizes`].
    pub block_size: u32,
    /// Open the project again even if it has unsaved changes, which are
    /// lost.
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

/// Call module or device `name` of the project `to`. The main clock and
/// the sound card's sides keep their names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameRequest {
    pub name: String,
    pub to: String,
}

/// Give module `module` the settings of `settings`, named as `POST
/// /api/add` names them; those left out stay as they are, and so does
/// what was played into it while the new settings can hold it. A synth, a
/// gain and a keyboard take them while they play; any other kind is added
/// again with them, and keeps the connections its inputs and outputs
/// still take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConfigureRequest {
    pub module: String,
    pub settings: serde_json::Map<String, serde_json::Value>,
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

/// Make synth `device` listen on MIDI channel `channel`, 1 to 16:
/// whatever plays it reaches it there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelRequest {
    pub device: String,
    pub channel: u8,
}

/// Play middle C on synth `device` for a second, on MIDI channel
/// `channel`, 1 to 16, whatever channel it listens on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeRequest {
    pub device: String,
    pub channel: u8,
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connections {
    pub connections: Vec<ConnectionInfo>,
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

impl From<&Port> for PortInfo {
    fn from(port: &Port) -> PortInfo {
        PortInfo {
            name: port.name.into(),
            kind: port_kind_name(port.kind).into(),
            grid: match port.shape {
                Shape::Grid { rows, columns } => Some((rows, columns)),
                Shape::One | Shape::Keyboard => None,
            },
            keyboard: port.shape == Shape::Keyboard,
            several: port.several,
            span: port.span.map(|span| format!("{}..{}", span.low, span.high)),
            curve: port
                .span
                .filter(|span| span.curve != Curve::Linear)
                .map(|span| span.curve.name().into()),
        }
    }
}

/// A kind of port, as [`PortInfo::kind`] writes it.
pub fn port_kind_name(kind: PortKind) -> &'static str {
    match kind {
        PortKind::Audio => "audio",
        PortKind::Control => "control",
        PortKind::Notes => "notes",
        PortKind::Lights => "lights",
        PortKind::Clock => "clock",
    }
}

/// A module's settings, as `POST /api/add` takes them: what a preset
/// keeps, so without the recordings of a looper or the samples of a
/// sampler, which belong to the project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModuleReply {
    pub name: String,
    pub module: ModuleEntry,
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

/// The takes in the `recordings/` of what is open, by recorder, each
/// recorder's newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TakeList {
    pub takes: Vec<TakeInfo>,
}

/// A take, as its folder and its file say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TakeInfo {
    /// Its folder inside `recordings/`, as [`Change::Recorded`] says it.
    pub folder: String,
    /// The recorder that wrote it, which the project may no longer have.
    pub recorder: String,
    /// The local date and time its sound starts, as its folder is named:
    /// `2026-12-06-21-30-05`, with `-2` and on for a second take in that
    /// second.
    pub time: String,
    pub seconds: f64,
    pub channels: u16,
}

/// The projects opened or saved lately on this computer, newest first:
/// the open one, if it has a folder, then those the settings keep.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentList {
    /// Absolute paths of folders that still hold a project.
    pub projects: Vec<String>,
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

/// Every kind of module that can be added, with its settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KindList {
    pub kinds: Vec<KindInfo>,
}

/// A kind of module, as `POST /api/add` takes it under `kind`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KindInfo {
    pub kind: String,
    /// What a module of this kind does, in one line.
    #[serde(default)]
    pub about: String,
    pub settings: Vec<SettingInfo>,
    /// The inputs and outputs of a module of this kind with the default
    /// settings; other settings can give it more or fewer, such as a
    /// mixer's channels.
    #[serde(default)]
    pub inputs: Vec<PortInfo>,
    #[serde(default)]
    pub outputs: Vec<PortInfo>,
}

/// A setting of a kind of module, named as `POST /api/add` takes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingInfo {
    pub name: String,
    /// What it is when the request leaves it out.
    pub default: serde_json::Value,
    /// For a list, such as a mixer's channels, how many items it takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// The values it takes, when it is a choice, or that each item takes,
    /// when it is a list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<serde_json::Value>,
    /// What its numbers count, such as `dB` or `s`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// The folders inside a folder of the computer the server runs on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderList {
    /// The folder, as an absolute path.
    pub path: String,
    /// The folder that holds it, or `None` at the top.
    pub parent: Option<String>,
    /// Without hidden ones, by name.
    pub folders: Vec<FolderInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderInfo {
    pub name: String,
    /// Whether it holds a project: a `trama.yaml`.
    pub project: bool,
}

/// A project read from its folder without opening it, as the web page's
/// canvas shows it: its boxes, where they sit, and which boxes its
/// connections join.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sketch {
    /// The folder, as an absolute path.
    pub path: String,
    /// Its modules, the main clock first, then its devices: those
    /// `gear.yaml` lists, and the sides of the sound card its connections
    /// use.
    pub boxes: Vec<SketchBox>,
    /// Each pair of boxes that a connection joins, from the one that
    /// sends, once.
    pub cables: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SketchBox {
    pub name: String,
    /// A kind of module, or of device as [`DeviceInfo::kind`] writes it.
    pub kind: String,
    pub device: bool,
    /// Where it sits on the canvas, `(x, y)`, when the project says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<(i32, i32)>,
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
