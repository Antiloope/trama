// SPDX-License-Identifier: GPL-3.0-or-later

// Keeps the store in step with the server: a snapshot, then each change
// the WebSocket sends, and what the changes do not carry (a module's
// ports, the warnings, the panel's lists), asked for when they may have
// changed.

import { get } from '../core/api.js';
import * as project from './project.js';
import { S, V, changed, clearPicks, keepConnections } from '../core/store.js';

export function apply(event) {
  if (event.snapshot) snapshot(event.snapshot);
  else if (event.change) change(event.change);
}

// A snapshot comes when another project opens, and after a box is renamed
// or a module's settings change: in the same project, a box that is still
// there stays selected.
function snapshot(status) {
  const sameProject = S.project && status.project && S.project.folder === status.project.folder;
  S.project = status.project;
  S.card = status.sound_card || null;
  S.modules = new Map(status.modules.map((m) => [m.name, { ...m, ports: null }]));
  S.devices = new Map(status.devices.map((d) => [d.name, d]));
  S.connections = status.connections;
  S.layout = new Map((status.layout || []).map((p) => [p.name, { x: p.x, y: p.y }]));
  S.transport = new Map();
  S.playhead = new Map();
  S.steps = new Map();
  S.takes = new Map();
  S.warnings = status.warnings;
  for (const shown of status.state) state(shown);
  const box = V.selected && ['module', 'device'].includes(V.selected.type) ? V.selected.box : null;
  const stays = sameProject && box && (S.modules.has(box) || S.devices.has(box));
  if (!stays) V.selected = null;
  V.zone = null;
  clearPicks();
  V.arranged = new Map();
  changed('patch');
  Promise.all([...S.modules.keys()].map(fetchPorts)).then(() => {
    V.arranged = new Map();
    changed('patch');
  });
  refreshLists();
}

// With `adding`, a module the changes have not told of yet joins the
// store.
async function fetchPorts(name, adding = false) {
  try {
    const ports = await get(`/api/ports/${encodeURIComponent(name)}`);
    if (adding && !S.modules.has(name)) S.modules.set(name, { ...ports.module, ports: null });
    const module = S.modules.get(name);
    if (module) module.ports = { inputs: ports.inputs, outputs: ports.outputs };
  } catch {
    // A module removed meanwhile has no ports to show.
  }
}

// Makes sure the store has module `name` and its ports, which arrive a
// moment after the server answers that it added it.
export async function ensurePorts(name) {
  const module = S.modules.get(name);
  if (!module || !module.ports) await fetchPorts(name, true);
}

// What modules show as they play. Says whether it was one of those.
function state(change) {
  if (change.transport) {
    const { clock, playing, bpm } = change.transport;
    const was = S.transport.get(clock);
    S.transport.set(clock, { playing, bpm });
    if (was && was.playing && !playing) for (const name of S.playhead.keys()) S.playhead.set(name, null);
  } else if (change.playhead) {
    S.playhead.set(change.playhead.module, change.playhead.step);
  } else if (change.step) {
    const { module, step, note } = change.step;
    if (!S.steps.has(module)) S.steps.set(module, new Map());
    S.steps.get(module).set(step, note || null);
  } else if (change.take) {
    S.takes.set(change.take.module, change.take.state);
    // A take that starts is a folder on disk already.
    refreshTakes();
  } else {
    return false;
  }
  return true;
}

function change(c) {
  if (state(c)) {
    changed('state');
    return;
  }
  if (c.project) {
    const moved = c.project.folder !== S.project.folder;
    S.project = c.project;
    if (moved) refreshProjects();
  } else if (c.recorded) {
    refreshTakes();
    return;
  } else if (c.module_added) {
    const { name, kind } = c.module_added;
    S.modules.set(name, { name, kind, ports: null });
    fetchPorts(name).then(() => changed('patch'));
  } else if (c.module_removed) {
    S.modules.delete(c.module_removed.name);
    S.layout.delete(c.module_removed.name);
  } else if (c.connected) {
    keepConnections([c.connected.connection]);
  } else if (c.disconnected) {
    const gone = c.disconnected.connection.text;
    S.connections = S.connections.filter((x) => x.text !== gone);
  } else if (c.device) {
    S.devices.set(c.device.name, c.device);
  } else if (c.device_removed) {
    S.devices.delete(c.device_removed.name);
    S.layout.delete(c.device_removed.name);
  } else if (c.layout) {
    const { name, x, y } = c.layout;
    S.layout.set(name, { x, y });
  } else if (c.sample_added) {
    S.samples = [...S.samples.filter((s) => s.file !== c.sample_added.file), c.sample_added];
    changed('lists');
    return;
  } else {
    return;
  }
  if (c.connected || c.disconnected || c.device || c.device_removed || c.module_added || c.module_removed) refreshWarnings();
  if (c.device || c.device_removed) refreshOthers();
  changed('patch');
}

// Warnings are in the status, not in the changes.
let warningsTimer = null;
function refreshWarnings() {
  clearTimeout(warningsTimer);
  warningsTimer = setTimeout(async () => {
    try {
      S.warnings = (await get('/api/status')).warnings;
      changed('patch');
    } catch {
      // The next change asks again.
    }
  }, 300);
}

// The panel's lists: the kinds of module, the devices plugged in that the
// project does not use, the project's samples and takes, and the projects
// of this computer.
export async function refreshLists() {
  try {
    if (!S.kinds.length) S.kinds = (await get('/api/kinds')).kinds;
    S.samples = (await get('/api/samples')).samples;
  } catch {
    // The list stays as it was.
  }
  await Promise.all([refreshOthers(), refreshTakes(), refreshProjects()]);
  changed('lists');
}

// A take's length grows while it is written, so a take that changes asks
// once more a moment later.
let takesTimer = null;
export async function refreshTakes() {
  clearTimeout(takesTimer);
  try {
    S.recordings = (await project.takes()).takes;
    changed('lists');
  } catch {
    // The list stays as it was.
  }
  if ([...S.takes.values()].some((state) => state !== 'stopped')) takesTimer = setTimeout(refreshTakes, 2000);
}

// The projects opened or saved lately, and those beside the open one.
export async function refreshProjects() {
  const [recent, around] = await Promise.all([
    project.recent().then((list) => list.projects, () => S.recent),
    project.folders().catch(() => S.around),
  ]);
  S.recent = recent;
  S.around = around;
  changed('lists');
}

// Nothing says when a device is plugged in, so the page asks again now
// and then, and whenever it comes back into view.
let othersSeen = false;

export async function refreshOthers() {
  try {
    S.others = (await get('/api/devices')).others;
    for (const other of S.others) if (!V.plugged.has(other.name)) V.plugged.set(other.name, othersSeen ? Date.now() : 0);
    othersSeen = true;
    changed('lists');
  } catch {
    // The list stays as it was.
  }
}
