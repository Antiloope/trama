// SPDX-License-Identifier: GPL-3.0-or-later

//! The Trama server and the clients that talk to it, shared by the `trama`
//! program and its tests.
//!
//! The server owns the open project; the command line, and anything else
//! on this computer, sees and changes it only through the API. A project
//! is a folder ([`project`]).

pub mod api;
pub mod client;
pub mod project;
pub mod server;
pub mod user_data;
