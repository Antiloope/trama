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
//! - `GET /api/changes` is a WebSocket. Each message is an [`Event`]: a
//!   snapshot first, then every change, with none lost between them. Every
//!   client gets a new snapshot when another project opens.
//! - `GET /` answers what `trama status` prints, as plain text.
//!
//! Requests answer 204 when they have nothing to say, and 400 with an
//! [`ErrorReply`] when they are refused. Everything counts from 1, as
//! people do: cells, steps, channels. Points are written as
//! [`trama_core::text`] says.
//!
//! The server listens on localhost only, and refuses requests that a web
//! page of another origin sends.

use std::fmt::Write;

use serde::{Deserialize, Serialize};
use trama_protocol::Notification;

use crate::project::file::ModuleEntry;

/// The port the server listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 8726;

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
/// Followed by `/` and a module's name.
pub const PORTS_PATH: &str = "/api/ports";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The version of the server.
    pub version: String,
    pub project: Project,
    /// `None` without a sound card, when nothing plays.
    pub sound_card: Option<SoundCard>,
    pub modules: Vec<ModuleInfo>,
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
    /// `clock`, `step-sequencer`, `gain` or `looper`.
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundCard {
    pub name: String,
    pub sample_rate: u32,
    pub channels: u16,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveRequest {
    pub name: String,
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
    /// Whether it takes more than one connection.
    pub several: bool,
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

/// What `trama status` prints for the server at `port`.
pub fn describe(status: &Status, port: u16) -> String {
    let mut text = String::new();
    let mut line = |label: &str, value: &str| {
        let _ = writeln!(text, "  {:<11} {value}", format!("{label}:"));
    };
    line("address", &format!("http://localhost:{port}"));
    line("project", &status.project.describe());
    match &status.sound_card {
        Some(card) => line(
            "sound card",
            &format!(
                "{} ({} Hz, {} channels)",
                card.name, card.sample_rate, card.channels
            ),
        ),
        None => line("sound card", "none"),
    }
    let modules: Vec<String> = status
        .modules
        .iter()
        .map(|m| format!("{} ({})", m.name, m.kind))
        .collect();
    line("modules", &modules.join(", "));
    line(
        "connections",
        &match status.connections.len() {
            0 => "none".into(),
            1 => "1 (trama connections lists it)".into(),
            n => format!("{n} (trama connections lists them)"),
        },
    );
    for change in &status.state {
        if let Change::Transport {
            clock,
            playing,
            bpm,
        } = change
        {
            let transport = if *playing { "playing" } else { "stopped" };
            line(clock, &format!("{transport}, {bpm} BPM"));
        }
    }
    for warning in &status.warnings {
        line("warning", warning);
    }
    format!("trama {}\n{text}", status.version)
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
            if !port.several {
                about.push_str(", takes one connection");
            }
            let _ = writeln!(text, "    {:<width$}  {about}", port.name);
        }
    }
    text
}
