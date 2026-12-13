// SPDX-License-Identifier: GPL-3.0-or-later

//! `gear.yaml`: the devices a project uses. Each has the name its
//! connections call it by, its kind, and how to recognise it; the sound
//! card is there too, as `audio-out` and `audio-in`, the names its
//! channels go by. A project without devices has no `gear.yaml`.
//!
//! A device is recognised by part of the name the system gives it, its
//! MIDI port's or its own, ignoring case. A grid also names its model,
//! which says which adapter talks to it; a MIDI controller of any model
//! needs none. A synth also names the MIDI channel it listens on, and
//! whatever plays it reaches it on that channel.

use std::fmt;

use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use trama_core::DeviceKind;
use trama_io::midi::grid::GridModel;
use trama_protocol::{Channel, DeviceId};

/// The version of the file Trama writes. It reads every version up to it.
pub const VERSION: u32 = 2;

/// The sound card's output, the clock every project plays to.
pub const AUDIO_OUT: &str = "audio-out";

/// The sound card's input.
pub const AUDIO_IN: &str = "audio-in";

/// The devices of a project, by name, in the order they were added.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gear(Vec<(String, DeviceEntry)>);

/// A device, as `gear.yaml` and the API write it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum DeviceEntry {
    Grid(GridEntry),
    MidiSynth(SynthEntry),
    MidiController(ControllerEntry),
    Gamepad(SystemDevice),
    AudioOutput(SystemDevice),
    AudioInput(SystemDevice),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridEntry {
    /// The model, which has an adapter: `launchpad-x`.
    pub model: String,
    /// Part of the name of its MIDI ports. Without it, the name its model's
    /// ports usually have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
}

/// A synth with a MIDI input: on a port the system has, or on one Trama
/// creates for other programs to connect to. One of the two.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SynthEntry {
    /// Part of the name of its MIDI output port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    /// The name of the port Trama creates.
    #[serde(default, rename = "virtual", skip_serializing_if = "Option::is_none")]
    pub virtual_port: Option<String>,
    /// The MIDI channel it listens on, 1 to 16. Files of version 1 have
    /// none: their synths listen on channel 1.
    #[serde(default = "first_channel", skip_serializing_if = "is_first_channel")]
    pub channel: u8,
}

impl Default for SynthEntry {
    fn default() -> SynthEntry {
        SynthEntry {
            port: None,
            virtual_port: None,
            channel: first_channel(),
        }
    }
}

fn first_channel() -> u8 {
    Channel::ONE.number()
}

fn is_first_channel(channel: &u8) -> bool {
    *channel == first_channel()
}

/// A MIDI controller of any model, by the MIDI port it sends on. It names
/// one: any port would take in other programs' ports, and Trama's own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerEntry {
    /// Part of the name of its MIDI input port.
    pub port: String,
}

/// A gamepad or a side of the sound card, by part of the name the system
/// gives it. Without one, any gamepad, or the system's default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemDevice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

impl DeviceEntry {
    /// As files and commands write it.
    pub fn kind_name(&self) -> &'static str {
        match self {
            DeviceEntry::Grid(_) => "grid",
            DeviceEntry::MidiSynth(_) => "midi-synth",
            DeviceEntry::MidiController(_) => "midi-controller",
            DeviceEntry::Gamepad(_) => "gamepad",
            DeviceEntry::AudioOutput(_) => "audio-output",
            DeviceEntry::AudioInput(_) => "audio-input",
        }
    }

    /// The kind the patch knows it by; `None` for the sound card, whose
    /// channels the patch knows instead.
    pub fn kind(&self) -> Option<DeviceKind> {
        match self {
            DeviceEntry::Grid(_) => Some(DeviceKind::Grid),
            DeviceEntry::MidiSynth(_) => Some(DeviceKind::MidiSynth),
            DeviceEntry::MidiController(_) => Some(DeviceKind::MidiController),
            DeviceEntry::Gamepad(_) => Some(DeviceKind::Gamepad),
            DeviceEntry::AudioOutput(_) | DeviceEntry::AudioInput(_) => None,
        }
    }

    /// The grid's model, if it is a grid of a model Trama knows.
    pub fn grid_model(&self) -> Option<GridModel> {
        match self {
            DeviceEntry::Grid(grid) => GridModel::from_name(&grid.model),
            _ => None,
        }
    }

    /// What the system calls what this entry looks for: the part of a
    /// port's or a device's name, if it gives one.
    pub fn looks_for(&self) -> Option<&str> {
        match self {
            DeviceEntry::Grid(grid) => Some(
                grid.port
                    .as_deref()
                    .unwrap_or_else(|| self.grid_model().map_or("", GridModel::port)),
            ),
            DeviceEntry::MidiSynth(synth) => synth.port.as_deref(),
            DeviceEntry::MidiController(controller) => Some(&controller.port),
            DeviceEntry::Gamepad(device)
            | DeviceEntry::AudioOutput(device)
            | DeviceEntry::AudioInput(device) => device.device.as_deref(),
        }
    }

    /// The MIDI channel a synth listens on; `None` for any other kind.
    pub fn channel(&self) -> Option<Channel> {
        match self {
            DeviceEntry::MidiSynth(synth) => Channel::from_number(synth.channel),
            _ => None,
        }
    }

    /// The same device, recognised by `found`, part of what the system
    /// calls the one to use in its place.
    pub fn found_as(&self, found: &str) -> DeviceEntry {
        let name = Some(found.to_string());
        match self {
            DeviceEntry::Grid(grid) => DeviceEntry::Grid(GridEntry {
                model: grid.model.clone(),
                port: name,
            }),
            DeviceEntry::MidiSynth(synth) => DeviceEntry::MidiSynth(SynthEntry {
                port: name,
                virtual_port: None,
                channel: synth.channel,
            }),
            DeviceEntry::MidiController(_) => {
                DeviceEntry::MidiController(ControllerEntry { port: found.into() })
            }
            DeviceEntry::Gamepad(_) => DeviceEntry::Gamepad(SystemDevice { device: name }),
            DeviceEntry::AudioOutput(_) => DeviceEntry::AudioOutput(SystemDevice { device: name }),
            DeviceEntry::AudioInput(_) => DeviceEntry::AudioInput(SystemDevice { device: name }),
        }
    }

    /// Why `name` cannot be this device, if it cannot.
    fn check(&self, name: &str) -> Result<(), String> {
        let audio = match self {
            DeviceEntry::AudioOutput(_) => Some(AUDIO_OUT),
            DeviceEntry::AudioInput(_) => Some(AUDIO_IN),
            _ => None,
        };
        match audio {
            Some(audio) if name != audio => {
                return Err(format!("an {} is called {audio}", self.kind_name()));
            }
            Some(_) => return Ok(()),
            None if name == AUDIO_OUT || name == AUDIO_IN => {
                return Err(format!(
                    "{name} is the sound card's, and its kind is audio-{}",
                    if name == AUDIO_OUT { "output" } else { "input" }
                ));
            }
            None => {}
        }
        if DeviceId::new(name).is_none() {
            return Err(
                "a name is 1 to 32 lowercase letters, digits, - and _, starting with a letter"
                    .into(),
            );
        }
        match self {
            DeviceEntry::Grid(grid) if self.grid_model().is_none() => {
                let models: Vec<_> = GridModel::ALL.iter().map(|m| m.name()).collect();
                Err(format!(
                    "Trama has no adapter for the model {:?}; it knows {}",
                    grid.model,
                    models.join(", ")
                ))
            }
            DeviceEntry::MidiSynth(synth)
                if synth.port.is_some() == synth.virtual_port.is_some() =>
            {
                Err("a midi-synth has a port or a virtual port, one of the two".into())
            }
            DeviceEntry::MidiSynth(synth) if Channel::from_number(synth.channel).is_none() => {
                Err("a midi-synth listens on a MIDI channel from 1 to 16".into())
            }
            DeviceEntry::MidiController(controller) if controller.port.is_empty() => {
                Err("a midi-controller has a port: part of the name of its MIDI port".into())
            }
            _ => Ok(()),
        }
    }
}

impl fmt::Display for DeviceEntry {
    /// How it is recognised, for people to read.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeviceEntry::Grid(grid) => match &grid.port {
                Some(port) => write!(f, "{} on port {port:?}", grid.model),
                None => write!(f, "{}", grid.model),
            },
            DeviceEntry::MidiSynth(SynthEntry {
                virtual_port: Some(name),
                ..
            }) => write!(f, "virtual port {name:?}"),
            DeviceEntry::MidiSynth(synth) => {
                write!(f, "port {:?}", synth.port.as_deref().unwrap_or_default())
            }
            DeviceEntry::MidiController(controller) => write!(f, "port {:?}", controller.port),
            DeviceEntry::Gamepad(SystemDevice { device: None }) => f.write_str("any gamepad"),
            DeviceEntry::AudioOutput(SystemDevice { device: None })
            | DeviceEntry::AudioInput(SystemDevice { device: None }) => {
                f.write_str("the system's default")
            }
            DeviceEntry::Gamepad(SystemDevice { device: Some(name) })
            | DeviceEntry::AudioOutput(SystemDevice { device: Some(name) })
            | DeviceEntry::AudioInput(SystemDevice { device: Some(name) }) => {
                write!(f, "{name:?}")
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GearFile {
    version: u32,
    #[serde(default)]
    devices: Gear,
}

impl Gear {
    /// Reads `gear.yaml`, refusing a file of a newer version than this
    /// Trama, or one that names a device Trama cannot use.
    pub fn from_yaml(text: &str) -> Result<Gear, String> {
        #[derive(Deserialize)]
        struct Versioned {
            version: Option<u32>,
        }
        let versioned: Versioned =
            serde_yaml_ng::from_str(text).map_err(|error| error.to_string())?;
        match versioned.version {
            None => return Err("it says no version: it starts with `version: 1`".into()),
            Some(version) if version > VERSION => {
                return Err(format!(
                    "it is version {version}, from a newer Trama; this one reads up to version {VERSION}"
                ));
            }
            Some(_) => {}
        }
        let file: GearFile = serde_yaml_ng::from_str(text).map_err(|error| error.to_string())?;
        for (name, entry) in &file.devices.0 {
            entry
                .check(name)
                .map_err(|reason| format!("device {name}: {reason}"))?;
        }
        Ok(file.devices)
    }

    /// The file, or `None` without devices, when the project has none.
    pub fn to_yaml(&self) -> Option<String> {
        if self.0.is_empty() {
            return None;
        }
        let file = GearFile {
            version: VERSION,
            devices: self.clone(),
        };
        // Every value here has a YAML form.
        Some(serde_yaml_ng::to_string(&file).unwrap_or_default())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn entries(&self) -> &[(String, DeviceEntry)] {
        &self.0
    }

    pub fn get(&self, name: &str) -> Option<&DeviceEntry> {
        self.0
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, entry)| entry)
    }

    /// The devices the patch knows, which are all but the sound card.
    pub fn devices(&self) -> impl Iterator<Item = (DeviceId, &DeviceEntry)> + '_ {
        self.0.iter().filter_map(|(name, entry)| {
            entry.kind()?;
            Some((DeviceId::new(name)?, entry))
        })
    }

    /// The sound card's output, if the project names one.
    pub fn output(&self) -> Option<&SystemDevice> {
        match self.get(AUDIO_OUT) {
            Some(DeviceEntry::AudioOutput(device)) => Some(device),
            _ => None,
        }
    }

    /// The sound card's input, if the project uses one.
    pub fn input(&self) -> Option<&SystemDevice> {
        match self.get(AUDIO_IN) {
            Some(DeviceEntry::AudioInput(device)) => Some(device),
            _ => None,
        }
    }

    /// Makes `entry` the device called `name`, in the place it had if it
    /// was there.
    pub fn set(&mut self, name: &str, entry: DeviceEntry) -> Result<(), String> {
        entry.check(name)?;
        match self.0.iter_mut().find(|(n, _)| n == name) {
            Some((_, old)) => *old = entry,
            None => self.0.push((name.into(), entry)),
        }
        Ok(())
    }

    /// Calls device `from` by the name `to`, in the place it had.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        if self.get(to).is_some() {
            return Err(format!("the project has a device called {to} already"));
        }
        let (name, entry) = self
            .0
            .iter_mut()
            .find(|(n, _)| n == from)
            .ok_or_else(|| format!("the project has no device called {from}"))?;
        entry.check(to)?;
        *name = to.into();
        Ok(())
    }

    /// Whether there was a device called `name` to remove.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|(n, _)| n != name);
        self.0.len() != before
    }
}

impl Serialize for Gear {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, entry) in &self.0 {
            map.serialize_entry(name, entry)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Gear {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Gear, D::Error> {
        struct InOrder;

        impl<'de> Visitor<'de> for InOrder {
            type Value = Gear;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("devices by name")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Gear, A::Error> {
                let mut devices: Vec<(String, DeviceEntry)> = Vec::new();
                while let Some((name, entry)) = map.next_entry::<String, DeviceEntry>()? {
                    if devices.iter().any(|(other, _)| *other == name) {
                        return Err(de::Error::custom(format!("two devices are called {name}")));
                    }
                    devices.push((name, entry));
                }
                Ok(Gear(devices))
            }
        }

        deserializer.deserialize_map(InOrder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKETCH: &str = "\
version: 2
devices:
  audio-out:
    kind: audio-output
    device: USB Audio
  audio-in:
    kind: audio-input
    device: USB Audio
  pads:
    kind: grid
    model: launchpad-x
  mono:
    kind: midi-synth
    port: My Synth
    channel: 2
  soft:
    kind: midi-synth
    virtual: trama synth
  keys:
    kind: midi-controller
    port: My Keys
  joy:
    kind: gamepad
";

    #[test]
    fn gear_reads_back_as_it_was_written() {
        let gear = Gear::from_yaml(SKETCH).unwrap();
        assert_eq!(gear.to_yaml().as_deref(), Some(SKETCH));
        let names: Vec<_> = gear.devices().map(|(id, _)| id.to_string()).collect();
        assert_eq!(
            names,
            ["pads", "mono", "soft", "keys", "joy"],
            "the sound card aside"
        );
        assert_eq!(
            gear.output().and_then(|o| o.device.as_deref()),
            Some("USB Audio")
        );
        assert_eq!(
            gear.get("pads").map(ToString::to_string).as_deref(),
            Some("launchpad-x")
        );
        assert_eq!(
            gear.get("pads").and_then(DeviceEntry::looks_for),
            Some(GridModel::LaunchpadX.port())
        );
        assert_eq!(
            gear.get("keys").and_then(DeviceEntry::looks_for),
            Some("My Keys")
        );
        assert_eq!(
            gear.get("keys").and_then(DeviceEntry::kind),
            Some(DeviceKind::MidiController)
        );
        assert_eq!(Gear::default().to_yaml(), None);
    }

    #[test]
    fn gear_that_cannot_be_used_says_why() {
        let read = |devices: &str| {
            Gear::from_yaml(&format!("version: 2\ndevices:\n{devices}")).map(|_| ())
        };
        for (devices, reason) in [
            (
                "  pads:\n    kind: grid\n    model: a-grid\n",
                "device pads: Trama has no adapter for the model \"a-grid\"",
            ),
            (
                "  mono:\n    kind: midi-synth\n",
                "device mono: a midi-synth has a port or a virtual port",
            ),
            (
                "  mono:\n    kind: midi-synth\n    port: My Synth\n    channel: 17\n",
                "device mono: a midi-synth listens on a MIDI channel from 1 to 16",
            ),
            (
                "  keys:\n    kind: midi-controller\n    port: \"\"\n",
                "device keys: a midi-controller has a port",
            ),
            (
                "  card:\n    kind: audio-output\n",
                "device card: an audio-output is called audio-out",
            ),
            (
                "  audio-in:\n    kind: gamepad\n",
                "device audio-in: audio-in is the sound card's",
            ),
            ("  Pads:\n    kind: gamepad\n", "device Pads: a name is"),
        ] {
            let error = read(devices).unwrap_err();
            assert!(error.starts_with(reason), "{error}");
        }
        assert!(read("  joy:\n    kind: gamepad\n    colour: red\n").is_err());
        assert!(
            read("  keys:\n    kind: midi-controller\n").is_err(),
            "a controller names its port"
        );
        assert!(read("  a:\n    kind: gamepad\n  a:\n    kind: gamepad\n").is_err());
        let newer = Gear::from_yaml("version: 3\n").unwrap_err();
        assert!(newer.contains("newer Trama"), "{newer}");
    }

    #[test]
    fn a_synth_of_a_first_version_file_listens_on_channel_1() {
        let gear = Gear::from_yaml(
            "version: 1\ndevices:\n  mono:\n    kind: midi-synth\n    port: My Synth\n",
        )
        .unwrap();
        let mono = gear.get("mono").unwrap();
        assert_eq!(mono.channel(), Some(Channel::ONE));
        assert!(!gear.to_yaml().unwrap().contains("channel"));
    }

    #[test]
    fn a_synth_found_as_another_keeps_its_channel() {
        let gear = Gear::from_yaml(SKETCH).unwrap();
        let other = gear.get("mono").unwrap().found_as("Other Synth");
        assert_eq!(other.channel(), Channel::from_number(2));
    }

    #[test]
    fn a_device_changes_in_its_place() {
        let mut gear = Gear::from_yaml(SKETCH).unwrap();
        let synth = gear.get("soft").unwrap().found_as("Other Synth");
        assert_eq!(synth.to_string(), "port \"Other Synth\"");
        let keys = gear.get("keys").unwrap().found_as("Other Keys");
        assert_eq!(keys.to_string(), "port \"Other Keys\"");
        gear.set("soft", synth).unwrap();
        assert_eq!(gear.entries()[4].0, "soft");
        assert!(
            gear.set(
                "speakers",
                DeviceEntry::AudioOutput(SystemDevice::default())
            )
            .is_err()
        );
        assert!(gear.remove("soft"));
        assert!(!gear.remove("soft"));
        assert_eq!(gear.devices().count(), 4);
    }
}
