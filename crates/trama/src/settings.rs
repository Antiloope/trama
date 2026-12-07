// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings of this computer: how it runs the sound card, whatever
//! project is open, and the projects opened or saved on it lately.
//!
//! They are kept in `settings.yaml` in the user data folder, which starts
//! with `version: 1`. A missing file means the defaults; a setting the file
//! leaves out has its default; and an option given to the server on the
//! command line wins over the file for as long as that server runs.

use std::fs;
use std::io;
use std::ops::RangeInclusive;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};

use crate::project::write_text;

/// The version of the file Trama writes. It reads every version up to it.
pub const VERSION: u32 = 1;

/// The block sizes, in frames, that the page offers and the API takes.
pub const BLOCK_SIZES: [u32; 5] = [64, 128, 256, 512, 1024];

pub const DEFAULT_BLOCK_SIZE: u32 = 256;

/// How many projects [`Settings::recent`] keeps.
pub const RECENT_PROJECTS: usize = 8;

/// The block sizes the file and the server's `--block-size` take, a wider
/// range than [`BLOCK_SIZES`] for sound cards that want something else.
pub const BLOCK_SIZE_RANGE: RangeInclusive<u32> = 16..=8192;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Frames per audio block. Smaller blocks shorten the delay between
    /// input and output and cost more CPU.
    pub block_size: u32,
    /// The folders of the projects opened or saved lately, newest first,
    /// as absolute paths; at most [`RECENT_PROJECTS`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            block_size: DEFAULT_BLOCK_SIZE,
            recent: Vec::new(),
        }
    }
}

impl Settings {
    /// Puts the project in `folder` first among the recent ones.
    pub fn remember(&mut self, folder: &str) {
        self.recent.retain(|other| other != folder);
        self.recent.insert(0, folder.to_string());
        self.recent.truncate(RECENT_PROJECTS);
    }

    /// The settings in `path`, or the defaults if there is no such file.
    pub fn load(path: &Path) -> Result<Settings, String> {
        match fs::read_to_string(path) {
            Ok(text) => {
                Settings::from_yaml(&text).map_err(|error| format!("{}: {error}", path.display()))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(error) => Err(format!("reading {}: {error}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        write_text(path, &self.to_yaml())
            .map_err(|error| format!("writing {}: {error}", path.display()))
    }

    fn to_yaml(&self) -> String {
        let mut mapping = Mapping::new();
        mapping.insert("version".into(), VERSION.into());
        // A struct of numbers and text always has a YAML form.
        if let Ok(Value::Mapping(settings)) = serde_yaml_ng::to_value(self) {
            mapping.extend(settings);
        }
        serde_yaml_ng::to_string(&mapping).unwrap_or_default()
    }

    fn from_yaml(text: &str) -> Result<Settings, String> {
        let mut mapping: Mapping =
            serde_yaml_ng::from_str(text).map_err(|error| error.to_string())?;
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
        let settings: Settings = serde_yaml_ng::from_value(Value::Mapping(mapping))
            .map_err(|error| error.to_string())?;
        if !BLOCK_SIZE_RANGE.contains(&settings.block_size) {
            return Err(format!(
                "block_size is {}, and it is from {} to {} frames",
                settings.block_size,
                BLOCK_SIZE_RANGE.start(),
                BLOCK_SIZE_RANGE.end()
            ));
        }
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_file_the_defaults_apply() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Settings::load(&folder.path().join("settings.yaml")).unwrap();
        assert_eq!(settings.block_size, 256);
    }

    #[test]
    fn what_is_saved_is_read_back() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("trama").join("settings.yaml");
        let mut settings = Settings {
            block_size: 128,
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "version: 1\nblock_size: 128\n"
        );
        assert_eq!(Settings::load(&path).unwrap(), settings);
        settings.remember("/songs/night");
        settings.save(&path).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "version: 1\nblock_size: 128\nrecent:\n- /songs/night\n"
        );
        assert_eq!(Settings::load(&path).unwrap(), settings);
    }

    #[test]
    fn recent_projects_are_newest_first_once_each_and_few() {
        let mut settings = Settings::default();
        for folder in ["/a", "/b", "/a"] {
            settings.remember(folder);
        }
        assert_eq!(settings.recent, ["/a", "/b"]);
        for number in 0..20 {
            settings.remember(&format!("/song-{number}"));
        }
        assert_eq!(settings.recent.len(), RECENT_PROJECTS);
        assert_eq!(settings.recent[0], "/song-19");
    }

    #[test]
    fn a_setting_the_file_leaves_out_has_its_default() {
        assert_eq!(
            Settings::from_yaml("version: 1\n").unwrap(),
            Settings::default()
        );
    }

    #[test]
    fn a_file_that_cannot_be_used_says_why() {
        let reason = |text| Settings::from_yaml(text).unwrap_err();
        assert!(reason("block_size: 128\n").contains("no version"));
        assert!(reason("version: 2\nblock_size: 128\n").contains("newer Trama"));
        assert!(reason("version: 1\nblock_size: 8\n").contains("from 16 to 8192"));
        assert!(!reason("version: 1\nblock_size: big\n").is_empty());
    }
}
