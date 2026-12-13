// SPDX-License-Identifier: GPL-3.0-or-later

//! A project is a folder: `trama.yaml` ([`file`](mod@file)), `gear.yaml`
//! ([`gear`]) when it uses devices, in `loops/` a WAV file for each clip
//! a looper recorded, and in `samples/` the files its samplers play
//! ([`crate::samples`]).
//!
//! Every file is written whole to a temporary file next to it and then
//! renamed, so a crash or a power cut leaves the old one or the new one,
//! never half of either.

pub mod file;
pub mod gear;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use file::{Layout, ModuleEntry, ProjectFile, SamplerEntry};
use gear::{AUDIO_IN, AUDIO_OUT, Gear};
use trama_core::{Core, MAIN_CLOCK};
use trama_engine::ClipAudio;
use trama_protocol::ModuleId;

use crate::api::{FolderInfo, FolderList, Sketch, SketchBox};
use crate::samples::{self, SampleInfo};

/// The file of a project, in its folder.
pub const FILE: &str = "trama.yaml";

/// The file of a project's devices, in its folder.
pub const GEAR_FILE: &str = "gear.yaml";

/// The folder of a project's loops: one folder per looper, one file per
/// clip.
pub const LOOPS: &str = "loops";

/// A clip of a looper: the looper, its track and its scene, from 0.
pub type ClipKey = (ModuleId, u8, u8);

pub fn file_path(folder: &Path) -> PathBuf {
    folder.join(FILE)
}

pub fn gear_path(folder: &Path) -> PathBuf {
    folder.join(GEAR_FILE)
}

/// Where the recording of a clip lives in `folder`.
pub fn clip_path(folder: &Path, (looper, track, scene): ClipKey) -> PathBuf {
    folder.join(LOOPS).join(looper.as_str()).join(format!(
        "scene-{}-track-{}.wav",
        u16::from(scene) + 1,
        u16::from(track) + 1
    ))
}

/// Whether `folder` holds a project.
pub fn is_project(folder: &Path) -> bool {
    file_path(folder).is_file()
}

/// The folders inside `folder`, an absolute path, by name: hidden ones and
/// names that are not text are left out.
pub fn folders(folder: &Path) -> Result<FolderList, String> {
    if !folder.is_absolute() {
        return Err(format!("{} is not an absolute path", folder.display()));
    }
    let folder =
        fs::canonicalize(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let entries =
        fs::read_dir(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let mut folders: Vec<FolderInfo> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            (!name.starts_with('.')).then(|| FolderInfo {
                project: is_project(&entry.path()),
                name,
            })
        })
        .collect();
    folders.sort_by_key(|folder| folder.name.to_lowercase());
    Ok(FolderList {
        path: folder.display().to_string(),
        parent: folder.parent().map(|parent| parent.display().to_string()),
        folders,
    })
}

/// The project in `folder`, an absolute path, as the web page's canvas
/// shows it. Only its `trama.yaml` and `gear.yaml` are read, and the
/// project is not checked further: a sketch of one that would not open
/// still shows what it holds.
pub fn sketch(folder: &Path) -> Result<Sketch, String> {
    if !folder.is_absolute() {
        return Err(format!("{} is not an absolute path", folder.display()));
    }
    let folder =
        fs::canonicalize(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let project = read_file(&folder)?;
    let gear = read_gear(&folder)?;
    let place = |name: &str| project.layout.get(name).map(|&[x, y]| (x, y));
    let mut boxes = Vec::new();
    let clock = MAIN_CLOCK.as_str();
    if !project.modules.0.iter().any(|(name, _)| name == clock) {
        boxes.push(SketchBox {
            name: clock.into(),
            kind: "clock".into(),
            device: false,
            place: place(clock),
        });
    }
    for (name, entry) in &project.modules.0 {
        boxes.push(SketchBox {
            name: name.clone(),
            kind: entry.kind().into(),
            device: false,
            place: place(name),
        });
    }
    for (name, entry) in gear.entries() {
        boxes.push(SketchBox {
            name: name.clone(),
            kind: entry.kind_name().into(),
            device: true,
            place: place(name),
        });
    }
    let mut cables: Vec<(String, String)> = Vec::new();
    for connection in &project.connections {
        let Some((from, to)) = connection.cable().split_once("->") else {
            continue;
        };
        let owner = |point: &str| {
            point
                .trim()
                .split('.')
                .next()
                .unwrap_or_default()
                .to_string()
        };
        let (from, to) = (owner(from), owner(to));
        for (name, kind) in [(AUDIO_OUT, "audio-output"), (AUDIO_IN, "audio-input")] {
            if (from == name || to == name) && !boxes.iter().any(|b| b.name == name) {
                boxes.push(SketchBox {
                    name: name.into(),
                    kind: kind.into(),
                    device: true,
                    place: place(name),
                });
            }
        }
        let joined = |a: &str, b: &str| cables.iter().any(|(x, y)| x == a && y == b);
        if from != to && !joined(&from, &to) && !joined(&to, &from) {
            cables.push((from, to));
        }
    }
    Ok(Sketch {
        path: folder.display().to_string(),
        boxes,
        cables,
    })
}

/// A project read from its folder.
pub struct Opened {
    pub core: Core,
    pub gear: Gear,
    pub autosave: bool,
    /// The recordings of its clips, for the engine. Each names its
    /// looper's node in `core`.
    pub clips: Vec<(ClipKey, ClipAudio)>,
    /// The samples in its folder, by name.
    pub samples: BTreeMap<String, SampleInfo>,
    /// What could not be read and was left out.
    pub warnings: Vec<String>,
    /// Where its boxes sit on the web page's canvas.
    pub layout: Layout,
}

/// Reads the project in `folder`, every clip its loopers recorded, and
/// what its samples are. A clip whose file is missing or unreadable is
/// left out, with a warning, and so is a sample of a pad whose file is not
/// among them or is shorter than the pad's region; anything else wrong
/// refuses the whole project.
pub fn open(folder: &Path) -> Result<Opened, String> {
    let path = file_path(folder);
    let mut project = read_file(folder)?;
    let mut gear = read_gear(folder)?;
    let (samples, mut warnings) = samples::scan(folder);
    warnings.extend(project.give_channels_to_synths(&mut gear));
    let mut audio = Vec::new();
    for (name, entry) in &mut project.modules.0 {
        if let ModuleEntry::Sampler(sampler) = entry {
            leave_out_missing(name, sampler, &samples, &mut warnings);
        }
    }
    for (name, entry) in &mut project.modules.0 {
        let ModuleEntry::Looper(looper) = entry else {
            continue;
        };
        let Some(id) = ModuleId::new(name) else {
            continue;
        };
        let channels = looper.channels;
        looper.clips.retain(|clip| {
            let (Some(track), Some(scene)) = (clip.track.checked_sub(1), clip.scene.checked_sub(1))
            else {
                return true;
            };
            let key = (id, track, scene);
            let path = clip_path(folder, key);
            match read_clip(&path) {
                Ok(read) if read.channels == channels => {
                    audio.push((key, read, clip.bars));
                    true
                }
                Ok(read) => {
                    warnings.push(format!(
                        "{} has {} channels and looper {id} {channels}: the clip is left out",
                        path.display(),
                        read.channels
                    ));
                    false
                }
                Err(error) => {
                    warnings.push(format!("{}: {error}; the clip is left out", path.display()));
                    false
                }
            }
        });
    }
    let core = project
        .build(&gear)
        .map_err(|reason| format!("{}: {reason}", path.display()))?;
    let clips = audio
        .into_iter()
        .filter_map(|(key, read, bars)| {
            let (looper, track, scene) = key;
            Some((
                key,
                ClipAudio {
                    node: core.node(looper)?,
                    track,
                    scene,
                    channels: read.channels,
                    sample_rate: read.sample_rate,
                    bars,
                    samples: read.samples,
                },
            ))
        })
        .collect();
    Ok(Opened {
        core,
        gear,
        autosave: project.autosave,
        clips,
        samples,
        warnings,
        layout: project.layout,
    })
}

/// Empties the pads of `sampler`, called `name`, whose file is not among
/// `samples` or ends before their region, saying so in `warnings`.
fn leave_out_missing(
    name: &str,
    sampler: &mut SamplerEntry,
    samples: &BTreeMap<String, SampleInfo>,
    warnings: &mut Vec<String>,
) {
    let fits = |file: &str, start: u64, end: Option<u64>| match samples.get(file) {
        None => Err(format!(
            "{SAMPLES}/{file} is missing",
            SAMPLES = samples::SAMPLES
        )),
        Some(info) if start >= info.frames || end.is_some_and(|end| end > info.frames) => {
            Err(format!(
                "{SAMPLES}/{file} is shorter than its part",
                SAMPLES = samples::SAMPLES
            ))
        }
        Some(_) => Ok(()),
    };
    sampler
        .pads
        .retain(|pad| match fits(&pad.file, pad.start, pad.end) {
            Ok(()) => true,
            Err(reason) => {
                warnings.push(format!(
                    "pad {} of {name}: {reason}; the pad is left empty",
                    pad.pad
                ));
                false
            }
        });
    if let Some(sample) = &sampler.sample {
        if let Err(reason) = fits(&sample.file, sample.start, sample.end) {
            warnings.push(format!("{name}: {reason}; it plays nothing"));
            sampler.sample = None;
        }
    }
}

fn read_file(folder: &Path) -> Result<ProjectFile, String> {
    let path = file_path(folder);
    let text = fs::read_to_string(&path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => {
            format!("{} holds no {FILE}: it is not a project", folder.display())
        }
        _ => format!("reading {}: {error}", path.display()),
    })?;
    ProjectFile::from_yaml(&text).map_err(|reason| format!("{}: {reason}", path.display()))
}

/// The devices of the project in `folder`: none without a `gear.yaml`.
fn read_gear(folder: &Path) -> Result<Gear, String> {
    let path = gear_path(folder);
    match fs::read_to_string(&path) {
        Ok(text) => {
            Gear::from_yaml(&text).map_err(|reason| format!("{}: {reason}", path.display()))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Gear::default()),
        Err(error) => Err(format!("reading {}: {error}", path.display())),
    }
}

/// A WAV file's audio.
pub struct ReadClip {
    pub channels: u8,
    pub sample_rate: u32,
    /// Its frames, the channels of each interleaved, from -1.0 to 1.0.
    pub samples: Vec<f32>,
}

/// Reads a WAV file of 1 or 2 channels, of floats or of 8 to 32-bit
/// integers.
pub fn read_clip(path: &Path) -> Result<ReadClip, String> {
    let mut reader = hound::WavReader::open(path).map_err(|error| error.to_string())?;
    let spec = reader.spec();
    let channels = u8::try_from(spec.channels)
        .ok()
        .filter(|c| (1..=2).contains(c))
        .ok_or_else(|| format!("it has {} channels, and a clip 1 or 2", spec.channels))?;
    let samples: Result<Vec<f32>, _> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect(),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1_u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|sample| sample.map(|s| s as f32 * scale))
                .collect()
        }
    };
    let samples = samples.map_err(|error| error.to_string())?;
    if samples.is_empty() {
        return Err("it holds no audio".into());
    }
    Ok(ReadClip {
        channels,
        sample_rate: spec.sample_rate,
        samples,
    })
}

/// Writes `audio` to `path` as a WAV file of 32-bit floats.
pub fn write_clip(path: &Path, audio: &ClipAudio) -> io::Result<()> {
    write_atomically(path, |file| {
        let spec = hound::WavSpec {
            channels: u16::from(audio.channels.max(1)),
            sample_rate: audio.sample_rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer =
            hound::WavWriter::new(BufWriter::new(file), spec).map_err(io::Error::other)?;
        for &sample in &audio.samples {
            writer.write_sample(sample).map_err(io::Error::other)?;
        }
        writer.finalize().map_err(io::Error::other)
    })
}

/// Writes `text` to `path`.
pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    write_atomically(path, |file| file.write_all(text.as_bytes()))
}

/// Writes a file whole next to `path`, then puts it in its place,
/// creating the folders it is in.
fn write_atomically(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary = folder.join(format!(".{name}.writing"));
    let mut file = File::create(&temporary)?;
    let written = write(&mut file).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = written {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use trama_protocol::NodeId;

    use super::*;

    #[test]
    fn clips_are_named_by_their_place_counting_from_one() {
        let looper = ModuleId::new("loops").unwrap();
        assert_eq!(
            clip_path(Path::new("/song"), (looper, 1, 0)),
            Path::new("/song/loops/loops/scene-1-track-2.wav")
        );
    }

    #[test]
    fn a_clip_reads_back_as_it_was_written() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("loops/a/scene-1-track-1.wav");
        let audio = ClipAudio {
            node: NodeId(1),
            track: 0,
            scene: 0,
            channels: 2,
            sample_rate: 44_100,
            bars: 0,
            samples: (0..2000).map(|i| (i as f32 * 0.01).sin()).collect(),
        };
        write_clip(&path, &audio).unwrap();
        let read = read_clip(&path).unwrap();
        assert_eq!(
            (read.channels, read.sample_rate, read.samples),
            (2, 44_100, audio.samples)
        );
        let names: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["scene-1-track-1.wav"], "no temporary file is left");
    }

    #[test]
    fn a_folder_without_a_project_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let error = open(folder.path()).err().unwrap();
        assert!(error.ends_with("it is not a project"), "{error}");
        write_text(&file_path(folder.path()), "version: 7\n").unwrap();
        let error = open(folder.path()).err().unwrap();
        assert!(error.contains("newer Trama"), "{error}");
    }

    #[test]
    fn a_missing_clip_is_left_out_with_a_warning() {
        let folder = tempfile::tempdir().unwrap();
        write_text(
            &file_path(folder.path()),
            "version: 1\nmodules:\n  loops:\n    kind: looper\n    channels: 1\n    timing: free\n    \
             clips:\n    - scene: 1\n      track: 1\n    - scene: 2\n      track: 1\n",
        )
        .unwrap();
        let looper = ModuleId::new("loops").unwrap();
        let audio = ClipAudio {
            node: NodeId(1),
            track: 0,
            scene: 0,
            channels: 1,
            sample_rate: 48_000,
            bars: 0,
            samples: vec![0.25; 100],
        };
        write_clip(&clip_path(folder.path(), (looper, 0, 0)), &audio).unwrap();
        let opened = open(folder.path()).unwrap();
        assert_eq!(opened.warnings.len(), 1, "{:?}", opened.warnings);
        assert_eq!(opened.clips.len(), 1);
        let (key, clip) = &opened.clips[0];
        assert_eq!(*key, (looper, 0, 0));
        assert_eq!(Some(clip.node), opened.core.node(looper));
        let file = ProjectFile::describe(&opened.core, opened.autosave);
        let Some((_, ModuleEntry::Looper(entry))) = file.modules.0.get(1) else {
            panic!("the looper after the clock");
        };
        assert_eq!(entry.clips.len(), 1, "the missing clip is gone");
    }
}
