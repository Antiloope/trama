// SPDX-License-Identifier: GPL-3.0-or-later

// <t-choices value="b"><option value="a">A</option>…</t-choices>: one
// choice among a few. The chosen one floats over its light.
//
// - look="object" (the default): keys, each with a short line of light in
//   the base below it; the chosen key rises and its light turns on. Keys
//   that do not fit on one line go on to the next. With `label`, the keys
//   sit in a drawn frame named by it, like VIEW.
// - look="drawn": a drawn strip; the chosen part fills and shows a dot.
//
// An option's `data-light` colours its light (record, or a kind of port,
// for a filter of cables); `data-count` shows a count after its text.
// Arrows move the choice, as in a group of radio buttons; `change` fires
// with the new `value`.

import { define, shade, escape, lightColour, OBJECT, DRAWN, LAMP } from './shared.js';

const STYLE = `${OBJECT}${DRAWN}${LAMP}
:host { display: inline-flex; vertical-align: middle; }
:host([disabled]) { opacity: 0.45; pointer-events: none; }
.box { flex: 1 1 auto; min-width: 0; }
.frame {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 8px 8px 9px;
  border-radius: var(--radius-well);
  box-shadow: inset 0 0 0 1px var(--plan-line);
}
.frame-label {
  font-family: var(--font-mono);
  font-size: var(--text-caps);
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: var(--plan-label);
}
.keys { display: flex; flex-wrap: wrap; gap: 6px 4px; }
.key { display: flex; flex-direction: column; gap: 5px; flex: 1 0 auto; max-width: 100%; }
.key button {
  width: 100%;
  height: var(--button);
  padding: 0 6px;
  overflow: hidden;
  text-overflow: ellipsis;
  border-radius: var(--radius-key);
  font-family: var(--font-ui);
  font-size: var(--text-label);
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
}
.key .lamp { margin: 0 25%; }
.strip { display: inline-flex; border-radius: var(--radius-round); box-shadow: inset 0 0 0 1px var(--plan-edge); overflow: hidden; }
.strip button {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: var(--button);
  padding: 0 12px;
  border-radius: 0;
  box-shadow: none;
  cursor: pointer;
}
.strip button + button { box-shadow: inset 1px 0 0 var(--plan-line); }
.strip button:hover { box-shadow: none; }
.strip button + button:hover { box-shadow: inset 1px 0 0 var(--plan-line); }
.count { font-family: var(--font-mono); font-size: var(--text-caps); color: var(--mute); }
`;

class Choices extends HTMLElement {
  static observedAttributes = ['value', 'look', 'label', 'disabled'];

  constructor() {
    super();
    this.root = shade(this, STYLE, '<div class="box"></div>');
    this.box = this.root.querySelector('.box');
    this.box.addEventListener('click', (event) => {
      const button = event.target.closest('button');
      if (button) this.choose(button.dataset.value, false);
    });
    this.box.addEventListener('keydown', (event) => this.move(event));
    new MutationObserver(() => this.render()).observe(this, { childList: true, subtree: true, characterData: true, attributes: true });
  }

  get value() { return this.getAttribute('value') ?? this.options()[0]?.value ?? ''; }
  set value(value) { this.setAttribute('value', value); }

  options() {
    return [...this.querySelectorAll('option')].map((o) => ({
      value: o.value,
      text: o.textContent.trim(),
      light: o.dataset.light,
      count: o.dataset.count,
      disabled: o.disabled,
    }));
  }

  choose(value, focus) {
    if (value === this.value) return;
    this.value = value;
    this.dispatchEvent(new Event('change', { bubbles: true }));
    if (focus) this.root.querySelector(`button[data-value="${CSS.escape(value)}"]`)?.focus();
  }

  move(event) {
    const steps = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };
    const options = this.options().filter((o) => !o.disabled);
    let index = options.findIndex((o) => o.value === this.value);
    if (event.key in steps) index = (index + steps[event.key] + options.length) % options.length;
    else if (event.key === 'Home') index = 0;
    else if (event.key === 'End') index = options.length - 1;
    else return;
    event.preventDefault();
    this.choose(options[index].value, true);
  }

  attributeChangedCallback() {
    this.render();
  }

  connectedCallback() {
    this.render();
  }

  render() {
    const drawn = this.getAttribute('look') === 'drawn';
    const label = this.getAttribute('label');
    const value = this.value;
    const button = (o, cls) => {
      const chosen = o.value === value;
      return `<button type="button" role="radio" class="${cls}${chosen ? ' on' : ''}" data-value="${escape(o.value)}"
        aria-checked="${chosen}" tabindex="${chosen ? 0 : -1}"${o.disabled ? ' disabled' : ''}>${escape(o.text)}${o.count != null ? ` <span class="count">${escape(o.count)}</span>` : ''}</button>`;
    };
    const options = this.options();
    let html;
    if (drawn) {
      html = `<div class="strip" role="radiogroup">${options.map((o) => button(o, 'drawn')).join('')}</div>`;
    } else {
      const keys = options.map((o) => `<span class="key">${button(o, 'object')}<span class="lamp${o.value === value ? ' lit' : ''}" style="--lamp: ${lightColour(o.light)}"></span></span>`).join('');
      html = `<div class="keys" role="radiogroup">${keys}</div>`;
      if (label) html = `<div class="frame"><span class="frame-label">${escape(label)}</span>${html}</div>`;
    }
    const focused = this.root.activeElement != null;
    this.box.innerHTML = html;
    const group = this.box.querySelector('[role="radiogroup"]');
    group.setAttribute('aria-label', label || this.getAttribute('aria-label') || '');
    if (focused) this.root.querySelector('button[tabindex="0"]')?.focus();
  }
}

define('t-choices', Choices);
