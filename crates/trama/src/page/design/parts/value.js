// SPDX-License-Identifier: GPL-3.0-or-later

// What the knob and the fader share: a value on a span, how a hand moves
// it, and how it is written.
//
// Attributes: `min`, `max`, `value`, `default` (where a double click or
// Delete takes it back), `unit` (dB, Hz, %, pan, or any other word),
// `curve` ("exponential" spreads a span such as 20 Hz to 20 kHz along a
// curve), `label` (its name), `disabled`, and `source` with `kind` when a
// cable moves it.
//
// - Mouse: drag up or down, 200 px for the whole travel; Shift for ten
//   times finer; the wheel moves one step (1/50 of the travel) per notch;
//   a double click goes back to the default.
// - Touch: the same drag, finer the further the finger moves sideways.
// - Keyboard: arrows move a step, Shift + arrow a fine step, Page Up and
//   Page Down a tenth, Home and End go to the ends, Delete to the default.
//
// While a hand holds it, the hand wins: a value set from outside waits and
// is taken when the hand lets go. `input` fires while it moves and
// `change` once it stops.

import { shade } from './shared.js';

const TRAVEL_PX = 200;
const STEP = 1 / 50;
const FINE = 1 / 500;

export class ValueControl extends HTMLElement {
  static observedAttributes = ['min', 'max', 'value', 'default', 'unit', 'curve', 'label', 'disabled', 'source', 'kind'];

  constructor(style, html) {
    super();
    this.root = shade(this, style, html);
    this.current = 0;
    this.held = false;
    this.waiting = null;
    this.addEventListener('pointerdown', (event) => this.grab(event));
    this.addEventListener('dblclick', () => this.set(this.defaultValue, true));
    this.addEventListener('keydown', (event) => this.key(event));
    this.addEventListener('wheel', (event) => this.wheel(event), { passive: false });
  }

  connectedCallback() {
    if (!this.hasAttribute('tabindex')) this.tabIndex = 0;
    this.setAttribute('role', 'slider');
    this.update();
  }

  attributeChangedCallback(name, _, value) {
    // Attributes come in any order, so the value asked for is kept apart
    // and fitted again when the span changes.
    if (name === 'value') {
      this.asked = Number(value);
      if (this.held) this.waiting = this.clamp(this.asked);
      else this.current = this.clamp(this.asked);
    }
    if (name === 'min' || name === 'max') this.current = this.clamp(this.asked ?? this.current);
    if (name === 'disabled') this.tabIndex = value == null ? 0 : -1;
    this.update();
  }

  get min() { return Number(this.getAttribute('min') ?? 0); }
  get max() { return Number(this.getAttribute('max') ?? 1); }
  get unit() { return this.getAttribute('unit') ?? ''; }
  get defaultValue() { return this.clamp(Number(this.getAttribute('default') ?? this.min)); }
  get value() { return this.current; }
  set value(value) { this.setAttribute('value', value); }
  get disabled() { return this.hasAttribute('disabled'); }
  // A span that crosses zero, such as pan, lights from the centre.
  get fromCentre() { return this.min < 0 && this.max > 0 && this.unit !== 'dB'; }
  get exponential() { return this.getAttribute('curve') === 'exponential' && this.min > 0; }

  clamp(value) {
    if (!Number.isFinite(value)) return this.current;
    return Math.min(this.max, Math.max(this.min, value));
  }

  // Where `value` sits along the travel, from 0 to 1.
  position(value = this.current) {
    const { min, max } = this;
    if (max === min) return 0;
    if (this.exponential) return Math.log(value / min) / Math.log(max / min);
    return (value - min) / (max - min);
  }

  // The value at `position` along the travel.
  valueAt(position) {
    const p = Math.min(1, Math.max(0, position));
    const { min, max } = this;
    if (this.exponential) return min * (max / min) ** p;
    return min + p * (max - min);
  }

  set(value, done) {
    const next = this.clamp(value);
    if (next !== this.current) {
      this.current = next;
      this.asked = next;
      this.update();
      this.dispatchEvent(new Event('input', { bubbles: true }));
    }
    if (done) this.dispatchEvent(new Event('change', { bubbles: true }));
  }

  moveBy(travel, done) {
    this.set(this.valueAt(this.position() + travel), done);
  }

  grab(event) {
    if (this.disabled || event.button > 0) return;
    event.preventDefault();
    this.focus({ preventScroll: true });
    this.setPointerCapture(event.pointerId);
    this.held = true;
    this.toggleAttribute('moving', true);
    const start = { x: event.clientX, y: event.clientY, position: this.position(), changed: false };
    const move = (e) => {
      let scale = e.shiftKey ? 10 : 1;
      // On touch, the further the finger moves sideways, the finer.
      if (e.pointerType === 'touch') scale *= 1 + Math.abs(e.clientX - start.x) / 50;
      const travel = (start.y - e.clientY) / TRAVEL_PX / scale;
      start.changed = true;
      this.set(this.valueAt(start.position + travel), false);
    };
    const up = () => {
      this.removeEventListener('pointermove', move);
      this.removeEventListener('pointerup', up);
      this.removeEventListener('pointercancel', up);
      this.held = false;
      this.removeAttribute('moving');
      if (start.changed) this.dispatchEvent(new Event('change', { bubbles: true }));
      if (this.waiting != null) {
        this.current = this.waiting;
        this.waiting = null;
      }
      this.update();
    };
    this.addEventListener('pointermove', move);
    this.addEventListener('pointerup', up);
    this.addEventListener('pointercancel', up);
    this.update();
  }

  key(event) {
    if (this.disabled) return;
    const fine = event.shiftKey ? FINE : STEP;
    const moves = { ArrowUp: fine, ArrowRight: fine, ArrowDown: -fine, ArrowLeft: -fine, PageUp: 0.1, PageDown: -0.1 };
    if (event.key in moves) this.moveBy(moves[event.key], true);
    else if (event.key === 'Home') this.set(this.min, true);
    else if (event.key === 'End') this.set(this.max, true);
    else if (event.key === 'Delete' || event.key === 'Backspace') this.set(this.defaultValue, true);
    else return;
    event.preventDefault();
  }

  wheel(event) {
    if (this.disabled || event.deltaY === 0) return;
    event.preventDefault();
    this.moveBy(event.deltaY < 0 ? STEP : -STEP, true);
  }

  // The value written with its unit: 1.45 kHz, −2.4 dB, L 30, C, 40 %.
  format(value = this.current) {
    const unit = this.unit;
    const minus = (text) => text.replace('-', '−');
    if (unit === 'Hz') return value >= 1000 ? `${(value / 1000).toFixed(2)} kHz` : `${value.toFixed(value < 100 ? 1 : 0)} Hz`;
    if (unit === 'dB') return value <= this.min && this.min <= -60 ? '−∞ dB' : `${minus(value.toFixed(1))} dB`;
    if (unit === '%') return `${Math.round(value)} %`;
    if (unit === 'pan') {
      const amount = Math.round((Math.abs(value) / Math.max(-this.min, this.max)) * 100);
      return amount === 0 ? 'C' : `${value < 0 ? 'L' : 'R'} ${amount}`;
    }
    const digits = Math.abs(this.max - this.min) <= 10 ? 2 : 0;
    return `${minus(value.toFixed(digits))}${unit ? ` ${unit}` : ''}`;
  }

  // An end of the span, written short enough to sit under a knob: 20,
  // 20k, −24, L.
  formatEnd(value) {
    const unit = this.unit;
    if (unit === 'pan') return value < 0 ? 'L' : value > 0 ? 'R' : 'C';
    if (unit === 'dB' && value <= -60) return '−∞';
    const thousands = Math.abs(value) >= 1000;
    const shown = thousands ? value / 1000 : value;
    const text = Number.isInteger(shown) ? String(shown) : shown.toFixed(1);
    return text.replace('-', '−') + (thousands ? 'k' : '');
  }

  // The colour its lights take: the accent, or the cable's kind while a
  // cable moves it and no hand holds it.
  lightColour() {
    const kind = this.getAttribute('kind');
    return this.getAttribute('source') && kind && !this.held ? `var(--${kind})` : 'var(--lit)';
  }

  update() {
    this.setAttribute('aria-valuemin', String(this.min));
    this.setAttribute('aria-valuemax', String(this.max));
    this.setAttribute('aria-valuenow', String(this.current));
    this.setAttribute('aria-valuetext', this.format());
    if (this.getAttribute('label')) this.setAttribute('aria-label', this.getAttribute('label'));
    if (this.disabled) this.setAttribute('aria-disabled', 'true');
    else this.removeAttribute('aria-disabled');
    this.draw();
  }

  draw() {}
}

// Styles the knob and the fader share: the name, the value, the source of
// a cable and the bubble shown while a hand moves it.
export const VALUE_STYLE = `
:host { display: inline-flex; flex-direction: column; align-items: center; gap: 4px; position: relative; touch-action: none; user-select: none; cursor: ns-resize; }
:host([disabled]) { opacity: 0.45; cursor: default; }
:host(:focus-visible) { outline: none; }
:host(:focus-visible) .cap { outline: var(--focus-ring); }
.name { font-size: var(--text-label); font-weight: 500; color: var(--mute); font-family: var(--font-ui); }
.value { font-family: var(--font-mono); font-size: var(--text-small); font-variant-numeric: tabular-nums; color: var(--ink); }
.source { font-family: var(--font-mono); font-size: var(--text-caps); color: var(--mute); }
.source:empty { display: none; }
.ends { display: flex; justify-content: space-between; width: 100%; font-family: var(--font-mono); font-size: 9.5px; color: var(--mute); }
.bubble {
  position: absolute;
  left: 50%;
  bottom: calc(100% + 6px);
  transform: translate(-50%, 4px);
  padding: 4px 10px;
  border-radius: var(--radius-round);
  background: var(--frost);
  box-shadow: inset 0 0 0 1px var(--plan-edge), var(--float-shadow);
  font-family: var(--font-mono);
  font-size: var(--text-heading);
  font-weight: 500;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
  opacity: 0;
  pointer-events: none;
  transition: opacity var(--quick) var(--ease), transform var(--quick) var(--ease);
}
:host([moving]) .bubble { opacity: 1; transform: translate(-50%, 0); }
`;
