// SPDX-License-Identifier: GPL-3.0-or-later

// <t-number value="120" min="20" max="300" step="1" unit="BPM">: a sunk
// field with the value in DM Mono and its unit. It changes by typing, then
// Enter or leaving the field (Escape goes back); with − and +; with ↑ ↓;
// and by dragging sideways on the unit, one step every 4 px, ten times
// finer with Shift. `input` fires while it changes and `change` once it
// is set.

import { define, shade } from './shared.js';
import { iconSvg } from './icon.js';

const STYLE = `
:host { display: inline-flex; vertical-align: middle; }
:host([disabled]) { opacity: 0.45; pointer-events: none; }
.well {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  height: var(--button);
  padding: 0 3px;
  border-radius: var(--radius-well);
  background: var(--well);
  box-shadow: var(--well-shadow);
}
input {
  width: var(--digits, 4ch);
  border: 0;
  padding: 0 2px 0 4px;
  background: transparent;
  color: var(--ink);
  font-family: var(--font-mono);
  font-size: var(--text-body);
  font-variant-numeric: tabular-nums;
  text-align: right;
}
input:focus-visible { outline: var(--focus-ring); border-radius: 6px; }
.unit {
  padding: 0 6px 0 2px;
  font-family: var(--font-mono);
  font-size: var(--text-small);
  color: var(--mute);
  cursor: ew-resize;
  user-select: none;
  touch-action: none;
}
.step {
  display: inline-grid;
  place-items: center;
  width: 22px;
  height: 22px;
  padding: 0;
  border: 0;
  border-radius: 50%;
  background: var(--object);
  box-shadow: var(--object-shadow);
  color: var(--mute);
  cursor: pointer;
}
.step:active { background: var(--object-pressed); box-shadow: var(--object-pressed-shadow); transform: translateY(1px); }
`;

class NumberField extends HTMLElement {
  static observedAttributes = ['value', 'min', 'max', 'step', 'unit', 'disabled', 'label'];

  constructor() {
    super();
    const root = shade(this, STYLE, `<span class="well">
      <button class="step" type="button" tabindex="-1" aria-label="Less">${iconSvg('minus', 12)}</button>
      <input inputmode="decimal" part="input"><span class="unit"></span>
      <button class="step" type="button" tabindex="-1" aria-label="More">${iconSvg('plus', 12)}</button></span>`, true);
    this.input = root.querySelector('input');
    this.unit = root.querySelector('.unit');
    const [less, more] = root.querySelectorAll('.step');
    less.addEventListener('click', () => this.nudge(-1, true));
    more.addEventListener('click', () => this.nudge(1, true));
    this.input.addEventListener('keydown', (event) => this.key(event));
    this.input.addEventListener('blur', () => this.commit());
    this.unit.addEventListener('pointerdown', (event) => this.drag(event));
    this.current = 0;
  }

  get value() { return this.current; }
  set value(value) { this.setAttribute('value', value); }

  get min() { return Number(this.getAttribute('min') ?? -Infinity); }
  get max() { return Number(this.getAttribute('max') ?? Infinity); }
  get step() { return Number(this.getAttribute('step')) || 1; }

  focus(options) { this.input.focus(options); }

  attributeChangedCallback(name, _, value) {
    if (name === 'value') this.show(this.clamp(Number(value)));
    else if (name === 'unit') this.unit.textContent = value ?? '';
    else if (name === 'label') this.input.setAttribute('aria-label', value ?? '');
    else if (name === 'disabled') this.input.disabled = value != null;
    if (name === 'max' || name === 'min' || name === 'step') this.show(this.clamp(this.current));
  }

  clamp(value) {
    if (!Number.isFinite(value)) return this.current;
    const stepped = Math.round(value / this.step) * this.step;
    return Math.min(this.max, Math.max(this.min, Number(stepped.toFixed(6))));
  }

  show(value) {
    this.current = value;
    const decimals = (String(this.step).split('.')[1] || '').length;
    this.input.value = value.toFixed(decimals);
    const bounds = [this.min, this.max].filter(Number.isFinite).map((b) => String(Math.trunc(Math.abs(b))).length + (b < 0 ? 1 : 0));
    const whole = bounds.length ? Math.max(...bounds) : 4;
    this.style.setProperty('--digits', `${whole + (decimals ? decimals + 1 : 0) + 1}ch`);
  }

  set(value, done) {
    const next = this.clamp(value);
    const changed = next !== this.current;
    this.show(next);
    if (changed) this.dispatchEvent(new Event('input', { bubbles: true }));
    if (changed && done) this.dispatchEvent(new Event('change', { bubbles: true }));
    return changed;
  }

  nudge(steps, done) {
    this.set(this.current + steps * this.step, done);
  }

  commit() {
    const typed = Number(this.input.value.replace(',', '.').replace('−', '-'));
    if (!this.set(typed, true)) this.show(this.current);
  }

  key(event) {
    if (event.key === 'Enter') this.commit();
    else if (event.key === 'Escape') this.show(this.current);
    else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
      event.preventDefault();
      this.nudge((event.key === 'ArrowUp' ? 1 : -1) * (event.shiftKey ? 10 : 1), true);
    }
  }

  drag(event) {
    const unit = this.unit;
    unit.setPointerCapture(event.pointerId);
    const start = { x: event.clientX, value: this.current };
    const move = (e) => {
      const px = e.shiftKey ? 40 : 4;
      this.set(start.value + Math.round((e.clientX - start.x) / px) * this.step, false);
    };
    const up = () => {
      unit.removeEventListener('pointermove', move);
      if (this.current !== start.value) this.dispatchEvent(new Event('change', { bubbles: true }));
    };
    unit.addEventListener('pointermove', move);
    unit.addEventListener('pointerup', up, { once: true });
    unit.addEventListener('pointercancel', up, { once: true });
  }
}

define('t-number', NumberField);
