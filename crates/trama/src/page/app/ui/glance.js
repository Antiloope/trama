// SPDX-License-Identifier: GPL-3.0-or-later

// A box at a glance: a small face with its jacks named, and a line on
// what it does. It shows what a row of the panel's list stands for,
// beside the row while the pointer rests on it, and what the finder has
// highlighted, in its preview. A kind of module, a module of the patch,
// a device of the project, one plugged in or a piece of gear with its
// parts, or a preset, which shows its settings too.

import * as patch from '../actions/patch.js';
import { S } from '../core/store.js';
import {
  deviceInfo, faceJacks, gearJacks, gearPlan, isLive, moduleJacks, partLabel, stateOf, deviceJacks,
  usedAs,
} from '../core/patch.js';
import { $, fill, flag, html } from '../lib/html.js';

const MAIN_CLOCK = 'The project\'s clock: the tempo every module that follows it plays to.';

// What each kind of device is, in a line.
const GEAR = {
  grid: 'Pads, and a button beside each row, that play the patch and light up.',
  gamepad: 'Buttons, sticks and triggers, each a control.',
  'midi-controller': 'Keys, knobs and pitch bend, by MIDI channel and number.',
  'midi-synth': 'A synth on a MIDI port, which plays the notes and follows the clock it gets.',
  'audio-output': 'The sound card\'s output: what reaches its channels is heard.',
  'audio-input': 'The sound card\'s input: what reaches its channels, as audio.',
};

// The settings of presets, asked for once each.
const presetModules = new Map();

const jackTag = (jack) => html`<t-jack slot="jacks" dir="${jack.dir}" kind="${jack.kind}" name="${jack.name}"
  ${jack.count ? html`count="${jack.count}"` : ''} ${flag('connected', jack.connected)}></t-jack>`;

const face = ({ name, kind, device, missing, jacks }) => html`<div class="face" aria-hidden="true">
  <t-box name="${name}" kind="${kind}" ${flag('device', device)} ${flag('missing', missing)}>${jacks.map(jackTag)}</t-box></div>`;

const line = (text) => (text ? html`<p class="about">${text}</p>` : '');

const plain = (value) => {
  if (typeof value === 'number') return `${Number(value.toPrecision(4))}`;
  if (Array.isArray(value)) return value.every((v) => typeof v !== 'object') ? value.join(', ') : `${value.length}`;
  if (value && typeof value === 'object') return '…';
  return String(value);
};

const facts = (rows) => html`<dl class="facts">${rows.map(([name, value]) => html`<dt>${name}</dt><dd>${value}</dd>`)}</dl>`;

// What `item` is at a glance: { heading, kind, body }, or null. An item
// is { kind } (one of GET /api/kinds), { module } or { device } (a name),
// { other } (a device plugged in), { gear } (one of gearGroups()) or
// { preset } (one of GET /api/presets). `later` is called when something
// asked for arrives.
export function glanceOf(item, later) {
  if (item.kind) return kindGlance(item.kind);
  if (item.module) return moduleGlance(item.module);
  if (item.device) return deviceGlance(item.device);
  if (item.other) return otherGlance(item.other);
  if (item.gear) return gearGlance(item.gear);
  if (item.preset) return presetGlance(item.preset, later);
  return null;
}

function kindGlance(kind) {
  const count = [...S.modules.values()].filter((m) => m.kind === kind.kind).length;
  return {
    heading: kind.kind,
    kind: 'a kind of module',
    body: html`${face({ name: kind.kind, kind: kind.kind, jacks: faceJacks(kind) })}${line(kind.about)}
      ${count ? html`<p class="hint">${count} in the patch.</p>` : ''}`,
  };
}

function moduleGlance(name) {
  const module = S.modules.get(name);
  if (!module) return null;
  const main = name === 'clock';
  const kind = S.kinds.find((k) => k.kind === module.kind);
  const jacks = moduleJacks(name).filter((j) => !j.foldBack);
  const cables = S.connections.filter((c) => c.from.of === name || c.to.of === name).length;
  return {
    heading: name,
    kind: [main ? 'the main clock' : module.kind, stateOf(name)].filter(Boolean).join(' · '),
    body: html`${face({ name, kind: main ? 'main clock' : module.kind, jacks })}${line(main ? MAIN_CLOCK : kind && kind.about)}
      <p class="hint">${cables ? `${cables} connection${cables === 1 ? '' : 's'}.` : 'Nothing connected.'}</p>`,
  };
}

function deviceGlance(name) {
  const device = deviceInfo(name);
  if (!device) return null;
  const live = isLive(device);
  const jacks = deviceJacks(device);
  return {
    heading: name,
    kind: `${device.kind}${live ? '' : ' · not plugged in'}`,
    body: html`${face({ name, kind: device.kind, device: true, missing: !live, jacks: jacks.length ? jacks : gearJacks(device.kind, device.offers) })}
      ${line(GEAR[device.kind])}${facts([['looks for', device.looks_for], ['connected as', device.connected || 'nothing']])}`,
  };
}

function otherGlance(other) {
  const name = partLabel(other);
  return {
    heading: other.group && other.group !== other.name ? `${other.group} · ${name}` : other.name,
    kind: `${other.kind} · plugged in`,
    body: html`${face({ name, kind: other.kind, device: true, jacks: gearJacks(other.kind) })}${line(GEAR[other.kind])}
      ${facts([['the system calls it', other.name], ...(other.group && other.group !== other.name ? [['part of', other.group]] : []), ...(other.model ? [['model', other.model]] : [])])}`,
  };
}

// What placing a piece of gear adds, a box for each part, and the parts
// it leaves out.
function gearGlance(gear) {
  if (gear.parts.length === 1) return otherGlance(gear.parts[0].other);
  const plan = gearPlan(gear);
  const left = gear.parts.map((p) => p.other).filter((o) => !usedAs(o) && !plan.some((p) => p.other === o));
  return {
    heading: gear.name,
    kind: `${gear.model ? `${gear.model} · ` : ''}plugged in`,
    body: html`<p class="about">${plan.length ? `Placing it adds ${plan.length === 1 ? 'a box' : `${plan.length} boxes`}:` : 'The project uses it already.'}</p>
      ${plan.length ? facts(plan.map(({ other, name }) => [name, partLabel(other)])) : ''}
      ${left.length ? html`<p class="hint">Also there, in the finder: ${left.map(partLabel).join(', ')}.</p>` : ''}`,
  };
}

function presetGlance(preset, later) {
  const kind = S.kinds.find((k) => k.kind === preset.kind);
  if (!presetModules.has(preset.name)) {
    presetModules.set(preset.name, null);
    patch.preset(preset.name).then((found) => {
      presetModules.set(preset.name, found.module);
      later?.();
    }).catch(() => presetModules.delete(preset.name));
  }
  const module = presetModules.get(preset.name);
  const settings = module ? Object.entries(module).filter(([name]) => name !== 'kind') : [];
  return {
    heading: preset.name,
    kind: `${preset.factory ? 'Trama\'s' : 'your'} preset · ${preset.kind}`,
    body: html`${face({ name: preset.name, kind: preset.kind, jacks: kind ? faceJacks(kind) : [] })}${line(kind && kind.about)}
      ${module ? facts(settings.map(([name, value]) => [name, plain(value)])) : html`<p class="hint">Reading…</p>`}`,
  };
}

// ---------- beside a row of the list ----------

const DELAY = 450;
// Between the panel and the sheet.
const GAP = 24;
const MARGIN = 16;

const sheet = $('#glance');
let waiting = null;
let showing = null;

// Shows `item` beside `row` once the pointer has rested on it.
export function glanceAt(row, item) {
  if (showing === row) return;
  hideGlance();
  waiting = setTimeout(() => show(row, item), DELAY);
}

function show(row, item) {
  const glance = glanceOf(item, () => showing === row && show(row, item));
  if (!glance) return;
  const again = showing === row;
  showing = row;
  sheet.setAttribute('heading', glance.heading);
  sheet.setAttribute('kind', glance.kind);
  fill(sheet, glance.body);
  sheet.hidden = false;
  const r = row.getBoundingClientRect();
  const left = r.right + GAP;
  const top = Math.max(MARGIN, Math.min(r.top - MARGIN, innerHeight - sheet.offsetHeight - MARGIN));
  sheet.style.left = `${left}px`;
  sheet.style.top = `${top}px`;
  sheet.point(r.right, r.top + r.height / 2, '');
  if (!again) sheet.reveal();
}

export function hideGlance() {
  clearTimeout(waiting);
  showing = null;
  sheet.hidden = true;
}
