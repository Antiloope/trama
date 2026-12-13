// SPDX-License-Identifier: GPL-3.0-or-later

//! The web page's files, embedded in the program and served at the
//! server's address as they are in `src/page`: the page (`index.html`,
//! `trama.css` and its modules in `app/`) and the design system in
//! `design/`, with its own page, its tokens, its parts and the typefaces
//! with their licences.
//! Every file in `src/page` is listed here, and a test checks that none
//! is left out.

const HTML: &str = "text/html; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";
const FONT: &str = "font/woff2";
const TEXT: &str = "text/plain; charset=utf-8";

macro_rules! files {
    ($($path:literal => $kind:expr),* $(,)?) => {
        &[$(($path, $kind, include_bytes!(concat!("../page/", $path)))),*]
    };
}

/// Each file: where it is served, below `/`, its type, its bytes.
const FILES: &[(&str, &str, &[u8])] = files! {
    "index.html" => HTML,
    "trama.css" => CSS,
    "app/main.js" => JS,
    "app/lib/html.js" => JS,
    "app/lib/pointer.js" => JS,
    "app/core/api.js" => JS,
    "app/core/store.js" => JS,
    "app/core/patch.js" => JS,
    "app/core/zones.js" => JS,
    "app/core/find.js" => JS,
    "app/actions/changes.js" => JS,
    "app/actions/project.js" => JS,
    "app/actions/patch.js" => JS,
    "app/actions/undo.js" => JS,
    "app/ui/messages.js" => JS,
    "app/ui/theme.js" => JS,
    "app/ui/keys.js" => JS,
    "app/ui/project.js" => JS,
    "app/ui/connection.js" => JS,
    "app/ui/panel.js" => JS,
    "app/ui/list.js" => JS,
    "app/ui/canvas.js" => JS,
    "app/ui/boxes.js" => JS,
    "app/ui/cables.js" => JS,
    "app/ui/detail.js" => JS,
    "app/ui/sheet.js" => JS,
    "app/ui/edit.js" => JS,
    "app/ui/menus.js" => JS,
    "app/ui/glance.js" => JS,
    "app/ui/finder.js" => JS,
    "app/ui/add.js" => JS,
    "app/ui/rename.js" => JS,
    "app/ui/dialogs/dialog.js" => JS,
    "app/ui/dialogs/folders.js" => JS,
    "app/ui/dialogs/presets.js" => JS,
    "app/ui/dialogs/sound.js" => JS,
    "design/index.html" => HTML,
    "design/design.css" => CSS,
    "design/design.js" => JS,
    "design/tokens.css" => CSS,
    "design/parts.js" => JS,
    "design/parts/shared.js" => JS,
    "design/parts/icon.js" => JS,
    "design/parts/light.js" => JS,
    "design/parts/keycap.js" => JS,
    "design/parts/button.js" => JS,
    "design/parts/choices.js" => JS,
    "design/parts/field.js" => JS,
    "design/parts/number.js" => JS,
    "design/parts/select.js" => JS,
    "design/parts/menu.js" => JS,
    "design/parts/dialog.js" => JS,
    "design/parts/message.js" => JS,
    "design/parts/banner.js" => JS,
    "design/parts/tooltip.js" => JS,
    "design/parts/section.js" => JS,
    "design/parts/frame.js" => JS,
    "design/parts/row.js" => JS,
    "design/parts/panel.js" => JS,
    "design/parts/empty.js" => JS,
    "design/parts/ladder.js" => JS,
    "design/parts/value.js" => JS,
    "design/parts/knob.js" => JS,
    "design/parts/fader.js" => JS,
    "design/parts/jack.js" => JS,
    "design/parts/box.js" => JS,
    "design/parts/cables.js" => JS,
    "design/parts/sheet.js" => JS,
    "design/fonts/dm-sans.woff2" => FONT,
    "design/fonts/dm-mono-400.woff2" => FONT,
    "design/fonts/dm-mono-500.woff2" => FONT,
    "design/fonts/carlito.woff2" => FONT,
    "design/fonts/OFL-dm-sans.txt" => TEXT,
    "design/fonts/OFL-dm-mono.txt" => TEXT,
    "design/fonts/OFL-carlito.txt" => TEXT,
};

/// The type and the bytes of the file at `path`, below `/`.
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
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/page");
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
            let (kind, bytes) = file(&format!("design/fonts/{name}.woff2")).unwrap();
            assert_eq!(kind, FONT);
            assert!(bytes.starts_with(b"wOF2"), "{name}");
        }
        for name in ["dm-sans", "dm-mono", "carlito"] {
            let (_, text) = file(&format!("design/fonts/OFL-{name}.txt")).unwrap();
            let text = std::str::from_utf8(text).unwrap();
            assert!(text.contains("SIL OPEN FONT LICENSE Version 1.1"), "{name}");
        }
    }

    #[test]
    fn a_file_that_is_not_there_is_none() {
        assert!(file("design/parts/nothing.js").is_none());
        assert!(file("app/nothing.js").is_none());
        assert!(file("../Cargo.toml").is_none());
        assert!(file("design/").is_none());
    }
}
