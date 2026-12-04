// SPDX-License-Identifier: GPL-3.0-or-later

// <t-fader label="level" min="-60" max="6" value="0" unit="dB">: a raised
// neutral cap on a sunk slot, beside a ladder of 14 lights that lights up
// to the value, like a meter. A level in dB puts 0 dB at 85 % of the
// travel, as on a mixing desk. How it moves is in value.js.

import { define } from './shared.js';
import { ValueControl, VALUE_STYLE } from './value.js';

const LIGHTS = 14;
const TRAVEL = 112;
const UNITY = 0.85;

const STYLE = `${VALUE_STYLE}
.body { display: flex; gap: 8px; align-items: stretch; height: ${TRAVEL + 14}px; padding: 7px 0; }
.ladder { display: flex; flex-direction: column-reverse; justify-content: space-between; width: 6px; }
.light { width: 6px; height: 4px; border-radius: 1px; background: var(--unlit); transition: background var(--quick) var(--ease), box-shadow var(--quick) var(--ease); }
.light.lit { background: var(--colour); box-shadow: 0 0 4px var(--colour); }
.slot { position: relative; width: 30px; }
.slot::before {
  content: "";
  position: absolute;
  left: 12px;
  top: -4px;
  bottom: -4px;
  width: 6px;
  border-radius: 3px;
  background: var(--well);
  box-shadow: var(--well-shadow);
}
.unity { position: absolute; left: 22px; width: 8px; height: 1px; background: var(--plan-line); }
.cap {
  position: absolute;
  left: 0;
  width: 30px;
  height: 14px;
  margin-bottom: -7px;
  border-radius: 5px;
  background: var(--object);
  box-shadow: var(--object-shadow);
  transition: box-shadow var(--quick) var(--ease), transform var(--quick) var(--ease);
}
.cap::after { content: ""; position: absolute; left: 5px; right: 5px; top: 6px; height: 2px; border-radius: 1px; background: var(--unlit); }
:host([moving]) .cap { box-shadow: var(--object-on-shadow); transform: translateY(-2px); }
`;

const HTML = `<span class="bubble" aria-hidden="true"></span>
<span class="body"><span class="ladder">${Array.from({ length: LIGHTS }, () => '<span class="light"></span>').join('')}</span>
<span class="slot"><span class="unity" hidden></span><span class="cap"></span></span></span>
<span class="name"></span><span class="value"></span><span class="source"></span>`;

class Fader extends ValueControl {
  constructor() {
    super(STYLE, HTML);
    const $ = (s) => this.root.querySelector(s);
    this.lights = [...this.root.querySelectorAll('.light')];
    this.cap = $('.cap');
    this.unity = $('.unity');
    this.parts = { bubble: $('.bubble'), name: $('.name'), value: $('.value'), source: $('.source') };
  }

  get decibels() { return this.unit === 'dB' && this.min < 0 && this.max >= 0; }

  position(value = this.current) {
    if (!this.decibels) return super.position(value);
    if (value <= 0) return (UNITY * (value - this.min)) / -this.min;
    return this.max === 0 ? 1 : UNITY + ((1 - UNITY) * value) / this.max;
  }

  valueAt(position) {
    if (!this.decibels) return super.valueAt(position);
    const p = Math.min(1, Math.max(0, position));
    if (p <= UNITY) return this.min + (p / UNITY) * -this.min;
    return ((p - UNITY) / (1 - UNITY)) * this.max;
  }

  draw() {
    if (!this.lights) return;
    const p = this.position();
    const lit = this.disabled ? 0 : Math.round(p * LIGHTS);
    const colour = this.lightColour();
    this.lights.forEach((light, i) => {
      light.classList.toggle('lit', i < lit);
      light.style.setProperty('--colour', colour);
    });
    this.cap.style.bottom = `${p * TRAVEL}px`;
    this.unity.hidden = !this.decibels;
    this.unity.style.bottom = `${UNITY * TRAVEL}px`;
    const text = this.format();
    this.parts.value.textContent = text;
    this.parts.bubble.textContent = text;
    this.parts.name.textContent = this.getAttribute('label') ?? '';
    this.parts.source.textContent = this.getAttribute('source') ?? '';
  }
}

define('t-fader', Fader);
