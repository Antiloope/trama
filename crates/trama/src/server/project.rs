// SPDX-License-Identifier: GPL-3.0-or-later

//! The open project, on a thread of its own: the core, the engine's
//! controller and the sound card. Every request reaches it as a message,
//! and every change it makes goes to the clients watching, in the order it
//! happened.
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

use crossbeam_channel::{Receiver, RecvTimeoutError};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot};
use trama_core::{Connection, Core, Direction, Output, PortKind, Shape};
use trama_engine::{ClipAudio, ClipChanged, Engine, EngineConfig, EngineController};
use trama_io::audio::{AudioOutput, OutputDevice};
use trama_protocol::{Action, Cell, Command, EngineEvent, ModuleId, Notification};

use super::disk::{Disk, Job, Report};
use super::log;
use crate::api::{
    self, AddRequest, AutosaveRequest, Change, ConnectRequest, Connections, ControlRequest,
    DisconnectRequest, Event, LoadRequest, ModuleInfo, PortInfo, Ports, Project, RemoveRequest,
    SaveRequest, SoundCard, Status, UnloadRequest,
};
use crate::project::file::{DEFAULT_BPM, ModuleEntry, ProjectFile, transform};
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

pub(super) fn run(sound_card: bool, scratch: PathBuf, disk: Disk, inbox: &Receiver<ToProject>) {
    let mut project = OpenProject::start(sound_card, scratch, disk);
    project.serve(inbox);
    project.close();
}

struct OpenProject {
    core: Core,
    engine: Option<EngineController>,
    /// Kept open while the project is; the engine's processor runs on it.
    audio: Option<AudioOutput>,
    sound_card: Option<SoundCard>,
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

/// What the open project's folder holds.
#[derive(Default)]
struct Files {
    /// `trama.yaml` as it was last written or read.
    saved: String,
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
    /// The scratch project as it was left, with the system's default audio
    /// output if `sound_card`.
    fn start(sound_card: bool, scratch: PathBuf, disk: Disk) -> OpenProject {
        let mut project = OpenProject {
            core: Core::new(DEFAULT_BPM),
            engine: None,
            audio: None,
            sound_card: None,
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
        if !sound_card {
            project
                .card_warnings
                .push("no sound card, so nothing plays".into());
        } else {
            match open_sound_card() {
                Ok((engine, audio, card)) => {
                    project.engine = Some(engine);
                    project.audio = Some(audio);
                    project.sound_card = Some(card);
                }
                Err(error) => project
                    .card_warnings
                    .push(format!("no sound card ({error}), so nothing plays")),
            }
        }
        let opened = project.scratch_as_left();
        project.open(None, opened);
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
        loop {
            let poll = if self.engine.is_some() {
                ENGINE_POLL
            } else {
                IDLE_POLL
            };
            match inbox.recv_timeout(poll) {
                Ok(ToProject::Quit) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(message) => {
                    self.handle(message);
                    self.tell_project();
                }
                Err(RecvTimeoutError::Timeout) => {}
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
            ToProject::Quit => {}
        }
    }

    /// What happens between requests: the engine's events and copies, the
    /// disk's reports, and saving what saves itself.
    fn tick(&mut self) {
        self.poll();
        if Instant::now() >= self.next_check {
            self.next_check = Instant::now() + AUTOSAVE_EVERY;
            if self.saves_itself() {
                self.saving.due = true;
            }
            self.tell_project();
        }
        self.save_step();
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
        if text != self.files.saved {
            self.disk.send(Job::Text {
                path: project::file_path(&place),
                text: text.clone(),
            });
            self.files.saved = text;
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
        if self.audio.is_some() {
            // A few blocks for the engine to stop the clocks and release
            // the last notes before the sound card closes.
            thread::sleep(Duration::from_millis(100));
        }
        drop(self.audio.take());
        self.disk.finish();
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
            None => self.describe() != empty_scratch(),
            Some(_) => {
                let listed = self.listed_clips();
                self.describe() != self.files.saved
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
        let cell = match (port.shape, cell) {
            (Shape::One, None) => None,
            (Shape::One, Some(_)) => {
                return Err(format!(
                    "input \"{input}\" of {id} is one control: it takes no cell"
                ));
            }
            (Shape::Grid { rows, columns }, Some(cell))
                if (1..=rows).contains(&cell.row) && (1..=columns).contains(&cell.column) =>
            {
                Some(Cell {
                    row: cell.row - 1,
                    column: cell.column - 1,
                })
            }
            (Shape::Grid { rows, columns }, _) => {
                return Err(format!(
                    "input \"{input}\" of {id} is a grid of {rows} rows and {columns} columns: \
                     it takes a cell inside it, counted from 1"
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
        self.open(Some(folder), opened);
        Ok(())
    }

    fn unload(&mut self, request: &UnloadRequest) -> Result<(), Refusal> {
        if self.folder.is_none() {
            return Ok(());
        }
        self.leave(request.discard)?;
        self.open(None, empty());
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
    /// as the scratch project.
    fn open(&mut self, folder: Option<PathBuf>, opened: Opened) {
        let out = self.core.shutdown();
        self.dispatch(out);
        let Opened {
            mut core,
            autosave,
            clips,
            mut warnings,
        } = opened;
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
            clips: on_disk,
            recorded: BTreeMap::new(),
        };
        let out = self.core.start();
        self.dispatch(out);
        if let Some(folder) = &self.folder {
            log("project", format!("opened {}", folder.display()));
        }
        for warning in &self.warnings {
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

    fn remove(&mut self, request: &RemoveRequest) -> Result<Connections, Refusal> {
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
        let mut connection = Connection::new(from, to);
        match (&request.map, &request.curve) {
            (Some(map), curve) => {
                connection = connection.with(transform(map, curve.as_deref()).map_err(bad)?);
            }
            (None, Some(_)) => return Err(bad("a curve goes with a map")),
            (None, None) => {}
        }
        let back = if request.lights {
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
                        Shape::One => None,
                        Shape::Grid { rows, columns } => Some((rows, columns)),
                    },
                    several: p.several,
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
                Output::Notify(notification) => {
                    if let Some(change) = Change::from_notification(notification) {
                        log_change(&change);
                        self.tell_watchers(Event::Change(change));
                    }
                }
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

fn open_sound_card() -> trama_io::Result<(EngineController, AudioOutput, SoundCard)> {
    let output = OutputDevice::find(None)?;
    let card = SoundCard {
        name: output.name().into(),
        sample_rate: output.sample_rate(),
        channels: output.channels(),
    };
    let Engine {
        controller,
        mut processor,
        // The project has no devices to send MIDI to.
        midi: _,
    } = Engine::new(EngineConfig::new(output.sample_rate()));
    let audio = output.start(
        None,
        move |input, input_channels, output, output_channels, now| {
            processor.process(input, input_channels, output, output_channels, now);
        },
    )?;
    Ok((controller, audio, card))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use tokio::sync::mpsc::error::TryRecvError;
    use trama_engine::EngineProcessor;
    use trama_protocol::EnginePatch;

    use super::*;
    use crate::project::file::{GainEntry, LooperEntry, Timing};

    fn tempo(value: f32) -> ControlRequest {
        ControlRequest {
            module: "clock".into(),
            input: "tempo".into(),
            cell: None,
            action: api::Action::Move { value },
        }
    }

    fn press(module: &str, input: &str, cell: Option<(u8, u8)>) -> ControlRequest {
        ControlRequest {
            module: module.into(),
            input: input.into(),
            cell: cell.map(|(row, column)| api::Cell { row, column }),
            action: api::Action::Press { velocity: 1.0 },
        }
    }

    /// A project on the scratch folder of `data`, with no sound card.
    fn scratch(data: &Path) -> OpenProject {
        OpenProject::start(false, data.join("scratch"), Disk::start().unwrap())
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
        rig.project.open(Some(song.clone()), opened);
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
}
