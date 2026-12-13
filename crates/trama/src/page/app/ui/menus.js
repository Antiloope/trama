// SPDX-License-Identifier: GPL-3.0-or-later

// The menus of the canvas, each a <t-menu>:
//
// - a box, on right click or with the menu key: Rename, Preset ›,
//   Duplicate, Learn a control ›, Remove; a device's: Rename, Replace ›,
//   Remove;
// - a cable, on right click: Light back, Disconnect;
// - the jacks a cable can go to, with Enter on a jack, which connects the
//   one chosen; Space on a jack does what a click does, and so does Enter
//   on a folded group that is not one end;
// - Preset and Replace, from the detail's buttons.

import { S, V, changed } from '../core/store.js';
import { canMeet, cableOf, deviceInfo, groupPoints, isDevice, isLive, isSoundCard, lightBack, lightsOf, ownerOf, partOf } from '../core/patch.js';
import { $, $$ } from '../lib/html.js';
import { ENDS, chooseJack, drop, endOf } from './canvas.js';
import { savePreset } from './dialogs/presets.js';
import { rename } from './rename.js';
import {
  disconnect, duplicate, forgetPresets, learn, lightBackTo, presets, removeBox, replace, replacements, usePreset,
} from './edit.js';
import { say } from './messages.js';

const REPLACEABLE = ['grid', 'gamepad', 'midi-synth', 'midi-controller'];

const world = $('#world');
const layer = $('#cables');
const menu = document.createElement('t-menu');
document.body.append(menu);

// Opens the menu with `items` at a point of the window or below an
// element.
function open(items, at, fromKeyboard = false) {
  if (menu.open) menu.close(false);
  menu.items = items;
  if (at instanceof Element) menu.openBelow(at, fromKeyboard);
  else menu.openAt(at.x, at.y, fromKeyboard);
}

const select = (selected) => {
  V.selected = selected;
  changed('page');
};

// ---------- boxes ----------

// The items of the Preset › submenu of module `name`.
async function presetItems(name) {
  const kind = (S.modules.get(name) || {}).kind;
  const own = (await presets()).filter((p) => p.kind === kind);
  return [
    ...(own.length
      ? own.map((p) => ({ label: `${p.name}${p.factory ? " · Trama's" : ''}`, run: () => usePreset(p.name, name) }))
      : [{ label: `No preset of a ${kind}`, disabled: true }]),
    '-',
    { label: 'Save as a preset…', run: async () => { if (await savePreset(name)) forgetPresets(); } },
  ];
}

// The items of the Replace › submenu of device `name`.
async function replaceItems(name) {
  const device = deviceInfo(name);
  const others = (await replacements(name, device.kind)) || [];
  return others.length
    ? others.map((o) => ({ label: o.part || o.name, run: () => replace(name, o.name) }))
    : [{ label: `No other ${device.kind} is plugged in`, disabled: true }];
}

async function boxItems(name) {
  if (isDevice(name)) {
    const device = deviceInfo(name);
    if (!device) return [];
    const items = isSoundCard(name) ? [] : [{ label: 'Rename', run: () => rename(name) }];
    if (REPLACEABLE.includes(device.kind)) items.push({ label: isLive(device) ? 'Replace' : 'Use another device', items: await replaceItems(name) });
    // The system's own sound card is no device of the project.
    if (!isSoundCard(name) || S.devices.has(name)) {
      if (items.length) items.push('-');
      items.push({ label: 'Remove', keys: 'backspace', danger: true, run: () => removeBox(name) });
    }
    return items;
  }
  const module = S.modules.get(name);
  if (!module) return [];
  const controls = ((module.ports && module.ports.inputs) || []).filter((p) => p.kind === 'control');
  const main = name === 'clock';
  return [
    ...(main ? [] : [{ label: 'Rename', run: () => rename(name) }, { label: 'Preset', items: await presetItems(name) }, { label: 'Duplicate', keys: 'mod+d', run: () => duplicate(name) }]),
    controls.length
      ? { label: 'Learn a control', items: controls.map((p) => ({ label: p.name, run: () => learn(`${name}.${p.name}`) })) }
      : { label: 'Learn a control', disabled: true },
    ...(main ? [] : ['-', { label: 'Remove', keys: 'backspace', danger: true, run: () => removeBox(name) }]),
  ];
}

export async function boxMenu(name, at, fromKeyboard) {
  const items = await boxItems(name);
  if (items.length) open(items, at, fromKeyboard);
}

export async function presetMenu(name, below) {
  open(await presetItems(name), below, true);
}

export async function replaceMenu(name, below) {
  open(await replaceItems(name), below, true);
}

// ---------- cables ----------

function cableMenu(text, at) {
  const cable = cableOf(text);
  if (!cable) return;
  const c = cable.connections[0];
  const lightable = cable.kind === 'control' && isDevice(c.from.of) && lightsOf(c.to.of).has(c.to.port);
  const lit = cable.connections.some(lightBack);
  open([
    ...(lightable ? [{ label: 'Light back', chosen: lit, run: () => lightBackTo(text, !lit) }, '-'] : []),
    { label: cable.connections.length > 1 ? `Disconnect all ${cable.connections.length}` : 'Disconnect', keys: 'backspace', danger: true, run: () => disconnect(text) },
  ], at);
}

// ---------- connecting from the keyboard ----------

// The jacks a cable from `jack` can go to, by box, to connect the one
// chosen.
export function connectMenu(jack) {
  const origin = endOf(jack);
  if (!origin) return;
  const seen = new Set();
  const byBox = new Map();
  for (const element of $$(ENDS, world)) {
    const end = endOf(element);
    const key = end && (end.point || end.group);
    if (!end || element === jack || seen.has(key) || !canMeet(origin, end)) continue;
    seen.add(key);
    const box = end.point ? ownerOf(end.point) : ownerOf(groupPoints(end.group, end.side)[0] || '');
    const label = end.point ? partOf(end.point) : `${end.group.slice(end.group.lastIndexOf(':') + 1)} ×${groupPoints(end.group, end.side).length}`;
    if (!byBox.has(box)) byBox.set(box, []);
    byBox.get(box).push({ label, run: () => drop(origin, end) });
  }
  const what = origin.point || jack.getAttribute('name');
  if (!byBox.size) {
    say(`Nothing on the canvas takes a cable from ${what}`, { problem: true });
    return;
  }
  const items = byBox.size === 1
    ? [...byBox].flatMap(([box, ends]) => ends.map((e) => ({ ...e, label: `${box}.${e.label}` })))
    : [...byBox].map(([box, ends]) => ({ label: box, items: ends }));
  open(items, jack, true);
}

// ---------- wiring ----------

const selectionOf = (name) => ({ type: isDevice(name) ? 'device' : 'module', box: name });

export function startMenus() {
  world.addEventListener('contextmenu', (event) => {
    const box = event.target.closest('t-box');
    if (!box) return;
    event.preventDefault();
    select(selectionOf(box.dataset.box));
    boxMenu(box.dataset.box, { x: event.clientX, y: event.clientY });
  });
  layer.addEventListener('menu', (event) => {
    select({ type: 'cable', text: event.detail.id });
    cableMenu(event.detail.id, event.detail);
  });
  world.addEventListener('keydown', (event) => {
    const jack = event.target.closest('t-jack');
    if (jack && (event.key === ' ' || (event.key === 'Enter' && !endOf(jack)))) {
      event.preventDefault();
      chooseJack(jack);
      return;
    }
    if (jack && event.key === 'Enter') {
      event.preventDefault();
      connectMenu(jack);
      return;
    }
    const box = event.target.localName === 't-box' ? event.target : null;
    if (!box) return;
    const name = box.dataset.box;
    if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
      event.preventDefault();
      select(selectionOf(name));
      boxMenu(name, box, true);
    } else if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      select(selectionOf(name));
    }
  });
}
