// SPDX-License-Identifier: GPL-3.0-or-later

// What the page works out from the store to draw the patch: the boxes'
// jacks, the cables between them, where a drag of many cables lands, and
// what is wrong with a box.
// Everything here only reads the store; the server stays the one that
// decides, and refuses with its reason whatever the page got wrong.

import { S, V } from './store.js';
import { cells, zonePart, zoneText } from './zones.js';

const SOUND_CARD = ['audio-in', 'audio-out'];
const ZONES = 8;

export const ownerOf = (text) => text.slice(0, text.indexOf('.'));
export const partOf = (text) => text.slice(text.indexOf('.') + 1);
export const isDevice = (name) => S.devices.has(name) || SOUND_CARD.includes(name);
export const isSoundCard = (name) => SOUND_CARD.includes(name);

// The project's devices. The sound card's sides are boxes too, even when
// gear.yaml names neither; its input only once something uses it.
export function deviceList() {
  const list = [...S.devices.values()];
  const used = new Set(S.connections.flatMap((c) => [c.from.of, c.to.of]));
  for (const [name, kind] of [['audio-in', 'audio-input'], ['audio-out', 'audio-output']]) {
    if (S.devices.has(name) || (name === 'audio-in' && !used.has(name))) continue;
    const output = name === 'audio-out';
    const card = S.card;
    list.push({
      name,
      kind,
      looks_for: output ? "the system's default output" : "the system's default input",
      connected: card ? (output ? card.name : card.input && card.input.name) || null : null,
      offers: { channels: output ? (card ? card.channels : 2) : (card && card.input ? card.input.channels : 2) },
    });
  }
  return list;
}

// The gear plugged in that the project does not use, a piece of gear at a
// time, in the order the server lists it: { name, model, parts }, each
// part { other, index } with its place in S.others. The system's
// plumbing only with `showAll`, and gear that is nothing but plumbing
// last, as the server lists it.
export function gearGroups(showAll) {
  const groups = [];
  S.others.forEach((other, index) => {
    if (other.system && !showAll) return;
    const last = groups[groups.length - 1];
    if (last && last.name === other.group) last.parts.push({ other, index });
    else groups.push({ name: other.group, parts: [{ other, index }] });
  });
  for (const group of groups) group.model = group.parts.map((p) => p.other.model).find(Boolean) || null;
  return groups;
}

// The device of the project, if any, that uses `other` already.
export const usedAs = (other) => [...S.devices.values()].find((d) => d.kind === other.kind && d.connected === other.name) || null;

// What a part of a piece of gear is to Trama, in a word that ends its
// name: a MIDI controller's port is where MIDI comes in, a synth's where
// it goes out. A gamepad is named by its gear alone.
export const GEAR_ROLES = {
  grid: 'pads',
  gamepad: '',
  'midi-controller': 'midi-in',
  'midi-synth': 'midi-out',
  'audio-output': 'audio-out',
  'audio-input': 'audio-in',
};

// The same, for a person to read.
const ROLE_LABELS = {
  grid: 'pads',
  gamepad: 'controls',
  'midi-controller': 'MIDI in',
  'midi-synth': 'MIDI out',
  'audio-output': 'audio out',
  'audio-input': 'audio in',
};

// What `other`, a part of a piece of gear, is to Trama: MIDI in, audio
// out… with the name the system gives the part when the gear has more
// than one of that kind, such as audio in · Input 2.
export function partLabel(other) {
  const role = ROLE_LABELS[other.kind] || other.kind;
  const alike = S.others.filter((o) => o.group === other.group && o.kind === other.kind).length;
  return alike > 1 && other.part ? `${role} · ${other.part}` : role;
}

const isSoundCardKind = (kind) => kind === 'audio-output' || kind === 'audio-input';
const NAME_LENGTH = 32;

// `text` as the words of a name: lowercase letters and digits joined by
// dashes, starting with a letter, cut at a word so `room` letters are left.
function slug(text, room) {
  const words = text.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase()
    .split(/[^a-z0-9]+/).filter(Boolean);
  if (words.length && /^[0-9]/.test(words[0])) words.unshift('device');
  let name = '';
  for (const word of words) {
    const longer = name ? `${name}-${word}` : word;
    if (longer.length > room) break;
    name = longer;
  }
  return name || 'device';
}

// The name a part of the gear `group` gets when it is added: the sound
// card's sides have theirs; anything else is the gear's name and its role,
// such as my-synth-midi-in, made free among the project's names and
// `taken`.
export function gearName(other, taken = new Set()) {
  if (isSoundCardKind(other.kind)) return GEAR_ROLES[other.kind];
  const role = GEAR_ROLES[other.kind] ?? '';
  const words = slug(other.group || other.name, NAME_LENGTH - (role ? role.length + 1 : 0) - 3);
  const base = role ? `${words}-${role}` : words;
  const busy = (name) => taken.has(name) || freeName(name) !== name;
  let name = base;
  for (let i = 2; busy(name); i++) name = `${base}-${i}`;
  return name;
}

// The parts of `gear` (one of gearGroups()) that placing it adds, each
// { other, name }: the part a model's adapter talks to, when there is
// one, as the gear's other ports are for other programs; otherwise every
// MIDI port and gamepad, and the first output and input of a sound card
// whose names the project does not use yet. Parts the project uses
// already are left out.
export function gearPlan(gear) {
  const sides = new Set();
  const keeps = (other) => {
    if (gear.model) return Boolean(other.model);
    if (!isSoundCardKind(other.kind)) return true;
    const side = GEAR_ROLES[other.kind];
    if (sides.has(side) || S.devices.has(side)) return false;
    sides.add(side);
    return true;
  };
  const taken = new Set();
  return gear.parts.map((p) => p.other).filter((other) => !usedAs(other) && keeps(other)).map((other) => {
    const name = gearName(other, taken);
    taken.add(name);
    return { other, name };
  });
}

export const deviceInfo = (name) => deviceList().find((d) => d.name === name);
export const isLive = (device) => device.kind === 'audio-output' || Boolean(device.connected);

export function portOf(module, port, side) {
  const found = S.modules.get(module);
  if (!found || !found.ports) return null;
  return found.ports[side].find((p) => p.name === port) || null;
}

// The names of a module's light outputs: each lights the control
// connected to the input of the same name.
export function lightsOf(module) {
  const found = S.modules.get(module);
  if (!found || !found.ports) return new Set();
  return new Set(found.ports.outputs.filter((p) => p.kind === 'lights').map((p) => p.name));
}

// The group a port is shown in, folded into one jack until unfolded: many
// audio ports, or many inputs that take a value.
export function groupOf(module, port, side) {
  const found = S.modules.get(module);
  if (!found || !found.ports) return null;
  return groupAmong(found.ports[side], port, side);
}

// The group `port` is shown in among `ports`, all of one `side`.
function groupAmong(ports, port, side) {
  if (port.kind === 'audio' && ports.filter((p) => p.kind === 'audio').length > 4) return side === 'inputs' ? 'audio in' : 'audio out';
  const valued = ports.filter((p) => p.kind === 'control' && p.span && !p.grid);
  if (side === 'inputs' && port.kind === 'control' && port.span && !port.grid && valued.length > 6) return 'settings';
  return null;
}

// The jacks of a box with `ports` (a kind's, or a module's), every group
// folded, for a face that only shows them.
export function faceJacks(ports) {
  const jacks = [];
  for (const side of ['inputs', 'outputs']) {
    const dir = side === 'inputs' ? 'in' : 'out';
    const groups = new Map();
    for (const port of (ports && ports[side]) || []) {
      if (side === 'outputs' && port.kind === 'lights') continue;
      const group = groupAmong(ports[side], port, side);
      if (!group) jacks.push({ dir, kind: port.kind, name: port.name });
      else groups.set(group, [...(groups.get(group) || []), port]);
    }
    for (const [group, folded] of groups) jacks.push({ dir, kind: folded[0].kind, name: group, count: folded.length });
  }
  return jacks;
}

// The colours of the jacks of a box with `ports`, as a row of a list shows
// them: "in:notes in:control out:audio".
export function jackColours(ports) {
  const seen = new Set();
  for (const jack of faceJacks(ports)) seen.add(`${jack.dir}:${jack.kind}`);
  return [...seen].sort((a, b) => (a.startsWith('in') === b.startsWith('in') ? 0 : a.startsWith('in') ? -1 : 1)).join(' ');
}

// The jacks of each kind of device, as its face shows them before it is
// in the project.
const GEAR = {
  grid: [['out', 'control', 'pads'], ['in', 'lights', 'lights']],
  gamepad: [['out', 'control', 'controls']],
  'midi-controller': [['out', 'control', 'controls']],
  'midi-synth': [['in', 'notes', 'midi']],
  'audio-output': [['in', 'audio', 'channels']],
  'audio-input': [['out', 'audio', 'channels']],
};

// The jacks of a device of `kind`, with what it `offers` when that is
// known. A MIDI controller with lights takes them back.
export function gearJacks(kind, offers = {}) {
  const jacks = (GEAR[kind] || []).map(([dir, jackKind, name]) => ({ dir, kind: jackKind, name }));
  if (kind === 'midi-controller' && offers && offers.lights) jacks.push({ dir: 'in', kind: 'lights', name: 'lights' });
  return jacks;
}

export const gearColours = (kind, offers) => gearJacks(kind, offers).map((j) => `${j.dir}:${j.kind}`).join(' ');

const folded = (module, group) => !V.unfolded.has(`${module}:${group}`);

// The jack a cable to an input or from an output reaches: its own, or its
// folded group's.
export function inAnchor(module, port) {
  const definition = portOf(module, port, 'inputs');
  const group = definition && groupOf(module, definition, 'inputs');
  return group && folded(module, group) ? `group-in:${module}:${group}` : `in:${module}.${port}`;
}
export function outAnchor(module, port) {
  const definition = portOf(module, port, 'outputs');
  const group = definition && groupOf(module, definition, 'outputs');
  return group && folded(module, group) ? `group-out:${module}:${group}` : `out:${module}.${port}`;
}

// The points of a device that connections use, sorted as they are
// written, and the points that take what is sent to it.
export function devicePoints(device) {
  const sources = new Map();
  const sinks = [];
  const channels = (device.offers && device.offers.channels) || 0;
  if (device.kind === 'audio-input') for (let c = 1; c <= channels; c++) sources.set(`${device.name}.${c}`, null);
  else if (device.kind === 'audio-output') for (let c = 1; c <= channels; c++) sinks.push(`${device.name}.${c}`);
  else if (device.kind === 'midi-synth') sinks.push(`${device.name}.midi`);
  else {
    for (const c of S.connections) {
      if (c.from.of === device.name) sources.set(c.from.text, c.from);
      if (c.to.of === device.name && !isDevice(c.from.of)) sources.set(c.to.text, c.to);
    }
  }
  const order = ['pads', 'pad', 'row-buttons', 'row-button', 'keys', 'key', 'knob', 'bend', 'control'];
  const rank = (point) => order.indexOf(point ? point.is : '');
  const sorted = [...sources.entries()].sort((a, b) => rank(a[1]) - rank(b[1]) || a[0].localeCompare(b[0], undefined, { numeric: true }));
  return { sources: sorted, sinks };
}

// Which zone token colours each connected zone of a grid's pads.
export function zoneColours(device) {
  const colours = new Map();
  let index = 0;
  for (const [text, point] of devicePoints(device).sources) {
    if (point && cells(point)) colours.set(text, `zone-${(index++ % ZONES) + 1}`);
  }
  return colours;
}

// The clock inputs of a module that nothing feeds: without a clock, it
// does not play.
export function needsClock(name) {
  const module = S.modules.get(name);
  if (!module || !module.ports) return [];
  return module.ports.inputs
    .filter((p) => p.kind === 'clock')
    .map((p) => `${name}.${p.name}`)
    .filter((point) => !S.connections.some((c) => c.to.text === point));
}

// ---------- what a box is doing, and what is wrong with it ----------

const escapeRegExp = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

// The server's warnings about box `name`: those that start with its name,
// or say what of it they are about ("clip 2 of track 1 of loops").
export function warningsOf(name) {
  const about = new RegExp(`(^|^device | of )${escapeRegExp(name)}([ :,(]|$)`);
  return S.warnings.filter((warning) => about.test(warning));
}

// The warnings about no box, for the whole page.
export function looseWarnings() {
  const names = [...S.modules.keys(), ...deviceList().map((d) => d.name)];
  return S.warnings.filter((warning) => !names.some((name) => warningsOf(name).includes(warning)));
}

// What a module is doing, in a word or two: a clock or what follows one
// plays or is stopped, a recorder records.
export function stateOf(name) {
  const module = S.modules.get(name);
  if (!module) return '';
  const playing = [...S.transport.values()].some((t) => t.playing);
  if (module.kind === 'clock') return (S.transport.get(name) || {}).playing ? 'playing' : 'stopped';
  if (module.kind === 'recorder') return S.takes.get(name) || 'stopped';
  if (needsClock(name).length) return 'no clock';
  const follows = S.connections.some((c) => c.to.of === name && (portOf(name, c.to.port, 'inputs') || {}).kind === 'clock');
  if (!follows) return '';
  return playing ? 'playing' : 'stopped';
}

// The main clock's clock output, which a module with no clock can take.
export function mainClockOutput() {
  const port = ((S.modules.get('clock') || {}).ports || { outputs: [] }).outputs.find((p) => p.kind === 'clock');
  return port ? `clock.${port.name}` : null;
}

const pointOfConnection = (text) => {
  const c = S.connections.find((x) => x.from.text === text || x.to.text === text);
  return c ? (c.from.text === text ? c.from : c.to) : null;
};

// What a point of a device is, in words.
export function describe(text) {
  const zone = V.zone && zoneText() === text ? zonePart() : pointOfConnection(text);
  if (!zone) return isDevice(ownerOf(text)) ? 'a control of a device' : 'a port of a module';
  switch (zone.is) {
    case 'pads': return `a zone: the pads of rows ${zone.rows[0]} to ${zone.rows[1]}, columns ${zone.columns[0]} to ${zone.columns[1]}`;
    case 'pad': return `the pad in row ${zone.row}, column ${zone.column}`;
    case 'row-buttons': return `the buttons beside rows ${zone.rows[0]} to ${zone.rows[1]}`;
    case 'row-button': return `the button beside row ${zone.row}`;
    case 'keys': return `keys ${zone.notes[0]} to ${zone.notes[1]} on MIDI channel ${zone.channel}`;
    case 'key': return `key ${zone.note} on MIDI channel ${zone.channel}`;
    case 'knob': return `control change ${zone.number} on MIDI channel ${zone.channel}`;
    case 'bend': return `the pitch bend wheel on MIDI channel ${zone.channel}`;
    case 'midi': return "the device's MIDI input: notes and MIDI clock";
    case 'channel': return `channel ${zone.channel} of the sound card`;
    case 'control': return `the control called ${zone.name}`;
    default: return `${zone.port}, a port of ${ownerOf(text)}`;
  }
}

// What a control travels, for a transform's defaults.
export function travel(point) {
  if (point.is === 'bend') return [-1, 1];
  if (point.is === 'knob') return [0, 1];
  if (point.is === 'control' && /stick/.test(point.name)) return [-1, 1];
  if (point.is === 'control' && /trigger/.test(point.name)) return [0, 1];
  return null;
}

// ---------- cables ----------

// The cables to draw: the connections between the same two jacks, of the
// same kind, are one cable; a press and its light back are one cable
// that is `lit`; a light alone is `lightOnly`.
export function cables() {
  const found = new Map();
  const paired = new Set();
  const C = S.connections;
  for (const c of C) {
    if (paired.has(c)) continue;
    const fromDevice = isDevice(c.from.of);
    const toDevice = isDevice(c.to.of);
    let a;
    let b;
    let kind;
    let lit = false;
    let lightOnly = false;
    let missing = false;
    if (fromDevice && !toDevice) {
      a = `device:${c.from.text}`;
      b = inAnchor(c.to.of, c.to.port);
      kind = (portOf(c.to.of, c.to.port, 'inputs') || { kind: 'control' }).kind;
      const back = C.find((x) => x.from.text === c.to.text && x.to.text === c.from.text);
      if (back) {
        paired.add(back);
        lit = true;
      }
      const device = deviceInfo(c.from.of);
      missing = Boolean(device) && !isLive(device);
    } else if (!fromDevice && toDevice) {
      const output = portOf(c.from.of, c.from.port, 'outputs');
      const isLight = output ? output.kind === 'lights' : !['midi', 'channel'].includes(c.to.is);
      const device = deviceInfo(c.to.of);
      missing = Boolean(device) && !isLive(device);
      if (isLight) {
        if (C.some((x) => x.from.text === c.to.text && x.to.text === c.from.text)) continue;
        a = `device:${c.to.text}`;
        b = inAnchor(c.from.of, c.from.port);
        kind = 'lights';
        lightOnly = true;
      } else {
        a = outAnchor(c.from.of, c.from.port);
        b = `sink:${c.to.text}`;
        kind = output ? output.kind : 'notes';
      }
    } else if (fromDevice && toDevice) {
      a = `device:${c.from.text}`;
      b = `sink:${c.to.text}`;
      kind = 'audio';
    } else {
      a = outAnchor(c.from.of, c.from.port);
      b = inAnchor(c.to.of, c.to.port);
      kind = (portOf(c.from.of, c.from.port, 'outputs') || { kind: 'audio' }).kind;
    }
    const key = [a, b, kind, lit, lightOnly].join('|');
    if (!found.has(key)) found.set(key, { key, a, b, kind, lit, lightOnly, missing, connections: [] });
    found.get(key).connections.push(c);
  }
  return [...found.values()];
}

// The cable that draws the connection `text`, or its light back.
export function cableOf(text) {
  const all = cables();
  return all.find((w) => w.connections.some((c) => c.text === text))
    || all.find((w) => w.lit && w.connections.some((c) => S.connections.some((x) => x.text === text && x.from.text === c.to.text && x.to.text === c.from.text)));
}

// The light that comes back along connection `c`, if there is one.
export const lightBack = (c) => S.connections.find((x) => x.from.text === c.to.text && x.to.text === c.from.text);

// ---------- jacks ----------

const connectedTo = (point) => S.connections.some((c) => c.to.text === point);
const connectedFrom = (point) => S.connections.some((c) => c.from.text === point);

// The jacks along the strip of module `name`: inputs, then outputs, a
// folded group as one jack. Light outputs have none: their cables go back
// to the control connected to the input of the same name.
export function moduleJacks(name) {
  const module = S.modules.get(name);
  if (!module || !module.ports) return [];
  const jacks = [];
  for (const side of ['inputs', 'outputs']) {
    const dir = side === 'inputs' ? 'in' : 'out';
    const endSide = side === 'inputs' ? 'receives' : 'sends';
    const groups = new Map();
    for (const port of module.ports[side]) {
      if (side === 'outputs' && port.kind === 'lights') continue;
      const group = groupOf(name, port, side);
      if (group) {
        if (!groups.has(group)) groups.set(group, []);
        groups.get(group).push(port);
        continue;
      }
      jacks.push(portJack(name, port, dir, endSide));
    }
    for (const [group, ports] of groups) {
      const key = `${name}:${group}`;
      if (!folded(name, group)) {
        // Where the group folds back, before its jacks.
        jacks.push({ dir, name: group, foldBack: key });
        for (const port of ports) jacks.push({ ...portJack(name, port, dir, endSide), fold: key });
        continue;
      }
      const points = ports.map((p) => `${name}.${p.name}`);
      jacks.push({
        dir,
        kind: ports[0].kind,
        name: group,
        count: ports.length,
        anchor: `group-${dir}:${key}`,
        // A folded group of audio is one end for a cable that carries all of it.
        end: ports[0].kind === 'audio' ? { side: endSide, group: key } : null,
        fold: key,
        connected: points.some(dir === 'in' ? connectedTo : connectedFrom),
      });
    }
  }
  return jacks;
}

function portJack(module, port, dir, side) {
  const point = `${module}.${port.name}`;
  return {
    dir,
    kind: port.kind,
    name: port.name,
    point,
    anchor: `${dir}:${point}`,
    end: { side, point },
    connected: dir === 'in' ? connectedTo(point) : connectedFrom(point),
  };
}

// The jacks of a device: what it sends (its controls connected, a zone
// being marked, or the sound card's input channels), then what it takes.
export function deviceJacks(device) {
  const { sources, sinks } = devicePoints(device);
  const colours = zoneColours(device);
  const audio = device.kind === 'audio-input';
  const jacks = sources.map(([text]) => sourceJack(text, audio, colours.get(text)));
  const zone = V.zone && V.zone.device === device.name ? zoneText() : null;
  if (zone && !sources.some(([text]) => text === zone)) jacks.push({ ...sourceJack(zone, false), pending: true });
  for (const text of sinks) {
    jacks.push({
      dir: 'in',
      kind: device.kind === 'audio-output' ? 'audio' : 'notes',
      name: partOf(text),
      point: text,
      anchor: `sink:${text}`,
      end: { side: 'receives', point: text },
      connected: connectedTo(text),
    });
  }
  return jacks;
}

function sourceJack(text, audio, colour) {
  return {
    dir: 'out',
    kind: audio ? 'audio' : 'control',
    colour,
    name: partOf(text),
    point: text,
    anchor: `device:${text}`,
    end: { side: 'sends', point: text },
    connected: S.connections.some((c) => c.from.text === text || c.to.text === text),
  };
}

// The named controls of a device that nothing uses, and the points typed
// for a MIDI controller, which become jacks once connected.
export function spareControls(device) {
  const { sources } = devicePoints(device);
  const used = (text) => sources.some(([t]) => t === text);
  const named = ((device.offers && device.offers.named) || []).map((n) => `${device.name}.${n}`);
  return [...named, ...(V.typed.get(device.name) || [])].filter((text) => !used(text));
}

// ---------- ends: what a drag of cables goes from and to ----------

// The points of a folded group.
export function groupPoints(key, side) {
  const cut = key.lastIndexOf(':');
  const module = key.slice(0, cut);
  const group = key.slice(cut + 1);
  const found = S.modules.get(module);
  if (!found || !found.ports) return [];
  const list = side === 'sends' ? 'outputs' : 'inputs';
  return found.ports[list].filter((p) => groupOf(module, p, list) === group).map((p) => `${module}.${p.name}`);
}

// The points an end brings to a cable: all of a folded group, or every
// point picked with Shift when this one is one of them.
export function reach(end) {
  if (end.group) return { points: groupPoints(end.group, end.side), many: true };
  const picked = V.picked[end.side];
  if (picked.length > 1 && picked.includes(end.point)) return { points: [...picked], many: true };
  return { points: [end.point], many: false };
}

// Where a run of cables goes on from an input: the inputs of its kind
// that follow in its module, or the channels of the sound card, which
// come round to the first after the last.
function inputsFrom(point) {
  const owner = ownerOf(point);
  if (isDevice(owner)) {
    const device = deviceInfo(owner);
    const channels = device && device.kind === 'audio-output' ? (device.offers && device.offers.channels) || 0 : 0;
    const list = Array.from({ length: channels }, (_, i) => `${owner}.${i + 1}`);
    return list.includes(point) ? { list, wrap: true } : { list: [point], wrap: false };
  }
  const port = portOf(owner, partOf(point), 'inputs');
  if (!port) return { list: [point], wrap: false };
  const same = S.modules.get(owner).ports.inputs.filter((p) => p.kind === port.kind);
  return { list: same.map((p) => `${owner}.${p.name}`), wrap: false };
}

// The cables a drag from `origin` to `target` makes. Many outputs to many
// inputs go in order; one output feeds every input; many outputs to one
// input go on from it, so a stereo pair dropped on the sound card's first
// channel lands on left and right.
export function pairsOf(origin, target) {
  const [outs, ins] = origin.side === 'sends' ? [reach(origin), reach(target)] : [reach(target), reach(origin)];
  if (!outs.many) return { pairs: ins.points.map((to) => [outs.points[0], to]), many: ins.many };
  if (ins.many) return { pairs: outs.points.slice(0, ins.points.length).map((from, i) => [from, ins.points[i]]), many: true };
  const { list, wrap } = inputsFrom(ins.points[0]);
  const start = list.indexOf(ins.points[0]);
  const pairs = [];
  outs.points.forEach((from, i) => {
    const at = wrap ? (start + i) % list.length : start + i;
    if (at < list.length) pairs.push([from, list[at]]);
  });
  return { pairs, many: true };
}

// The shape of what a control of a device covers: one control, a zone of
// pads, or a run of keys.
function controlShape(text) {
  const known = V.zone && zoneText() === text ? zonePart() : pointOfConnection(text);
  const is = known ? known.is : partOf(text).split(':')[0].replace('_', '-');
  if (is === 'pads' || is === 'row-buttons') return 'grid';
  if (is === 'keys') return 'keys';
  return 'one';
}

// What an end is, to tell which ends a cable from it can reach.
function endInfo(end) {
  const point = end.point || groupPoints(end.group, end.side)[0];
  if (!point) return null;
  const box = ownerOf(point);
  if (isDevice(box)) {
    const device = deviceInfo(box);
    if (!device) return null;
    if (end.side === 'sends') {
      return device.kind === 'audio-input' ? { box, side: 'sends', kind: 'audio' } : { box, side: 'sends', kind: 'control', shape: controlShape(point) };
    }
    return { box, side: 'receives', accepts: device.kind === 'audio-output' ? ['audio'] : ['notes', 'clock'] };
  }
  const port = portOf(box, partOf(point), end.side === 'sends' ? 'outputs' : 'inputs');
  if (!port) return null;
  const shape = port.grid ? 'grid' : port.keyboard ? 'keyboard' : 'one';
  return { box, side: end.side, kind: port.kind, shape, line: Boolean(port.grid && (port.grid[0] === 1 || port.grid[1] === 1)) };
}

// Whether a cable from one end can go to the other: another box, the
// other direction, and what one sends the other takes.
export function canMeet(a, b) {
  const one = endInfo(a);
  const other = endInfo(b);
  if (!one || !other || one.side === other.side || one.box === other.box) return false;
  const [from, to] = one.side === 'sends' ? [one, other] : [other, one];
  if (to.accepts) return to.accepts.includes(from.kind);
  if (from.kind === 'control') {
    if (!isDevice(from.box) || to.kind !== 'control') return false;
    if (from.shape === 'keys') return to.shape === 'keyboard' || to.line;
    return from.shape === to.shape || (from.shape === 'one' && to.shape === 'one');
  }
  if (from.kind === 'audio') return to.kind === 'audio';
  return from.kind === to.kind && ['notes', 'clock'].includes(from.kind);
}

// ---------- cables between two boxes, as ⌘↵ in the finder makes them ----------

// The ends of box `name` on `side` (sends or receives), as a drag could
// take them: a module's ports, a device's points. A device's controls are
// left out, as which of them to use is the person's to say.
function boxEnds(name, side) {
  if (isDevice(name)) {
    const device = deviceInfo(name);
    if (!device) return [];
    const { sources, sinks } = devicePoints(device);
    const points = side === 'sends' ? (device.kind === 'audio-input' ? sources.map(([text]) => text) : []) : sinks;
    return points.map((point) => ({ side, point }));
  }
  const module = S.modules.get(name);
  const ports = module && module.ports ? module.ports[side === 'sends' ? 'outputs' : 'inputs'] : [];
  return ports.filter((p) => p.kind !== 'lights' && p.kind !== 'control').map((p) => ({ side, point: `${name}.${p.name}` }));
}

const KIND_ORDER = ['notes', 'audio', 'clock'];

function sentKind(end) {
  const box = ownerOf(end.point);
  if (isDevice(box)) return 'audio';
  return (portOf(box, partOf(end.point), 'outputs') || {}).kind;
}

// The cables that join box `from` to box `to`: of the first kind, of
// notes, audio and clock, that one sends and the other takes. Notes and a
// clock go as one cable, to the first input that has none. Audio goes as
// a bundle dropped on that input would: each output to the next input,
// and one output to both sides of the sound card.
export function cablesBetween(from, to) {
  const sends = boxEnds(from, 'sends');
  const receives = boxEnds(to, 'receives');
  for (const kind of KIND_ORDER) {
    const outs = sends.filter((end) => sentKind(end) === kind);
    if (!outs.length) continue;
    const ins = receives.filter((end) => canMeet(outs[0], end));
    if (!ins.length) continue;
    const free = Math.max(0, ins.findIndex((end) => !connectedTo(end.point)));
    if (kind !== 'audio') return [[outs[0].point, ins[free].point]];
    const card = isSoundCard(to);
    const count = outs.length === 1 && card ? Math.min(2, ins.length) : outs.length;
    const pairs = [];
    for (let i = 0; i < count; i++) {
      const at = card ? (free + i) % ins.length : free + i;
      if (at < ins.length) pairs.push([outs[Math.min(i, outs.length - 1)].point, ins[at].point]);
    }
    return pairs;
  }
  return [];
}

// The cable from end `end`, a jack, to box `box`: to the first of its
// ends that takes it, one with nothing connected first.
export function cablesFrom(end, box) {
  const other = end.side === 'sends' ? 'receives' : 'sends';
  const ends = [...boxEnds(box, other), ...(isDevice(box) || other === 'sends' ? [] : controlInputs(box))];
  const meets = ends.filter((e) => canMeet(end, e));
  const found = meets.find((e) => !connectedTo(e.point)) || meets[0];
  if (!found) return [];
  return [end.side === 'sends' ? [end.point, found.point] : [found.point, end.point]];
}

function controlInputs(name) {
  const module = S.modules.get(name);
  const ports = module && module.ports ? module.ports.inputs : [];
  return ports.filter((p) => p.kind === 'control').map((p) => ({ side: 'receives', point: `${name}.${p.name}` }));
}

// ---------- names and places ----------

// `base`, or `base-2`, `base-3`… whichever no box has.
export function freeName(base) {
  const taken = (name) => S.modules.has(name) || isDevice(name);
  let name = base;
  for (let i = 2; taken(name); i++) name = `${base}-${i}`;
  return name;
}

// The boxes with no place of their own, in columns: devices that send,
// modules by how far they are from them, devices that receive.
export function columns() {
  const depth = new Map();
  const feeds = (name) => S.connections.filter((c) => c.to.of === name && S.modules.has(c.from.of) && c.from.of !== name).map((c) => c.from.of);
  const depthOf = (name, seen) => {
    if (depth.has(name)) return depth.get(name);
    if (seen.has(name)) return 0;
    seen.add(name);
    const sources = feeds(name);
    const found = sources.length ? 1 + Math.max(...sources.map((s) => depthOf(s, seen))) : 0;
    depth.set(name, found);
    return found;
  };
  for (const name of S.modules.keys()) depthOf(name, new Set());
  const deepest = Math.max(0, ...depth.values());
  const list = Array.from({ length: deepest + 3 }, () => []);
  for (const device of deviceList()) {
    const receives = device.kind === 'midi-synth' || device.kind === 'audio-output';
    list[receives ? deepest + 2 : 0].push(device.name);
  }
  for (const name of S.modules.keys()) list[1 + depth.get(name)].push(name);
  return list.filter((c) => c.length);
}

export const placeOf = (name) => S.layout.get(name) || V.arranged.get(name) || { x: 20, y: 20 };
