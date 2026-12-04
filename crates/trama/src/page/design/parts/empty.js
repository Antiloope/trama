// SPDX-License-Identifier: GPL-3.0-or-later

// <t-empty>Drag something from the list…</t-empty>: where nothing is yet,
// the dashed outline of what is missing and one line on how to fill it.
// `shape="row"` draws a row instead of a box.

import { define, shade } from './shared.js';

const STYLE = `
:host { display: flex; flex-direction: column; align-items: center; gap: 14px; padding: 16px; }
.outline {
  width: 170px;
  height: 100px;
  border: 1px dashed var(--plan-edge);
  border-radius: var(--radius-box);
}
:host([shape="row"]) .outline { width: 100%; height: var(--row); border-radius: var(--radius-key); }
.hint { font-size: var(--text-body); color: var(--mute); text-align: center; }
`;

class Empty extends HTMLElement {
  constructor() {
    super();
    shade(this, STYLE, '<span class="outline" aria-hidden="true"></span><span class="hint"><slot></slot></span>');
  }
}

define('t-empty', Empty);
