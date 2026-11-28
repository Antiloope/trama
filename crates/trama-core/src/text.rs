// SPDX-License-Identifier: GPL-3.0-or-later

//! The text that names the ends of connections, the same in commands,
//! project files and what Trama prints:
//!
//! | Text                         | What it is                                  |
//! |------------------------------|---------------------------------------------|
//! | `controller.south`           | a control of a device, by name              |
//! | `controller.pad:4,5`         | the pad in row 4, column 5                  |
//! | `controller.pads:1-4,1-8`    | a zone: the pads of rows 1 to 4, columns 1 to 8 |
//! | `controller.row_button:5`    | the button beside row 5                     |
//! | `controller.row_buttons:5-8` | the buttons beside rows 5 to 8              |
//! | `synth.midi`                 | a device's MIDI input                       |
//! | `audio-in.1`, `audio-out.2`  | channels of the sound card                  |
//! | `seq.grid`                   | an input or an output of a module           |
//!
//! People count from 1, so rows, columns and channels do here, from the
//! bottom-left; a [`Point`] counts from 0. A connection is written
//! `from -> to`, and the map of a transform `0..1:60..180`. None of it is
//! special to a shell, so it is typed without quotes.

use std::fmt;

use trama_protocol::{Control, DeviceId, ModuleId, Name};

use crate::patch::{Curve, Point, RowButtons, Transform, Zone};

/// Names that are neither devices nor modules: they are the sound card's
/// channels.
pub const RESERVED_NAMES: [&str; 2] = ["audio-in", "audio-out"];

/// Why a text names no point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextError {
    /// `text` is not written the way `expected` says.
    Syntax {
        text: String,
        expected: &'static str,
    },
    /// Nothing in the patch is called `name`.
    Unknown(Name),
    NoSuchPort {
        module: ModuleId,
        port: String,
    },
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TextError::Syntax { text, expected } => write!(f, "{text:?}: {expected}"),
            TextError::Unknown(name) => write!(f, "there is nothing called {name}"),
            TextError::NoSuchPort { module, port } => {
                write!(f, "module {module} has no input or output called {port}")
            }
        }
    }
}

impl std::error::Error for TextError {}

/// What a text says before the patch tells what its name is.
pub(crate) enum Parsed<'a> {
    /// `owner.part`: an input or output of a module, a control of a device
    /// by name, or a device's MIDI input.
    Named {
        owner: Name,
        part: &'a str,
    },
    Point(Point),
}

const POINT: &str = "a point is a name, a dot and what it names, such as seq.grid, \
                     controller.south, controller.pad:1,1 or audio-out.1";

/// Reads the text of a point.
pub(crate) fn parse(text: &str) -> Result<Parsed<'_>, TextError> {
    let syntax = |expected| TextError::Syntax {
        text: text.into(),
        expected,
    };
    let (owner, rest) = text.split_once('.').ok_or_else(|| syntax(POINT))?;
    match owner {
        "audio-in" | "audio-out" => {
            let channel = number(rest).ok_or_else(|| {
                syntax("a channel of the sound card is counted from 1, such as audio-in.1")
            })?;
            return Ok(Parsed::Point(if owner == "audio-in" {
                Point::AudioIn(channel)
            } else {
                Point::AudioOut(channel)
            }));
        }
        _ => {}
    }
    let owner = Name::new(owner).ok_or_else(|| {
        syntax("a name is 1 to 32 lowercase letters, digits, - and _, starting with a letter")
    })?;
    let Some((kind, place)) = rest.split_once(':') else {
        if rest.is_empty() {
            return Err(syntax(POINT));
        }
        return Ok(Parsed::Named { owner, part: rest });
    };
    let device = DeviceId::from(owner);
    let point = match kind {
        "pad" => {
            let (row, column) = place
                .split_once(',')
                .and_then(|(row, column)| Some((number(row)?, number(column)?)))
                .ok_or_else(|| syntax("a pad is its row and column, from 1: pad:4,5"))?;
            Point::control(
                device,
                Control::Pad {
                    row: u8::try_from(row).map_err(|_| syntax("a grid has up to 255 rows"))?,
                    column: u8::try_from(column)
                        .map_err(|_| syntax("a grid has up to 255 columns"))?,
                },
            )
        }
        "pads" => {
            let (rows, columns) = place
                .split_once(',')
                .and_then(|(rows, columns)| Some((span(rows)?, span(columns)?)))
                .ok_or_else(|| {
                    syntax("a zone is its rows and its columns, from 1: pads:1-4,1-8")
                })?;
            Point::Pads {
                device,
                zone: Zone {
                    row: rows.0,
                    column: columns.0,
                    rows: rows.1,
                    columns: columns.1,
                },
            }
        }
        "row_button" => {
            let row = number(place)
                .and_then(|row| u8::try_from(row).ok())
                .ok_or_else(|| syntax("a row button is its row, from 1: row_button:5"))?;
            Point::control(device, Control::RowButton { row })
        }
        "row_buttons" => {
            let (row, count) = span(place)
                .ok_or_else(|| syntax("row buttons are their rows, from 1: row_buttons:5-8"))?;
            Point::RowButtons {
                device,
                rows: RowButtons { row, count },
            }
        }
        _ => {
            return Err(syntax(
                "what follows a name and a colon is pad, pads, row_button or row_buttons",
            ));
        }
    };
    Ok(Parsed::Point(point))
}

/// A number counted from 1, as the 0-based number it is.
fn number(text: &str) -> Option<u16> {
    text.parse::<u16>().ok()?.checked_sub(1)
}

/// `4` or `1-4`, counted from 1, as where it starts from 0 and how many it
/// spans.
fn span(text: &str) -> Option<(u8, u8)> {
    let (first, last) = match text.split_once('-') {
        Some((first, last)) => (number(first)?, number(last)?),
        None => {
            let only = number(text)?;
            (only, only)
        }
    };
    let first = u8::try_from(first).ok()?;
    let count = last.checked_sub(u16::from(first))? + 1;
    Some((first, u8::try_from(count).ok()?))
}

/// The two ends of the text of a connection, `from -> to`.
pub fn split_connection(text: &str) -> Option<(&str, &str)> {
    let (from, to) = text.split_once("->")?;
    let (from, to) = (from.trim(), to.trim());
    (!from.is_empty() && !to.is_empty()).then_some((from, to))
}

/// The ranges of a transform's map, `0..1:60..180`: what the control sends
/// and what the input takes.
pub fn parse_map(text: &str) -> Option<((f32, f32), (f32, f32))> {
    let range = |text: &str| {
        let (low, high) = text.split_once("..")?;
        Some((low.trim().parse().ok()?, high.trim().parse().ok()?))
    };
    let (from, to) = text.split_once(':')?;
    Some((range(from)?, range(to)?))
}

/// The text of a transform's map.
pub fn map(transform: &Transform) -> String {
    let (low, high) = transform.from;
    let (start, end) = transform.to;
    format!("{low}..{high}:{start}..{end}")
}

impl Curve {
    pub fn name(self) -> &'static str {
        match self {
            Curve::Linear => "linear",
            Curve::Exponential => "exponential",
        }
    }

    pub fn from_name(name: &str) -> Option<Curve> {
        [Curve::Linear, Curve::Exponential]
            .into_iter()
            .find(|curve| curve.name() == name)
    }
}

/// How a control is written after its device's name and a dot.
pub(crate) struct ControlText(pub(crate) Control);

impl fmt::Display for ControlText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Control::Pad { row, column } => {
                write!(f, "pad:{},{}", u16::from(row) + 1, u16::from(column) + 1)
            }
            Control::RowButton { row } => write!(f, "row_button:{}", u16::from(row) + 1),
            Control::Named(name) => write!(f, "{name}"),
        }
    }
}

/// `first` and the `count` after it, counted from 1: `4` or `1-4`.
pub(crate) struct Span {
    pub(crate) first: u8,
    pub(crate) count: u8,
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let first = u16::from(self.first) + 1;
        let last = first + u16::from(self.count.max(1)) - 1;
        if first == last {
            write!(f, "{first}")
        } else {
            write!(f, "{first}-{last}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(text: &str) -> Point {
        match parse(text) {
            Ok(Parsed::Point(point)) => point,
            Ok(Parsed::Named { .. }) => panic!("{text} names something by name"),
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn points_read_back_as_they_print() {
        for text in [
            "controller.pad:4,5",
            "controller.pads:1-4,1-8",
            "controller.pads:2,3-4",
            "controller.row_button:5",
            "controller.row_buttons:5-8",
            "controller.row_buttons:1",
            "audio-in.1",
            "audio-out.12",
        ] {
            assert_eq!(point(text).to_string(), text);
        }
    }

    #[test]
    fn people_count_from_one() {
        let controller = DeviceId::new("controller").unwrap();
        assert_eq!(
            point("controller.pad:1,1"),
            Point::control(controller, Control::Pad { row: 0, column: 0 })
        );
        assert_eq!(
            point("controller.pads:5-8,2-3"),
            Point::Pads {
                device: controller,
                zone: Zone {
                    row: 4,
                    column: 1,
                    rows: 4,
                    columns: 2
                }
            }
        );
        assert_eq!(point("audio-out.1"), Point::AudioOut(0));
    }

    #[test]
    fn names_wait_for_the_patch() {
        let Ok(Parsed::Named { owner, part }) = parse("seq.in_1_left") else {
            panic!("a name and a part");
        };
        assert_eq!((owner.as_str(), part), ("seq", "in_1_left"));
    }

    #[test]
    fn text_that_is_no_point_says_how_one_is_written() {
        for text in [
            "seq",
            "seq.",
            "Seq.grid",
            "audio-in.0",
            "audio-out.x",
            "controller.pad:0,1",
            "controller.pad:1",
            "controller.pads:4-1,1",
            "controller.knob:1",
        ] {
            assert!(
                matches!(parse(text), Err(TextError::Syntax { .. })),
                "{text}"
            );
        }
    }

    #[test]
    fn maps_and_connections_read_back() {
        assert_eq!(parse_map("0..1:60..180"), Some(((0.0, 1.0), (60.0, 180.0))));
        assert_eq!(parse_map("-1..1:1..-1"), Some(((-1.0, 1.0), (1.0, -1.0))));
        assert_eq!(parse_map("0..1"), None);
        let transform = Transform::linear((-1.0, 1.0), (0.5, 8000.0));
        assert_eq!(map(&transform), "-1..1:0.5..8000");
        assert_eq!(split_connection("a.out -> b.in"), Some(("a.out", "b.in")));
        assert_eq!(split_connection("a.out b.in"), None);
        assert_eq!(Curve::from_name("exponential"), Some(Curve::Exponential));
    }
}
