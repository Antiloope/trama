// SPDX-License-Identifier: GPL-3.0-or-later

//! Synths with a MIDI input: hardware, or programs on virtual ports.
//!
//! One thread sends to every synth. Synths come and go while it runs, each
//! a device with a name and the MIDI channel it listens on, and each gets
//! the MIDI addressed to it from two places:
//!
//! - the engine's queue: notes and clock placed on exact samples, sent at
//!   their sample's moment plus a fixed delay;
//! - notifications: live controls such as pitch bend, sent right away.
//!
//! Every channel message leaves on the synth's channel, whatever channel it
//! was made on. When a synth goes, it is told to let go of every note on
//! its channel.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use midir::MidiOutputConnection;
use rtrb::Consumer;
use trama_protocol::midi::CC_ALL_NOTES_OFF;
use trama_protocol::{Channel, DeviceId, MidiMessage, MidiOut, Notification};

use super::clock_map::ClockMap;
use crate::error::Result;

/// How far behind the engine's computation MIDI is sent. Big enough that a
/// message is never late because the thread woke up a little late, small
/// enough not to feel.
const LATENCY: Duration = Duration::from_millis(10);

/// Longest the thread sleeps without checking the engine's queue.
const MAX_WAIT: Duration = Duration::from_millis(1);

/// The note a probe plays: middle C, loud enough to hear.
const PROBE_NOTE: u8 = 60;
const PROBE_VELOCITY: u8 = 100;

/// How long a probe's note lasts.
pub const PROBE_LENGTH: Duration = Duration::from_secs(1);

/// Where to send the synth's MIDI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SynthPort {
    /// The output port with this name, or else the first whose name
    /// contains it, ignoring case.
    Named(String),
    /// A new port with this name that other programs connect to.
    Virtual(String),
}

pub struct SynthOutputs {
    thread: JoinHandle<()>,
    changes: Sender<Change>,
}

/// What changes on the thread while it sends.
enum Change {
    Add(DeviceId, MidiOutputConnection, Channel),
    Probe(DeviceId, Channel),
    Remove(DeviceId),
    Engine(Consumer<MidiOut>, u32),
}

impl SynthOutputs {
    /// Starts sending, to no synth until [`SynthOutputs::add`] adds one,
    /// the [`Notification::Midi`] that arrive on `notifications`. MIDI for
    /// a device that is not a synth here is dropped.
    pub fn start(notifications: Receiver<Notification>) -> SynthOutputs {
        let (changes, inbox) = crossbeam_channel::unbounded();
        let thread = thread::Builder::new()
            .name("synth-midi".into())
            .spawn(move || Scheduler::new().run(&inbox, &notifications))
            .expect("could not start a thread");
        SynthOutputs { thread, changes }
    }

    /// Sends what the engine whose MIDI queue is `midi` places, at
    /// `sample_rate`, from now on, in place of any engine before it.
    pub fn set_engine(&self, midi: Consumer<MidiOut>, sample_rate: u32) {
        let _ = self.changes.send(Change::Engine(midi, sample_rate));
    }

    /// Opens `port` and sends `device`'s MIDI to it, on `channel`, in
    /// place of any port `device` had. Returns the full name of the port.
    pub fn add(&self, device: DeviceId, port: &SynthPort, channel: Channel) -> Result<String> {
        let (connection, name) = match port {
            SynthPort::Named(pattern) => super::connect_output(pattern)?,
            SynthPort::Virtual(name) => (super::create_virtual_output(name)?, name.clone()),
        };
        let _ = self.changes.send(Change::Add(device, connection, channel));
        Ok(name)
    }

    /// Plays one note on `device`, on `channel` rather than the one it
    /// listens on, for [`PROBE_LENGTH`]: to find the channel it listens on.
    pub fn probe(&self, device: DeviceId, channel: Channel) {
        let _ = self.changes.send(Change::Probe(device, channel));
    }

    /// Stops sending to `device` and closes its port.
    pub fn remove(&self, device: DeviceId) {
        let _ = self.changes.send(Change::Remove(device));
    }

    /// Waits until everything pending has been sent. Call it after closing
    /// the notification channel.
    pub fn join(self) {
        let _ = self.thread.join();
    }
}

/// A message waiting for its moment. Ordered by time, then by arrival, so
/// messages for the same instant keep the engine's order.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Pending {
    at: Instant,
    order: u64,
    to: DeviceId,
    bytes: [u8; 3],
    len: u8,
    /// Sent on the channel it was made on, as a probe's note is, rather
    /// than the synth's.
    own_channel: bool,
}

/// A synth the thread sends to.
struct Output {
    device: DeviceId,
    connection: MidiOutputConnection,
    channel: Channel,
}

impl Output {
    /// Tells the synth to let go of every note on its channel.
    fn let_go(&mut self) {
        let all_off = MidiMessage::ControlChange {
            channel: self.channel,
            controller: CC_ALL_NOTES_OFF,
            value: 0,
        };
        let _ = self.connection.send(all_off.encode().as_bytes());
    }
}

struct Scheduler {
    outputs: Vec<Output>,
    engine: Option<Consumer<MidiOut>>,
    clock: ClockMap,
    pending: BinaryHeap<Reverse<Pending>>,
    order: u64,
}

impl Scheduler {
    fn new() -> Scheduler {
        Scheduler {
            outputs: Vec::new(),
            engine: None,
            clock: ClockMap::new(1),
            pending: BinaryHeap::new(),
            order: 0,
        }
    }

    fn run(mut self, changes: &Receiver<Change>, notifications: &Receiver<Notification>) {
        loop {
            while let Ok(change) = changes.try_recv() {
                self.change(change);
            }
            self.take_from_engine();
            let now = Instant::now();
            self.send_due(now);

            let wait = self
                .pending
                .peek()
                .map_or(MAX_WAIT, |Reverse(next)| {
                    next.at.saturating_duration_since(now)
                })
                .min(MAX_WAIT);
            match notifications.recv_timeout(wait) {
                Ok(Notification::Midi { device, message }) => {
                    self.send(device, message.encode().as_bytes(), false);
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        // Shutting down: send what is left (such as the last note off) now.
        while let Ok(change) = changes.try_recv() {
            self.change(change);
        }
        self.take_from_engine();
        while let Some(Reverse(message)) = self.pending.pop() {
            self.send_pending(&message);
        }
    }

    fn change(&mut self, change: Change) {
        match change {
            Change::Add(device, connection, channel) => {
                self.remove(device);
                self.outputs.push(Output {
                    device,
                    connection,
                    channel,
                });
            }
            Change::Probe(device, channel) => self.probe(device, channel),
            Change::Remove(device) => self.remove(device),
            Change::Engine(midi, sample_rate) => {
                // Samples count from 0 again: the anchors of the engine
                // before say nothing about this one.
                self.take_from_engine();
                self.engine = Some(midi);
                self.clock = ClockMap::new(sample_rate);
            }
        }
    }

    fn take_from_engine(&mut self) {
        while let Some(out) = self.engine.as_mut().and_then(|engine| engine.pop().ok()) {
            match out {
                MidiOut::Anchor { sample, at } => self.clock.add_anchor(sample, at),
                MidiOut::Message {
                    to,
                    at_sample,
                    message,
                } => self.schedule(to, at_sample, message),
            }
        }
    }

    fn remove(&mut self, device: DeviceId) {
        if let Some(index) = self.outputs.iter().position(|o| o.device == device) {
            self.outputs.remove(index).let_go();
        }
    }

    fn probe(&mut self, device: DeviceId, channel: Channel) {
        let on = MidiMessage::NoteOn {
            channel,
            note: PROBE_NOTE,
            velocity: PROBE_VELOCITY,
        };
        let off = MidiMessage::NoteOff {
            channel,
            note: PROBE_NOTE,
            velocity: 0,
        };
        self.send(device, on.encode().as_bytes(), true);
        self.push(device, Instant::now() + PROBE_LENGTH, off, true);
    }

    fn schedule(&mut self, to: DeviceId, at_sample: u64, message: MidiMessage) {
        let at = self.clock.time_of(at_sample).unwrap_or_else(Instant::now) + LATENCY;
        self.push(to, at, message, false);
    }

    fn push(&mut self, to: DeviceId, at: Instant, message: MidiMessage, own_channel: bool) {
        let encoded = message.encode();
        let mut bytes = [0; 3];
        let len = encoded.as_bytes().len();
        bytes[..len].copy_from_slice(encoded.as_bytes());
        self.order += 1;
        self.pending.push(Reverse(Pending {
            at,
            order: self.order,
            to,
            bytes,
            len: len as u8,
            own_channel,
        }));
    }

    fn send_due(&mut self, now: Instant) {
        while self
            .pending
            .peek()
            .is_some_and(|Reverse(next)| next.at <= now)
        {
            if let Some(Reverse(message)) = self.pending.pop() {
                self.send_pending(&message);
            }
        }
    }

    fn send_pending(&mut self, message: &Pending) {
        let bytes = &message.bytes[..usize::from(message.len)];
        self.send(message.to, bytes, message.own_channel);
    }

    /// Sends `bytes` to synth `to`, on its channel unless `own_channel`.
    fn send(&mut self, to: DeviceId, bytes: &[u8], own_channel: bool) {
        let Some(output) = self.outputs.iter_mut().find(|o| o.device == to) else {
            return;
        };
        let mut sent = [0; 3];
        let sent = &mut sent[..bytes.len().min(3)];
        sent.copy_from_slice(&bytes[..sent.len()]);
        if !own_channel {
            on_channel(sent, output.channel);
        }
        if let Err(error) = output.connection.send(sent) {
            eprintln!("{to}: {error}");
        }
    }
}

/// Puts the channel message in `bytes` on `channel`; leaves any other
/// message, such as clock, as it is.
fn on_channel(bytes: &mut [u8], channel: Channel) {
    if let Some(status) = bytes.first_mut() {
        if (0x80..0xF0).contains(status) {
            *status = (*status & 0xF0) | channel.index();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::on_channel;
    use trama_protocol::{Channel, MidiMessage};

    #[test]
    fn channel_messages_leave_on_the_synths_channel() {
        let third = Channel::from_number(3).unwrap();
        let note = MidiMessage::NoteOn {
            channel: Channel::ONE,
            note: 60,
            velocity: 90,
        };
        let mut bytes = note.encode().as_bytes().to_vec();
        on_channel(&mut bytes, third);
        assert_eq!(bytes, [0x92, 60, 90]);
        let bend = MidiMessage::pitch_bend(Channel::from_number(5).unwrap(), 0.0);
        let mut bytes = bend.encode().as_bytes().to_vec();
        on_channel(&mut bytes, third);
        assert_eq!(bytes[0], 0xE2);
    }

    #[test]
    fn clock_stays_as_it_is() {
        let mut bytes = MidiMessage::Clock.encode().as_bytes().to_vec();
        on_channel(&mut bytes, Channel::from_number(9).unwrap());
        assert_eq!(bytes, [0xF8]);
    }
}
