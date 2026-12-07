// SPDX-License-Identifier: GPL-3.0-or-later

//! Recordings, on a thread of their own. It reads the tape of every
//! recorder, keeps the last seconds each one heard, and writes takes into
//! `recordings/` of the open project, so neither the audio thread nor the
//! project ever waits for the disk.
//!
//! A take is a folder, `recordings/<recorder>/<date and time>/`, named
//! after the moment its sound starts, which holds:
//!
//! - `<recorder>.wav`, 32-bit floats, written as the take goes and brought
//!   up to date every second, so a crash leaves a file that plays. A
//!   paused take leaves out what the recorder heard meanwhile, and every
//!   cut fades over 10 ms;
//! - `controls.jsonl`, a line for each control that reached a module
//!   during the take, as `POST /api/control` takes it, with the frame of
//!   the take it took effect on; one that came while the take was paused
//!   is on the frame where it paused;
//! - `trama.yaml`, and `gear.yaml` if the project has one, the project as
//!   it was when the take started.
//!
//! What a recorder keeps is a take of the seconds before it was kept. A
//! take whose file reaches the size a WAV file can count goes on, without
//! a cut, in a take of its own.
//!
//! The tapes carry marks where takes change and where controls took
//! effect. The project sends what a control mark stands for before the
//! engine puts it on the tapes, so every piece read in one round is
//! handled in the next: by then what its marks stand for is here.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use trama_engine::{Tape, TapeMark, TapePiece};
use trama_protocol::{ModuleId, TakeAction};

use crate::api::{TakeInfo, TakeList};
use crate::project;

/// The folder of a project that holds its recordings.
pub const RECORDINGS: &str = "recordings";

/// The log of a take.
pub const CONTROLS: &str = "controls.jsonl";

/// How often the thread reads the tapes.
const ROUND: Duration = Duration::from_millis(10);

/// How often a take's files are brought up to date on disk.
const UPDATE_EVERY: Duration = Duration::from_secs(1);

/// How long a cut fades.
const FADE_SECONDS: f64 = 0.010;

/// What a recorder holds beyond what it keeps, so a take is written a
/// little behind what was heard.
const HOLD_SECONDS: u64 = 2;

/// How long what a control mark stands for waits for its mark.
const CONTROLS_WAIT: Duration = Duration::from_secs(10);

/// The most bytes of audio a take's file holds: a little under what a WAV
/// header counts.
const MAX_WAV_BYTES: u64 = 4_000_000_000;

pub(super) enum ToRecordings {
    /// The tape of the recorder `module`, which keeps the last `capture`
    /// seconds it heard.
    Tape {
        tape: Tape,
        module: ModuleId,
        capture: u32,
    },
    /// What the tapes' mark `id` stands for: the controls that reached
    /// modules there, each as `POST /api/control` takes it, as JSON; and
    /// the project as it was, when one of them starts or keeps a take.
    Controls {
        id: u32,
        controls: Vec<String>,
        project: Option<Arc<ProjectText>>,
    },
    /// New takes go to `recordings/` in `folder`. Those in the folder
    /// before stay, move, are copied or are removed as `carry` says; a
    /// take under way is, once it is written.
    Folder { folder: PathBuf, carry: Carry },
}

/// A project's files, as a take keeps them.
pub(super) struct ProjectText {
    pub(super) trama: String,
    pub(super) gear: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Carry {
    Leave,
    Move,
    Copy,
    Discard,
}

pub(super) enum Report {
    /// A take of the recorder `module` is written whole, in `folder`,
    /// which is `name` inside `recordings/`.
    Written {
        module: ModuleId,
        folder: PathBuf,
        name: String,
    },
    Failed(String),
}

/// The takes in `recordings/` of the project in `folder`, by recorder,
/// each recorder's newest first. A take's length is what its file's header
/// says, so a take under way shows what it held a second ago or less; a
/// folder without a file that can be read is left out.
pub(super) fn takes(folder: &Path) -> TakeList {
    let mut takes = Vec::new();
    for recorder in read_folders(&folder.join(RECORDINGS)) {
        let Some(module) = name_of(&recorder) else {
            continue;
        };
        for take in read_folders(&recorder).into_iter().rev() {
            let Some(time) = name_of(&take) else {
                continue;
            };
            let Ok(file) = hound::WavReader::open(take.join(format!("{module}.wav"))) else {
                continue;
            };
            let spec = file.spec();
            takes.push(TakeInfo {
                folder: format!("{module}/{time}"),
                recorder: module.clone(),
                time,
                seconds: f64::from(file.duration()) / f64::from(spec.sample_rate.max(1)),
                channels: spec.channels,
            });
        }
    }
    TakeList { takes }
}

fn name_of(path: &Path) -> Option<String> {
    path.file_name()?.to_str().map(String::from)
}

/// Whether `recordings/` in the project's `folder` holds a take.
pub(super) fn holds_takes(folder: &Path) -> bool {
    read_folders(&folder.join(RECORDINGS))
        .iter()
        .any(|recorder| !read_folders(recorder).is_empty())
}

pub(super) struct Recordings {
    to: Option<Sender<ToRecordings>>,
    pub(super) reports: Receiver<Report>,
    thread: Option<JoinHandle<()>>,
}

impl Recordings {
    /// Starts writing takes into `recordings/` in `folder`.
    pub(super) fn start(folder: PathBuf) -> io::Result<Recordings> {
        let (to, inbox) = crossbeam_channel::unbounded();
        let (reporter, reports) = crossbeam_channel::unbounded();
        let thread = thread::Builder::new()
            .name("recordings".into())
            .spawn(move || Writer::new(folder, reporter).run(&inbox))?;
        Ok(Recordings {
            to: Some(to),
            reports,
            thread: Some(thread),
        })
    }

    pub(super) fn send(&self, message: ToRecordings) {
        if let Some(to) = &self.to {
            let _ = to.send(message);
        }
    }

    /// Ends every take where its tape ends, writes it, then stops.
    pub(super) fn finish(&mut self) {
        drop(self.to.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Recordings {
    fn drop(&mut self) {
        self.finish();
    }
}

/// What a control mark stands for.
struct Controls {
    lines: Vec<String>,
    project: Option<Arc<ProjectText>>,
    since: Instant,
}

struct Writer {
    /// The open project's folder.
    folder: PathBuf,
    heard: Vec<Heard>,
    controls: HashMap<u32, Arc<Controls>>,
    reports: Sender<Report>,
    carriers: Vec<JoinHandle<()>>,
    updated: Instant,
}

impl Writer {
    fn new(folder: PathBuf, reports: Sender<Report>) -> Writer {
        Writer {
            folder,
            heard: Vec::new(),
            controls: HashMap::new(),
            reports,
            carriers: Vec::new(),
            updated: Instant::now(),
        }
    }

    fn run(mut self, inbox: &Receiver<ToRecordings>) {
        loop {
            let open = match inbox.recv_timeout(ROUND) {
                Ok(message) => {
                    self.take(message);
                    true
                }
                Err(RecvTimeoutError::Timeout) => true,
                Err(RecvTimeoutError::Disconnected) => false,
            };
            while let Ok(message) = inbox.try_recv() {
                self.take(message);
            }
            self.round();
            if !open {
                break;
            }
        }
        // Everything read in the last round, then what is left on the
        // tapes.
        self.round();
        self.round();
        let mut jobs = Vec::new();
        for heard in &mut self.heard {
            heard.end(&self.folder, &self.reports);
            jobs.append(&mut heard.carries);
        }
        self.heard.clear();
        if !jobs.is_empty() {
            self.carry(jobs);
        }
        for carrier in self.carriers.drain(..) {
            let _ = carrier.join();
        }
    }

    fn take(&mut self, message: ToRecordings) {
        match message {
            ToRecordings::Tape {
                tape,
                module,
                capture,
            } => self.heard.push(Heard::new(tape, module, capture)),
            ToRecordings::Controls {
                id,
                controls,
                project,
            } => {
                self.controls.insert(
                    id,
                    Arc::new(Controls {
                        lines: controls,
                        project,
                        since: Instant::now(),
                    }),
                );
            }
            ToRecordings::Folder { folder, carry } => self.move_to(folder, carry),
        }
    }

    /// Handles what was read last round, and reads the tapes again.
    fn round(&mut self) {
        let Writer {
            folder,
            heard,
            controls,
            reports,
            ..
        } = self;
        for heard in heard.iter_mut() {
            heard.handle(folder, controls, reports);
        }
        let mut jobs = Vec::new();
        self.heard.retain_mut(|heard| {
            let finished = heard.finished();
            if finished {
                heard.end(&self.folder, &self.reports);
            } else {
                heard.read();
            }
            jobs.append(&mut heard.carries);
            !finished
        });
        if !jobs.is_empty() {
            self.carry(jobs);
        }
        if self.updated.elapsed() >= UPDATE_EVERY {
            self.updated = Instant::now();
            for heard in &mut self.heard {
                heard.update(&self.reports);
            }
            self.controls
                .retain(|_, controls| controls.since.elapsed() < CONTROLS_WAIT);
        }
    }

    /// Makes takes go to `folder` from now on, and carries those of the
    /// folder before as `carry` says.
    fn move_to(&mut self, folder: PathBuf, carry: Carry) {
        let old = std::mem::replace(&mut self.folder, folder);
        if carry == Carry::Leave {
            return;
        }
        let from = old.join(RECORDINGS);
        let to = self.folder.join(RECORDINGS);
        let mut under_way = Vec::new();
        for heard in &mut self.heard {
            for take in heard.take.iter_mut().chain(heard.ending.iter_mut()) {
                if let Ok(inside) = take.folder.strip_prefix(&from) {
                    take.carry = Some((carry, to.join(inside)));
                    under_way.push(take.folder.clone());
                }
            }
        }
        let mut jobs = Vec::new();
        for recorder in read_folders(&from) {
            for take in read_folders(&recorder) {
                if under_way.contains(&take) {
                    continue;
                }
                if let Ok(inside) = take.strip_prefix(&from) {
                    let into = to.join(inside);
                    jobs.push((carry, take, into));
                }
            }
        }
        if !jobs.is_empty() {
            self.carry(jobs);
        }
    }

    fn carry(&mut self, jobs: Vec<(Carry, PathBuf, PathBuf)>) {
        let reports = self.reports.clone();
        let carrier = thread::Builder::new()
            .name("recordings carrier".into())
            .spawn(move || {
                for (carry, from, to) in jobs {
                    if let Err(error) = carry_take(carry, &from, &to) {
                        let _ = reports.send(Report::Failed(error));
                    }
                }
            });
        match carrier {
            Ok(carrier) => self.carriers.push(carrier),
            Err(error) => {
                let _ = self
                    .reports
                    .send(Report::Failed(format!("carrying recordings: {error}")));
            }
        }
    }
}

/// The folders inside `folder`, if any.
fn read_folders(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut folders: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    folders.sort();
    folders
}

/// Moves, copies or removes the take in `from`, as `carry` says; it moves
/// or is copied into `to`, or beside it if `to` is taken.
fn carry_take(carry: Carry, from: &Path, to: &Path) -> Result<(), String> {
    let failed = |doing: &str, path: &Path| {
        let message = format!("{doing} {}", path.display());
        move |error: io::Error| format!("{message}: {error}")
    };
    let to = free_folder(to);
    match carry {
        Carry::Leave => return Ok(()),
        Carry::Copy => return copy_folder(from, &to).map_err(failed("copying", from)),
        Carry::Move => {
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(failed("creating", parent))?;
            }
            if fs::rename(from, &to).is_err() {
                // Another file system.
                copy_folder(from, &to).map_err(failed("copying", from))?;
                fs::remove_dir_all(from).map_err(failed("removing", from))?;
            }
        }
        Carry::Discard => fs::remove_dir_all(from).map_err(failed("removing", from))?,
    }
    // A recorder's folder, and `recordings/`, go once they hold nothing.
    for folder in from.ancestors().skip(1).take(2) {
        if fs::remove_dir(folder).is_err() {
            break;
        }
    }
    Ok(())
}

fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let into = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &into)?;
        } else {
            fs::copy(entry.path(), into)?;
        }
    }
    Ok(())
}

/// `folder`, or, if something is there already, the first of `folder-2`,
/// `folder-3`… that is free.
fn free_folder(folder: &Path) -> PathBuf {
    let mut free = folder.to_path_buf();
    let mut number = 2;
    while free.exists() {
        let mut name = folder.as_os_str().to_owned();
        name.push(format!("-{number}"));
        free = PathBuf::from(name);
        number += 1;
    }
    free
}

/// The local date and time `seconds_ago` seconds ago, as a take's folder
/// is named.
fn stamp(seconds_ago: f64) -> String {
    let now = jiff::Zoned::now();
    let then = jiff::SignedDuration::try_from_secs_f64(seconds_ago)
        .ok()
        .and_then(|ago| now.checked_sub(ago).ok())
        .unwrap_or(now);
    then.strftime("%Y-%m-%d-%H-%M-%S").to_string()
}

/// What one recorder heard, and its takes.
struct Heard {
    module: ModuleId,
    tape: Tape,
    /// Whether the tape said it was done before it was last read: what
    /// was read then is the last of it.
    done: bool,
    channels: usize,
    rate: u32,
    fade: u64,
    /// The frames it keeps.
    capture: u64,
    /// The frames `history` holds at most.
    room: u64,
    /// The most bytes of audio a take's file holds.
    most_bytes: u64,
    /// What it heard, interleaved, from sample `first` on.
    history: VecDeque<f32>,
    first: u64,
    /// The sample after the last one heard; `None` before it hears any.
    until: Option<u64>,
    /// Pieces read last round, handled this round.
    unread: Vec<TapePiece>,
    /// Marks on samples it has not heard up to yet.
    marks: VecDeque<(u64, TapeMark)>,
    /// The controls of the last `capture` frames, for what it keeps.
    controls: VecDeque<(u64, Arc<Controls>)>,
    take: Option<Take>,
    /// Takes that ended, waiting for the marks on their last sample.
    ending: Vec<Take>,
    /// Takes written that go elsewhere, and where.
    carries: Vec<(Carry, PathBuf, PathBuf)>,
}

impl Heard {
    fn new(tape: Tape, module: ModuleId, capture: u32) -> Heard {
        let channels = usize::from(tape.channels.max(1));
        let rate = tape.sample_rate;
        let capture = u64::from(capture) * u64::from(rate);
        let room = capture + HOLD_SECONDS * u64::from(rate);
        Heard {
            module,
            channels,
            rate,
            fade: (f64::from(rate) * FADE_SECONDS).round() as u64,
            capture,
            room,
            most_bytes: MAX_WAV_BYTES,
            history: VecDeque::with_capacity(room as usize * channels),
            first: 0,
            until: None,
            unread: Vec::new(),
            marks: VecDeque::new(),
            controls: VecDeque::new(),
            take: None,
            ending: Vec::new(),
            carries: Vec::new(),
            done: false,
            tape,
        }
    }

    fn read(&mut self) {
        self.done = self.tape.is_done();
        while let Some(piece) = self.tape.read() {
            self.unread.push(piece);
        }
    }

    /// Whether the tape is done and everything on it handled.
    fn finished(&self) -> bool {
        self.done && self.unread.is_empty()
    }

    fn handle(
        &mut self,
        folder: &Path,
        controls: &HashMap<u32, Arc<Controls>>,
        reports: &Sender<Report>,
    ) {
        let unread = std::mem::take(&mut self.unread);
        let mut context = Context {
            folder,
            controls,
            reports,
        };
        for piece in &unread {
            match piece.mark {
                Some(mark) => {
                    self.marks.push_back((piece.start, mark));
                    self.apply_marks(&mut context);
                }
                None => self.hear(piece, &mut context),
            }
        }
        self.unread = unread;
        self.unread.clear();
    }

    /// Adds `piece` to what it heard, applying the marks on its samples as
    /// it gets to them, and writes the take that far.
    fn hear(&mut self, piece: &TapePiece, context: &mut Context<'_>) {
        let channels = self.channels;
        let start = piece.start;
        let end = start + piece.frames() as u64;
        let until = *self.until.get_or_insert(start);
        if until == start && self.history.is_empty() {
            self.first = start;
        }
        if start > until && start - until > self.room {
            // Lost for longer than it holds: it starts again from here.
            self.history.clear();
            self.first = start;
            self.until = Some(start);
            self.apply_marks(context);
        }
        // Pieces were lost: silence in their place.
        let mut at = self.until.unwrap_or(start);
        while at < start {
            let next = self.next_mark(start);
            self.push_silence(next - at);
            at = next;
            self.until = Some(at);
            self.apply_marks(context);
        }
        let mut at = self.until.unwrap_or(start).max(start);
        let samples = piece.samples();
        while at < end {
            let next = self.next_mark(end);
            let from = (at - start) as usize * channels;
            let to = (next - start) as usize * channels;
            self.push(&samples[from..to]);
            at = next;
            self.until = Some(at);
            self.apply_marks(context);
        }
        self.write(at.saturating_sub(self.fade), false, context);
        let mut ending = std::mem::take(&mut self.ending);
        ending.retain_mut(|take| {
            if take.end < end {
                self.carries
                    .extend(take.close(self.module, context.reports));
                false
            } else {
                true
            }
        });
        self.ending.append(&mut ending);
    }

    /// The sample of the next mark, if it comes before `end`, or `end`.
    fn next_mark(&self, end: u64) -> u64 {
        let until = self.until.unwrap_or(0);
        self.marks
            .front()
            .map_or(end, |&(at, _)| at.clamp(until, end))
    }

    fn push(&mut self, samples: &[f32]) {
        self.history.extend(samples);
        self.trim();
    }

    fn push_silence(&mut self, frames: u64) {
        let samples = frames as usize * self.channels;
        self.history.extend(std::iter::repeat_n(0.0, samples));
        self.trim();
    }

    fn trim(&mut self) {
        let room = self.room as usize * self.channels;
        if self.history.len() > room {
            let over = self.history.len() - room;
            let over = over.div_ceil(self.channels) * self.channels;
            self.history.drain(..over);
            self.first += (over / self.channels) as u64;
        }
    }

    /// The frame heard on `sample`, or silence if it is not held.
    fn frame(&self, sample: u64) -> &[f32] {
        const SILENCE: [f32; 2] = [0.0; 2];
        if sample < self.first {
            return &SILENCE[..self.channels];
        }
        let index = (sample - self.first) as usize * self.channels;
        let (front, back) = self.history.as_slices();
        if index + self.channels <= front.len() {
            &front[index..index + self.channels]
        } else if index >= front.len() && index - front.len() + self.channels <= back.len() {
            let index = index - front.len();
            &back[index..index + self.channels]
        } else {
            &SILENCE[..self.channels]
        }
    }

    /// Applies every mark on a sample it has heard up to. Before it hears
    /// anything, marks wait for the first sample.
    fn apply_marks(&mut self, context: &mut Context<'_>) {
        let Some(until) = self.until else {
            return;
        };
        while let Some(&(at, mark)) = self.marks.front() {
            if at > until {
                return;
            }
            self.marks.pop_front();
            let at = at.min(until).max(self.first);
            match mark {
                TapeMark::Take(action) => self.act(action, at, context),
                TapeMark::Commands(id) => self.controls_at(id, at, context),
            }
        }
    }

    fn act(&mut self, action: TakeAction, at: u64, context: &mut Context<'_>) {
        match action {
            TakeAction::Start => {
                self.stop(at, context);
                let take = Take::open(self, context, at, at, 0.0);
                self.take = take;
            }
            TakeAction::Pause => {
                if self
                    .take
                    .as_ref()
                    .is_some_and(|take| take.stretch.is_some())
                {
                    self.write(at, true, context);
                    if let Some(take) = &mut self.take {
                        take.pause(at);
                    }
                }
            }
            TakeAction::Resume => {
                if let Some(take) = &mut self.take {
                    take.resume(at);
                }
            }
            TakeAction::Stop => self.stop(at, context),
            TakeAction::Keep => self.keep(at, context),
        }
    }

    /// Ends the take under way on sample `at`.
    fn stop(&mut self, at: u64, context: &mut Context<'_>) {
        if self.take.is_none() {
            return;
        }
        self.write(at, true, context);
        if let Some(mut take) = self.take.take() {
            take.end = at;
            take.finish_audio(context.reports);
            self.ending.push(take);
        }
    }

    /// Keeps the last `capture` frames before `at` as a take of their own.
    fn keep(&mut self, at: u64, context: &mut Context<'_>) {
        let from = at.saturating_sub(self.capture).max(self.first);
        if self.capture == 0 || from >= at {
            return;
        }
        let ago = (self.until.unwrap_or(at) - from) as f64 / f64::from(self.rate);
        let Some(mut take) = Take::open(self, context, from, at, ago) else {
            return;
        };
        for (sample, controls) in &self.controls {
            if *sample >= from {
                take.log(*sample, controls, self.rate, context.reports);
            }
        }
        self.write_take(&mut take, at, true, context);
        take.end = at;
        take.finish_audio(context.reports);
        self.ending.push(take);
    }

    fn controls_at(&mut self, id: u32, at: u64, context: &mut Context<'_>) {
        let Some(controls) = context.controls.get(&id).cloned() else {
            return;
        };
        if self.capture > 0 {
            self.controls.push_back((at, Arc::clone(&controls)));
            let from = at.saturating_sub(self.capture);
            while self
                .controls
                .front()
                .is_some_and(|&(sample, _)| sample < from)
            {
                self.controls.pop_front();
            }
        }
        let rate = self.rate;
        let takes = self.take.iter_mut().chain(
            self.ending
                .iter_mut()
                .filter(|take| take.start <= at && at <= take.end),
        );
        for take in takes {
            take.log(at, &controls, rate, context.reports);
        }
    }

    /// Writes the take under way up to sample `until`, fading out on it if
    /// it is a `cut`.
    fn write(&mut self, until: u64, cut: bool, context: &mut Context<'_>) {
        if let Some(mut take) = self.take.take() {
            self.write_take(&mut take, until, cut, context);
            self.take = Some(take);
        }
    }

    fn write_take(&mut self, take: &mut Take, until: u64, cut: bool, context: &mut Context<'_>) {
        if take.stretch.is_none() {
            return;
        }
        let fade = self.fade.max(1) as f32;
        let bytes = (self.channels * 4) as u64;
        while take.written < until {
            let sample = take.written;
            if take.bytes + bytes > self.most_bytes {
                // It goes on in a take of its own, without a cut.
                let Some(mut next) = Take::open(self, context, sample, sample, 0.0) else {
                    take.failed = true;
                    return;
                };
                take.end = sample;
                take.finish_audio(context.reports);
                next.fades_in = sample.saturating_sub(self.fade);
                next.project = take.project.clone();
                next.write_project(context.reports);
                std::mem::swap(take, &mut next);
                self.ending.push(next);
                continue;
            }
            let fade_in = ((sample - take.fades_in) as f32 / fade).min(1.0);
            let fade_out = if cut {
                ((until - 1 - sample) as f32 / fade).min(1.0)
            } else {
                1.0
            };
            let frame = self.frame(sample);
            take.write_frame(frame, fade_in * fade_out, context.reports);
            take.written += 1;
        }
    }

    fn update(&mut self, reports: &Sender<Report>) {
        for take in self.take.iter_mut().chain(self.ending.iter_mut()) {
            take.update(reports);
        }
    }

    /// Ends the take under way where the tape ends, and writes every take.
    fn end(&mut self, folder: &Path, reports: &Sender<Report>) {
        let controls = HashMap::new();
        let mut context = Context {
            folder,
            controls: &controls,
            reports,
        };
        let until = self.until.unwrap_or(0);
        // Of what was asked on samples it never heard, only keeping still
        // has something to keep.
        while let Some((_, mark)) = self.marks.pop_front() {
            if mark == TapeMark::Take(TakeAction::Keep) {
                self.keep(until, &mut context);
            }
        }
        self.stop(until, &mut context);
        for mut take in std::mem::take(&mut self.ending) {
            self.carries.extend(take.close(self.module, reports));
        }
    }
}

struct Context<'a> {
    folder: &'a Path,
    controls: &'a HashMap<u32, Arc<Controls>>,
    reports: &'a Sender<Report>,
}

type WavFile = hound::WavWriter<BufWriter<File>>;

struct Take {
    /// Where it is written.
    folder: PathBuf,
    /// Its folder inside `recordings/`.
    name: String,
    wav: Option<WavFile>,
    controls: Option<BufWriter<File>>,
    /// The first sample it holds.
    start: u64,
    /// The sample its project is from: where it started, or was kept.
    at: u64,
    /// The sample it ended on, once it ended.
    end: u64,
    project: Option<Arc<ProjectText>>,
    /// The sample the stretch it records started on; `None` while paused.
    stretch: Option<u64>,
    /// The sample its sound fades in from.
    fades_in: u64,
    /// Its frames before that stretch.
    before: u64,
    /// The sample up to which it is written.
    written: u64,
    bytes: u64,
    failed: bool,
    /// Where it goes once written.
    carry: Option<(Carry, PathBuf)>,
}

impl Take {
    /// A take of `heard` recording from sample `start`, whose project is
    /// the one at sample `at`, in a folder named after the moment
    /// `seconds_ago` seconds ago.
    fn open(
        heard: &Heard,
        context: &mut Context<'_>,
        start: u64,
        at: u64,
        seconds_ago: f64,
    ) -> Option<Take> {
        let recorder = heard.module.to_string();
        let recordings = context.folder.join(RECORDINGS);
        let folder = free_folder(&recordings.join(&recorder).join(stamp(seconds_ago)));
        let name = folder
            .strip_prefix(&recordings)
            .map(|inside| inside.to_string_lossy().into_owned())
            .unwrap_or_default();
        let spec = hound::WavSpec {
            channels: heard.channels as u16,
            sample_rate: heard.rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let opened = fs::create_dir_all(&folder)
            .and_then(|()| {
                hound::WavWriter::create(folder.join(format!("{recorder}.wav")), spec)
                    .map_err(io::Error::other)
            })
            .and_then(|wav| Ok((wav, File::create(folder.join(CONTROLS))?)));
        match opened {
            Ok((wav, controls)) => Some(Take {
                folder,
                name,
                wav: Some(wav),
                controls: Some(BufWriter::new(controls)),
                start,
                at,
                end: u64::MAX,
                project: None,
                stretch: Some(start),
                fades_in: start,
                before: 0,
                written: start,
                bytes: 0,
                failed: false,
                carry: None,
            }),
            Err(error) => {
                let _ = context.reports.send(Report::Failed(format!(
                    "starting a take in {}: {error}",
                    folder.display()
                )));
                None
            }
        }
    }

    fn pause(&mut self, at: u64) {
        if let Some(stretch) = self.stretch.take() {
            self.before += at.saturating_sub(stretch);
        }
    }

    fn resume(&mut self, at: u64) {
        if self.stretch.is_none() {
            self.stretch = Some(at);
            self.fades_in = at;
            self.written = at;
        }
    }

    /// The frame of the take that sample `at` is on.
    fn frame_at(&self, at: u64) -> u64 {
        match self.stretch {
            Some(stretch) => self.before + at.saturating_sub(stretch),
            None => self.before,
        }
    }

    fn write_frame(&mut self, frame: &[f32], gain: f32, reports: &Sender<Report>) {
        if self.failed {
            return;
        }
        let Some(wav) = &mut self.wav else {
            return;
        };
        for &sample in frame {
            if let Err(error) = wav.write_sample(sample * gain) {
                self.fail("writing", io::Error::other(error), reports);
                return;
            }
        }
        self.bytes += (frame.len() * 4) as u64;
    }

    /// Writes `controls`, which took effect on sample `at`, to its log, and
    /// its project if they came with the one it keeps.
    fn log(&mut self, at: u64, controls: &Controls, rate: u32, reports: &Sender<Report>) {
        if self.project.is_none() && at == self.at {
            if let Some(project) = &controls.project {
                self.project = Some(Arc::clone(project));
                self.write_project(reports);
            }
        }
        if self.failed {
            return;
        }
        let frame = self.frame_at(at);
        let seconds = frame as f64 / f64::from(rate);
        let Some(file) = &mut self.controls else {
            return;
        };
        for line in &controls.lines {
            let fields = line.strip_prefix('{').unwrap_or(line);
            let written = writeln!(
                file,
                "{{\"frame\":{frame},\"seconds\":{seconds:.6},{fields}"
            );
            if let Err(error) = written {
                self.fail("writing", error, reports);
                return;
            }
        }
    }

    fn write_project(&mut self, reports: &Sender<Report>) {
        let Some(project) = &self.project else {
            return;
        };
        let mut written = fs::write(project::file_path(&self.folder), &project.trama);
        if let (Ok(()), Some(gear)) = (&written, &project.gear) {
            written = fs::write(project::gear_path(&self.folder), gear);
        }
        if let Err(error) = written {
            self.fail("writing the project into", error, reports);
        }
    }

    /// Brings its files on disk up to date.
    fn update(&mut self, reports: &Sender<Report>) {
        if self.failed {
            return;
        }
        let wav = self
            .wav
            .as_mut()
            .map(|wav| wav.flush().map_err(io::Error::other));
        let controls = self.controls.as_mut().map(Write::flush);
        if let Some(Err(error)) = wav.or(controls) {
            self.fail("writing", error, reports);
        }
    }

    /// Writes the last of its audio.
    fn finish_audio(&mut self, reports: &Sender<Report>) {
        if let Some(wav) = self.wav.take() {
            if let Err(error) = wav.finalize() {
                if !self.failed {
                    self.fail("writing", io::Error::other(error), reports);
                }
            }
        }
    }

    /// Writes the last of it and says so. Returns where it goes, if it
    /// goes elsewhere.
    fn close(
        &mut self,
        module: ModuleId,
        reports: &Sender<Report>,
    ) -> Option<(Carry, PathBuf, PathBuf)> {
        self.finish_audio(reports);
        if let Some(mut controls) = self.controls.take() {
            if let Err(error) = controls.flush() {
                self.fail("writing", error, reports);
            }
        }
        if !self.failed {
            let _ = reports.send(Report::Written {
                module,
                folder: self.folder.clone(),
                name: self.name.clone(),
            });
        }
        self.carry
            .take()
            .map(|(carry, to)| (carry, self.folder.clone(), to))
    }

    fn fail(&mut self, doing: &str, error: io::Error, reports: &Sender<Report>) {
        self.failed = true;
        let _ = reports.send(Report::Failed(format!(
            "{doing} {}: {error}",
            self.folder.display()
        )));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use trama_engine::{Engine, EngineConfig};
    use trama_protocol::{EngineCommand, EnginePatch, GraphDescription, NodeId, NodeKind};

    use super::*;

    #[test]
    fn a_take_too_long_for_one_file_goes_on_in_another_without_a_cut() {
        let folder = tempfile::tempdir().unwrap();
        let mut engine = Engine::new(EngineConfig::new(48_000));
        let mut graph = GraphDescription::new();
        let input = graph.add(NodeId(1), NodeKind::AudioInput { channel: 0 });
        let recorder = graph.add(NodeId(2), NodeKind::Recorder { channels: 1 });
        graph.connect(input.jack(0), recorder.jack(0));
        engine
            .controller
            .set_patch(&EnginePatch::from(graph))
            .unwrap();
        let tape = engine.controller.take_tapes().pop().unwrap();
        let mut heard = Heard::new(tape, ModuleId::new("rec").unwrap(), 0);
        heard.most_bytes = 4 * 1000;
        let (reports, written) = crossbeam_channel::unbounded();

        let mut position = 0_u64;
        let mut run = |engine: &mut Engine, frames: u64| {
            for _ in 0..frames / 256 {
                let input: Vec<f32> = (position..position + 256)
                    .map(|i| ((i % 97) as f32 / 97.0) - 0.5)
                    .collect();
                engine
                    .processor
                    .process(&input, 1, &mut [0.0; 256], 1, Instant::now());
                position += 256;
            }
        };
        run(&mut engine, 512);
        let take = |action| EngineCommand::Take {
            node: NodeId(2),
            action,
        };
        engine.controller.send(take(TakeAction::Start)).unwrap();
        run(&mut engine, 256 * 12);
        engine.controller.send(take(TakeAction::Stop)).unwrap();
        run(&mut engine, 512);
        let controls = HashMap::new();
        for _ in 0..2 {
            heard.read();
            heard.handle(folder.path(), &controls, &reports);
        }
        heard.end(folder.path(), &reports);

        let mut takes: Vec<PathBuf> = written
            .try_iter()
            .map(|report| match report {
                Report::Written { folder, .. } => folder,
                Report::Failed(error) => panic!("{error}"),
            })
            .collect();
        takes.sort();
        assert_eq!(takes.len(), 4, "3072 frames, 1000 to a file");
        let mut samples = Vec::new();
        for take in &takes {
            let reader = hound::WavReader::open(take.join("rec.wav")).unwrap();
            samples.extend(reader.into_samples::<f32>().map(Result::unwrap));
        }
        assert_eq!(samples.len(), 256 * 12);
        let heard_at = |sample: u64| ((sample % 97) as f32 / 97.0) - 0.5;
        // Only the take's own ends fade.
        for (frame, sample) in samples.iter().enumerate().skip(480).take(2100) {
            assert_eq!(*sample, heard_at(512 + frame as u64), "frame {frame}");
        }
        assert_eq!((samples[0], samples[256 * 12 - 1]), (0.0, 0.0));
    }
}
