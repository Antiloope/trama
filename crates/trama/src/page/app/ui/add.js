// SPDX-License-Identifier: GPL-3.0-or-later

// Placing a module or a device from the panel's list or the finder: it
// is added at once, with its kind's defaults or a preset, and a name of
// its own, and its box goes where the row was dropped, or where the
// finder says. Its settings and its name change afterwards, on the
// canvas.

import * as patch from '../actions/patch.js';
import { V, afterDraw, changed } from '../core/store.js';
import { freeName, gearName, gearPlan } from '../core/patch.js';
import { attempt } from './messages.js';
import { keepingChanges } from './project.js';

// Between the boxes of one piece of gear, one below the other.
const GEAR_GAP = 24;

// Adds a module of `kind` (one of GET /api/kinds) with its box at `at`,
// from `preset` when one is given. Answers its name, or null when it was
// not added.
export async function addModule(kind, at, { preset = '' } = {}) {
  let module = { kind: kind.kind };
  if (preset) {
    const found = await attempt(() => patch.preset(preset));
    if (!found) return null;
    module = found.module;
  }
  const name = freeName(kind.kind.split('-').pop());
  if ((await attempt(() => patch.add(name, module))) === undefined) return null;
  await placed(name, at, 'module');
  return name;
}

// Adds `other`, a device plugged in that the project does not use, with
// its box at `at`. Answers its name, or null when it was not added.
export async function addDevice(other, at) {
  const name = gearName(other);
  return (await useAll([{ other, name }], at))[0] || null;
}

// Adds the parts of `gear` (one of gearGroups()) that gearPlan() picks,
// each a device of the project with a box of its own, the first at `at`
// and the others below it. Answers the first one's name, or null.
export async function addGear(gear, at) {
  return (await useAll(gearPlan(gear), at))[0] || null;
}

// Adds each of `parts` ({ other, name }) until one is refused, and
// answers the names added.
async function useAll(parts, at) {
  const added = [];
  for (const { other, name } of parts) {
    const done = await keepingChanges((discard) => patch.use(name, deviceOf(other), discard), 'add it');
    if (done === undefined) break;
    added.push(name);
  }
  let y = at.y;
  for (const name of added) {
    await placed(name, { x: at.x, y }, 'device');
    await new Promise((drawn) => afterDraw(drawn));
    const box = document.querySelector(`t-box[data-box="${CSS.escape(name)}"]`);
    y += (box ? box.offsetHeight : 120) + GEAR_GAP;
  }
  return added;
}

// What gear.yaml says of `other`, a device plugged in.
function deviceOf(other) {
  if (other.kind === 'grid') return { kind: 'grid', model: other.model, port: other.name };
  if (['gamepad', 'audio-output', 'audio-input'].includes(other.kind)) return { kind: other.kind, device: other.name };
  return { kind: other.kind, port: other.name };
}

// Puts the new box at `at` and selects it.
async function placed(name, at, type) {
  V.selected = { type, box: name };
  await attempt(() => patch.place(name, at));
  changed('page');
  afterDraw(() => document.querySelector(`t-box[data-box="${CSS.escape(name)}"]`)?.scrollIntoView({ block: 'nearest', inline: 'nearest' }));
}
