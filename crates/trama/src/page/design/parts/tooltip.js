// SPDX-License-Identifier: GPL-3.0-or-later

// <t-tooltip text="Settings" keys="mod+,"><t-button …></t-button></t-tooltip>:
// a small drawn label with a name and its shortcut, shown after the
// pointer rests on what it wraps for half a second, or while it has the
// keyboard's focus. Escape hides it. `side` is top (the default), bottom,
// left or right.

import { define, shade, escape } from './shared.js';
import './keycap.js';

const STYLE = `
:host { display: inline-flex; vertical-align: middle; }
.tip {
  position: fixed;
  inset: auto;
  margin: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 26px;
  padding: 0 4px 0 10px;
  border: 0;
  border-radius: var(--radius-round);
  background: var(--frost);
  -webkit-backdrop-filter: blur(var(--frost-blur));
  backdrop-filter: blur(var(--frost-blur));
  box-shadow: inset 0 0 0 1px var(--plan-edge);
  color: var(--ink);
  font-family: var(--font-ui);
  font-size: var(--text-small);
  white-space: nowrap;
  pointer-events: none;
  opacity: 0;
  transition: opacity var(--quick) var(--ease);
}
.tip:not(:popover-open) { display: none; }
.tip.plain { padding-right: 10px; }
.tip.shown { opacity: 1; }
`;

const DELAY = 500;
const GAP = 8;

// A focus shows the tooltip only when it came from the keyboard.
let keyboard = false;
addEventListener('keydown', () => { keyboard = true; }, true);
addEventListener('pointerdown', () => { keyboard = false; }, true);

class Tooltip extends HTMLElement {
  static observedAttributes = ['text', 'keys'];

  constructor() {
    super();
    const root = shade(this, STYLE, '<slot></slot><div class="tip" role="tooltip" popover="manual"></div>');
    this.tip = root.querySelector('.tip');
    this.addEventListener('pointerenter', () => { this.timer = setTimeout(() => this.show(), DELAY); });
    this.addEventListener('pointerleave', () => this.hide());
    this.addEventListener('pointerdown', () => this.hide());
    this.addEventListener('focusin', () => { if (keyboard) this.show(); });
    this.addEventListener('focusout', () => this.hide());
    this.addEventListener('keydown', (event) => { if (event.key === 'Escape') this.hide(); });
  }

  attributeChangedCallback() {
    const keys = this.getAttribute('keys');
    this.tip.innerHTML = escape(this.getAttribute('text')) + (keys ? `<t-keycap keys="${escape(keys)}"></t-keycap>` : '');
    this.tip.classList.toggle('plain', !keys);
    const target = this.firstElementChild;
    if (target && !target.hasAttribute('aria-description')) target.setAttribute('aria-description', this.getAttribute('text') ?? '');
  }

  show() {
    clearTimeout(this.timer);
    if (!this.isConnected || !this.getAttribute('text')) return;
    if (!this.tip.matches(':popover-open')) this.tip.showPopover();
    const around = this.getBoundingClientRect();
    const tip = this.tip.getBoundingClientRect();
    const side = this.getAttribute('side') || 'top';
    let x = around.left + around.width / 2 - tip.width / 2;
    let y = around.top - tip.height - GAP;
    if (side === 'bottom') y = around.bottom + GAP;
    if (side === 'left' || side === 'right') {
      y = around.top + around.height / 2 - tip.height / 2;
      x = side === 'left' ? around.left - tip.width - GAP : around.right + GAP;
    }
    x = Math.max(4, Math.min(innerWidth - tip.width - 4, x));
    y = Math.max(4, Math.min(innerHeight - tip.height - 4, y));
    this.tip.style.left = `${x}px`;
    this.tip.style.top = `${y}px`;
    this.tip.classList.add('shown');
  }

  hide() {
    clearTimeout(this.timer);
    this.tip.classList.remove('shown');
    if (this.tip.matches(':popover-open')) this.tip.hidePopover();
  }
}

define('t-tooltip', Tooltip);
