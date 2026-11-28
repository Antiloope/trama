// SPDX-License-Identifier: GPL-3.0-or-later

//! The recordings of loopers' clips, on their way out of the engine and
//! into it.
//!
//! A clip is copied out a piece per block, so a long one never holds the
//! audio thread up: the controller allocates the copy, the processor fills
//! it and hands it back. A clip is put into a looper's memory when the
//! looper is prepared, off the audio thread.

use trama_protocol::NodeId;

use crate::looper::hermite;

/// The most frames of clips the processor copies in one block.
pub(crate) const COPY_FRAMES_PER_BLOCK: usize = 64 * 1024;

/// The recording a clip holds.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipAudio {
    pub node: NodeId,
    pub track: u8,
    pub scene: u8,
    /// 1 (mono) or 2 (stereo), as the looper's tracks have.
    pub channels: u8,
    pub sample_rate: u32,
    /// The bars it lasts, for a looper that follows a clock; 0 otherwise.
    pub bars: u32,
    /// Its frames, the channels of each interleaved.
    pub samples: Vec<f32>,
}

impl ClipAudio {
    pub fn frames(&self) -> u64 {
        (self.samples.len() / usize::from(self.channels.max(1))) as u64
    }
}

/// A clip asked for could not be copied: it was emptied, recorded again,
/// or its looper left the patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipChanged {
    pub node: NodeId,
    pub track: u8,
    pub scene: u8,
}

/// A copy on its way: the controller allocates `audio.samples` for every
/// frame, and the processor fills them in.
pub(crate) struct ClipCopy {
    pub(crate) audio: ClipAudio,
    /// The frames the clip lasted when the copy was asked for.
    pub(crate) frames: u64,
    pub(crate) copied: u64,
    pub(crate) changed: bool,
}

/// How a copy went in one block.
pub(crate) enum Progress {
    /// The clip is still being written: try again later.
    Waiting,
    /// Some frames are copied, more are left.
    Copied,
    Finished,
    Changed,
}

/// `samples`, `channels` interleaved and recorded at `from` Hz, played at
/// `to` Hz. The clip loops, so its last frames lead into its first, along
/// the same curve the looper plays clips at another speed with.
pub(crate) fn resample(samples: &[f32], channels: usize, from: u32, to: u32) -> Vec<f32> {
    let channels = channels.max(1);
    let frames = samples.len() / channels;
    if from == to || frames == 0 || from == 0 || to == 0 {
        return samples.to_vec();
    }
    let ratio = f64::from(from) / f64::from(to);
    let new_frames = ((frames as f64) / ratio).round().max(1.0) as usize;
    let at = |frame: usize, channel: usize| samples[(frame % frames) * channels + channel];
    let mut out = Vec::with_capacity(new_frames * channels);
    for frame in 0..new_frames {
        let position = frame as f64 * ratio;
        let whole = position.floor() as usize;
        let fraction = (position - position.floor()) as f32;
        for channel in 0..channels {
            let [a, b, c, d] = [frames - 1, 0, 1, 2].map(|offset| at(whole + offset, channel));
            out.push(hermite(a, b, c, d, fraction));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_keeps_the_length_in_time() {
        let samples: Vec<f32> = (0..44_100 * 2).map(|i| (i as f32 * 0.001).sin()).collect();
        let resampled = resample(&samples, 2, 44_100, 48_000);
        assert_eq!(resampled.len(), 48_000 * 2);
        assert_eq!(resample(&samples, 2, 48_000, 48_000), samples);
    }

    #[test]
    fn resampling_passes_through_the_samples_it_lands_on() {
        let samples = [0.0, 1.0, 0.0, -1.0];
        let doubled = resample(&samples, 1, 24_000, 48_000);
        assert_eq!(doubled.len(), 8);
        for (index, sample) in samples.iter().enumerate() {
            assert!((doubled[index * 2] - sample).abs() < 1e-6);
        }
    }
}
