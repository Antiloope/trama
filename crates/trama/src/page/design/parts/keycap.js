// SPDX-License-Identifier: GPL-3.0-or-later

// <t-keycap keys="mod+k">: a shortcut as a small key cap, written the way
// this computer writes it (⌘K on a Mac, Ctrl+K elsewhere). Without `keys`
// it shows its own text.

import { define, shade, shortcut, OBJECT } from './shared.js';

const STYLE = `${OBJECT}
:host { display: inline-flex; flex: none; vertical-align: middle; }
span {
  display: inline-grid;
  place-items: center;
  min-width: 20px;
  height: 20px;
  padding: 0 6px;
  border-radius: 6px;
  font-family: var(--font-mono);
  font-size: var(--text-caps);
  line-height: 1;
  white-space: nowrap;
}
`;

class Keycap extends HTMLElement {
  static observedAttributes = ['keys'];

  constructor() {
    super();
    this.cap = shade(this, STYLE, '<span class="object"><slot></slot></span>').querySelector('span');
  }

  attributeChangedCallback() {
    const keys = this.getAttribute('keys');
    if (keys) this.cap.textContent = shortcut(keys);
  }
}

define('t-keycap', Keycap);
