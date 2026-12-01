// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading samples, on threads of their own, so the project never waits
//! for them: one decodes the files samplers play and converts them to the
//! engine's sample rate, the other imports files into a project's samples.
//! Each does its jobs in the order they came, and both report to the
//! project through one queue. An import still under way when the server
//! stops is left behind: it copies each file beside its place first, so
//! nothing half copied takes a sample's name.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crossbeam_channel::{Receiver, Sender};
use trama_engine::Sample;

use crate::samples::{self, Imported};

pub(super) struct Decode {
    /// The sample's name, which the report gives back.
    pub(super) name: String,
    pub(super) path: PathBuf,
    /// The engine's sample rate.
    pub(super) rate: u32,
    /// Which opening of a project asked, so a report for another is told
    /// apart.
    pub(super) opening: u64,
}

pub(super) struct Import {
    pub(super) id: u64,
    pub(super) paths: Vec<PathBuf>,
    /// The project's folder.
    pub(super) folder: PathBuf,
}

pub(super) enum Report {
    Decoded {
        name: String,
        opening: u64,
        sample: Result<Arc<Sample>, String>,
    },
    Imported {
        id: u64,
        folder: PathBuf,
        imported: Imported,
    },
}

pub(super) struct Reader {
    decodes: Option<Sender<Decode>>,
    imports: Option<Sender<Import>>,
    pub(super) reports: Receiver<Report>,
    decoding: Option<JoinHandle<()>>,
}

impl Reader {
    pub(super) fn start() -> io::Result<Reader> {
        let (decodes, decode_jobs) = crossbeam_channel::unbounded::<Decode>();
        let (imports, import_jobs) = crossbeam_channel::unbounded::<Import>();
        let (reporter, reports) = crossbeam_channel::unbounded();
        let decoding = {
            let reporter = reporter.clone();
            thread::Builder::new()
                .name("decode".into())
                .spawn(move || {
                    for job in decode_jobs {
                        let sample = samples::decode(&job.path).and_then(|decoded| {
                            let channels = decoded.info.channels;
                            let converted = samples::convert(&decoded, job.rate)?;
                            Ok(Arc::new(Sample::new(channels, converted)))
                        });
                        let _ = reporter.send(Report::Decoded {
                            name: job.name,
                            opening: job.opening,
                            sample,
                        });
                    }
                })?
        };
        thread::Builder::new()
            .name("import".into())
            .spawn(move || {
                for job in import_jobs {
                    let imported = samples::import(&job.paths, &job.folder);
                    let _ = reporter.send(Report::Imported {
                        id: job.id,
                        folder: job.folder,
                        imported,
                    });
                }
            })?;
        Ok(Reader {
            decodes: Some(decodes),
            imports: Some(imports),
            reports,
            decoding: Some(decoding),
        })
    }

    pub(super) fn decode(&self, job: Decode) {
        if let Some(decodes) = &self.decodes {
            let _ = decodes.send(job);
        }
    }

    pub(super) fn import(&self, job: Import) {
        if let Some(imports) = &self.imports {
            let _ = imports.send(job);
        }
    }
}

impl Drop for Reader {
    /// Decodes what it was given, then stops.
    fn drop(&mut self) {
        drop(self.decodes.take());
        drop(self.imports.take());
        if let Some(thread) = self.decoding.take() {
            let _ = thread.join();
        }
    }
}
