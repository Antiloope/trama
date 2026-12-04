// SPDX-License-Identifier: GPL-3.0-or-later

// <t-button>: the two kinds of button, both round, 28 px or 34 px high.
//
// - look="object" (the default) is raised and sinks when pressed;
//   look="primary" is the one object lit in the accent, for the action a
//   dialog or a problem is for.
// - look="drawn" is a 1 px line of ink with DM Mono capitals; with
//   `danger` the line is red.
//
// `toggle` makes a click flip `on` and fire `change`: an object rises over
// its light, a drawn button fills and shows a dot. `momentary` lights the
// object's light only while it is held, like Tap. `light` colours that
// light: the accent, record, or a kind of port. `icon` puts an icon before
// the text; `size="large"` is 34 px.

import { define, shade, lightColour, OBJECT, DRAWN, LAMP } from './shared.js';
import { iconSvg } from './icon.js';

const STYLE = `${OBJECT}${DRAWN}${LAMP}
:host { display: inline-flex; flex-direction: column; align-items: stretch; gap: 5px; vertical-align: middle; }
:host([disabled]) { opacity: 0.45; pointer-events: none; }
button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: var(--button);
  min-width: var(--button);
  padding: 0 14px;
  border-radius: var(--radius-round);
  font-family: var(--font-ui);
  font-size: var(--text-body);
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
}
.icon { display: inline-flex; }
:host([size="large"]) button { height: var(--button-large); min-width: var(--button-large); padding: 0 18px; }
button.bare { padding: 0; }
button.drawn { font-weight: 400; }
button.primary {
  background: var(--accent);
  color: var(--on-accent);
  box-shadow: var(--primary-shadow);
  font-weight: 600;
  border: 0;
  transition: transform var(--quick) var(--ease), filter var(--quick) var(--ease);
}
button.primary:active { transform: translateY(1px); filter: brightness(0.94); }
.lamp { margin: 0 30%; }
`;

class Button extends HTMLElement {
  static observedAttributes = ['look', 'on', 'danger', 'disabled', 'toggle', 'momentary', 'light', 'icon', 'label'];

  constructor() {
    super();
    const root = shade(this, STYLE, '<button type="button" part="button"><span class="icon" hidden></span><slot></slot></button><span class="lamp" hidden></span>', true);
    this.button = root.querySelector('button');
    this.iconSlot = root.querySelector('.icon');
    this.lamp = root.querySelector('.lamp');
    this.slotted = root.querySelector('slot');
    this.button.addEventListener('click', () => {
      if (this.hasAttribute('toggle')) {
        this.toggleAttribute('on');
        this.dispatchEvent(new Event('change', { bubbles: true }));
      }
    });
    const hold = (held) => {
      if (this.hasAttribute('momentary')) this.lamp.classList.toggle('lit', held);
    };
    this.button.addEventListener('pointerdown', () => hold(true));
    for (const end of ['pointerup', 'pointerleave', 'pointercancel']) this.button.addEventListener(end, () => hold(false));
    this.button.addEventListener('keydown', (event) => { if (event.key === ' ' || event.key === 'Enter') hold(true); });
    this.button.addEventListener('keyup', () => hold(false));
    this.slotted.addEventListener('slotchange', () => this.render());
  }

  get on() { return this.hasAttribute('on'); }
  set on(value) { this.toggleAttribute('on', Boolean(value)); }

  attributeChangedCallback() {
    this.render();
  }

  render() {
    const look = this.getAttribute('look') || 'object';
    const on = this.hasAttribute('on');
    const b = this.button;
    b.className = look === 'drawn' ? 'drawn' : look === 'primary' ? 'primary' : 'object';
    if (look === 'drawn' && this.hasAttribute('danger')) b.classList.add('danger');
    if (on && look !== 'primary') b.classList.add('on');
    b.disabled = this.hasAttribute('disabled');
    if (this.hasAttribute('toggle')) b.setAttribute('aria-pressed', String(on));
    else b.removeAttribute('aria-pressed');
    const label = this.getAttribute('label');
    if (label) b.setAttribute('aria-label', label);
    else b.removeAttribute('aria-label');

    const icon = this.getAttribute('icon');
    this.iconSlot.hidden = !icon;
    this.iconSlot.innerHTML = icon ? iconSvg(icon) : '';
    const hasText = this.slotted.assignedNodes().some((n) => n.textContent.trim());
    b.classList.toggle('bare', Boolean(icon) && !hasText);

    const withLamp = look === 'object' && (this.hasAttribute('toggle') || this.hasAttribute('momentary') || this.hasAttribute('light'));
    this.lamp.hidden = !withLamp;
    this.lamp.style.setProperty('--lamp', lightColour(this.getAttribute('light')));
    if (!this.hasAttribute('momentary')) this.lamp.classList.toggle('lit', on);
  }
}

define('t-button', Button);
