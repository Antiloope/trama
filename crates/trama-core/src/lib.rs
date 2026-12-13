// SPDX-License-Identifier: GPL-3.0-or-later

//! The brain of Trama.
//!
//! The core owns the patch: the devices it knows, the modules, and the
//! connections between them. It is the only part allowed to change them or
//! the modules' state. Its job, over and over:
//!
//! 1. receive an `Input` and follow the connections from that control to
//!    the inputs of modules (or receive a `Command` for one input); a
//!    moving value that no transform maps covers the input's [`Span`];
//! 2. let each of those modules handle it;
//! 3. send what the modules produce where their outputs are connected:
//!    engine commands ([`Output::Engine`]), notes to synths and samplers
//!    among them, MIDI to devices and the lights of controls
//!    ([`Output::Notify`]);
//! 4. when modules or connections change, describe the engine patch anew
//!    ([`Core::take_engine_patch`]).
//!
//! Every project has a main clock, [`MAIN_CLOCK`]. A module that follows a
//! tempo follows the clock connected to its `clock` input, and plays only
//! while one is: nothing is connected by default.
//!
//! A device and a module of the patch never share a name, so the text of
//! a point ([`text`]) can only mean one of them.
//!
//! Each device has a kind ([`DeviceKind`]), and connections only use what
//! that kind has: no lights on a gamepad, no pads on a synth.
//!
//! The core has no devices, no audio and no threads of its own: every method
//! takes a message or a change and returns the messages to send. That makes
//! it plain logic, easy to test.

pub mod device;
pub mod module;
pub mod modules;
pub mod music;
pub mod patch;
pub mod text;

use std::collections::{BTreeSet, HashMap};

pub use device::DeviceKind;
pub use module::{Direction, Port, PortKind, Shape, Span};
use module::{Effect, Effects, EngineHalf, Module};
use modules::clock::Clock;
use modules::gain::Gain;
use modules::keyboard::Keyboard;
use modules::looper::Looper;
use modules::metronome::Metronome;
use modules::mixer::Mixer;
use modules::recorder::Recorder;
use modules::sampler::{Region, Sampler};
use modules::step_sequencer::StepSequencer;
use modules::synth::Synth;
pub use modules::{ModuleSettings, ModuleState};
pub use patch::{Connection, Curve, Keys, PatchError, Point, RowButtons, Transform, Zone};
pub use text::TextError;
use text::{Parsed, RESERVED_NAMES};
use trama_protocol::midi::CC_ALL_NOTES_OFF;
use trama_protocol::{
    Action, Cell, Channel, ClockDescription, Command, Control, DeviceId, EngineCommand,
    EngineEvent, EnginePatch, Input, Jack, Light, MidiMessage, ModuleId, Name, NodeId, NodeKind,
    Notification, StepPlayerDescription,
};

/// The project's main clock.
pub const MAIN_CLOCK: ModuleId = match ModuleId::new("clock") {
    Some(id) => id,
    None => panic!("not a name"),
};

/// Graph nodes for the sound card's channels, above every module's node.
const AUDIO_IN_NODES: u32 = 0xFFFE_0000;
const AUDIO_OUT_NODES: u32 = 0xFFFF_0000;

#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    Engine(EngineCommand),
    /// To every adapter.
    Notify(Notification),
}

struct Slot {
    id: ModuleId,
    /// Its node in the audio graph, if its engine half is one.
    node: NodeId,
    module: Box<dyn Module>,
}

pub struct Core {
    devices: Vec<(DeviceId, DeviceKind)>,
    modules: Vec<Slot>,
    next_node: u32,
    connections: Vec<Connection>,
    /// Between `start` and `shutdown`, the core sends lights and MIDI.
    started: bool,
    /// What each lit control shows, so only changes are sent.
    shown: HashMap<(DeviceId, Control), Light>,
    engine_patch_changed: bool,
}

impl Core {
    /// A core with only the main clock, at `bpm`.
    pub fn new(bpm: f64) -> Core {
        Core {
            devices: Vec::new(),
            modules: vec![Slot {
                id: MAIN_CLOCK,
                node: NodeId(0),
                module: Box::new(Clock::new(MAIN_CLOCK, bpm)),
            }],
            next_node: 1,
            connections: Vec::new(),
            started: false,
            shown: HashMap::new(),
            engine_patch_changed: true,
        }
    }

    /// Adds `device` to the devices connections can use, if it is not
    /// there already.
    pub fn add_device(&mut self, device: DeviceId, kind: DeviceKind) -> Result<(), PatchError> {
        if self.device_kind(device) == Some(kind) {
            return Ok(());
        }
        self.check_name(device.name())?;
        self.devices.push((device, kind));
        Ok(())
    }

    /// Removes `device` and every connection it has, turning off what they
    /// lit.
    pub fn remove_device(&mut self, device: DeviceId) -> Result<Vec<Output>, PatchError> {
        let index = self
            .devices
            .iter()
            .position(|(id, _)| *id == device)
            .ok_or(PatchError::UnknownDevice(device))?;
        let (gone, kept): (Vec<Connection>, Vec<Connection>) = self
            .connections
            .iter()
            .partition(|c| c.from.device() == Some(device) || c.to.device() == Some(device));
        if gone
            .iter()
            .any(|c| matches!(self.carries(c), PortKind::Notes | PortKind::Clock))
        {
            self.engine_patch_changed = true;
        }
        let mut out = Vec::new();
        for connection in &gone {
            self.unlight(connection, &mut out);
        }
        self.connections = kept;
        self.devices.remove(index);
        Ok(out)
    }

    /// What `device` should show, for a device that has just appeared and
    /// has seen none of it.
    pub fn show_again(&mut self, device: DeviceId) -> Vec<Output> {
        self.shown.retain(|(shown, _), _| *shown != device);
        let mut out = Vec::new();
        self.refresh_lights(&mut out);
        out
    }

    /// Whether `name` is free for a new device or module.
    fn check_name(&self, name: Name) -> Result<(), PatchError> {
        if RESERVED_NAMES.contains(&name.as_str()) {
            return Err(PatchError::ReservedName(name));
        }
        let taken = self.devices.iter().any(|(d, _)| d.name() == name)
            || self.modules.iter().any(|s| s.id.name() == name);
        if taken {
            return Err(PatchError::NameTaken(name));
        }
        Ok(())
    }

    pub fn devices(&self) -> impl Iterator<Item = (DeviceId, DeviceKind)> + '_ {
        self.devices.iter().copied()
    }

    pub fn device_kind(&self, device: DeviceId) -> Option<DeviceKind> {
        self.devices
            .iter()
            .find(|(id, _)| *id == device)
            .map(|(_, kind)| *kind)
    }

    pub fn add_module(
        &mut self,
        id: ModuleId,
        settings: ModuleSettings,
    ) -> Result<Vec<Output>, PatchError> {
        self.restore_module(id, ModuleState::from(settings))
    }

    /// Adds module `id` as `state` describes it, as another module was when
    /// it was described. The main clock is the only clock: give its tempo to
    /// [`Core::new`].
    pub fn restore_module(
        &mut self,
        id: ModuleId,
        state: ModuleState,
    ) -> Result<Vec<Output>, PatchError> {
        if self.slot(id).is_some() {
            return Err(PatchError::DuplicateModule(id));
        }
        self.check_name(id.name())?;
        let node = NodeId(self.next_node);
        let invalid = |reason| PatchError::InvalidSettings { module: id, reason };
        let mut module: Box<dyn Module> = match state {
            ModuleState::Clock { .. } => {
                return Err(invalid("a project has one clock, its main clock"));
            }
            ModuleState::StepSequencer(state) => {
                Box::new(StepSequencer::restore(id, state).map_err(invalid)?)
            }
            ModuleState::Gain(settings) => Box::new(Gain::new(node, settings).map_err(invalid)?),
            ModuleState::Mixer(state) => Box::new(Mixer::new(node, state).map_err(invalid)?),
            ModuleState::Looper(state) => Box::new(Looper::new(node, state).map_err(invalid)?),
            ModuleState::Keyboard(settings) => Box::new(Keyboard::new(settings).map_err(invalid)?),
            ModuleState::Synth(settings) => Box::new(Synth::new(node, settings).map_err(invalid)?),
            ModuleState::Sampler(state) => Box::new(Sampler::new(node, state).map_err(invalid)?),
            ModuleState::Recorder(settings) => {
                Box::new(Recorder::new(id, node, settings).map_err(invalid)?)
            }
            ModuleState::Metronome(settings) => Box::new(Metronome::new(node, settings)),
        };
        self.next_node += 1;
        let mut out = Vec::new();
        if self.started {
            let mut effects = Effects::default();
            module.start(&mut effects);
            self.route(id, effects, &mut out);
        }
        self.modules.push(Slot { id, node, module });
        self.engine_patch_changed = true;
        Ok(out)
    }

    /// Gives module `id` the settings of `state`, a preset for a module
    /// of its kind, while it plays: a synth glides to its new sound and
    /// keeps its notes, a gain glides to its level, a keyboard lets go of
    /// its notes and plays on its new channel. The other kinds take a
    /// preset only when they are added, with [`Core::restore_module`].
    pub fn use_preset(
        &mut self,
        id: ModuleId,
        state: &ModuleState,
    ) -> Result<Vec<Output>, PatchError> {
        let slot = self
            .modules
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or(PatchError::UnknownModule(id))?;
        let kind = slot.module.describe().kind();
        if state.kind() != kind {
            return Err(PatchError::OtherKind {
                module: id,
                kind,
                preset: state.kind(),
            });
        }
        let mut effects = Effects::default();
        if !slot.module.take_preset(state, &mut effects) {
            return Err(PatchError::NoPreset { module: id, kind });
        }
        let mut out = Vec::new();
        self.route(id, effects, &mut out);
        self.engine_patch_changed = true;
        self.refresh_lights(&mut out);
        Ok(out)
    }

    /// Puts samples on pads of the sampler `id`: each change names a pad,
    /// from 0, and what it holds now, `None` to empty it. Either every
    /// change is made or none. The sound itself reaches the engine apart.
    pub fn set_samples(
        &mut self,
        id: ModuleId,
        changes: &[(u8, Option<Region>)],
    ) -> Result<Vec<Output>, PatchError> {
        let slot = self
            .modules
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or(PatchError::UnknownModule(id))?;
        let sampler = slot
            .module
            .as_sampler()
            .ok_or(PatchError::NotASampler(id))?;
        sampler
            .set(changes)
            .map_err(|reason| PatchError::InvalidSample { module: id, reason })?;
        let mut out = Vec::new();
        self.refresh_lights(&mut out);
        Ok(out)
    }

    /// Calls module `from` by the name `to`, in every connection too. Its
    /// state and its engine half stay as they are.
    pub fn rename_module(&mut self, from: ModuleId, to: ModuleId) -> Result<(), PatchError> {
        if from == MAIN_CLOCK {
            return Err(PatchError::MainClock);
        }
        let index = self
            .modules
            .iter()
            .position(|s| s.id == from)
            .ok_or(PatchError::UnknownModule(from))?;
        self.check_name(to.name())?;
        self.modules[index].id = to;
        self.modules[index].module.renamed(to);
        for connection in &mut self.connections {
            connection.from = connection.from.module_renamed(from, to);
            connection.to = connection.to.module_renamed(from, to);
        }
        self.engine_patch_changed = true;
        Ok(())
    }

    /// Calls device `from` by the name `to`, in every connection too. What
    /// it shows is sent again once the device is there by its new name,
    /// with [`Core::show_again`].
    pub fn rename_device(&mut self, from: DeviceId, to: DeviceId) -> Result<(), PatchError> {
        let index = self
            .devices
            .iter()
            .position(|(id, _)| *id == from)
            .ok_or(PatchError::UnknownDevice(from))?;
        self.check_name(to.name())?;
        self.devices[index].0 = to;
        for connection in &mut self.connections {
            connection.from = connection.from.device_renamed(from, to);
            connection.to = connection.to.device_renamed(from, to);
        }
        self.shown.retain(|(device, _), _| *device != from);
        self.engine_patch_changed = true;
        Ok(())
    }

    /// Gives module `id` the settings of `state`, a module of its own kind.
    /// A kind that takes a preset while it plays takes them so; any other
    /// is added again as `state` says, under its name, and gets back each
    /// of its connections that its new inputs and outputs still take. If
    /// `state` cannot be a module, the module stays as it was.
    pub fn change_module(
        &mut self,
        id: ModuleId,
        state: ModuleState,
    ) -> Result<Vec<Output>, PatchError> {
        if id == MAIN_CLOCK {
            return Err(PatchError::MainClock);
        }
        let before = self.module_state(id).ok_or(PatchError::UnknownModule(id))?;
        match self.use_preset(id, &state) {
            Err(PatchError::NoPreset { .. }) => {}
            result => return result,
        }
        let connections: Vec<Connection> = self
            .connections
            .iter()
            .filter(|c| c.from.module_id() == Some(id) || c.to.module_id() == Some(id))
            .copied()
            .collect();
        let mut out = self.remove_module(id)?;
        let refused = match self.restore_module(id, state) {
            Ok(added) => {
                out.extend(added);
                None
            }
            Err(error) => {
                out.extend(self.restore_module(id, before)?);
                Some(error)
            }
        };
        for connection in connections {
            if let Ok(made) = self.connect(connection) {
                out.extend(made);
            }
        }
        match refused {
            Some(error) => Err(error),
            None => Ok(out),
        }
    }

    /// Removes module `id` and every connection it has. It leaves nothing
    /// hanging first: no bent pitch, no lit control.
    pub fn remove_module(&mut self, id: ModuleId) -> Result<Vec<Output>, PatchError> {
        if id == MAIN_CLOCK {
            return Err(PatchError::MainClock);
        }
        let index = self
            .modules
            .iter()
            .position(|s| s.id == id)
            .ok_or(PatchError::UnknownModule(id))?;
        let mut out = Vec::new();
        let mut effects = Effects::default();
        self.modules[index].module.shutdown(&mut effects);
        self.route(id, effects, &mut out);
        let (gone, kept) = self
            .connections
            .iter()
            .partition(|c| c.from.module_id() == Some(id) || c.to.module_id() == Some(id));
        self.connections = kept;
        for connection in gone {
            self.unlight(&connection, &mut out);
        }
        self.modules.remove(index);
        self.engine_patch_changed = true;
        Ok(out)
    }

    pub fn modules(&self) -> impl Iterator<Item = ModuleId> + '_ {
        self.modules.iter().map(|s| s.id)
    }

    /// The modules that follow a tempo with no clock connected to them, so
    /// they do not play.
    pub fn without_clock(&self) -> Vec<ModuleId> {
        self.modules
            .iter()
            .filter(|slot| {
                let follows = slot
                    .module
                    .ports()
                    .iter()
                    .any(|p| p.direction == Direction::Input && p.kind == PortKind::Clock);
                follows && self.clock_of(slot.id).is_none()
            })
            .map(|slot| slot.id)
            .collect()
    }

    /// Module `id`'s definition: its inputs and outputs.
    pub fn ports(&self, id: ModuleId) -> Option<&[Port]> {
        Some(self.slot(id)?.module.ports())
    }

    /// Module `id` as it is, to add it again with [`Core::restore_module`].
    pub fn module_state(&self, id: ModuleId) -> Option<ModuleState> {
        Some(self.slot(id)?.module.describe())
    }

    /// The node of the audio graph that module `id`'s engine half is, if it
    /// is one.
    pub fn node(&self, id: ModuleId) -> Option<NodeId> {
        let slot = self.slot(id)?;
        matches!(
            slot.module.engine_half(),
            EngineHalf::Node(_) | EngineHalf::Looper { .. } | EngineHalf::Metronome { .. }
        )
        .then_some(slot.node)
    }

    /// The module whose engine half is node `node`.
    pub fn module_of(&self, node: NodeId) -> Option<ModuleId> {
        self.modules
            .iter()
            .find(|s| s.node == node && self.node(s.id) == Some(node))
            .map(|s| s.id)
    }

    /// The point `text` names in this patch, written as [`text`] says.
    pub fn point(&self, text: &str) -> Result<Point, TextError> {
        let (owner, part) = match text::parse(text)? {
            Parsed::Point(point) => return Ok(point),
            Parsed::Named { owner, part } => (owner, part),
        };
        let module = ModuleId::from(owner);
        if let Some(slot) = self.slot(module) {
            return slot
                .module
                .ports()
                .iter()
                .find(|p| p.name == part)
                .map(|p| Point::module(module, p.name))
                .ok_or_else(|| TextError::NoSuchPort {
                    module,
                    port: part.into(),
                });
        }
        let device = DeviceId::from(owner);
        if self.device_kind(device).is_none() {
            return Err(TextError::Unknown(owner));
        }
        if part == "midi" {
            return Ok(Point::Midi(device));
        }
        let name = Name::new(part).ok_or_else(|| TextError::Syntax {
            text: text.into(),
            expected: "a control is named with lowercase letters, digits, - and _",
        })?;
        Ok(Point::control(device, Control::Named(name)))
    }

    /// The connection that lights the controls `connection` takes presses
    /// from: from the module's light output of the same name back to them.
    /// `None` if `connection` does not go from controls to a control input
    /// with such a light, or the controls have no lights.
    pub fn light_back(&self, connection: &Connection) -> Option<Connection> {
        let Point::Module { module, port } = connection.to else {
            return None;
        };
        if !matches!(
            connection.from,
            Point::Control { .. } | Point::Pads { .. } | Point::RowButtons { .. }
        ) {
            return None;
        }
        let kind = self.device_kind(connection.from.device()?)?;
        if !kind.has_lights() {
            return None;
        }
        let ports = self.ports(module)?;
        let is_control_input = ports.iter().any(|p| {
            p.name == port && p.direction == Direction::Input && p.kind == PortKind::Control
        });
        let light = ports.iter().find(|p| {
            p.name == port && p.direction == Direction::Output && p.kind == PortKind::Lights
        })?;
        is_control_input
            .then(|| Connection::new(Point::module(module, light.name), connection.from))
    }

    /// Connects `connection`. One that is connected already takes the
    /// transform of `connection` instead, in one step, so what it carries
    /// never stops on the way.
    pub fn connect(&mut self, connection: Connection) -> Result<Vec<Output>, PatchError> {
        if let Some(index) = self
            .connections
            .iter()
            .position(|c| c.from == connection.from && c.to == connection.to)
        {
            if let Some(transform) = connection.transform {
                let kind = self.carries(&self.connections[index]);
                if kind != PortKind::Control || !transform.is_valid() {
                    return Err(PatchError::InvalidTransform);
                }
            }
            self.connections[index].transform = connection.transform;
            return Ok(Vec::new());
        }
        let kind = self.check(&connection)?;
        self.connections.push(connection);
        if matches!(kind, PortKind::Audio | PortKind::Notes | PortKind::Clock) {
            self.engine_patch_changed = true;
        }
        let mut out = Vec::new();
        self.refresh_lights(&mut out);
        Ok(out)
    }

    pub fn disconnect(&mut self, from: &Point, to: &Point) -> Result<Vec<Output>, PatchError> {
        let index = self
            .connections
            .iter()
            .position(|c| c.from == *from && c.to == *to)
            .ok_or(PatchError::NotConnected)?;
        if matches!(
            self.carries(&self.connections[index]),
            PortKind::Audio | PortKind::Notes | PortKind::Clock
        ) {
            self.engine_patch_changed = true;
        }
        let connection = self.connections.remove(index);
        let mut out = Vec::new();
        self.unlight(&connection, &mut out);
        // A module that loses its clock stops, whatever the clock does.
        if let (Point::Module { module: clock, .. }, Point::Module { module, port }) =
            (connection.from, connection.to)
        {
            let lost_clock = self
                .port(module, port, Direction::Input)
                .is_ok_and(|p| p.kind == PortKind::Clock);
            if lost_clock {
                if let Some(slot) = self.modules.iter_mut().find(|s| s.id == module) {
                    let mut effects = Effects::default();
                    slot.module
                        .engine_event(EngineEvent::Stopped { clock }, &mut effects);
                    self.route(module, effects, &mut out);
                }
                self.refresh_lights(&mut out);
            }
        }
        // A note held by what was connected would never be let go.
        if let Point::Module { module, port } = connection.to {
            let notes = self
                .port(module, port, Direction::Input)
                .is_ok_and(|p| p.kind == PortKind::Notes);
            if let Some(node) = self.instrument(module).filter(|_| notes) {
                out.push(Output::Engine(EngineCommand::PlayMidi {
                    node,
                    message: MidiMessage::ControlChange {
                        channel: Channel::ONE,
                        controller: CC_ALL_NOTES_OFF,
                        value: 0,
                    },
                }));
            }
        }
        Ok(out)
    }

    pub fn connections(&self) -> &[Connection] {
        &self.connections
    }

    /// The engine patch, if modules or connections changed it since it was
    /// last taken. It carries every module's state, such as the patterns,
    /// so commands sent before it do not need sending again.
    pub fn take_engine_patch(&mut self) -> Option<EnginePatch> {
        if !self.engine_patch_changed {
            return None;
        }
        self.engine_patch_changed = false;
        Some(self.engine_patch())
    }

    /// What the modules show right now, as the notifications that would
    /// bring something that has seen none of them up to date: each clock's
    /// transport, each sequencer's steps and playhead.
    pub fn state(&self) -> Vec<Notification> {
        let mut out = Vec::new();
        for slot in &self.modules {
            slot.module.state(&mut out);
        }
        out
    }

    /// Everything to send when Trama starts: every light, and whatever each
    /// module sends first, such as a centered pitch bend.
    pub fn start(&mut self) -> Vec<Output> {
        self.started = true;
        let mut out = Vec::new();
        for index in 0..self.modules.len() {
            let mut effects = Effects::default();
            self.modules[index].module.start(&mut effects);
            self.route(self.modules[index].id, effects, &mut out);
        }
        self.refresh_lights(&mut out);
        out
    }

    /// Everything to send before Trama quits: clocks stop, synths are
    /// silenced, gains muted, lights turned off.
    pub fn shutdown(&mut self) -> Vec<Output> {
        let mut out = Vec::new();
        for index in 0..self.modules.len() {
            let mut effects = Effects::default();
            self.modules[index].module.shutdown(&mut effects);
            self.route(self.modules[index].id, effects, &mut out);
        }
        for ((device, control), light) in self.shown.drain() {
            if light != Light::OFF {
                out.push(Output::Notify(Notification::Light {
                    device,
                    control,
                    light: Light::OFF,
                }));
            }
        }
        self.started = false;
        out
    }

    pub fn handle_input(&mut self, input: &Input) -> Vec<Output> {
        let commands = self.commands(input);
        let mut out = Vec::new();
        for command in commands {
            self.deliver(command, &mut out);
        }
        self.refresh_lights(&mut out);
        out
    }

    /// What `input` brings to the inputs of modules, following the
    /// connections from its control, as [`Core::handle_input`] delivers it.
    pub fn commands(&self, input: &Input) -> Vec<Command> {
        let mut commands = Vec::new();
        for connection in &self.connections {
            let Point::Module { module, port } = connection.to else {
                continue;
            };
            let cell = match connection.from {
                Point::Control { device, control }
                    if device == input.device && control == input.control =>
                {
                    None
                }
                Point::Pads { device, zone } if device == input.device => {
                    match zone.cell(input.control) {
                        Some(cell) => Some(cell),
                        None => continue,
                    }
                }
                Point::RowButtons { device, rows } if device == input.device => {
                    match rows.cell(input.control) {
                        Some(cell) => Some(cell),
                        None => continue,
                    }
                }
                Point::Keys { device, keys } if device == input.device => {
                    let Some(note) = keys.note(input.control) else {
                        continue;
                    };
                    let place = note - keys.first;
                    match self.port(module, port, Direction::Input).map(|p| p.shape) {
                        Ok(Shape::Keyboard) => Some(Cell {
                            row: 0,
                            column: note,
                        }),
                        Ok(Shape::Grid { columns: 1, .. }) => Some(Cell {
                            row: place,
                            column: 0,
                        }),
                        Ok(Shape::Grid { .. }) => Some(Cell {
                            row: 0,
                            column: place,
                        }),
                        Ok(Shape::One) | Err(_) => continue,
                    }
                }
                _ => continue,
            };
            let span = self
                .port(module, port, Direction::Input)
                .ok()
                .and_then(|p| p.span);
            let action = match (connection.transform, span, input.action) {
                (Some(transform), _, Action::Move { value }) => Action::Move {
                    value: transform.apply(value),
                },
                (None, Some(span), Action::Move { value }) => Action::Move {
                    value: Transform {
                        from: input.control.travel(),
                        to: (span.low, span.high),
                        curve: span.curve,
                    }
                    .apply(value),
                },
                (_, _, action) => action,
            };
            commands.push(Command {
                module,
                input: port,
                cell,
                action,
            });
        }
        commands
    }

    /// Hands `command` to its module, as if a connected control had sent
    /// it. Ignored if the module has no such control input.
    pub fn handle_command(&mut self, command: Command) -> Vec<Output> {
        let mut out = Vec::new();
        let is_control_input = self.ports(command.module).is_some_and(|ports| {
            ports.iter().any(|p| {
                p.name == command.input
                    && p.direction == Direction::Input
                    && p.kind == PortKind::Control
            })
        });
        if is_control_input {
            self.deliver(command, &mut out);
            self.refresh_lights(&mut out);
        }
        out
    }

    pub fn handle_engine_event(&mut self, event: EngineEvent) -> Vec<Output> {
        let mut out = Vec::new();
        let concerned: Vec<ModuleId> = match event {
            EngineEvent::StepStarted { player, .. } => vec![player],
            EngineEvent::ClockStep { clock, .. } => vec![clock],
            EngineEvent::Track { node, .. }
            | EngineEvent::Clip { node, .. }
            | EngineEvent::Take { node, .. }
            | EngineEvent::Beat { node, .. }
            | EngineEvent::BeatEnded { node, .. } => self
                .modules
                .iter()
                .filter(|s| s.node == node)
                .map(|s| s.id)
                .collect(),
            EngineEvent::Started { clock } | EngineEvent::Stopped { clock } => self
                .modules
                .iter()
                .map(|s| s.id)
                .filter(|&id| id == clock || self.clock_of(id) == Some(clock))
                .collect(),
        };
        for id in concerned {
            if let Some(slot) = self.modules.iter_mut().find(|s| s.id == id) {
                let mut effects = Effects::default();
                slot.module.engine_event(event, &mut effects);
                self.route(id, effects, &mut out);
            }
        }
        self.refresh_lights(&mut out);
        out
    }

    fn slot(&self, id: ModuleId) -> Option<&Slot> {
        self.modules.iter().find(|s| s.id == id)
    }

    fn deliver(&mut self, command: Command, out: &mut Vec<Output>) {
        let Some(slot) = self.modules.iter_mut().find(|s| s.id == command.module) else {
            return;
        };
        let mut effects = Effects::default();
        slot.module
            .receive(command.input, command.cell, command.action, &mut effects);
        self.route(command.module, effects, out);
    }

    /// Sends what module `id` produced where its outputs are connected.
    fn route(&self, id: ModuleId, effects: Effects, out: &mut Vec<Output>) {
        for effect in effects.items {
            match effect {
                Effect::Engine(command) => out.push(Output::Engine(command)),
                Effect::Notify(notification) => out.push(Output::Notify(notification)),
                Effect::Midi { output, message } if self.started => {
                    let from = Point::module(id, output);
                    for connection in self.connections.iter().filter(|c| c.from == from) {
                        match connection.to {
                            Point::Midi(device) => {
                                out.push(Output::Notify(Notification::Midi { device, message }));
                            }
                            Point::Module { module, .. } => {
                                if let Some(node) = self.instrument(module) {
                                    out.push(Output::Engine(EngineCommand::PlayMidi {
                                        node,
                                        message,
                                    }));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Effect::Midi { .. } => {}
            }
        }
    }

    /// The node of module `id`, if it is one that plays notes.
    fn instrument(&self, id: ModuleId) -> Option<NodeId> {
        let slot = self.slot(id)?;
        match slot.module.engine_half() {
            EngineHalf::Node(kind) if kind.takes_notes() => Some(slot.node),
            _ => None,
        }
    }

    /// The clock module `id` follows: the one connected to its clock input,
    /// if it has one and something is connected to it.
    fn clock_of(&self, id: ModuleId) -> Option<ModuleId> {
        let input = self
            .slot(id)?
            .module
            .ports()
            .iter()
            .find(|p| p.direction == Direction::Input && p.kind == PortKind::Clock)?;
        self.connections.iter().find_map(|c| match (c.from, c.to) {
            (Point::Module { module: clock, .. }, Point::Module { module, port })
                if module == id && port == input.name =>
            {
                Some(clock)
            }
            _ => None,
        })
    }

    /// Sends the light of every lit control that changed.
    fn refresh_lights(&mut self, out: &mut Vec<Output>) {
        if !self.started {
            return;
        }
        for connection in &self.connections {
            let Point::Module { module, port } = connection.from else {
                continue;
            };
            let Some(slot) = self.modules.iter().find(|s| s.id == module) else {
                continue;
            };
            let lit: Vec<(DeviceId, Control, Light)> = match connection.to {
                Point::Control { device, control } => {
                    vec![(device, control, slot.module.light(port, None))]
                }
                Point::Pads { device, zone } => zone
                    .pads()
                    .map(|pad| {
                        let light = zone
                            .cell(pad)
                            .map_or(Light::OFF, |cell| slot.module.light(port, Some(cell)));
                        (device, pad, light)
                    })
                    .collect(),
                Point::RowButtons { device, rows } => rows
                    .buttons()
                    .map(|button| {
                        let light = rows
                            .cell(button)
                            .map_or(Light::OFF, |cell| slot.module.light(port, Some(cell)));
                        (device, button, light)
                    })
                    .collect(),
                _ => continue,
            };
            for (device, control, light) in lit {
                if self.shown.get(&(device, control)) != Some(&light) {
                    self.shown.insert((device, control), light);
                    out.push(Output::Notify(Notification::Light {
                        device,
                        control,
                        light,
                    }));
                }
            }
        }
    }

    /// Turns off the controls a connection that is going away lit.
    fn unlight(&mut self, connection: &Connection, out: &mut Vec<Output>) {
        if connection.from.module_id().is_none() {
            return;
        }
        let Some(device) = connection.to.device() else {
            return;
        };
        for control in connection.to.controls() {
            if let Some(light) = self.shown.remove(&(device, control)) {
                if light != Light::OFF {
                    out.push(Output::Notify(Notification::Light {
                        device,
                        control,
                        light: Light::OFF,
                    }));
                }
            }
        }
    }

    fn port(
        &self,
        id: ModuleId,
        name: &'static str,
        direction: Direction,
    ) -> Result<Port, PatchError> {
        let slot = self.slot(id).ok_or(PatchError::UnknownModule(id))?;
        slot.module
            .ports()
            .iter()
            .find(|p| p.name == name && p.direction == direction)
            .copied()
            .ok_or(PatchError::NoSuchPort {
                module: id,
                port: name,
            })
    }

    /// What an existing connection carries.
    fn carries(&self, connection: &Connection) -> PortKind {
        let port = match (connection.from, connection.to) {
            (Point::Module { module, port }, _) => self.port(module, port, Direction::Output),
            (_, Point::Module { module, port }) => self.port(module, port, Direction::Input),
            _ => return PortKind::Audio,
        };
        port.map_or(PortKind::Audio, |p| p.kind)
    }

    /// Whether `connection` can join the patch, and what it would carry.
    fn check(&self, connection: &Connection) -> Result<PortKind, PatchError> {
        let Connection {
            from,
            to,
            transform,
        } = *connection;
        let source = self.end(from, Direction::Output)?;
        let destination = self.end(to, Direction::Input)?;
        let cannot = PatchError::CannotConnect {
            from: Box::new(from),
            to: Box::new(to),
        };
        let same_shape = |a: Shape, b: Shape| {
            matches!(
                (a, b),
                (Shape::One, Shape::One) | (Shape::Grid { .. }, Shape::Grid { .. })
            )
        };
        // Keys are in a line, so they meet a keyboard, a row or a column.
        let takes_keys = |shape: Shape| match shape {
            Shape::Keyboard => true,
            Shape::Grid { rows, columns } => rows == 1 || columns == 1,
            Shape::One => false,
        };
        let kind = match (source, destination) {
            (End::Controls(shape), End::Port(input))
                if input.kind == PortKind::Control && same_shape(shape, input.shape) =>
            {
                PortKind::Control
            }
            (End::Keys, End::Port(input))
                if input.kind == PortKind::Control && takes_keys(input.shape) =>
            {
                PortKind::Control
            }
            (End::Port(output), End::Lit(shape))
                if output.kind == PortKind::Lights && same_shape(output.shape, shape) =>
            {
                PortKind::Lights
            }
            (End::Port(output), End::Midi)
                if matches!(output.kind, PortKind::Notes | PortKind::Clock) =>
            {
                output.kind
            }
            (End::Audio, End::Audio) => PortKind::Audio,
            (End::Audio, End::Port(input)) if input.kind == PortKind::Audio => PortKind::Audio,
            (End::Port(output), End::Audio) if output.kind == PortKind::Audio => PortKind::Audio,
            (End::Port(output), End::Port(input))
                if output.kind == input.kind
                    && matches!(
                        output.kind,
                        PortKind::Audio | PortKind::Notes | PortKind::Clock
                    ) =>
            {
                output.kind
            }
            _ => return Err(cannot),
        };

        if let Some(transform) = transform {
            if kind != PortKind::Control || !transform.is_valid() {
                return Err(PatchError::InvalidTransform);
            }
        }
        // An input and an output may share a name, so a port is only taken
        // by a connection at the same end.
        for (point, end, is_from) in [(from, source, true), (to, destination, false)] {
            if let (Point::Module { module, port }, End::Port(definition)) = (point, end) {
                let taken = self.connections.iter().any(|c| {
                    let same_end = if is_from { c.from } else { c.to };
                    same_end == point
                });
                if !definition.several && taken {
                    return Err(PatchError::PortTaken { module, port });
                }
            }
        }
        if kind == PortKind::Lights {
            self.check_light_owner(to)?;
        }
        if kind == PortKind::Audio {
            if let (Some(source), Some(destination)) = (from.module_id(), to.module_id()) {
                if source == destination || self.audio_reaches(destination, source) {
                    return Err(PatchError::Loop);
                }
            }
        }
        Ok(kind)
    }

    /// What `point` is at one end of a connection: the end that produces
    /// (`Output`) or the end that receives (`Input`).
    fn end(&self, point: Point, direction: Direction) -> Result<End, PatchError> {
        if let Some(device) = point.device() {
            let kind = self
                .device_kind(device)
                .ok_or(PatchError::UnknownDevice(device))?;
            if let Some(lacking) = lacking(kind, point, direction) {
                return Err(PatchError::Lacks {
                    device,
                    kind,
                    lacking,
                });
            }
        }
        match point {
            Point::Pads { zone, .. } if zone.rows == 0 || zone.columns == 0 => {
                return Err(PatchError::InvalidZone);
            }
            Point::RowButtons { rows, .. } if rows.count == 0 => {
                return Err(PatchError::InvalidZone);
            }
            Point::Keys { keys, .. } if keys.count().is_none() => {
                return Err(PatchError::InvalidZone);
            }
            _ => {}
        }
        let shape = |point: Point| match point {
            Point::Pads { zone, .. } => Shape::Grid {
                rows: zone.rows,
                columns: zone.columns,
            },
            Point::RowButtons { rows, .. } => Shape::Grid {
                rows: rows.count,
                columns: 1,
            },
            _ => Shape::One,
        };
        let wrong_way = || PatchError::CannotConnect {
            from: Box::new(point),
            to: Box::new(point),
        };
        Ok(match (point, direction) {
            (Point::Module { module, port }, direction) => {
                End::Port(self.port(module, port, direction)?)
            }
            (
                Point::Control { .. } | Point::Pads { .. } | Point::RowButtons { .. },
                Direction::Output,
            ) => End::Controls(shape(point)),
            (
                Point::Control { .. } | Point::Pads { .. } | Point::RowButtons { .. },
                Direction::Input,
            ) => End::Lit(shape(point)),
            (Point::Keys { .. }, Direction::Output) => End::Keys,
            (Point::Midi(_), Direction::Input) => End::Midi,
            (Point::AudioIn(_), Direction::Output) | (Point::AudioOut(_), Direction::Input) => {
                End::Audio
            }
            (Point::Keys { .. } | Point::Midi(_) | Point::AudioIn(_) | Point::AudioOut(_), _) => {
                return Err(wrong_way());
            }
        })
    }

    fn check_light_owner(&self, to: Point) -> Result<(), PatchError> {
        let Some(device) = to.device() else {
            return Ok(());
        };
        let wanted = to.controls();
        for connection in &self.connections {
            if connection.from.module_id().is_none() || connection.to.device() != Some(device) {
                continue;
            }
            if let Some(&control) = connection.to.controls().iter().find(|c| wanted.contains(c)) {
                return Err(PatchError::LightTaken { device, control });
            }
        }
        Ok(())
    }

    /// Whether audio from module `from` reaches module `to` through
    /// connections between modules.
    fn audio_reaches(&self, from: ModuleId, to: ModuleId) -> bool {
        let mut seen = BTreeSet::new();
        let mut waiting = vec![from];
        while let Some(module) = waiting.pop() {
            if module == to {
                return true;
            }
            if !seen.insert(module) {
                continue;
            }
            for connection in &self.connections {
                if connection.from.module_id() == Some(module) {
                    if let Some(next) = connection.to.module_id() {
                        if self.carries(connection) == PortKind::Audio {
                            waiting.push(next);
                        }
                    }
                }
            }
        }
        false
    }

    fn engine_patch(&self) -> EnginePatch {
        let mut patch = EnginePatch::default();
        for slot in &self.modules {
            let midi_to = |kind: PortKind| -> Vec<DeviceId> {
                self.connections
                    .iter()
                    .filter_map(|c| match (c.from, c.to) {
                        (Point::Module { module, port }, Point::Midi(device))
                            if module == slot.id
                                && self
                                    .port(module, port, Direction::Output)
                                    .is_ok_and(|p| p.kind == kind) =>
                        {
                            Some(device)
                        }
                        _ => None,
                    })
                    .collect()
            };
            match slot.module.engine_half() {
                EngineHalf::None => {}
                EngineHalf::Clock { bpm, beats_per_bar } => patch.clocks.push(ClockDescription {
                    id: slot.id,
                    bpm,
                    beats_per_bar,
                    midi_to: midi_to(PortKind::Clock),
                }),
                EngineHalf::StepPlayer {
                    channel,
                    pulses_per_step,
                    gate_pulses,
                    pattern,
                } => {
                    // Without a clock there is nothing to step to.
                    if let Some(clock) = self.clock_of(slot.id) {
                        patch.step_players.push(StepPlayerDescription {
                            id: slot.id,
                            clock,
                            channel,
                            pulses_per_step,
                            gate_pulses,
                            pattern,
                            midi_to: midi_to(PortKind::Notes),
                            nodes: self.instruments_of(slot.id),
                        });
                    }
                }
                EngineHalf::Node(kind) => {
                    patch.graph.add(slot.node, kind);
                }
                EngineHalf::Looper {
                    tracks,
                    scenes,
                    channels,
                    seconds,
                    synced,
                } => {
                    let clock = if synced { self.clock_of(slot.id) } else { None };
                    patch.graph.add(
                        slot.node,
                        NodeKind::Looper {
                            tracks,
                            scenes,
                            channels,
                            seconds,
                            synced,
                            clock,
                        },
                    );
                }
                EngineHalf::Metronome { accent } => {
                    let clock = self.clock_of(slot.id);
                    patch
                        .graph
                        .add(slot.node, NodeKind::Metronome { accent, clock });
                }
            }
        }

        let mut card_nodes = BTreeSet::new();
        for connection in &self.connections {
            if self.carries(connection) != PortKind::Audio {
                continue;
            }
            let (Some(from), Some(to)) = (
                self.jack(connection.from, Direction::Output),
                self.jack(connection.to, Direction::Input),
            ) else {
                continue;
            };
            for (point, jack) in [(connection.from, from), (connection.to, to)] {
                let kind = match point {
                    Point::AudioIn(channel) => NodeKind::AudioInput { channel },
                    Point::AudioOut(channel) => NodeKind::AudioOutput { channel },
                    _ => continue,
                };
                if card_nodes.insert(jack.node) {
                    patch.graph.add(jack.node, kind);
                }
            }
            patch.graph.connect(from, to);
        }
        patch
    }

    /// The nodes that play the notes of module `id`.
    fn instruments_of(&self, id: ModuleId) -> Vec<NodeId> {
        let mut nodes = Vec::new();
        for connection in &self.connections {
            if let (Point::Module { module, port }, Point::Module { module: to, .. }) =
                (connection.from, connection.to)
            {
                let notes = self
                    .port(module, port, Direction::Output)
                    .is_ok_and(|p| p.kind == PortKind::Notes);
                if let Some(node) = self.instrument(to).filter(|_| module == id && notes) {
                    if !nodes.contains(&node) {
                        nodes.push(node);
                    }
                }
            }
        }
        nodes
    }

    /// The graph jack an audio point is.
    fn jack(&self, point: Point, direction: Direction) -> Option<Jack> {
        match point {
            Point::AudioIn(channel) => Some(NodeId(AUDIO_IN_NODES + u32::from(channel)).jack(0)),
            Point::AudioOut(channel) => Some(NodeId(AUDIO_OUT_NODES + u32::from(channel)).jack(0)),
            Point::Module { module, port } => {
                let slot = self.slot(module)?;
                let index = slot
                    .module
                    .ports()
                    .iter()
                    .filter(|p| p.direction == direction && p.kind == PortKind::Audio)
                    .position(|p| p.name == port)?;
                Some(slot.node.jack(index as u16))
            }
            _ => None,
        }
    }
}

/// What a device of `kind` lacks to be `point` at the end of a connection
/// that goes in `direction`, if it lacks anything.
fn lacking(kind: DeviceKind, point: Point, direction: Direction) -> Option<&'static str> {
    let (has, what) = match point {
        Point::Midi(_) => return (!kind.has_midi_input()).then_some("MIDI input"),
        Point::Pads { .. }
        | Point::Control {
            control: Control::Pad { .. },
            ..
        } => (kind.has_pads(), "pads"),
        Point::RowButtons { .. }
        | Point::Control {
            control: Control::RowButton { .. },
            ..
        } => (kind.has_pads(), "buttons beside rows"),
        Point::Control {
            control: Control::Named(_),
            ..
        } => (kind.has_named_controls(), "controls by name"),
        Point::Keys { .. }
        | Point::Control {
            control: Control::Key { .. },
            ..
        } => (kind.has_midi_controls(), "keys"),
        Point::Control {
            control: Control::Knob { .. },
            ..
        } => (kind.has_midi_controls(), "knobs"),
        Point::Control {
            control: Control::Bend { .. },
            ..
        } => (kind.has_midi_controls(), "pitch bend wheel"),
        _ => return None,
    };
    if !has {
        return Some(what);
    }
    (direction == Direction::Input && !kind.has_lights()).then_some("lights")
}

/// One end of a connection, as far as checking it goes.
#[derive(Clone, Copy)]
enum End {
    /// Controls of a device, which send presses and values.
    Controls(Shape),
    /// A range of keys, which meets a keyboard, a row or a column.
    Keys,
    /// Controls of a device, which are lit.
    Lit(Shape),
    Midi,
    /// A channel of the sound card.
    Audio,
    Port(Port),
}
