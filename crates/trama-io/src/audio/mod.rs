// SPDX-License-Identifier: GPL-3.0-or-later

//! The sound card. This adapter opens an output, and an input when asked,
//! and calls a render function for every block with the input that
//! arrived; audio never passes through the core.
//!
//! cpal opens input and output as two streams. The input reaches the output
//! callback through a cushion, a ring buffer a few blocks deep. On PipeWire
//! any input and output run on one clock, because PipeWire runs them
//! together; elsewhere only the input of the output device itself does. An
//! input on a clock of its own keeps its device's sample rate and is
//! resampled to the output's, by a ratio the cushion's fill steers.
//!
//! On Linux cpal talks to PipeWire directly when it is running, and falls
//! back to ALSA. On macOS it uses CoreAudio.

#[cfg(test)]
mod clocks_apart;
mod cushion;
mod drift;
mod resample;

use std::sync::Arc;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Device, Host, Stream, StreamConfig};
pub use cushion::InputStats;
use cushion::{Counters, CushionReader, CushionWriter};
use resample::InputResampler;

use crate::error::{Error, Result};

/// The most frames the render function gets at once. A longer block from
/// the sound card is rendered in pieces.
const RENDER_FRAMES: usize = 4096;

/// How many frames the cushion holds at most.
const CUSHION_FRAMES: usize = 32_768;

/// The audio system in use and its devices.
pub struct AudioReport {
    pub host: String,
    pub outputs: Vec<DeviceInfo>,
    pub inputs: Vec<DeviceInfo>,
}

pub struct DeviceInfo {
    pub name: String,
    /// The channels Trama opens on it; `None` if the device would not say.
    pub channels: Option<u16>,
    pub is_default: bool,
    /// Not gear of its own: a name for the default device, a program's
    /// stream, a device on the network or in software, or, of a device the
    /// audio system also offers in parts, the whole of an output or the
    /// parts of an input. See [`is_system`].
    pub system: bool,
}

pub fn list_devices() -> Result<AudioReport> {
    let host = cpal::default_host();
    let default_output = host.default_output_device().map(|d| d.to_string());
    let default_input = host.default_input_device().map(|d| d.to_string());
    let outputs: Vec<Device> = host
        .output_devices()
        .map_err(|e| Error::context("listing audio outputs", e))?
        .collect();
    let inputs: Vec<Device> = capture_devices(&host)?.collect();
    let outputs = describe(
        &host,
        outputs,
        default_output.as_deref(),
        Direction::Output,
        |device| device.default_output_config().ok().map(|c| c.channels()),
    );
    let inputs = describe(
        &host,
        inputs,
        default_input.as_deref(),
        Direction::Input,
        |device| device.default_input_config().ok().map(|c| c.channels()),
    );
    Ok(AudioReport {
        host: host.id().to_string(),
        outputs,
        inputs,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    Output,
    Input,
}

fn describe(
    host: &Host,
    devices: Vec<Device>,
    default: Option<&str>,
    direction: Direction,
    channels: impl Fn(&Device) -> Option<u16>,
) -> Vec<DeviceInfo> {
    let parts: Vec<Part> = devices
        .iter()
        .map(|device| {
            let description = device.description().ok();
            Part {
                hardware: !is_pipewire(host)
                    || description
                        .as_ref()
                        .is_some_and(|d| is_hardware(d.interface_type())),
                address: description.and_then(|d| d.address().map(str::to_owned)),
                channels: channels(device),
            }
        })
        .collect();
    let system = is_system(
        &devices.iter().map(|d| d.to_string()).collect::<Vec<_>>(),
        &parts,
        direction,
    );
    devices
        .into_iter()
        .zip(parts)
        .zip(system)
        .map(|((device, part), system)| {
            let name = device.to_string();
            DeviceInfo {
                is_default: default == Some(name.as_str()),
                channels: part.channels,
                name,
                system,
            }
        })
        .collect()
}

/// What the audio system says of a device, to tell gear from the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    /// Whether it is on a bus of the computer: USB, PCI, Bluetooth and the
    /// like. Only PipeWire says, so elsewhere every device is.
    hardware: bool,
    /// Where it is on its hardware, such as an ALSA device; `None` if the
    /// audio system does not say.
    address: Option<String>,
    channels: Option<u16>,
}

/// Which of the devices `names`, described by `parts`, are not gear of
/// their own: a name for the default device, one not on a bus of the
/// computer (a program's stream, a speaker on the network, a device in
/// software), or one of a card's devices offered both whole and in parts.
/// PipeWire splits a card's input or output into parts, and offers the
/// whole too: a device with exactly the channels of two or more others at
/// its address. Of an output the parts are the gear, since each is a pair
/// of jacks to play through; of an input the whole is, since it opens
/// every channel at once, and Trama opens one input.
fn is_system(names: &[String], parts: &[Part], direction: Direction) -> Vec<bool> {
    let whole: Vec<bool> = (0..parts.len())
        .map(|index| is_whole(parts, index))
        .collect();
    // An input's parts give way only to a whole that is gear itself.
    let has_whole = |index: usize| {
        parts[index].address.is_some()
            && (0..parts.len()).any(|other| {
                whole[other]
                    && parts[other].hardware
                    && !is_alias(&names[other])
                    && parts[other].address == parts[index].address
            })
    };
    parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            let split_away = match direction {
                Direction::Output => whole[index],
                Direction::Input => !whole[index] && has_whole(index),
            };
            is_alias(&names[index]) || !part.hardware || split_away
        })
        .collect()
}

/// Whether the device at `index` has exactly the channels of two or more
/// others at its address.
fn is_whole(parts: &[Part], index: usize) -> bool {
    let Some(address) = &parts[index].address else {
        return false;
    };
    let others: Vec<&Part> = parts
        .iter()
        .enumerate()
        .filter(|(other, p)| *other != index && p.address.as_ref() == Some(address))
        .map(|(_, p)| p)
        .collect();
    let together: Option<u16> = others.iter().map(|p| p.channels).sum();
    others.len() >= 2 && together.is_some() && together == parts[index].channels
}

fn is_hardware(interface: cpal::InterfaceType) -> bool {
    use cpal::InterfaceType::{Aggregate, Network, Unknown, Virtual};
    !matches!(interface, Network | Virtual | Aggregate | Unknown)
}

/// Whether `name` is not a device but what the audio system calls the
/// default one, or a device it could not name.
pub fn is_alias(name: &str) -> bool {
    [
        "default",
        "default_sink",
        "default_output",
        "default_input",
        "unknown",
    ]
    .iter()
    .any(|alias| alias.eq_ignore_ascii_case(name))
}

/// Whether the audio system runs every stream on one clock, whatever the
/// devices.
fn one_clock_for_all(host: &Host) -> bool {
    is_pipewire(host)
}

fn is_pipewire(host: &Host) -> bool {
    #[cfg(target_os = "linux")]
    {
        host.id() == cpal::HostId::PipeWire
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = host;
        false
    }
}

/// The devices that capture sound. PipeWire also offers each output as an
/// input that records what plays on it; those are left out, so Trama never
/// records itself.
fn capture_devices(host: &Host) -> Result<impl Iterator<Item = Device>> {
    let skip_outputs = one_clock_for_all(host);
    Ok(host
        .input_devices()
        .map_err(|e| Error::context("listing audio inputs", e))?
        .filter(move |device| !(skip_outputs && device.supports_output())))
}

/// The first device whose name contains `pattern`, ignoring case.
fn matching(mut devices: impl Iterator<Item = Device>, pattern: &str) -> Option<Device> {
    let wanted = pattern.to_lowercase();
    devices.find(|d| d.to_string().to_lowercase().contains(&wanted))
}

/// An output device that has been chosen but not started.
#[derive(Clone)]
pub struct OutputDevice {
    device: Device,
    config: StreamConfig,
    name: String,
}

impl OutputDevice {
    /// The default output, or the first one whose name contains `pattern`
    /// (ignoring case).
    pub fn find(pattern: Option<&str>) -> Result<OutputDevice> {
        let host = cpal::default_host();
        let device = match pattern {
            None => host
                .default_output_device()
                .ok_or_else(|| Error::new("there is no default audio output"))?,
            Some(pattern) => matching(
                host.output_devices()
                    .map_err(|e| Error::context("listing audio outputs", e))?,
                pattern,
            )
            .ok_or_else(|| {
                Error::new(format!(
                    "no audio output matches \"{pattern}\" (see `trama doctor`)"
                ))
            })?,
        };
        let name = device.to_string();
        let supported = device
            .default_output_config()
            .map_err(|e| Error::context(&format!("reading the settings of \"{name}\""), e))?;
        let config = StreamConfig {
            channels: supported.channels(),
            sample_rate: supported.sample_rate(),
            buffer_size: BufferSize::Default,
        };
        Ok(OutputDevice {
            device,
            config,
            name,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn sample_rate(&self) -> u32 {
        self.config.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.config.channels
    }

    /// Asks for blocks of `frames` frames, for the output and for any input
    /// started with it, instead of the system's choice. Starting fails if
    /// the device cannot use that size.
    pub fn set_block_size(&mut self, frames: u32) {
        self.config.buffer_size = BufferSize::Fixed(frames);
    }

    /// Starts the stream, and `input`'s if there is one. `render` runs on
    /// the audio thread for every block: it receives the interleaved input
    /// and its channel count (an empty block and 0 without an input), the
    /// interleaved output to fill and its channel count, and the moment the
    /// block is being computed. It must never allocate, lock or block.
    pub fn start<R>(self, input: Option<InputDevice>, mut render: R) -> Result<AudioOutput>
    where
        R: FnMut(&[f32], usize, &mut [f32], usize, Instant) + Send + 'static,
    {
        let (input_stream, mut reader, counters) = match input {
            Some(mut input) => {
                input.config.buffer_size = self.config.buffer_size;
                let (stream, reader, counters) = input.start()?;
                (Some(stream), Some(reader), Some(counters))
            }
            None => (None, None, None),
        };
        let input_channels = reader.as_ref().map_or(0, CushionReader::channels);
        let mut received = vec![0.0_f32; RENDER_FRAMES * input_channels];
        let output_channels = usize::from(self.config.channels);
        let sample_rate = f64::from(self.config.sample_rate);

        let stream = self
            .device
            .build_output_stream(
                self.config,
                move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                    let now = Instant::now();
                    let frames = data.len() / output_channels;
                    if let Some(reader) = reader.as_mut() {
                        let times = info.timestamp();
                        let heard_after = times.playback.duration_since(times.callback);
                        reader.note_round_trip(heard_after.as_secs_f64(), sample_rate);
                    }
                    let mut done = 0;
                    while done < frames {
                        let len = (frames - done).min(RENDER_FRAMES);
                        // A piece's moment is when it would have started,
                        // so MIDI anchors and the cushion's fill stay true.
                        let at = now + Duration::from_secs_f64(done as f64 / sample_rate);
                        let piece = &mut received[..len * input_channels];
                        if let Some(reader) = reader.as_mut() {
                            reader.read(piece, at);
                        }
                        render(
                            piece,
                            input_channels,
                            &mut data[done * output_channels..(done + len) * output_channels],
                            output_channels,
                            at,
                        );
                        done += len;
                    }
                },
                |error| eprintln!("audio: {error}"),
                None,
            )
            .map_err(|e| Error::context(&format!("opening \"{}\"", self.name), e))?;
        stream
            .play()
            .map_err(|e| Error::context(&format!("starting \"{}\"", self.name), e))?;
        Ok(AudioOutput {
            _output: stream,
            _input: input_stream,
            counters,
        })
    }
}

/// An input device that has been chosen but not started. It opens with
/// every channel the device offers and the block size of the output it
/// starts with. On the output's clock it opens at the output's sample rate;
/// on a clock of its own, at the rate its device runs at, and it is
/// resampled.
#[derive(Clone)]
pub struct InputDevice {
    device: Device,
    config: StreamConfig,
    name: String,
    /// The output's sample rate, when the input is resampled to it.
    resampled_to: Option<u32>,
}

impl InputDevice {
    /// The default input, or the first one whose name contains `pattern`
    /// (ignoring case), to play through `output`.
    pub fn find(pattern: Option<&str>, output: &OutputDevice) -> Result<InputDevice> {
        let host = cpal::default_host();
        let device = match pattern {
            None => host
                .default_input_device()
                .ok_or_else(|| Error::new("there is no default audio input"))?,
            Some(pattern) => matching(capture_devices(&host)?, pattern).ok_or_else(|| {
                Error::new(format!(
                    "no audio input matches \"{pattern}\" (see `trama doctor`)"
                ))
            })?,
        };
        let name = device.to_string();
        let shares_clock = one_clock_for_all(&host) || same_device(&device, &output.device);
        let supported = device
            .default_input_config()
            .map_err(|e| Error::context(&format!("reading the settings of \"{name}\""), e))?;
        // A device on a clock of its own keeps the rate it runs at: asking
        // for another would change it for every program using it.
        let sample_rate = if shares_clock {
            output.config.sample_rate
        } else {
            supported.sample_rate()
        };
        let config = StreamConfig {
            channels: supported.channels(),
            sample_rate,
            buffer_size: BufferSize::Default,
        };
        Ok(InputDevice {
            device,
            config,
            name,
            resampled_to: (!shares_clock).then_some(output.config.sample_rate),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn channels(&self) -> u16 {
        self.config.channels
    }

    pub fn sample_rate(&self) -> u32 {
        self.config.sample_rate
    }

    /// Whether the input runs on a clock of its own, and is resampled to
    /// the output's.
    pub fn is_resampled(&self) -> bool {
        self.resampled_to.is_some()
    }

    fn start(self) -> Result<(Stream, CushionReader, Arc<Counters>)> {
        let channels = usize::from(self.config.channels);
        let (mut writer, reader, counters) = match self.resampled_to {
            None => {
                let (writer, reader, counters) = cushion::cushion(channels, CUSHION_FRAMES);
                (InputWriter::Direct(writer), reader, counters)
            }
            Some(output_rate) => {
                let (writer, reader, counters) =
                    cushion::steered_cushion(channels, CUSHION_FRAMES, output_rate);
                let resampler = InputResampler::new(writer, self.config.sample_rate, output_rate)?;
                (
                    InputWriter::Resampled(Box::new(resampler)),
                    reader,
                    counters,
                )
            }
        };
        let stream = self
            .device
            .build_input_stream(
                self.config,
                move |data: &[f32], info: &cpal::InputCallbackInfo| {
                    let times = info.timestamp();
                    let delay = times.callback.duration_since(times.capture);
                    writer.write(data, Instant::now(), delay.as_secs_f64());
                },
                |error| eprintln!("audio input: {error}"),
                None,
            )
            .map_err(|e| Error::context(&format!("opening \"{}\"", self.name), e))?;
        stream
            .play()
            .map_err(|e| Error::context(&format!("starting \"{}\"", self.name), e))?;
        Ok((stream, reader, counters))
    }
}

/// What the input callback writes into the cushion through.
enum InputWriter {
    Direct(CushionWriter),
    Resampled(Box<InputResampler>),
}

impl InputWriter {
    /// Writes one input block, captured by `at`, which took `delay`
    /// seconds to get from the device to the callback.
    fn write(&mut self, samples: &[f32], at: Instant, delay: f64) {
        match self {
            InputWriter::Direct(writer) => {
                writer.set_input_delay(delay);
                writer.write(samples, at);
            }
            InputWriter::Resampled(resampler) => resampler.write(samples, at, delay),
        }
    }
}

fn same_device(a: &Device, b: &Device) -> bool {
    match (a.id(), b.id()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.to_string() == b.to_string(),
    }
}

/// Running audio streams. Audio stops when this is dropped.
pub struct AudioOutput {
    _output: Stream,
    _input: Option<Stream>,
    counters: Option<Arc<Counters>>,
}

impl AudioOutput {
    /// How the input has fared, if one was opened, and how long its round
    /// trip with the output takes.
    pub fn input_stats(&self) -> Option<InputStats> {
        self.counters.as_ref().map(|counters| counters.stats())
    }
}

#[cfg(test)]
mod tests {
    use super::{Direction, Part, is_alias, is_system};

    fn part(address: &str, channels: u16) -> Part {
        Part {
            hardware: true,
            address: Some(address.into()),
            channels: Some(channels),
        }
    }

    fn names(count: usize) -> Vec<String> {
        (1..=count).map(|n| format!("Card {n}")).collect()
    }

    #[test]
    fn the_whole_of_a_split_output_is_the_systems() {
        let parts = [part("hw:1,0", 2), part("hw:1,0", 2), part("hw:1,0", 4)];
        assert_eq!(
            is_system(&names(3), &parts, Direction::Output),
            [false, false, true]
        );
    }

    #[test]
    fn the_parts_of_a_split_input_are_the_systems() {
        let parts = [
            part("hw:1,0", 1),
            part("hw:1,0", 1),
            part("hw:1,0", 2),
            part("hw:2,0", 2),
        ];
        assert_eq!(
            is_system(&names(4), &parts, Direction::Input),
            [true, true, false, false]
        );
    }

    #[test]
    fn two_ways_to_one_device_are_both_gear() {
        let parts = [part("hw:0,0", 2), part("hw:0,0", 2), part("hw:2,0", 2)];
        for direction in [Direction::Output, Direction::Input] {
            assert_eq!(
                is_system(&names(3), &parts, direction),
                [false, false, false]
            );
        }
    }

    #[test]
    fn what_is_on_no_bus_and_the_default_are_the_systems() {
        let stream = Part {
            hardware: false,
            address: None,
            channels: Some(2),
        };
        let parts = [stream, part("hw:0,0", 2), part("hw:1,0", 2)];
        let names = ["My Player".into(), "default".into(), "Card".into()];
        assert_eq!(
            is_system(&names, &parts, Direction::Input),
            [true, true, false]
        );
    }

    #[test]
    fn the_names_of_the_default_device_are_aliases() {
        for name in ["default_sink", "Default_Output", "default_input", "unknown"] {
            assert!(is_alias(name), "{name}");
        }
        assert!(!is_alias("Studio Card Input 1"));
    }
}
