// SPDX-License-Identifier: GPL-3.0-or-later

// <t-light state="live" colour="accent">: what is live glows, a fixed value
// is filled ink, off is an outline, and missing is red. The colour is the
// accent, record, or a kind of port. With `label` it is announced;
// without, it is only seen.

import { define, shade, lightColour } from './shared.js';

const STYLE = `
:host { display: inline-block; flex: none; width: 7px; height: 7px; vertical-align: middle; }
span {
  display: block;
  width: 100%;
  height: 100%;
  border-radius: 50%;
  transition: background var(--quick) var(--ease), box-shadow var(--quick) var(--ease);
}
.live { background: var(--colour); box-shadow: 0 0 6px var(--colour); }
.fixed { background: var(--colour); }
.off { background: transparent; box-shadow: inset 0 0 0 1px var(--plan-edge); }
.missing { background: var(--error); box-shadow: 0 0 6px var(--error); }
.pulse { animation: pulse 1.2s ease-in-out infinite; }
`;

class Light extends HTMLElement {
  static observedAttributes = ['state', 'colour', 'pulse', 'label'];

  constructor() {
    super();
    this.dot = shade(this, STYLE, '<span></span>').querySelector('span');
  }

  attributeChangedCallback() {
    const state = this.getAttribute('state') || 'live';
    const colour = this.getAttribute('colour') || 'accent';
    const fixedInk = colour === 'accent' ? 'var(--accent)' : lightColour(colour);
    this.dot.className = state + (this.hasAttribute('pulse') ? ' pulse' : '');
    this.dot.style.setProperty('--colour', state === 'fixed' ? fixedInk : lightColour(colour));
    const label = this.getAttribute('label');
    if (label) {
      this.setAttribute('role', 'img');
      this.setAttribute('aria-label', label);
    } else {
      this.removeAttribute('role');
      this.setAttribute('aria-hidden', 'true');
    }
  }

  connectedCallback() {
    this.attributeChangedCallback();
  }
}

define('t-light', Light);
