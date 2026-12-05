// SPDX-License-Identifier: GPL-3.0-or-later

// The detail of what is selected, on a <t-sheet> over the canvas: a
// module, a device, a cable, an input or an output, or a control of a
// device, with what can be done to it. Learning a control shows here too,
// and in a live message, until a control moves or it is cancelled.

import * as patch from '../actions/patch.js';
import { S, V, changed } from '../core/store.js';
import {
  cableOf, describe, deviceInfo, isLive, isSoundCard, lightBack, lightsOf, needsClock, ownerOf, partOf, portOf, travel,
} from '../core/patch.js';
import { zonePart, zoneText } from '../core/zones.js';
import { $, fill, flag, html } from '../lib/html.js';
import { drop, uncover } from './canvas.js';
import { confirm } from './dialogs/dialog.js';
import { savePreset, usePreset } from './dialogs/presets.js';
import { attempt, refused, say } from './messages.js';
import { keepingChanges } from './project.js';

const LEARN_SECONDS = 30;
const MOST = 16;

const sheet = $('#detail');
let shown = null;

export function drawDetail() {
  const s = V.selected;
  const detail = V.learning ? learning() : s && detailOf(s);
  if (!detail) {
    // What is selected is gone, or has not arrived yet.
    sheet.hidden = true;
    shown = null;
    return;
  }
  sheet.hidden = false;
  sheet.setAttribute('heading', detail.heading);
  sheet.setAttribute('kind', detail.kind || '');
  sheet.toggleAttribute('problem', Boolean(detail.problem));
  fill(sheet, html`${detail.body}${detail.actions || ''}`);
  const key = V.learning ? `learning ${V.learning.to}` : JSON.stringify(s);
  if (key !== shown) {
    shown = key;
    sheet.reveal();
    if (s && (s.type === 'module' || s.type === 'device')) uncover(s.box);
    if (s && s.type === 'device') fillReplacements(s.box);
  }
}

function detailOf(s) {
  switch (s.type) {
    case 'module': return moduleDetail(s.box);
    case 'device': return deviceDetail(s.box);
    case 'cable': return cableDetail(s.text);
    case 'input': return inputDetail(s.point);
    case 'output': return outputDetail(s.point);
    case 'point': return pointDetail(s.point);
    default: return null;
  }
}

const list = (connections) => (connections.length
  ? html`<ul class="connections">${connections.slice(0, MOST).map((c) => html`<li>${c.text}</li>`)}</ul>${connections.length > MOST ? html`<p class="hint">and ${connections.length - MOST} more</p>` : ''}`
  : html`<p class="hint">None.</p>`);

const facts = (rows) => html`<dl class="facts">${rows.map(([name, value]) => html`<dt>${name}</dt><dd>${value}</dd>`)}</dl>`;
const note = (text, problem) => html`<p class="note ${problem ? 'problem' : ''}">${problem ? html`<t-icon name="error"></t-icon>` : ''}<span>${text}</span></p>`;
const button = (label, act) => html`<t-button slot="actions" look="drawn" data-act="${act}">${label}</t-button>`;
const inline = (label, act) => html`<t-button look="drawn" data-act="${act}">${label}</t-button>`;
const danger = (label, act) => html`<t-button slot="actions" look="drawn" danger data-act="${act}">${label}</t-button>`;

function moduleDetail(name) {
  const module = S.modules.get(name);
  if (!module) return null;
  const mine = S.connections.filter((c) => c.from.of === name || c.to.of === name);
  const ports = module.ports
    ? [...module.ports.inputs.map((p) => [p.name, `in · ${p.kind}${p.grid ? ` · ${p.grid[0]}×${p.grid[1]}` : ''}${p.span ? ` · ${p.span}` : ''}${p.several ? '' : ' · one'}`]),
      ...module.ports.outputs.filter((p) => p.kind !== 'lights').map((p) => [p.name, `out · ${p.kind}`])]
    : [];
  const clockless = needsClock(name);
  return {
    heading: name,
    kind: name === 'clock' ? `${module.kind} · the main clock` : module.kind,
    problem: clockless.length > 0,
    body: html`
      ${clockless.length ? note(`Without a clock connected to ${clockless.join(', ')}, it does not play. Drag a clock output to it, such as clock.clock.`, true) : ''}
      <t-section>Jacks</t-section>${facts(ports)}
      <t-section>Connections · ${mine.length}</t-section>${list(mine)}
      ${name === 'clock' ? html`<p class="hint">The main clock belongs to the project: it cannot be removed.</p>` : ''}`,
    actions: html`
      ${['synth', 'gain', 'keyboard'].includes(module.kind) ? button('Use a preset…', 'use-preset') : ''}
      ${button('Save as a preset…', 'save-preset')}
      ${name === 'clock' ? '' : danger('Remove', 'remove')}`,
  };
}

function deviceDetail(name) {
  const device = deviceInfo(name);
  if (!device) return null;
  const mine = S.connections.filter((c) => c.from.of === name || c.to.of === name);
  const o = device.offers || {};
  const offers = [
    o.pads && `${o.pads.rows} rows × ${o.pads.columns} columns of pads, with a button beside each row`,
    o.named && o.named.length && `controls by name: ${o.named.join(', ')}`,
    o.lights && 'a light on each control',
    o.midi_controls && 'keys, knobs and pitch bend, by MIDI channel and number: known once they are used',
    o.midi_input && 'a MIDI input, for notes and MIDI clock',
    o.channels && `${o.channels} channels`,
  ].filter(Boolean);
  const replaceable = ['grid', 'gamepad', 'midi-synth', 'midi-controller'].includes(device.kind);
  const live = isLive(device);
  return {
    heading: name,
    kind: `${device.kind}${live ? '' : ' · missing'}`,
    problem: !live,
    body: html`
      ${facts([['looks for', device.looks_for], ['connected as', device.connected || 'nothing: it is missing']])}
      ${live ? '' : note('Its connections do nothing until it is plugged in, and Trama connects it by itself then. Trama never picks another in its place: replace it below.', true)}
      <t-section>Offers</t-section>${offers.length ? html`<ul class="plain">${offers.map((t) => html`<li>${t}</li>`)}</ul>` : html`<p class="hint">Nothing known.</p>`}
      <t-section>Connections · ${mine.length}</t-section>${list(mine)}
      ${replaceable ? html`<t-section>Replace with another ${device.kind}</t-section><div data-replacements><p class="hint">Looking…</p></div>` : ''}
      ${isSoundCard(name) && !S.devices.has(name) ? html`<p class="hint">The system's default.</p>` : ''}`,
    actions: isSoundCard(name) && !S.devices.has(name) ? '' : danger('Remove from the project', 'remove'),
  };
}

async function fillReplacements(name) {
  const device = deviceInfo(name);
  let others = [];
  try {
    others = (await patch.devices()).others.filter((o) => o.kind === device.kind);
  } catch (error) {
    refused(error);
    return;
  }
  const holder = $('[data-replacements]', sheet);
  if (!holder || !V.selected || V.selected.box !== name) return;
  fill(holder, others.length
    ? others.map((o) => html`<div class="choice"><span>${o.name}</span><t-button look="drawn" data-act="replace" data-with="${o.name}">Use this one</t-button></div>`)
    : html`<p class="hint">No other ${device.kind} is plugged in.</p>`);
}

function cableDetail(text) {
  const cable = cableOf(text);
  if (!cable) return null;
  const connections = cable.connections;
  const backs = connections.map(lightBack).filter(Boolean);
  const c = connections[0];
  const fromDevice = deviceInfo(c.from.of);
  // A control connected to an input that has a light of the same name
  // can light it back.
  const lightable = cable.kind === 'control' && fromDevice && lightsOf(c.to.of).has(c.to.port);
  let transform = '';
  const port = portOf(c.to.of, c.to.port, 'inputs');
  const moves = travel(c.from);
  if (connections.length === 1 && cable.kind === 'control' && port && port.span && moves) {
    const [low, high] = port.span.split('..');
    const map = (c.map || `${moves[0]}..${moves[1]}:${low}..${high}`).match(/^(-?[\d.]+)\.\.(-?[\d.]+):(-?[\d.]+)\.\.(-?[\d.]+)$/) || [];
    const field = (key, label, value) => html`<label class="setting"><span>${label}</span><t-field data-map="${key}" value="${value}" label="${label}"></t-field></label>`;
    transform = html`<t-section>Transform</t-section>
      <div class="pairs">
        ${field('from-low', 'control from', map[1] ?? moves[0])}${field('from-high', 'to', map[2] ?? moves[1])}
        ${field('to-low', `${c.to.port} from`, map[3] ?? low)}${field('to-high', 'to', map[4] ?? high)}
      </div>
      <label class="setting"><span>curve</span><t-select data-curve value="${c.curve || 'linear'}" label="Curve"><option value="linear">linear</option><option value="exponential">exponential</option></t-select></label>
      <p class="hint">Without a map, the control's travel covers ${c.to.port}'s span, ${port.span}.</p>
      <div class="row-of">${inline('Apply', 'transform')}${c.map ? inline('Remove the map', 'untransform') : ''}</div>`;
  }
  return {
    heading: `${cable.kind === 'lights' ? 'Light' : 'Cable'} · ${cable.kind}`,
    kind: connections.length > 1 ? `${connections.length} connections` : '',
    problem: cable.missing,
    body: html`
      ${list(connections)}
      ${lightable ? html`<div class="row-of"><t-button toggle light="lights" data-act="light-back" ${flag('on', backs.length > 0)}>Light back</t-button>
        <span class="hint">${backs.length ? 'Its light shows on the control.' : 'Its light does not come back.'}</span></div>` : ''}
      ${backs.length && !lightable ? html`<t-section>Light back</t-section>${list(backs)}` : ''}
      ${cable.missing ? note('One end is a missing device: this does nothing until it is plugged in.', true) : ''}
      ${transform}`,
    actions: danger(`Disconnect${connections.length > 1 ? ` all ${connections.length}` : ''}`, 'disconnect'),
  };
}

function inputDetail(point) {
  const [module, name] = [ownerOf(point), partOf(point)];
  const port = portOf(module, name, 'inputs');
  if (!port) return null;
  const from = S.connections.filter((c) => c.to.text === point);
  const shape = port.grid ? `, shaped like a grid of ${port.grid[0]} × ${port.grid[1]}` : port.keyboard ? ', shaped like a keyboard' : '';
  const clockless = port.kind === 'clock' && !from.length;
  return {
    heading: point,
    kind: `input · ${port.kind}`,
    problem: clockless,
    body: html`
      <p class="hint">${port.kind}${shape}${port.span ? `, ${port.span}` : ''}, ${port.several ? 'takes several connections' : 'takes one connection'}${lightsOf(module).has(name) ? ', with a light output of the same name' : ''}.</p>
      <t-section>Connected from</t-section>${list(from)}
      ${clockless ? note('Without a clock connected here, it does not play. Drag a clock output here, such as clock.clock.', true) : ''}
      <p class="hint">${port.kind === 'control' ? 'Drag a control here, or press Learn and move one.' : 'Drag an output here to connect it.'}</p>`,
    actions: port.kind === 'control' ? html`<t-button slot="actions" look="primary" data-act="learn">Learn</t-button>` : '',
  };
}

function outputDetail(point) {
  const port = portOf(ownerOf(point), partOf(point), 'outputs');
  if (!port) return null;
  return {
    heading: point,
    kind: `output · ${port.kind}`,
    body: html`<t-section>Connected to</t-section>${list(S.connections.filter((c) => c.from.text === point))}<p class="hint">Drag it to an input to connect it.</p>`,
  };
}

function pointDetail(point) {
  const device = deviceInfo(ownerOf(point));
  const mine = S.connections.filter((c) => c.from.text === point || c.to.text === point);
  const zone = V.zone && zoneText() === point;
  let more = '';
  let actions = '';
  if (zone) {
    const many = ['pads', 'row-buttons'].includes(zonePart().is);
    const inputs = [];
    for (const module of S.modules.values()) {
      for (const port of (module.ports && module.ports.inputs) || []) {
        if (port.kind === 'control' && (many ? port.grid : !port.grid && !port.keyboard)) inputs.push(`${module.name}.${port.name}`);
      }
    }
    more = html`<t-section>Connect ${many ? 'this zone' : 'this control'}</t-section>
      ${inputs.length ? html`<label class="setting"><span>to</span><t-select data-zone-to value="${inputs[0]}" label="Connect to">${inputs.map((i) => html`<option value="${i}">${i}</option>`)}</t-select></label>`
        : html`<p class="hint">No input of the patch takes ${many ? 'a zone' : 'one control'}.</p>`}
      <p class="hint">A pad already in a zone keeps its zone and gets one more connection; its light stays with the zone.</p>`;
    actions = html`${button('Clear the selection', 'zone-clear')}${inputs.length ? html`<t-button slot="actions" look="primary" data-act="zone-connect">Connect</t-button>` : ''}`;
  } else if (!mine.length) {
    more = note('Not connected. Drag it to an input, or select an input and press Learn.');
  }
  return {
    heading: point,
    kind: device && !isLive(device) ? 'its device is missing' : '',
    problem: device && !isLive(device),
    body: html`<p class="hint">${describe(point)}.</p><t-section>Connections</t-section>${list(mine)}${more}`,
    actions,
  };
}

function learning() {
  const L = V.learning;
  const how = L.shape === 'grid'
    ? 'This input is shaped like a grid: press two pads at opposite corners, two buttons beside rows, or the first and last keys of a range.'
    : L.shape === 'keyboard'
      ? 'This input is shaped like a keyboard: press a key, and every key of its channel connects.'
      : 'Press a button or a pad, turn a knob, or move a stick, trigger or pitch bend wheel halfway.';
  return {
    heading: `Learning ${L.to}`,
    kind: 'waiting for a control',
    body: html`<p>${how}</p>${note('What is pressed while Trama learns never reaches the patch, its release included.')}`,
    actions: danger('Cancel', 'learn-cancel'),
  };
}

// ---------- what its buttons do ----------

export function startDetail() {
  sheet.addEventListener('click', (event) => {
    const target = event.target.closest('[data-act]');
    if (target && !target.hasAttribute('disabled')) act(target.dataset.act, target);
  });
}

async function act(what, target) {
  const s = V.selected;
  switch (what) {
    case 'learn': return learn(s.point);
    case 'learn-cancel': return V.learning && V.learning.abort.abort();
    case 'disconnect': return disconnect(s.text);
    case 'light-back': return lightBackTo(s.text, target.on);
    case 'transform': return transform(s.text, false);
    case 'untransform': return transform(s.text, true);
    case 'remove': return removeBox(s.box);
    case 'replace': {
      const done = await attempt(() => patch.replace(s.box, target.dataset.with));
      if (done !== undefined) say(`${s.box} is now ${target.dataset.with}`);
      return undefined;
    }
    case 'zone-connect':
      return drop({ side: 'sends', point: zoneText() }, { side: 'receives', point: $('[data-zone-to]', sheet).value });
    case 'zone-clear':
      V.zone = null;
      V.selected = null;
      return changed('page');
    case 'save-preset': return savePreset(s.box);
    case 'use-preset': return usePreset(s.box);
    default: return undefined;
  }
}

async function disconnect(text) {
  const cable = cableOf(text);
  if (!cable) return;
  await attempt(() => patch.disconnect(cable.connections));
  V.selected = null;
  changed('patch');
}

// Disconnects the cable that is selected, as Delete does.
export function disconnectSelected() {
  if (V.selected && V.selected.type === 'cable') disconnect(V.selected.text);
}

async function lightBackTo(text, on) {
  const cable = cableOf(text);
  if (!cable) return;
  for (const c of cable.connections) {
    const back = lightBack(c);
    if (on && !back) await attempt(() => patch.connect(c.from.text, c.to.text, { lights: true, map: c.map, curve: c.curve }));
    if (!on && back) await attempt(() => patch.disconnect([back], false));
  }
  changed('patch');
}

async function transform(text, remove) {
  const c = cableOf(text).connections[0];
  if (remove) {
    await attempt(() => patch.connect(c.from.text, c.to.text, { lights: false }));
  } else {
    const value = (key) => $(`[data-map="${key}"]`, sheet).value.trim();
    const curve = $('[data-curve]', sheet).value;
    await attempt(() => patch.connect(c.from.text, c.to.text, {
      map: `${value('from-low')}..${value('from-high')}:${value('to-low')}..${value('to-high')}`,
      curve: curve === 'linear' ? undefined : curve,
      lights: false,
    }));
  }
  changed('patch');
}

async function removeBox(name) {
  if (S.modules.has(name)) {
    const count = S.connections.filter((c) => c.from.of === name || c.to.of === name).length;
    const sure = await confirm({
      heading: `Remove ${name}?`,
      lead: count ? `Its ${count} connection${count === 1 ? '' : 's'} go too.` : 'Nothing is connected to it.',
      label: 'Remove',
    });
    if (!sure) return;
  }
  const done = await keepingChanges((discard) => patch.remove(name, discard), 'remove it');
  if (done === undefined) return;
  V.selected = null;
  changed('page');
}

// Waits for a control of the project to move, and connects it to `to`.
async function learn(to) {
  if (V.learning) return;
  const port = portOf(ownerOf(to), partOf(to), 'inputs');
  const abort = new AbortController();
  let left = LEARN_SECONDS;
  const message = say(`Learning ${to}: move a control · ${left} s`, { live: true, action: { label: 'Cancel', run: () => abort.abort() } });
  V.learning = { to, shape: port && port.grid ? 'grid' : port && port.keyboard ? 'keyboard' : 'one', abort };
  const timer = setInterval(() => {
    left = Math.max(0, left - 1);
    message.element.firstChild.textContent = `Learning ${to}: move a control · ${left} s`;
  }, 1000);
  changed('page');
  try {
    const made = await patch.learn(to, abort.signal);
    message.end();
    if (made.length) {
      say(`Connected ${made[0].text}`);
      V.selected = { type: 'cable', text: made[0].text };
    } else {
      say('No control moved');
    }
  } catch (error) {
    message.end();
    if (error.name !== 'AbortError') refused(error);
  }
  clearInterval(timer);
  V.learning = null;
  changed('patch');
}
