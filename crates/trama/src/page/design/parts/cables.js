// SPDX-License-Identifier: GPL-3.0-or-later

// <t-cables>: a layer that draws cables over the boxes it covers. Cables
// leave from the bottom of a jack and hang between boxes under their own
// weight: a dark sheath with the colour of their kind inside, and a plug
// at each end.
//
// `cables` is a list of { from, to, kind, look }, with points in the
// layer's own coordinates (at(jack) gives a jack's). `look` is "cable"
// (the default), "light" for the light back to a device (a dotted line of
// light, with no sheath), or "missing" for a cable to a device that is not
// plugged in (dashed and faded). `dragging` is one more cable, with a plug
// only at `from`, that follows the pointer while it is dragged.

import { define, shade, KINDS } from './shared.js';

const SVG = 'http://www.w3.org/2000/svg';
const PLUG = 13;

const STYLE = `
:host { display: block; position: absolute; inset: 0; pointer-events: none; overflow: visible; }
svg { position: absolute; inset: 0; width: 100%; height: 100%; overflow: visible; }
.sheath { fill: none; stroke: var(--sheath); stroke-width: 7; stroke-linecap: round; }
.core { fill: none; stroke: var(--kind); stroke-width: 3; stroke-linecap: round; }
.light { fill: none; stroke: var(--lights); stroke-width: 3; stroke-linecap: round; stroke-dasharray: 0 7; }
.missing { opacity: 0.4; }
.missing .sheath, .missing .core { stroke-dasharray: 8 6; stroke-linecap: butt; }
.plug { fill: var(--plug); }
.band { fill: var(--kind); }
`;

// The path of a cable hanging from `a` to `b`.
export function hang(a, b) {
  const sag = Math.min(150, 36 + Math.hypot(b.x - a.x, b.y - a.y) * 0.3);
  return `M ${a.x} ${a.y} C ${a.x} ${a.y + sag}, ${b.x} ${b.y + sag}, ${b.x} ${b.y}`;
}

class Cables extends HTMLElement {
  constructor() {
    super();
    this.svg = shade(this, STYLE, `<svg xmlns="${SVG}" aria-hidden="true"></svg>`).querySelector('svg');
    this.list = [];
    this.drag = null;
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

  // Where `jack`'s hole is, in this layer's coordinates.
  at(jack) {
    const socket = jack.socket();
    const here = this.getBoundingClientRect();
    return { x: socket.x - here.left, y: socket.y - here.top };
  }

  draw() {
    const all = [...this.list.map((c) => ({ ...c, ends: 2 })), ...(this.drag ? [{ ...this.drag, ends: 1 }] : [])];
    this.svg.replaceChildren(...all.map((cable) => this.cable(cable)));
  }

  cable({ from, to, kind, look = 'cable', ends }) {
    const group = document.createElementNS(SVG, 'g');
    group.style.setProperty('--kind', `var(--${KINDS.includes(kind) ? kind : 'audio'})`);
    const add = (name, attributes) => {
      const element = document.createElementNS(SVG, name);
      for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, value);
      group.append(element);
    };
    if (look === 'light') {
      add('path', { class: 'light', d: hang(from, to) });
      return group;
    }
    if (look === 'missing') group.setAttribute('class', 'missing');
    const a = { x: from.x, y: from.y + PLUG };
    const b = ends === 2 ? { x: to.x, y: to.y + PLUG } : to;
    const d = hang(a, b);
    add('path', { class: 'sheath', d });
    add('path', { class: 'core', d });
    for (const end of ends === 2 ? [from, to] : [from]) {
      add('rect', { class: 'plug', x: end.x - 5, y: end.y - 3, width: 10, height: PLUG + 3, rx: 4 });
      add('rect', { class: 'band', x: end.x - 5, y: end.y + 6, width: 10, height: 3 });
    }
    return group;
  }
}

define('t-cables', Cables);
