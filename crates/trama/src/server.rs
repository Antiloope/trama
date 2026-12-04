// SPDX-License-Identifier: GPL-3.0-or-later

//! The Trama server: one project open, and an API on localhost through
//! which every client sees it and changes it (see [`crate::api`]).
//!
//! Threads:
//!
//! - the project's: the core, the engine's controller, the sound card and
//!   the devices. It owns the state and gets every request and every press
//!   as a message, so clients never touch the core and never wait for each
//!   other;
//! - the API's: an HTTP server, which turns requests into messages for the
//!   project and sends its changes on to WebSocket clients; it reads and
//!   writes the user's presets and the settings of this computer itself;
//! - the disk's, which writes the project's files, so the project never
//!   waits for the disk;
//! - the reader's, which import samples and decode those samplers play;
//! - the recordings', which reads the recorders' tapes and writes their
//!   takes;
//! - the sound card's audio threads, which run the engine's processor;
//!   [`AudioOptions`] say how this computer runs them, whatever project
//!   is open;
//! - the devices' adapters: a grid's input and lights, the gamepads, the
//!   synths' MIDI output.
//!
//! Only one server runs on a user data folder at a time: it holds the
//! folder's lock (see [`crate::user_data`]).

mod audio_in;
mod design;
mod devices;
mod disk;
mod http;
mod project;
mod reader;
mod recordings;

use std::fmt;
use std::fs;
use std::io;
use std::thread::{self, JoinHandle};

use anyhow::Context;
use crossbeam_channel::Sender;
use tokio::sync::{oneshot, watch};

use crate::api::Status;
use crate::presets::Presets;
use crate::settings::DEFAULT_BLOCK_SIZE;
use crate::user_data::{LockError, Running, ServerLock, UserData};
use disk::Disk;
use project::{ToProject, Workers};
use reader::Reader;
use recordings::Recordings;

pub struct ServerConfig {
    /// 0 picks any free port.
    pub port: u16,
    pub user_data: UserData,
    /// Whether to open the sound card, Trama's clock, and the devices the
    /// project uses. Without them nothing plays and every device is
    /// missing, but everything else works.
    pub hardware: bool,
    pub audio: AudioOptions,
}

/// How this computer runs the sound card, whatever project is open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioOptions {
    /// Frames per block. Smaller blocks shorten the delay between input
    /// and output and cost more CPU. The page changes it while the server
    /// runs, and the server keeps it in the settings of this computer.
    pub block_size: u32,
    /// Seconds added to the round trip Trama measures between output and
    /// input, which loops are recorded that much later by: negative when
    /// loops sound late, positive when early.
    pub latency_trim: f64,
}

impl Default for AudioOptions {
    fn default() -> AudioOptions {
        AudioOptions {
            block_size: DEFAULT_BLOCK_SIZE,
            latency_trim: 0.0,
        }
    }
}

/// A running server. Dropping it stops it, as [`Server::stop`] does.
pub struct Server {
    port: u16,
    to_project: Sender<ToProject>,
    project: Option<JoinHandle<()>>,
    stop_api: watch::Sender<bool>,
    api: Option<JoinHandle<()>>,
    _lock: ServerLock,
}

#[derive(Debug)]
pub enum StartError {
    AlreadyRunning(Running),
    PortTaken(u16),
    Io {
        doing: &'static str,
        error: io::Error,
    },
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::AlreadyRunning(Running::At { port }) => {
                write!(f, "Trama is already running at http://localhost:{port}")
            }
            StartError::AlreadyRunning(Running::Starting) => {
                write!(f, "Trama is already starting in another terminal")
            }
            StartError::PortTaken(port) => write!(
                f,
                "port {port} is taken by another program; choose another with --port"
            ),
            StartError::Io { doing, error } => write!(f, "{doing}: {error}"),
        }
    }
}

impl std::error::Error for StartError {}

fn io_error(doing: &'static str) -> impl FnOnce(io::Error) -> StartError {
    move |error| StartError::Io { doing, error }
}

impl Server {
    /// Takes the user data folder's lock, opens the scratch project as it
    /// was left and starts listening.
    pub fn start(config: ServerConfig) -> Result<Server, StartError> {
        let mut lock = config
            .user_data
            .lock_server()
            .map_err(|error| match error {
                LockError::Taken(running) => StartError::AlreadyRunning(running),
                LockError::Io(error) => StartError::Io {
                    doing: "locking the user data folder",
                    error,
                },
            })?;
        fs::create_dir_all(config.user_data.scratch_project())
            .map_err(io_error("creating the scratch project's folder"))?;
        let (listeners, port) = http::bind(config.port)?;
        lock.write_port(port)
            .map_err(io_error("writing the port into the lock file"))?;

        let scratch = config.user_data.scratch_project();
        let workers = Workers {
            disk: Disk::start().map_err(io_error("starting the disk's thread"))?,
            reader: Reader::start().map_err(io_error("starting the threads that read samples"))?,
            recordings: Recordings::start(scratch.clone())
                .map_err(io_error("starting the recordings' thread"))?,
        };
        let (to_project, inbox) = crossbeam_channel::unbounded();
        let (hardware, audio) = (config.hardware, config.audio);
        let project = thread::Builder::new()
            .name("project".into())
            .spawn(move || project::run(hardware, audio, scratch, workers, &inbox))
            .map_err(io_error("starting the project's thread"))?;
        let (stop_api, api_stopping) = watch::channel(false);
        let presets = Presets::new(config.user_data.presets());
        let settings = config.user_data.settings();
        let api = http::start(
            listeners,
            port,
            to_project.clone(),
            presets,
            settings,
            api_stopping,
        )
        .map_err(io_error("starting the API's thread"))?;
        Ok(Server {
            port,
            to_project,
            project: Some(project),
            stop_api,
            api: Some(api),
            _lock: lock,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// What the project answers `GET /api/status` with.
    pub fn status(&self) -> anyhow::Result<Status> {
        let (reply, answer) = oneshot::channel();
        self.to_project
            .send(ToProject::Status(reply))
            .ok()
            .context("the project has stopped")?;
        answer.blocking_recv().context("the project has stopped")
    }

    /// Stops the transport, silences and darkens everything, closes the
    /// sound card, and then every client and the API.
    pub fn stop(mut self) {
        self.shut_down();
    }

    fn shut_down(&mut self) {
        let _ = self.to_project.send(ToProject::Quit);
        if let Some(project) = self.project.take() {
            let _ = project.join();
        }
        let _ = self.stop_api.send(true);
        if let Some(api) = self.api.take() {
            let _ = api.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shut_down();
    }
}

/// Prints a line of the server's log, aligned like its status.
fn log(label: &str, message: impl fmt::Display) {
    println!("  {:<11} {message}", format!("{label}:"));
}
