// SPDX-License-Identifier: GPL-3.0-or-later

// <t-row jacks="in:audio in:control out:audio" count="2">bass</t-row>: a
// thin row of a drawn list. It shows the colours of its jacks (hollow for
// inputs, filled for outputs), its name, and how many of it there are, or
// a piece of gear's `state`: new, placed or missing.
//
// A row is drawn until it is touched: on hover, and while `selected`, it
// rises from the panel and the light at its left edge turns on.

import { define, shade, escape, KINDS } from './shared.js';

const STYLE = `
:host {
  display: flex;
  align-items: center;
  gap: 10px;
  height: var(--row);
  padding: 0 10px 0 14px;
  position: relative;
  border-radius: var(--radius-key);
  color: var(--ink);
  font-family: var(--font-ui);
  font-size: var(--text-body);
  cursor: grab;
  transition: background var(--quick) var(--ease), box-shadow var(--quick) var(--ease), transform var(--quick) var(--ease);
}
:host(:hover), :host([selected]) {
  background: var(--object);
  box-shadow: var(--object-shadow);
  transform: translateY(-1px);
}
:host(:focus-visible) { outline: var(--focus-ring); }
.edge {
  position: absolute;
  left: 4px;
  top: 8px;
  bottom: 8px;
  width: 3px;
  border-radius: 2px;
  background: transparent;
  transition: background var(--quick) var(--ease), box-shadow var(--quick) var(--ease);
}
:host(:hover) .edge, :host([selected]) .edge { background: var(--lit); box-shadow: 0 0 6px var(--lit); }
.jacks { display: inline-flex; gap: 3px; flex: none; }
.jack { width: 7px; height: 7px; border-radius: 50%; }
.jack.in { box-shadow: inset 0 0 0 1.5px var(--kind); }
.jack.out { background: var(--kind); }
.name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.side { font-family: var(--font-mono); font-size: var(--text-caps); letter-spacing: 0.04em; color: var(--mute); }
.side.new { color: var(--accent); }
.side.missing { color: var(--error); }
`;

class Row extends HTMLElement {
  static observedAttributes = ['jacks', 'count', 'state'];

  constructor() {
    super();
    const root = shade(this, STYLE, '<span class="edge"></span><span class="jacks" aria-hidden="true"></span><span class="name"><slot></slot></span><span class="side"></span>');
    this.jacks = root.querySelector('.jacks');
    this.side = root.querySelector('.side');
  }

  connectedCallback() {
    if (!this.hasAttribute('tabindex')) this.tabIndex = 0;
  }

  attributeChangedCallback() {
    const jacks = (this.getAttribute('jacks') || '').split(/\s+/).filter(Boolean).map((j) => j.split(':'));
    this.jacks.innerHTML = jacks
      .filter(([, kind]) => KINDS.includes(kind))
      .map(([dir, kind]) => `<span class="jack ${dir === 'out' ? 'out' : 'in'}" style="--kind: var(--${kind})"></span>`)
      .join('');
    const state = this.getAttribute('state');
    this.side.className = `side${state ? ` ${state}` : ''}`;
    this.side.innerHTML = escape(state || this.getAttribute('count') || '');
  }
}

define('t-row', Row);
