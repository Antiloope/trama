// SPDX-License-Identifier: GPL-3.0-or-later

// <t-field placeholder="Find anything" icon="search" keys="mod+k">: a
// drawn text field, fully round. `icon` goes before the text and `keys`
// shows a shortcut as a key cap at the end. `invalid` draws the line red;
// `readonly` keeps it from being typed in, for a field that opens
// something else when clicked. `change` fires when the text is committed.

import { define, shade } from './shared.js';
import { iconSvg } from './icon.js';
import './keycap.js';

const STYLE = `
:host { display: inline-flex; vertical-align: middle; min-width: 160px; }
:host([disabled]) { opacity: 0.45; pointer-events: none; }
label {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  height: var(--button);
  padding: 0 4px 0 12px;
  border-radius: var(--radius-round);
  box-shadow: inset 0 0 0 1px var(--plan-edge);
  color: var(--mute);
  cursor: text;
  transition: box-shadow var(--quick) var(--ease), background var(--quick) var(--ease);
}
:host([size="large"]) label { height: var(--button-large); }
label:hover { box-shadow: inset 0 0 0 1px var(--accent); background: var(--plan-hover); }
label:focus-within { box-shadow: inset 0 0 0 1px var(--accent); outline: var(--focus-ring); }
:host([invalid]) label { box-shadow: inset 0 0 0 1px var(--error); }
:host([readonly]) label { cursor: pointer; }
input {
  flex: 1;
  min-width: 0;
  height: 100%;
  border: 0;
  padding: 0;
  background: transparent;
  color: var(--ink);
  font-family: var(--font-ui);
  font-size: var(--text-body);
}
:host([readonly]) input { cursor: pointer; }
input::placeholder { color: var(--mute); }
input:focus-visible { outline: none; }
.icon { display: inline-flex; }
label:not(.cap) { padding-right: 12px; }
`;

class Field extends HTMLElement {
  static observedAttributes = ['placeholder', 'value', 'icon', 'keys', 'disabled', 'readonly', 'type', 'label'];

  constructor() {
    super();
    const root = shade(this, STYLE, '<label><span class="icon" hidden></span><input part="input"><t-keycap hidden></t-keycap></label>', true);
    this.input = root.querySelector('input');
    this.icon = root.querySelector('.icon');
    this.cap = root.querySelector('t-keycap');
    this.frame = root.querySelector('label');
    // A change does not cross the shadow root on its own.
    this.input.addEventListener('change', () => this.dispatchEvent(new Event('change', { bubbles: true })));
  }

  get value() { return this.input.value; }
  set value(value) { this.input.value = value; }

  focus(options) { this.input.focus(options); }

  attributeChangedCallback(name, _, value) {
    const input = this.input;
    if (name === 'placeholder') input.placeholder = value ?? '';
    else if (name === 'value') input.value = value ?? '';
    else if (name === 'type') input.type = value || 'text';
    else if (name === 'disabled') input.disabled = value != null;
    else if (name === 'readonly') input.readOnly = value != null;
    else if (name === 'label') input.setAttribute('aria-label', value ?? '');
    else if (name === 'icon') {
      this.icon.hidden = !value;
      this.icon.innerHTML = value ? iconSvg(value) : '';
    } else if (name === 'keys') {
      this.cap.hidden = !value;
      if (value) this.cap.setAttribute('keys', value);
      this.frame.classList.toggle('cap', Boolean(value));
    }
  }
}

define('t-field', Field);
