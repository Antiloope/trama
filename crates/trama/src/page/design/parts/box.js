// SPDX-License-Identifier: GPL-3.0-or-later

// <t-box name="bass" kind="synth">…<t-jack slot="jacks" …></t-jack></t-box>:
// the front of a module or a device. From top to bottom:
//
// - the head: the name in Carlito, the kind in small capitals, and a light
//   at the top right (`light`: live, off or missing);
// - the middle (the default slot): what the box does, shown;
// - a sunk strip with every jack (slot="jacks"): inputs on the left and
//   outputs on the right (dir="out"), with a line between them. The box
//   grows sideways to fit them.
//
// `device` keeps the light on, unless `light` is missing. `missing` is a
// device in the project but not plugged in: the box fades, its light turns
// red, and its middle says so. `selected` raises the box 4 px and lights the floor under it;
// `held`, while it is dragged, raises it further.

import { define, shade, escape } from './shared.js';
import { iconSvg } from './icon.js';
import './light.js';

const STYLE = `
:host {
  display: inline-flex;
  flex-direction: column;
  position: relative;
  min-width: 170px;
  border-radius: var(--radius-box);
  background: var(--box);
  box-shadow: var(--box-shadow);
  color: var(--ink);
  font-family: var(--font-ui);
  transition: transform var(--quick) var(--ease), box-shadow var(--quick) var(--ease);
}
:host([selected]) { transform: translateY(-4px); box-shadow: var(--box-up-shadow); }
:host(:focus-visible) { outline: var(--focus-ring); }
:host([held]) { transform: translateY(-6px); box-shadow: var(--box-up-shadow); cursor: grabbing; }
.floor {
  position: absolute;
  left: 24px;
  right: 24px;
  bottom: -14px;
  height: 3px;
  border-radius: 2px;
  background: var(--lit);
  box-shadow: 0 0 10px var(--lit);
  opacity: 0;
  transition: opacity var(--quick) var(--ease);
}
:host([selected]) .floor { opacity: 1; }
.head { position: relative; display: flex; flex-direction: column; justify-content: center; height: 52px; padding: 0 34px 0 16px; cursor: pointer; }
.name { font-family: var(--font-name); font-size: var(--text-box-name); line-height: 1; white-space: nowrap; }
.kind { font-size: 10px; font-weight: 600; letter-spacing: 0.08em; text-transform: uppercase; color: var(--mute); white-space: nowrap; }
t-light { position: absolute; right: 14px; top: 16px; }
.middle { display: flex; justify-content: center; align-items: center; min-height: 36px; padding: 4px 16px 10px; }
.missing { display: none; align-items: center; justify-content: center; gap: 8px; min-height: 36px; padding: 4px 16px 10px; font-size: var(--text-small); }
:host([missing]) .middle { display: none; }
:host([missing]) .missing { display: flex; }
:host([missing]) .head, :host([missing]) .strip { opacity: 0.55; }
.strip {
  display: flex;
  align-items: flex-start;
  min-height: 54px;
  padding: 8px 4px 6px;
  border-radius: 0 0 var(--radius-box) var(--radius-box);
  background: var(--well);
  box-shadow: var(--well-shadow);
}
.between { flex: 1 0 4px; align-self: stretch; display: flex; justify-content: center; order: 1; }
.between::before { content: ""; width: 1px; margin: 2px 0 6px; background: var(--line); }
.between.alone::before { display: none; }
::slotted([dir="out"]) { order: 2; }
`;

class Box extends HTMLElement {
  static observedAttributes = ['name', 'kind', 'light', 'device', 'missing'];

  constructor() {
    super();
    const root = shade(this, STYLE, `<span class="floor" aria-hidden="true"></span>
      <div class="head" part="head"><span class="name" part="name"></span><span class="kind"></span><t-light></t-light></div>
      <div class="middle" part="middle"><slot></slot></div>
      <div class="missing">${iconSvg('error', 14)}<span>not connected</span></div>
      <div class="strip" part="strip"><slot name="jacks"></slot><span class="between"></span></div>`);
    this.nameText = root.querySelector('.name');
    this.kindText = root.querySelector('.kind');
    this.light = root.querySelector('t-light');
    this.between = root.querySelector('.between');
    const jacks = root.querySelector('slot[name="jacks"]');
    jacks.addEventListener('slotchange', () => {
      const dirs = jacks.assignedElements().map((j) => j.getAttribute('dir') === 'out');
      this.between.classList.toggle('alone', !(dirs.includes(true) && dirs.includes(false)));
    });
  }

  attributeChangedCallback() {
    this.nameText.innerHTML = escape(this.getAttribute('name'));
    this.kindText.innerHTML = escape(this.getAttribute('kind'));
    const missing = this.hasAttribute('missing');
    const light = this.getAttribute('light');
    const state = missing || light === 'missing' ? 'missing' : this.hasAttribute('device') ? 'live' : light || 'live';
    this.light.setAttribute('state', state);
    this.light.toggleAttribute('pulse', false);
    if (!this.hasAttribute('role')) this.setAttribute('role', 'group');
    this.setAttribute('aria-label', `${this.getAttribute('name') ?? ''}, ${this.getAttribute('kind') ?? ''}${missing ? ', not connected' : ''}`);
  }
}

define('t-box', Box);
