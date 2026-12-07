// SPDX-License-Identifier: GPL-3.0-or-later

// <t-cables>: a layer that draws cables over the boxes it covers. Cables
// leave from the bottom of a jack and hang between boxes under their own
// weight: a dark sheath with the colour of their kind inside, and a plug
// at each end.
//
// `cables` is a list of { from, to, kind, look, lit, count, id, selected },
// with points in the layer's own coordinates (at(jack) gives a jack's).
// `look` is "cable" (the default), "light" for the light back to a device
// (a dotted line of light, with no sheath), or "missing" for a cable to a
// device that is not plugged in (dashed and faded). `lit` adds that dotted
// line of light along a cable whose light comes back along it. `count`
// marks a cable that stands for several, with ×4 at its lowest point.
// A cable with an `id` can be clicked (44 px wide for a finger), which
// fires `choose` with the id
// as `detail`, and right-clicked, which fires `menu` with { id, x, y },
// the pointer's place in the window; `selected` makes it glow. `dragging` is one more cable,
// with a plug only at `from`, that follows the pointer while it is
// dragged.

import { define, shade, KINDS } from './shared.js';

const SVG = 'http://www.w3.org/2000/svg';
const PLUG = 13;

const STYLE = `
:host { display: block; position: absolute; inset: 0; pointer-events: none; overflow: visible; }
svg { position: absolute; inset: 0; width: 100%; height: 100%; overflow: visible; }
.sheath { fill: none; stroke: var(--sheath); stroke-width: 7; stroke-linecap: round; }
.core { fill: none; stroke: var(--kind); stroke-width: 3; stroke-linecap: round; }
.light { fill: none; stroke: var(--lights); stroke-width: 3; stroke-linecap: round; stroke-dasharray: 0 7; }
.lit { fill: none; stroke: var(--lights); stroke-width: 2; stroke-linecap: round; stroke-dasharray: 0 6; }
.missing { opacity: 0.4; }
.missing .sheath, .missing .core { stroke-dasharray: 8 6; stroke-linecap: butt; }
.selected .sheath { stroke-width: 9; }
.selected .core { filter: drop-shadow(0 0 4px var(--kind)); }
.selected .light { filter: drop-shadow(0 0 4px var(--lights)); }
.plug { fill: var(--plug); }
.band { fill: var(--kind); }
.hit { fill: none; stroke: transparent; stroke-width: 14; pointer-events: stroke; cursor: pointer; }
@media (pointer: coarse) { .hit { stroke-width: 44; } }
.count {
  fill: var(--ink);
  font-family: var(--font-mono);
  font-size: var(--text-caps);
  paint-order: stroke;
  stroke: var(--bg);
  stroke-width: 4px;
  text-anchor: middle;
}
`;

// The path of a cable hanging from `a` to `b`.
export function hang(a, b) {
  return `M ${a.x} ${a.y} C ${a.x} ${a.y + sagOf(a, b)}, ${b.x} ${b.y + sagOf(a, b)}, ${b.x} ${b.y}`;
}

function sagOf(a, b) {
  return Math.min(150, 36 + Math.hypot(b.x - a.x, b.y - a.y) * 0.3);
}

// The lowest point of a hanging cable, halfway along it.
function middle(a, b) {
  return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 + 0.75 * sagOf(a, b) };
}

class Cables extends HTMLElement {
  constructor() {
    super();
    this.svg = shade(this, STYLE, `<svg xmlns="${SVG}" aria-hidden="true"></svg>`).querySelector('svg');
    this.list = [];
    this.drag = null;
    this.svg.addEventListener('click', (event) => {
      const hit = event.target.closest?.('.hit');
      if (!hit) return;
      event.stopPropagation();
      this.dispatchEvent(new CustomEvent('choose', { detail: hit.dataset.id, bubbles: true }));
    });
    this.svg.addEventListener('contextmenu', (event) => {
      const hit = event.target.closest?.('.hit');
      if (!hit) return;
      event.preventDefault();
      event.stopPropagation();
      this.dispatchEvent(new CustomEvent('menu', { detail: { id: hit.dataset.id, x: event.clientX, y: event.clientY }, bubbles: true }));
    });
  }

  get cables() { return this.list; }
  set cables(cables) {
    this.list = cables ?? [];
    this.draw();
  }

  get dragging() { return this.drag; }
  set dragging(cable) {
    this.drag = cable;
    this.draw();
  }

  // Where `jack`'s hole is, in this layer's coordinates, which a scale on
  // the layer or on what holds it does not change.
  at(jack) {
    const socket = jack.socket();
    const here = this.getBoundingClientRect();
    const scale = this.offsetWidth ? here.width / this.offsetWidth : 1;
    return { x: (socket.x - here.left) / scale, y: (socket.y - here.top) / scale };
  }

  draw() {
    const all = [...this.list.map((c) => ({ ...c, ends: 2 })), ...(this.drag ? [{ ...this.drag, ends: 1 }] : [])];
    this.svg.replaceChildren(...all.map((cable) => this.cable(cable)));
  }

  cable({ from, to, kind, look = 'cable', lit, count, id, selected, ends }) {
    const group = document.createElementNS(SVG, 'g');
    group.style.setProperty('--kind', `var(--${KINDS.includes(kind) ? kind : 'audio'})`);
    const add = (name, attributes) => {
      const element = document.createElementNS(SVG, name);
      for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, value);
      group.append(element);
      return element;
    };
    group.setAttribute('class', [look === 'missing' && 'missing', selected && 'selected'].filter(Boolean).join(' '));
    let d;
    if (look === 'light') {
      d = hang(from, to);
      add('path', { class: 'light', d });
    } else {
      const a = { x: from.x, y: from.y + PLUG };
      const b = ends === 2 ? { x: to.x, y: to.y + PLUG } : to;
      d = hang(a, b);
      add('path', { class: 'sheath', d });
      add('path', { class: 'core', d });
      if (lit) add('path', { class: 'lit', d });
      for (const end of ends === 2 ? [from, to] : [from]) {
        add('rect', { class: 'plug', x: end.x - 5, y: end.y - 3, width: 10, height: PLUG + 3, rx: 4 });
        add('rect', { class: 'band', x: end.x - 5, y: end.y + 6, width: 10, height: 3 });
      }
    }
    if (count > 1) {
      const low = middle(from, to);
      add('text', { class: 'count', x: low.x, y: low.y + 4 }).textContent = `×${count}`;
    }
    if (id != null && ends === 2) add('path', { class: 'hit', d, 'data-id': id });
    return group;
  }
}

define('t-cables', Cables);
