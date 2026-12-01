// SPDX-License-Identifier: GPL-3.0-or-later

//! The open project, on a thread of its own: the core, the engine's
//! controller, the sound card and the devices. Every request and every
//! press reaches it as a message, and every change it makes goes to the
//! clients watching, in the order it happened.
//!
//! The project's `gear.yaml` says which devices it uses ([`super::devices`])
//! and which sound card: its output is the engine's clock, so another sound
//! card means another engine, and the project opens again with it. A named
//! output that is not there gives way to the system's default, since
//! without an output nothing plays; a named input that is not there is
//! missing, like any device.
//!
//! What is open lives in a folder: a project's, or the scratch project's
//! in the user data folder. It is written through the disk's thread
//! ([`super::disk`]): `trama.yaml` when what it says changed, and a WAV
//! file for each clip a looper recorded, copied out of the engine. With
//! autosave that happens at most a second after a change, and without it
//! when a client asks; the scratch project always saves itself.
//!
//! Leaving what is open with changes that would be lost is refused until
//! the request says to discard them. Leaving the scratch project empties
//! it.
//!
//! A client that does not keep up is dropped rather than waited for, so
//! no client ever slows the core down.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, select};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot};
use trama_core::{
    Connection, Core, Curve, Direction, Keys, MAIN_CLOCK, Output, Point, PortKind, RowButtons,
    Shape, Zone,
};
use trama_engine::{ClipAudio, ClipChanged, Engine, EngineConfig, EngineController};
use trama_io::audio::{AudioOutput, InputDevice, OutputDevice};
use trama_protocol::{
    Action, Cell, Command, Control, DeviceId, EngineCommand, EngineEvent, Input, ModuleId,
    Notification,
};

use super::AudioOptions;
use super::audio_in::InputReport;
use super::devices::{DeviceEvent, Devices, Happened, Hardware, NoHardware, System};
use super::disk::{Disk, Job, Report};
use super::log;
use crate::api::{
    self, AddRequest, AutosaveRequest, Change, ConnectRequest, Connections, ControlRequest,
    DeviceInfo, DisconnectRequest, Event, LEARN_TIME, LearnRequest, LoadRequest, ModuleInfo,
    PortInfo, Ports, Project, RemoveRequest, ReplaceRequest, SaveRequest, SoundCard, SoundInput,
    Status, UnloadRequest, UsePresetRequest, UseRequest,
};
use crate::project::file::{DEFAULT_BPM, ModuleEntry, ProjectFile, transform};
use crate::project::gear::{AUDIO_IN, AUDIO_OUT, Gear, SystemDevice};
use crate::project::{self, ClipKey, Opened};

/// How often the engine's events are read while a sound card plays.
const ENGINE_POLL: Duration = Duration::from_millis(1);

/// How often the disk's reports are read without a sound card.
const IDLE_POLL: Duration = Duration::from_millis(20);

/// How often what saves itself is saved, and clients told about the
/// project.
const AUTOSAVE_EVERY: Duration = Duration::from_secs(1);

/// How long a save waits for the engine to copy clips out.
const COPY_TIME: Duration = Duration::from_secs(10);

/// How far a stick, a trigger or a pitch bend wheel moves from rest to be
/// learned, so a gamepad lying on the table is not. A knob has no rest and
/// sends nothing unless it is turned, so it is learned as it moves.
const LEARN_MOVE: f32 = 0.5;

/// What the API asks of the project.
pub(super) enum ToProject {
    Status(oneshot::Sender<Status>),
    Control(ControlRequest, Reply<()>),
    /// Send this client a snapshot, then every change.
    Watch(mpsc::Sender<Event>),
    Load(LoadRequest, Reply<()>),
    Unload(UnloadRequest, Reply<()>),
    Save(SaveRequest, Reply<()>),
    Autosave(AutosaveRequest, Reply<()>),
    Add(AddRequest, Reply<()>),
    Remove(RemoveRequest, Reply<Connections>),
    Connect(ConnectRequest, Reply<Connections>),
    Disconnect(DisconnectRequest, Reply<Connections>),
    Connections(oneshot::Sender<Connections>),
    Ports(String, Reply<Ports>),
    Learn(LearnRequest, Reply<Connections>),
    Devices(oneshot::Sender<api::Devices>),
    Use(UseRequest, Reply<()>),
    Replace(ReplaceRequest, Reply<()>),
    /// A module's entry as a preset keeps it.
    Preset(String, Reply<ModuleEntry>),
    /// Give the module of the request the preset's entry.
    UsePreset(UsePresetRequest, ModuleEntry, Reply<()>),
    Quit,
}

pub(super) type Reply<T> = oneshot::Sender<Result<T, Refusal>>;

/// Why a request was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    Bad(String),
    /// It would lose unsaved changes.
    Unsaved(String),
}

fn bad(reason: impl ToString) -> Refusal {
    Refusal::Bad(reason.to_string())
}

/// Serves `inbox` until it says to quit. With `hardware`, the project
/// opens its sound card, as `audio` says, and its devices; without it,
/// nothing plays and every device is missing.
pub(super) fn run(
    hardware: bool,
    audio: AudioOptions,
    scratch: PathBuf,
    disk: Disk,
    inbox: &Receiver<ToProject>,
) {
    let devices = Devices::new(|events| -> Box<dyn System> {
        if hardware {
            Box::new(Hardware::start(events))
        } else {
            Box::new(NoHardware)
        }
    });
    let mut project = OpenProject::start(hardware, audio, scratch, disk, devices);
    project.serve(inbox);
    project.close();
}

struct OpenProject {
    core: Core,
    /// The project's devices as `gear.yaml` says them.
    gear: Gear,
    devices: Devices,
    /// Whether to open the sound card.
    hardware: bool,
    audio_options: AudioOptions,
    engine: Option<EngineController>,
    /// Kept open while the project is; the engine's processor runs on it.
    audio: Option<AudioOutput>,
    sound_card: Option<SoundCard>,
    /// The output and input of `gear.yaml` the sound card was opened for,
    /// and whether each was there.
    card_for: Option<CardFor>,
    /// The round trip of the sound card the engine was last told, in
    /// frames.
    latency: Option<u32>,
    /// While the sound card has an input.
    input_report: Option<InputReport>,
    learning: Option<Learning>,
    /// Controls pressed while a connection was being learned, whose
    /// release is not for the patch either.
    held: Vec<(DeviceId, Control)>,
    /// About the sound card, whatever is open.
    card_warnings: Vec<String>,
    /// About what is open.
    warnings: Vec<String>,
    /// What went wrong the last time something was written.
    disk_warning: Option<String>,
    watchers: Vec<mpsc::Sender<Event>>,
    /// The scratch project's folder.
    scratch: PathBuf,
    /// The open project's folder, or `None` for the scratch project.
    folder: Option<PathBuf>,
    autosave: bool,
    files: Files,
    disk: Disk,
    saving: Saving,
    /// What clients were last told about the project.
    told: Option<Project>,
    next_check: Instant,
}

#[derive(Clone, Debug, PartialEq)]
struct CardFor {
    output: Option<SystemDevice>,
    input: Option<SystemDevice>,
    output_found: bool,
    input_found: bool,
}

/// A connection waiting for a control to move.
struct Learning {
    to: Point,
    shape: Shape,
    request: LearnRequest,
    /// For an input shaped like a grid, the first corner pressed.
    corner: Option<(DeviceId, Control)>,
    until: Instant,
    reply: Reply<Connections>,
}

/// What the open project's folder holds.
#[derive(Default)]
struct Files {
    /// `trama.yaml` as it was last written or read.
    saved: String,
    /// `gear.yaml` as it was last written or read, or `None` when there is
    /// none.
    saved_gear: Option<String>,
    /// The clips with a file in the folder, up to date or not.
    clips: BTreeSet<ClipKey>,
    /// The clips the engine recorded since, with their frames and bars.
    recorded: BTreeMap<ClipKey, (u64, u32)>,
}

/// Writing what is open.
#[derive(Default)]
struct Saving {
    /// A save is wanted, as soon as the clips it needs are copied.
    due: bool,
    /// The clips asked of the engine and not back yet, since when.
    copying: BTreeSet<ClipKey>,
    copying_since: Option<Instant>,
    /// Requests waiting for the next save to be written.
    replies: Vec<Reply<()>>,
    /// Saves on their way to the disk, by the mark that follows them.
    written: Vec<(u64, Vec<Reply<()>>)>,
    /// What went wrong since the last mark.
    failures: Vec<String>,
}

impl OpenProject {
    /// The scratch project as it was left, with its sound card and devices
    /// if `hardware`.
    fn start(
        hardware: bool,
        audio_options: AudioOptions,
        scratch: PathBuf,
        disk: Disk,
        devices: Devices,
    ) -> OpenProject {
        let mut project = OpenProject {
            core: Core::new(DEFAULT_BPM),
            gear: Gear::default(),
            devices,
            hardware,
            audio_options,
            engine: None,
            audio: None,
            sound_card: None,
            card_for: None,
            latency: None,
            input_report: None,
            learning: None,
            held: Vec::new(),
            card_warnings: Vec::new(),
            warnings: Vec::new(),
            disk_warning: None,
            watchers: Vec::new(),
            scratch,
            folder: None,
            autosave: true,
            files: Files::default(),
            disk,
            saving: Saving::default(),
            told: None,
            next_check: Instant::now() + AUTOSAVE_EVERY,
        };
        if !hardware {
            project
                .card_warnings
                .push("no sound card, so nothing plays".into());
        }
        let opened = project.scratch_as_left();
        project.open(None, opened, None);
        project
    }

    /// The scratch project from its folder. One that cannot be read is
    /// moved aside, and the scratch project starts empty.
    fn scratch_as_left(&self) -> Opened {
        if !project::is_project(&self.scratch) {
            return empty();
        }
        match project::open(&self.scratch) {
            Ok(opened) => opened,
            Err(error) => {
                let file = project::file_path(&self.scratch);
                let aside = file.with_extension("yaml.broken");
                let _ = fs::rename(&file, &aside);
                Opened {
                    warnings: vec![format!(
                        "the scratch project could not be read ({error}): it was moved to {} \
                         and the scratch project starts empty",
                        aside.display()
                    )],
                    ..empty()
                }
            }
        }
    }

    fn serve(&mut self, inbox: &Receiver<ToProject>) {
        let adapters = self.devices.events();
        loop {
            let poll = if self.engine.is_some() {
                ENGINE_POLL
            } else {
                IDLE_POLL
            };
            select! {
                recv(inbox) -> message => match message {
                    Ok(ToProject::Quit) | Err(_) => return,
                    Ok(message) => {
                        self.handle(message);
                        self.tell_project();
                    }
                },
                recv(adapters) -> event => {
                    if let Ok(event) = event {
                        self.device_event(event);
                    }
                }
                default(poll) => {}
            }
            self.tick();
        }
    }

    fn handle(&mut self, message: ToProject) {
        match message {
            ToProject::Status(reply) => {
                let _ = reply.send(self.status());
            }
            ToProject::Control(request, reply) => {
                let _ = reply.send(self.control(&request));
            }
            ToProject::Watch(watcher) => self.watch(watcher),
            ToProject::Load(request, reply) => {
                let _ = reply.send(self.load(&request));
            }
            ToProject::Unload(request, reply) => {
                let _ = reply.send(self.unload(&request));
            }
            ToProject::Save(request, reply) => self.save(&request, reply),
            ToProject::Autosave(request, reply) => self.set_autosave(request.on, reply),
            ToProject::Add(request, reply) => {
                let _ = reply.send(self.add(&request));
            }
            ToProject::Remove(request, reply) => {
                let _ = reply.send(self.remove(&request));
            }
            ToProject::Connect(request, reply) => {
                let _ = reply.send(self.connect(&request));
            }
            ToProject::Disconnect(request, reply) => {
                let _ = reply.send(self.disconnect(&request));
            }
            ToProject::Connections(reply) => {
                let _ = reply.send(self.connections());
            }
            ToProject::Ports(module, reply) => {
                let _ = reply.send(self.ports(&module));
            }
            ToProject::Learn(request, reply) => self.learn(request, reply),
            ToProject::Devices(reply) => {
                let devices = api::Devices {
                    devices: self.device_infos(),
                    others: self.devices.others(),
                };
                let _ = reply.send(devices);
            }
            ToProject::Use(request, reply) => {
                let _ = reply.send(self.use_device(&request));
            }
            ToProject::Preset(module, reply) => {
                let _ = reply.send(self.preset(&module));
            }
            ToProject::UsePreset(request, entry, reply) => {
                let _ = reply.send(self.use_preset(&request, &entry));
            }
            ToProject::Replace(request, reply) => {
                let _ = reply.send(self.replace(&request));
            }
            ToProject::Quit => {}
        }
    }

    /// What happens between requests: the engine's events and copies, the
    /// disk's reports, devices that come and go, and saving what saves
    /// itself.
    fn tick(&mut self) {
        self.poll();
        self.tell_latency();
        self.report_input();
        if Instant::now() >= self.next_check {
            self.next_check = Instant::now() + AUTOSAVE_EVERY;
            let happened = self.devices.rescan();
            for happened in happened {
                self.happened(happened);
            }
            if self.saves_itself() {
                self.saving.due = true;
            }
            self.tell_project();
        }
        if let Some(learning) = &self.learning {
            if learning.reply.is_closed() || Instant::now() >= learning.until {
                if let Some(learning) = self.learning.take() {
                    log("learning", "nothing was connected");
                    let _ = learning.reply.send(Err(bad(format!(
                        "nothing moved in {} seconds",
                        LEARN_TIME.as_secs()
                    ))));
                }
            }
        }
        self.save_step();
    }

    /// Tells the engine the sound card's round trip, plus the trim, when it
    /// moves by a millisecond or more, so loops line up with what was
    /// heard.
    fn tell_latency(&mut self) {
        let (Some(audio), Some(engine), Some(card)) =
            (&self.audio, self.engine.as_mut(), &self.sound_card)
        else {
            return;
        };
        let Some(round_trip) = audio.input_stats().and_then(|stats| stats.round_trip) else {
            return;
        };
        let rate = f64::from(card.sample_rate);
        let seconds = (round_trip.as_secs_f64() + self.audio_options.latency_trim).max(0.0);
        let frames = (seconds * rate).round() as u32;
        let millisecond = (rate / 1000.0) as u32;
        if self
            .latency
            .is_some_and(|sent| sent.abs_diff(frames) < millisecond)
        {
            return;
        }
        if engine.send(EngineCommand::SetLatency { frames }).is_ok() {
            if self.latency.is_none() {
                log(
                    "audio in",
                    format!(
                        "{:.1} ms from output to input; loops are recorded that much later",
                        seconds * 1000.0
                    ),
                );
            }
            self.latency = Some(frames);
        }
    }

    /// Logs what the input's counts say, at most once a second.
    fn report_input(&mut self) {
        let (Some(audio), Some(report)) = (&self.audio, &mut self.input_report) else {
            return;
        };
        let Some(stats) = audio.input_stats() else {
            return;
        };
        for line in report.check(stats, Instant::now()) {
            log(AUDIO_IN, line);
        }
    }

    fn poll(&mut self) {
        while let Some(event) = self.engine.as_mut().and_then(EngineController::next_event) {
            self.engine_event(event);
        }
        while let Some(copy) = self.engine.as_mut().and_then(EngineController::next_copy) {
            self.copied(copy);
        }
        while let Ok(report) = self.disk.reports.try_recv() {
            self.disk_report(report);
        }
    }

    /// Writes what has changed and waits until it is on disk, before what
    /// is open closes.
    fn flush(&mut self) {
        self.saving.due = true;
        let deadline = Instant::now() + COPY_TIME;
        while self.saving.due && Instant::now() < deadline {
            self.poll();
            self.save_step();
            thread::sleep(ENGINE_POLL);
        }
        let mark = self.disk.mark();
        while let Ok(report) = self.disk.reports.recv_timeout(COPY_TIME) {
            let done = matches!(report, Report::Done(m) if m == mark);
            self.disk_report(report);
            if done {
                break;
            }
        }
    }

    /// Writes what is open, once the engine has copied out the clips it
    /// recorded since the last save.
    fn save_step(&mut self) {
        if !self.saving.due {
            return;
        }
        let listed = self.listed_clips();
        self.files.recorded.retain(|key, _| listed.contains(key));
        if let Some(engine) = &mut self.engine {
            for (&key, &(frames, bars)) in &self.files.recorded {
                if self.saving.copying.contains(&key) {
                    continue;
                }
                let Some(node) = self.core.node(key.0) else {
                    continue;
                };
                match engine.copy_clip(node, key.1, key.2, frames, bars) {
                    Ok(()) => {
                        self.saving.copying.insert(key);
                        self.saving.copying_since.get_or_insert_with(Instant::now);
                    }
                    Err(error) => log("engine", error),
                }
            }
        }
        if !self.saving.copying.is_empty() {
            let late = self
                .saving
                .copying_since
                .is_some_and(|since| since.elapsed() > COPY_TIME);
            if !late {
                return;
            }
            log(
                "engine",
                "clips were not copied in time, so they stay unsaved",
            );
            self.saving.copying.clear();
        }
        self.saving.copying_since = None;

        let place = self.place().to_path_buf();
        let text = self.describe();
        let gear = self.gear.to_yaml();
        // `gear.yaml` goes with a `trama.yaml`, or the folder is no project.
        if text != self.files.saved || gear != self.files.saved_gear {
            self.disk.send(Job::Text {
                path: project::file_path(&place),
                text: text.clone(),
            });
            self.files.saved = text;
        }
        if gear != self.files.saved_gear {
            let path = project::gear_path(&place);
            self.disk.send(match &gear {
                Some(text) => Job::Text {
                    path,
                    text: text.clone(),
                },
                None => Job::Delete(path),
            });
            self.files.saved_gear = gear;
        }
        let gone: Vec<ClipKey> = self.files.clips.difference(&listed).copied().collect();
        for key in gone {
            self.disk.send(Job::Remove(project::clip_path(&place, key)));
            self.files.clips.remove(&key);
        }
        self.saving.due = false;
        let replies = std::mem::take(&mut self.saving.replies);
        let mark = self.disk.mark();
        self.saving.written.push((mark, replies));
    }

    /// The clips the loopers say hold a recording.
    fn listed_clips(&self) -> BTreeSet<ClipKey> {
        let mut clips = BTreeSet::new();
        for id in self.core.modules() {
            if let Some(trama_core::ModuleState::Looper(state)) = self.core.module_state(id) {
                clips.extend(state.clips.iter().map(|c| (id, c.track, c.scene)));
            }
        }
        clips
    }

    fn engine_event(&mut self, event: EngineEvent) {
        if let EngineEvent::Clip {
            node,
            track,
            scene,
            frames,
            bars,
        } = event
        {
            if let Some(looper) = self.core.module_of(node) {
                let key = (looper, track, scene);
                if frames > 0 {
                    self.files.recorded.insert(key, (frames, bars));
                } else {
                    self.files.recorded.remove(&key);
                }
            }
        }
        let out = self.core.handle_engine_event(event);
        self.dispatch(out);
    }

    /// A clip the engine copied out, to write if it is still the one asked
    /// for.
    fn copied(&mut self, copy: Result<ClipAudio, ClipChanged>) {
        let (node, track, scene) = match &copy {
            Ok(audio) => (audio.node, audio.track, audio.scene),
            Err(changed) => (changed.node, changed.track, changed.scene),
        };
        let Some(looper) = self.core.module_of(node) else {
            return;
        };
        let key = (looper, track, scene);
        if !self.saving.copying.remove(&key) {
            return;
        }
        let Ok(audio) = copy else {
            return;
        };
        if self.files.recorded.get(&key) == Some(&(audio.frames(), audio.bars)) {
            self.files.recorded.remove(&key);
            self.files.clips.insert(key);
            self.disk.send(Job::Clip {
                path: project::clip_path(self.place(), key),
                audio,
            });
        }
    }

    fn disk_report(&mut self, report: Report) {
        match report {
            Report::Failed(error) => {
                log("disk", &error);
                self.saving.failures.push(error);
            }
            Report::Done(mark) => {
                let Some(index) = self.saving.written.iter().position(|(m, _)| *m == mark) else {
                    return;
                };
                let (_, replies) = self.saving.written.remove(index);
                let failures = std::mem::take(&mut self.saving.failures);
                let result = if failures.is_empty() {
                    self.disk_warning = None;
                    Ok(())
                } else {
                    let reason = failures.join("; ");
                    self.disk_warning = Some(format!("saving failed: {reason}"));
                    Err(bad(reason))
                };
                if !replies.is_empty() && result.is_ok() {
                    log("project", format!("saved in {}", self.place().display()));
                }
                for reply in replies {
                    let _ = reply.send(result.clone());
                }
            }
        }
    }

    /// Stops the transport, silences and darkens everything, then closes
    /// the sound card and lets every client go. What saves itself is saved
    /// first.
    fn close(mut self) {
        if self.saves_itself() {
            self.flush();
        }
        let out = self.core.shutdown();
        self.dispatch(out);
        self.close_sound_card();
        self.devices.close();
        self.disk.finish();
    }

    /// Closes the sound card, and with it the engine, once the engine has
    /// had a few blocks to stop the clocks and release the last notes.
    fn close_sound_card(&mut self) {
        if self.audio.is_some() {
            thread::sleep(Duration::from_millis(100));
        }
        drop(self.audio.take());
        self.engine = None;
        self.sound_card = None;
        self.latency = None;
        self.input_report = None;
    }

    /// Where what is open lives.
    fn place(&self) -> &Path {
        self.folder.as_deref().unwrap_or(&self.scratch)
    }

    fn saves_itself(&self) -> bool {
        self.folder.is_none() || self.autosave
    }

    /// `trama.yaml` for what is open.
    fn describe(&self) -> String {
        ProjectFile::describe(&self.core, self.saves_itself()).to_yaml()
    }

    /// Whether what is open differs from what is saved; for the scratch
    /// project, whether it is not empty.
    fn unsaved(&self) -> bool {
        match self.folder {
            None => self.describe() != empty_scratch() || !self.gear.is_empty(),
            Some(_) => {
                let listed = self.listed_clips();
                self.describe() != self.files.saved
                    || self.gear.to_yaml() != self.files.saved_gear
                    || self.files.recorded.keys().any(|key| listed.contains(key))
            }
        }
    }

    /// Whether leaving what is open would lose something. What saves
    /// itself is saved on the way out, except the scratch project, which
    /// is emptied.
    fn would_lose(&self) -> bool {
        match self.folder {
            None => self.unsaved(),
            Some(_) => !self.autosave && self.unsaved(),
        }
    }

    fn project_status(&self) -> Project {
        Project {
            folder: self.folder.as_ref().map(|f| f.display().to_string()),
            unsaved: self.unsaved(),
            autosave: self.saves_itself(),
        }
    }

    /// Tells clients about the project if that changed.
    fn tell_project(&mut self) {
        let project = self.project_status();
        if self.told.as_ref() != Some(&project) {
            self.told = Some(project.clone());
            self.tell_watchers(Event::Change(Change::Project(project)));
        }
    }

    fn status(&self) -> Status {
        let mut warnings = self.card_warnings.clone();
        warnings.extend(self.warnings.iter().cloned());
        let devices = self.device_infos();
        warnings.extend(missing(&devices));
        warnings.extend(self.disk_warning.iter().cloned());
        Status {
            version: env!("CARGO_PKG_VERSION").into(),
            project: self.project_status(),
            sound_card: self.sound_card.clone(),
            modules: self
                .core
                .modules()
                .filter_map(|id| self.module_info(id))
                .collect(),
            devices,
            connections: self.connection_texts(self.core.connections()),
            state: self
                .core
                .state()
                .into_iter()
                .filter_map(Change::from_notification)
                .collect(),
            warnings,
        }
    }

    /// The project's devices, the sound card's sides included.
    fn device_infos(&self) -> Vec<DeviceInfo> {
        let mut infos = self.devices.infos();
        let card = self.card_for.as_ref();
        let sides = [
            (
                AUDIO_OUT,
                self.gear.output(),
                card.is_some_and(|c| c.output_found),
            ),
            (
                AUDIO_IN,
                self.gear.input(),
                card.is_some_and(|c| c.input_found),
            ),
        ];
        for (name, wanted, found) in sides {
            let (Some(_), Some(entry)) = (wanted, self.gear.get(name)) else {
                continue;
            };
            let connected = match (found, &self.sound_card) {
                (false, _) | (_, None) => None,
                (true, Some(card)) if name == AUDIO_OUT => Some(card.name.clone()),
                (true, Some(card)) => card.input.as_ref().map(|input| input.name.clone()),
            };
            infos.push(DeviceInfo {
                name: name.into(),
                kind: entry.kind_name().into(),
                looks_for: entry.to_string(),
                connected,
            });
        }
        infos
    }

    fn module_info(&self, id: ModuleId) -> Option<ModuleInfo> {
        Some(ModuleInfo {
            name: id.to_string(),
            kind: self.core.module_state(id)?.kind().into(),
        })
    }

    fn connection_texts(&self, connections: &[Connection]) -> Vec<String> {
        connections.iter().map(Connection::to_string).collect()
    }

    fn control(&mut self, request: &ControlRequest) -> Result<(), Refusal> {
        let command = self.command(request).map_err(Refusal::Bad)?;
        let out = self.core.handle_command(command);
        self.dispatch(out);
        Ok(())
    }

    /// The command `request` asks for, if a module has that input and the
    /// action fits it.
    fn command(&self, request: &ControlRequest) -> Result<Command, String> {
        let ControlRequest {
            module,
            input,
            cell,
            note,
            action,
        } = request;
        let id = module_id(module)?;
        let ports = self
            .core
            .ports(id)
            .ok_or_else(|| format!("there is no module {id}"))?;
        let port = ports
            .iter()
            .find(|p| {
                p.name == input && p.direction == Direction::Input && p.kind == PortKind::Control
            })
            .ok_or_else(|| format!("module {id} has no control input \"{input}\""))?;
        let cell = match (port.shape, cell, note) {
            (Shape::One, None, None) => None,
            (Shape::One, Some(_), _) => {
                return Err(format!(
                    "input \"{input}\" of {id} is one control: it takes no cell"
                ));
            }
            (Shape::One, None, Some(_)) => {
                return Err(format!(
                    "input \"{input}\" of {id} is one control: it takes no note"
                ));
            }
            (Shape::Grid { rows, columns }, Some(cell), None)
                if (1..=rows).contains(&cell.row) && (1..=columns).contains(&cell.column) =>
            {
                Some(Cell {
                    row: cell.row - 1,
                    column: cell.column - 1,
                })
            }
            (Shape::Grid { rows, columns }, _, _) => {
                return Err(format!(
                    "input \"{input}\" of {id} is a grid of {rows} rows and {columns} columns: \
                     it takes a cell inside it, counted from 1"
                ));
            }
            (Shape::Keyboard, None, Some(note)) if *note <= 127 => Some(Cell {
                row: 0,
                column: *note,
            }),
            (Shape::Keyboard, _, _) => {
                return Err(format!(
                    "input \"{input}\" of {id} is a keyboard: it takes a MIDI note, 0 to 127"
                ));
            }
        };
        let action = match *action {
            api::Action::Press { velocity } if (0.0..=1.0).contains(&velocity) => {
                Action::Press { velocity }
            }
            api::Action::Press { .. } => return Err("a velocity goes from 0.0 to 1.0".into()),
            api::Action::Release => Action::Release,
            api::Action::Move { value } => Action::Move { value },
        };
        Ok(Command {
            module: id,
            input: port.name,
            cell,
            action,
        })
    }

    fn watch(&mut self, watcher: mpsc::Sender<Event>) {
        if watcher.try_send(Event::Snapshot(self.status())).is_ok() {
            self.watchers.push(watcher);
        }
    }

    fn load(&mut self, request: &LoadRequest) -> Result<(), Refusal> {
        let folder = existing_folder(&request.folder)?;
        let opened = project::open(&folder).map_err(Refusal::Bad)?;
        self.leave(request.discard)?;
        self.open(Some(folder), opened, None);
        Ok(())
    }

    fn unload(&mut self, request: &UnloadRequest) -> Result<(), Refusal> {
        if self.folder.is_none() {
            return Ok(());
        }
        self.leave(request.discard)?;
        self.open(None, empty(), None);
        log("project", "the scratch project");
        Ok(())
    }

    /// Before something else opens: refuses if that would lose changes and
    /// `discard` does not say to. Saves what saves itself, and empties the
    /// scratch project.
    fn leave(&mut self, discard: bool) -> Result<(), Refusal> {
        if !discard && self.would_lose() {
            return Err(Refusal::Unsaved(match &self.folder {
                Some(folder) => format!("{} has unsaved changes", folder.display()),
                None => "the scratch project has changes".into(),
            }));
        }
        match self.folder {
            Some(_) if self.autosave => self.flush(),
            Some(_) => {}
            None => {
                self.disk.send(Job::Clear(self.scratch.clone()));
                self.flush_disk();
            }
        }
        Ok(())
    }

    /// Waits until the disk has done everything sent to it.
    fn flush_disk(&mut self) {
        let mark = self.disk.mark();
        while let Ok(report) = self.disk.reports.recv_timeout(COPY_TIME) {
            let done = matches!(report, Report::Done(m) if m == mark);
            self.disk_report(report);
            if done {
                break;
            }
        }
    }

    /// Stops what is open and opens `opened` in its place, in `folder` or
    /// as the scratch project, with the devices of `gear`, or of what
    /// `opened` read without one.
    fn open(&mut self, folder: Option<PathBuf>, opened: Opened, gear: Option<Gear>) {
        let out = self.core.shutdown();
        self.dispatch(out);
        if let Some(learning) = self.learning.take() {
            let _ = learning
                .reply
                .send(Err(bad("another project opened before anything moved")));
        }
        let Opened {
            mut core,
            gear: saved_gear,
            autosave,
            clips,
            mut warnings,
        } = opened;
        let gear = gear.unwrap_or_else(|| saved_gear.clone());
        for (id, entry) in gear.devices() {
            if let Some(kind) = entry.kind() {
                if let Err(error) = core.add_device(id, kind) {
                    warnings.push(format!("device {id}: {error}"));
                }
            }
        }
        self.open_sound_card(&gear);
        let on_disk: BTreeSet<ClipKey> = clips.iter().map(|(key, _)| *key).collect();
        let patch = core.take_engine_patch();
        if let (Some(engine), Some(patch)) = (self.engine.as_mut(), patch) {
            let audio = clips.into_iter().map(|(_, audio)| audio).collect();
            match engine.set_patch_with_clips(&patch, audio) {
                Ok(refused) => {
                    for clip in refused {
                        warnings.push(format!(
                            "clip {} of track {} of {} does not fit in the looper's memory, so \
                             it does not play; its file is kept",
                            clip.scene + 1,
                            clip.track + 1,
                            core.module_of(clip.node)
                                .map_or_else(String::new, |id| id.to_string())
                        ));
                    }
                }
                Err(error) => log("engine", error),
            }
        }
        self.core = core;
        self.gear = gear;
        for device in self.devices.set(&self.gear) {
            log("device", self.device_line(device));
        }
        self.folder = folder;
        self.autosave = autosave;
        self.warnings = warnings;
        for reply in self.saving.replies.drain(..) {
            let _ = reply.send(Err(bad("another project opened before this one was saved")));
        }
        self.saving = Saving {
            written: std::mem::take(&mut self.saving.written),
            ..Saving::default()
        };
        self.files = Files {
            saved: self.describe(),
            saved_gear: saved_gear.to_yaml(),
            clips: on_disk,
            recorded: BTreeMap::new(),
        };
        let out = self.core.start();
        self.dispatch(out);
        if let Some(folder) = &self.folder {
            log("project", format!("opened {}", folder.display()));
        }
        for warning in self.warnings.iter().chain(&missing(&self.device_infos())) {
            log("warning", warning);
        }
        let status = self.status();
        self.told = Some(status.project.clone());
        self.tell_watchers(Event::Snapshot(status));
    }

    fn save(&mut self, request: &SaveRequest, reply: Reply<()>) {
        if let Some(folder) = &request.folder {
            if let Err(refusal) = self.move_to(folder) {
                let _ = reply.send(Err(refusal));
                return;
            }
        } else if self.folder.is_none() {
            let _ = reply.send(Err(bad(
                "the scratch project is saved as a project in a folder: trama save <folder>",
            )));
            return;
        }
        self.saving.due = true;
        self.saving.replies.push(reply);
    }

    /// Makes `folder` the open project's folder, with copies of the clips
    /// already saved. Saving the scratch project there empties it.
    fn move_to(&mut self, folder: &str) -> Result<(), Refusal> {
        let folder = absolute(folder)?;
        if let (Some(open), Ok(named)) = (&self.folder, fs::canonicalize(&folder)) {
            if *open == named {
                return Ok(());
            }
        }
        if project::is_project(&folder) {
            return Err(bad(format!(
                "{} holds another project; choose another folder",
                folder.display()
            )));
        }
        fs::create_dir_all(&folder)
            .map_err(|error| bad(format!("creating {}: {error}", folder.display())))?;
        let folder = fs::canonicalize(&folder).map_err(bad)?;
        let from = self.place().to_path_buf();
        for &key in &self.files.clips {
            self.disk.send(Job::Copy {
                from: project::clip_path(&from, key),
                to: project::clip_path(&folder, key),
            });
        }
        if self.folder.is_none() {
            self.disk.send(Job::Clear(self.scratch.clone()));
        }
        log("project", format!("now in {}", folder.display()));
        self.folder = Some(folder);
        self.files.saved = String::new();
        // Whatever `gear.yaml` the folder has is not this project's.
        self.files.saved_gear = Some(String::new());
        Ok(())
    }

    fn set_autosave(&mut self, on: bool, reply: Reply<()>) {
        if self.folder.is_none() {
            let _ = reply.send(Err(bad("the scratch project always saves itself")));
            return;
        }
        if on == self.autosave {
            let _ = reply.send(Ok(()));
            return;
        }
        self.autosave = on;
        self.saving.due = true;
        self.saving.replies.push(reply);
    }

    fn add(&mut self, request: &AddRequest) -> Result<(), Refusal> {
        let id = module_id(&request.name).map_err(Refusal::Bad)?;
        if matches!(request.module, ModuleEntry::Clock(_)) {
            return Err(bad("a project has one clock, its main clock"));
        }
        let state = request
            .module
            .state()
            .map_err(|reason| bad(format!("{id}: {reason}")))?;
        let out = self.core.restore_module(id, state).map_err(bad)?;
        self.dispatch(out);
        if let Some(info) = self.module_info(id) {
            log("module", format!("{} ({}) added", info.name, info.kind));
            self.tell_watchers(Event::Change(Change::ModuleAdded(info)));
        }
        for notification in self.core.state() {
            if notification_module(&notification) == Some(id) {
                if let Some(change) = Change::from_notification(notification) {
                    self.tell_watchers(Event::Change(change));
                }
            }
        }
        Ok(())
    }

    /// Module `name`'s entry, as a preset keeps it: without the
    /// recordings a looper holds, which belong to the project.
    fn preset(&self, name: &str) -> Result<ModuleEntry, Refusal> {
        let id = module_id(name).map_err(Refusal::Bad)?;
        if id == MAIN_CLOCK {
            return Err(bad(
                "the main clock keeps no preset: its tempo is set with its tempo input",
            ));
        }
        let state = self
            .core
            .module_state(id)
            .ok_or_else(|| bad(format!("there is no module called {id}")))?;
        let mut entry = ModuleEntry::from(&state);
        if let ModuleEntry::Looper(looper) = &mut entry {
            looper.clips.clear();
        }
        Ok(entry)
    }

    fn use_preset(
        &mut self,
        request: &UsePresetRequest,
        entry: &ModuleEntry,
    ) -> Result<(), Refusal> {
        let id = module_id(&request.module).map_err(Refusal::Bad)?;
        let state = entry
            .state()
            .map_err(|reason| bad(format!("preset {}: {reason}", request.preset)))?;
        let out = self.core.use_preset(id, &state).map_err(bad)?;
        self.dispatch(out);
        log("module", format!("{id} plays preset {}", request.preset));
        Ok(())
    }

    fn remove(&mut self, request: &RemoveRequest) -> Result<Connections, Refusal> {
        if self.gear.get(&request.name).is_some() {
            return self.remove_device(request);
        }
        let id = module_id(&request.name).map_err(Refusal::Bad)?;
        let before = self.core.connections().to_vec();
        let out = self.core.remove_module(id).map_err(bad)?;
        self.dispatch(out);
        let gone: Vec<Connection> = before
            .into_iter()
            .filter(|c| !self.core.connections().contains(c))
            .collect();
        log("module", format!("{id} removed"));
        self.tell_watchers(Event::Change(Change::ModuleRemoved {
            name: id.to_string(),
        }));
        Ok(self.told_disconnected(&gone))
    }

    fn connect(&mut self, request: &ConnectRequest) -> Result<Connections, Refusal> {
        let from = self.core.point(&request.from).map_err(bad)?;
        let to = self.core.point(&request.to).map_err(bad)?;
        let connection = with_transform(
            Connection::new(from, to),
            request.map.as_deref(),
            request.curve.as_deref(),
        )?;
        self.make(connection, request.lights)
    }

    /// Connects `connection`, and, if `lights`, the light back to the
    /// controls it takes presses from. Answers the connections made.
    fn make(&mut self, connection: Connection, lights: bool) -> Result<Connections, Refusal> {
        let back = if lights {
            self.core.light_back(&connection)
        } else {
            None
        };
        let out = self.core.connect(connection).map_err(bad)?;
        self.dispatch(out);
        let mut made = vec![connection];
        if let Some(back) = back {
            if !self.core.connections().contains(&back) {
                match self.core.connect(back) {
                    Ok(out) => {
                        self.dispatch(out);
                        made.push(back);
                    }
                    Err(error) => {
                        if let Ok(out) = self.core.disconnect(&connection.from, &connection.to) {
                            self.dispatch(out);
                        }
                        return Err(bad(format!(
                            "{error}: connect without the light (--no-lights) to leave it as it is"
                        )));
                    }
                }
            }
        }
        let texts = self.connection_texts(&made);
        for text in &texts {
            log("connected", text);
            self.tell_watchers(Event::Change(Change::Connected {
                connection: text.clone(),
            }));
        }
        Ok(Connections { connections: texts })
    }

    fn disconnect(&mut self, request: &DisconnectRequest) -> Result<Connections, Refusal> {
        let from = self.core.point(&request.from).map_err(bad)?;
        let to = self.core.point(&request.to).map_err(bad)?;
        let index = self
            .core
            .connections()
            .iter()
            .position(|c| c.from == from && c.to == to)
            .ok_or_else(|| bad("they are not connected"))?;
        let connection = self.core.connections()[index];
        let mut gone = vec![connection];
        if request.lights {
            if let Some(back) = self.core.light_back(&connection) {
                if self.core.connections().contains(&back) {
                    gone.push(back);
                }
            }
        }
        for cable in &gone {
            let out = self.core.disconnect(&cable.from, &cable.to).map_err(bad)?;
            self.dispatch(out);
        }
        Ok(self.told_disconnected(&gone))
    }

    /// Takes device `request.name` out of the project, with its
    /// connections.
    fn remove_device(&mut self, request: &RemoveRequest) -> Result<Connections, Refusal> {
        let name = request.name.as_str();
        let Some(id) = DeviceId::new(name).filter(|_| name != AUDIO_OUT && name != AUDIO_IN) else {
            let mut gear = self.gear.clone();
            gear.remove(name);
            self.change_card(gear, request.discard)?;
            log("removed", name);
            return Ok(Connections::default());
        };
        let before = self.core.connections().to_vec();
        let out = self.core.remove_device(id).map_err(bad)?;
        self.dispatch(out);
        self.devices.remove(id);
        self.gear.remove(name);
        let gone: Vec<Connection> = before
            .into_iter()
            .filter(|c| !self.core.connections().contains(c))
            .collect();
        log("removed", name);
        self.tell_watchers(Event::Change(Change::DeviceRemoved { name: name.into() }));
        Ok(self.told_disconnected(&gone))
    }

    /// Adds a device to the project, and connects it if it is there.
    fn use_device(&mut self, request: &UseRequest) -> Result<(), Refusal> {
        let name = request.name.as_str();
        if self.gear.get(name).is_some() {
            return Err(bad(format!(
                "{name} is a device of the project already: `trama replace` uses another in its \
                 place, `trama remove` takes it out"
            )));
        }
        let mut gear = self.gear.clone();
        gear.set(name, request.device.clone())
            .map_err(|reason| bad(format!("{name}: {reason}")))?;
        let (Some(kind), Some(id)) = (request.device.kind(), DeviceId::new(name)) else {
            self.change_card(gear, request.discard)?;
            log("added", name);
            return Ok(());
        };
        self.core.add_device(id, kind).map_err(bad)?;
        self.gear = gear;
        self.devices.set_device(id, request.device.clone());
        log("added", self.device_line(id));
        self.tell_device(id);
        Ok(())
    }

    /// Uses, as device `request.name`, the one the system calls
    /// `request.with`, of the same kind. The connections stay as they are.
    fn replace(&mut self, request: &ReplaceRequest) -> Result<(), Refusal> {
        let name = request.name.as_str();
        let entry = self
            .gear
            .get(name)
            .ok_or_else(|| bad(format!("the project has no device called {name}")))?
            .found_as(&request.with);
        let id = DeviceId::new(name);
        if !self.devices.is_there(&entry, id) {
            return Err(bad(format!(
                "no {} here is called {:?}, or it is in use: `trama devices` lists what is here",
                entry.kind_name(),
                request.with
            )));
        }
        let mut gear = self.gear.clone();
        gear.set(name, entry.clone()).map_err(bad)?;
        match (entry.kind(), id) {
            (Some(_), Some(id)) => {
                self.gear = gear;
                if self.devices.set_device(id, entry) {
                    let out = self.core.show_again(id);
                    self.dispatch(out);
                }
                log("replaced", self.device_line(id));
                self.tell_device(id);
                Ok(())
            }
            _ => {
                self.change_card(gear, request.discard)?;
                log("replaced", name);
                Ok(())
            }
        }
    }

    /// Opens what is open again with the sound card `gear` names: another
    /// sound card is another engine. What saves itself is saved first; the
    /// unsaved changes of what does not are refused, unless `discard`.
    fn change_card(&mut self, gear: Gear, discard: bool) -> Result<(), Refusal> {
        if !discard && !self.saves_itself() && self.unsaved() {
            return Err(Refusal::Unsaved(format!(
                "{} has unsaved changes, and another sound card opens it again",
                self.place().display()
            )));
        }
        if self.saves_itself() {
            self.flush();
        }
        let place = self.place().to_path_buf();
        let opened = if project::is_project(&place) {
            project::open(&place).map_err(Refusal::Bad)?
        } else {
            empty()
        };
        let folder = self.folder.clone();
        self.open(folder, opened, Some(gear));
        Ok(())
    }

    /// Waits for a control to move, to connect it as `request` says.
    fn learn(&mut self, request: LearnRequest, reply: Reply<Connections>) {
        if self.learning.is_some() {
            let _ = reply.send(Err(bad(
                "another client is learning a connection; try again once it is done",
            )));
            return;
        }
        match self.learnable(&request) {
            Ok((to, shape)) => {
                let what = match shape {
                    Shape::One => "move a control",
                    Shape::Grid { .. } => {
                        "press two pads at opposite corners, or the first and last keys"
                    }
                    Shape::Keyboard => "press a key",
                };
                log("learning", format!("{what} to connect it to {to}"));
                self.learning = Some(Learning {
                    to,
                    shape,
                    request,
                    corner: None,
                    until: Instant::now() + LEARN_TIME,
                    reply,
                });
            }
            Err(refusal) => {
                let _ = reply.send(Err(refusal));
            }
        }
    }

    /// The control input `request` learns a connection to, and its shape.
    fn learnable(&self, request: &LearnRequest) -> Result<(Point, Shape), Refusal> {
        let to = self.core.point(&request.to).map_err(bad)?;
        let Point::Module { module, port } = to else {
            return Err(bad(format!("{to} is not an input of a module")));
        };
        let shape = self
            .core
            .ports(module)
            .and_then(|ports| {
                ports.iter().find(|p| {
                    p.name == port && p.direction == Direction::Input && p.kind == PortKind::Control
                })
            })
            .map(|p| p.shape)
            .ok_or_else(|| bad(format!("module {module} has no control input \"{port}\"")))?;
        // A map that cannot work says so now, not once something moves.
        with_transform(
            Connection::new(to, to),
            request.map.as_deref(),
            request.curve.as_deref(),
        )?;
        Ok((to, shape))
    }

    /// A control of a device moved.
    fn input(&mut self, input: Input) {
        let held = self
            .held
            .iter()
            .position(|&(device, control)| device == input.device && control == input.control);
        if let (Some(index), Action::Release) = (held, input.action) {
            self.held.remove(index);
            return;
        }
        if self.learning.is_some() {
            self.learned(input);
            return;
        }
        let out = self.core.handle_input(&input);
        self.dispatch(out);
    }

    /// A control moved while a connection is being learned: it never
    /// reaches the patch, and it is the connection if it is what the input
    /// takes.
    fn learned(&mut self, input: Input) {
        let moved = match input.action {
            Action::Press { .. } => {
                self.held.push((input.device, input.control));
                true
            }
            Action::Move { value } => {
                matches!(input.control, Control::Knob { .. }) || value.abs() >= LEARN_MOVE
            }
            Action::Release => false,
        };
        let Some(learning) = self.learning.as_mut() else {
            return;
        };
        if !moved {
            return;
        }
        let from = match learning.shape {
            Shape::One => Point::control(input.device, input.control),
            Shape::Keyboard => match input.control {
                Control::Key { channel, .. } => Point::Keys {
                    device: input.device,
                    keys: Keys::all(channel),
                },
                _ => return,
            },
            Shape::Grid { .. } => {
                let corner = (input.device, input.control);
                match learning.corner.and_then(|first| span(first, corner)) {
                    Some(span) => span,
                    None => {
                        if matches!(
                            input.control,
                            Control::Pad { .. } | Control::RowButton { .. } | Control::Key { .. }
                        ) {
                            learning.corner = Some(corner);
                            log("learning", "now the one at the opposite corner");
                        }
                        return;
                    }
                }
            }
        };
        let Some(learning) = self.learning.take() else {
            return;
        };
        let request = &learning.request;
        let made = with_transform(
            Connection::new(from, learning.to),
            request.map.as_deref(),
            request.curve.as_deref(),
        )
        .and_then(|connection| self.make(connection, request.lights));
        let _ = learning.reply.send(made);
    }

    fn device_event(&mut self, event: DeviceEvent) {
        for happened in self.devices.event(event) {
            self.happened(happened);
        }
    }

    fn happened(&mut self, happened: Happened) {
        match happened {
            Happened::Input(input) => self.input(input),
            Happened::Connected(id) => {
                log("device", self.device_line(id));
                let out = self.core.show_again(id);
                self.dispatch(out);
                self.tell_device(id);
            }
            Happened::Missing(id) => {
                log("device", self.device_line(id));
                self.tell_device(id);
            }
        }
    }

    fn tell_device(&mut self, id: DeviceId) {
        if let Some(info) = self.devices.info(id) {
            self.tell_watchers(Event::Change(Change::Device(info)));
        }
    }

    /// Device `id` and how it is, for the log.
    fn device_line(&self, id: DeviceId) -> String {
        match self.devices.info(id) {
            Some(DeviceInfo {
                name,
                kind,
                connected: Some(found),
                ..
            }) => format!("{name} ({kind}), connected: {found}"),
            Some(DeviceInfo {
                name,
                kind,
                looks_for,
                connected: None,
            }) => format!("{name} ({kind}), missing: {looks_for}"),
            None => id.to_string(),
        }
    }

    /// Opens the sound card `gear` names, and an engine on it, unless it
    /// is open already with everything it names.
    fn open_sound_card(&mut self, gear: &Gear) {
        if !self.hardware {
            return;
        }
        let output = gear.output().cloned();
        let input = gear.input().cloned();
        let open = self.card_for.as_ref().is_some_and(|c| {
            c.output == output
                && c.input == input
                && (c.output.is_none() || c.output_found)
                && (c.input.is_none() || c.input_found)
        });
        if open && self.engine.is_some() {
            return;
        }
        self.close_sound_card();
        self.card_warnings.clear();
        let mut card_for = CardFor {
            output: output.clone(),
            input: input.clone(),
            output_found: false,
            input_found: false,
        };
        let named = output.as_ref().and_then(|o| o.device.as_deref());
        let device = match OutputDevice::find(named) {
            Ok(device) => {
                card_for.output_found = output.is_some();
                Ok(device)
            }
            Err(error) if output.is_some() => {
                self.card_warnings.push(format!(
                    "{AUDIO_OUT} is missing ({error}), so Trama plays through the system's default"
                ));
                OutputDevice::find(None)
            }
            Err(error) => Err(error),
        };
        self.card_for = Some(card_for);
        let mut device = match device {
            Ok(device) => device,
            Err(error) => {
                self.card_warnings
                    .push(format!("no sound card ({error}), so nothing plays"));
                return;
            }
        };
        if let Some(frames) = self.audio_options.block_size {
            device.set_block_size(frames);
        }
        let input_device = input.as_ref().and_then(|wanted| {
            match InputDevice::find(wanted.device.as_deref(), &device) {
                Ok(found) => Some(found),
                Err(error) => {
                    log(AUDIO_IN, error);
                    None
                }
            }
        });
        let card = SoundCard {
            name: device.name().into(),
            sample_rate: device.sample_rate(),
            channels: device.channels(),
            block_size: self.audio_options.block_size,
            input: input_device.as_ref().map(|input| SoundInput {
                name: input.name().into(),
                channels: input.channels(),
                resampled: input.is_resampled(),
            }),
        };
        let Engine {
            controller,
            mut processor,
            midi,
        } = Engine::new(EngineConfig::new(card.sample_rate));
        match device.start(
            input_device,
            move |input, input_channels, output, output_channels, now| {
                processor.process(input, input_channels, output, output_channels, now);
            },
        ) {
            Ok(audio) => {
                if let Some(card_for) = &mut self.card_for {
                    card_for.input_found = card.input.is_some();
                }
                log("sound card", api::describe_card(&card));
                self.input_report = card
                    .input
                    .is_some()
                    .then(|| InputReport::new(Instant::now()));
                self.devices.set_engine(midi, card.sample_rate);
                self.engine = Some(controller);
                self.audio = Some(audio);
                self.sound_card = Some(card);
            }
            Err(error) => self
                .card_warnings
                .push(format!("no sound card ({error}), so nothing plays")),
        }
    }

    /// Tells clients `gone` are disconnected, and answers them.
    fn told_disconnected(&mut self, gone: &[Connection]) -> Connections {
        let texts = self.connection_texts(gone);
        for text in &texts {
            log("disconnected", text);
            self.tell_watchers(Event::Change(Change::Disconnected {
                connection: text.clone(),
            }));
        }
        Connections { connections: texts }
    }

    fn connections(&self) -> Connections {
        Connections {
            connections: self.connection_texts(self.core.connections()),
        }
    }

    fn ports(&self, module: &str) -> Result<Ports, Refusal> {
        let id = module_id(module).map_err(Refusal::Bad)?;
        let (Some(info), Some(ports)) = (self.module_info(id), self.core.ports(id)) else {
            return Err(bad(format!("there is no module {id}")));
        };
        let list = |direction| {
            ports
                .iter()
                .filter(|p| p.direction == direction)
                .map(|p| PortInfo {
                    name: p.name.into(),
                    kind: kind_name(p.kind).into(),
                    grid: match p.shape {
                        Shape::Grid { rows, columns } => Some((rows, columns)),
                        Shape::One | Shape::Keyboard => None,
                    },
                    keyboard: p.shape == Shape::Keyboard,
                    several: p.several,
                    span: p.span.map(|span| format!("{}..{}", span.low, span.high)),
                    curve: p
                        .span
                        .filter(|span| span.curve != Curve::Linear)
                        .map(|span| span.curve.name().into()),
                })
                .collect()
        };
        Ok(Ports {
            module: info,
            inputs: list(Direction::Input),
            outputs: list(Direction::Output),
        })
    }

    /// Sends the engine the new patch, if the core has one, then `outputs`.
    fn dispatch(&mut self, outputs: Vec<Output>) {
        let patch = self.core.take_engine_patch();
        if let (Some(patch), Some(engine)) = (patch, self.engine.as_mut()) {
            if let Err(error) = engine.set_patch(&patch) {
                log("engine", error);
            }
        }
        for output in outputs {
            match output {
                Output::Engine(command) => {
                    let sent = self.engine.as_mut().map(|engine| engine.send(command));
                    if let Some(Err(command)) = sent {
                        log("engine", format!("queue full; dropped {command:?}"));
                    }
                }
                Output::Notify(notification) => match Change::from_notification(notification) {
                    Some(change) => {
                        log_change(&change);
                        self.tell_watchers(Event::Change(change));
                    }
                    None => self.devices.notify(notification),
                },
            }
        }
    }

    fn tell_watchers(&mut self, event: Event) {
        self.watchers
            .retain(|watcher| match watcher.try_send(event.clone()) {
                Ok(()) => true,
                Err(TrySendError::Full(_)) => {
                    log("client", "fell behind, so it was let go");
                    false
                }
                Err(TrySendError::Closed(_)) => false,
            });
    }
}

/// An empty scratch project.
fn empty() -> Opened {
    Opened {
        core: Core::new(DEFAULT_BPM),
        gear: Gear::default(),
        autosave: true,
        clips: Vec::new(),
        warnings: Vec::new(),
    }
}

/// `trama.yaml` for an empty scratch project.
fn empty_scratch() -> String {
    ProjectFile::describe(&empty().core, true).to_yaml()
}

fn module_id(name: &str) -> Result<ModuleId, String> {
    ModuleId::new(name).ok_or_else(|| format!("\"{name}\" is not a module name"))
}

/// The module a notification shows something of.
fn notification_module(notification: &Notification) -> Option<ModuleId> {
    match *notification {
        Notification::Transport { clock, .. } => Some(clock),
        Notification::Step { module, .. } | Notification::Playhead { module, .. } => Some(module),
        Notification::Light { .. } | Notification::Midi { .. } => None,
    }
}

fn kind_name(kind: PortKind) -> &'static str {
    match kind {
        PortKind::Audio => "audio",
        PortKind::Control => "control",
        PortKind::Notes => "notes",
        PortKind::Lights => "lights",
        PortKind::Clock => "clock",
    }
}

/// A folder a client named, which must be absolute: the server does not
/// run where the client does.
fn absolute(folder: &str) -> Result<PathBuf, Refusal> {
    let path = PathBuf::from(folder);
    if !path.is_absolute() {
        return Err(bad(format!(
            "{folder}: the folder must be an absolute path"
        )));
    }
    Ok(path)
}

/// A folder a client named that exists, as the system names it.
fn existing_folder(folder: &str) -> Result<PathBuf, Refusal> {
    let path = absolute(folder)?;
    fs::canonicalize(&path).map_err(|error| bad(format!("{folder}: {error}")))
}

/// The changes worth a line in the log: steps and playheads move too often.
fn log_change(change: &Change) {
    if let Change::Transport {
        clock,
        playing,
        bpm,
    } = change
    {
        let transport = if *playing { "playing" } else { "stopped" };
        log(clock, format!("{transport}, {bpm} BPM"));
    }
}

/// What to say about the devices of `devices` that are missing. The sound
/// card's own warnings say where a missing output plays instead.
fn missing(devices: &[DeviceInfo]) -> Vec<String> {
    devices
        .iter()
        .filter(|d| d.connected.is_none() && d.name != AUDIO_OUT)
        .map(|d| {
            format!(
                "{} ({}, {}) is missing, so its connections do nothing",
                d.name, d.kind, d.looks_for
            )
        })
        .collect()
}

/// `connection` with the transform `map` and `curve` describe, if any.
fn with_transform(
    connection: Connection,
    map: Option<&str>,
    curve: Option<&str>,
) -> Result<Connection, Refusal> {
    match (map, curve) {
        (Some(map), curve) => Ok(connection.with(transform(map, curve).map_err(bad)?)),
        (None, Some(_)) => Err(bad("a curve goes with a map")),
        (None, None) => Ok(connection),
    }
}

/// The zone of pads, the buttons beside rows, or the range of keys between
/// two opposite corners of one device.
fn span(
    (device, first): (DeviceId, Control),
    (other, second): (DeviceId, Control),
) -> Option<Point> {
    if device != other {
        return None;
    }
    match (first, second) {
        (
            Control::Pad { row, column },
            Control::Pad {
                row: other_row,
                column: other_column,
            },
        ) => Some(Point::Pads {
            device,
            zone: Zone {
                row: row.min(other_row),
                column: column.min(other_column),
                rows: row.abs_diff(other_row) + 1,
                columns: column.abs_diff(other_column) + 1,
            },
        }),
        (Control::RowButton { row }, Control::RowButton { row: other_row }) => {
            Some(Point::RowButtons {
                device,
                rows: RowButtons {
                    row: row.min(other_row),
                    count: row.abs_diff(other_row) + 1,
                },
            })
        }
        (
            Control::Key { channel, note },
            Control::Key {
                channel: other_channel,
                note: other_note,
            },
        ) if channel == other_channel => Some(Point::Keys {
            device,
            keys: Keys {
                channel,
                first: note.min(other_note),
                last: note.max(other_note),
            },
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use std::cell::RefCell;
    use std::rc::Rc;

    use rtrb::Consumer;
    use tokio::sync::mpsc::error::TryRecvError;
    use trama_engine::EngineProcessor;
    use trama_io::gamepad::GamepadEvent;
    use trama_io::midi::grid::GridModel;
    use trama_io::midi::synth::SynthPort;
    use trama_io::midi::{MidiPorts, port_matches};
    use trama_protocol::{Channel, EnginePatch, Light, MidiOut};

    use super::super::devices::AudioDevices;
    use super::*;
    use crate::project::file::{GainEntry, KeyboardEntry, LooperEntry, SequencerEntry, Timing};
    use crate::project::gear::{ControllerEntry, DeviceEntry, GridEntry, SynthEntry};

    /// Stands in for the hardware: MIDI ports a test plugs in and out, each
    /// with an input and an output side, grids whose lights it reads, and
    /// the MIDI controllers it listens to.
    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<FakeGear>>);

    #[derive(Default)]
    struct FakeGear {
        ports: Vec<String>,
        /// The grids open, with the port each is on and what it was lit.
        grids: Vec<(DeviceId, String, Receiver<Notification>)>,
        /// The controllers open, with the port each listens to.
        controllers: Vec<(DeviceId, String)>,
    }

    impl Fake {
        fn plug(&self, port: &str) {
            self.0.borrow_mut().ports.push(port.into());
        }

        fn unplug(&self, port: &str) {
            self.0.borrow_mut().ports.retain(|p| p != port);
        }

        /// The lights the grid on `port` was sent, lit or not.
        fn lights(&self, port: &str) -> Vec<(Control, Light)> {
            let gear = self.0.borrow();
            let Some((_, _, lights)) = gear.grids.iter().find(|(_, p, _)| p == port) else {
                return Vec::new();
            };
            lights
                .try_iter()
                .filter_map(|n| match n {
                    Notification::Light { control, light, .. } => Some((control, light)),
                    _ => None,
                })
                .collect()
        }
    }

    impl System for Fake {
        fn midi_ports(&mut self) -> Result<MidiPorts, String> {
            let ports = self.0.borrow().ports.clone();
            Ok(MidiPorts {
                inputs: ports.clone(),
                outputs: ports,
            })
        }

        fn audio_devices(&mut self) -> AudioDevices {
            AudioDevices::default()
        }

        fn open_grid(
            &mut self,
            _: GridModel,
            device: DeviceId,
            port: &str,
            lights: Receiver<Notification>,
        ) -> Result<String, String> {
            let mut gear = self.0.borrow_mut();
            let found = gear
                .ports
                .iter()
                .find(|p| port_matches(p, port))
                .cloned()
                .ok_or("no such port")?;
            gear.grids.push((device, found.clone(), lights));
            Ok(found)
        }

        fn close_grid(&mut self, device: DeviceId) {
            self.0.borrow_mut().grids.retain(|(id, _, _)| *id != device);
        }

        fn open_controller(&mut self, device: DeviceId, port: &str) -> Result<String, String> {
            let mut gear = self.0.borrow_mut();
            if !gear.ports.iter().any(|p| p == port) {
                return Err("no such port".into());
            }
            gear.controllers.push((device, port.into()));
            Ok(port.into())
        }

        fn close_controller(&mut self, device: DeviceId) {
            self.0
                .borrow_mut()
                .controllers
                .retain(|(id, _)| *id != device);
        }

        fn open_synth(&mut self, _: DeviceId, port: &SynthPort) -> Result<String, String> {
            match port {
                SynthPort::Named(name) | SynthPort::Virtual(name) => Ok(name.clone()),
            }
        }

        fn close_synth(&mut self, _: DeviceId) {}

        fn send_midi(&mut self, _: Notification) {}

        fn set_engine(&mut self, _: Consumer<MidiOut>, _: u32) {}

        fn close(&mut self) {}
    }

    fn tempo(value: f32) -> ControlRequest {
        ControlRequest {
            module: "clock".into(),
            input: "tempo".into(),
            cell: None,
            note: None,
            action: api::Action::Move { value },
        }
    }

    fn press(module: &str, input: &str, cell: Option<(u8, u8)>) -> ControlRequest {
        ControlRequest {
            module: module.into(),
            input: input.into(),
            cell: cell.map(|(row, column)| api::Cell { row, column }),
            note: None,
            action: api::Action::Press { velocity: 1.0 },
        }
    }

    /// A project on the scratch folder of `data`, with no sound card and
    /// no devices.
    fn scratch(data: &Path) -> OpenProject {
        scratch_with(data, &Fake::default())
    }

    /// A project on the scratch folder of `data`, with no sound card and
    /// the devices of `fake`.
    fn scratch_with(data: &Path, fake: &Fake) -> OpenProject {
        let fake = fake.clone();
        let devices = Devices::new(move |_| Box::new(fake));
        OpenProject::start(
            false,
            AudioOptions::default(),
            data.join("scratch"),
            Disk::start().unwrap(),
            devices,
        )
    }

    fn device(name: &str) -> DeviceId {
        DeviceId::new(name).unwrap()
    }

    fn pad(device: &str, row: u8, column: u8, action: Action) -> Input {
        Input {
            device: self::device(device),
            control: Control::Pad { row, column },
            action,
        }
    }

    const PRESS: Action = Action::Press { velocity: 1.0 };

    /// A song with a grid and a synth: the grid's bottom row edits a
    /// sequencer of four steps, which plays the synth.
    fn song(folder: &Path) {
        let gear = "version: 1\ndevices:\n  pads:\n    kind: grid\n    model: launchpad-x\n    \
                    port: Grid A\n  mono:\n    kind: midi-synth\n    port: My Synth\n";
        project::write_text(&project::gear_path(folder), gear).unwrap();
        let file = "version: 1\nmodules:\n  seq:\n    kind: step-sequencer\n    steps: 4\n    \
                    rows: 1\nconnections:\n- pads.pads:1-1,1-4 -> seq.grid\n\
                    - seq.grid -> pads.pads:1-1,1-4\n- seq.notes -> mono.midi\n";
        project::write_text(&project::file_path(folder), file).unwrap();
    }

    /// The steps of sequencer `seq` that hold a note.
    fn steps(project: &OpenProject) -> usize {
        match project.core.module_state(ModuleId::new("seq").unwrap()) {
            Some(trama_core::ModuleState::StepSequencer(state)) => {
                state.pattern.iter().flatten().count()
            }
            _ => 0,
        }
    }

    /// A project whose engine the test runs, feeding its input a tone.
    struct Rig {
        project: OpenProject,
        processor: EngineProcessor,
        position: u64,
    }

    impl Rig {
        fn new(data: &Path) -> Rig {
            let mut project = scratch(data);
            let engine = Engine::new(EngineConfig::new(48_000));
            project.engine = Some(engine.controller);
            // The empty patch the project's core describes.
            let patch = EnginePatch::default();
            project.engine.as_mut().unwrap().set_patch(&patch).unwrap();
            Rig {
                project,
                processor: engine.processor,
                position: 0,
            }
        }

        /// Runs the engine for `frames`, between ticks of the project.
        fn run(&mut self, frames: u64) {
            let end = self.position + frames;
            while self.position < end {
                let input: Vec<f32> = (self.position..self.position + 512)
                    .map(|i| (i as f32 * 0.05).sin() * 0.5)
                    .collect();
                let mut output = vec![0.0; 512];
                self.processor
                    .process(&input, 1, &mut output, 1, Instant::now());
                self.position += 512;
                self.project.tick();
            }
        }

        fn request<T>(
            &mut self,
            message: impl FnOnce(Reply<T>) -> ToProject,
        ) -> Result<T, Refusal> {
            let (reply, mut answer) = oneshot::channel();
            self.project.handle(message(reply));
            // A save answers once the disk's thread has written it, which
            // takes as long as that disk takes.
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match answer.try_recv() {
                    Ok(result) => return result,
                    Err(oneshot::error::TryRecvError::Closed) => panic!("no answer"),
                    Err(oneshot::error::TryRecvError::Empty) if Instant::now() < deadline => {
                        self.run(512);
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(oneshot::error::TryRecvError::Empty) => {
                        panic!("the project never answered")
                    }
                }
            }
        }
    }

    #[test]
    fn a_client_that_falls_behind_is_let_go() {
        let data = tempfile::tempdir().unwrap();
        let mut project = scratch(data.path());
        let (watcher, mut events) = mpsc::channel(2);
        project.watch(watcher);
        for bpm in [100.0, 110.0, 130.0] {
            project.control(&tempo(bpm)).unwrap();
        }
        assert!(project.watchers.is_empty());

        assert!(matches!(events.try_recv(), Ok(Event::Snapshot(_))));
        assert!(matches!(
            events.try_recv(),
            Ok(Event::Change(Change::Transport { bpm: 100.0, .. }))
        ));
        assert_eq!(events.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn a_recorded_loop_is_saved_and_opens_again() {
        let data = tempfile::tempdir().unwrap();
        let song = data.path().join("song");
        let mut rig = Rig::new(data.path());
        rig.request(|reply| {
            ToProject::Add(
                AddRequest {
                    name: "loops".into(),
                    module: ModuleEntry::Looper(LooperEntry {
                        tracks: 1,
                        scenes: 1,
                        channels: 1,
                        timing: Timing::Free,
                        seconds: 5,
                        ..LooperEntry::default()
                    }),
                },
                reply,
            )
        })
        .unwrap();
        rig.request(|reply| {
            ToProject::Connect(
                ConnectRequest {
                    from: "audio-in.1".into(),
                    to: "loops.in_1".into(),
                    map: None,
                    curve: None,
                    lights: true,
                },
                reply,
            )
        })
        .unwrap();
        let clip = press("loops", "clips", Some((1, 1)));
        rig.request(|reply| ToProject::Control(clip.clone(), reply))
            .unwrap();
        rig.run(48_000);
        rig.request(|reply| ToProject::Control(clip.clone(), reply))
            .unwrap();
        rig.run(2048);
        assert!(rig.project.unsaved());

        rig.request(|reply| {
            ToProject::Save(
                SaveRequest {
                    folder: Some(song.display().to_string()),
                },
                reply,
            )
        })
        .unwrap();
        let song = fs::canonicalize(&song).unwrap();
        assert_eq!(rig.project.folder.as_deref(), Some(song.as_path()));
        assert!(!rig.project.unsaved());
        let wav = song.join("loops/loops/scene-1-track-1.wav");
        let saved = project::read_clip(&wav).unwrap();
        assert_eq!((saved.channels, saved.sample_rate), (1, 48_000));
        assert!(saved.samples.len() > 40_000, "{}", saved.samples.len());
        assert!(
            !project::is_project(&data.path().join("scratch")),
            "saving the scratch project as a project empties it"
        );

        // Opened again, the clip is there, and nothing is unsaved.
        let opened = project::open(&song).unwrap();
        assert_eq!(opened.clips.len(), 1);
        assert_eq!(opened.clips[0].1.samples, saved.samples);
        rig.project.open(Some(song.clone()), opened, None);
        assert!(!rig.project.unsaved());
        assert_eq!(rig.project.files.clips.len(), 1);

        // Deleting the clip deletes its file when the project is saved.
        let delete = press("loops", "delete", None);
        rig.request(|reply| ToProject::Control(delete.clone(), reply))
            .unwrap();
        rig.request(|reply| ToProject::Control(clip.clone(), reply))
            .unwrap();
        rig.run(2048);
        rig.request(|reply| ToProject::Save(SaveRequest::default(), reply))
            .unwrap();
        assert!(!wav.exists());
        assert!(!song.join("loops").exists());
    }

    #[test]
    fn leaving_changes_behind_needs_a_word() {
        let data = tempfile::tempdir().unwrap();
        let song = data.path().join("song");
        let mut project = scratch(data.path());
        assert!(
            !project.unsaved(),
            "an empty scratch project has no changes"
        );
        project.control(&tempo(90.0)).unwrap();
        assert!(project.unsaved());
        assert_eq!(
            project.unload(&UnloadRequest::default()),
            Ok(()),
            "the scratch project is open already"
        );

        let (reply, _) = oneshot::channel();
        project.save(
            &SaveRequest {
                folder: Some(song.display().to_string()),
            },
            reply,
        );
        project.flush();
        assert!(project::is_project(&song));
        project.set_autosave(false, oneshot::channel().0);
        project.flush();
        let gain = AddRequest {
            name: "monitor".into(),
            module: ModuleEntry::Gain(GainEntry::default()),
        };
        project.add(&gain).unwrap();
        assert!(project.would_lose());
        let refusal = project.unload(&UnloadRequest::default()).unwrap_err();
        assert!(matches!(refusal, Refusal::Unsaved(_)), "{refusal:?}");
        project.unload(&UnloadRequest { discard: true }).unwrap();
        assert_eq!(project.folder, None);
        assert_eq!(project.core.modules().count(), 1);

        // The project kept what was saved: the tempo, not the gain.
        let opened = project::open(&song).unwrap();
        assert!(!opened.autosave);
        assert_eq!(opened.core.modules().count(), 1);
        assert_eq!(
            opened.core.module_state(trama_core::MAIN_CLOCK),
            Some(trama_core::ModuleState::Clock { bpm: 90.0 })
        );
        let elsewhere = AddRequest {
            name: "monitor".into(),
            module: ModuleEntry::Gain(GainEntry::default()),
        };
        project.add(&elsewhere).unwrap();
        let refusal = project
            .load(&LoadRequest {
                folder: song.display().to_string(),
                discard: false,
            })
            .unwrap_err();
        assert_eq!(
            refusal,
            Refusal::Unsaved("the scratch project has changes".into())
        );
    }

    #[test]
    fn a_project_opens_with_a_device_missing() {
        let data = tempfile::tempdir().unwrap();
        let song_folder = data.path().join("song");
        song(&song_folder);
        let fake = Fake::default();
        fake.plug("My Synth");
        let mut project = scratch_with(data.path(), &fake);
        project
            .load(&LoadRequest {
                folder: song_folder.display().to_string(),
                discard: false,
            })
            .unwrap();

        let status = project.status();
        assert_eq!(status.connections.len(), 3, "every connection is kept");
        let connected: Vec<_> = status
            .devices
            .iter()
            .map(|d| (d.name.as_str(), d.connected.as_deref()))
            .collect();
        assert_eq!(connected, [("pads", None), ("mono", Some("My Synth"))]);
        assert!(
            status.warnings.iter().any(|w| w
                == "pads (grid, launchpad-x on port \"Grid A\") is missing, so its connections \
                    do nothing"),
            "{:?}",
            status.warnings
        );
        assert!(!project.unsaved(), "a missing device changes nothing");

        // Plugged in, it is connected, and shows what it plays.
        fake.plug("Grid A");
        project.next_check = Instant::now();
        project.tick();
        assert_eq!(
            project
                .devices
                .info(device("pads"))
                .unwrap()
                .connected
                .as_deref(),
            Some("Grid A")
        );
        assert_eq!(fake.lights("Grid A").len(), 4, "the four pads of its zone");
        project.device_event(DeviceEvent::Input(pad("pads", 0, 2, PRESS)));
        assert_eq!(steps(&project), 1);
        let lit = fake.lights("Grid A");
        assert_eq!(lit.len(), 1);
        assert_ne!(lit[0].1, Light::OFF);

        // Unplugged, it is missing again.
        fake.unplug("Grid A");
        project.next_check = Instant::now();
        project.tick();
        assert_eq!(
            project.devices.info(device("pads")).unwrap().connected,
            None
        );
    }

    #[test]
    fn a_grid_in_place_of_another_keeps_every_connection() {
        let data = tempfile::tempdir().unwrap();
        let song_folder = data.path().join("song");
        song(&song_folder);
        let fake = Fake::default();
        fake.plug("Grid B");
        let mut project = scratch_with(data.path(), &fake);
        project
            .load(&LoadRequest {
                folder: song_folder.display().to_string(),
                discard: false,
            })
            .unwrap();
        let before = project.core.connections().to_vec();

        let replace = |with: &str| ReplaceRequest {
            name: "pads".into(),
            with: with.into(),
            discard: false,
        };
        assert!(
            project.replace(&replace("Grid C")).is_err(),
            "nothing is called Grid C"
        );
        project.replace(&replace("Grid B")).unwrap();
        assert_eq!(project.core.connections(), before);
        assert_eq!(
            project
                .devices
                .info(device("pads"))
                .unwrap()
                .connected
                .as_deref(),
            Some("Grid B")
        );
        assert_eq!(fake.lights("Grid B").len(), 4, "it shows the pattern");
        project.device_event(DeviceEvent::Input(pad("pads", 0, 0, PRESS)));
        assert_eq!(steps(&project), 1, "it plays the sequencer");

        // Saving writes the new device to gear.yaml.
        assert!(project.unsaved());
        project.flush();
        let gear = fs::read_to_string(project::gear_path(&song_folder)).unwrap();
        assert!(gear.contains("port: Grid B"), "{gear}");
        assert!(!project.unsaved());
    }

    #[test]
    fn learning_connects_the_control_that_moves() {
        let data = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        fake.plug("Grid A");
        let mut project = scratch_with(data.path(), &fake);
        let grid = DeviceEntry::Grid(GridEntry {
            model: "launchpad-x".into(),
            port: Some("Grid A".into()),
        });
        project
            .use_device(&UseRequest {
                name: "pads".into(),
                device: grid,
                discard: false,
            })
            .unwrap();
        project
            .add(&AddRequest {
                name: "seq".into(),
                module: ModuleEntry::StepSequencer(SequencerEntry {
                    steps: 4,
                    rows: 4,
                    ..SequencerEntry::default()
                }),
            })
            .unwrap();
        let learn = |project: &mut OpenProject, to: &str| {
            let (reply, answer) = oneshot::channel();
            let request = LearnRequest {
                to: to.into(),
                map: None,
                curve: None,
                lights: true,
            };
            project.learn(request, reply);
            answer
        };
        let learned = |answer: &mut oneshot::Receiver<Result<Connections, Refusal>>| {
            answer
                .try_recv()
                .ok()
                .map(|made| made.map(|m| m.connections))
        };
        let row_button = |action| {
            DeviceEvent::Input(Input {
                device: device("pads"),
                control: Control::RowButton { row: 0 },
                action,
            })
        };
        let playing = |project: &OpenProject| {
            project
                .core
                .state()
                .iter()
                .any(|n| matches!(n, Notification::Transport { playing: true, .. }))
        };

        // One control: the first that is pressed.
        let mut answer = learn(&mut project, "clock.play");
        project.device_event(row_button(Action::Release));
        assert_eq!(learned(&mut answer), None);
        project.device_event(row_button(PRESS));
        assert_eq!(
            learned(&mut answer),
            Some(Ok(vec![
                "pads.row_button:1 -> clock.play".to_string(),
                "clock.play -> pads.row_button:1".to_string(),
            ]))
        );
        assert!(
            !playing(&project),
            "what was pressed to learn plays nothing"
        );
        project.device_event(row_button(Action::Release));
        project.device_event(row_button(PRESS));
        assert!(playing(&project), "once learned, it plays");

        // A grid: two pads at opposite corners.
        let mut answer = learn(&mut project, "seq.grid");
        project.device_event(DeviceEvent::Input(pad("pads", 3, 0, PRESS)));
        assert_eq!(learned(&mut answer), None);
        project.device_event(DeviceEvent::Input(pad("pads", 0, 3, PRESS)));
        assert_eq!(
            learned(&mut answer),
            Some(Ok(vec![
                "pads.pads:1-4,1-4 -> seq.grid".to_string(),
                "seq.grid -> pads.pads:1-4,1-4".to_string(),
            ]))
        );
        assert_eq!(steps(&project), 0, "the corners pressed no step");

        // A gamepad's stick, moved well away from rest, with no light back.
        let joy = DeviceEntry::Gamepad(SystemDevice::default());
        project
            .use_device(&UseRequest {
                name: "joy".into(),
                device: joy,
                discard: false,
            })
            .unwrap();
        project.device_event(DeviceEvent::Gamepad(GamepadEvent::Connected {
            device: device("gamepad-1"),
            name: "A Gamepad".into(),
        }));
        let stick = |value| {
            DeviceEvent::Gamepad(GamepadEvent::Input(Input {
                device: device("gamepad-1"),
                control: Control::named("left_stick_y"),
                action: Action::Move { value },
            }))
        };
        let mut answer = learn(&mut project, "seq.pitch_bend");
        project.device_event(stick(0.1));
        assert_eq!(learned(&mut answer), None, "barely moved");
        project.device_event(stick(-0.8));
        assert_eq!(
            learned(&mut answer),
            Some(Ok(vec!["joy.left_stick_y -> seq.pitch_bend".to_string()]))
        );

        // Nothing moves.
        let mut answer = learn(&mut project, "seq.clear");
        if let Some(learning) = project.learning.as_mut() {
            learning.until = Instant::now();
        }
        project.tick();
        assert_eq!(
            learned(&mut answer),
            Some(Err(bad("nothing moved in 30 seconds")))
        );
    }

    /// What a MIDI controller called `keys` did, as its adapter says it.
    fn on_keys(control: Control, action: Action) -> DeviceEvent {
        DeviceEvent::Input(Input {
            device: device("keys"),
            control,
            action,
        })
    }

    fn use_device(project: &mut OpenProject, name: &str, device: DeviceEntry) {
        project
            .use_device(&UseRequest {
                name: name.into(),
                device,
                discard: false,
            })
            .unwrap();
    }

    fn connected(project: &OpenProject, name: &str) -> Option<String> {
        project.devices.info(device(name)).unwrap().connected
    }

    #[test]
    fn a_midi_controller_listens_to_an_input_a_synth_may_share() {
        let data = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        fake.plug("Synth Keys");
        fake.plug("trama synth");
        let mut project = scratch_with(data.path(), &fake);
        let controller =
            |port: &str| DeviceEntry::MidiController(ControllerEntry { port: port.into() });
        let synth = |port: &str| {
            DeviceEntry::MidiSynth(SynthEntry {
                port: Some(port.into()),
                virtual_port: None,
            })
        };
        use_device(
            &mut project,
            "soft",
            DeviceEntry::MidiSynth(SynthEntry {
                port: None,
                virtual_port: Some("trama synth".into()),
            }),
        );
        use_device(&mut project, "keys", controller("Synth Keys"));
        use_device(&mut project, "mono", synth("Synth Keys"));
        use_device(&mut project, "ghost", controller("synth"));
        assert_eq!(connected(&project, "keys").as_deref(), Some("Synth Keys"));
        assert_eq!(
            connected(&project, "mono").as_deref(),
            Some("Synth Keys"),
            "its output is free"
        );
        assert_eq!(
            connected(&project, "ghost"),
            None,
            "Trama's own port is not a controller, and the other is taken"
        );
        let others = project.devices.others();
        assert!(
            !others.iter().any(|o| o.kind == "midi-controller"),
            "{others:?}"
        );

        // Its keys play a keyboard, which plays the synth.
        project
            .add(&AddRequest {
                name: "kb".into(),
                module: ModuleEntry::Keyboard(KeyboardEntry { channel: 2 }),
            })
            .unwrap();
        for (from, to) in [("keys.keys:1", "kb.keys"), ("kb.notes", "mono.midi")] {
            project
                .connect(&ConnectRequest {
                    from: from.into(),
                    to: to.into(),
                    map: None,
                    curve: None,
                    lights: true,
                })
                .unwrap();
        }
        let key = Control::Key {
            channel: Channel::ONE,
            note: 60,
        };
        let out = project.core.handle_input(&Input {
            device: device("keys"),
            control: key,
            action: PRESS,
        });
        assert!(
            out.iter().any(|o| matches!(
                o,
                Output::Notify(Notification::Midi {
                    message: trama_protocol::MidiMessage::NoteOn { note: 60, .. },
                    ..
                })
            )),
            "{out:?}"
        );

        // Unplugged, it is missing; plugged in again, it listens again.
        fake.unplug("Synth Keys");
        project.next_check = Instant::now();
        project.tick();
        assert_eq!(connected(&project, "keys"), None);
        fake.plug("Synth Keys");
        project.next_check = Instant::now();
        project.tick();
        assert_eq!(connected(&project, "keys").as_deref(), Some("Synth Keys"));
        assert_eq!(fake.0.borrow().controllers.len(), 1);
    }

    #[test]
    fn learning_takes_a_knob_as_it_turns_and_keys_by_their_ends() {
        let data = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        fake.plug("My Keys");
        let mut project = scratch_with(data.path(), &fake);
        use_device(
            &mut project,
            "keys",
            DeviceEntry::MidiController(ControllerEntry {
                port: "My Keys".into(),
            }),
        );
        for (name, module) in [
            ("kb", ModuleEntry::Keyboard(KeyboardEntry::default())),
            (
                "loops",
                ModuleEntry::Looper(LooperEntry {
                    scenes: 4,
                    seconds: 1,
                    ..LooperEntry::default()
                }),
            ),
        ] {
            project
                .add(&AddRequest {
                    name: name.into(),
                    module,
                })
                .unwrap();
        }
        let learn = |project: &mut OpenProject, to: &str| {
            let (reply, answer) = oneshot::channel();
            let request = LearnRequest {
                to: to.into(),
                map: (to == "clock.tempo").then(|| "0..1:60..180".into()),
                curve: None,
                lights: true,
            };
            project.learn(request, reply);
            answer
        };
        let learned = |answer: &mut oneshot::Receiver<Result<Connections, Refusal>>| {
            answer
                .try_recv()
                .ok()
                .map(|made| made.map(|m| m.connections))
        };
        let channel = Channel::from_number(2).unwrap();
        let key = |note| Control::Key { channel, note };
        let knob = Control::Knob {
            channel,
            number: 74,
        };

        // A knob near the bottom, barely turned.
        let mut answer = learn(&mut project, "clock.tempo");
        project.device_event(on_keys(knob, Action::Move { value: 0.1 }));
        assert_eq!(
            learned(&mut answer),
            Some(Ok(vec![
                "keys.knob:2,74 -> clock.tempo, map 0..1:60..180".to_string()
            ]))
        );

        // A keyboard: one key, for every key of its channel.
        let mut answer = learn(&mut project, "kb.keys");
        project.device_event(on_keys(knob, Action::Move { value: 0.2 }));
        assert_eq!(learned(&mut answer), None, "a knob is not a key");
        project.device_event(on_keys(key(64), PRESS));
        assert_eq!(
            learned(&mut answer),
            Some(Ok(vec!["keys.keys:2 -> kb.keys".to_string()]))
        );

        // A column: the first and last keys.
        let mut answer = learn(&mut project, "loops.scenes");
        project.device_event(on_keys(key(39), PRESS));
        assert_eq!(learned(&mut answer), None);
        project.device_event(on_keys(key(36), PRESS));
        assert_eq!(
            learned(&mut answer),
            Some(Ok(vec!["keys.keys:2,36-39 -> loops.scenes".to_string()]))
        );
    }

    #[test]
    fn a_keyboard_input_is_pressed_by_its_note() {
        let data = tempfile::tempdir().unwrap();
        let mut project = scratch(data.path());
        project
            .add(&AddRequest {
                name: "kb".into(),
                module: ModuleEntry::Keyboard(KeyboardEntry::default()),
            })
            .unwrap();
        let key = |cell: Option<api::Cell>, note: Option<u8>| ControlRequest {
            module: "kb".into(),
            input: "keys".into(),
            cell,
            note,
            action: api::Action::Press { velocity: 1.0 },
        };
        assert!(project.command(&key(None, Some(60))).is_ok());
        for wrong in [
            key(None, Some(128)),
            key(None, None),
            key(Some(api::Cell { row: 1, column: 1 }), None),
        ] {
            let error = project.command(&wrong).unwrap_err();
            assert!(error.contains("a keyboard"), "{error}");
        }
        let mut tempo = tempo(90.0);
        tempo.note = Some(60);
        assert!(project.command(&tempo).is_err());
    }
}
