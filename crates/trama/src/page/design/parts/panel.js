// SPDX-License-Identifier: GPL-3.0-or-later

// <t-panel>: the side panel, drawn on squared paper, with a ruler along
// its right edge (a tick every 10 px, a longer one every 50 px). What goes
// in slot="head" and slot="foot" stays put; the rest scrolls between them.

import { define, shade, PAPER } from './shared.js';

const STYLE = `
:host {
  display: grid;
  grid-template-rows: auto minmax(0, 1fr) auto;
  grid-template-columns: minmax(0, 1fr);
  width: var(--panel-width);
  height: 100%;
  position: relative;
  ${PAPER}
  color: var(--ink);
  font-family: var(--font-ui);
}
.ruler {
  position: absolute;
  top: 0;
  right: 0;
  bottom: 0;
  width: 10px;
  pointer-events: none;
  border-right: 1px solid var(--plan-line);
  background-image:
    repeating-linear-gradient(to bottom, var(--plan-line) 0 1px, transparent 1px 50px),
    repeating-linear-gradient(to bottom, var(--plan-line) 0 1px, transparent 1px 10px);
  background-size: 10px 100%, 5px 100%;
  background-position: right top, right top;
  background-repeat: no-repeat;
}
.head, .foot { padding: 14px 22px 14px 14px; display: flex; flex-direction: column; gap: 12px; }
.body { overflow: auto; padding: 0 22px 14px 14px; display: flex; flex-direction: column; gap: 2px; }
.foot { border-top: 1px solid var(--plan-line); margin-right: 10px; padding-right: 12px; }
`;

class Panel extends HTMLElement {
  constructor() {
    super();
    shade(this, STYLE, `<div class="head"><slot name="head"></slot></div>
      <div class="body"><slot></slot></div>
      <div class="foot"><slot name="foot"></slot></div><span class="ruler"></span>`);
  }
}

define('t-panel', Panel);
