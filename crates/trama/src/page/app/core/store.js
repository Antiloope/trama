// SPDX-License-Identifier: GPL-3.0-or-later

// What the page knows. S is what the server said last; V is what only
// this page knows. Nothing here draws or talks to the server: actions
// change the store and call changed(), and the views that listen draw
// again, once, after everything that changed together.

export const S = {
  project: { folder: null, unsaved: false, autosave: true },
  card: null,
  modules: new Map(), // name -> { name, kind, ports: { inputs, outputs } | null }
  devices: new Map(), // name -> DeviceInfo
  connections: [],
  layout: new Map(), // name -> { x, y }
  transport: new Map(), // clock -> { playing, bpm }
  playhead: new Map(), // sequencer, or clock -> its sixteenth of the bar, from 1, or null
  steps: new Map(), // sequencer -> Map(step -> note | null)
  takes: new Map(), // recorder -> stopped, recording or paused
  warnings: [],
  kinds: [], // every kind of module, with its settings
  others: [], // devices plugged in that the project does not use
  samples: [],
  recordings: [], // the takes written in the project's recordings/
  recent: [], // folders of the projects opened or saved lately on this computer
  around: null, // the folders beside the open project, as GET /api/folders lists them
};

export const V = {
  live: false,
  view: 'modules', // the panel's list: modules, gear, takes, sounds or projects
  zoom: 1, // the canvas's scale
  selected: null, // { type: module | device | cable | input | output | point, … }
  zone: null, // pads being marked on a grid
  learning: null, // { to, shape, abort, message }
  finding: null, // { device, channel }: the MIDI channel a synth listens on, one channel at a time
  unfolded: new Set(), // folded groups opened: "module:group"
  picked: { sends: [], receives: [] }, // points picked with Shift, in order
  typed: new Map(), // device -> points typed for a MIDI controller
  arranged: new Map(), // where boxes with no place of their own go
  hidden: new Set(), // kinds of cable not drawn
  showAll: false, // the system's plumbing among the gear
  plugged: new Map(), // device plugged in -> when the page first saw it, 0 if there from the start
};

// A connection told twice, by an answer and by a change, is kept once.
export function keepConnections(made) {
  for (const connection of made) {
    if (!S.connections.some((c) => c.text === connection.text)) S.connections.push(connection);
  }
}

export function clearPicks() {
  V.picked = { sends: [], receives: [] };
}

const listeners = new Set();
const pending = new Set();
let after = [];

// Calls `listener(what)` with the Set of what changed: `patch` (boxes,
// cables, the project), `state` (what modules show as they play), `page`
// (what only this page knows), `lists` (the panel's lists) or `settings`
// (a module's settings, which no change carries).
export function listen(listener) {
  listeners.add(listener);
}

export function changed(what = 'patch') {
  if (!pending.size) queueMicrotask(flush);
  pending.add(what);
}

// Runs `work` once the views have drawn what changed.
export function afterDraw(work) {
  after.push(work);
  if (!pending.size) changed('page');
}

function flush() {
  const what = new Set(pending);
  pending.clear();
  for (const listener of listeners) listener(what);
  const works = after;
  after = [];
  for (const work of works) work();
}
