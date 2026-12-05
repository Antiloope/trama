// SPDX-License-Identifier: GPL-3.0-or-later

// <t-sheet heading="bass" kind="synth · playing">: the plan's sheet, drawn
// on frosted glass with the 12 px grid and a 1 px line of ink, for the
// detail of what is selected. The default slot holds what it says and
// slot="actions" its drawn buttons. `problem` draws it in red with the
// error icon, for a problem of a box.
//
// point(x, y, name) draws the leader line from a box to the sheet: from
// (x, y), in the coordinates of the element the sheet is placed in, it
// goes up, turns, and reaches the sheet, with a tick at each end and the
// box's name along it. A point no lower than the sheet's bottom is beside
// it: the line goes across, to the sheet's nearer side. reveal() draws the line in 220 ms after 40 ms, and
// shows the sheet from left to right in 260 ms from 180 ms.

import { define, shade, escape, FROST } from './shared.js';
import { iconSvg } from './icon.js';

const SVG = 'http://www.w3.org/2000/svg';

const STYLE = `
:host { display: block; position: relative; width: var(--sheet-width, 380px); color: var(--ink); font-family: var(--font-ui); }
.sheet {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 14px 18px 16px;
  border-radius: var(--radius-box);
  ${FROST}
  box-shadow: inset 0 0 0 1px var(--plan-edge), var(--float-shadow);
}
:host([problem]) .sheet { box-shadow: inset 0 0 0 1px var(--error-line), var(--float-shadow); }
header { display: flex; flex-direction: column; gap: 2px; }
h3 { display: flex; align-items: center; gap: 8px; margin: 0; font-size: var(--text-heading); font-weight: 600; }
h3 .mark { display: none; }
:host([problem]) h3 .mark { display: inline-flex; }
.kind { font-family: var(--font-mono); font-size: var(--text-caps); letter-spacing: 0.1em; text-transform: uppercase; color: var(--plan-label); }
.kind:empty { display: none; }
.actions { display: flex; gap: 8px; flex-wrap: wrap; }
.actions:not(.filled) { display: none; }
::slotted([danger]) { margin-left: auto; }
svg { position: absolute; left: 0; top: 0; width: 1px; height: 1px; overflow: visible; pointer-events: none; }
.leader { fill: none; stroke: var(--accent); stroke-width: 1.2; }
:host([problem]) .leader { stroke: var(--error); }
.label { fill: var(--plan-label); font-family: var(--font-mono); font-size: 10px; letter-spacing: 0.06em; }
:host([problem]) .label { fill: var(--error); }
`;

function duration(element, name) {
  const text = getComputedStyle(element).getPropertyValue(name).trim();
  const number = parseFloat(text) || 0;
  return text.endsWith('ms') ? number : number * 1000;
}

class Sheet extends HTMLElement {
  static observedAttributes = ['heading', 'kind'];

  constructor() {
    super();
    const root = shade(this, STYLE, `<svg xmlns="${SVG}" aria-hidden="true"><path class="leader"></path><path class="leader ticks"></path><text class="label"></text></svg>
      <div class="sheet" part="sheet"><header><h3><span class="mark">${iconSvg('error')}</span><span class="heading"></span></h3><span class="kind"></span></header>
      <slot></slot><div class="actions"><slot name="actions"></slot></div></div>`);
    this.frame = root.querySelector('.sheet');
    this.headingText = root.querySelector('.heading');
    this.kindText = root.querySelector('.kind');
    [this.line, this.ticks] = root.querySelectorAll('path');
    this.label = root.querySelector('text');
    const actions = root.querySelector('slot[name="actions"]');
    actions.addEventListener('slotchange', () => root.querySelector('.actions').classList.toggle('filled', actions.assignedElements().length > 0));
    this.setAttribute('role', 'region');
  }

  attributeChangedCallback(name, _, value) {
    if (name === 'heading') {
      this.headingText.innerHTML = escape(value);
      this.setAttribute('aria-label', value ?? '');
    } else this.kindText.innerHTML = escape(value);
  }

  point(x, y, name = '') {
    const local = { x: x - this.offsetLeft, y: y - this.offsetTop };
    const bottom = this.offsetHeight;
    if (local.y < bottom + 14) {
      this.across(local, name);
      return;
    }
    const end = Math.min(this.offsetWidth - 28, Math.max(28, local.x));
    const turn = bottom + Math.max(14, (local.y - bottom) / 2);
    this.line.setAttribute('d', `M ${local.x} ${local.y} V ${turn} H ${end} V ${bottom}`);
    this.ticks.setAttribute('d', `M ${local.x - 6} ${local.y} H ${local.x + 6} M ${end - 6} ${bottom} H ${end + 6}`);
    this.label.textContent = name;
    const leftward = local.x < end;
    this.label.setAttribute('x', String(leftward ? local.x + 6 : local.x - 6));
    this.label.setAttribute('y', String(turn - 6));
    this.label.setAttribute('text-anchor', leftward ? 'start' : 'end');
  }

  across(local, name) {
    const width = this.offsetWidth;
    const right = local.x > width / 2;
    const edge = right ? width : 0;
    const at = Math.min(this.offsetHeight - 28, Math.max(28, local.y));
    const turn = (local.x + edge) / 2;
    this.line.setAttribute('d', `M ${local.x} ${local.y} H ${turn} V ${at} H ${edge}`);
    this.ticks.setAttribute('d', `M ${local.x} ${local.y - 6} V ${local.y + 6} M ${edge} ${at - 6} V ${at + 6}`);
    this.label.textContent = name;
    this.label.setAttribute('x', String(right ? local.x - 6 : local.x + 6));
    this.label.setAttribute('y', String(local.y - 6));
    this.label.setAttribute('text-anchor', right ? 'end' : 'start');
  }

  clearPoint() {
    this.line.removeAttribute('d');
    this.ticks.removeAttribute('d');
    this.label.textContent = '';
  }

  reveal() {
    const draw = duration(this, '--draw');
    const show = duration(this, '--reveal');
    const easing = 'cubic-bezier(0.2, 0.7, 0.2, 1)';
    const length = this.line.getTotalLength?.() || 0;
    this.line.style.strokeDasharray = `${length}`;
    this.line.animate([{ strokeDashoffset: length }, { strokeDashoffset: 0 }], { duration: draw, delay: 40, easing, fill: 'backwards' });
    for (const faint of [this.ticks, this.label]) {
      faint.animate([{ opacity: 0 }, { opacity: 1 }], { duration: draw / 2, delay: 40 + draw / 2, fill: 'backwards' });
    }
    this.frame.animate(
      [{ clipPath: 'inset(0 100% 0 0 round 20px)' }, { clipPath: 'inset(0 0 0 0 round 20px)' }],
      { duration: show, delay: 180, easing, fill: 'backwards' },
    );
  }
}

define('t-sheet', Sheet);
