// SPDX-License-Identifier: GPL-3.0-or-later

// <t-frame label="Main clock">…</t-frame>: a drawn frame around a group,
// named in DM Mono capitals at its top left.

import { define, shade, escape } from './shared.js';

const STYLE = `
:host {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 8px 10px 10px;
  border-radius: var(--radius-well);
  box-shadow: inset 0 0 0 1px var(--plan-line);
}
.label {
  font-family: var(--font-mono);
  font-size: var(--text-caps);
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: var(--plan-label);
}
`;

class Frame extends HTMLElement {
  static observedAttributes = ['label'];

  constructor() {
    super();
    this.label = shade(this, STYLE, '<span class="label"></span><slot></slot>').querySelector('.label');
    if (!this.hasAttribute('role')) this.setAttribute('role', 'group');
  }

  attributeChangedCallback(_, __, value) {
    this.label.innerHTML = escape(value);
    this.setAttribute('aria-label', value ?? '');
  }
}

define('t-frame', Frame);
