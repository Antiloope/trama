// SPDX-License-Identifier: GPL-3.0-or-later

//! What the log says about the sound card's input while it plays: input
//! that came too late or too early, at most once a second, and an input
//! that has only ever been silent, which on macOS usually means the
//! terminal may not use the microphone.

use std::time::{Duration, Instant};

use trama_io::audio::InputStats;

/// How often the counts are looked at.
const EVERY: Duration = Duration::from_secs(1);

/// How long an input may be silent before the log says so.
const SILENT_FOR: Duration = Duration::from_secs(3);

pub(super) struct InputReport {
    started: Instant,
    last: Instant,
    reported: InputStats,
    told_about_silence: bool,
}

impl InputReport {
    pub(super) fn new(now: Instant) -> InputReport {
        InputReport {
            started: now,
            last: now,
            reported: InputStats::default(),
            told_about_silence: false,
        }
    }

    /// What there is to say about `stats` at `now`, if anything.
    pub(super) fn check(&mut self, stats: InputStats, now: Instant) -> Vec<String> {
        let mut lines = Vec::new();
        if now.duration_since(self.last) < EVERY {
            return lines;
        }
        self.last = now;
        if (stats.underruns, stats.overruns) != (self.reported.underruns, self.reported.overruns) {
            lines.push(format!(
                "{} underruns, {} overruns so far; {} blocks between input and output",
                stats.underruns, stats.overruns, stats.cushion_blocks
            ));
            self.reported = stats;
        }
        if !stats.heard_sound
            && !self.told_about_silence
            && now.duration_since(self.started) > SILENT_FOR
        {
            self.told_about_silence = true;
            lines.push(
                "nothing but silence so far. On macOS, allow the terminal to use the microphone \
                 (System Settings, Privacy & Security, Microphone) and start again; elsewhere, \
                 check that the input is not muted."
                    .into(),
            );
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_told_once_a_second_when_they_change() {
        let start = Instant::now();
        let mut report = InputReport::new(start);
        let heard = InputStats {
            heard_sound: true,
            cushion_blocks: 1,
            ..InputStats::default()
        };
        let late = InputStats {
            underruns: 2,
            cushion_blocks: 2,
            ..heard
        };
        assert!(report.check(late, start).is_empty(), "too soon");
        let second = start + EVERY;
        assert_eq!(
            report.check(late, second),
            ["2 underruns, 0 overruns so far; 2 blocks between input and output"]
        );
        assert!(report.check(late, second + EVERY).is_empty(), "nothing new");
    }

    #[test]
    fn silence_is_told_once() {
        let start = Instant::now();
        let mut report = InputReport::new(start);
        let silent = InputStats::default();
        assert!(report.check(silent, start + EVERY).is_empty());
        let later = start + SILENT_FOR + EVERY;
        let lines = report.check(silent, later);
        assert!(lines[0].starts_with("nothing but silence"), "{lines:?}");
        assert!(report.check(silent, later + EVERY).is_empty());
    }
}
