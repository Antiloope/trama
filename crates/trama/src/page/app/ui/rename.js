// SPDX-License-Identifier: GPL-3.0-or-later

// Renaming a box on the canvas: a field over its name. Enter, or leaving
// the field, keeps what is typed; Escape keeps the old name. The main
// clock and the sound card's sides keep theirs, as connections to them
// read clock.play and audio-out.1.

import * as patch from '../actions/patch.js';
import { S, V, changed } from '../core/store.js';
import { isSoundCard } from '../core/patch.js';
import { attempt, say } from './messages.js';

const keepsItsName = (name) => name === 'clock' || isSoundCard(name);

// Opens the field over the name of `box`, a t-box of the canvas.
export function renameBox(box) {
  const name = box.dataset.box;
  if (keepsItsName(name)) {
    say(`${name} keeps its name, which its connections read`);
    return;
  }
  const label = box.shadowRoot.querySelector('[part="name"]');
  const at = label.getBoundingClientRect();
  const field = document.createElement('t-field');
  field.className = 'renaming';
  field.setAttribute('label', `New name for ${name}`);
  field.style.left = `${at.left - 12}px`;
  field.style.top = `${at.top + at.height / 2}px`;
  field.style.width = `${Math.max(at.width + 48, 180)}px`;
  document.body.append(field);
  field.value = name;
  field.focus();
  field.input?.select();

  let finished = false;
  const finish = async (keep) => {
    if (finished) return;
    finished = true;
    const to = field.value.trim();
    field.remove();
    if (!keep || !to || to === name) return;
    const selected = V.selected && V.selected.box === name ? V.selected : null;
    if ((await attempt(() => patch.rename(name, to))) === undefined) return;
    const place = S.layout.get(name);
    if (place) {
      S.layout.delete(name);
      S.layout.set(to, place);
    }
    if (selected) V.selected = { ...selected, box: to };
    changed('page');
  };
  field.addEventListener('keydown', (event) => {
    event.stopPropagation();
    if (event.key === 'Enter') finish(true);
    else if (event.key === 'Escape') finish(false);
  });
  field.addEventListener('focusout', () => finish(true));
}

// Opens the field over box `name`, if it is on the canvas.
export function rename(name) {
  const box = document.querySelector(`t-box[data-box="${CSS.escape(name)}"]`);
  if (box) renameBox(box);
}
