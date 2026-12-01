// SPDX-License-Identifier: GPL-3.0-or-later

//! Which voice of an instrument plays which note.
//!
//! An instrument that plays several notes at once has a fixed number of
//! voices, made when it is. [`Voices`] keeps track of what each one plays
//! and says which voice a new note takes:
//!
//! - the voice that already plays that note, so a note played twice does
//!   not sound twice;
//! - else a silent voice;
//! - else the voice let go longest ago, still fading out;
//! - else the voice pressed longest ago.
//!
//! It knows nothing about sound: the instrument tells it when a voice falls
//! silent, and starts and releases its voices as it says.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Slot {
    note: u8,
    sounding: bool,
    /// Its key is down.
    held: bool,
    /// Its key is up, but the sustain pedal holds it.
    sustained: bool,
    /// When it was last pressed or let go, counted in notes.
    since: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voices {
    slots: Vec<Slot>,
    /// Counts every press and release, to know which came first.
    clock: u64,
}

impl Voices {
    /// `count` voices, at least one, all silent.
    pub fn new(count: usize) -> Voices {
        Voices {
            slots: vec![Slot::default(); count.max(1)],
            clock: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The note voice `voice` plays, if it sounds.
    pub fn note(&self, voice: usize) -> Option<u8> {
        self.slots
            .get(voice)
            .filter(|slot| slot.sounding)
            .map(|slot| slot.note)
    }

    /// `note` is pressed: the voice to play it with.
    pub fn press(&mut self, note: u8) -> usize {
        self.clock += 1;
        let oldest = |slots: &[Slot], wanted: fn(&Slot) -> bool| {
            slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| wanted(slot))
                .min_by_key(|(_, slot)| slot.since)
                .map(|(voice, _)| voice)
        };
        let voice = self
            .slots
            .iter()
            .position(|slot| slot.sounding && slot.note == note)
            .or_else(|| self.slots.iter().position(|slot| !slot.sounding))
            .or_else(|| oldest(&self.slots, |slot| !slot.held && !slot.sustained))
            .or_else(|| oldest(&self.slots, |_| true))
            .unwrap_or(0);
        self.slots[voice] = Slot {
            note,
            sounding: true,
            held: true,
            sustained: false,
            since: self.clock,
        };
        voice
    }

    /// `note` is let go: the voice to release, unless the sustain pedal,
    /// held down (`sustain`), keeps it sounding until it is let go too.
    pub fn release(&mut self, note: u8, sustain: bool) -> Option<usize> {
        let voice = self
            .slots
            .iter()
            .position(|slot| slot.sounding && slot.held && slot.note == note)?;
        self.clock += 1;
        let slot = &mut self.slots[voice];
        slot.held = false;
        slot.since = self.clock;
        if sustain {
            slot.sustained = true;
            None
        } else {
            Some(voice)
        }
    }

    /// The sustain pedal is let go: `release` gets every voice it was
    /// holding.
    pub fn let_go(&mut self, mut release: impl FnMut(usize)) {
        for (voice, slot) in self.slots.iter_mut().enumerate() {
            if slot.sustained {
                slot.sustained = false;
                release(voice);
            }
        }
    }

    /// Every note is let go at once, sustained or not: `release` gets every
    /// voice that sounds.
    pub fn release_all(&mut self, mut release: impl FnMut(usize)) {
        for (voice, slot) in self.slots.iter_mut().enumerate() {
            if slot.sounding && (slot.held || slot.sustained) {
                slot.held = false;
                slot.sustained = false;
                release(voice);
            }
        }
    }

    /// Voice `voice` has faded out: it is free for another note.
    pub fn silenced(&mut self, voice: usize) {
        if let Some(slot) = self.slots.get_mut(voice) {
            *slot = Slot::default();
        }
    }

    /// Before these voices replace `old`: each takes over what the voice
    /// in the same place played. Voices `old` lacks are silent; those it
    /// has beyond these are forgotten.
    pub fn continue_from(&mut self, old: &Voices) {
        for (slot, old) in self.slots.iter_mut().zip(&old.slots) {
            *slot = *old;
        }
        self.clock = old.clock;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_take_silent_voices_first() {
        let mut voices = Voices::new(3);
        assert_eq!(voices.press(60), 0);
        assert_eq!(voices.press(64), 1);
        assert_eq!(voices.press(67), 2);
        assert_eq!(voices.note(1), Some(64));
    }

    #[test]
    fn a_note_played_again_takes_its_own_voice() {
        let mut voices = Voices::new(3);
        voices.press(60);
        voices.press(64);
        assert_eq!(voices.press(60), 0);
    }

    #[test]
    fn when_every_voice_sounds_the_oldest_let_go_is_taken_first() {
        let mut voices = Voices::new(3);
        voices.press(60);
        voices.press(64);
        voices.press(67);
        assert_eq!(voices.release(64, false), Some(1));
        assert_eq!(voices.release(60, false), Some(0));
        // Both still fade out; 64 was let go first.
        assert_eq!(voices.press(72), 1);
        // With none fading, the one pressed longest ago.
        assert_eq!(voices.press(74), 0);
        assert_eq!(voices.press(76), 2);
    }

    #[test]
    fn a_silenced_voice_is_free_again() {
        let mut voices = Voices::new(2);
        voices.press(60);
        voices.press(64);
        voices.release(60, false);
        voices.silenced(0);
        assert_eq!(voices.note(0), None);
        assert_eq!(voices.press(67), 0);
    }

    #[test]
    fn the_sustain_pedal_keeps_notes_until_it_is_let_go() {
        let mut voices = Voices::new(4);
        voices.press(60);
        voices.press(64);
        assert_eq!(voices.release(60, true), None);
        let mut released = Vec::new();
        voices.let_go(|voice| released.push(voice));
        assert_eq!(released, [0]);
        // 64 is still held: letting the pedal go does not release it.
        assert_eq!(voices.release(64, false), Some(1));
    }

    #[test]
    fn all_notes_off_releases_every_note() {
        let mut voices = Voices::new(4);
        voices.press(60);
        voices.press(64);
        voices.release(64, true);
        let mut released = Vec::new();
        voices.release_all(|voice| released.push(voice));
        assert_eq!(released, [0, 1]);
        assert_eq!(voices.release(60, false), None);
    }

    #[test]
    fn one_voice_plays_the_last_note() {
        let mut voices = Voices::new(1);
        voices.press(60);
        assert_eq!(voices.press(64), 0);
        assert_eq!(voices.note(0), Some(64));
        assert_eq!(voices.release(60, false), None, "60 no longer sounds");
    }

    #[test]
    fn voices_carry_over_to_a_new_set() {
        let mut old = Voices::new(4);
        old.press(60);
        old.press(64);
        let mut new = Voices::new(2);
        new.continue_from(&old);
        assert_eq!((new.note(0), new.note(1)), (Some(60), Some(64)));
        assert_eq!(new.press(67), 0, "the oldest, all being held");
    }
}
