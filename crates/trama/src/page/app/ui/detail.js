// SPDX-License-Identifier: GPL-3.0-or-later

// The detail of what is selected, on a <t-sheet> at the top of the view:
// a module, a device, a cable, an input or an output, or a control of a
// device, with what can be done to it. A module and a device show their
// jacks, each with where it goes, and a module its settings, each with a
// ladder and what changes it, and a synth the MIDI channel it listens on. A problem turns
// the sheet red, says what is wrong, and offers its fix as the primary action. Learning a
// control shows here too, and in a live message, until a control moves or it is
// cancelled; so does finding a synth's channel, one channel at a time, until one sounds.

import * as patch from '../actions/patch.js';
import { S, V, changed } from '../core/store.js';
import {
  cableOf, describe, deviceInfo, deviceJacks, isLive, isSoundCard, lightBack, lightsOf, mainClockOutput, needsClock,
  ownerOf, partOf, portOf, stateOf, travel, warningsOf,
} from '../core/patch.js';
import { zonePart, zoneText } from '../core/zones.js';
import { $, fill, flag, html } from '../lib/html.js';
import { drop } from './canvas.js';
import {
  cancelLearning, connectClock, disconnect, duplicate, learn, lightBackTo, removeBox, transform,
} from './edit.js';
import { presetMenu, replaceMenu } from './menus.js';
import { attempt, say } from './messages.js';
import { placeSheet } from './sheet.js';

const MOST = 16;
const CHANNELS = 16;
// Where a jack goes, before "+2".
const SHOWN_ENDS = 2;
const SETTINGS_EVERY = 2000;
const REPLACEABLE = ['grid', 'gamepad', 'midi-synth', 'midi-controller'];
const KINDS = ['audio', 'control', 'notes', 'clock', 'lights'];

const sheet = $('#detail');
const hint = $('#hint');
let shown = null;

// The settings of the modules shown, as the server last said them.
const settings = new Map();

export function drawDetail(what = new Set()) {
  const s = V.selected;
  const detail = V.learning ? learning() : V.finding ? finding() : s && detailOf(s);
  hint.hidden = Boolean(detail) || !$('#empty').hidden;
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
  sheet.classList.toggle('wide', Boolean(detail.wide));
  fill(sheet, html`${detail.body}${detail.actions || ''}`);
  const key = V.learning ? `learning ${V.learning.to}` : V.finding ? `finding ${V.finding.device}` : JSON.stringify(s);
  if (key !== shown) {
    shown = key;
    placeSheet({ scroll: true });
    sheet.reveal();
    if (s && s.type === 'module') readSettings(s.box);
  } else {
    placeSheet({ move: false });
    if (what.has('settings') && s && s.type === 'module') readSettings(s.box);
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

// ---------- pieces ----------

const list = (connections) => (connections.length
  ? html`<ul class="connections">${connections.slice(0, MOST).map((c) => html`<li>${c.text}</li>`)}</ul>${connections.length > MOST ? html`<p class="hint">and ${connections.length - MOST} more</p>` : ''}`
  : html`<p class="hint">None.</p>`);

const facts = (rows) => html`<dl class="facts">${rows.map(([name, value]) => html`<dt>${name}</dt><dd>${value}</dd>`)}</dl>`;
const note = (text, problem) => html`<p class="note ${problem ? 'problem' : ''}">${problem ? html`<t-icon name="error"></t-icon>` : ''}<span>${text}</span></p>`;
const button = (label, act) => html`<t-button slot="actions" look="drawn" data-act="${act}">${label}</t-button>`;
const primary = (label, act) => html`<t-button slot="actions" look="primary" data-act="${act}">${label}</t-button>`;
const inline = (label, act) => html`<t-button look="drawn" data-act="${act}">${label}</t-button>`;
const danger = (label, act) => html`<t-button slot="actions" look="drawn" danger data-act="${act}">${label}</t-button>`;

// What is wrong with box `name`: what the server says, or what the page
// sees before the server says it.
const problemsOf = (name, seen) => {
  const said = warningsOf(name);
  return said.length ? said : seen;
};

// Where `point` goes, or what reaches it: "← seq.notes", "→ mix.1, mix.2 +3".
function endsOf(point) {
  const from = S.connections.filter((c) => c.to.text === point).map((c) => c.from.text);
  const to = S.connections.filter((c) => c.from.text === point).map((c) => c.to.text);
  const few = (ends) => `${ends.slice(0, SHOWN_ENDS).join(', ')}${ends.length > SHOWN_ENDS ? ` +${ends.length - SHOWN_ENDS}` : ''}`;
  return [from.length && `← ${few(from)}`, to.length && `→ ${few(to)}`].filter(Boolean).join(' ') || '—';
}

// A row of the column of jacks, which selects the jack.
const jackRow = ({ name, kind, point, type }) => html`<button type="button" class="jack-row" data-act="select" data-type="${type}" data-point="${point}" title="${point}">
  <span class="kind" style="--kind: var(--${KINDS.includes(kind) ? kind : 'audio'})"></span><span class="jack-name">${name}</span><span class="to">${endsOf(point)}</span></button>`;

const jacksColumn = (rows) => html`<div><t-section>Jacks</t-section>${rows.length ? html`<div class="jacks">${rows.map(jackRow)}</div>` : html`<p class="hint">None.</p>`}</div>`;

// ---------- a module ----------

// A setting's value as it reads, and how far along its range it is, from
// 0 to 1, or null when it has no range. A range of more than two decades
// is read along a logarithm, as an ear hears a frequency.
function shownValue(value, info = {}) {
  if (typeof value === 'boolean') return value ? 'on' : 'off';
  if (Array.isArray(value)) return value.every((v) => typeof v !== 'object') ? value.join(', ') : `${value.length}`;
  if (typeof value === 'number') return `${Number(value.toPrecision(4))}${info.unit ? ` ${info.unit}` : ''}`;
  if (value && typeof value === 'object') return '…';
  return String(value ?? '—');
}

function amount(value, info = {}) {
  const { min, max } = info;
  if (typeof value !== 'number' || min == null || max == null || max <= min) return null;
  if (min > 0 && max / min >= 100) return Math.log(Math.max(value, min) / min) / Math.log(max / min);
  return (value - min) / (max - min);
}

// The step of a number setting: whole numbers stay whole.
function stepOf(value, info = {}) {
  const whole = [value, info.default, info.min, info.max].every((n) => n == null || Number.isInteger(n));
  if (whole) return 1;
  return info.min != null && info.max != null && info.max - info.min <= 2 ? 0.01 : 0.1;
}

// What changes setting `name` of a module, now at `value`: a choice, a
// number within its range, or text; a list as text with commas.
function settingControl(name, value, info = {}) {
  if (Array.isArray(value)) {
    return html`<t-field data-configure="${name}" data-list value="${value.join(', ')}" label="${name}"></t-field>`;
  }
  if (info.choices && info.choices.length) {
    return html`<t-select data-configure="${name}" value="${JSON.stringify(value)}" label="${name}">
      ${info.choices.map((c) => html`<option value="${JSON.stringify(c)}">${String(c)}</option>`)}</t-select>`;
  }
  if (typeof value === 'number') {
    return html`<t-number data-configure="${name}" data-number value="${Number(value.toPrecision(6))}" step="${stepOf(value, info)}"
      ${info.min != null ? html`min="${info.min}"` : ''} ${info.max != null ? html`max="${info.max}"` : ''} unit="${info.unit || ''}" label="${name}"></t-number>`;
  }
  if (typeof value === 'string') return html`<t-field data-configure="${name}" value="${value}" label="${name}"></t-field>`;
  return html`<span class="v">${shownValue(value, info)}</span>`;
}

// A module's settings, each with what changes it; the main clock's are
// only shown, as its tempo is an input.
function settingsColumn(name, kind) {
  const values = settings.get(name);
  if (!values) return html`<div><t-section>Settings</t-section><p class="hint">Reading…</p></div>`;
  const infos = ((S.kinds.find((k) => k.kind === kind) || {}).settings) || [];
  const names = infos.length ? infos.map((i) => i.name) : Object.keys(values).filter((n) => n !== 'kind');
  const editable = name !== 'clock';
  const rows = names.filter((n) => n in values).map((n) => {
    const info = infos.find((i) => i.name === n);
    const along = amount(values[n], info);
    return html`<span class="setting-name">${n}</span>${along == null ? html`<span></span>` : html`<t-ladder value="${along}"></t-ladder>`}${editable ? settingControl(n, values[n], info) : html`<span class="v">${shownValue(values[n], info)}</span>`}`;
  });
  return html`<div><t-section>Settings</t-section>${rows.length ? html`<div class="values">${rows}</div>` : html`<p class="hint">None.</p>`}</div>`;
}

// Gives the module that is selected the setting `control` was changed to.
async function configure(control) {
  const s = V.selected;
  if (!s || s.type !== 'module') return;
  const setting = control.dataset.configure;
  const text = String(control.value);
  let value;
  if ('list' in control.dataset) value = text.split(/[\s,]+/).filter(Boolean);
  else if ('number' in control.dataset) value = Number(control.value);
  else if (control.localName === 't-select') value = JSON.parse(text);
  else value = text;
  if ((await attempt(() => patch.configure(s.box, { [setting]: value }))) !== undefined) say(`${s.box}: ${setting} set`);
  readSettings(s.box);
}

function moduleDetail(name) {
  const module = S.modules.get(name);
  if (!module) return null;
  const main = name === 'clock';
  const clockless = needsClock(name);
  const problems = problemsOf(name, clockless.length ? [`${name} has no clock connected, so it does not play.`] : []);
  const ports = module.ports || { inputs: [], outputs: [] };
  const rows = [
    ...ports.inputs.map((p) => ({ name: p.name, kind: p.kind, point: `${name}.${p.name}`, type: 'input' })),
    ...ports.outputs.filter((p) => p.kind !== 'lights').map((p) => ({ name: p.name, kind: p.kind, point: `${name}.${p.name}`, type: 'output' })),
  ];
  const state = stateOf(name);
  const fix = clockless.length && mainClockOutput() ? primary('Connect the main clock', 'clock') : '';
  return {
    heading: clockless.length ? `${name} has no clock` : name,
    kind: [main ? 'the main clock' : module.kind, state].filter(Boolean).join(' · '),
    problem: problems.length > 0,
    wide: true,
    body: html`
      ${problems.map((p) => note(p, true))}
      <div class="columns">${jacksColumn(rows)}${settingsColumn(name, module.kind)}</div>
      ${main ? html`<p class="hint">The main clock belongs to the project: it cannot be removed.</p>` : ''}`,
    actions: main ? fix : html`${fix}${button('Preset', 'preset')}${button('Duplicate', 'duplicate')}${danger('Remove', 'remove')}`,
  };
}

async function readSettings(name) {
  try {
    const values = await patch.settingsOf(name);
    const before = JSON.stringify(settings.get(name));
    settings.set(name, values);
    // Drawing again would take a setting being changed from under the hand.
    const changing = sheet.contains(document.activeElement);
    if (JSON.stringify(values) !== before && !changing) changed('page');
  } catch {
    // A module removed meanwhile has no settings to show.
  }
}

// ---------- a device ----------

function deviceDetail(name) {
  const device = deviceInfo(name);
  if (!device) return null;
  const o = device.offers || {};
  const offers = [
    o.pads && `${o.pads.rows} rows × ${o.pads.columns} columns of pads, with a button beside each row`,
    o.named && o.named.length && `controls by name: ${o.named.join(', ')}`,
    o.lights && 'a light on each control',
    o.midi_controls && 'keys, knobs and pitch bend, by MIDI channel and number: known once they are used',
    o.midi_input && 'a MIDI input, for notes and MIDI clock',
    o.channels && `${o.channels} channels`,
  ].filter(Boolean);
  const replaceable = REPLACEABLE.includes(device.kind);
  const live = isLive(device);
  const system = isSoundCard(name) && !S.devices.has(name);
  const problems = problemsOf(name, live ? [] : [`${name} is not plugged in, so its connections do nothing.`]);
  const rows = deviceJacks(device).filter((j) => j.point).map((j) => ({ name: j.name, kind: j.kind, point: j.point, type: 'point' }));
  let actions = '';
  if (!live && replaceable) actions = html`${primary('Use another device…', 'replace')}${danger('Remove', 'remove')}`;
  else if (!system) actions = html`${replaceable ? button('Replace…', 'replace') : ''}${danger('Remove', 'remove')}`;
  return {
    heading: live ? name : `${name} is not plugged in`,
    kind: device.kind,
    problem: problems.length > 0,
    wide: true,
    body: html`
      ${problems.map((p) => note(p, true))}
      ${live ? '' : html`<p class="hint">Trama connects it by itself once it is plugged in, and never picks another in its place.</p>`}
      ${facts([['looks for', device.looks_for], ['connected as', device.connected || 'nothing']])}
      ${device.channel ? channelRow(device, live) : ''}
      <div class="columns">${jacksColumn(rows)}
        <div><t-section>Offers</t-section>${offers.length ? html`<ul class="plain">${offers.map((t) => html`<li>${t}</li>`)}</ul>` : html`<p class="hint">Nothing known.</p>`}</div>
      </div>
      ${system ? html`<p class="hint">The system's default.</p>` : ''}`,
    actions,
  };
}

// The MIDI channel a synth listens on, and a way to find it.
const channelRow = (device, live) => html`<div class="channel-row">
  <span class="setting-name">listens on channel</span>
  <t-number data-channel value="${device.channel}" min="1" max="${CHANNELS}" step="1" label="MIDI channel"></t-number>
  <t-button look="drawn" data-act="find-channel" ${live ? '' : 'disabled'}>Find channel…</t-button>
</div>`;

function finding() {
  const F = V.finding;
  return {
    heading: `Finding ${F.device}'s channel`,
    kind: `channel ${F.channel} of ${CHANNELS}`,
    body: html`
      <p>Trama plays middle C on ${F.device} on one MIDI channel at a time. Listen to it: the channel it sounds on is the one it listens on.</p>
      <p class="found-channel">Channel <strong>${F.channel}</strong></p>`,
    actions: html`${primary('I hear it', 'channel-found')}${button('Next channel', 'channel-next')}${button('Again', 'channel-again')}${danger('Cancel', 'channel-cancel')}`,
  };
}

// Plays the note of the channel being tried.
const probe = () => attempt(() => patch.probe(V.finding.device, V.finding.channel));

function startFinding(device) {
  V.finding = { device, channel: 1 };
  changed('page');
  probe();
}

async function found() {
  const { device, channel } = V.finding;
  V.finding = null;
  changed('page');
  if ((await attempt(() => patch.channel(device, channel))) !== undefined) say(`${device} listens on channel ${channel}`);
}

// ---------- a cable, a jack, a control ----------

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
  let transformer = '';
  const port = portOf(c.to.of, c.to.port, 'inputs');
  const moves = travel(c.from);
  if (connections.length === 1 && cable.kind === 'control' && port && port.span && moves) {
    const [low, high] = port.span.split('..');
    const map = (c.map || `${moves[0]}..${moves[1]}:${low}..${high}`).match(/^(-?[\d.]+)\.\.(-?[\d.]+):(-?[\d.]+)\.\.(-?[\d.]+)$/) || [];
    const field = (key, label, value) => html`<label class="setting"><span>${label}</span><t-field data-map="${key}" value="${value}" label="${label}"></t-field></label>`;
    transformer = html`<t-section>Transform</t-section>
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
      ${cable.missing ? note('One end is a device that is not plugged in: this does nothing until it is.', true) : ''}
      ${list(connections)}
      ${lightable ? html`<div class="row-of"><t-button toggle light="lights" data-act="light-back" ${flag('on', backs.length > 0)}>Light back</t-button>
        <span class="hint">${backs.length ? 'Its light shows on the control.' : 'Its light does not come back.'}</span></div>` : ''}
      ${backs.length && !lightable ? html`<t-section>Light back</t-section>${list(backs)}` : ''}
      ${transformer}`,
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
  let actions = '';
  if (clockless && mainClockOutput()) actions = primary('Connect the main clock', 'clock-input');
  else if (port.kind === 'control') actions = primary('Learn', 'learn');
  return {
    heading: clockless ? `${point} has no clock` : point,
    kind: `input · ${port.kind}`,
    problem: clockless,
    body: html`
      ${clockless ? note(`Without a clock connected here, ${module} does not play.`, true) : ''}
      <p class="hint">${port.kind}${shape}${port.span ? `, ${port.span}` : ''}, ${port.several ? 'takes several connections' : 'takes one connection'}${lightsOf(module).has(name) ? ', with a light output of the same name' : ''}.</p>
      <t-section>Connected from</t-section>${list(from)}
      <p class="hint">${port.kind === 'control' ? 'Drag a control here, or press Learn and move one.' : 'Drag an output here to connect it, or press Enter on a jack.'}</p>`,
    actions,
  };
}

function outputDetail(point) {
  const port = portOf(ownerOf(point), partOf(point), 'outputs');
  if (!port) return null;
  return {
    heading: point,
    kind: `output · ${port.kind}`,
    body: html`<t-section>Connected to</t-section>${list(S.connections.filter((c) => c.from.text === point))}<p class="hint">Drag it to an input to connect it, or press Enter on its jack.</p>`,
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
    actions = html`${button('Clear the selection', 'zone-clear')}${inputs.length ? primary('Connect', 'zone-connect') : ''}`;
  } else if (!mine.length) {
    more = note('Not connected. Drag it to an input, or select an input and press Learn.');
  }
  const missing = Boolean(device) && !isLive(device);
  return {
    heading: point,
    kind: missing ? 'its device is not plugged in' : '',
    problem: missing,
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
  sheet.addEventListener('change', (event) => {
    const control = event.target.closest('[data-configure]');
    if (control) configure(control);
    const channel = event.target.closest('[data-channel]');
    if (channel && V.selected && V.selected.type === 'device') {
      const device = V.selected.box;
      const number = Number(channel.value);
      attempt(() => patch.channel(device, number)).then((done) => {
        if (done !== undefined) say(`${device} listens on channel ${number}`);
      });
    }
  });
  sheet.addEventListener('click', (event) => {
    const target = event.target.closest('[data-act]');
    if (target && !target.hasAttribute('disabled')) act(target.dataset.act, target);
  });
  setInterval(() => {
    // Controls move settings too, and nothing says so.
    if (!document.hidden && V.selected && V.selected.type === 'module' && !sheet.hidden) readSettings(V.selected.box);
  }, SETTINGS_EVERY);
}

function act(what, target) {
  const s = V.selected;
  switch (what) {
    case 'select':
      V.selected = { type: target.dataset.type, point: target.dataset.point };
      return changed('page');
    case 'learn': return learn(s.point);
    case 'learn-cancel': return cancelLearning();
    case 'disconnect': return disconnect(s.text);
    case 'light-back': return lightBackTo(s.text, target.on);
    case 'transform': {
      const value = (key) => $(`[data-map="${key}"]`, sheet).value.trim();
      const curve = $('[data-curve]', sheet).value;
      const map = `${value('from-low')}..${value('from-high')}:${value('to-low')}..${value('to-high')}`;
      return transform(cableOf(s.text).connections[0], map, curve === 'linear' ? undefined : curve);
    }
    case 'untransform': return transform(cableOf(s.text).connections[0]);
    case 'remove': return removeBox(s.box);
    case 'duplicate': return duplicate(s.box);
    case 'preset': return presetMenu(s.box, target);
    case 'replace': return replaceMenu(s.box, target);
    case 'clock': return connectClock(s.box);
    case 'find-channel': return startFinding(s.box);
    case 'channel-found': return found();
    case 'channel-next':
      V.finding.channel = (V.finding.channel % CHANNELS) + 1;
      changed('page');
      return probe();
    case 'channel-again': return probe();
    case 'channel-cancel':
      V.finding = null;
      return changed('page');
    case 'clock-input': return connectClock(ownerOf(s.point), s.point);
    case 'zone-connect':
      return drop({ side: 'sends', point: zoneText() }, { side: 'receives', point: $('[data-zone-to]', sheet).value });
    case 'zone-clear':
      V.zone = null;
      V.selected = null;
      return changed('page');
    default: return undefined;
  }
}
