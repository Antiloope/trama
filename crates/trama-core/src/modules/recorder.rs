// SPDX-License-Identifier: GPL-3.0-or-later

//! A recorder: audio in, the same audio out, and takes of it on disk.
//!
//! Inputs: `in` for a mono recorder, `in_left` and `in_right` for a stereo
//! one (cables that reach one are summed); `record`, which starts a take
//! and, pressed again, ends it; `pause`, which pauses the take and resumes
//! it; `keep`, which keeps the last `capture` seconds it heard as a take of
//! their own, whether a take is under way or not. Outputs: `out`, or
//! `out_left` and `out_right`, what reached the inputs as it came; and the
//! lights of `record` (red while it records, flashing red while paused,
//! dim otherwise), `pause` (yellow while paused, dim while it records, off
//! without a take) and `keep` (dim, or off when it captures nothing).
//!
//! Its engine half is a recorder node, which copies everything it hears to
//! a tape and reports the sample each take starts, pauses, resumes and
//! stops on; a take changes when the engine says it did.

use trama_protocol::{
    Action, Cell, Color, EngineCommand, EngineEvent, Light, LightMode, ModuleId, NodeId, NodeKind,
    Notification, TakeAction, TakeState,
};

use crate::module::{Effects, EngineHalf, Module, Port, PortKind};
use crate::modules::ModuleState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecorderSettings {
    /// 1 (mono) or 2 (stereo).
    pub channels: u8,
    /// How many of the last seconds it heard `keep` keeps, up to
    /// [`MAX_CAPTURE`]; 0 keeps nothing. They are held in memory, taken
    /// when the recorder is added: five minutes of stereo at 48 kHz take
    /// about 115 MB.
    pub capture: u32,
}

impl Default for RecorderSettings {
    /// Stereo, keeping the last five minutes.
    fn default() -> RecorderSettings {
        RecorderSettings {
            channels: 2,
            capture: 300,
        }
    }
}

/// The most seconds a recorder captures: an hour.
pub const MAX_CAPTURE: u32 = 3600;

const MONO: [Port; 8] = [
    Port::input("in", PortKind::Audio, true),
    Port::input("record", PortKind::Control, true),
    Port::input("pause", PortKind::Control, true),
    Port::input("keep", PortKind::Control, true),
    Port::output("out", PortKind::Audio),
    Port::output("record", PortKind::Lights),
    Port::output("pause", PortKind::Lights),
    Port::output("keep", PortKind::Lights),
];

const STEREO: [Port; 10] = [
    Port::input("in_left", PortKind::Audio, true),
    Port::input("in_right", PortKind::Audio, true),
    Port::input("record", PortKind::Control, true),
    Port::input("pause", PortKind::Control, true),
    Port::input("keep", PortKind::Control, true),
    Port::output("out_left", PortKind::Audio),
    Port::output("out_right", PortKind::Audio),
    Port::output("record", PortKind::Lights),
    Port::output("pause", PortKind::Lights),
    Port::output("keep", PortKind::Lights),
];

pub(crate) struct Recorder {
    id: ModuleId,
    node: NodeId,
    settings: RecorderSettings,
    /// What the engine last said the take does.
    state: TakeState,
    /// What the take was asked to do and the engine has not said yet.
    asked: Option<TakeState>,
}

impl Recorder {
    pub(crate) fn new(
        id: ModuleId,
        node: NodeId,
        settings: RecorderSettings,
    ) -> Result<Recorder, &'static str> {
        if !(1..=2).contains(&settings.channels) {
            return Err("a recorder has 1 or 2 channels");
        }
        if settings.capture > MAX_CAPTURE {
            return Err("a recorder captures an hour at most");
        }
        Ok(Recorder {
            id,
            node,
            settings,
            state: TakeState::Stopped,
            asked: None,
        })
    }

    /// What the take does once the engine has done what it was asked.
    fn going_to(&self) -> TakeState {
        self.asked.unwrap_or(self.state)
    }

    fn ask(&mut self, action: TakeAction, out: &mut Effects) {
        if action != TakeAction::Keep {
            self.asked = Some(after(action, self.going_to()));
        }
        out.engine(EngineCommand::Take {
            node: self.node,
            action,
        });
    }

    fn notification(&self) -> Notification {
        Notification::Take {
            module: self.id,
            state: self.state,
        }
    }
}

/// What a take in `state` does after `action`.
fn after(action: TakeAction, state: TakeState) -> TakeState {
    match action {
        TakeAction::Start | TakeAction::Resume => TakeState::Recording,
        TakeAction::Pause => TakeState::Paused,
        TakeAction::Stop => TakeState::Stopped,
        TakeAction::Keep => state,
    }
}

impl Module for Recorder {
    fn ports(&self) -> &[Port] {
        if self.settings.channels == 1 {
            &MONO
        } else {
            &STEREO
        }
    }

    fn describe(&self) -> ModuleState {
        ModuleState::Recorder(self.settings)
    }

    fn receive(&mut self, input: &str, _cell: Option<Cell>, action: Action, out: &mut Effects) {
        if !matches!(action, Action::Press { .. }) {
            return;
        }
        match (input, self.going_to()) {
            ("record", TakeState::Stopped) => self.ask(TakeAction::Start, out),
            ("record", _) => self.ask(TakeAction::Stop, out),
            ("pause", TakeState::Recording) => self.ask(TakeAction::Pause, out),
            ("pause", TakeState::Paused) => self.ask(TakeAction::Resume, out),
            ("keep", _) if self.settings.capture > 0 => self.ask(TakeAction::Keep, out),
            _ => {}
        }
    }

    fn engine_event(&mut self, event: EngineEvent, out: &mut Effects) {
        let EngineEvent::Take { action, .. } = event else {
            return;
        };
        let state = after(action, self.state);
        if self.asked == Some(state) {
            self.asked = None;
        }
        if state != self.state {
            self.state = state;
            out.notify(self.notification());
        }
    }

    fn light(&self, output: &str, _cell: Option<Cell>) -> Light {
        match (output, self.state) {
            ("record", TakeState::Recording) => Light::solid(Color::Red),
            ("record", TakeState::Paused) => Light {
                color: Color::Red,
                mode: LightMode::Flash,
            },
            ("record", TakeState::Stopped) => Light::solid(Color::Dim),
            ("pause", TakeState::Paused) => Light::solid(Color::Yellow),
            ("pause", TakeState::Recording) => Light::solid(Color::Dim),
            ("keep", _) if self.settings.capture > 0 => Light::solid(Color::Dim),
            _ => Light::OFF,
        }
    }

    fn engine_half(&self) -> EngineHalf {
        EngineHalf::Node(NodeKind::Recorder {
            channels: self.settings.channels,
        })
    }

    fn state(&self, out: &mut Vec<Notification>) {
        out.push(self.notification());
    }

    fn renamed(&mut self, id: ModuleId) {
        self.id = id;
    }

    fn shutdown(&mut self, out: &mut Effects) {
        if self.going_to() != TakeState::Stopped {
            self.ask(TakeAction::Stop, out);
        }
    }
}
