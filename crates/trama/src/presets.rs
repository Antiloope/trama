// SPDX-License-Identifier: GPL-3.0-or-later

//! Presets: a module's settings, kept to add another module like it, or to
//! give to one that is playing, in any project.
//!
//! A preset is a YAML file that starts with `version: 1` and goes on as a
//! module's entry in `trama.yaml`: its kind, its settings and what was
//! played into it, but none of the recordings a looper holds, which live
//! in a project. Trama has its own presets (`bass`, `lead`, `pad`); the
//! user's are files in `presets/` in the user data folder, `<name>.yaml`,
//! named like modules. One of the user's comes before Trama's of the same
//! name. Using a preset copies its settings: nothing in a project points
//! back at it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_yaml_ng::{Mapping, Value};
use trama_protocol::Name;

use crate::project::file::ModuleEntry;
use crate::project::write_text;

/// The version of the file Trama writes. It reads every version up to it.
pub const VERSION: u32 = 1;

/// Trama's own presets, by name.
pub const FACTORY: [(&str, &str); 3] = [
    ("bass", include_str!("../presets/bass.yaml")),
    ("lead", include_str!("../presets/lead.yaml")),
    ("pad", include_str!("../presets/pad.yaml")),
];

/// A preset, found by its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    /// Trama's own, rather than the user's.
    pub factory: bool,
    pub module: ModuleEntry,
}

/// The user's presets, in a folder, and Trama's.
#[derive(Clone, Debug)]
pub struct Presets {
    folder: PathBuf,
}

impl Presets {
    /// The user's presets are in `folder`, which need not exist yet.
    pub fn new(folder: PathBuf) -> Presets {
        Presets { folder }
    }

    /// Every preset, by name: the user's, and Trama's that none of the
    /// user's hides. A file of the user's that cannot be read is left out.
    pub fn list(&self) -> Vec<Preset> {
        let mut presets: Vec<Preset> = self
            .names()
            .into_iter()
            .filter_map(|name| self.get(&name).ok())
            .filter(|preset| !preset.factory)
            .collect();
        for (name, _) in FACTORY {
            if !presets.iter().any(|preset| preset.name == name) {
                if let Ok(preset) = self.get(name) {
                    presets.push(preset);
                }
            }
        }
        presets.sort_by(|a, b| a.name.cmp(&b.name));
        presets
    }

    /// The preset called `name`, or why there is none.
    pub fn get(&self, name: &str) -> Result<Preset, String> {
        check_name(name)?;
        let path = self.path(name);
        match fs::read_to_string(&path) {
            Ok(text) => {
                let module =
                    from_yaml(&text).map_err(|error| format!("{}: {error}", path.display()))?;
                return Ok(Preset {
                    name: name.into(),
                    factory: false,
                    module,
                });
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("reading {}: {error}", path.display())),
        }
        let (_, text) = FACTORY
            .iter()
            .find(|(factory, _)| *factory == name)
            .ok_or_else(|| format!("there is no preset called {name}"))?;
        Ok(Preset {
            name: name.into(),
            factory: true,
            module: from_yaml(text)?,
        })
    }

    /// Saves `module` as the user's preset `name`, in place of one there
    /// was.
    pub fn save(&self, name: &str, module: &ModuleEntry) -> Result<(), String> {
        check_name(name)?;
        let path = self.path(name);
        write_text(&path, &to_yaml(module))
            .map_err(|error| format!("writing {}: {error}", path.display()))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.join(format!("{name}.yaml"))
    }

    /// The names of the files in the folder that could be presets.
    fn names(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        entries
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                let name = preset_name(&path)?;
                check_name(&name).ok().map(|()| name)
            })
            .collect()
    }
}

fn preset_name(path: &Path) -> Option<String> {
    if path.extension()? != "yaml" {
        return None;
    }
    Some(path.file_stem()?.to_str()?.to_owned())
}

/// A preset's name is written like a module's, so it is also a file name
/// on every system.
fn check_name(name: &str) -> Result<(), String> {
    match Name::new(name) {
        Some(_) => Ok(()),
        None => Err(format!(
            "{name:?}: a preset's name is 1 to 32 lowercase letters, digits, - and _, starting \
             with a letter"
        )),
    }
}

/// A module's entry as a preset file: its version first, then the entry
/// as `trama.yaml` writes it.
pub fn to_yaml(module: &ModuleEntry) -> String {
    let mut mapping = Mapping::new();
    mapping.insert("version".into(), VERSION.into());
    // Every entry is a map with a YAML form.
    if let Ok(Value::Mapping(entry)) = serde_yaml_ng::to_value(module) {
        mapping.extend(entry);
    }
    serde_yaml_ng::to_string(&mapping).unwrap_or_default()
}

/// The module's entry a preset file holds, refusing a file of a newer
/// version than this Trama.
pub fn from_yaml(text: &str) -> Result<ModuleEntry, String> {
    let mut mapping: Mapping = serde_yaml_ng::from_str(text).map_err(|error| error.to_string())?;
    match mapping.remove("version").as_ref().and_then(Value::as_u64) {
        None => return Err("it says no version: it starts with `version: 1`".into()),
        Some(version) if version > u64::from(VERSION) => {
            return Err(format!(
                "it is version {version}, from a newer Trama; this one reads up to version \
                 {VERSION}"
            ));
        }
        Some(_) => {}
    }
    serde_yaml_ng::from_value(Value::Mapping(mapping)).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::file::GainEntry;

    #[test]
    fn trama_has_a_bass_a_lead_and_a_pad() {
        let folder = tempfile::tempdir().unwrap();
        let presets = Presets::new(folder.path().join("presets"));
        let names: Vec<_> = presets.list().into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["bass", "lead", "pad"]);
        for (name, _) in FACTORY {
            let preset = presets.get(name).unwrap();
            assert!(preset.factory);
            let ModuleEntry::Synth(entry) = preset.module else {
                panic!("{name} is a synth");
            };
            entry.settings().unwrap();
        }
    }

    #[test]
    fn a_saved_preset_reads_back_and_comes_before_tramas() {
        let folder = tempfile::tempdir().unwrap();
        let presets = Presets::new(folder.path().join("presets"));
        let quiet = ModuleEntry::Gain(GainEntry {
            level_db: -12.0,
            muted: false,
        });
        presets.save("quiet", &quiet).unwrap();
        presets.save("bass", &quiet).unwrap();
        let text = fs::read_to_string(folder.path().join("presets/quiet.yaml")).unwrap();
        assert_eq!(
            text,
            "version: 1\nkind: gain\nlevel_db: -12.0\nmuted: false\n"
        );
        assert_eq!(presets.get("quiet").unwrap().module, quiet);
        let bass = presets.get("bass").unwrap();
        assert!(!bass.factory);
        let listed: Vec<_> = presets
            .list()
            .into_iter()
            .map(|p| (p.name, p.factory))
            .collect();
        assert_eq!(
            listed,
            [
                ("bass".into(), false),
                ("lead".into(), true),
                ("pad".into(), true),
                ("quiet".into(), false)
            ]
        );
    }

    #[test]
    fn names_and_files_that_cannot_be_presets_are_refused() {
        let folder = tempfile::tempdir().unwrap();
        let presets = Presets::new(folder.path().to_path_buf());
        assert!(presets.get("../escape").is_err());
        assert!(presets.get("nothing").unwrap_err().contains("no preset"));
        fs::write(folder.path().join("newer.yaml"), "version: 2\nkind: gain\n").unwrap();
        assert!(presets.get("newer").unwrap_err().contains("newer Trama"));
        fs::write(
            folder.path().join("odd.yaml"),
            "version: 1\nkind: gain\nloud: 3\n",
        )
        .unwrap();
        assert!(presets.get("odd").is_err());
        let names: Vec<_> = presets.list().into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["bass", "lead", "pad"], "broken files are left out");
    }
}
