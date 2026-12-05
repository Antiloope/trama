// SPDX-License-Identifier: GPL-3.0-or-later

// Where the detail's sheet goes: at the top of the view, centred over what
// is selected, with a line from its top up to the sheet. When what is
// selected sits too high for that, the canvas scrolls it down if it can;
// otherwise the sheet goes beside it and the line goes across. The line
// follows when the canvas scrolls or a box moves.

import { V } from '../core/store.js';
import { cableOf } from '../core/patch.js';
import { $, $$ } from '../lib/html.js';

// From the edges of the canvas, as --space-4.
const MARGIN = 16;
// The least height under the sheet for its line to turn.
const ROOM = 36;
// Between the sheet and a box beside it.
const BESIDE = 32;
// The middle of a box's head, from its top.
const HEAD = 26;

const canvas = $('#canvas');
const stage = $('#stage');
const sheet = $('#detail');

// The element that stands for what is selected, and the name its line
// carries.
function shownOf(selected) {
  if (!selected) return null;
  const box = (name) => $(`t-box[data-box="${CSS.escape(name)}"]`);
  if (selected.box) return { element: box(selected.box), name: selected.box };
  if (selected.point) {
    const ends = $$('#boxes t-jack, #boxes .chip').filter((e) => e.dataset.sends === selected.point || e.dataset.receives === selected.point);
    return { element: ends.find((e) => e.localName === 't-jack') || ends[0], name: selected.point };
  }
  if (selected.type === 'cable') {
    const cable = cableOf(selected.text);
    const jack = cable && $$('#boxes t-jack[data-anchor]').find((j) => j.dataset.anchor === cable.b);
    return { element: jack, name: cable ? cable.connections[0].to.text : '' };
  }
  return null;
}

// Places the sheet and draws its line. With `scroll`, the canvas first
// scrolls what is selected into view, under the sheet if it can; without
// `move`, the sheet stays where it is and only its line follows.
export function placeSheet({ scroll = false, move = true } = {}) {
  if (sheet.hidden) return;
  const area = canvas.getBoundingClientRect();
  const width = sheet.offsetWidth;
  const height = sheet.offsetHeight;
  const left = (x) => `${Math.max(MARGIN, Math.min(x, area.width - width - MARGIN))}px`;
  const shown = shownOf(V.learning ? { type: 'input', point: V.learning.to } : V.selected);
  const element = shown && shown.element;
  if (!element) {
    sheet.style.left = left((area.width - width) / 2);
    sheet.clearPoint();
    return;
  }
  const under = MARGIN + height + ROOM;
  if (scroll) scrollTo(element, area, under);
  const r = element.getBoundingClientRect();
  const at = { left: r.left - area.left, right: r.right - area.left, top: r.top - area.top, bottom: r.bottom - area.top };
  const centre = (at.left + at.right) / 2;
  const keep = !move && sheet.style.left !== '';
  if (at.top >= under || (keep && at.top >= MARGIN + height + ROOM / 2)) {
    if (!keep) sheet.style.left = left(centre - width / 2);
    sheet.point(centre, at.top, shown.name);
    return;
  }
  const right = keep ? sheet.offsetLeft >= centre : area.width - at.right >= at.left;
  if (!keep) sheet.style.left = left(right ? at.right + BESIDE : at.left - BESIDE - width);
  const y = element.localName === 't-box' ? at.top + HEAD : (at.top + at.bottom) / 2;
  sheet.point(right ? at.right : at.left, y, shown.name);
}

// Scrolls the canvas so `element` is in view, and below the sheet when
// the canvas scrolls that far.
function scrollTo(element, area, under) {
  const r = element.getBoundingClientRect();
  const top = r.top - area.top;
  const bottom = r.bottom - area.top;
  const left = r.left - area.left;
  const right = r.right - area.left;
  let dy = 0;
  if (top < under) dy = top - under;
  else if (bottom > area.height - MARGIN) dy = Math.min(bottom - area.height + MARGIN, top - under);
  let dx = 0;
  if (left < MARGIN) dx = left - MARGIN;
  else if (right > area.width - MARGIN) dx = Math.min(right - area.width + MARGIN, left - MARGIN);
  if (dx || dy) stage.scrollBy({ left: dx, top: dy, behavior: 'instant' });
}

export function startSheet() {
  stage.addEventListener('scroll', () => placeSheet({ move: false }), { passive: true });
  addEventListener('resize', () => placeSheet());
}
