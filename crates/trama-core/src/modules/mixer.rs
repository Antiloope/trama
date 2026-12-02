// SPDX-License-Identifier: GPL-3.0-or-later

//! The mixer: channels, each mono or stereo, with a level, a pan and a
//! mute, summed into a stereo main output with a level and a mute of its
//! own.
//!
//! Inputs, for channel `n` counted from 1: its audio, `in_n` for a mono
//! channel or `in_n_left` and `in_n_right` for a stereo one; `level_n` in
//! decibels (a knob covers -60 to +6); `pan_n`, from -100 (all left) to 100
//! (all right); and `mute_n`, which mutes and unmutes on each press. The
//! main output has `level` and `mute`. Outputs: `out_left`, `out_right`,
//! and the light of every mute, red while muted.
//!
//! A mono channel pans with a -3 dB law: centred, it reaches each side at
//! -3 dB, and it sounds as loud wherever it is panned. A stereo channel's
//! pan is a balance: centred, both sides pass whole; turned right, its left
//! side goes down, to silence at 100, and the other way round. Each
//! channel goes through its level, its pan and its mute; the channels are
//! summed, and the sum goes through the main level and mute. Its engine
//! half is a mixer node, which glides to every change.

use std::f32::consts::FRAC_PI_4;

use trama_protocol::{
    Action, Cell, Color, EngineCommand, Light, MAX_MIXER_CHANNELS, NodeId, NodeKind,
};

use crate::module::{Effects, EngineHalf, Module, Port, PortKind};
use crate::modules::ModuleState;
use crate::modules::gain::gain_from_decibels;
use crate::patch::Curve;

/// How far a pan goes each way: -100 is all left, 100 all right.
pub const MAX_PAN: f32 = 100.0;

/// A level's span, in decibels: what a knob or a fader's travel covers.
const LEVEL_SPAN: (f32, f32) = (-60.0, 6.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerChannel {
    pub stereo: bool,
    /// 0 leaves the audio as it comes, -6 is about half as loud, and it
    /// goes up to the decibels of [`MAX_GAIN`](trama_protocol::MAX_GAIN).
    pub level_db: f32,
    /// -[`MAX_PAN`] to [`MAX_PAN`], 0 in the middle.
    pub pan: f32,
    pub muted: bool,
}

impl MixerChannel {
    /// At 0 dB, centred, and not muted.
    pub fn new(stereo: bool) -> MixerChannel {
        MixerChannel {
            stereo,
            level_db: 0.0,
            pan: 0.0,
            muted: false,
        }
    }

    /// How much of it reaches the left and the right of the main output,
    /// as linear factors.
    fn factors(self) -> [f32; 2] {
        if self.muted {
            return [0.0, 0.0];
        }
        let gain = gain_from_decibels(self.level_db);
        let pan = self.pan / MAX_PAN;
        if self.stereo {
            [gain * (1.0 - pan.max(0.0)), gain * (1.0 + pan.min(0.0))]
        } else {
            let angle = (pan + 1.0) * FRAC_PI_4;
            // All right, the cosine is a hair below 0 rather than 0.
            [gain * angle.cos().max(0.0), gain * angle.sin().max(0.0)]
        }
    }
}

/// What a mixer is added with: its channels, each mono or stereo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerSettings {
    /// 1 to [`MAX_MIXER_CHANNELS`].
    pub channels: u8,
    /// Whether each channel, counted from 0, is stereo. Those past
    /// `channels` count for nothing.
    pub stereo: [bool; MAX_MIXER_CHANNELS],
}

impl Default for MixerSettings {
    /// Four mono channels.
    fn default() -> MixerSettings {
        MixerSettings {
            channels: 4,
            stereo: [false; MAX_MIXER_CHANNELS],
        }
    }
}

/// A mixer as it is: its channels and its main output.
#[derive(Clone, Debug, PartialEq)]
pub struct MixerState {
    pub channels: Vec<MixerChannel>,
    /// The main output's level, in decibels like a channel's.
    pub level_db: f32,
    pub muted: bool,
}

impl From<MixerSettings> for MixerState {
    /// Every channel and the main output at 0 dB, centred, not muted.
    fn from(settings: MixerSettings) -> MixerState {
        MixerState {
            channels: settings
                .stereo
                .iter()
                .take(usize::from(settings.channels))
                .map(|&stereo| MixerChannel::new(stereo))
                .collect(),
            level_db: 0.0,
            muted: false,
        }
    }
}

/// The audio inputs of each channel: mono, then the left and right sides
/// of stereo.
const AUDIO: [[&str; MAX_MIXER_CHANNELS]; 3] = [
    numbered!("in_", ""),
    numbered!("in_", "_left"),
    numbered!("in_", "_right"),
];
const LEVELS: [&str; MAX_MIXER_CHANNELS] = numbered!("level_", "");
const PANS: [&str; MAX_MIXER_CHANNELS] = numbered!("pan_", "");
const MUTES: [&str; MAX_MIXER_CHANNELS] = numbered!("mute_", "");

/// The channel, from 0, whose port in `names` is `port`.
fn channel_of(names: &[&str; MAX_MIXER_CHANNELS], port: &str) -> Option<usize> {
    names.iter().position(|name| *name == port)
}

pub(crate) struct Mixer {
    node: NodeId,
    channels: Vec<MixerChannel>,
    level_db: f32,
    muted: bool,
    ports: Vec<Port>,
}

impl Mixer {
    pub(crate) fn new(node: NodeId, state: MixerState) -> Result<Mixer, &'static str> {
        let MixerState {
            channels,
            level_db,
            muted,
        } = state;
        if channels.is_empty() || channels.len() > MAX_MIXER_CHANNELS {
            return Err("a mixer has 1 to 16 channels");
        }
        if level_db.is_nan() || channels.iter().any(|c| c.level_db.is_nan()) {
            return Err("a level is not a number");
        }
        if channels
            .iter()
            .any(|c| c.pan.is_nan() || c.pan.abs() > MAX_PAN)
        {
            return Err("a pan is -100 to 100");
        }
        let mut ports = Vec::new();
        for (n, channel) in channels.iter().enumerate() {
            if channel.stereo {
                ports.push(Port::input(AUDIO[1][n], PortKind::Audio, true));
                ports.push(Port::input(AUDIO[2][n], PortKind::Audio, true));
            } else {
                ports.push(Port::input(AUDIO[0][n], PortKind::Audio, true));
            }
        }
        let level = |name| {
            Port::input(name, PortKind::Control, false).ranged(
                LEVEL_SPAN.0,
                LEVEL_SPAN.1,
                Curve::Linear,
            )
        };
        for n in 0..channels.len() {
            ports.extend([
                level(LEVELS[n]),
                Port::input(PANS[n], PortKind::Control, false).ranged(
                    -MAX_PAN,
                    MAX_PAN,
                    Curve::Linear,
                ),
                Port::input(MUTES[n], PortKind::Control, true),
            ]);
        }
        ports.extend([
            level("level"),
            Port::input("mute", PortKind::Control, true),
            Port::output("out_left", PortKind::Audio),
            Port::output("out_right", PortKind::Audio),
        ]);
        ports.extend(
            MUTES[..channels.len()]
                .iter()
                .map(|&name| Port::output(name, PortKind::Lights)),
        );
        ports.push(Port::output("mute", PortKind::Lights));
        Ok(Mixer {
            node,
            channels,
            level_db,
            muted,
            ports,
        })
    }

    fn main(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            gain_from_decibels(self.level_db)
        }
    }

    /// Changes channel `n` with `change`, and tells the engine if what
    /// reaches the main output changed.
    fn change_channel(
        &mut self,
        n: usize,
        change: impl FnOnce(&mut MixerChannel),
        out: &mut Effects,
    ) {
        let Some(channel) = self.channels.get_mut(n) else {
            return;
        };
        let before = channel.factors();
        change(channel);
        let [left, right] = channel.factors();
        if [left, right] != before {
            out.engine(EngineCommand::SetMixerChannel {
                node: self.node,
                channel: n as u8,
                left,
                right,
            });
        }
    }

    /// Changes the main output with `change`, and tells the engine if its
    /// factor changed.
    fn change_main(&mut self, change: impl FnOnce(&mut Mixer), out: &mut Effects) {
        let before = self.main();
        change(self);
        let gain = self.main();
        if gain != before {
            out.engine(EngineCommand::SetMixerMain {
                node: self.node,
                gain,
            });
        }
    }
}

fn mute_light(muted: bool) -> Light {
    if muted {
        Light::solid(Color::Red)
    } else {
        Light::solid(Color::Dim)
    }
}

impl Module for Mixer {
    fn ports(&self) -> &[Port] {
        &self.ports
    }

    fn describe(&self) -> ModuleState {
        ModuleState::Mixer(MixerState {
            channels: self.channels.clone(),
            level_db: self.level_db,
            muted: self.muted,
        })
    }

    fn receive(&mut self, input: &str, _cell: Option<Cell>, action: Action, out: &mut Effects) {
        match action {
            Action::Move { value } if !value.is_nan() => {
                if input == "level" {
                    self.change_main(|mixer| mixer.level_db = value, out);
                } else if let Some(n) = channel_of(&LEVELS, input) {
                    self.change_channel(n, |channel| channel.level_db = value, out);
                } else if let Some(n) = channel_of(&PANS, input) {
                    let pan = value.clamp(-MAX_PAN, MAX_PAN);
                    self.change_channel(n, |channel| channel.pan = pan, out);
                }
            }
            Action::Press { .. } => {
                if input == "mute" {
                    self.change_main(|mixer| mixer.muted = !mixer.muted, out);
                } else if let Some(n) = channel_of(&MUTES, input) {
                    self.change_channel(n, |channel| channel.muted = !channel.muted, out);
                }
            }
            _ => {}
        }
    }

    fn light(&self, output: &str, _cell: Option<Cell>) -> Light {
        if output == "mute" {
            return mute_light(self.muted);
        }
        match channel_of(&MUTES, output).and_then(|n| self.channels.get(n)) {
            Some(channel) => mute_light(channel.muted),
            None => Light::OFF,
        }
    }

    fn engine_half(&self) -> EngineHalf {
        let mut stereo = [false; MAX_MIXER_CHANNELS];
        let mut to_main = [[0.0; 2]; MAX_MIXER_CHANNELS];
        for (n, channel) in self.channels.iter().enumerate() {
            stereo[n] = channel.stereo;
            to_main[n] = channel.factors();
        }
        EngineHalf::Node(NodeKind::Mixer(trama_protocol::MixerSettings {
            channels: self.channels.len() as u8,
            stereo,
            to_main,
            main: self.main(),
        }))
    }

    fn shutdown(&mut self, out: &mut Effects) {
        self.change_main(|mixer| mixer.muted = true, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mono(pan: f32) -> MixerChannel {
        MixerChannel {
            pan,
            ..MixerChannel::new(false)
        }
    }

    fn stereo(pan: f32) -> MixerChannel {
        MixerChannel {
            pan,
            ..MixerChannel::new(true)
        }
    }

    fn close(got: [f32; 2], want: [f32; 2]) {
        for (got, want) in got.into_iter().zip(want) {
            assert!((got - want).abs() < 1e-6, "{got} instead of {want}");
        }
    }

    #[test]
    fn a_centred_mono_channel_is_three_decibels_down_on_each_side() {
        let half_power = std::f32::consts::FRAC_1_SQRT_2;
        close(mono(0.0).factors(), [half_power, half_power]);
        close(mono(-100.0).factors(), [1.0, 0.0]);
        close(mono(100.0).factors(), [0.0, 1.0]);
        assert_eq!(mono(100.0).factors()[0], 0.0, "never below silence");
    }

    #[test]
    fn a_mono_channel_is_as_loud_wherever_it_is_panned() {
        for pan in [-100.0, -70.0, -30.0, 0.0, 25.0, 50.0, 90.0, 100.0] {
            let [left, right] = mono(pan).factors();
            assert!((left * left + right * right - 1.0).abs() < 1e-6, "{pan}");
        }
    }

    #[test]
    fn a_stereo_channel_pans_as_a_balance() {
        close(stereo(0.0).factors(), [1.0, 1.0]);
        close(stereo(50.0).factors(), [0.5, 1.0]);
        close(stereo(-25.0).factors(), [1.0, 0.75]);
        close(stereo(100.0).factors(), [0.0, 1.0]);
        close(stereo(-100.0).factors(), [1.0, 0.0]);
    }

    #[test]
    fn the_level_comes_before_the_pan_and_the_mute_silences_both() {
        let quieter = MixerChannel {
            level_db: -6.0,
            ..stereo(0.0)
        };
        let half = gain_from_decibels(-6.0);
        close(quieter.factors(), [half, half]);
        let muted = MixerChannel {
            muted: true,
            ..quieter
        };
        assert_eq!(muted.factors(), [0.0, 0.0]);
    }
}
