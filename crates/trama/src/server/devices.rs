// SPDX-License-Identifier: GPL-3.0-or-later

//! The open project's devices, on the project's thread: which of them are
//! connected, and the adapters that talk to them.
//!
//! When a project opens, every device of its `gear.yaml` that is there is
//! connected; the others are missing, and their connections do nothing
//! until they are. Once a second the MIDI ports are looked at again, and
//! gamepads say when they come and go: a missing device that appears is
//! connected, and one that goes is missing. A device whose port went away
//! and came back between two looks, as a device plugged out and in again
//! does, is connected again too. Trama never puts another device in a
//! missing one's place by itself.
//!
//! A synth listens on one MIDI channel, which its entry says: whatever
//! plays it reaches it on that channel.
//!
//! A MIDI port has two sides, which two devices of a project may share: a
//! synth with keys is a `midi-controller` on its input and a `midi-synth`
//! on its output. A grid takes both. A controller never listens to a port
//! Trama itself creates, so it never hears its own notes.
//!
//! The sound card is not here: it is the engine's clock, and opening it
//! opens the engine ([`super::project`]).
//!
//! Everything asked of the system goes through [`System`], so tests stand
//! in for the hardware.

use std::collections::HashMap;

use crossbeam_channel::{Receiver, Sender};
use rtrb::Consumer;
use trama_io::audio;
use trama_io::gamepad::{self, GamepadEvent, Gamepads};
use trama_io::grouping::{self, Membership};
use trama_io::midi::controller::MidiController;
use trama_io::midi::grid::{Grid, GridModel};
use trama_io::midi::synth::{SynthOutputs, SynthPort};
use trama_io::midi::watch::PortWatch;
use trama_io::midi::{self, MidiPorts, port_matches};
use trama_protocol::{Channel, Control, DeviceId, Input, MidiOut, Notification};

use super::log;
use crate::api::{DeviceInfo, GridSize, Offers, OtherDevice};
use crate::project::gear::{ControllerEntry, DeviceEntry, Gear, SynthEntry, SystemDevice};

/// What the adapters' threads tell the project's.
pub(super) enum DeviceEvent {
    /// From a grid or a MIDI controller, named as the project calls it.
    Input(Input),
    Gamepad(GamepadEvent),
}

/// What happened to the project's devices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Happened {
    /// From a device of the project, named as the project calls it.
    Input(Input),
    Connected(DeviceId),
    Missing(DeviceId),
}

/// The sound card's outputs and inputs, by the names the system gives
/// them.
#[derive(Clone, Debug, Default)]
pub(super) struct AudioDevices {
    pub(super) outputs: Vec<AudioDevice>,
    pub(super) inputs: Vec<AudioDevice>,
}

#[derive(Clone, Debug)]
pub(super) struct AudioDevice {
    pub(super) name: String,
    /// Whether it is the system's plumbing rather than gear.
    pub(super) system: bool,
}

/// What the devices need of the system.
pub(super) trait System {
    fn midi_ports(&mut self) -> Result<MidiPorts, String>;
    /// Those of `ports`, MIDI ports by their full names, that went away
    /// since the last time it was asked, whether or not they are back.
    fn ports_gone(&mut self, ports: &[String]) -> Vec<String>;
    fn audio_devices(&mut self) -> AudioDevices;
    /// Connects the grid of `model` on the ports `port` names. Its presses
    /// come back as [`DeviceEvent::Input`] from `device`, and it shows the
    /// lights `lights` brings until that closes. Returns the full name of
    /// its port.
    fn open_grid(
        &mut self,
        model: GridModel,
        device: DeviceId,
        port: &str,
        lights: Receiver<Notification>,
    ) -> Result<String, String>;
    /// Lets the grid go, once its lights have closed.
    fn close_grid(&mut self, device: DeviceId);
    /// Listens to the MIDI controller on the input port called `port`. Its
    /// controls come back as [`DeviceEvent::Input`] from `device`. Returns
    /// the full name of its port.
    fn open_controller(&mut self, device: DeviceId, port: &str) -> Result<String, String>;
    fn close_controller(&mut self, device: DeviceId);
    /// Sends `device`'s MIDI to `port`, on `channel`. Returns the full
    /// name of the port.
    fn open_synth(
        &mut self,
        device: DeviceId,
        port: &SynthPort,
        channel: Channel,
    ) -> Result<String, String>;
    fn close_synth(&mut self, device: DeviceId);
    /// Plays a note on synth `device`, on `channel` rather than its own.
    fn probe_synth(&mut self, device: DeviceId, channel: Channel);
    /// Live MIDI for a synth.
    fn send_midi(&mut self, notification: Notification);
    /// The engine whose MIDI the synths play from now on.
    fn set_engine(&mut self, midi: Consumer<MidiOut>, sample_rate: u32);
    /// Lets everything go, grids back as they were found.
    fn close(&mut self);
}

/// The computer's own MIDI ports, gamepads and sound cards.
pub(super) struct Hardware {
    events: Sender<DeviceEvent>,
    grids: Vec<(DeviceId, Grid)>,
    controllers: Vec<(DeviceId, MidiController)>,
    synths: Option<SynthOutputs>,
    to_synths: Option<Sender<Notification>>,
    gamepads: Option<Gamepads>,
    watch: Option<PortWatch>,
}

impl Hardware {
    /// Starts reading gamepads, which tell `events` when they come and go,
    /// and the thread that sends to synths.
    pub(super) fn start(events: Sender<DeviceEvent>) -> Hardware {
        let (to_synths, notifications) = crossbeam_channel::unbounded();
        let synths = SynthOutputs::start(notifications);
        let gamepad_events = events.clone();
        let gamepads = match Gamepads::start(move |event| {
            let _ = gamepad_events.send(DeviceEvent::Gamepad(event));
        }) {
            Ok(gamepads) => Some(gamepads),
            Err(error) => {
                log("gamepads", format!("{error}; carrying on without them"));
                None
            }
        };
        let watch = match PortWatch::start() {
            Ok(watch) => Some(watch),
            Err(error) => {
                log(
                    "midi",
                    format!("{error}; a device plugged out and in at once is not seen"),
                );
                None
            }
        };
        Hardware {
            events,
            grids: Vec::new(),
            controllers: Vec::new(),
            synths: Some(synths),
            to_synths: Some(to_synths),
            gamepads,
            watch,
        }
    }
}

impl System for Hardware {
    fn midi_ports(&mut self) -> Result<MidiPorts, String> {
        midi::list_ports().map_err(|error| error.to_string())
    }

    fn ports_gone(&mut self, ports: &[String]) -> Vec<String> {
        self.watch
            .as_ref()
            .map(|watch| watch.gone(ports))
            .unwrap_or_default()
    }

    fn audio_devices(&mut self) -> AudioDevices {
        match audio::list_devices() {
            Ok(report) => {
                let devices = |list: Vec<audio::DeviceInfo>| {
                    list.into_iter()
                        .map(|d| AudioDevice {
                            name: d.name,
                            system: d.system,
                        })
                        .collect()
                };
                AudioDevices {
                    outputs: devices(report.outputs),
                    inputs: devices(report.inputs),
                }
            }
            Err(_) => AudioDevices::default(),
        }
    }

    fn open_grid(
        &mut self,
        model: GridModel,
        device: DeviceId,
        port: &str,
        lights: Receiver<Notification>,
    ) -> Result<String, String> {
        let events = self.events.clone();
        let grid = Grid::connect(
            model,
            device,
            port,
            move |input| {
                let _ = events.send(DeviceEvent::Input(input));
            },
            lights,
        )
        .map_err(|error| error.to_string())?;
        let name = grid.port().to_string();
        self.grids.push((device, grid));
        Ok(name)
    }

    fn close_grid(&mut self, device: DeviceId) {
        if let Some(index) = self.grids.iter().position(|(id, _)| *id == device) {
            let (_, grid) = self.grids.remove(index);
            grid.join();
        }
    }

    fn open_controller(&mut self, device: DeviceId, port: &str) -> Result<String, String> {
        let events = self.events.clone();
        let controller = MidiController::connect(device, port, move |input| {
            let _ = events.send(DeviceEvent::Input(input));
        })
        .map_err(|error| error.to_string())?;
        let name = controller.port().to_string();
        self.controllers.push((device, controller));
        Ok(name)
    }

    fn close_controller(&mut self, device: DeviceId) {
        self.controllers.retain(|(id, _)| *id != device);
    }

    fn open_synth(
        &mut self,
        device: DeviceId,
        port: &SynthPort,
        channel: Channel,
    ) -> Result<String, String> {
        let synths = self.synths.as_ref().ok_or("Trama is stopping")?;
        synths
            .add(device, port, channel)
            .map_err(|error| error.to_string())
    }

    fn close_synth(&mut self, device: DeviceId) {
        if let Some(synths) = &self.synths {
            synths.remove(device);
        }
    }

    fn probe_synth(&mut self, device: DeviceId, channel: Channel) {
        if let Some(synths) = &self.synths {
            synths.probe(device, channel);
        }
    }

    fn send_midi(&mut self, notification: Notification) {
        if let Some(to_synths) = &self.to_synths {
            let _ = to_synths.send(notification);
        }
    }

    fn set_engine(&mut self, midi: Consumer<MidiOut>, sample_rate: u32) {
        if let Some(synths) = &self.synths {
            synths.set_engine(midi, sample_rate);
        }
    }

    fn close(&mut self) {
        drop(self.to_synths.take());
        if let Some(synths) = self.synths.take() {
            synths.join();
        }
        for (_, grid) in self.grids.drain(..) {
            grid.join();
        }
        self.controllers.clear();
        if let Some(gamepads) = self.gamepads.take() {
            gamepads.stop();
        }
    }
}

/// A server without hardware, as in tests: every device is missing.
pub(super) struct NoHardware;

impl System for NoHardware {
    fn midi_ports(&mut self) -> Result<MidiPorts, String> {
        Ok(no_ports())
    }

    fn ports_gone(&mut self, _: &[String]) -> Vec<String> {
        Vec::new()
    }

    fn audio_devices(&mut self) -> AudioDevices {
        AudioDevices::default()
    }

    fn open_grid(
        &mut self,
        _: GridModel,
        _: DeviceId,
        _: &str,
        _: Receiver<Notification>,
    ) -> Result<String, String> {
        Err("this server opens no devices".into())
    }

    fn close_grid(&mut self, _: DeviceId) {}

    fn open_controller(&mut self, _: DeviceId, _: &str) -> Result<String, String> {
        Err("this server opens no devices".into())
    }

    fn close_controller(&mut self, _: DeviceId) {}

    fn open_synth(&mut self, _: DeviceId, _: &SynthPort, _: Channel) -> Result<String, String> {
        Err("this server opens no devices".into())
    }

    fn close_synth(&mut self, _: DeviceId) {}

    fn probe_synth(&mut self, _: DeviceId, _: Channel) {}

    fn send_midi(&mut self, _: Notification) {}

    fn set_engine(&mut self, _: Consumer<MidiOut>, _: u32) {}

    fn close(&mut self) {}
}

/// Puts the devices of one piece of gear together. Gear with a known model
/// comes first, then the rest by name, and gear that is only the system's
/// plumbing comes last. The kinds of one piece of gear keep a fixed order.
fn arrange(others: &mut [OtherDevice]) {
    const KINDS: [&str; 6] = [
        "grid",
        "midi-controller",
        "midi-synth",
        "gamepad",
        "audio-output",
        "audio-input",
    ];
    let mut groups: HashMap<String, (bool, bool)> = HashMap::new();
    for other in others.iter() {
        let (plumbing, known) = groups.entry(other.group.clone()).or_insert((true, false));
        *plumbing &= other.system;
        *known |= other.model.is_some();
    }
    others.sort_by_cached_key(|other| {
        let (plumbing, known) = groups[&other.group];
        let kind = KINDS.iter().position(|k| *k == other.kind);
        (
            plumbing,
            !known,
            other.group.to_lowercase(),
            other.group.clone(),
            kind,
        )
    });
}

fn no_ports() -> MidiPorts {
    MidiPorts {
        inputs: Vec::new(),
        outputs: Vec::new(),
    }
}

pub(super) struct Devices {
    system: Box<dyn System>,
    events: Receiver<DeviceEvent>,
    /// Kept, so `events` stays open with no adapter to send.
    _sender: Sender<DeviceEvent>,
    slots: Vec<Slot>,
    /// The gamepads there are, by the name the gamepad adapter gives them,
    /// with the name the system gives them, in the order they came.
    gamepads: Vec<(DeviceId, String)>,
    /// What went wrong the last time the MIDI ports were looked at, so it
    /// is said once.
    midi_error: Option<String>,
}

/// A device of the project.
struct Slot {
    id: DeviceId,
    entry: DeviceEntry,
    state: State,
    /// Why it could not be connected the last time, so it is said once.
    error: Option<String>,
}

enum State {
    Missing,
    Grid {
        port: String,
        lights: Sender<Notification>,
    },
    Synth {
        port: String,
    },
    /// A MIDI controller, by the full name of its input port.
    Controller {
        port: String,
    },
    /// A gamepad, by the name the gamepad adapter gives it.
    Gamepad {
        handle: DeviceId,
        name: String,
    },
}

impl Devices {
    /// No devices yet, on the system `system` makes, whose adapters send
    /// what happens to the sender it is given.
    pub(super) fn new(system: impl FnOnce(Sender<DeviceEvent>) -> Box<dyn System>) -> Devices {
        let (sender, events) = crossbeam_channel::unbounded();
        Devices {
            system: system(sender.clone()),
            events,
            _sender: sender,
            slots: Vec::new(),
            gamepads: Vec::new(),
            midi_error: None,
        }
    }

    /// What the adapters send, for [`Devices::event`].
    pub(super) fn events(&self) -> Receiver<DeviceEvent> {
        self.events.clone()
    }

    /// Lets every device go, then connects those of `gear` that are there.
    /// Returns those connected.
    pub(super) fn set(&mut self, gear: &Gear) -> Vec<DeviceId> {
        for index in 0..self.slots.len() {
            self.disconnect(index);
        }
        self.slots = gear
            .devices()
            .map(|(id, entry)| Slot {
                id,
                entry: entry.clone(),
                state: State::Missing,
                error: None,
            })
            .collect();
        let ports = self.ports();
        self.connect_missing(&ports)
    }

    /// Adds `entry` as device `id`, or puts it in the place of the one
    /// called `id`, and connects it if it is there. Returns whether it is.
    pub(super) fn set_device(&mut self, id: DeviceId, entry: DeviceEntry) -> bool {
        let index = match self.slots.iter().position(|s| s.id == id) {
            Some(index) => {
                self.disconnect(index);
                self.slots[index].entry = entry;
                self.slots[index].error = None;
                index
            }
            None => {
                self.slots.push(Slot {
                    id,
                    entry,
                    state: State::Missing,
                    error: None,
                });
                self.slots.len() - 1
            }
        };
        let ports = self.ports();
        self.connect(index, &ports)
    }

    pub(super) fn remove(&mut self, id: DeviceId) {
        if let Some(index) = self.slots.iter().position(|s| s.id == id) {
            self.disconnect(index);
            self.slots.remove(index);
        }
    }

    /// Plays a note on synth `id`, on `channel` rather than the one it
    /// listens on, so a person hears which channel it answers to.
    pub(super) fn probe(&mut self, id: DeviceId, channel: Channel) -> Result<(), String> {
        let slot = self
            .slots
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| format!("the project has no device called {id}"))?;
        match slot.state {
            State::Synth { .. } => {
                self.system.probe_synth(id, channel);
                Ok(())
            }
            _ if matches!(slot.entry, DeviceEntry::MidiSynth(_)) => {
                Err(format!("{id} is not plugged in"))
            }
            _ => Err(format!("{id} is not a midi-synth")),
        }
    }

    /// Looks at the MIDI ports again, if a device of the project is on one:
    /// devices whose port went are missing, and missing devices that are
    /// there are connected.
    pub(super) fn rescan(&mut self) -> Vec<Happened> {
        let on_midi = self.slots.iter().any(|s| {
            matches!(
                s.entry,
                DeviceEntry::Grid(_) | DeviceEntry::MidiSynth(_) | DeviceEntry::MidiController(_)
            )
        });
        let in_use: Vec<String> = self
            .slots
            .iter()
            .filter(|s| !is_virtual(&s.entry))
            .filter_map(|s| match &s.state {
                State::Grid { port, .. } | State::Synth { port } | State::Controller { port } => {
                    Some(port.clone())
                }
                State::Missing | State::Gamepad { .. } => None,
            })
            .collect();
        let went = self.system.ports_gone(&in_use);
        if !on_midi {
            return Vec::new();
        }
        let ports = self.ports();
        let mut happened = Vec::new();
        for index in 0..self.slots.len() {
            let gone = match &self.slots[index].state {
                State::Grid { port, .. } => !ports.outputs.contains(port) || went.contains(port),
                State::Synth { port } => {
                    !is_virtual(&self.slots[index].entry)
                        && (!ports.outputs.contains(port) || went.contains(port))
                }
                State::Controller { port } => !ports.inputs.contains(port) || went.contains(port),
                State::Missing | State::Gamepad { .. } => false,
            };
            if gone {
                self.disconnect(index);
                happened.push(Happened::Missing(self.slots[index].id));
            }
        }
        let connected = self.connect_missing(&ports);
        // A device back on the port it went from is connected, never
        // missing.
        happened.retain(|h| !matches!(h, Happened::Missing(id) if connected.contains(id)));
        happened.extend(connected.into_iter().map(Happened::Connected));
        happened
    }

    /// What an adapter's event means for the project.
    pub(super) fn event(&mut self, event: DeviceEvent) -> Vec<Happened> {
        match event {
            DeviceEvent::Input(input) => vec![Happened::Input(input)],
            DeviceEvent::Gamepad(GamepadEvent::Input(input)) => self
                .slots
                .iter()
                .find(
                    |s| matches!(s.state, State::Gamepad { handle, .. } if handle == input.device),
                )
                .map(|slot| {
                    Happened::Input(Input {
                        device: slot.id,
                        ..input
                    })
                })
                .into_iter()
                .collect(),
            DeviceEvent::Gamepad(GamepadEvent::Connected { device, name }) => {
                if !self.gamepads.iter().any(|(handle, _)| *handle == device) {
                    self.gamepads.push((device, name));
                }
                self.connect_missing(&no_ports())
                    .into_iter()
                    .map(Happened::Connected)
                    .collect()
            }
            DeviceEvent::Gamepad(GamepadEvent::Disconnected { device }) => {
                self.gamepads.retain(|(handle, _)| *handle != device);
                let index = self.slots.iter().position(
                    |s| matches!(s.state, State::Gamepad { handle, .. } if handle == device),
                );
                match index {
                    Some(index) => {
                        self.disconnect(index);
                        vec![Happened::Missing(self.slots[index].id)]
                    }
                    None => Vec::new(),
                }
            }
        }
    }

    /// Sends a light to its grid, or live MIDI to the synths. Nothing
    /// reaches a missing device.
    pub(super) fn notify(&mut self, notification: Notification) {
        match notification {
            Notification::Light { device, .. } => {
                for slot in &self.slots {
                    if let State::Grid { lights, .. } = &slot.state {
                        if slot.id == device {
                            let _ = lights.send(notification);
                        }
                    }
                }
            }
            Notification::Midi { .. } => self.system.send_midi(notification),
            _ => {}
        }
    }

    pub(super) fn infos(&self) -> Vec<DeviceInfo> {
        self.slots.iter().map(Slot::info).collect()
    }

    pub(super) fn info(&self, id: DeviceId) -> Option<DeviceInfo> {
        self.slots.iter().find(|s| s.id == id).map(Slot::info)
    }

    /// The devices that are there and that no device of the project is
    /// connected as, with those of one piece of gear together: the real
    /// gear first, the system's plumbing last.
    pub(super) fn others(&mut self) -> Vec<OtherDevice> {
        let ports = self.ports();
        let taken = self.taken_outputs(None);
        let free: Vec<&String> = ports
            .outputs
            .iter()
            .filter(|p| !taken.contains(p))
            .collect();
        let midi = |kind: &str, model: Option<&str>, port: &str| {
            let Membership { group, part } = grouping::midi_port(port);
            OtherDevice {
                kind: kind.into(),
                model: model.map(Into::into),
                name: port.into(),
                group,
                part,
                system: midi::is_system_port(port),
            }
        };
        let mut others = Vec::new();
        for model in GridModel::ALL {
            for port in free.iter().filter(|p| port_matches(p, model.port())) {
                others.push(midi("grid", Some(model.name()), port));
            }
        }
        let is_grid = |port: &str| GridModel::ALL.iter().any(|m| port_matches(port, m.port()));
        for port in &free {
            if !is_grid(port) {
                others.push(midi("midi-synth", None, port));
            }
        }
        let taken = self.taken_inputs(None);
        for port in &ports.inputs {
            if !taken.contains(port) && !is_grid(port) && !self.is_own(port) {
                others.push(midi("midi-controller", None, port));
            }
        }
        let taken = self.taken_gamepads(None);
        for (handle, name) in &self.gamepads {
            if !taken.contains(handle) {
                others.push(OtherDevice {
                    kind: "gamepad".into(),
                    model: None,
                    name: name.clone(),
                    group: name.clone(),
                    part: String::new(),
                    system: false,
                });
            }
        }
        let audio = self.system.audio_devices();
        let named: Vec<(&str, AudioDevice)> = audio
            .outputs
            .into_iter()
            .map(|device| ("audio-output", device))
            .chain(
                audio
                    .inputs
                    .into_iter()
                    .map(|device| ("audio-input", device)),
            )
            .collect();
        let members = grouping::audio_devices(
            &named
                .iter()
                .map(|(_, d)| d.name.as_str())
                .collect::<Vec<_>>(),
        );
        for ((kind, device), Membership { group, part }) in named.into_iter().zip(members) {
            others.push(OtherDevice {
                kind: kind.into(),
                model: None,
                system: device.system,
                name: device.name,
                group,
                part,
            });
        }
        arrange(&mut others);
        others
    }

    /// Whether what `entry` looks for is there, and free for device `id`.
    pub(super) fn is_there(&mut self, entry: &DeviceEntry, id: Option<DeviceId>) -> bool {
        let wanted = |name: &str| {
            entry
                .looks_for()
                .is_none_or(|pattern| port_matches(name, pattern))
        };
        match entry {
            DeviceEntry::MidiSynth(_) if is_virtual(entry) => true,
            DeviceEntry::MidiSynth(_) => {
                let taken = self.taken_outputs(id);
                self.ports()
                    .outputs
                    .iter()
                    .any(|port| wanted(port) && !taken.contains(port))
            }
            DeviceEntry::Grid(_) => {
                let (outputs, inputs) = (self.taken_outputs(id), self.taken_inputs(id));
                self.ports()
                    .outputs
                    .iter()
                    .any(|port| wanted(port) && !outputs.contains(port) && !inputs.contains(port))
            }
            DeviceEntry::MidiController(_) => {
                let taken = self.taken_inputs(id);
                self.ports()
                    .inputs
                    .iter()
                    .any(|port| wanted(port) && !taken.contains(port) && !self.is_own(port))
            }
            DeviceEntry::Gamepad(_) => {
                let taken = self.taken_gamepads(id);
                self.gamepads
                    .iter()
                    .any(|(handle, name)| wanted(name) && !taken.contains(handle))
            }
            DeviceEntry::AudioOutput(_) => self
                .system
                .audio_devices()
                .outputs
                .iter()
                .any(|n| wanted(&n.name)),
            DeviceEntry::AudioInput(_) => self
                .system
                .audio_devices()
                .inputs
                .iter()
                .any(|n| wanted(&n.name)),
        }
    }

    pub(super) fn set_engine(&mut self, midi: Consumer<MidiOut>, sample_rate: u32) {
        self.system.set_engine(midi, sample_rate);
    }

    /// Lets every device go, grids back as they were found.
    pub(super) fn close(&mut self) {
        for index in 0..self.slots.len() {
            self.disconnect(index);
        }
        self.system.close();
    }

    /// The MIDI ports there are; none, said once, when the system cannot
    /// tell.
    fn ports(&mut self) -> MidiPorts {
        match self.system.midi_ports() {
            Ok(ports) => {
                self.midi_error = None;
                ports
            }
            Err(error) => {
                if self.midi_error.as_ref() != Some(&error) {
                    log("midi", format!("{error}; no MIDI device can be connected"));
                    self.midi_error = Some(error);
                }
                no_ports()
            }
        }
    }

    /// The output ports devices of the project other than `except` send
    /// to: grids' and synths'.
    fn taken_outputs(&self, except: Option<DeviceId>) -> Vec<String> {
        self.slots
            .iter()
            .filter(|s| Some(s.id) != except)
            .filter_map(|s| match &s.state {
                State::Grid { port, .. } | State::Synth { port } => Some(port.clone()),
                State::Missing | State::Controller { .. } | State::Gamepad { .. } => None,
            })
            .collect()
    }

    /// The input ports devices of the project other than `except` listen
    /// to: grids' and controllers'.
    fn taken_inputs(&self, except: Option<DeviceId>) -> Vec<String> {
        self.slots
            .iter()
            .filter(|s| Some(s.id) != except)
            .filter_map(|s| match &s.state {
                State::Grid { port, .. } | State::Controller { port } => Some(port.clone()),
                State::Missing | State::Synth { .. } | State::Gamepad { .. } => None,
            })
            .collect()
    }

    /// Whether the input port called `port` is one Trama creates: a virtual
    /// synth's, which plays what Trama sends.
    fn is_own(&self, port: &str) -> bool {
        self.slots.iter().any(|s| match &s.entry {
            DeviceEntry::MidiSynth(SynthEntry {
                virtual_port: Some(name),
                ..
            }) => port_matches(port, name),
            _ => false,
        })
    }

    fn taken_gamepads(&self, except: Option<DeviceId>) -> Vec<DeviceId> {
        self.slots
            .iter()
            .filter(|s| Some(s.id) != except)
            .filter_map(|s| match s.state {
                State::Gamepad { handle, .. } => Some(handle),
                _ => None,
            })
            .collect()
    }

    /// Connects every missing device that is there. Returns those
    /// connected.
    fn connect_missing(&mut self, ports: &MidiPorts) -> Vec<DeviceId> {
        let mut connected = Vec::new();
        for index in 0..self.slots.len() {
            if matches!(self.slots[index].state, State::Missing) && self.connect(index, ports) {
                connected.push(self.slots[index].id);
            }
        }
        connected
    }

    /// Connects device `index` if what it looks for is there and free.
    /// Returns whether it is connected.
    fn connect(&mut self, index: usize, ports: &MidiPorts) -> bool {
        let id = self.slots[index].id;
        let entry = self.slots[index].entry.clone();
        let wanted = |name: &str| {
            entry
                .looks_for()
                .is_none_or(|pattern| port_matches(name, pattern))
        };
        let opened = match &entry {
            DeviceEntry::Grid(_) => {
                let (outputs, inputs) = (self.taken_outputs(Some(id)), self.taken_inputs(Some(id)));
                let (Some(model), Some(pattern)) = (entry.grid_model(), entry.looks_for()) else {
                    return false;
                };
                if !ports
                    .outputs
                    .iter()
                    .any(|p| wanted(p) && !outputs.contains(p) && !inputs.contains(p))
                {
                    return false;
                }
                let (lights, shown) = crossbeam_channel::unbounded();
                self.system
                    .open_grid(model, id, pattern, shown)
                    .map(|port| State::Grid { port, lights })
            }
            DeviceEntry::MidiSynth(SynthEntry {
                virtual_port: Some(name),
                ..
            }) => self
                .system
                .open_synth(
                    id,
                    &SynthPort::Virtual(name.clone()),
                    entry.channel().unwrap_or(Channel::ONE),
                )
                .map(|port| State::Synth { port }),
            DeviceEntry::MidiSynth(_) => {
                let taken = self.taken_outputs(Some(id));
                let Some(port) = ports
                    .outputs
                    .iter()
                    .find(|p| wanted(p) && !taken.contains(p))
                else {
                    return false;
                };
                self.system
                    .open_synth(
                        id,
                        &SynthPort::Named(port.clone()),
                        entry.channel().unwrap_or(Channel::ONE),
                    )
                    .map(|port| State::Synth { port })
            }
            DeviceEntry::MidiController(ControllerEntry { .. }) => {
                let taken = self.taken_inputs(Some(id));
                let Some(port) = ports
                    .inputs
                    .iter()
                    .find(|p| wanted(p) && !taken.contains(p) && !self.is_own(p))
                else {
                    return false;
                };
                self.system
                    .open_controller(id, port)
                    .map(|port| State::Controller { port })
            }
            DeviceEntry::Gamepad(SystemDevice { .. }) => {
                let taken = self.taken_gamepads(Some(id));
                let Some((handle, name)) = self
                    .gamepads
                    .iter()
                    .find(|(handle, name)| wanted(name) && !taken.contains(handle))
                else {
                    return false;
                };
                Ok(State::Gamepad {
                    handle: *handle,
                    name: name.clone(),
                })
            }
            DeviceEntry::AudioOutput(_) | DeviceEntry::AudioInput(_) => return false,
        };
        let slot = &mut self.slots[index];
        match opened {
            Ok(state) => {
                slot.state = state;
                slot.error = None;
                true
            }
            Err(error) => {
                if slot.error.as_ref() != Some(&error) {
                    log("device", format!("{}: {error}", slot.id));
                    slot.error = Some(error);
                }
                false
            }
        }
    }

    /// Lets device `index` go, if it is connected.
    fn disconnect(&mut self, index: usize) {
        let id = self.slots[index].id;
        match std::mem::replace(&mut self.slots[index].state, State::Missing) {
            State::Grid { lights, .. } => {
                // Closing its lights lets the grid go back as it was found.
                drop(lights);
                self.system.close_grid(id);
            }
            State::Synth { .. } => self.system.close_synth(id),
            State::Controller { .. } => self.system.close_controller(id),
            State::Missing | State::Gamepad { .. } => {}
        }
    }
}

impl Slot {
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            name: self.id.to_string(),
            kind: self.entry.kind_name().into(),
            looks_for: self.entry.to_string(),
            connected: match &self.state {
                State::Missing => None,
                State::Grid { port, .. } | State::Synth { port } | State::Controller { port } => {
                    Some(port.clone())
                }
                State::Gamepad { name, .. } => Some(name.clone()),
            },
            offers: offers(&self.entry),
            channel: self.entry.channel().map(Channel::number),
        }
    }
}

/// What a device of `entry` offers connections, as its adapter knows it.
/// The sound card's channels are the card's to say.
pub(super) fn offers(entry: &DeviceEntry) -> Offers {
    let names = |controls: &[Control]| {
        controls
            .iter()
            .filter_map(|control| match control {
                Control::Named(name) => Some(name.to_string()),
                _ => None,
            })
            .collect()
    };
    match entry {
        DeviceEntry::Grid(grid) => {
            let layout = GridModel::from_name(&grid.model).map(GridModel::layout);
            Offers {
                pads: layout.map(|layout| GridSize {
                    rows: layout.rows,
                    columns: layout.columns,
                }),
                named: layout.map(|layout| names(layout.named)).unwrap_or_default(),
                lights: true,
                ..Offers::default()
            }
        }
        DeviceEntry::Gamepad(_) => Offers {
            named: names(&gamepad::CONTROLS),
            ..Offers::default()
        },
        DeviceEntry::MidiController(_) => Offers {
            midi_controls: true,
            ..Offers::default()
        },
        DeviceEntry::MidiSynth(_) => Offers {
            midi_input: true,
            ..Offers::default()
        },
        DeviceEntry::AudioOutput(_) | DeviceEntry::AudioInput(_) => Offers::default(),
    }
}

fn is_virtual(entry: &DeviceEntry) -> bool {
    matches!(
        entry,
        DeviceEntry::MidiSynth(SynthEntry {
            virtual_port: Some(_),
            ..
        })
    )
}
