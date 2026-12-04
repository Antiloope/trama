// SPDX-License-Identifier: GPL-3.0-or-later

// <t-knob label="cutoff" min="20" max="20000" value="1450" unit="Hz"
// curve="exponential">: a raised cap inside a ring of 21 lights, like a
// hardware encoder. The lights run from the start of the span to the
// value, or from the centre for a span that crosses zero, such as pan; a
// curved span spreads them along its curve. Under it: the ends of the
// span, the name, and the value with its unit. How it moves is in
// value.js.

import { define } from './shared.js';
import { ValueControl, VALUE_STYLE } from './value.js';

const LIGHTS = 21;
const SWEEP = 270;
const SIZE = 64;
const RADIUS = 27;

const STYLE = `${VALUE_STYLE}
.ring { position: relative; width: ${SIZE}px; height: ${SIZE}px; }
.light {
  position: absolute;
  width: 4px;
  height: 4px;
  margin: -2px 0 0 -2px;
  border-radius: 50%;
  background: var(--unlit);
  transition: background var(--quick) var(--ease), box-shadow var(--quick) var(--ease);
}
.light.lit { background: var(--colour); box-shadow: 0 0 5px var(--colour); }
.cap {
  position: absolute;
  left: 50%;
  top: 50%;
  width: 38px;
  height: 38px;
  margin: -19px 0 0 -19px;
  border-radius: 50%;
  background: var(--object);
  box-shadow: var(--object-shadow);
  transition: box-shadow var(--quick) var(--ease), transform var(--quick) var(--ease);
}
:host([moving]) .cap { box-shadow: var(--object-on-shadow); transform: translateY(-1px); }
.pointer {
  position: absolute;
  left: 50%;
  top: 4px;
  width: 2px;
  height: 9px;
  margin-left: -1px;
  border-radius: 1px;
  background: var(--ink);
}
.ends { width: ${SIZE - 4}px; margin-top: -10px; }
`;

const HTML = `<span class="bubble" aria-hidden="true"></span>
<span class="ring">${Array.from({ length: LIGHTS }, () => '<span class="light"></span>').join('')}<span class="cap"><span class="pointer"></span></span></span>
<span class="ends" aria-hidden="true"><span class="from"></span><span class="to"></span></span>
<span class="name"></span><span class="value"></span><span class="source"></span>`;

class Knob extends ValueControl {
  constructor() {
    super(STYLE, HTML);
    const $ = (s) => this.root.querySelector(s);
    this.lights = [...this.root.querySelectorAll('.light')];
    this.cap = $('.cap');
    this.parts = { bubble: $('.bubble'), from: $('.from'), to: $('.to'), name: $('.name'), value: $('.value'), source: $('.source') };
    this.lights.forEach((light, i) => {
      const angle = ((-SWEEP / 2 + (SWEEP * i) / (LIGHTS - 1)) * Math.PI) / 180;
      light.style.left = `${SIZE / 2 + RADIUS * Math.sin(angle)}px`;
      light.style.top = `${SIZE / 2 - RADIUS * Math.cos(angle)}px`;
    });
  }

  draw() {
    if (!this.lights) return;
    const p = this.position();
    const [low, high] = this.fromCentre ? [Math.min(p, 0.5), Math.max(p, 0.5)] : [0, p];
    const colour = this.lightColour();
    this.lights.forEach((light, i) => {
      const at = i / (LIGHTS - 1);
      light.classList.toggle('lit', !this.disabled && at >= low - 1e-6 && at <= high + 1e-6);
      light.style.setProperty('--colour', colour);
    });
    this.cap.style.rotate = `${-SWEEP / 2 + SWEEP * p}deg`;
    const text = this.format();
    this.parts.value.textContent = text;
    this.parts.bubble.textContent = text;
    this.parts.from.textContent = this.formatEnd(this.min);
    this.parts.to.textContent = this.formatEnd(this.max);
    this.parts.name.textContent = this.getAttribute('label') ?? '';
    this.parts.source.textContent = this.getAttribute('source') ?? '';
  }
}

define('t-knob', Knob);
