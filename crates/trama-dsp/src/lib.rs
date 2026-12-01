// SPDX-License-Identifier: GPL-3.0-or-later

//! The building blocks of Trama's sound: oscillators, noise, a filter,
//! envelopes, glides, interpolation, and the voices of an instrument that
//! plays several notes at once.
//!
//! Every block follows two rules:
//!
//! - it is made (`new`) off the audio thread, where it may allocate;
//! - everything else it does runs on the audio thread, one sample at a
//!   time, and never allocates, locks or blocks.
//!
//! The blocks compute with addition, subtraction, multiplication, division
//! and square roots only, which every computer rounds the same way, so a
//! sound is the same, sample for sample, on Linux and macOS. Where a block
//! needs a sine or a power of two, it uses [`math`], not the system's.
//!
//! This crate depends on no other: it knows nothing about Trama's
//! messages, modules or devices.

pub mod envelope;
pub mod filter;
pub mod interpolate;
pub mod lfo;
pub mod math;
pub mod noise;
pub mod oscillator;
pub mod ramp;
pub mod voices;

pub use envelope::{Adsr, AdsrSettings};
pub use filter::{FilterMode, Svf};
pub use interpolate::hermite;
pub use lfo::Lfo;
pub use noise::Noise;
pub use oscillator::{Oscillator, Waveform};
pub use ramp::Ramp;
pub use voices::Voices;
