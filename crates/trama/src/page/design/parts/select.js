// SPDX-License-Identifier: GPL-3.0-or-later

// <t-select value="48"><option value="44.1">44.1 kHz</option>…</t-select>:
// a choice among many. A drawn field shows the chosen option and opens a
// menu of them under itself, with a dot of ink on the chosen one. `change`
// fires with the new `value`.

import { define, shade, escape } from './shared.js';
import { iconSvg } from './icon.js';
import './menu.js';

const STYLE = `
:host { display: inline-flex; vertical-align: middle; min-width: 160px; }
:host([disabled]) { opacity: 0.45; pointer-events: none; }
button {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  height: var(--button);
  padding: 0 10px 0 14px;
  border: 0;
  border-radius: var(--radius-round);
  background: transparent;
  box-shadow: inset 0 0 0 1px var(--plan-edge);
  font-family: var(--font-ui);
  font-size: var(--text-body);
  text-align: left;
  cursor: pointer;
  transition: background var(--quick) var(--ease), box-shadow var(--quick) var(--ease);
}
button:hover, button[aria-expanded="true"] { background: var(--plan-hover); box-shadow: inset 0 0 0 1px var(--accent); }
.value { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mark { display: inline-flex; color: var(--mute); }
`;

class Select extends HTMLElement {
  static observedAttributes = ['value', 'disabled', 'label'];

  constructor() {
    super();
    const root = shade(this, STYLE, `<button type="button" part="button" aria-haspopup="listbox" aria-expanded="false"><span class="value"></span><span class="mark">${iconSvg('open', 14)}</span></button><t-menu></t-menu>`, true);
    this.button = root.querySelector('button');
    this.shown = root.querySelector('.value');
    this.menu = root.querySelector('t-menu');
    this.button.addEventListener('click', (event) => this.open(event.detail === 0));
    this.button.addEventListener('keydown', (event) => {
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        this.open(true);
      }
    });
    this.menu.addEventListener('choose', (event) => {
      event.stopPropagation();
      if (event.detail.value === this.value) return;
      this.value = event.detail.value;
      this.dispatchEvent(new Event('change', { bubbles: true }));
    });
    this.menu.addEventListener('close', () => this.button.setAttribute('aria-expanded', 'false'));
    new MutationObserver(() => this.render()).observe(this, { childList: true, subtree: true, characterData: true });
  }

  get value() { return this.getAttribute('value') ?? this.options()[0]?.value ?? ''; }
  set value(value) { this.setAttribute('value', value); }

  options() {
    return [...this.querySelectorAll('option')].map((o) => ({ value: o.value, label: o.textContent.trim(), disabled: o.disabled }));
  }

  open(fromKeyboard) {
    this.menu.items = this.options().map((o) => ({ ...o, chosen: o.value === this.value }));
    this.menu.opener = this.button;
    this.button.setAttribute('aria-expanded', 'true');
    this.menu.openBelow(this.button, fromKeyboard);
  }

  connectedCallback() {
    this.render();
  }

  attributeChangedCallback(name, _, value) {
    if (name === 'label') this.button.setAttribute('aria-label', value ?? '');
    this.button.disabled = this.hasAttribute('disabled');
    this.render();
  }

  render() {
    const chosen = this.options().find((o) => o.value === this.value);
    this.shown.innerHTML = escape(chosen?.label ?? '');
  }
}

define('t-select', Select);
