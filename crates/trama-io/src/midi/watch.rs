// SPDX-License-Identifier: GPL-3.0-or-later

//! Which MIDI ports went away, even for a moment. A device unplugged and
//! plugged back in between two looks at the list of ports comes back with
//! the same name, and the connections to its old ports are gone with them.
//!
//! On Linux a thread listens to the ALSA sequencer's announcements, which
//! say when a client or a port ends. Elsewhere nothing is reported, and a
//! device is seen to go only when its port leaves the list.

use crossbeam_channel::Receiver;

use crate::error::Result;

/// What ended: a whole client, or one of its ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    Client(i32),
    Port(i32, i32),
}

pub struct PortWatch {
    ended: Receiver<Ended>,
}

impl PortWatch {
    /// Starts listening.
    pub fn start() -> Result<PortWatch> {
        let (sender, ended) = crossbeam_channel::unbounded();
        listen(sender)?;
        Ok(PortWatch { ended })
    }

    /// Those of `ports`, named as [`super::list_ports`] names them, that
    /// went away since the last call, whether or not they are back.
    pub fn gone(&self, ports: &[String]) -> Vec<String> {
        let ended: Vec<Ended> = self.ended.try_iter().collect();
        gone(&ended, ports)
    }
}

fn gone(ended: &[Ended], ports: &[String]) -> Vec<String> {
    ports
        .iter()
        .filter(|name| {
            address(name).is_some_and(|(client, port)| {
                ended.iter().any(|end| match *end {
                    Ended::Client(c) => c == client,
                    Ended::Port(c, p) => c == client && p == port,
                })
            })
        })
        .cloned()
        .collect()
}

/// The client and port numbers ALSA ends a port's name with, as in
/// `Some Synth:Some Synth MIDI 1 36:0`.
fn address(name: &str) -> Option<(i32, i32)> {
    let (client, port) = name.rsplit(' ').next()?.split_once(':')?;
    Some((client.parse().ok()?, port.parse().ok()?))
}

#[cfg(target_os = "linux")]
fn listen(sender: crossbeam_channel::Sender<Ended>) -> Result<()> {
    use std::ffi::CString;
    use std::thread;

    use alsa::seq::{Addr, EventType, PortCap, PortSubscribe, PortType, Seq};

    use crate::error::Error;

    let open = || -> std::result::Result<Seq, alsa::Error> {
        let seq = Seq::open(None, Some(alsa::Direction::Capture), false)?;
        let name = CString::new(super::CLIENT_NAME).unwrap_or_default();
        seq.set_client_name(&name)?;
        let port = seq.create_simple_port(
            &CString::new("watch").unwrap_or_default(),
            PortCap::WRITE | PortCap::NO_EXPORT,
            PortType::APPLICATION,
        )?;
        let subscription = PortSubscribe::empty()?;
        subscription.set_sender(Addr::system_announce());
        subscription.set_dest(Addr {
            client: seq.client_id()?,
            port,
        });
        seq.subscribe_port(&subscription)?;
        Ok(seq)
    };
    let seq = open().map_err(|e| Error::context("listening for MIDI ports that end", e))?;
    thread::Builder::new()
        .name("midi-watch".into())
        .spawn(move || {
            let mut input = seq.input();
            loop {
                let Ok(event) = input.event_input() else {
                    // Announcements lost to a full buffer: the next ones
                    // still come.
                    continue;
                };
                let ended = match event.get_type() {
                    EventType::ClientExit => {
                        event.get_data::<Addr>().map(|a| Ended::Client(a.client))
                    }
                    EventType::PortExit => event
                        .get_data::<Addr>()
                        .map(|a| Ended::Port(a.client, a.port)),
                    _ => None,
                };
                if let Some(ended) = ended {
                    if sender.send(ended).is_err() {
                        return;
                    }
                }
            }
        })
        .map_err(|e| Error::context("starting the MIDI watch", e))?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn listen(_: crossbeam_channel::Sender<Ended>) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Ended, address, gone};

    #[test]
    fn reads_the_numbers_ending_a_port_name() {
        assert_eq!(address("Some Synth:Some Synth MIDI 1 36:0"), Some((36, 0)));
        assert_eq!(address("Pads:Pads MIDI In 32:1"), Some((32, 1)));
        assert_eq!(address("no numbers"), None);
    }

    #[test]
    fn a_port_or_its_client_ending_makes_it_gone() {
        let ports = [
            "Keys:Keys MIDI 1 36:0".to_string(),
            "Pads:Pads MIDI In 32:1".to_string(),
            "Pads:Pads DAW In 32:0".to_string(),
        ];
        assert_eq!(gone(&[Ended::Client(36)], &ports), [ports[0].clone()]);
        assert_eq!(gone(&[Ended::Port(32, 1)], &ports), [ports[1].clone()]);
        assert!(gone(&[Ended::Port(12, 0)], &ports).is_empty());
        assert!(gone(&[], &ports).is_empty());
    }
}
