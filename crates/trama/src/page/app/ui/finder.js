// SPDX-License-Identifier: GPL-3.0-or-later

// The finder, which ⌘K (Ctrl+K elsewhere) or the panel's Find field opens
// over everything. What is typed finds, each under its tab, kinds of
// module and the patch's modules, gear, presets, the projects beside the
// open one, the settings whose values the page knows, and actions. All
// shows the best match first and larger, then up to three of each tab
// with how many more it has. With nothing typed, All suggests what goes
// with what is selected, gear just plugged in, and what was chosen
// lately, which this browser keeps.
//
// The pane at the right shows the highlighted result: a box at a glance,
// a setting that ← → change right there, a project's sketch, an action
// with its shortcut. ↑ ↓ move, ⇥ goes to the next tab and ⌘1–7 to one,
// ↵ places or does the result, ⌘↵ also connects what it places or shows
// to what was selected, and esc closes. A placed box lands beside what
// was selected, or in the view.

import { ensurePorts } from '../actions/changes.js';
import * as patch from '../actions/patch.js';
import * as project from '../actions/project.js';
import { shortcut } from '/design/parts.js';
import { S, V, afterDraw, changed, listen } from '../core/store.js';
import { score, wordsOf } from '../core/find.js';
import {
  cableOf, cablesBetween, cablesFrom, deviceInfo, deviceList, devicePoints, gearColours, isDevice, isLive, isSoundCard,
  jackColours, lightBack, lightsOf, needsClock, ownerOf, portOf,
} from '../core/patch.js';
import { $, $$, fill, flag, html } from '../lib/html.js';
import {
  ENDS, ZOOMS, arrangeAll, clearSelection, endOf, fit, landing, reveal, zoomStep, zoomTo,
} from './canvas.js';
import { addDevice, addModule } from './dialogs/add.js';
import { savePreset } from './dialogs/presets.js';
import { applyBlockSize, soundDialog } from './dialogs/sound.js';
import {
  cancelLearning, connectClock, disconnect, duplicate, forgetPresets, learn, lightBackTo, presets, removeBox, replace, replacements,
} from './edit.js';
import { glanceOf } from './glance.js';
import { connectMenu } from './menus.js';
import { attempt, say } from './messages.js';
import { recording, record } from './panel.js';
import { close as closeProject, open as openProject, openFolder, save, saveAs } from './project.js';
import { theme, useTheme } from './theme.js';

const TABS = [
  ['all', 'All'],
  ['modules', 'Modules'],
  ['gear', 'Gear'],
  ['presets', 'Presets'],
  ['projects', 'Projects'],
  ['settings', 'Settings'],
  ['actions', 'Actions'],
];
const LABEL = new Map(TABS);
// Of each tab under All.
const GROUP = 3;
const RECENT = 6;
const RECENT_KEY = 'trama.recent';
// How big a box is on the sketch of a project, and the room between
// columns of boxes with no place of their own, in the canvas's pixels;
// and how many letters of a name fit in a box.
const SKETCH = { box: { width: 200, height: 120 }, gap: { x: 80, y: 48 }, letters: 9 };

const plural = (count, one) => `${count} ${one}${count === 1 ? '' : 's'}`;

// The finder while it is open, or null.
let F = null;

// ---------- what can be found ----------

// What is selected, in the words of a result's line.
function selectionName(s) {
  if (!s) return '';
  if (s.box) return s.box;
  if (s.point) return s.point;
  if (s.type === 'cable') return s.text;
  return '';
}

// The end of a cable that selected jack `s` stands for.
function endOfSelection(s) {
  if (s.type === 'input') return { side: 'receives', point: s.point };
  if (s.type === 'output') return { side: 'sends', point: s.point };
  if (s.type === 'point') {
    const device = deviceInfo(ownerOf(s.point));
    const sinks = device ? devicePoints(device).sinks : [];
    return { side: sinks.includes(s.point) ? 'receives' : 'sends', point: s.point };
  }
  return null;
}

// Whether ⌘↵ can connect to what is selected: a box or a jack.
const connectable = (s) => Boolean(s && (s.box || endOfSelection(s)));

function modules() {
  const count = (kind) => [...S.modules.values()].filter((m) => m.kind === kind).length;
  const kinds = S.kinds.map((k) => ({
    id: `kind:${k.kind}`,
    tab: 'modules',
    name: k.kind,
    aside: ['module', k.about],
    what: k.about,
    side: count(k.kind) || '',
    jacks: jackColours(k),
    verb: 'place',
    connects: true,
    glance: { kind: k },
    run: (to) => placeKind(k, '', to),
  }));
  const placed = [...S.modules.values()].map((m) => {
    const main = m.name === 'clock';
    return {
      id: `module:${m.name}`,
      tab: 'modules',
      name: m.name,
      aside: [m.kind, main ? 'main clock' : ''],
      what: main ? 'the main clock' : `a ${m.kind} of the patch`,
      side: main ? 'main clock' : m.kind,
      jacks: m.ports ? jackColours(m.ports) : '',
      verb: 'show',
      connects: true,
      glance: { module: m.name },
      run: (to) => showBox(m.name, to),
    };
  });
  return [...kinds, ...placed];
}

function gear() {
  const mine = deviceList().map((d) => ({
    id: `device:${d.name}`,
    tab: 'gear',
    name: d.name,
    aside: [d.kind, d.looks_for],
    what: `${d.kind} of the project${isLive(d) ? '' : ', not plugged in'}`,
    state: isLive(d) ? 'placed' : 'missing',
    jacks: gearColours(d.kind, d.offers),
    verb: 'show',
    connects: true,
    glance: { device: d.name },
    run: (to) => showBox(d.name, to),
  }));
  const others = S.others.filter((o) => V.showAll || !o.system).map((o) => ({
    id: `other:${o.name}`,
    tab: 'gear',
    name: o.part ? `${o.group} · ${o.part}` : o.name,
    aside: [o.kind, o.group, o.model, o.name],
    what: `${o.kind}, plugged in`,
    state: 'new',
    jacks: gearColours(o.kind),
    verb: 'place',
    connects: true,
    glance: { other: o },
    plugged: V.plugged.get(o.name) || 0,
    run: (to) => placeOther(o, to),
  }));
  return [...mine, ...others];
}

function presetItems() {
  return F.presets.flatMap((p) => {
    const kind = S.kinds.find((k) => k.kind === p.kind);
    if (!kind) return [];
    return [{
      id: `preset:${p.name}`,
      tab: 'presets',
      name: p.name,
      aside: [p.kind, p.factory ? 'trama' : 'mine'],
      what: `${p.factory ? 'Trama\'s' : 'your'} preset of a ${p.kind}`,
      side: `${p.kind}${p.factory ? ' · Trama\'s' : ''}`,
      jacks: jackColours(kind),
      verb: 'place',
      connects: true,
      glance: { preset: p },
      run: (to) => placeKind(kind, p.name, to),
    }];
  });
}

// The projects opened or saved lately, then those beside the open one.
function projects() {
  const list = F.folders;
  const join = (name) => (list.path === '/' ? `/${name}` : `${list.path}/${name}`);
  const beside = list ? list.folders.filter((f) => f.project).map((f) => join(f.name)) : [];
  const paths = [...new Set([...S.recent, ...beside])];
  return paths.map((path) => {
    const here = path === S.project.folder;
    const name = path.split('/').filter(Boolean).pop() || path;
    return {
      id: `project:${path}`,
      tab: 'projects',
      name,
      aside: [path.slice(0, path.length - name.length), ...(S.recent.includes(path) ? ['recent'] : [])],
      what: path,
      side: here ? 'open' : '',
      verb: here ? 'close the finder' : 'open',
      project: path,
      run: () => (here ? undefined : openFolder(path)),
    };
  });
}

// The settings whose values the page knows: the main clock's tempo, the
// project's autosave, the sound card's block size, the theme, and whether
// the system's gear is listed.
function settings() {
  const items = [];
  const choice = (id, name, aside, value, choices, set, extra = {}) => {
    const label = `${choices.find(([v]) => v === value)?.[1] ?? value}${extra.unit ? ` ${extra.unit}` : ''}`;
    items.push({
      id: `setting:${id}`,
      tab: 'settings',
      name,
      aside,
      what: label,
      side: label,
      verb: 'close the finder',
      setting: { type: 'choice', value, choices, set, ...extra },
    });
  };
  if (S.modules.has('clock')) {
    const bpm = (S.transport.get('clock') || { bpm: 120 }).bpm;
    const span = ((portOf('clock', 'tempo', 'inputs') || {}).span || '20..300').split('..').map(Number);
    items.push({
      id: 'setting:tempo',
      tab: 'settings',
      name: 'Tempo',
      aside: ['main clock', 'bpm'],
      what: `the main clock, ${bpm} BPM`,
      side: `${bpm} BPM`,
      verb: 'close the finder',
      setting: {
        type: 'number',
        value: bpm,
        min: span[0],
        max: span[1],
        unit: 'BPM',
        set: (value) => attempt(() => patch.control('clock', 'tempo', { move: { value } })),
      },
    });
  }
  if (S.project.folder) {
    choice('autosave', 'Autosave', ['project', 'save'], S.project.autosave ? 'on' : 'off', [['off', 'off'], ['on', 'on']],
      (value) => attempt(() => project.autosave(value === 'on')));
  }
  if (F.sound) {
    const { block_size: size, block_sizes: sizes } = F.sound;
    const all = sizes.includes(size) ? sizes : [...sizes, size].sort((a, b) => a - b);
    choice('block-size', 'Block size', ['sound card', 'frames', 'latency'], F.block ?? size, all.map((s) => [s, `${s}`]),
      (value) => { F.block = value; }, { apply: true, now: size, unit: 'frames' });
  }
  choice('theme', 'Theme', ['page', 'dark', 'light', 'system'], theme(), [['system', 'system'], ['dark', 'dark'], ['light', 'light']],
    (value) => useTheme(value));
  const zooms = ZOOMS.includes(V.zoom) ? ZOOMS : [...ZOOMS, V.zoom].sort((a, b) => a - b);
  choice('zoom', 'Zoom', ['canvas', 'scale', 'size'], V.zoom, zooms.map((z) => [z, `${Math.round(z * 100)}%`]), (value) => zoomTo(value));
  choice('system-gear', 'System gear', ['plumbing', 'ports', 'show all', 'gear'], V.showAll ? 'shown' : 'hidden', [['hidden', 'hidden'], ['shown', 'shown']],
    (value) => { V.showAll = value === 'shown'; changed('lists'); });
  return items;
}

// What can be done: to the project and the canvas, and to what is
// selected.
function actions() {
  const s = F.selection;
  const items = [];
  const add = (key, name, about, run, more = {}) => items.push({
    id: `action:${key}`,
    tab: 'actions',
    name,
    aside: more.aside || [],
    what: about,
    side: more.keys ? shortcut(more.keys) : '',
    verb: 'do it',
    action: { about, keys: more.keys, chosen: more.chosen },
    forSelection: more.forSelection,
    run,
  });
  const clock = S.transport.get('clock') || { playing: false };
  const playing = clock.playing;
  if (s && s.box && S.modules.has(s.box)) {
    const name = s.box;
    if (needsClock(name).length) add(`clock:${name}`, 'Connect the main clock', `Connects the main clock to ${name}, which does not play without one.`, () => connectClock(name), { forSelection: true });
    if (name !== 'clock') {
      add(`duplicate:${name}`, `Duplicate ${name}`, 'Adds a copy of it, with its settings, beside it.', () => duplicate(name), { keys: 'mod+d', forSelection: true });
      add(`preset:${name}`, `Save ${name} as a preset…`, 'Keeps its settings as one of your presets, for any project.', async () => { if (await savePreset(name)) forgetPresets(); }, { forSelection: true });
    }
    const module = S.modules.get(name);
    for (const port of ((module.ports && module.ports.inputs) || []).filter((p) => p.kind === 'control')) {
      add(`learn:${name}.${port.name}`, `Learn ${name}.${port.name}`, 'Waits for a control to move, and connects it here.', () => learn(`${name}.${port.name}`), { aside: ['control'] });
    }
    if (name !== 'clock') add(`remove:${name}`, `Remove ${name}`, 'Removes it and its cables, with an Undo.', () => removeBox(name), { keys: 'backspace', aside: ['delete'], forSelection: true });
  }
  if (s && s.box && isDevice(s.box)) {
    const name = s.box;
    const device = deviceInfo(name);
    for (const other of F.replacements) {
      add(`replace:${name}:${other.name}`, `Use ${other.part || other.name} as ${name}`, `Puts it in ${name}'s place, with its connections.`, () => replace(name, other.name), { forSelection: !isLive(device), aside: ['replace'] });
    }
    if (!isSoundCard(name) || S.devices.has(name)) {
      add(`remove:${name}`, `Remove ${name}`, 'Takes it out of the project, with its connections.', () => removeBox(name), { keys: 'backspace', aside: ['delete'], forSelection: true });
    }
  }
  if (s && s.type === 'cable' && cableOf(s.text)) {
    const cable = cableOf(s.text);
    const c = cable.connections[0];
    if (cable.kind === 'control' && isDevice(c.from.of) && lightsOf(c.to.of).has(c.to.port)) {
      const lit = cable.connections.some(lightBack);
      add(`light:${s.text}`, 'Light back', `Shows ${c.to.text}'s light on the control.`, () => lightBackTo(s.text, !lit), { chosen: lit, forSelection: true, aside: ['lights'] });
    }
    const count = cable.connections.length;
    add(`disconnect:${s.text}`, count > 1 ? `Disconnect all ${count}` : `Disconnect ${s.text}`, 'Disconnects it, with an Undo.', () => disconnect(s.text), { keys: 'backspace', forSelection: true });
  }
  const end = s && endOfSelection(s);
  if (end) {
    add(`connect:${s.point}`, `Connect ${s.point} to…`, 'Lists the jacks a cable from it can go to.', () => {
      const jack = $$(ENDS, $('#boxes')).find((e) => endOf(e)?.point === s.point);
      if (jack) connectMenu(jack);
    }, { forSelection: true });
    if (s.type === 'input' && (portOf(ownerOf(s.point), s.point.slice(s.point.indexOf('.') + 1), 'inputs') || {}).kind === 'control') {
      add(`learn:${s.point}`, `Learn ${s.point}`, 'Waits for a control to move, and connects it here.', () => learn(s.point), { forSelection: true });
    }
  }
  if (V.learning) add('learn-cancel', 'Stop learning', `Stops waiting for a control for ${V.learning.to}.`, cancelLearning, { keys: 'escape' });
  if (s) add('clear', 'Clear the selection', 'Selects nothing.', clearSelection, { keys: 'escape' });
  if (S.modules.has('clock')) {
    add('play', playing ? 'Stop the main clock' : 'Play the main clock', playing ? 'Stops the main clock, and what follows it.' : 'Starts the main clock, and what follows it.',
      () => attempt(() => patch.press('clock', 'play')), { aside: ['play', 'stop', 'transport'] });
  }
  if ([...S.modules.values()].some((m) => m.kind === 'recorder')) {
    const taking = recording();
    add('record', taking ? 'Stop recording' : 'Record', taking ? 'Stops the takes of the recorders that take.' : 'Starts a take on every recorder of the project.',
      record, { aside: ['take', 'recorder'] });
  }
  add('zoom-in', 'Zoom in', 'Shows the canvas bigger.', () => zoomStep(1), { keys: '=', aside: ['zoom', 'bigger'] });
  add('zoom-out', 'Zoom out', 'Shows more of the canvas.', () => zoomStep(-1), { keys: '-', aside: ['zoom', 'smaller'] });
  add('zoom-reset', 'Actual size', 'Shows the canvas at 100%.', () => zoomTo(1), { keys: '0', aside: ['zoom', '100%'] });
  add('fit', 'Everything in view', 'Zooms and scrolls so every box is in view.', fit, { keys: '1', aside: ['zoom', 'fit'] });
  add('arrange', 'Arrange the boxes', 'Lays every box out in columns again: devices that send, modules, devices that receive.', arrangeAll, { aside: ['layout', 'tidy'] });
  add('save', 'Save', S.project.folder ? 'Saves the project in its folder.' : 'Saves the scratch project in a folder.', save, { keys: 'mod+s' });
  add('save-as', 'Save as…', 'Saves the project in another folder, which it then is.', saveAs, { keys: 'mod+shift+s' });
  add('open', 'Open…', 'Opens a project, from a folder of this computer.', openProject, { keys: 'mod+o' });
  if (S.project.folder) add('close', 'Close the project', 'Goes back to the scratch project.', closeProject);
  add('sound', 'Sound settings…', 'The block size of the sound card, and the page\'s theme.', soundDialog, { aside: ['settings', 'block size', 'theme'] });
  return items;
}

// ---------- ranking ----------

function everything() {
  return [...modules(), ...gear(), ...presetItems(), ...projects(), ...settings(), ...actions()];
}

// The results of a tab, best first, as entries: { item } for a result,
// { title } for a group's title, { more, count } for "N more in …".
function results() {
  const words = wordsOf(F.query);
  const all = everything();
  const found = all
    .map((item, order) => ({ item, order, score: score(words, item.name, item.aside) }))
    .filter((m) => m.score > 0)
    .sort((a, b) => b.score - a.score || a.order - b.order)
    .map((m) => m.item);
  F.counts = new Map(TABS.map(([tab]) => [tab, tab === 'all' ? found.length : found.filter((i) => i.tab === tab).length]));
  if (F.tab !== 'all') return found.filter((i) => i.tab === F.tab).map((item) => ({ item }));
  if (!words.length) return suggestions(all) || grouped(found, null);
  return grouped(found, found[0]);
}

// Under All: the best match alone, then up to three of each tab.
function grouped(found, best) {
  const entries = best ? [{ item: best, best: true }] : [];
  for (const [tab, label] of TABS.slice(1)) {
    const mine = found.filter((i) => i.tab === tab && i !== best);
    if (!mine.length) continue;
    entries.push({ title: label });
    for (const item of mine.slice(0, GROUP)) entries.push({ item });
    if (mine.length > GROUP) entries.push({ more: tab, count: mine.length - GROUP });
  }
  return entries;
}

// With nothing typed: what goes with what is selected, gear just plugged
// in, and what was chosen lately; null when there is none of these.
function suggestions(all) {
  const s = F.selection;
  const groups = [];
  const name = selectionName(s);
  if (name) {
    const mine = all.filter((i) => i.forSelection);
    const fits = fitting(s).map((kind) => all.find((i) => i.id === `kind:${kind}`)).filter(Boolean);
    const box = s.box && S.modules.get(s.box);
    const own = box ? all.filter((i) => i.tab === 'presets' && i.glance.preset.kind === box.kind) : [];
    groups.push([`For ${name}`, [...mine.slice(0, 2), ...fits, ...own].slice(0, GROUP + 1)]);
  }
  const plugged = all.filter((i) => i.id.startsWith('other:') && i.state === 'new').sort((a, b) => b.plugged - a.plugged);
  groups.push(['Plugged in', plugged.slice(0, GROUP)]);
  const recent = recentIds().map((id) => all.find((i) => i.id === id)).filter(Boolean);
  groups.push(['Recent', recent.slice(0, GROUP)]);
  const entries = [];
  for (const [title, items] of groups) {
    if (!items.length) continue;
    entries.push({ title });
    for (const item of items) entries.push({ item });
  }
  return entries.length ? entries : null;
}

// The kinds of module that connect with what is selected: those that take
// what it sends, then those that send what it takes.
function fitting(s) {
  const sends = new Set();
  const takes = new Set();
  let shape = null;
  if (s.box && S.modules.has(s.box)) {
    const ports = S.modules.get(s.box).ports || { inputs: [], outputs: [] };
    for (const p of ports.outputs) if (p.kind !== 'lights') sends.add(p.kind);
    for (const p of ports.inputs) if (p.kind !== 'control') takes.add(p.kind);
  } else if (s.box) {
    const device = deviceInfo(s.box);
    const kind = device && device.kind;
    if (kind === 'audio-input') sends.add('audio');
    if (kind === 'audio-output') takes.add('audio');
    if (kind === 'midi-synth') takes.add('notes');
    if (['grid', 'gamepad', 'midi-controller'].includes(kind)) {
      sends.add('control');
      shape = kind === 'grid' ? 'grid' : kind === 'midi-controller' ? 'keyboard' : 'one';
    }
  } else if (s.point) {
    const end = endOfSelection(s);
    const owner = ownerOf(s.point);
    const port = !isDevice(owner) && portOf(owner, s.point.slice(owner.length + 1), end.side === 'sends' ? 'outputs' : 'inputs');
    const kind = port ? port.kind : isDevice(owner) && end.side === 'sends' ? (deviceInfo(owner)?.kind === 'audio-input' ? 'audio' : 'control') : 'audio';
    (end.side === 'sends' ? sends : takes).add(kind);
  }
  const fitsShape = (p) => !shape || (shape === 'grid' ? Boolean(p.grid) : shape === 'keyboard' ? true : !p.grid && !p.keyboard);
  const taking = S.kinds.filter((k) => k.inputs.some((p) => sends.has(p.kind) && (p.kind !== 'control' || fitsShape(p))));
  const sending = S.kinds.filter((k) => k.outputs.some((p) => takes.has(p.kind)));
  return [...new Set([...taking, ...sending].map((k) => k.kind))];
}

// ---------- what results do ----------

// The box what is selected belongs to.
const boxOf = (s) => (s && (s.box || (s.point && ownerOf(s.point)))) || null;

// A result runs with `near`, the box a box it places lands beside, and
// `connect`, what was selected when ⌘↵ asks to connect to it, or null.
async function placeKind(kind, preset, { near, connect }) {
  const name = await addModule(kind, landing(near), { preset, connecting: connect ? selectionName(connect) : '' });
  if (name && connect) await connectWith(connect, name);
}

async function placeOther(other, { near, connect }) {
  const name = await addDevice(other, landing(near));
  if (name && connect) await connectWith(connect, name);
}

function showBox(name, { connect }) {
  if (connect) return connectWith(connect, name);
  V.selected = { type: isDevice(name) ? 'device' : 'module', box: name };
  changed('page');
  afterDraw(() => reveal(name));
  return undefined;
}

// Connects box `name` to what `selection` was: to a box, the first kind
// of cable one sends and the other takes, either way; to a jack, the
// first of the box's jacks that meets it.
async function connectWith(selection, name) {
  await Promise.all([name, boxOf(selection)].filter((n) => n && !isDevice(n)).map(ensurePorts));
  let pairs;
  if (selection.box) {
    if (selection.box === name) {
      say(`${name} is what was selected`, { problem: true });
      return;
    }
    pairs = cablesBetween(selection.box, name);
    if (!pairs.length) pairs = cablesBetween(name, selection.box);
  } else {
    pairs = cablesFrom(endOfSelection(selection), name);
  }
  const what = selectionName(selection);
  if (!pairs.length) {
    say(`Nothing of ${name} meets ${what}`, { problem: true });
    return;
  }
  const { made, refused, why } = await patch.connectMany(pairs);
  if (made.length) V.selected = { type: 'cable', text: made[0].text };
  changed('patch');
  if (refused) say(`${made.length} connected, ${refused} refused: ${why}`, { problem: true });
  else say(made.length === 1 ? `Connected ${made[0].text}` : `Connected ${plural(made.length, 'cable')}`);
}

function recentIds() {
  try {
    return JSON.parse(localStorage.getItem(RECENT_KEY)) || [];
  } catch {
    return [];
  }
}

function remember(id) {
  const ids = [id, ...recentIds().filter((other) => other !== id)].slice(0, RECENT);
  localStorage.setItem(RECENT_KEY, JSON.stringify(ids));
}

// ---------- drawing ----------

const tabsMarkup = () => TABS.map(([tab, label]) => html`<option value="${tab}" data-count="${F.counts.get(tab) || 0}">${label}</option>`);

function rowMarkup(entry, index) {
  if (entry.title) return html`<t-section role="presentation">${entry.title}</t-section>`;
  const on = index === F.at;
  if (entry.more) {
    return html`<t-row class="more" role="option" tabindex="-1" data-index="${index}" aria-selected="${on}" ${flag('selected', on)}>${entry.count} more in ${LABEL.get(entry.more)}</t-row>`;
  }
  const { item } = entry;
  const side = item.state ? html`state="${item.state}"` : html`count="${item.side ?? ''}"`;
  const name = entry.best
    ? html`<span class="best-name">${item.name}</span><span class="best-what">${item.what}</span>`
    : item.name;
  return html`<t-row class="${entry.best ? 'best' : ''}" role="option" tabindex="-1" data-index="${index}" aria-selected="${on}" ${flag('selected', on)}
    jacks="${item.jacks || ''}" ${side} aria-label="${item.what && item.what !== item.name ? `${item.name}: ${item.what}` : item.name}">${name}</t-row>`;
}

function draw() {
  F.entries = results();
  const choosable = F.entries.map((e, i) => (e.title ? -1 : i)).filter((i) => i >= 0);
  if (!choosable.includes(F.at)) F.at = choosable[0] ?? -1;
  F.choosable = choosable;
  fill(F.tabs, tabsMarkup());
  F.tabs.value = F.tab;
  const empty = !choosable.length;
  fill(F.results, empty
    ? html`<t-empty shape="row">${F.query ? `Nothing called ${F.query}` : 'Nothing here'}</t-empty>`
    : F.entries.map(rowMarkup));
  drawPreview();
  drawHints();
  $(`[data-index="${F.at}"]`, F.results)?.scrollIntoView({ block: 'nearest' });
  F.status.textContent = empty ? 'No results' : `${choosable.length} results`;
}

const highlighted = () => F.entries[F.at] || null;

function drawPreview() {
  const entry = highlighted();
  if (!entry) {
    fill(F.preview, '');
    return;
  }
  if (entry.more) {
    fill(F.preview, html`<header><h3>${entry.count} more in ${LABEL.get(entry.more)}</h3></header><p class="about">↵ opens the tab.</p>`);
    return;
  }
  const { item } = entry;
  let body = '';
  let heading = item.name;
  let kind = item.what;
  if (item.glance) {
    const glance = glanceOf(item.glance, () => F && highlighted() === entry && drawPreview());
    if (glance) ({ heading, kind, body } = glance);
  } else if (item.setting) {
    body = settingPreview(item.setting);
    kind = 'a setting';
  } else if (item.project) {
    body = projectPreview(item, () => F && highlighted() === entry && drawPreview());
    kind = item.side === 'open' ? 'the open project' : 'a project';
  } else if (item.action) {
    const a = item.action;
    kind = 'an action';
    body = html`<p class="about">${a.about}</p>
      ${a.chosen != null ? html`<p class="hint">${a.chosen ? 'On now.' : 'Off now.'}</p>` : ''}
      ${a.keys ? html`<p class="keys-of">${a.keys.split(' ').map((k) => html`<t-keycap keys="${k}"></t-keycap>`)}</p>` : ''}`;
  }
  fill(F.preview, html`<header><h3>${heading}</h3><span class="kind">${kind}</span></header>${body}`);
}

// Whether `setting` was changed here and waits for ↵ to be applied.
const pending = (setting) => Boolean(setting && setting.apply && String(setting.value) !== String(setting.now));

function settingPreview(setting) {
  if (setting.type === 'number') {
    return html`<div class="dial"><t-knob data-setting label="tempo" min="${setting.min}" max="${setting.max}" value="${setting.value}" unit="${setting.unit}"></t-knob></div>
      <p class="hint">← → change it by 1, with Shift by 10.</p>`;
  }
  const strip = html`<t-choices look="drawn" data-setting value="${setting.value}" aria-label="${setting.unit ? `Value, in ${setting.unit}` : 'Value'}">
    ${setting.choices.map(([value, label]) => html`<option value="${value}">${label}</option>`)}</t-choices>`;
  if (setting.apply) {
    const rate = S.card ? S.card.sample_rate : null;
    return html`${strip}
      ${rate ? html`<p class="hint">${setting.value} ${setting.unit}: ${(Number(setting.value) / rate * 1000).toFixed(1)} ms a block at ${rate / 1000} kHz.</p>` : ''}
      <p class="hint">${pending(setting) ? '↵ applies it: the project opens again with the sound card, so the music stops.' : `Now ${setting.now} ${setting.unit}. ← → choose another.`}</p>`;
  }
  return html`${strip}<p class="hint">← → change it.</p>`;
}

// The sketch of a project's boxes and the cables between them.
function projectPreview(item, later) {
  const path = item.project;
  if (!F.sketches.has(path)) {
    F.sketches.set(path, null);
    project.sketch(path).then((sketch) => {
      F?.sketches.set(path, sketch);
      later();
    }).catch((error) => {
      F?.sketches.set(path, { error: error.message });
      later();
    });
  }
  const sketch = F.sketches.get(path);
  const where = html`<p class="hint path">${path}</p>`;
  if (!sketch) return html`<p class="hint">Reading…</p>${where}`;
  if (sketch.error) return html`<p class="note problem"><t-icon name="error"></t-icon><span>${sketch.error}</span></p>${where}`;
  return html`${sketchSvg(sketch)}<p class="hint">${plural(sketch.boxes.length, 'box')}, ${plural(sketch.cables.length, 'cable')}.</p>${where}`;
}

function sketchSvg(sketch) {
  const { box, gap } = SKETCH;
  const at = new Map();
  for (const b of sketch.boxes) if (b.place) at.set(b.name, { x: b.place[0], y: b.place[1] });
  // Boxes with no place go in columns, as the canvas puts them.
  const receives = (b) => b.kind === 'midi-synth' || b.kind === 'audio-output';
  const columns = [
    sketch.boxes.filter((b) => b.device && !receives(b)),
    sketch.boxes.filter((b) => !b.device),
    sketch.boxes.filter((b) => b.device && receives(b)),
  ].map((column) => column.filter((b) => !at.has(b.name))).filter((column) => column.length);
  const right = Math.max(0, ...[...at.values()].map((p) => p.x + box.width + gap.x));
  columns.forEach((column, c) => column.forEach((b, r) => at.set(b.name, { x: right + c * (box.width + gap.x), y: r * (box.height + gap.y) })));
  const places = [...at.values()];
  const left = Math.min(0, ...places.map((p) => p.x));
  const top = Math.min(0, ...places.map((p) => p.y));
  const width = Math.max(box.width, ...places.map((p) => p.x + box.width)) - left;
  const height = Math.max(box.height, ...places.map((p) => p.y + box.height)) - top;
  const centre = (name) => {
    const p = at.get(name);
    return p ? { x: p.x + box.width / 2, y: p.y + box.height / 2 } : null;
  };
  const lines = sketch.cables.map(([from, to]) => [centre(from), centre(to)]).filter(([a, b]) => a && b);
  const labelled = sketch.boxes.length <= 12;
  const short = (name) => (name.length > SKETCH.letters ? `${name.slice(0, SKETCH.letters - 1)}…` : name);
  return html`<svg class="sketch" viewBox="${left - 20} ${top - 20} ${width + 40} ${height + 40}" preserveAspectRatio="xMidYMid meet" role="img" aria-label="${plural(sketch.boxes.length, 'box')}">
    ${lines.map(([a, b]) => html`<path class="cable" d="M ${a.x} ${a.y} C ${a.x + 80} ${a.y + 60}, ${b.x - 80} ${b.y + 60}, ${b.x} ${b.y}"></path>`)}
    ${sketch.boxes.map((b) => {
    const p = at.get(b.name);
    return html`<g class="${b.device ? 'device' : 'module'}"><rect x="${p.x}" y="${p.y}" width="${box.width}" height="${box.height}" rx="20"></rect>
      ${labelled ? html`<text x="${p.x + 18}" y="${p.y + 48}">${short(b.name)}</text>` : ''}</g>`;
  })}</svg>`;
}

function drawHints() {
  const entry = highlighted();
  const item = entry && entry.item;
  const hint = (keys, text) => html`<span>${keys.map((k) => html`<t-keycap keys="${k}"></t-keycap>`)} ${text}</span>`;
  const verb = entry ? (entry.more ? 'open the tab' : pending(item.setting) ? 'apply' : item.verb) : '';
  const connects = item && item.connects && connectable(F.selection);
  fill(F.hints, html`
    ${hint(['up', 'down'], 'move')}
    ${hint(['tab'], 'next tab')}
    ${item && item.setting ? hint(['left', 'right'], 'change') : ''}
    ${verb ? hint(['enter'], verb) : ''}
    ${connects ? hint(['mod+enter'], `${verb} and connect to ${selectionName(F.selection)}`) : ''}
    ${hint(['escape'], 'close')}`);
}

// ---------- keys ----------

function move(step) {
  const list = F.choosable;
  if (!list.length) return;
  const at = list.indexOf(F.at);
  F.at = list[(at + step + list.length) % list.length];
  draw();
}

function setTab(tab) {
  F.tab = tab;
  F.at = -1;
  draw();
}

function change(step, big) {
  const entry = highlighted();
  const setting = entry && entry.item && entry.item.setting;
  if (!setting) return false;
  if (setting.type === 'number') {
    const value = Math.min(setting.max, Math.max(setting.min, Math.round(setting.value + step * (big ? 10 : 1))));
    if (value === setting.value) return true;
    setting.set(value);
    // Shown at once; the server's change follows.
    S.transport.set('clock', { ...(S.transport.get('clock') || { playing: false }), bpm: value });
  } else {
    const values = setting.choices.map(([v]) => v);
    const at = values.findIndex((v) => String(v) === String(setting.value));
    const next = values[Math.min(values.length - 1, Math.max(0, at + step))];
    if (String(next) === String(setting.value)) return true;
    setting.set(next);
    if (entry.item.id === 'setting:autosave') S.project = { ...S.project, autosave: next === 'on' };
  }
  draw();
  return true;
}

function key(event) {
  const k = event.key;
  const mod = event.metaKey || event.ctrlKey;
  if (k === 'ArrowDown' || k === 'ArrowUp') move(k === 'ArrowDown' ? 1 : -1);
  else if (k === 'Tab') {
    const at = TABS.findIndex(([tab]) => tab === F.tab);
    setTab(TABS[(at + (event.shiftKey ? -1 : 1) + TABS.length) % TABS.length][0]);
  } else if (mod && /^[1-7]$/.test(k)) setTab(TABS[Number(k) - 1][0]);
  else if (k === 'Enter') choose(highlighted(), mod);
  else if ((k === 'ArrowLeft' || k === 'ArrowRight') && change(k === 'ArrowLeft' ? -1 : 1, event.shiftKey)) {
    // A setting took the arrow.
  } else return;
  event.preventDefault();
  event.stopPropagation();
}

async function choose(entry, connect) {
  if (!entry || entry.title) return;
  if (entry.more) {
    setTab(entry.more);
    return;
  }
  const { item } = entry;
  const s = F.selection;
  const to = { near: boxOf(s), connect: connect && item.connects && connectable(s) ? s : null };
  remember(item.id);
  const block = pending(item.setting) ? item.setting.value : null;
  // What runs may open a dialog of its own, which must come after the
  // finder has given the focus back.
  const { dialog } = F;
  const closed = new Promise((resolve) => dialog.addEventListener('close', resolve, { once: true }));
  dialog.close();
  await closed;
  if (block != null) await applyBlockSize(Number(block));
  else await item.run?.(to);
}

// ---------- opening and closing ----------

// Opens the finder, typed into at once, with `query` in its field.
export async function openFinder(query = '') {
  if (F || document.querySelector('t-dialog')) return;
  const dialog = document.createElement('t-dialog');
  dialog.setAttribute('label', 'Find');
  dialog.className = 'finder-dialog';
  fill(dialog, html`<div class="finder">
    <t-field size="large" icon="search" placeholder="Find anything" label="Find" data-find></t-field>
    <t-choices look="drawn" class="tabs" value="all" aria-label="What to find"></t-choices>
    <div class="found">
      <div class="results" role="listbox" aria-label="Results"></div>
      <div class="preview"></div>
    </div>
    <span class="status" role="status"></span>
  </div>
  <div class="hints" slot="actions"></div>`);
  document.body.append(dialog);
  F = {
    dialog,
    field: $('[data-find]', dialog),
    tabs: $('.tabs', dialog),
    results: $('.results', dialog),
    preview: $('.preview', dialog),
    hints: $('.hints', dialog),
    status: $('.status', dialog),
    tab: 'all',
    query,
    at: -1,
    entries: [],
    choosable: [],
    counts: new Map(),
    selection: V.selected ? { ...V.selected } : null,
    presets: [],
    folders: null,
    sound: null,
    block: null,
    replacements: [],
    sketches: new Map(),
  };
  const finder = $('.finder', dialog);
  finder.addEventListener('keydown', key);
  finder.addEventListener('input', (event) => {
    if (!event.target.matches('[data-find]')) return;
    F.query = F.field.value;
    F.at = -1;
    draw();
  });
  F.tabs.addEventListener('change', (event) => {
    setTab(event.target.value);
    F.field.focus();
  });
  F.results.addEventListener('pointermove', (event) => {
    const row = event.target.closest('[data-index]');
    if (row && Number(row.dataset.index) !== F.at) {
      F.at = Number(row.dataset.index);
      draw();
    }
  });
  F.results.addEventListener('click', (event) => {
    const row = event.target.closest('[data-index]');
    if (row) choose(F.entries[Number(row.dataset.index)], event.metaKey || event.ctrlKey);
  });
  F.preview.addEventListener('change', (event) => {
    const setting = highlighted()?.item?.setting;
    if (!setting || !event.target.matches('[data-setting]')) return;
    const { value } = event.target;
    if (setting.type === 'number') setting.set(Math.round(value));
    else setting.set(setting.choices.find(([v]) => String(v) === String(value))?.[0] ?? value);
    F.field.focus();
  });
  dialog.addEventListener('close', () => {
    dialog.remove();
    F = null;
  });
  F.field.value = query;
  draw();
  dialog.show();
  F.field.focus();
  load(F);
}

// What the finder asks the server for when it opens: the presets, the
// projects opened lately and beside the open one, the sound card's block
// sizes, and the devices that could stand in for a selected one.
async function load(finder) {
  const asks = [
    presets().then((list) => { finder.presets = list; }),
    project.folders().then((list) => { finder.folders = list; }).catch(() => {}),
    project.recent().then((list) => { S.recent = list.projects; }).catch(() => {}),
    project.settings().then((sound) => { finder.sound = sound; }).catch(() => {}),
  ];
  const s = finder.selection;
  const device = s && s.box && isDevice(s.box) && deviceInfo(s.box);
  if (device) asks.push(replacements(s.box, device.kind).then((list) => { finder.replacements = list || []; }));
  await Promise.all(asks);
  if (F === finder) draw();
}

// Wires what opens the finder besides its shortcut: the panel's field.
export function startFinder() {
  const field = $('#find');
  field.addEventListener('click', () => openFinder());
  field.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      openFinder();
    }
  });
  // Changes that arrive while it is open show in it, but not what modules
  // show as they play, which changes often and finds nothing new.
  listen((what) => {
    if (F && !(what.size === 1 && what.has('state'))) draw();
  });
}
