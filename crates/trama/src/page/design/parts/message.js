// SPDX-License-Identifier: GPL-3.0-or-later

// <t-message kind="info">Saved night-set</t-message>: a short message, a
// drawn pill on frosted glass with a light that says what it is: info, a
// `live` one (recording, with a pulsing red light) or a `problem` (red
// line and the error icon). slot="end" holds a time or a drawn button.
//
// say(text, options) shows one at the bottom centre of the page, one at a
// time. It goes away after 4 s, or 8 s with an `action` ({ label, run }),
// and waits while the pointer is over it. A `live` message stays until
// the returned handle's end() is called; `problem` makes it a problem.

import { define, shade, escape, FROST } from './shared.js';
import { iconSvg } from './icon.js';
import './button.js';
import './light.js';

const STYLE = `
:host { display: inline-flex; vertical-align: middle; }
.pill {
  display: flex;
  align-items: center;
  gap: 10px;
  height: 36px;
  padding: 0 5px 0 14px;
  border-radius: 18px;
  ${FROST}
  box-shadow: inset 0 0 0 1px var(--plan-edge), var(--float-shadow);
  color: var(--ink);
  font-family: var(--font-ui);
  font-size: var(--text-body);
  white-space: nowrap;
}
:host([kind="problem"]) .pill { box-shadow: inset 0 0 0 1px var(--error-line), var(--float-shadow); padding-left: 12px; }
.text { padding-right: 9px; }
.end { display: inline-flex; align-items: center; gap: 8px; }
.end.filled { padding-right: 0; }
::slotted(time), ::slotted(.time) { font-family: var(--font-mono); font-size: var(--text-small); font-variant-numeric: tabular-nums; }
.mark { display: inline-flex; }
`;

class Message extends HTMLElement {
  static observedAttributes = ['kind'];

  constructor() {
    super();
    const root = shade(this, STYLE, '<div class="pill" part="pill"><span class="mark"></span><span class="text"><slot></slot></span><span class="end"><slot name="end"></slot></span></div>');
    this.mark = root.querySelector('.mark');
  }

  attributeChangedCallback() {
    const kind = this.getAttribute('kind') || 'info';
    this.mark.innerHTML = kind === 'problem'
      ? iconSvg('error')
      : kind === 'live'
        ? '<t-light state="live" colour="record" pulse></t-light>'
        : '<t-light state="live"></t-light>';
    this.setAttribute('role', kind === 'problem' ? 'alert' : 'status');
  }

  connectedCallback() {
    this.attributeChangedCallback();
  }
}

define('t-message', Message);

const SHORT = 4000;
const WITH_ACTION = 8000;
let shown = null;

// Shows `text` at the bottom centre; returns { end() } to take it away.
export function say(text, { action, live = false, problem = false } = {}) {
  shown?.end();
  const message = document.createElement('t-message');
  message.setAttribute('kind', problem ? 'problem' : live ? 'live' : 'info');
  message.setAttribute('popover', 'manual');
  Object.assign(message.style, {
    position: 'fixed', inset: 'auto', left: '50%', bottom: '24px', margin: '0', padding: '0', border: '0',
    background: 'transparent', overflow: 'visible', transform: 'translate(-50%, 8px)', opacity: '0',
    transition: 'transform var(--quick) var(--ease), opacity var(--quick) var(--ease)',
  });
  message.innerHTML = escape(text);
  if (action) {
    const button = document.createElement('t-button');
    button.setAttribute('look', 'drawn');
    button.slot = 'end';
    button.textContent = action.label;
    button.addEventListener('click', () => { handle.end(); action.run?.(); });
    message.append(button);
  }
  document.body.append(message);
  message.showPopover();
  requestAnimationFrame(() => Object.assign(message.style, { transform: 'translate(-50%, 0)', opacity: '1' }));

  let timer = null;
  const wait = live ? 0 : action ? WITH_ACTION : SHORT;
  const start = () => { if (wait) timer = setTimeout(() => handle.end(), wait); };
  message.addEventListener('pointerenter', () => clearTimeout(timer));
  message.addEventListener('pointerleave', start);
  const handle = {
    element: message,
    end() {
      clearTimeout(timer);
      if (shown === handle) shown = null;
      message.remove();
    },
  };
  shown = handle;
  start();
  return handle;
}
