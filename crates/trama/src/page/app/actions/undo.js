// SPDX-License-Identifier: GPL-3.0-or-later

// Putting back what was removed or disconnected, for the Undo a message
// offers: what is about to go is kept first, as the requests that make
// it again.

import * as patch from './patch.js';
import { S } from '../core/store.js';
import { isDevice, placeOf } from '../core/patch.js';

const reverse = (a, b) => a.from.text === b.to.text && a.to.text === b.from.text;

// `connections`, and the lights that come back along them, as requests
// that connect them again. A light back is made with the control it
// lights.
export function remember(connections) {
  const all = new Map();
  for (const c of connections) {
    all.set(c.text, c);
    for (const back of S.connections.filter((x) => reverse(x, c))) all.set(back.text, back);
  }
  const list = [...all.values()];
  const isBack = (c) => !isDevice(c.from.of) && isDevice(c.to.of) && list.some((x) => reverse(x, c));
  return list.filter((c) => !isBack(c)).map((c) => ({
    from: c.from.text,
    to: c.to.text,
    map: c.map || undefined,
    curve: c.curve || undefined,
    lights: list.some((x) => reverse(x, c)),
  }));
}

// Connects again what remember() kept, each on its own, so one refused
// does not stop the others.
export async function connectAgain(kept) {
  const made = [];
  let refused = 0;
  let why = '';
  for (const k of kept) {
    try {
      made.push(...(await patch.connect(k.from, k.to, { map: k.map, curve: k.curve, lights: k.lights })));
    } catch (error) {
      refused++;
      why = why || error.message;
    }
  }
  return { made, refused, why };
}

// Module `name` as it is now: its settings, its place and its
// connections.
export async function keepModule(name) {
  const module = await patch.settingsOf(name);
  return {
    name,
    module,
    place: placeOf(name),
    connections: remember(S.connections.filter((c) => c.from.of === name || c.to.of === name)),
  };
}

// Adds again a module keepModule() kept, where it was, with its
// connections.
export async function putBack(kept) {
  S.layout.set(kept.name, kept.place);
  try {
    await patch.add(kept.name, kept.module);
  } catch (error) {
    S.layout.delete(kept.name);
    throw error;
  }
  await patch.place(kept.name, kept.place);
  return connectAgain(kept.connections);
}
