// SPDX-License-Identifier: GPL-3.0-or-later

//! The samples of a project: audio files in its `samples/` folder, which
//! its samplers play.
//!
//! - A sample is a WAV, AIFF or FLAC file of integers or floats, up to
//!   [`MAX_SECONDS`] long. Of a file with more than two channels, the first
//!   two are played. It is named by its path inside `samples/`, with `/`
//!   between folders.
//! - [`import`] copies files, and every audio file in folders, into
//!   `samples/`: a folder keeps its name and the folders inside it. Hidden
//!   files and files of other kinds are left out; a name taken by another
//!   file gets a number, and a file already there is not copied again. A
//!   file is copied whole beside its place and then linked into it, so a
//!   crash never leaves half a file under its name, and nothing is written
//!   over. Imports run one at a time.
//! - [`decode`] reads a file whole, and [`convert`] takes it to the
//!   engine's sample rate. Both take time, so they run off the project's
//!   thread.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Component, Path, PathBuf};

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Async, FixedAsync, Resampler, SincInterpolationParameters, WindowFunction};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as DecodeError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// The folder of a project's samples.
pub const SAMPLES: &str = "samples";

/// The longest sample, in seconds: ten minutes.
pub const MAX_SECONDS: u64 = 600;

/// The extensions of the files Trama reads as samples, in lowercase.
const EXTENSIONS: [&str; 6] = ["wav", "wave", "aif", "aiff", "aifc", "flac"];

/// Taps of the filter that converts sample rates: aliasing and the loss of
/// high end stay inaudible.
const SINC_LEN: usize = 128;

/// Frames converted at once.
const CHUNK_FRAMES: usize = 4096;

/// What a sample is, as its file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleInfo {
    /// The channels Trama plays: 1 or 2.
    pub channels: u8,
    pub sample_rate: u32,
    pub frames: u64,
}

impl SampleInfo {
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / f64::from(self.sample_rate.max(1))
    }
}

/// A sample read whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    pub info: SampleInfo,
    /// Its frames, with `info.channels` channels each, interleaved.
    pub samples: Vec<f32>,
}

/// Where the sample `name` of the project in `folder` is.
pub fn path(folder: &Path, name: &str) -> PathBuf {
    folder.join(SAMPLES).join(name)
}

/// Whether `name` can name a sample: a path inside `samples/`, of folders
/// and a file that are not hidden.
pub fn check_name(name: &str) -> Result<(), String> {
    let path = Path::new(name);
    let fine = !name.is_empty()
        && path.components().all(|part| match part {
            Component::Normal(part) => !part.to_string_lossy().starts_with('.'),
            _ => false,
        });
    if fine {
        Ok(())
    } else {
        Err(format!(
            "{name:?}: a sample is named by its path inside samples/, such as kicks/808.wav"
        ))
    }
}

/// Whether `path` names a file of a kind Trama reads as a sample.
pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| EXTENSIONS.contains(&extension.to_lowercase().as_str()))
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

/// The file at `path`, ready to read its audio track.
fn open(path: &Path) -> Result<Box<dyn FormatReader>, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|error| match error {
            DecodeError::Unsupported(_) => "it is no WAV, AIFF or FLAC file".to_string(),
            error => error.to_string(),
        })
}

/// What the header of the file at `path` says, if Trama can play it.
fn read_info(reader: &dyn FormatReader) -> Result<(u32, usize, SampleInfo), String> {
    let track = reader
        .default_track(TrackType::Audio)
        .ok_or("it holds no audio")?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or("it holds no audio")?;
    let sample_rate = params
        .sample_rate
        .filter(|&rate| rate > 0)
        .ok_or("it says no sample rate")?;
    let channels = params
        .channels
        .as_ref()
        .map(|channels| channels.count())
        .filter(|&count| count > 0)
        .ok_or("it says no channels")?;
    let info = SampleInfo {
        channels: channels.min(2) as u8,
        sample_rate,
        frames: track.num_frames.unwrap_or(0),
    };
    check_length(&info)?;
    Ok((track.id, channels, info))
}

fn check_length(info: &SampleInfo) -> Result<(), String> {
    if info.frames > MAX_SECONDS * u64::from(info.sample_rate) {
        Err(format!("it is longer than {} minutes", MAX_SECONDS / 60))
    } else {
        Ok(())
    }
}

/// What the file at `path` is, from its header, if Trama can play it.
pub fn probe(path: &Path) -> Result<SampleInfo, String> {
    let reader = open(path)?;
    let (_, _, info) = read_info(reader.as_ref())?;
    if info.frames == 0 {
        // The header does not say: count them.
        return decode(path).map(|decoded| decoded.info);
    }
    Ok(info)
}

/// The whole audio of the file at `path`: its first two channels, as
/// floats from -1.0 to 1.0.
pub fn decode(path: &Path) -> Result<Decoded, String> {
    let mut reader = open(path)?;
    let (track, channels, mut info) = read_info(reader.as_ref())?;
    let params = reader
        .tracks()
        .iter()
        .find(|t| t.id == track)
        .and_then(|t| t.codec_params.as_ref())
        .and_then(|params| params.audio())
        .ok_or("it holds no audio")?
        .clone();
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|error| error.to_string())?;
    let kept = usize::from(info.channels);
    let limit = MAX_SECONDS as usize * info.sample_rate as usize * kept;
    let mut samples = Vec::with_capacity((info.frames as usize * kept).min(limit));
    let mut packet_samples: Vec<f32> = Vec::new();
    loop {
        let packet = match reader.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(DecodeError::IoError(error)) if error.kind() == io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(error) => return Err(error.to_string()),
        };
        if packet.track_id != track {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(audio) => {
                audio.copy_to_vec_interleaved(&mut packet_samples);
                for frame in packet_samples.chunks_exact(channels) {
                    samples.extend_from_slice(&frame[..kept]);
                }
            }
            // A damaged packet is skipped, as players do.
            Err(DecodeError::DecodeError(_)) => {}
            Err(error) => return Err(error.to_string()),
        }
        if samples.len() > limit {
            break;
        }
    }
    info.frames = (samples.len() / kept) as u64;
    check_length(&info)?;
    if info.frames == 0 {
        return Err("it holds no audio".into());
    }
    Ok(Decoded { info, samples })
}

/// `decoded`'s frames at `rate` Hz, as long in time as they were.
pub fn convert(decoded: &Decoded, rate: u32) -> Result<Vec<f32>, String> {
    let from = decoded.info.sample_rate;
    let channels = usize::from(decoded.info.channels);
    let frames = decoded.samples.len() / channels;
    if from == rate || frames == 0 {
        return Ok(decoded.samples.clone());
    }
    let failed =
        |error: &dyn std::fmt::Display| format!("converting from {from} Hz to {rate} Hz: {error}");
    let mut resampler = Async::<f32>::new_sinc(
        f64::from(rate) / f64::from(from),
        1.0,
        &SincInterpolationParameters::new(SINC_LEN, WindowFunction::BlackmanHarris2),
        CHUNK_FRAMES,
        channels,
        FixedAsync::Input,
    )
    .map_err(|e| failed(&e))?;
    let room = resampler.process_all_needed_output_len(frames);
    let mut out = vec![0.0; room * channels];
    let input =
        InterleavedSlice::new(&decoded.samples, channels, frames).map_err(|e| failed(&e))?;
    let mut output = InterleavedSlice::new_mut(&mut out, channels, room).map_err(|e| failed(&e))?;
    let (_, written) = resampler
        .process_all_into_buffer(&input, &mut output, frames, None)
        .map_err(|e| failed(&e))?;
    // Its own count rounds up, which a ratio that is not exact makes a
    // frame too many.
    let exact = (frames as u64 * u64::from(rate) + u64::from(from) / 2) / u64::from(from);
    out.truncate(written.min(exact as usize) * channels);
    Ok(out)
}

/// Every sample in the project in `folder`, by name, and what is wrong
/// with the audio files it cannot play.
pub fn scan(folder: &Path) -> (BTreeMap<String, SampleInfo>, Vec<String>) {
    let mut samples = BTreeMap::new();
    let mut problems = Vec::new();
    let root = folder.join(SAMPLES);
    for file in files_in(&root) {
        let Some(name) = name_in(&root, &file) else {
            continue;
        };
        match probe(&file) {
            Ok(info) => {
                samples.insert(name, info);
            }
            Err(error) => problems.push(format!("{}: {error}", file.display())),
        }
    }
    (samples, problems)
}

/// The audio files in `folder` and the folders inside it, in order,
/// leaving out hidden ones and links to folders.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(folder) else {
        return found;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if is_hidden(&path) {
            continue;
        }
        let Ok(kind) = fs::symlink_metadata(&path).map(|m| m.file_type()) else {
            continue;
        };
        if kind.is_dir() {
            found.extend(files_in(&path));
        } else if is_audio(&path) && path.is_file() {
            found.push(path);
        }
    }
    found
}

/// The name of `file` inside `root`, with `/` between folders, if it is
/// text.
fn name_in(root: &Path, file: &Path) -> Option<String> {
    let relative = file.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = relative.iter().map(|part| part.to_str()).collect();
    Some(parts?.join("/"))
}

/// What an import did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Imported {
    /// The samples it imported, by name, and those already there.
    pub samples: Vec<(String, SampleInfo)>,
    /// The audio files it left out, and why.
    pub skipped: Vec<(PathBuf, String)>,
}

/// Copies the files of `paths`, and every audio file in the folders of
/// `paths`, into the samples of the project in `folder`.
pub fn import(paths: &[PathBuf], folder: &Path) -> Imported {
    let root = folder.join(SAMPLES);
    let mut imported = Imported::default();
    for path in paths {
        let inside = fs::canonicalize(path)
            .ok()
            .zip(fs::canonicalize(&root).ok())
            .is_some_and(|(path, root)| path.starts_with(root));
        if inside {
            imported.skipped.push((
                path.clone(),
                "it is in the project's samples already".into(),
            ));
            continue;
        }
        let Some(base) = path.file_name().and_then(|name| name.to_str()) else {
            imported
                .skipped
                .push((path.clone(), "its name is not text".into()));
            continue;
        };
        if is_hidden(path) {
            imported.skipped.push((path.clone(), "it is hidden".into()));
            continue;
        }
        if path.is_dir() {
            for file in files_in(path) {
                match name_in(path, &file) {
                    Some(name) => {
                        import_file(&file, &root, &format!("{base}/{name}"), &mut imported)
                    }
                    None => imported.skipped.push((file, "its name is not text".into())),
                }
            }
        } else if !path.is_file() {
            imported
                .skipped
                .push((path.clone(), "there is no such file or folder".into()));
        } else if !is_audio(path) {
            imported
                .skipped
                .push((path.clone(), "it is no WAV, AIFF or FLAC file".into()));
        } else {
            import_file(path, &root, base, &mut imported);
        }
    }
    imported
}

/// Copies `file` into `root` as `name`, or as `name` with a number if
/// another file has that name.
fn import_file(file: &Path, root: &Path, name: &str, imported: &mut Imported) {
    let info = match probe(file) {
        Ok(info) => info,
        Err(error) => {
            imported.skipped.push((file.to_path_buf(), error));
            return;
        }
    };
    match copy_in(file, root, name) {
        Ok(name) => imported.samples.push((name, info)),
        Err(error) => imported
            .skipped
            .push((file.to_path_buf(), format!("copying it: {error}"))),
    }
}

/// Copies `file` into `root` under `name`, or the first of `name-2`,
/// `name-3`... that is free or already holds the same file. Returns the
/// name it has there.
fn copy_in(file: &Path, root: &Path, name: &str) -> io::Result<String> {
    let wanted = root.join(name);
    let folder = wanted.parent().unwrap_or(root).to_path_buf();
    fs::create_dir_all(&folder)?;
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.ends_with('/') && !stem.is_empty() => {
            (stem, format!(".{extension}"))
        }
        _ => (name, String::new()),
    };
    let file_name = wanted.file_name().unwrap_or_default().to_string_lossy();
    let temporary = folder.join(format!(".{file_name}.importing"));
    fs::copy(file, &temporary)?;
    let result = (1..).find_map(|number| {
        let name = match number {
            1 => name.to_string(),
            n => format!("{stem}-{n}{extension}"),
        };
        let target = root.join(&name);
        match fs::hard_link(&temporary, &target) {
            Ok(()) => Some(Ok(name)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists || target.exists() => {
                match same_content(&temporary, &target) {
                    Ok(true) => Some(Ok(name)),
                    Ok(false) => None,
                    Err(error) => Some(Err(error)),
                }
            }
            // A file system without links, such as a drive formatted for
            // any computer: imports run one at a time, so nothing takes
            // the name meanwhile.
            Err(_) => Some(fs::rename(&temporary, &target).map(|()| name)),
        }
    });
    let _ = fs::remove_file(&temporary);
    result.unwrap_or_else(|| Err(io::Error::other("no free name")))
}

fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let length = fs::metadata(a)?.len();
    if length != fs::metadata(b)?.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (
        BufReader::new(File::open(a)?),
        BufReader::new(File::open(b)?),
    );
    let (mut left, mut right) = (vec![0; 64 * 1024], vec![0; 64 * 1024]);
    let mut remaining = length;
    while remaining > 0 {
        let piece = remaining.min(left.len() as u64) as usize;
        a.read_exact(&mut left[..piece])?;
        b.read_exact(&mut right[..piece])?;
        if left[..piece] != right[..piece] {
            return Ok(false);
        }
        remaining -= piece as u64;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(path: &Path, channels: u16, rate: u32, frames: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..frames * usize::from(channels) {
            writer.write_sample((i % 100) as i16 * 100).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn names_are_paths_inside_samples() {
        for good in ["kick.wav", "kicks/808.wav", "a b/c.aif"] {
            assert!(check_name(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "/kick.wav",
            "../kick.wav",
            "kicks/../x.wav",
            ".hidden.wav",
            "./x",
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert!(is_audio(Path::new("x.WAV")) && is_audio(Path::new("x.aif")));
        assert!(!is_audio(Path::new("x.mp3")) && !is_audio(Path::new("wav")));
    }

    #[test]
    fn a_wav_file_reads_back_as_it_was_written() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("stereo.wav");
        wav(&path, 2, 44_100, 1000);
        let info = probe(&path).unwrap();
        assert_eq!(
            info,
            SampleInfo {
                channels: 2,
                sample_rate: 44_100,
                frames: 1000
            }
        );
        let decoded = decode(&path).unwrap();
        assert_eq!(decoded.samples.len(), 2000);
        assert_eq!(decoded.samples[1], 100.0 / 32768.0);
    }

    #[test]
    fn wav_aiff_and_flac_read_alike() {
        let sounds = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sounds");
        let [wav, aiff, flac] = ["tone.wav", "tone.aif", "tone.flac"]
            .map(|name| decode(&sounds.join(name)).unwrap_or_else(|e| panic!("{name}: {e}")));
        assert_eq!(
            wav.info,
            SampleInfo {
                channels: 2,
                sample_rate: 44_100,
                frames: 2205
            }
        );
        assert_eq!(aiff, wav);
        assert_eq!(flac, wav);
        assert_eq!(probe(&sounds.join("tone.flac")).unwrap(), wav.info);
        // Left louder than right, as the file was made.
        let peak = |side: usize| {
            wav.samples
                .iter()
                .skip(side)
                .step_by(2)
                .fold(0.0_f32, |peak, s| peak.max(s.abs()))
        };
        assert!((peak(0) - 0.5).abs() < 0.01 && (peak(1) - 0.25).abs() < 0.01);
    }

    #[test]
    fn integers_of_24_bits_read_as_floats() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("deep.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 96_000,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for sample in [0, 1 << 22, -(1 << 22)] {
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();
        assert_eq!(decode(&path).unwrap().samples, [0.0, 0.5, -0.5]);
    }

    #[test]
    fn of_more_than_two_channels_the_first_two_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("four.wav");
        wav(&path, 4, 48_000, 10);
        let decoded = decode(&path).unwrap();
        assert_eq!(decoded.info.channels, 2);
        assert_eq!(decoded.samples.len(), 20);
        // Frame 1 starts at sample 4 of the file.
        assert_eq!(decoded.samples[2], 400.0 / 32768.0);
    }

    #[test]
    fn what_is_not_audio_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes.wav");
        fs::write(&path, "not audio").unwrap();
        assert!(probe(&path).is_err());
        assert!(decode(&path).is_err());
    }

    #[test]
    fn converting_keeps_the_length_in_time_and_the_tone() {
        let rate = 44_100;
        let samples: Vec<f32> = (0..rate)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5)
            .collect();
        let decoded = Decoded {
            info: SampleInfo {
                channels: 1,
                sample_rate: rate,
                frames: u64::from(rate),
            },
            samples,
        };
        let converted = convert(&decoded, 48_000).unwrap();
        assert_eq!(converted.len(), 48_000);
        // Away from the edges, it is the same sine at the new rate.
        // Away from the edges, it is the same sine at the new rate, a
        // fraction of a frame late: the filter's delay is taken off in
        // whole frames.
        let error = |lag: f32| {
            (1000..47_000)
                .map(|i| {
                    let phase = (i as f32 + lag) * 440.0 * std::f32::consts::TAU / 48_000.0;
                    (converted[i] - phase.sin() * 0.5).abs()
                })
                .fold(0.0_f32, f32::max)
        };
        let best = (-10..=10)
            .map(|step| error(step as f32 * 0.05))
            .fold(f32::INFINITY, f32::min);
        assert!(best < 1e-3, "{best}");
        assert_eq!(convert(&decoded, rate).unwrap(), decoded.samples);
    }

    #[test]
    fn importing_copies_folders_and_files_and_leaves_out_the_rest() {
        let source = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let drive = source.path().join("drive");
        wav(&drive.join("tape/track 1.wav"), 2, 44_100, 100);
        wav(&drive.join("drums/kick.wav"), 1, 44_100, 50);
        wav(&drive.join("._kick.wav"), 1, 44_100, 50);
        wav(&drive.join(".hidden/x.wav"), 1, 44_100, 50);
        fs::write(drive.join("readme.txt"), "hello").unwrap();
        fs::write(drive.join("broken.wav"), "not audio").unwrap();
        let single = source.path().join("snare.wav");
        wav(&single, 1, 48_000, 10);

        let imported = import(&[drive.clone(), single.clone()], project.path());
        let names: Vec<&str> = imported.samples.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "drive/drums/kick.wav",
                "drive/tape/track 1.wav",
                "snare.wav"
            ]
        );
        assert_eq!(imported.skipped.len(), 1, "{:?}", imported.skipped);
        assert_eq!(imported.skipped[0].0, drive.join("broken.wav"));
        assert!(path(project.path(), "drive/tape/track 1.wav").is_file());

        // Again: the same files are there already, and are not copied.
        let again = import(std::slice::from_ref(&single), project.path());
        assert_eq!(again.samples[0].0, "snare.wav");
        // Another file of the same name gets a number.
        let other = source.path().join("other/snare.wav");
        wav(&other, 1, 48_000, 20);
        let numbered = import(std::slice::from_ref(&other), project.path());
        assert_eq!(numbered.samples[0].0, "snare-2.wav");

        let (found, problems) = scan(project.path());
        assert_eq!(found.len(), 4);
        assert_eq!(found["snare-2.wav"].frames, 20);
        assert!(problems.is_empty(), "{problems:?}");
        let leftovers = fs::read_dir(project.path().join(SAMPLES))
            .unwrap()
            .flatten()
            .filter(|entry| is_hidden(&entry.path()))
            .count();
        assert_eq!(leftovers, 0);

        // The project's own samples are not imported into themselves.
        let inside = import(&[project.path().join(SAMPLES)], project.path());
        assert!(inside.samples.is_empty() && inside.skipped.len() == 1);
    }
}
