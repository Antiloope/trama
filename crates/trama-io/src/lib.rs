// SPDX-License-Identifier: GPL-3.0-or-later

//! Adapters between Trama and the outside world.
//!
//! Each adapter is a translator for one kind of thing. It turns what arrives
//! (MIDI bytes, gamepad events) into `Input`s, and turns `Notification`s back
//! into whatever the device understands (LED colors, MIDI).
//!
//! - [`audio`]: opens the sound card's output, and its input when asked,
//!   and hands every block to a render function (the engine);
//! - [`midi`]: finding ports, grid controllers by model (the Launchpad X),
//!   MIDI controllers of any model, MIDI synths;
//! - [`gamepad`]: joysticks and gamepads;
//! - [`grouping`]: which ports and sound card devices are one piece of gear.
//!
//! Adapters know nothing about the core or the engine: they only translate.

pub mod audio;
mod error;
pub mod gamepad;
pub mod grouping;
pub mod midi;

pub use error::{Error, Result};
