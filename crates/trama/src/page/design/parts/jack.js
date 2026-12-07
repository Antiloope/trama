// SPDX-License-Identifier: GPL-3.0-or-later

// <t-jack kind="audio" dir="in" name="in">: a sunk hole with a 4 px ring
// in the colour of its kind, and its name under it in DM Mono. With
// `connected` the colour shows inside the hole and the name is in ink;
// while a cable is dragged, `target` lights the jacks it can go to and
// `dim` fades the others. socket() is the hole's centre on the page, where
// a cable's plug goes.
//
// `count` folds that many jacks into this one: the hole widens and `×16`
// shows under it instead of the name. `selected` rings it with light.
// `picked` is the place of a jack among those picked for one drag: it
// rings it with the accent and shows the number. `colour` gives the ring
// another token's colour, such as zone-3 for a zone of pads. `to` says
// what it is connected to, for a screen reader. On a touch screen it takes
// 44 px each way, for a finger.

import { define, shade, escape, KINDS } from './shared.js';

const STYLE = `
:host { position: relative; display: flex; flex-direction: column; align-items: center; gap: 5px; width: 40px; flex: none; transition: opacity var(--quick) var(--ease); }
:host([dim]) { opacity: 0.3; }
.hole {
  width: 22px;
  height: 22px;
  border-radius: 50%;
  border: 4px solid var(--kind);
  background: var(--hole);
  box-shadow: inset 0 2px 3px rgba(0, 0, 0, 0.6);
  transition: box-shadow var(--quick) var(--ease);
}
:host([count]) .hole { width: 34px; border-radius: 11px; }
:host([connected]) .hole { background: radial-gradient(circle, var(--kind) 0 3px, var(--hole) 3.5px); }
:host([target]) .hole { box-shadow: inset 0 2px 3px rgba(0, 0, 0, 0.6), 0 0 10px var(--kind); }
:host([selected]) .hole { box-shadow: inset 0 2px 3px rgba(0, 0, 0, 0.6), 0 0 0 3px var(--lit), 0 0 10px var(--lit); }
:host([picked]) .hole { box-shadow: inset 0 2px 3px rgba(0, 0, 0, 0.6), 0 0 0 3px var(--accent); }
:host(:focus-visible) { outline: none; }
:host(:focus-visible) .hole { outline: var(--focus-ring); }
.name {
  max-width: 40px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: 9.5px;
  color: var(--mute);
}
:host([connected]) .name { color: var(--ink); }
:host([selected]) .name { color: var(--accent); }
.badge {
  position: absolute;
  top: -5px;
  right: 0;
  display: none;
  place-items: center;
  min-width: 14px;
  height: 14px;
  padding: 0 3px;
  border-radius: 7px;
  background: var(--accent);
  color: var(--on-accent);
  font-family: var(--font-mono);
  font-size: 9px;
  font-weight: 500;
}
:host([picked]) .badge { display: grid; }
/* A finger needs 44 px; the hole stays as it is. */
@media (pointer: coarse) {
  :host { width: 44px; min-height: 44px; }
  .name { max-width: 44px; }
}
`;

class Jack extends HTMLElement {
  static observedAttributes = ['kind', 'name', 'dir', 'connected', 'count', 'picked', 'colour', 'selected', 'to'];

  constructor() {
    super();
    const root = shade(this, STYLE, '<span class="hole" part="hole"></span><span class="name"></span><span class="badge" aria-hidden="true"></span>');
    this.hole = root.querySelector('.hole');
    this.label = root.querySelector('.name');
    this.badge = root.querySelector('.badge');
  }

  attributeChangedCallback() {
    const kind = KINDS.includes(this.getAttribute('kind')) ? this.getAttribute('kind') : 'audio';
    const colour = this.getAttribute('colour');
    const ring = colour && /^(zone-\d+|audio|control|notes|clock|lights)$/.test(colour) ? colour : kind;
    this.style.setProperty('--kind', `var(--${ring})`);
    const name = this.getAttribute('name') ?? '';
    const count = this.getAttribute('count');
    this.label.innerHTML = escape(count ? `×${count}` : name);
    this.badge.innerHTML = escape(this.getAttribute('picked'));
    const dir = this.getAttribute('dir') === 'out' ? 'output' : 'input';
    const what = count ? `${count} ${kind} ${dir}s, folded` : `${kind} ${dir}`;
    const to = this.getAttribute('to');
    const states = [
      this.hasAttribute('connected') && (to ? `connected to ${to}` : 'connected'),
      this.hasAttribute('selected') && 'selected',
      this.hasAttribute('picked') && `picked ${this.getAttribute('picked')}`,
    ].filter(Boolean);
    this.setAttribute('aria-label', [name, what, ...states].join(', '));
  }

  socket() {
    const r = this.hole.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  }
}

define('t-jack', Jack);
