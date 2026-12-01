// SPDX-License-Identifier: GPL-3.0-or-later

//! The disk, on a thread of its own, so the project never waits for it:
//! the project hands it files to write, copy and remove, and it does them
//! in the order they came.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};

use crossbeam_channel::{Receiver, Sender};
use trama_engine::ClipAudio;

use crate::project::{self, LOOPS};
use crate::samples::SAMPLES;

pub(super) enum Job {
    Text {
        path: PathBuf,
        text: String,
    },
    Clip {
        path: PathBuf,
        audio: ClipAudio,
    },
    Copy {
        from: PathBuf,
        to: PathBuf,
    },
    /// Removes a clip's file, and the folders it leaves empty.
    Remove(PathBuf),
    /// Removes a file, if it is there.
    Delete(PathBuf),
    /// Empties a project's folder of what Trama wrote in it.
    Clear(PathBuf),
    /// Tells back that every job before it is done.
    Mark(u64),
}

pub(super) enum Report {
    Failed(String),
    Done(u64),
}

pub(super) struct Disk {
    jobs: Option<Sender<Job>>,
    pub(super) reports: Receiver<Report>,
    thread: Option<JoinHandle<()>>,
    next_mark: u64,
}

impl Disk {
    pub(super) fn start() -> io::Result<Disk> {
        let (jobs, inbox) = crossbeam_channel::unbounded();
        let (reporter, reports) = crossbeam_channel::unbounded();
        let thread = thread::Builder::new().name("disk".into()).spawn(move || {
            for job in inbox {
                let report = match job {
                    Job::Mark(mark) => Report::Done(mark),
                    job => match run(&job) {
                        Ok(()) => continue,
                        Err(error) => Report::Failed(error),
                    },
                };
                let _ = reporter.send(report);
            }
        })?;
        Ok(Disk {
            jobs: Some(jobs),
            reports,
            thread: Some(thread),
            next_mark: 0,
        })
    }

    pub(super) fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }

    /// Queues a mark, and returns it: [`Report::Done`] with it comes back
    /// once every job sent before it is done.
    pub(super) fn mark(&mut self) -> u64 {
        self.next_mark += 1;
        self.send(Job::Mark(self.next_mark));
        self.next_mark
    }

    /// Does every job sent, then stops.
    pub(super) fn finish(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.finish();
    }
}

/// What went wrong `doing` something to `path`.
fn failed<'a>(doing: &'a str, path: &'a Path) -> impl FnOnce(io::Error) -> String + 'a {
    move |error| format!("{doing} {}: {error}", path.display())
}

fn run(job: &Job) -> Result<(), String> {
    let doing = failed;
    match job {
        Job::Text { path, text } => project::write_text(path, text).map_err(doing("writing", path)),
        Job::Clip { path, audio } => {
            project::write_clip(path, audio).map_err(doing("writing", path))
        }
        Job::Copy { from, to } => {
            if let Some(folder) = to.parent() {
                fs::create_dir_all(folder).map_err(doing("creating", folder))?;
            }
            fs::copy(from, to)
                .map(|_| ())
                .map_err(doing("copying", from))
        }
        Job::Remove(path) => {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(doing("removing", path)(error)),
            }
            // A clip is in `loops/<looper>/`: those two go once they hold
            // nothing.
            for folder in path.ancestors().skip(1).take(2) {
                if fs::remove_dir(folder).is_err() {
                    break;
                }
            }
            Ok(())
        }
        Job::Delete(path) => match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(doing("removing", path)(error)),
        },
        Job::Clear(folder) => {
            for written in [
                folder.join(project::FILE),
                folder.join(project::GEAR_FILE),
                folder.join(LOOPS),
                folder.join(SAMPLES),
            ] {
                let removed = if written.is_dir() {
                    fs::remove_dir_all(&written)
                } else {
                    fs::remove_file(&written)
                };
                match removed {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(doing("removing", &written)(error)),
                }
            }
            Ok(())
        }
        Job::Mark(_) => Ok(()),
    }
}
