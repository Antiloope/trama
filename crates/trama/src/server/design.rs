// SPDX-License-Identifier: GPL-3.0-or-later

//! The design system's files, embedded in the program and served under
//! `/design`: a page that shows every part in each of its states, the
//! tokens, the parts themselves, which any page of Trama can load, and the
//! typefaces with their licences.
//! Every file in `src/page/design` is listed here, and a test checks that
//! none is left out.

const HTML: &str = "text/html; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";
const FONT: &str = "font/woff2";
const TEXT: &str = "text/plain; charset=utf-8";

macro_rules! files {
    ($($path:literal => $kind:expr),* $(,)?) => {
        &[$(($path, $kind, include_bytes!(concat!("../page/design/", $path)))),*]
    };
}

/// Each file: where it is served below `/design/`, its type, its bytes.
const FILES: &[(&str, &str, &[u8])] = files! {
    "index.html" => HTML,
    "design.css" => CSS,
    "design.js" => JS,
    "tokens.css" => CSS,
    "parts.js" => JS,
    "parts/shared.js" => JS,
    "parts/icon.js" => JS,
    "parts/light.js" => JS,
    "parts/keycap.js" => JS,
    "parts/button.js" => JS,
    "parts/choices.js" => JS,
    "parts/field.js" => JS,
    "parts/number.js" => JS,
    "parts/select.js" => JS,
    "parts/menu.js" => JS,
    "parts/dialog.js" => JS,
    "parts/message.js" => JS,
    "parts/banner.js" => JS,
    "parts/tooltip.js" => JS,
    "parts/section.js" => JS,
    "parts/frame.js" => JS,
    "parts/row.js" => JS,
    "parts/panel.js" => JS,
    "parts/empty.js" => JS,
    "parts/ladder.js" => JS,
    "parts/value.js" => JS,
    "parts/knob.js" => JS,
    "parts/fader.js" => JS,
    "parts/jack.js" => JS,
    "parts/box.js" => JS,
    "parts/cables.js" => JS,
    "parts/sheet.js" => JS,
    "fonts/dm-sans.woff2" => FONT,
    "fonts/dm-mono-400.woff2" => FONT,
    "fonts/dm-mono-500.woff2" => FONT,
    "fonts/carlito.woff2" => FONT,
    "fonts/OFL-dm-sans.txt" => TEXT,
    "fonts/OFL-dm-mono.txt" => TEXT,
    "fonts/OFL-carlito.txt" => TEXT,
};

/// The type and the bytes of the file at `path`, below `/design/`.
pub(super) fn file(path: &str) -> Option<(&'static str, &'static [u8])> {
    FILES
        .iter()
        .find(|(served, ..)| *served == path)
        .map(|&(_, kind, bytes)| (kind, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn every_file(root: &Path, folder: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                every_file(root, &path, found);
            } else {
                let relative = path.strip_prefix(root).unwrap();
                let parts: Vec<_> = relative.iter().map(|p| p.to_string_lossy()).collect();
                found.push(parts.join("/"));
            }
        }
    }

    #[test]
    fn every_file_of_the_folder_is_served() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/page/design");
        let mut found = Vec::new();
        every_file(&root, &root, &mut found);
        for path in &found {
            assert!(file(path).is_some(), "{path} is not served");
        }
        assert_eq!(found.len(), FILES.len());
    }

    #[test]
    fn the_typefaces_are_woff2_with_their_licences() {
        for name in ["dm-sans", "dm-mono-400", "dm-mono-500", "carlito"] {
            let (kind, bytes) = file(&format!("fonts/{name}.woff2")).unwrap();
            assert_eq!(kind, FONT);
            assert!(bytes.starts_with(b"wOF2"), "{name}");
        }
        for name in ["dm-sans", "dm-mono", "carlito"] {
            let (_, text) = file(&format!("fonts/OFL-{name}.txt")).unwrap();
            let text = std::str::from_utf8(text).unwrap();
            assert!(text.contains("SIL OPEN FONT LICENSE Version 1.1"), "{name}");
        }
    }

    #[test]
    fn a_file_that_is_not_there_is_none() {
        assert!(file("parts/nothing.js").is_none());
        assert!(file("../Cargo.toml").is_none());
    }
}
