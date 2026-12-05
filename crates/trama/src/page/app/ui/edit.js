// SPDX-License-Identifier: GPL-3.0-or-later

// What the person does to the patch from the detail, the menus and the
// keys: removing and duplicating boxes, disconnecting cables, learning a
// control, connecting the main clock, replacing a device and presets.
// Removing a module and disconnecting cables say so with an Undo, which
// puts back what went.

import * as patch from '../actions/patch.js';
import * as undo from '../actions/undo.js';
import { S, V, afterDraw, changed } from '../core/store.js';
import { cableOf, freeName, lightBack, mainClockOutput, needsClock, ownerOf, partOf, placeOf, portOf } from '../core/patch.js';
import { $ } from '../lib/html.js';
import { confirm } from './dialogs/dialog.js';
import { attempt, refused, say } from './messages.js';
import { keepingChanges } from './project.js';

const LEARN_SECONDS = 30;
// Between a box and its copy.
const APART = 48;

const select = (selected) => {
  V.selected = selected;
  changed('page');
};

const plural = (count, one) => `${count} ${one}${count === 1 ? '' : 's'}`;

// Says what was put back, or why some was not.
function putBackSaid({ made, refused: none, why }, what) {
  if (none) say(`${made.length} put back, ${none} refused: ${why}`, { problem: true });
  else say(`Put back ${what}`);
}

// ---------- boxes ----------

// Removes module or device `name`. A module goes at once, with an Undo; a
// device asks first, as nothing puts it back.
export async function removeBox(name) {
  if (name === 'clock') return;
  if (S.modules.has(name)) {
    const kept = await attempt(() => undo.keepModule(name));
    if (!kept) return;
    const done = await keepingChanges((discard) => patch.remove(name, discard), 'remove it');
    if (done === undefined) return;
    if (V.selected && V.selected.box === name) V.selected = null;
    changed('patch');
    say(`Removed ${name}`, { action: { label: 'Undo', run: () => putBackModule(kept) } });
    return;
  }
  const count = S.connections.filter((c) => c.from.of === name || c.to.of === name).length;
  const sure = await confirm({
    heading: `Remove ${name} from the project?`,
    lead: count ? `Its ${plural(count, 'connection')} go too.` : 'Nothing is connected to it.',
    label: 'Remove',
  });
  if (!sure) return;
  const done = await keepingChanges((discard) => patch.remove(name, discard), 'remove it');
  if (done === undefined) return;
  if (V.selected && V.selected.box === name) V.selected = null;
  changed('patch');
  say(`Removed ${name}`);
}

async function putBackModule(kept) {
  const done = await attempt(() => undo.putBack(kept));
  if (!done) return;
  V.selected = { type: 'module', box: kept.name };
  changed('patch');
  putBackSaid(done, kept.name);
}

// Adds a copy of module `name`, with its settings, beside it.
export async function duplicate(name) {
  if (!S.modules.has(name) || name === 'clock') return;
  const module = await attempt(() => patch.settingsOf(name));
  if (!module) return;
  const copy = freeName(name.replace(/-\d+$/, ''));
  const at = placeOf(name);
  const box = $(`t-box[data-box="${CSS.escape(name)}"]`);
  const place = { x: at.x + ((box && box.offsetWidth) || 220) + APART, y: at.y };
  // Placed before it arrives, so the boxes with no place of their own
  // stay where they are.
  S.layout.set(copy, place);
  if ((await attempt(() => patch.add(copy, module))) === undefined) {
    S.layout.delete(copy);
    return;
  }
  V.selected = { type: 'module', box: copy };
  await attempt(() => patch.place(copy, place));
  changed('patch');
  afterDraw(() => $(`t-box[data-box="${CSS.escape(copy)}"]`)?.scrollIntoView({ block: 'nearest', inline: 'nearest' }));
  say(`Duplicated ${name} as ${copy}`);
}

// Connects the main clock to every clock input of `name` that has none,
// or to `point` alone.
export async function connectClock(name, point) {
  const from = mainClockOutput();
  if (!from) {
    say('The main clock has no clock output', { problem: true });
    return;
  }
  const pairs = (point ? [point] : needsClock(name)).map((to) => [from, to]);
  const { made, refused: none, why } = await patch.connectMany(pairs);
  changed('patch');
  if (none) say(`${made.length} connected, ${none} refused: ${why}`, { problem: true });
  else if (made.length) say(`Connected ${made[0].text}`);
}

// Uses `other`, a device plugged in of its kind, as device `name`.
export async function replace(name, other) {
  const done = await keepingChanges((discard) => patch.replace(name, other, discard), 'replace it');
  if (done !== undefined) say(`${name} is now ${other}`);
}

// The devices plugged in that could stand in for device `name`.
export async function replacements(name, kind) {
  const answer = await attempt(patch.devices);
  return answer ? answer.others.filter((o) => o.kind === kind && o.name !== name) : null;
}

// ---------- presets ----------

let presetList = null;

// Every preset, asked for once and again after one is saved.
export async function presets() {
  presetList = presetList || (await attempt(patch.presets));
  return presetList || [];
}

export async function usePreset(preset, module) {
  if ((await attempt(() => patch.usePreset(preset, module))) === undefined) return;
  say(`${module} plays the preset ${preset}`);
  changed('settings');
}

export function forgetPresets() {
  presetList = null;
}

// ---------- cables ----------

// Disconnects the cable that draws connection `text`, all it carries,
// with an Undo.
export async function disconnect(text) {
  const cable = cableOf(text);
  if (!cable) return;
  const kept = undo.remember(cable.connections);
  const gone = await attempt(() => patch.disconnect(cable.connections));
  if (gone === undefined) return;
  if (V.selected && V.selected.type === 'cable') V.selected = null;
  changed('patch');
  const n = cable.connections.length;
  offerUndo(`Disconnected ${n === 1 ? cable.connections[0].text : plural(n, 'cable')}`, kept);
}

// Says `text` with an Undo that connects again what undo.remember() kept.
export function offerUndo(text, kept) {
  say(text, {
    action: {
      label: 'Undo',
      async run() {
        const done = await undo.connectAgain(kept);
        if (done.made.length) select({ type: 'cable', text: done.made[0].text });
        changed('patch');
        putBackSaid(done, kept.length === 1 ? 'the cable' : 'the cables');
      },
    },
  });
}

// Connects or disconnects the lights back along the cable `text`.
export async function lightBackTo(text, on) {
  const cable = cableOf(text);
  if (!cable) return;
  for (const c of cable.connections) {
    const back = lightBack(c);
    if (on && !back) await attempt(() => patch.connect(c.from.text, c.to.text, { lights: true, map: c.map, curve: c.curve }));
    if (!on && back) await attempt(() => patch.disconnect([back], false));
  }
  changed('patch');
}

// Gives connection `c` the transform `map` and `curve`, or none.
export async function transform(c, map, curve) {
  await attempt(() => patch.connect(c.from.text, c.to.text, { map, curve, lights: false }));
  changed('patch');
}

// ---------- learning ----------

// Waits for a control of the project to move, and connects it to `to`.
export async function learn(to) {
  if (V.learning) return;
  const port = portOf(ownerOf(to), partOf(to), 'inputs');
  const abort = new AbortController();
  let left = LEARN_SECONDS;
  const text = () => `Learning ${to}: move a control · ${left} s`;
  const message = say(text(), { live: true, action: { label: 'Cancel', run: () => abort.abort() } });
  V.learning = { to, shape: port && port.grid ? 'grid' : port && port.keyboard ? 'keyboard' : 'one', abort };
  const timer = setInterval(() => {
    left = Math.max(0, left - 1);
    message.element.firstChild.textContent = text();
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

export function cancelLearning() {
  if (V.learning) V.learning.abort.abort();
}
