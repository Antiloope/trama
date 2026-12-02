// SPDX-License-Identifier: GPL-3.0-or-later

//! Which ports and sound card devices are one piece of gear. A system lists
//! a synth's MIDI ports, or a sound card's outputs and inputs, one by one;
//! this finds what they share, so a person sees one device.
//!
//! Only names are looked at, so two devices with the same group name are
//! shown together, whether they came from MIDI or from the sound card.

/// Where a port or a device belongs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Membership {
    /// The gear it belongs to. Whatever has the same group is one device.
    pub group: String,
    /// What of the gear it is: a port, or a pair of channels. Empty when
    /// the name has nothing besides the group.
    pub part: String,
}

/// The gear a MIDI port belongs to, by the name the system gives the port.
///
/// ALSA names a port `Client:Port 28:0`: the client is the gear. A name in
/// any other shape is a device of its own.
pub fn midi_port(name: &str) -> Membership {
    let alone = || Membership {
        group: name.to_string(),
        part: String::new(),
    };
    let Some((rest, address)) = name.rsplit_once(' ') else {
        return alone();
    };
    let is_address = address
        .split_once(':')
        .is_some_and(|(client, port)| is_number(client) && is_number(port));
    let Some((client, port)) = rest.split_once(':').filter(|_| is_address) else {
        return alone();
    };
    let part = port
        .strip_prefix(client)
        .filter(|rest| rest.starts_with(' '))
        .map(str::trim_start)
        .unwrap_or(port);
    Membership {
        group: client.to_string(),
        part: part.to_string(),
    }
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// The gear each of the sound card devices `names` belongs to, in the order
/// of `names`.
///
/// Devices go together when their names start with the same words: at
/// least two of them, or all the words of one name. A card's outputs and
/// inputs share its name this way.
pub fn audio_devices(names: &[&str]) -> Vec<Membership> {
    let words: Vec<Vec<&str>> = names
        .iter()
        .map(|name| name.split_whitespace().collect())
        .collect();
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_by(|&a, &b| words[a].cmp(&words[b]));

    // Each cluster holds the names it has so far, and how many of the first
    // one's words they all share.
    let mut clusters: Vec<(Vec<usize>, usize)> = Vec::new();
    for index in order {
        if let Some((members, shared)) = clusters.last_mut() {
            let first = &words[members[0]][..*shared];
            let now = first
                .iter()
                .zip(&words[index])
                .take_while(|(a, b)| a == b)
                .count();
            let whole_name = |i: usize| words[i].len() == now;
            if now >= 2
                || (now >= 1 && (members.iter().any(|&m| whole_name(m)) || whole_name(index)))
            {
                members.push(index);
                *shared = now;
                continue;
            }
        }
        clusters.push((vec![index], words[index].len()));
    }

    let mut found = vec![None; names.len()];
    for (members, shared) in clusters {
        for &index in &members {
            found[index] = Some(if members.len() == 1 {
                Membership {
                    group: names[index].to_string(),
                    part: String::new(),
                }
            } else {
                Membership {
                    group: words[members[0]][..shared].join(" "),
                    part: words[index][shared..].join(" "),
                }
            });
        }
    }
    found.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(group: &str, part: &str) -> Membership {
        Membership {
            group: group.into(),
            part: part.into(),
        }
    }

    #[test]
    fn the_ports_of_one_client_are_one_device() {
        assert_eq!(
            midi_port("Synth Box:Synth Box MIDI 1 20:0"),
            member("Synth Box", "MIDI 1")
        );
        assert_eq!(
            midi_port("Synth Box:Synth Box DAW In 20:1"),
            member("Synth Box", "DAW In")
        );
        assert_eq!(
            midi_port("Midi Through:Midi Through Port-0 14:0"),
            member("Midi Through", "Port-0")
        );
        assert_eq!(
            midi_port("trama:trama-in 129:0"),
            member("trama", "trama-in")
        );
    }

    #[test]
    fn a_port_that_is_not_in_the_alsa_shape_is_a_device_of_its_own() {
        for name in ["Bus 1", "Pad: one", "Pad: one 1", "Pad:one a:b", ""] {
            assert_eq!(midi_port(name), member(name, ""), "{name:?}");
        }
    }

    #[test]
    fn a_port_called_like_its_client_keeps_its_name() {
        assert_eq!(midi_port("Box:Box 20:0"), member("Box", "Box"));
    }

    #[test]
    fn the_outputs_and_inputs_of_a_card_are_one_device() {
        let found = audio_devices(&[
            "Studio Card Headphones / Line 1-2",
            "Desk Speakers",
            "Studio Card Input 2",
            "Studio Card Input 1",
            "Studio Card 0",
        ]);
        assert_eq!(
            found,
            [
                member("Studio Card", "Headphones / Line 1-2"),
                member("Desk Speakers", ""),
                member("Studio Card", "Input 2"),
                member("Studio Card", "Input 1"),
                member("Studio Card", "0"),
            ]
        );
    }

    #[test]
    fn one_shared_word_is_not_enough_unless_it_is_a_whole_name() {
        let found = audio_devices(&[
            "USB Audio Device",
            "USB Codec",
            "Loopback",
            "Loopback Input",
        ]);
        assert_eq!(found[0], member("USB Audio Device", ""));
        assert_eq!(found[1], member("USB Codec", ""));
        assert_eq!(found[2], member("Loopback", ""));
        assert_eq!(found[3], member("Loopback", "Input"));
    }

    #[test]
    fn nothing_is_grouped_when_nothing_is_there() {
        assert!(audio_devices(&[]).is_empty());
    }
}
