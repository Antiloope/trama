// SPDX-License-Identifier: GPL-3.0-or-later

// <t-jack kind="audio" dir="in" name="in">: a sunk hole with a 4 px ring
// in the colour of its kind, and its name under it in DM Mono. With
// `connected` the colour shows inside the hole and the name is in ink;
// while a cable is dragged, `target` lights the jacks it can go to and
// `dim` fades the others. socket() is the hole's centre on the page, where
// a cable's plug goes.

import { define, shade, escape, KINDS } from './shared.js';

const STYLE = `
:host { display: flex; flex-direction: column; align-items: center; gap: 5px; width: 40px; flex: none; transition: opacity var(--quick) var(--ease); }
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
:host([connected]) .hole { background: radial-gradient(circle, var(--kind) 0 3px, var(--hole) 3.5px); }
:host([target]) .hole { box-shadow: inset 0 2px 3px rgba(0, 0, 0, 0.6), 0 0 10px var(--kind); }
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
`;

class Jack extends HTMLElement {
  static observedAttributes = ['kind', 'name', 'dir', 'connected'];

  constructor() {
    super();
    const root = shade(this, STYLE, '<span class="hole" part="hole"></span><span class="name"></span>');
    this.hole = root.querySelector('.hole');
    this.label = root.querySelector('.name');
  }

  attributeChangedCallback() {
    const kind = KINDS.includes(this.getAttribute('kind')) ? this.getAttribute('kind') : 'audio';
    this.style.setProperty('--kind', `var(--${kind})`);
    const name = this.getAttribute('name') ?? '';
    this.label.innerHTML = escape(name);
    const dir = this.getAttribute('dir') === 'out' ? 'output' : 'input';
    this.setAttribute('aria-label', `${name}, ${kind} ${dir}${this.hasAttribute('connected') ? ', connected' : ''}`);
  }

  socket() {
    const r = this.hole.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  }
}

define('t-jack', Jack);
