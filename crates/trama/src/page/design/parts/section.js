// SPDX-License-Identifier: GPL-3.0-or-later

// <t-section>Modules</t-section>: a section title of a drawn list, in DM
// Mono capitals followed by a drawn line. Anything in slot="end" sits
// after the line.

import { define, shade } from './shared.js';

const STYLE = `
:host {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 24px;
  font-family: var(--font-mono);
  font-size: var(--text-caps);
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: var(--plan-label);
}
.line { flex: 1; height: 1px; background: var(--plan-line); }
`;

class Section extends HTMLElement {
  constructor() {
    super();
    shade(this, STYLE, '<slot></slot><span class="line"></span><slot name="end"></slot>');
    if (!this.hasAttribute('role')) this.setAttribute('role', 'heading');
  }
}

define('t-section', Section);
