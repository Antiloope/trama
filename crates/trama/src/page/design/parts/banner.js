// SPDX-License-Identifier: GPL-3.0-or-later

// <t-banner>Lost the connection to Trama…</t-banner>: a problem with the
// whole page, across the top of the canvas, that stays until it is gone.
// It shows a pulsing red light, the error icon and its text; slot="actions"
// holds drawn buttons such as Try now. The page dims the canvas under it
// and keeps it from being touched meanwhile.

import { define, shade, FROST } from './shared.js';
import { iconSvg } from './icon.js';
import './light.js';

const STYLE = `
:host { display: block; }
.bar {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 46px;
  padding: 0 8px 0 18px;
  ${FROST}
  box-shadow: inset 0 -1px 0 var(--error-line), var(--float-shadow);
  color: var(--ink);
  font-family: var(--font-ui);
  font-size: var(--text-body);
}
.text { flex: 1; }
.mark { display: inline-flex; }
.actions { display: inline-flex; gap: 8px; }
`;

class Banner extends HTMLElement {
  constructor() {
    super();
    shade(this, STYLE, `<div class="bar" part="bar"><t-light state="live" colour="record" pulse></t-light>
      <span class="mark">${iconSvg('error')}</span><span class="text"><slot></slot></span>
      <span class="actions"><slot name="actions"></slot></span></div>`);
    this.setAttribute('role', 'alert');
  }
}

define('t-banner', Banner);
