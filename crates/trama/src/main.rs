// SPDX-License-Identifier: GPL-3.0-or-later

//! The `trama` program.
//!
//! This is the only crate that knows every other one. Without a command it
//! runs the server ([`trama::server`]); `status` and the commands that
//! build, save and open the project ([`commands`]) are clients of it;
//! `doctor` and `play` work on their own.

mod commands;
mod doctor;
mod play;

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use trama::api::{self, DEFAULT_PORT};
use trama::client::Client;
use trama::server::{Server, ServerConfig};
use trama::user_data::UserData;

#[derive(Parser)]
#[command(
    name = "trama",
    version,
    about = "Connect synths, controllers and gamepads, and play.",
    long_about = "Connect synths, controllers and gamepads, and play.\n\n\
                  Without a command, Trama runs its server in this terminal: it opens the \
                  scratch project as it was left, and other terminals talk to it with \
                  commands such as `trama status`, `trama load` or `trama connect`. Ctrl+C \
                  stops it.",
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// The port the server listens on, on localhost. Commands find it
    /// whatever it is.
    #[arg(long, default_value_t = DEFAULT_PORT)]
    port: u16,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// What the running server has open: the project, the sound card, the
    /// clocks and any warnings.
    Status,
    /// Open the project in a folder. The music stops.
    Load {
        folder: PathBuf,
        #[command(flatten)]
        leaving: commands::Leaving,
    },
    /// Close the project and go back to an empty scratch project.
    Unload {
        #[command(flatten)]
        leaving: commands::Leaving,
    },
    /// Save the open project; with a folder, save it there, and that folder
    /// becomes the open project.
    Save { folder: Option<PathBuf> },
    /// Turn autosave on or off for the open project.
    Autosave {
        #[arg(value_enum)]
        state: commands::OnOff,
    },
    /// Add a module.
    Add {
        #[command(subcommand)]
        module: commands::AddModule,
    },
    /// Remove a module and its connections.
    Remove { module: String },
    /// A module's inputs and outputs.
    Ports { module: String },
    /// Connect a control, a zone of pads or an output to an input, such as
    /// `trama connect controller.pads:1-4,1-8 seq.grid`. Controls also get
    /// the input's light back.
    Connect {
        from: String,
        to: String,
        /// The range the control sends and the range the input takes:
        /// 0..1:60..180.
        #[arg(long, allow_hyphen_values = true)]
        map: Option<String>,
        #[arg(long, value_enum)]
        curve: Option<commands::CurveName>,
        /// Do not light the controls back.
        #[arg(long)]
        no_lights: bool,
    },
    /// Disconnect, and the light that went back to the controls.
    Disconnect {
        from: String,
        to: String,
        /// Leave the light connected.
        #[arg(long)]
        no_lights: bool,
    },
    /// Every connection, as it is typed.
    Connections,
    /// List the audio outputs and inputs, MIDI ports and gamepads Trama can
    /// see. It needs no server.
    Doctor,
    /// Play the step sequencer: a MIDI synth driven by a Launchpad X and
    /// gamepads, in time with the sound card, whose inputs can play through
    /// Trama to its outputs. It needs no server, and does not start while
    /// one runs.
    Play(play::PlayArgs),
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        None => serve(cli.port),
        Some(Command::Status) => status(),
        Some(Command::Load { folder, leaving }) => commands::load(&client()?, &folder, &leaving),
        Some(Command::Unload { leaving }) => commands::unload(&client()?, &leaving),
        Some(Command::Save { folder }) => commands::save(&client()?, folder.as_deref()),
        Some(Command::Autosave { state }) => commands::autosave(&client()?, state),
        Some(Command::Add { module }) => commands::add(&client()?, module),
        Some(Command::Remove { module }) => commands::remove(&client()?, &module),
        Some(Command::Ports { module }) => commands::ports(&client()?, &module),
        Some(Command::Connect {
            from,
            to,
            map,
            curve,
            no_lights,
        }) => commands::connect(&client()?, &from, &to, map, curve, no_lights),
        Some(Command::Disconnect {
            from,
            to,
            no_lights,
        }) => commands::disconnect(&client()?, &from, &to, no_lights),
        Some(Command::Connections) => commands::connections(&client()?),
        Some(Command::Doctor) => doctor::run(),
        Some(Command::Play(args)) => play::run(args),
    }
}

fn serve(port: u16) -> anyhow::Result<()> {
    let server = Server::start(ServerConfig {
        port,
        user_data: UserData::find()?,
        sound_card: true,
    })?;
    let status = server.status()?;
    print!("{}", api::describe(&status, server.port()));
    println!("Ctrl+C to quit.");

    let (quit, quitting) = crossbeam_channel::bounded(1);
    ctrlc::set_handler(move || {
        let _ = quit.try_send(());
    })
    .context("listening for Ctrl+C")?;
    let mut warned = false;
    while quitting.recv().is_ok() {
        // What saves itself is saved on the way out; the rest would be
        // lost, so the first Ctrl+C only says so.
        let project = server.status()?.project;
        let losing = project.unsaved && !project.autosave;
        match project.folder {
            Some(folder) if losing && !warned => {
                println!(
                    "\n{folder} has unsaved changes: save them with `trama save`, \
                     or press Ctrl+C again to quit without saving."
                );
                warned = true;
            }
            _ => break,
        }
    }
    println!("\nstopping...");
    server.stop();
    Ok(())
}

fn client() -> anyhow::Result<Client> {
    Client::find(&UserData::find()?)
}

fn status() -> anyhow::Result<()> {
    let client = Client::find(&UserData::find()?)?;
    print!("{}", api::describe(&client.status()?, client.port()));
    Ok(())
}
