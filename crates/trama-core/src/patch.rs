// SPDX-License-Identifier: GPL-3.0-or-later

//! Connections: what goes where, between devices and modules.
//!
//! A connection goes from a [`Point`] that produces something to one that
//! receives it:
//!
//! - a control of a device, a zone of a grid's pads, buttons beside its
//!   rows, or a range of a MIDI controller's keys, to a control input of a
//!   module;
//! - a light output of a module to a control, a zone of pads, or buttons
//!   beside rows;
//! - a notes or clock output of a module to a device's MIDI input;
//! - audio from a channel of the sound card's input, or a module's audio
//!   output, to a module's audio input or a channel of the sound card's
//!   output;
//! - an output of a module to an input of the same kind on another.
//!
//! A control may feed any number of inputs, but only one connection lights
//! it.

use std::fmt;

use trama_protocol::{Cell, Channel, Control, DeviceId, ModuleId, Name};

use crate::device::DeviceKind;
use crate::text::{self, ControlText, Span};

/// One end of a connection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Point {
    /// One control of a device: a button, a stick, one pad.
    Control { device: DeviceId, control: Control },
    /// A rectangle of a grid's pads, which meets an input or output shaped
    /// like a grid with its bottom-left pad on cell (0, 0).
    Pads { device: DeviceId, zone: Zone },
    /// Buttons beside consecutive rows of a grid, which meet an input or
    /// output shaped like a grid of one column, the lowest button on cell
    /// (0, 0).
    RowButtons { device: DeviceId, rows: RowButtons },
    /// A range of a MIDI controller's keys on one channel, which meets an
    /// input shaped like a keyboard key by key, each on the cell of its
    /// own note, and an input of one row or one column like buttons
    /// beside rows, the lowest key on cell (0, 0).
    Keys { device: DeviceId, keys: Keys },
    /// A device's MIDI input, where notes and MIDI clock go.
    Midi(DeviceId),
    /// A channel of the sound card's input, counting from 0.
    AudioIn(u16),
    /// A channel of the sound card's output, counting from 0.
    AudioOut(u16),
    /// An input or an output of a module, named as its definition names it.
    Module {
        module: ModuleId,
        port: &'static str,
    },
}

impl Point {
    pub fn control(device: DeviceId, control: Control) -> Point {
        Point::Control { device, control }
    }

    pub fn module(module: ModuleId, port: &'static str) -> Point {
        Point::Module { module, port }
    }

    pub(crate) fn device(&self) -> Option<DeviceId> {
        match *self {
            Point::Control { device, .. }
            | Point::Pads { device, .. }
            | Point::RowButtons { device, .. }
            | Point::Keys { device, .. }
            | Point::Midi(device) => Some(device),
            _ => None,
        }
    }

    /// The point, with device `from` called `to`.
    pub(crate) fn device_renamed(self, from: DeviceId, to: DeviceId) -> Point {
        let rename = |device| if device == from { to } else { device };
        match self {
            Point::Control { device, control } => Point::Control {
                device: rename(device),
                control,
            },
            Point::Pads { device, zone } => Point::Pads {
                device: rename(device),
                zone,
            },
            Point::RowButtons { device, rows } => Point::RowButtons {
                device: rename(device),
                rows,
            },
            Point::Keys { device, keys } => Point::Keys {
                device: rename(device),
                keys,
            },
            Point::Midi(device) => Point::Midi(rename(device)),
            other => other,
        }
    }

    /// The point, with module `from` called `to`.
    pub(crate) fn module_renamed(self, from: ModuleId, to: ModuleId) -> Point {
        match self {
            Point::Module { module, port } if module == from => Point::Module { module: to, port },
            other => other,
        }
    }

    pub(crate) fn module_id(&self) -> Option<ModuleId> {
        match *self {
            Point::Module { module, .. } => Some(module),
            _ => None,
        }
    }

    /// The controls this point lights, for a point that is lit.
    pub(crate) fn controls(&self) -> Vec<Control> {
        match *self {
            Point::Control { control, .. } => vec![control],
            Point::Pads { zone, .. } => zone.pads().collect(),
            Point::RowButtons { rows, .. } => rows.buttons().collect(),
            _ => Vec::new(),
        }
    }
}

impl fmt::Display for Point {
    /// As [`crate::text`] writes it, counting from 1.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Point::Control { device, control } => write!(f, "{device}.{}", ControlText(*control)),
            Point::Pads { device, zone } => write!(
                f,
                "{device}.pads:{},{}",
                Span {
                    first: zone.row,
                    count: zone.rows
                },
                Span {
                    first: zone.column,
                    count: zone.columns
                }
            ),
            Point::RowButtons { device, rows } => write!(
                f,
                "{device}.row_buttons:{}",
                Span {
                    first: rows.row,
                    count: rows.count
                }
            ),
            Point::Keys { device, keys } => write!(f, "{device}.keys:{keys}"),
            Point::Midi(device) => write!(f, "{device}.midi"),
            Point::AudioIn(channel) => write!(f, "audio-in.{}", u32::from(*channel) + 1),
            Point::AudioOut(channel) => write!(f, "audio-out.{}", u32::from(*channel) + 1),
            Point::Module { module, port } => write!(f, "{module}.{port}"),
        }
    }
}

/// A rectangle of pads on a grid: `rows` × `columns` pads from the one at
/// `row`, `column` up and to the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zone {
    pub row: u8,
    pub column: u8,
    pub rows: u8,
    pub columns: u8,
}

impl Zone {
    /// The cell of the zone that `control` is, if it is one of its pads.
    pub fn cell(&self, control: Control) -> Option<Cell> {
        let Control::Pad { row, column } = control else {
            return None;
        };
        let row = row.checked_sub(self.row).filter(|r| *r < self.rows)?;
        let column = column
            .checked_sub(self.column)
            .filter(|c| *c < self.columns)?;
        Some(Cell { row, column })
    }

    /// Every pad of the zone, row by row from the bottom.
    pub fn pads(&self) -> impl Iterator<Item = Control> + use<> {
        let zone = *self;
        (0..zone.rows).flat_map(move |row| {
            (0..zone.columns).filter_map(move |column| {
                Some(Control::Pad {
                    row: zone.row.checked_add(row)?,
                    column: zone.column.checked_add(column)?,
                })
            })
        })
    }
}

/// The buttons beside `count` rows of a grid, from row `row` up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowButtons {
    pub row: u8,
    pub count: u8,
}

impl RowButtons {
    /// The cell `control` is, if it is one of these buttons.
    pub fn cell(&self, control: Control) -> Option<Cell> {
        let Control::RowButton { row } = control else {
            return None;
        };
        let row = row.checked_sub(self.row).filter(|r| *r < self.count)?;
        Some(Cell { row, column: 0 })
    }

    /// Every button, from the bottom.
    pub fn buttons(&self) -> impl Iterator<Item = Control> + use<> {
        let first = self.row;
        (0..self.count).filter_map(move |row| {
            Some(Control::RowButton {
                row: first.checked_add(row)?,
            })
        })
    }
}

/// The keys of a MIDI controller on `channel`, from note `first` to note
/// `last`, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    pub channel: Channel,
    pub first: u8,
    pub last: u8,
}

impl Keys {
    /// Every key on `channel`, notes 0 to 127.
    pub fn all(channel: Channel) -> Keys {
        Keys {
            channel,
            first: 0,
            last: 127,
        }
    }

    /// The note `control` plays, if it is one of these keys.
    pub fn note(&self, control: Control) -> Option<u8> {
        match control {
            Control::Key { channel, note }
                if channel == self.channel && (self.first..=self.last).contains(&note) =>
            {
                Some(note)
            }
            _ => None,
        }
    }

    /// How many keys there are, or `None` if `first` is above `last` or
    /// `last` is not a MIDI note.
    pub fn count(&self) -> Option<u8> {
        (self.first <= self.last && self.last <= 127).then(|| self.last - self.first + 1)
    }
}

impl fmt::Display for Keys {
    /// The channel counts from 1, and notes are MIDI's own: `1` for every
    /// key of channel 1, `1,60` for one key, `1,36-59` for a range.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let channel = self.channel.number();
        match (self.first, self.last) {
            (0, 127) => write!(f, "{channel}"),
            (first, last) if first == last => write!(f, "{channel},{first}"),
            (first, last) => write!(f, "{channel},{first}-{last}"),
        }
    }
}

/// How a connection changes a moving value on its way: `from` is the range
/// the control sends, `to` the range the input receives. Values outside
/// `from` are kept at its ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub curve: Curve,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    /// Equal steps of the control are equal steps of the value.
    Linear,
    /// Equal steps of the control multiply the value by the same amount,
    /// as pitch and loudness are heard. Both ends of `to` must be above 0.
    Exponential,
}

impl Transform {
    pub fn linear(from: (f32, f32), to: (f32, f32)) -> Transform {
        Transform {
            from,
            to,
            curve: Curve::Linear,
        }
    }

    pub fn exponential(from: (f32, f32), to: (f32, f32)) -> Transform {
        Transform {
            from,
            to,
            curve: Curve::Exponential,
        }
    }

    pub fn apply(&self, value: f32) -> f32 {
        let (low, high) = self.from;
        let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
        let (start, end) = self.to;
        match self.curve {
            Curve::Linear => start + t * (end - start),
            Curve::Exponential => start * (end / start).powf(t),
        }
    }

    pub(crate) fn is_valid(&self) -> bool {
        let (low, high) = self.from;
        let (start, end) = self.to;
        let finite = [low, high, start, end].iter().all(|v| v.is_finite());
        let curve_fits = match self.curve {
            Curve::Linear => true,
            Curve::Exponential => start > 0.0 && end > 0.0,
        };
        finite && low != high && curve_fits
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Connection {
    pub from: Point,
    pub to: Point,
    /// Only for connections that carry controls.
    pub transform: Option<Transform>,
}

impl Connection {
    pub fn new(from: Point, to: Point) -> Connection {
        Connection {
            from,
            to,
            transform: None,
        }
    }

    pub fn with(self, transform: Transform) -> Connection {
        Connection {
            transform: Some(transform),
            ..self
        }
    }
}

impl fmt::Display for Connection {
    /// `from -> to`, and the transform, if any: `, map 0..1:60..180` and
    /// `, exponential` when it is.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} -> {}", self.from, self.to)?;
        if let Some(transform) = &self.transform {
            write!(f, ", map {}", text::map(transform))?;
            if transform.curve != Curve::Linear {
                write!(f, ", {}", transform.curve.name())?;
            }
        }
        Ok(())
    }
}

/// Why the core refused a change to the patch.
#[derive(Clone, Debug, PartialEq)]
pub enum PatchError {
    DuplicateModule(ModuleId),
    /// A device and a module of a project never share a name.
    NameTaken(Name),
    /// The name of something that is neither a device nor a module.
    ReservedName(Name),
    UnknownModule(ModuleId),
    /// The main clock belongs to the project and cannot be removed.
    MainClock,
    /// A preset for one kind of module given to a module of another.
    OtherKind {
        module: ModuleId,
        kind: &'static str,
        preset: &'static str,
    },
    /// A module of a kind that takes a preset only when it is added.
    NoPreset {
        module: ModuleId,
        kind: &'static str,
    },
    InvalidSettings {
        module: ModuleId,
        reason: &'static str,
    },
    UnknownDevice(DeviceId),
    /// The device has nothing a connection could use there, such as
    /// lights on a gamepad.
    Lacks {
        device: DeviceId,
        kind: DeviceKind,
        lacking: &'static str,
    },
    NoSuchPort {
        module: ModuleId,
        port: &'static str,
    },
    /// What `from` produces is not what `to` receives. The points are
    /// boxed, so the error stays small.
    CannotConnect {
        from: Box<Point>,
        to: Box<Point>,
    },
    NotConnected,
    /// The port takes one connection, and has it.
    PortTaken {
        module: ModuleId,
        port: &'static str,
    },
    /// Another connection already lights this control.
    LightTaken {
        device: DeviceId,
        control: Control,
    },
    /// The audio would go round in a circle.
    Loop,
    /// An empty zone of pads, no row buttons, or keys that are no range
    /// of MIDI notes.
    InvalidZone,
    /// A transform on a connection that does not carry controls, or one
    /// whose ranges do not work.
    InvalidTransform,
    /// Samples go on the pads of samplers only.
    NotASampler(ModuleId),
    /// A sample a sampler cannot take, on a pad it may not have.
    InvalidSample {
        module: ModuleId,
        reason: &'static str,
    },
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PatchError::DuplicateModule(id) => write!(f, "there is already a module called {id}"),
            PatchError::NameTaken(name) => write!(
                f,
                "{name} is taken: a device and a module never share a name"
            ),
            PatchError::ReservedName(name) => {
                write!(f, "{name} names the sound card's channels")
            }
            PatchError::UnknownModule(id) => write!(f, "there is no module called {id}"),
            PatchError::MainClock => f.write_str("the main clock cannot be removed"),
            PatchError::OtherKind {
                module,
                kind,
                preset,
            } => write!(f, "{module} is a {kind}, and the preset is for a {preset}"),
            PatchError::NoPreset { module, kind } => write!(
                f,
                "{module} is a {kind}, which takes a preset only when it is added"
            ),
            PatchError::InvalidSettings { module, reason } => {
                write!(f, "settings of {module}: {reason}")
            }
            PatchError::UnknownDevice(id) => write!(f, "there is no device called {id}"),
            PatchError::Lacks {
                device,
                kind,
                lacking,
            } => write!(f, "{device} is a {kind}: it has no {lacking}"),
            PatchError::NoSuchPort { module, port } => {
                write!(f, "module {module} has nothing called {port}")
            }
            PatchError::CannotConnect { from, to } => write!(f, "{from} cannot go to {to}"),
            PatchError::NotConnected => f.write_str("they are not connected"),
            PatchError::PortTaken { module, port } => {
                write!(f, "{module}.{port} takes one connection, and has it")
            }
            PatchError::LightTaken { device, control } => write!(
                f,
                "{}.{} is already lit by another connection",
                device,
                ControlText(*control)
            ),
            PatchError::Loop => f.write_str("the audio would go round in a circle"),
            PatchError::InvalidZone => {
                f.write_str("a zone needs at least one pad, button or key, and keys are MIDI notes")
            }
            PatchError::InvalidTransform => f.write_str(
                "only connections that carry controls take a transform, and its ranges must work",
            ),
            PatchError::NotASampler(id) => {
                write!(f, "{id} is no sampler: only samplers hold samples")
            }
            PatchError::InvalidSample { module, reason } => write!(f, "{module}: {reason}"),
        }
    }
}

impl std::error::Error for PatchError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_finds_its_cells() {
        let zone = Zone {
            row: 4,
            column: 2,
            rows: 2,
            columns: 3,
        };
        assert_eq!(
            zone.cell(Control::Pad { row: 5, column: 4 }),
            Some(Cell { row: 1, column: 2 })
        );
        assert_eq!(zone.cell(Control::Pad { row: 3, column: 2 }), None);
        assert_eq!(zone.cell(Control::Pad { row: 4, column: 5 }), None);
        assert_eq!(zone.cell(Control::RowButton { row: 4 }), None);
        assert_eq!(zone.pads().count(), 6);
        assert_eq!(zone.pads().next(), Some(Control::Pad { row: 4, column: 2 }));
    }

    #[test]
    fn row_buttons_find_their_cells() {
        let rows = RowButtons { row: 4, count: 4 };
        assert_eq!(
            rows.cell(Control::RowButton { row: 6 }),
            Some(Cell { row: 2, column: 0 })
        );
        assert_eq!(rows.cell(Control::RowButton { row: 3 }), None);
        assert_eq!(rows.cell(Control::Pad { row: 6, column: 0 }), None);
        assert_eq!(rows.buttons().count(), 4);
        assert_eq!(rows.buttons().last(), Some(Control::RowButton { row: 7 }));
    }

    #[test]
    fn keys_find_their_notes() {
        let channel = Channel::from_number(2).unwrap();
        let keys = Keys {
            channel,
            first: 36,
            last: 47,
        };
        assert_eq!(keys.note(Control::Key { channel, note: 40 }), Some(40));
        assert_eq!(keys.note(Control::Key { channel, note: 48 }), None);
        let other = Channel::ONE;
        assert_eq!(
            keys.note(Control::Key {
                channel: other,
                note: 40
            }),
            None
        );
        assert_eq!(keys.count(), Some(12));
        assert_eq!(Keys::all(channel).count(), Some(128));
        assert_eq!(Keys { first: 50, ..keys }.count(), None);
        assert_eq!(keys.to_string(), "2,36-47");
        assert_eq!(Keys::all(channel).to_string(), "2");
    }

    #[test]
    fn transforms_map_one_range_onto_another() {
        let knob = Transform::linear((0.0, 1.0), (60.0, 180.0));
        assert_eq!(knob.apply(0.5), 120.0);
        assert_eq!(knob.apply(-1.0), 60.0, "kept at the end of the range");
        let inverted = Transform::linear((-1.0, 1.0), (1.0, -1.0));
        assert_eq!(inverted.apply(0.25), -0.25);
        let pitch = Transform::exponential((-1.0, 1.0), (200.0, 8000.0));
        assert!(
            (pitch.apply(0.0) - 1264.9).abs() < 0.1,
            "the geometric middle"
        );
        assert!((pitch.apply(1.0) - 8000.0).abs() < 0.01);
    }

    #[test]
    fn transforms_that_cannot_work_are_invalid() {
        assert!(Transform::linear((0.0, 1.0), (1.0, 0.0)).is_valid());
        assert!(!Transform::linear((1.0, 1.0), (0.0, 1.0)).is_valid());
        assert!(!Transform::linear((0.0, f32::NAN), (0.0, 1.0)).is_valid());
        assert!(!Transform::exponential((0.0, 1.0), (0.0, 1.0)).is_valid());
    }
}
