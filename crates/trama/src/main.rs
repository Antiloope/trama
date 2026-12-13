// SPDX-License-Identifier: GPL-3.0-or-later

//! The `trama` program.
//!
//! This is the only crate that knows every other one. Without a command it
//! runs the server ([`trama::server`]); `status` and the commands that
//! build, save, open and play the project ([`commands`]) are clients of
//! it; `doctor` works on its own.

mod commands;
mod doctor;

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use trama::api::{self, DEFAULT_PORT};
use trama::client::Client;
use trama::server::{AudioOptions, Server, ServerConfig};
use trama::settings::{BLOCK_SIZE_RANGE, Settings};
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

    /// Frames per audio block, instead of the computer's setting (256 until
    /// the page changes it). Smaller blocks shorten the delay between input
    /// and output and cost more CPU.
    #[arg(
        long,
        value_name = "FRAMES",
        value_parser = clap::value_parser!(u32).range(
            i64::from(*BLOCK_SIZE_RANGE.start())..=i64::from(*BLOCK_SIZE_RANGE.end())
        )
    )]
    block_size: Option<u32>,

    /// Milliseconds to add to the round trip between the sound card's
    /// output and input, which Trama measures and records loops that much
    /// later by, so they line up with what was heard. Negative if loops
    /// sound late, positive if early.
    #[arg(
        long,
        value_name = "MS",
        default_value_t = 0.0,
        allow_negative_numbers = true,
        value_parser = parse_milliseconds
    )]
    latency_trim: f64,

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
    /// Remove a module, or a device of the project, and its connections.
    Remove {
        name: String,
        #[command(flatten)]
        leaving: commands::Leaving,
    },
    /// Call a module or a device of the project by another name, such as
    /// `trama rename keys my-keys`. Its connections follow it.
    Rename { name: String, to: String },
    /// Change settings of a module, each as `name=value`, such as `trama
    /// configure seq steps=8 scale=minor`. A synth, a gain and a keyboard
    /// take them while they play; any other kind is added again with them,
    /// with the connections it can still take.
    Configure {
        module: String,
        #[arg(required = true)]
        settings: Vec<String>,
    },
    /// The devices the project uses, connected or missing, and the others
    /// Trama can see.
    Devices,
    /// Add a device to the project. Its connections call it by its name.
    Use {
        #[command(subcommand)]
        device: commands::UseDevice,
    },
    /// Use another device of the same kind as a device of the project, such
    /// as `trama replace pads "LPX MIDI 2"`. Its connections stay as they
    /// are.
    Replace {
        /// The device of the project.
        name: String,
        /// Part of what the system calls the other, as `trama devices`
        /// lists it.
        with: String,
        #[command(flatten)]
        leaving: commands::Leaving,
    },
    /// The MIDI channel a synth of the project listens on, 1 to 16, such as
    /// `trama channel bass 2`. Whatever plays it reaches it there.
    Channel { device: String, channel: u8 },
    /// Play middle C on a synth for a second on each MIDI channel, or on
    /// those given, saying which: the one it sounds on is the one it
    /// listens on.
    Probe { device: String, channels: Vec<u8> },
    /// A module's inputs and outputs.
    Ports { module: String },
    /// The presets: yours, and Trama's own.
    Presets,
    /// Save a module's settings as a preset, or give one to a module.
    Preset {
        #[command(subcommand)]
        action: commands::PresetAction,
    },
    /// Connect a control, a zone of pads, a range of keys or an output to an
    /// input, such as `trama connect controller.pads:1-4,1-8 seq.grid`.
    /// Controls with lights also get the input's light back.
    Connect {
        /// What produces: a control, a zone of pads, a range of keys, an
        /// output.
        #[arg(required_unless_present = "learn")]
        from: Option<String>,
        /// What receives.
        #[arg(required_unless_present = "learn")]
        to: Option<String>,
        /// Wait for a control of a device of the project to move, and
        /// connect it to this input. For an input shaped like a grid, press
        /// two pads, or two buttons beside rows, at opposite corners, or the
        /// first and last of a range of keys; for one shaped like a
        /// keyboard, a key, which connects every key of its channel.
        #[arg(long, value_name = "INPUT", conflicts_with_all = ["from", "to"])]
        learn: Option<String>,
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
    /// Press and release a module's input, as a button would, such as
    /// `trama press clock.play`. An input shaped like a grid takes a cell,
    /// counted from 1 from the bottom-left: `sequencer.grid:3,1`; one shaped
    /// like a keyboard takes a MIDI note, 0 to 127: `kb.keys:60`.
    Press { input: String },
    /// Give a module's input a value, as a knob would, in the input's own
    /// unit: decibels for a gain's `level`, BPM for a clock's `tempo`, Hz
    /// for a synth's `cutoff`.
    Set {
        input: String,
        #[arg(allow_negative_numbers = true)]
        value: f32,
    },
    /// Copy audio files (WAV, AIFF, FLAC), and every audio file in folders,
    /// into the samples of the open project. A drive is a folder: `trama
    /// import /media/me/DRIVE`.
    Import {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
    /// The samples of the open project.
    Samples,
    /// Put a sample of the project on a pad of a sampler, the whole of it or
    /// a part: `trama sample drums kicks/808.wav --pad 1`.
    Sample {
        module: String,
        /// A sample of the project, as `trama samples` lists it.
        #[arg(required_unless_present = "clear")]
        file: Option<String>,
        /// The pad, counted from 1 at the bottom-left, along each row and
        /// then up. A melodic sampler takes none.
        #[arg(long)]
        pad: Option<u8>,
        /// Where the part starts, in seconds from the sample's start.
        #[arg(long, conflicts_with = "clear")]
        start: Option<f64>,
        /// Where the part ends, in seconds from the sample's start.
        #[arg(long, conflicts_with = "clear")]
        end: Option<f64>,
        /// Empty the pad.
        #[arg(long, conflicts_with = "file")]
        clear: bool,
    },
    /// Spread a sample of the project over the pads of a sampler, in equal
    /// slices, one per pad.
    Chop {
        module: String,
        file: String,
        /// How many slices: every pad from the first by default.
        #[arg(long)]
        slices: Option<u8>,
        /// The pad of the first slice, from 1.
        #[arg(long)]
        first: Option<u8>,
    },
    /// Copy a looper's clip into the project's samples and put it on a pad
    /// of a sampler: `trama resample loops.clips:1,2 drums --pad 5` takes
    /// scene 1 of track 2.
    Resample {
        /// The clip: looper.clips:scene,track.
        clip: String,
        sampler: String,
        /// The pad, from 1. A melodic sampler takes none.
        #[arg(long)]
        pad: Option<u8>,
    },
    /// List the audio outputs and inputs, MIDI ports and gamepads Trama can
    /// see. It needs no server.
    Doctor,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        None => serve(cli.port, cli.block_size, cli.latency_trim / 1000.0),
        Some(Command::Status) => status(),
        Some(Command::Load { folder, leaving }) => commands::load(&client()?, &folder, &leaving),
        Some(Command::Unload { leaving }) => commands::unload(&client()?, &leaving),
        Some(Command::Save { folder }) => commands::save(&client()?, folder.as_deref()),
        Some(Command::Autosave { state }) => commands::autosave(&client()?, state),
        Some(Command::Add { module }) => commands::add(&client()?, module),
        Some(Command::Remove { name, leaving }) => commands::remove(&client()?, &name, &leaving),
        Some(Command::Rename { name, to }) => commands::rename(&client()?, &name, &to),
        Some(Command::Configure { module, settings }) => {
            commands::configure(&client()?, &module, &settings)
        }
        Some(Command::Devices) => commands::devices(&client()?),
        Some(Command::Use { device }) => commands::use_device(&client()?, device),
        Some(Command::Replace {
            name,
            with,
            leaving,
        }) => commands::replace(&client()?, &name, &with, &leaving),
        Some(Command::Channel { device, channel }) => {
            commands::channel(&client()?, &device, channel)
        }
        Some(Command::Probe { device, channels }) => {
            commands::probe(&client()?, &device, &channels)
        }
        Some(Command::Ports { module }) => commands::ports(&client()?, &module),
        Some(Command::Presets) => commands::presets(&client()?),
        Some(Command::Preset { action }) => commands::preset_action(&client()?, action),
        Some(Command::Connect {
            learn: Some(to),
            map,
            curve,
            no_lights,
            ..
        }) => commands::learn(&client()?, &to, map, curve, no_lights),
        Some(Command::Connect {
            from,
            to,
            map,
            curve,
            no_lights,
            ..
        }) => commands::connect(
            &client()?,
            &from.unwrap_or_default(),
            &to.unwrap_or_default(),
            map,
            curve,
            no_lights,
        ),
        Some(Command::Disconnect {
            from,
            to,
            no_lights,
        }) => commands::disconnect(&client()?, &from, &to, no_lights),
        Some(Command::Connections) => commands::connections(&client()?),
        Some(Command::Press { input }) => commands::press(&client()?, &input),
        Some(Command::Set { input, value }) => commands::set(&client()?, &input, value),
        Some(Command::Import { paths }) => commands::import(&client()?, &paths),
        Some(Command::Samples) => commands::samples(&client()?),
        Some(Command::Sample {
            module,
            file,
            pad,
            start,
            end,
            ..
        }) => commands::sample(&client()?, &module, file.as_deref(), pad, (start, end)),
        Some(Command::Chop {
            module,
            file,
            slices,
            first,
        }) => commands::chop(&client()?, &module, &file, slices, first),
        Some(Command::Resample { clip, sampler, pad }) => {
            commands::resample(&client()?, &clip, &sampler, pad)
        }
        Some(Command::Doctor) => doctor::run(),
    }
}

fn parse_milliseconds(text: &str) -> Result<f64, String> {
    text.parse::<f64>()
        .ok()
        .filter(|ms| ms.is_finite())
        .ok_or_else(|| format!("\"{text}\" is not a number of milliseconds, such as -2.5"))
}

fn serve(port: u16, block_size: Option<u32>, latency_trim: f64) -> anyhow::Result<()> {
    let user_data = UserData::find()?;
    let settings = Settings::load(&user_data.settings()).unwrap_or_else(|reason| {
        eprintln!("settings: {reason}; using the defaults");
        Settings::default()
    });
    let server = Server::start(ServerConfig {
        port,
        user_data,
        hardware: true,
        audio: AudioOptions {
            block_size: block_size.unwrap_or(settings.block_size),
            latency_trim,
        },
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
