// SPDX-License-Identifier: GPL-3.0-or-later

//! The Trama server and the clients that talk to it, shared by the `trama`
//! program and its tests.
//!
//! The server owns the open project; the command line, and anything else
//! on this computer, sees and changes it only through the API. A project
//! is a folder ([`project`]); a preset ([`presets`]) carries a module's
//! settings from one project to another, and the settings of this computer
//! ([`settings`]) stay whatever project is open.

pub mod api;
pub mod client;
pub mod kinds;
pub mod presets;
pub mod project;
pub mod samples;
pub mod server;
pub mod settings;
pub mod user_data;
