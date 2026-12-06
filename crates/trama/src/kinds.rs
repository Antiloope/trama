// SPDX-License-Identifier: GPL-3.0-or-later

//! The kinds of module the API adds, each with its settings: what each is
//! when a request leaves it out, and the values it takes. The defaults are
//! those of the entries `POST /api/add` takes; the ranges are those the
//! core checks, so a form built from them asks for what the core accepts.
//! What a module holds of what was played into it (a pattern, loops, the
//! samples of pads) is not a setting. Each kind also says what it does,
//! and has the jacks the core gives a module of it with those defaults.

use serde_json::{Value, json};
use trama_core::modules::looper::MAX_SECONDS;
use trama_core::modules::recorder::MAX_CAPTURE;
use trama_core::modules::step_sequencer::OCTAVE_RANGE;
use trama_core::music::Scale;
use trama_core::{Core, Direction};
use trama_protocol::{
    MAX_MIXER_CHANNELS, MAX_PADS, MAX_SCENES, MAX_STEPS, MAX_TRACKS, MAX_VOICES, ModuleId,
    SAMPLER_LEVELS, SynthParam,
};

use crate::api::{KindInfo, KindList, PortInfo, SettingInfo};
use crate::project::file::{
    DEFAULT_BPM, GainEntry, KeyboardEntry, LooperEntry, MetronomeEntry, MixerEntry, ModuleEntry,
    RecorderEntry, SamplerEntry, SequencerEntry, SynthModuleEntry,
};

/// Every kind of module but the clock, of which a project has one.
pub fn list() -> KindList {
    let entries = [
        ModuleEntry::StepSequencer(SequencerEntry::default()),
        ModuleEntry::Looper(LooperEntry::default()),
        ModuleEntry::Gain(GainEntry::default()),
        ModuleEntry::Mixer(MixerEntry::default()),
        ModuleEntry::Keyboard(KeyboardEntry::default()),
        ModuleEntry::Synth(SynthModuleEntry::default()),
        ModuleEntry::Sampler(SamplerEntry::default()),
        ModuleEntry::Recorder(RecorderEntry::default()),
        ModuleEntry::Metronome(MetronomeEntry::default()),
    ];
    KindList {
        kinds: entries.iter().map(kind).collect(),
    }
}

fn kind(entry: &ModuleEntry) -> KindInfo {
    let kind = entry.kind();
    let fields = match serde_json::to_value(entry) {
        Ok(Value::Object(fields)) => fields,
        _ => Default::default(),
    };
    let settings = fields
        .into_iter()
        .filter(|(name, _)| name != "kind")
        .map(|(name, default)| setting(kind, name, default))
        .collect();
    let (inputs, outputs) = jacks(entry);
    KindInfo {
        kind: kind.into(),
        about: about(kind).into(),
        settings,
        inputs,
        outputs,
    }
}

fn about(kind: &str) -> &'static str {
    match kind {
        "step-sequencer" => "Plays a pattern of notes, a step at a time, on a clock.",
        "looper" => "Records clips of audio and plays them in loops, by track and scene.",
        "gain" => "Turns audio up or down, or mutes it.",
        "mixer" => "Mixes channels, each with its level, pan and mute, into a stereo output.",
        "keyboard" => "Plays the keys connected to it as notes, with bend and modulation.",
        "synth" => "Trama's synth: plays the notes it gets with two oscillators and a filter.",
        "sampler" => "Plays the project's samples from pads, or one across the keys.",
        "recorder" => "Records what passes through it into takes, in the project.",
        "metronome" => "Clicks and flashes on every beat of a clock.",
        _ => "",
    }
}

/// The inputs and outputs of a module described by `entry`, as the core
/// makes one.
fn jacks(entry: &ModuleEntry) -> (Vec<PortInfo>, Vec<PortInfo>) {
    let (Some(id), Ok(state)) = (ModuleId::new("module"), entry.state()) else {
        return Default::default();
    };
    let mut core = Core::new(DEFAULT_BPM);
    if core.restore_module(id, state).is_err() {
        return Default::default();
    }
    let ports = core.ports(id).unwrap_or_default();
    let side = |direction| {
        ports
            .iter()
            .filter(|p| p.direction == direction)
            .map(PortInfo::from)
            .collect()
    };
    (side(Direction::Input), side(Direction::Output))
}

fn setting(kind: &str, name: String, default: Value) -> SettingInfo {
    let mut info = SettingInfo {
        name,
        default,
        min: None,
        max: None,
        choices: Vec::new(),
        unit: None,
    };
    let range = |info: &mut SettingInfo, min: f64, max: f64| {
        info.min = Some(min);
        info.max = Some(max);
    };
    let choices = |info: &mut SettingInfo, values: &[Value]| info.choices = values.to_vec();
    let unit = |info: &mut SettingInfo, unit: &str| info.unit = Some(unit.into());
    match (kind, info.name.as_str()) {
        (_, "channel") => range(&mut info, 1.0, 16.0),
        (_, "root") => range(&mut info, 0.0, 127.0),
        (_, "voices") => range(&mut info, 1.0, f64::from(MAX_VOICES)),
        ("step-sequencer", "steps") => range(&mut info, 1.0, MAX_STEPS as f64),
        ("step-sequencer", "rows") => info.min = Some(1.0),
        ("step-sequencer", "scale") => {
            let names: Vec<Value> = Scale::ALL.iter().map(|s| json!(s.name())).collect();
            choices(&mut info, &names);
        }
        ("step-sequencer", "rate") => choices(&mut info, &[4, 8, 12, 16, 32].map(|r| json!(r))),
        ("step-sequencer", "octave") => {
            range(&mut info, OCTAVE_RANGE.0.into(), OCTAVE_RANGE.1.into());
        }
        ("looper", "tracks") => range(&mut info, 1.0, MAX_TRACKS as f64),
        ("looper", "scenes") => range(&mut info, 1.0, MAX_SCENES as f64),
        ("looper" | "recorder", "channels") => choices(&mut info, &[json!(1), json!(2)]),
        ("looper", "timing") => choices(&mut info, &[json!("synced"), json!("free")]),
        ("looper", "seconds") => {
            range(&mut info, 1.0, MAX_SECONDS.into());
            unit(&mut info, "s");
        }
        ("looper", "playing_press") => choices(&mut info, &[json!("stop"), json!("restart")]),
        ("recorder", "capture") => {
            range(&mut info, 0.0, MAX_CAPTURE.into());
            unit(&mut info, "s");
        }
        ("mixer", "channels") => {
            range(&mut info, 1.0, MAX_MIXER_CHANNELS as f64);
            choices(&mut info, &[json!("mono"), json!("stereo")]);
        }
        ("gain" | "mixer", "level_db") => unit(&mut info, "dB"),
        ("sampler", "level") => {
            range(&mut info, SAMPLER_LEVELS.0.into(), SAMPLER_LEVELS.1.into());
            unit(&mut info, "dB");
        }
        ("gain" | "mixer", "muted") => choices(&mut info, &[json!(false), json!(true)]),
        ("metronome", "accent") => choices(&mut info, &[json!(false), json!(true)]),
        ("sampler", "rows" | "columns") => range(&mut info, 1.0, MAX_PADS as f64),
        ("sampler", "mode") => choices(&mut info, &[json!("pads"), json!("melodic")]),
        ("sampler", "play") => choices(&mut info, &[json!("one-shot"), json!("held")]),
        ("synth", name) => {
            if let Some(param) = SynthParam::from_name(name) {
                let names = param.choices();
                if names.is_empty() {
                    let (low, high) = param.limits();
                    range(&mut info, low.into(), high.into());
                    if let Some(found) = synth_unit(param) {
                        unit(&mut info, found);
                    }
                } else {
                    let names: Vec<Value> = names.iter().map(|n| json!(n)).collect();
                    choices(&mut info, &names);
                }
            }
        }
        _ => {}
    }
    info
}

fn synth_unit(param: SynthParam) -> Option<&'static str> {
    Some(match param {
        SynthParam::Detune | SynthParam::Vibrato => "semitones",
        SynthParam::Cutoff | SynthParam::LfoRate => "Hz",
        SynthParam::FilterEnv | SynthParam::LfoFilter => "octaves",
        SynthParam::FilterAttack
        | SynthParam::FilterDecay
        | SynthParam::FilterRelease
        | SynthParam::Attack
        | SynthParam::Decay
        | SynthParam::Release => "s",
        SynthParam::Level => "dB",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(list: &'a KindList, kind: &str, name: &str) -> &'a SettingInfo {
        list.kinds
            .iter()
            .find(|k| k.kind == kind)
            .and_then(|k| k.settings.iter().find(|s| s.name == name))
            .unwrap_or_else(|| panic!("{kind} has no setting {name}"))
    }

    #[test]
    fn every_kind_but_the_clock_is_described() {
        let list = list();
        let kinds: Vec<&str> = list.kinds.iter().map(|k| k.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "step-sequencer",
                "looper",
                "gain",
                "mixer",
                "keyboard",
                "synth",
                "sampler",
                "recorder",
                "metronome"
            ]
        );
    }

    #[test]
    fn settings_carry_their_defaults_and_ranges() {
        let list = list();
        let steps = find(&list, "step-sequencer", "steps");
        assert_eq!((steps.min, steps.max), (Some(1.0), Some(64.0)));
        assert_eq!(
            find(&list, "looper", "timing").choices,
            [json!("synced"), json!("free")]
        );
        let cutoff = find(&list, "synth", "cutoff");
        assert_eq!(
            (cutoff.min, cutoff.max, cutoff.unit.as_deref()),
            (Some(20.0), Some(20_000.0), Some("Hz"))
        );
        assert_eq!(
            find(&list, "synth", "osc1").choices.len(),
            4,
            "a waveform is a choice"
        );
        assert_eq!(find(&list, "keyboard", "channel").default, json!(1));
        let channels = find(&list, "mixer", "channels");
        assert_eq!(channels.default, json!(["mono", "mono", "mono", "mono"]));
        assert_eq!((channels.min, channels.max), (Some(1.0), Some(16.0)));
        assert_eq!(channels.choices, [json!("mono"), json!("stereo")]);
    }

    #[test]
    fn every_kind_says_what_it_does_and_has_its_jacks() {
        let list = list();
        for kind in &list.kinds {
            assert!(!kind.about.is_empty(), "{} says nothing", kind.kind);
            assert!(
                !kind.inputs.is_empty() || !kind.outputs.is_empty(),
                "{} has no jacks",
                kind.kind
            );
        }
        let synth = list.kinds.iter().find(|k| k.kind == "synth").unwrap();
        let cutoff = synth.inputs.iter().find(|p| p.name == "cutoff").unwrap();
        assert_eq!(
            (cutoff.span.as_deref(), cutoff.curve.as_deref()),
            (Some("20..20000"), Some("exponential"))
        );
        let mixer = list.kinds.iter().find(|k| k.kind == "mixer").unwrap();
        let audio = |ports: &[PortInfo]| ports.iter().filter(|p| p.kind == "audio").count();
        assert_eq!(
            (audio(&mixer.inputs), audio(&mixer.outputs)),
            (4, 2),
            "four mono channels, as the default says"
        );
    }

    #[test]
    fn what_was_played_is_not_a_setting() {
        let list = list();
        for kind in &list.kinds {
            for setting in &kind.settings {
                assert!(
                    !["pattern", "clips", "pads", "sample", "strips"]
                        .contains(&setting.name.as_str()),
                    "{} lists {}",
                    kind.kind,
                    setting.name
                );
            }
        }
    }
}
