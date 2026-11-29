// SPDX-License-Identifier: GPL-3.0-or-later

//! Synths with a MIDI input: hardware, or programs on virtual ports.
//!
//! One thread sends to every synth. Synths come and go while it runs, each
//! a device with a name, and each gets the MIDI addressed to it from two
//! places:
//!
//! - the engine's queue: notes and clock placed on exact samples, sent at
//!   their sample's moment plus a fixed delay;
//! - notifications: live controls such as pitch bend, sent right away.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use midir::MidiOutputConnection;
use rtrb::Consumer;
use trama_protocol::{DeviceId, MidiMessage, MidiOut, Notification};

use super::clock_map::ClockMap;
use crate::error::Result;

/// How far behind the engine's computation MIDI is sent. Big enough that a
/// message is never late because the thread woke up a little late, small
/// enough not to feel.
const LATENCY: Duration = Duration::from_millis(10);

/// Longest the thread sleeps without checking the engine's queue.
const MAX_WAIT: Duration = Duration::from_millis(1);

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
    Add(DeviceId, MidiOutputConnection),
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

    /// Opens `port` and sends `device`'s MIDI to it, in place of any port
    /// `device` had. Returns the full name of the port.
    pub fn add(&self, device: DeviceId, port: &SynthPort) -> Result<String> {
        let (connection, name) = match port {
            SynthPort::Named(pattern) => super::connect_output(pattern)?,
            SynthPort::Virtual(name) => (super::create_virtual_output(name)?, name.clone()),
        };
        let _ = self.changes.send(Change::Add(device, connection));
        Ok(name)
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
}

struct Scheduler {
    outputs: Vec<(DeviceId, MidiOutputConnection)>,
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
                    self.send(device, message.encode().as_bytes());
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
            self.send(message.to, &message.bytes[..usize::from(message.len)]);
        }
    }

    fn change(&mut self, change: Change) {
        match change {
            Change::Add(device, connection) => {
                self.outputs.retain(|(other, _)| *other != device);
                self.outputs.push((device, connection));
            }
            Change::Remove(device) => self.outputs.retain(|(other, _)| *other != device),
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

    fn schedule(&mut self, to: DeviceId, at_sample: u64, message: MidiMessage) {
        let at = self.clock.time_of(at_sample).unwrap_or_else(Instant::now) + LATENCY;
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
        }));
    }

    fn send_due(&mut self, now: Instant) {
        while self
            .pending
            .peek()
            .is_some_and(|Reverse(next)| next.at <= now)
        {
            if let Some(Reverse(message)) = self.pending.pop() {
                self.send(message.to, &message.bytes[..usize::from(message.len)]);
            }
        }
    }

    fn send(&mut self, to: DeviceId, bytes: &[u8]) {
        let Some((_, output)) = self.outputs.iter_mut().find(|(device, _)| *device == to) else {
            return;
        };
        if let Err(error) = output.send(bytes) {
            eprintln!("{to}: {error}");
        }
    }
}
