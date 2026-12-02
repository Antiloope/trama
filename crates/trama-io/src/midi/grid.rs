// SPDX-License-Identifier: GPL-3.0-or-later

//! Grid controllers, whatever their model. Each model Trama knows has an
//! adapter; this is the one place that lists them, so a project can name
//! the model it uses and connect it like any other grid.

use crossbeam_channel::Receiver;
use trama_protocol::{Control, DeviceId, Input, Notification};

use super::launchpad_x::{self, LaunchpadX};
use crate::error::Result;

/// A model of grid controller Trama has an adapter for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GridModel {
    LaunchpadX,
}

impl GridModel {
    pub const ALL: [GridModel; 1] = [GridModel::LaunchpadX];

    /// As a project names it.
    pub fn name(self) -> &'static str {
        match self {
            GridModel::LaunchpadX => "launchpad-x",
        }
    }

    pub fn from_name(name: &str) -> Option<GridModel> {
        GridModel::ALL
            .into_iter()
            .find(|model| model.name() == name)
    }

    /// Part of the name of its MIDI ports, to find one when nothing more
    /// precise is given.
    pub fn port(self) -> &'static str {
        match self {
            GridModel::LaunchpadX => launchpad_x::DEFAULT_PORT,
        }
    }

    /// The controls it has, each with a light.
    pub fn layout(self) -> GridLayout {
        match self {
            GridModel::LaunchpadX => launchpad_x::LAYOUT,
        }
    }
}

/// The controls of a model of grid: `rows` by `columns` pads, a button
/// beside each row, and controls called by a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridLayout {
    pub rows: u8,
    pub columns: u8,
    pub named: &'static [Control],
}

/// A grid controller, connected through its model's adapter.
pub enum Grid {
    LaunchpadX(LaunchpadX),
}

impl Grid {
    /// Connects to the grid of `model` on the MIDI ports `port` names (as
    /// [`super::port_matches`] says), and starts translating: each press
    /// becomes an [`Input`] from `device` for `on_input`, and each
    /// [`Notification::Light`] for `device` on `notifications` lights a
    /// control. When `notifications` closes, the grid is let go as it was
    /// found.
    pub fn connect<F>(
        model: GridModel,
        device: DeviceId,
        port: &str,
        on_input: F,
        notifications: Receiver<Notification>,
    ) -> Result<Grid>
    where
        F: FnMut(Input) + Send + 'static,
    {
        Ok(match model {
            GridModel::LaunchpadX => {
                Grid::LaunchpadX(LaunchpadX::connect(device, port, on_input, notifications)?)
            }
        })
    }

    /// The full name of the port its lights go to.
    pub fn port(&self) -> &str {
        match self {
            Grid::LaunchpadX(launchpad) => launchpad.port(),
        }
    }

    /// Waits until the grid is let go. Call it after closing the
    /// notification channel.
    pub fn join(self) {
        match self {
            Grid::LaunchpadX(launchpad) => launchpad.join(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_found_by_its_name() {
        for model in GridModel::ALL {
            assert_eq!(GridModel::from_name(model.name()), Some(model));
        }
        assert_eq!(GridModel::from_name("a-grid"), None);
    }
}
