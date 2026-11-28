// SPDX-License-Identifier: GPL-3.0-or-later

//! The commands that open, save and build the project in the running
//! server. Each is a request of the API; this side reads the command line,
//! makes folders absolute, asks what to do with unsaved changes, and prints
//! the answer.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use clap::{Args, Subcommand, ValueEnum};
use trama::api::{
    AddRequest, ConnectRequest, DisconnectRequest, LoadRequest, RemoveRequest, SaveRequest,
    UnloadRequest, describe_ports,
};
use trama::client::{Client, Unsaved};
use trama::project::file::{GainEntry, LooperEntry, ModuleEntry, Press, SequencerEntry, Timing};

/// What to do with unsaved changes when leaving what is open.
#[derive(Args)]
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

/// A module to add, with its settings. What is left out takes its default.
#[derive(Subcommand)]
pub enum AddModule {
    /// A step sequencer: a pattern of steps, each a scale degree or a rest,
    /// played on a MIDI channel.
    StepSequencer {
        name: String,
        /// 1 to 64.
        #[arg(long)]
        steps: Option<u8>,
        /// Scale degrees, one per row of its grid.
        #[arg(long)]
        rows: Option<u8>,
        /// The MIDI note of the bottom row (36 is C2).
        #[arg(long)]
        root: Option<u8>,
        /// major, minor, dorian, phrygian, pentatonic-minor or chromatic.
        #[arg(long)]
        scale: Option<String>,
        /// The length of a step, as a part of a whole note: 16 for
        /// sixteenth notes.
        #[arg(long)]
        rate: Option<u32>,
        /// The MIDI channel, 1 to 16.
        #[arg(long)]
        channel: Option<u8>,
    },
    /// A gain: audio in, the same audio louder or softer out.
    Gain {
        name: String,
        /// In decibels: 0 leaves the audio as it comes.
        #[arg(long, allow_hyphen_values = true)]
        level: Option<f32>,
        #[arg(long)]
        muted: bool,
    },
    /// A looper: tracks of clips recorded from audio.
    Looper {
        name: String,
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
            steps,
            rows,
            root,
            scale,
            rate,
            channel,
        } => {
            let default = SequencerEntry::default();
            let entry = SequencerEntry {
                steps: steps.unwrap_or(default.steps),
                rows: rows.unwrap_or(default.rows),
                root: root.unwrap_or(default.root),
                scale: scale.unwrap_or(default.scale),
                rate: rate.unwrap_or(default.rate),
                channel: channel.unwrap_or(default.channel),
                ..default
            };
            (name, ModuleEntry::StepSequencer(entry))
        }
        AddModule::Gain { name, level, muted } => (
            name,
            ModuleEntry::Gain(GainEntry {
                level_db: level.unwrap_or_default(),
                muted,
            }),
        ),
        AddModule::Looper {
            name,
            tracks,
            scenes,
            channels,
            free,
            seconds,
            restart,
        } => {
            let default = LooperEntry::default();
            let entry = LooperEntry {
                tracks: tracks.unwrap_or(default.tracks),
                scenes: scenes.unwrap_or(default.scenes),
                channels: channels.unwrap_or(default.channels),
                timing: if free { Timing::Free } else { Timing::Synced },
                seconds: seconds.unwrap_or(default.seconds),
                playing_press: if restart { Press::Restart } else { Press::Stop },
                clips: Vec::new(),
            };
            (name, ModuleEntry::Looper(entry))
        }
    };
    client.add(&AddRequest {
        name: name.clone(),
        module: entry,
    })?;
    println!("added {name}; `trama ports {name}` lists its inputs and outputs");
    Ok(())
}

pub fn remove(client: &Client, module: &str) -> anyhow::Result<()> {
    let gone = client.remove(&RemoveRequest {
        name: module.into(),
    })?;
    println!("removed {module}");
    for connection in gone.connections {
        println!("disconnected {connection}");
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
        curve: curve.map(|curve| {
            match curve {
                CurveName::Linear => "linear",
                CurveName::Exponential => "exponential",
            }
            .into()
        }),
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

/// Runs `request`, which leaves what is open, discarding its changes if it
/// is told to. When the server refuses because of unsaved changes, asks
/// what to do with them. Returns whether it left.
fn leave(
    client: &Client,
    leaving: &Leaving,
    request: impl Fn(bool) -> anyhow::Result<()>,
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
