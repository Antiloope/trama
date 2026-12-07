// SPDX-License-Identifier: GPL-3.0-or-later

// The boxes of the canvas: a <t-box> for each module and device, with
// what it does in its middle and its jacks along its strip, and what is
// wrong with it, which lights it red. A box stays the same element while
// the project changes, so it keeps its place in a transition; only its
// middle or its jacks are written again when they change. Boxes and jacks
// take the keyboard's focus, and a jack says where it goes.

import { S, V } from '../core/store.js';
import {
  deviceJacks, deviceList, isLive, moduleJacks, needsClock, placeOf, portOf, spareControls, warningsOf, zoneColours, devicePoints,
} from '../core/patch.js';
import { cells, inZone } from '../core/zones.js';
import { $$, fill, flag, html } from '../lib/html.js';

// Everything a box shows, by its name.
export function boxes() {
  const all = new Map();
  for (const device of deviceList()) all.set(device.name, deviceBox(device));
  for (const module of S.modules.values()) all.set(module.name, moduleBox(module));
  return all;
}

// Makes `container` hold one <t-box> per box, in order, each up to date.
export function drawBoxes(container) {
  const wanted = boxes();
  const present = new Map($$(':scope > t-box', container).map((b) => [b.dataset.box, b]));
  for (const [name, element] of present) if (!wanted.has(name)) element.remove();
  for (const [name, box] of wanted) {
    let element = present.get(name);
    if (!element) {
      element = document.createElement('t-box');
      element.dataset.box = name;
      element.tabIndex = 0;
      element.append(document.createElement('div'));
      element.firstElementChild.className = 'middle';
      container.append(element);
    }
    for (const [attribute, value] of Object.entries(box.attributes)) {
      if (value === false || value == null) element.removeAttribute(attribute);
      else if (element.getAttribute(attribute) !== String(value === true ? '' : value)) element.setAttribute(attribute, value === true ? '' : value);
    }
    element.style.left = `${box.place.x}px`;
    element.style.top = `${box.place.y}px`;
    fill(element.firstElementChild, box.middle);
    const jacks = String(box.jacks);
    if (element.dataset.jacks !== jacks) {
      element.dataset.jacks = jacks;
      for (const jack of $$(':scope > [slot="jacks"]', element)) jack.remove();
      element.insertAdjacentHTML('beforeend', jacks);
    }
  }
}

const selectedBox = () => (V.selected && V.selected.box) || null;
const selectedPoint = () => (V.selected && V.selected.point) || null;

function jackMarkup(jack) {
  if (jack.foldBack) {
    return html`<button slot="jacks" dir="${jack.dir}" type="button" class="fold" data-fold-back="${jack.foldBack}" title="Fold ${jack.name}"><t-icon name="minus"></t-icon><span>${jack.name}</span></button>`;
  }
  const picked = jack.end && jack.end.point ? V.picked[jack.end.side].indexOf(jack.end.point) + 1 : 0;
  const end = jack.end
    ? jack.end.group ? html`data-group-${jack.end.side}="${jack.end.group}"` : html`data-${jack.end.side}="${jack.end.point}"`
    : '';
  return html`<t-jack slot="jacks" tabindex="${jack.end || jack.count ? 0 : -1}" role="button" to="${reaches(jack)}" dir="${jack.dir}" kind="${jack.kind}" name="${jack.name}" data-anchor="${jack.anchor}" ${end}
    ${jack.fold ? html`data-fold="${jack.fold}"` : ''} ${jack.count ? html`count="${jack.count}"` : ''} ${jack.colour ? html`colour="${jack.colour}"` : ''}
    ${picked ? html`picked="${picked}"` : ''} ${flag('connected', jack.connected)}
    ${flag('selected', jack.pending || (jack.point && selectedPoint() === jack.point))} title="${jack.point || jack.name}"></t-jack>`;
}

// The points a jack is connected to, for a screen reader.
function reaches(jack) {
  if (!jack.point) return '';
  const others = S.connections
    .filter((c) => c.from.text === jack.point || c.to.text === jack.point)
    .map((c) => (c.from.text === jack.point ? c.to.text : c.from.text));
  return [...new Set(others)].join(', ');
}

const problem = (text) => html`<span class="problem"><t-icon name="error"></t-icon>${text}</span>`;
const warned = (count) => `${count} warning${count === 1 ? '' : 's'}`;

function moduleBox(module) {
  const clockless = needsClock(module.name);
  const warnings = warningsOf(module.name);
  return {
    attributes: {
      name: module.name,
      kind: module.name === 'clock' ? 'main clock' : module.kind,
      light: clockless.length || warnings.length ? 'missing' : 'live',
      selected: selectedBox() === module.name,
    },
    place: placeOf(module.name),
    middle: html`${middleOf(module)}${clockless.length ? problem('needs a clock') : warnings.length ? problem(warned(warnings.length)) : ''}`,
    jacks: html`${moduleJacks(module.name).map(jackMarkup)}`,
  };
}

// What a module shows of what it does, as it plays.
function middleOf(module) {
  if (module.kind === 'clock') {
    const clock = S.transport.get(module.name) || { playing: false, bpm: 120 };
    const at = clock.playing ? S.playhead.get(module.name) : null;
    // Lit on the first sixteenth of each beat.
    const onBeat = Boolean(at) && at % 4 === 1;
    return html`<span class="readout"><t-light state="${onBeat ? 'live' : 'off'}" label="${clock.playing ? 'playing' : 'stopped'}"></t-light>${clock.bpm} BPM</span>`;
  }
  if (module.kind === 'step-sequencer') {
    const grid = (portOf(module.name, 'grid', 'inputs') || {}).grid;
    const count = grid ? grid[1] : 0;
    const notes = S.steps.get(module.name) || new Map();
    const at = S.playhead.get(module.name);
    const state = (step) => (step === at ? 'live' : notes.get(step) ? 'fixed' : 'off');
    return html`<span class="steps" role="img" aria-label="${at ? `step ${at} of ${count}` : `${count} steps`}">
      ${Array.from({ length: count }, (_, i) => html`<t-light state="${state(i + 1)}"></t-light>`)}</span>`;
  }
  if (module.kind === 'recorder') {
    const take = S.takes.get(module.name) || 'stopped';
    return html`<span class="readout"><t-light state="${take === 'stopped' ? 'off' : take === 'recording' ? 'live' : 'fixed'}" colour="record" ${flag('pulse', take === 'recording')}></t-light>${take}</span>`;
  }
  return '';
}

function deviceBox(device) {
  const missing = !isLive(device);
  // A device that is not plugged in says so already.
  const warnings = missing ? [] : warningsOf(device.name);
  return {
    attributes: {
      name: device.name, kind: device.kind, device: true, missing, light: warnings.length ? 'missing' : null, selected: selectedBox() === device.name,
    },
    place: placeOf(device.name),
    middle: html`${padsOf(device)}${sparesOf(device)}${warnings.length ? problem(warned(warnings.length)) : ''}`,
    jacks: html`${deviceJacks(device).map(jackMarkup)}`,
  };
}

// A grid's pads and the buttons beside its rows, coloured by the zone each
// one goes to, for marking a new zone by dragging across them.
function padsOf(device) {
  const size = device.offers && device.offers.pads;
  if (!size) return '';
  const zones = [...zoneColours(device).entries()].map(([text, colour]) => {
    const point = devicePoints(device).sources.find(([t]) => t === text)[1];
    return [cells(point), colour];
  });
  const padZone = (r, c) => (zones.find(([z]) => z.rows && r >= z.rows[0] && r <= z.rows[1] && c >= z.columns[0] && c <= z.columns[1]) || [])[1];
  const besideZone = (r) => (zones.find(([z]) => z.beside && r >= z.beside[0] && r <= z.beside[1]) || [])[1];
  const pad = (r, c, zone, beside) => html`<i data-pad="${device.name}|${r}|${beside ? 'beside' : c}" class="${beside ? 'beside' : ''}"
    ${zone ? html`style="--zone: var(--${zone})"` : ''} ${flag('data-chosen', inZone(device.name, r, c, beside))}
    title="${beside ? `row_button:${r}` : `pad:${r},${c}`}"></i>`;
  const rows = [];
  for (let r = size.rows; r >= 1; r--) {
    for (let c = 1; c <= size.columns; c++) rows.push(pad(r, c, padZone(r, c), false));
    rows.push(pad(r, 0, besideZone(r), true));
  }
  return html`<span class="pads" style="--columns: ${size.columns}" aria-label="Pads: drag across them to mark a zone">${rows}</span>`;
}

// Controls that nothing uses yet, to drag to an input, and a field to
// name those of a MIDI controller, which are not known before they move.
function sparesOf(device) {
  const spares = spareControls(device);
  const typing = device.offers && device.offers.midi_controls;
  if (!spares.length && !typing) return '';
  return html`<span class="spares">
    ${spares.map((text) => html`<button class="chip" type="button" data-sends="${text}" title="${text}">${text.slice(device.name.length + 1)}</button>`)}
    ${typing ? html`<span class="typed" data-typed="${device.name}"><t-field placeholder="knob:1,74 or keys:1,36-59" label="A control of ${device.name}"></t-field></span>` : ''}
  </span>`;
}
