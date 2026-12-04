// SPDX-License-Identifier: GPL-3.0-or-later

// <t-ladder value="0.6">: a drawn ladder of 14 steps, for a value read on
// the plan: the steps up to `value` (from 0 to 1) are filled ink, the
// others an outline. `live` makes the filled steps glow, as a meter does.

import { define, shade } from './shared.js';

const STEPS = 14;

const STYLE = `
:host { display: inline-flex; gap: 2px; vertical-align: middle; }
span { width: 5px; height: 9px; border-radius: 1.5px; box-shadow: inset 0 0 0 1px var(--plan-line); }
span.on { background: var(--accent); box-shadow: none; }
:host([live]) span.on { background: var(--lit); box-shadow: 0 0 4px var(--lit); }
`;

class Ladder extends HTMLElement {
  static observedAttributes = ['value'];

  constructor() {
    super();
    this.steps = [...shade(this, STYLE, '<span></span>'.repeat(STEPS)).querySelectorAll('span')];
    this.setAttribute('role', 'img');
  }

  attributeChangedCallback(_, __, value) {
    const amount = Math.min(1, Math.max(0, Number(value) || 0));
    const on = Math.round(amount * STEPS);
    this.steps.forEach((step, i) => step.classList.toggle('on', i < on));
    this.setAttribute('aria-label', `${Math.round(amount * 100)} %`);
  }
}

define('t-ladder', Ladder);
