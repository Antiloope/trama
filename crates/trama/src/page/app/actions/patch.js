// SPDX-License-Identifier: GPL-3.0-or-later

// What the page asks of the patch: modules and devices, connections,
// places on the canvas, presets and controls. Connections the server
// makes are kept at once, so a cable shows before its change arrives.

import { get, post } from '../core/api.js';
import { S, keepConnections } from '../core/store.js';

export const add = (name, module) => post('/api/add', { name, module });
export const remove = (name, discard) => post('/api/remove', { name, discard: Boolean(discard) });
export const use = (name, device, discard) => post('/api/use', { name, device, discard: Boolean(discard) });
export const replace = (name, other, discard) => post('/api/replace', { name, with: other, discard: Boolean(discard) });
export const devices = () => get('/api/devices');
// Makes synth `device` listen on MIDI channel `number`, 1 to 16.
export const channel = (device, number) => post('/api/channel', { device, channel: number });
// Plays middle C on synth `device` for a second on channel `number`.
export const probe = (device, number) => post('/api/probe', { device, channel: number });
export const rename = (name, to) => post('/api/rename', { name, to });
// Gives module `module` the settings in `settings`, named as `add` takes
// them; the others stay as they are.
export const configure = (module, settings) => post('/api/configure', { module, settings });
// A module's settings, as `add` takes them.
export const settingsOf = async (name) => (await get(`/api/modules/${encodeURIComponent(name)}`)).module;

export function place(name, at) {
  const x = Math.round(at.x);
  const y = Math.round(at.y);
  S.layout.set(name, { x, y });
  return post('/api/layout', { name, x, y });
}

// Connects one cable; `extra` holds a transform, or `lights: false`.
export async function connect(from, to, extra) {
  const answer = await post('/api/connect', { from, to, lights: true, ...(extra || {}) });
  keepConnections(answer.connections);
  return answer.connections;
}

// One request for each cable, so the server refuses each on its own: what
// went through, how many were refused, and why the first was.
export async function connectMany(pairs) {
  const made = [];
  let refused = 0;
  let why = '';
  for (const [from, to] of pairs) {
    try {
      made.push(...(await connect(from, to)));
    } catch (error) {
      refused++;
      why = why || error.message;
    }
  }
  return { made, refused, why };
}

// Disconnects `connections`, and with `lights` the lights that came back
// along them. Answers what it disconnected.
export async function disconnect(connections, lights = true) {
  const gone = [];
  for (const c of connections) {
    if (!S.connections.some((x) => x.text === c.text)) continue;
    const answer = await post('/api/disconnect', { from: c.from.text, to: c.to.text, lights });
    const texts = new Set([c.text, ...((answer && answer.connections) || []).map((x) => x.text)]);
    gone.push(...S.connections.filter((x) => texts.has(x.text)));
    S.connections = S.connections.filter((x) => !texts.has(x.text));
  }
  return gone;
}

// Waits for a control of the project to move, and connects it to `to`.
export async function learn(to, signal) {
  const answer = await post('/api/learn', { to, lights: true }, signal);
  keepConnections(answer.connections);
  return answer.connections;
}

export const control = (module, input, action, extra) => post('/api/control', { module, input, ...(extra || {}), action });

// Presses and lets go, as a button would.
export async function press(module, input) {
  await control(module, input, { press: { velocity: 1.0 } });
  await control(module, input, 'release');
}

export const presets = async () => (await get('/api/presets')).presets;
export const preset = (name) => get(`/api/presets/${encodeURIComponent(name)}`);
export const savePreset = (module, name) => post('/api/save-preset', { module, preset: name });
export const usePreset = (name, module) => post('/api/use-preset', { preset: name, module });
