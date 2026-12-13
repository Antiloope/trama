// SPDX-License-Identifier: GPL-3.0-or-later

// The page's shortcuts: ⌘K, which opens the finder; saving and opening
// projects; Delete or Backspace, which disconnects the selected cable or
// removes the selected box; ⌘D, which duplicates the selected module;
// Escape, which cancels learning or finding a synth's channel, or clears
// what is selected; and the zoom: = and - in and out, 0 to 100%, 1 for
// everything in view. A dialog, a menu or a field keeps its own keys; Ctrl
// or ⌘ with + and - stay the browser's.

import { matches } from '/design/parts.js';
import { V, changed } from '../core/store.js';
import { clearSelection, fit, zoomStep, zoomTo } from './canvas.js';
import { cancelLearning, disconnect, duplicate, removeBox } from './edit.js';
import { openFinder } from './finder.js';
import { open, save, saveAs } from './project.js';

const SHORTCUTS = [
  ['mod+k', openFinder],
  ['mod+s', save],
  ['mod+shift+s', saveAs],
  ['mod+o', open],
];

const ZOOM_KEYS = {
  '=': () => zoomStep(1),
  '+': () => zoomStep(1),
  '-': () => zoomStep(-1),
  0: () => zoomTo(1),
  1: fit,
};

const typing = (event) => event.composedPath().some((node) => node instanceof Element && node.matches('input, textarea, select, [contenteditable]'));

export function startKeys() {
  addEventListener('keydown', (event) => {
    if (document.querySelector('t-dialog')) return;
    const shortcut = SHORTCUTS.find(([keys]) => matches(event, keys));
    if (shortcut) {
      event.preventDefault();
      shortcut[1]();
      return;
    }
    if (typing(event) || document.querySelector('t-menu:popover-open')) return;
    const s = V.selected;
    if (event.key === 'Delete' || event.key === 'Backspace') {
      if (!s || (s.type !== 'cable' && !s.box)) return;
      event.preventDefault();
      if (s.type === 'cable') disconnect(s.text);
      else removeBox(s.box);
    } else if (matches(event, 'mod+d')) {
      if (s && s.type === 'module') {
        event.preventDefault();
        duplicate(s.box);
      }
    } else if (event.key === 'Escape') {
      if (V.learning) cancelLearning();
      else if (V.finding) {
        V.finding = null;
        changed('page');
      } else clearSelection();
    } else if (ZOOM_KEYS[event.key] && !event.metaKey && !event.ctrlKey && !event.altKey) {
      event.preventDefault();
      ZOOM_KEYS[event.key]();
    }
  });
}
