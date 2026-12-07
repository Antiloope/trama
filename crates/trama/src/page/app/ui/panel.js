// SPDX-License-Identifier: GPL-3.0-or-later

// The side panel: the project and its menu, the view keys and the list,
// the main clock, and a footer with the Sound dialog, the warnings that
// belong to no box, and the sound card's state.
//
// The main clock plays and stops, records with every recorder of the
// project, sets the tempo, and lights the sixteenth of the bar it is on.

import * as patch from '../actions/patch.js';
import { S, V, changed } from '../core/store.js';
import { looseWarnings, portOf } from '../core/patch.js';
import { $, fill, html } from '../lib/html.js';
import { ask } from './dialogs/dialog.js';
import { soundDialog } from './dialogs/sound.js';
import { drawList, startList } from './list.js';
import { openFinder } from './finder.js';
import { attempt, say } from './messages.js';
import { autosave, close, open, openFolder, projectName, save, saveAs } from './project.js';

export function drawPanel() {
  fill($('#project-name'), S.project.folder ? projectName() : 'scratch project');
  $('#project-state').hidden = !S.project.unsaved;
  $('#project').title = S.project.folder || 'The scratch project, which saves itself';
  $('#view').value = V.view;
  drawClock();
  drawFooter();
  drawList();
}

const recorders = () => [...S.modules.values()].filter((m) => m.kind === 'recorder').map((m) => m.name);
const taking = () => recorders().filter((name) => (S.takes.get(name) || 'stopped') !== 'stopped');

// Whether a recorder of the project takes, paused or not.
export const recording = () => taking().length > 0;

// The main clock: play and stop, record, its tempo, and its bar.
export function drawClock() {
  const frame = $('#clock');
  frame.hidden = !S.modules.has('clock');
  if (frame.hidden) return;
  const clock = S.transport.get('clock') || { playing: false, bpm: 120 };
  const play = $('#play');
  play.on = clock.playing;
  play.setAttribute('icon', clock.playing ? 'stop' : 'play');
  play.setAttribute('label', clock.playing ? 'Stop' : 'Play');
  $('#play-tip').setAttribute('text', clock.playing ? 'Stop' : 'Play');
  drawRecord();
  drawBar(clock.playing ? S.playhead.get('clock') : null);
  const tempo = $('#tempo');
  const span = (portOf('clock', 'tempo', 'inputs') || {}).span;
  if (span) {
    const [low, high] = span.split('..');
    tempo.setAttribute('min', low);
    tempo.setAttribute('max', high);
  }
  if (!tempo.matches(':focus-within') && tempo.value !== clock.bpm) tempo.value = clock.bpm;
}

// Record is lit while a recorder takes, paused or not.
function drawRecord() {
  const record = $('#record');
  const states = taking().map((name) => S.takes.get(name));
  record.on = states.length > 0;
  const text = !recorders().length ? 'Record: the project has no recorder'
    : states.length ? `Stop recording with ${plural(states.length, 'recorder')}` : `Record with ${plural(recorders().length, 'recorder')}`;
  record.setAttribute('label', states.length ? 'Stop recording' : 'Record');
  $('#record-tip').setAttribute('text', text);
}

const plural = (count, word) => `${count === 1 ? 'its' : `its ${count}`} ${word}${count === 1 ? '' : 's'}`;

// Sixteen lights, in beats of four, the one the main clock is on lit.
function drawBar(at) {
  const bar = $('#bar');
  fill(bar, html`${[0, 1, 2, 3].map((beat) => html`<span class="beat">${[1, 2, 3, 4].map((sixteenth) => {
    const step = beat * 4 + sixteenth;
    return html`<t-light state="${step === at ? 'live' : 'off'}"></t-light>`;
  })}</span>`)}`);
  const label = at ? `Beat ${Math.ceil(at / 4)}, sixteenth ${((at - 1) % 4) + 1}` : 'Stopped';
  if (bar.getAttribute('aria-label') !== label) bar.setAttribute('aria-label', label);
}

// Record starts a take on every recorder, or stops those that take, each
// as its own record input would.
export async function record() {
  const names = recorders();
  if (!names.length) {
    say('This project has no recorder to record with', { action: { label: 'Find one', run: () => openFinder('recorder') } });
    return;
  }
  const pressing = taking().length ? taking() : names;
  await Promise.all(pressing.map((name) => attempt(() => patch.press(name, 'record'))));
}

function drawFooter() {
  const card = S.card;
  const light = $('#card-light');
  light.setAttribute('state', !V.live ? 'missing' : card ? 'live' : 'off');
  light.setAttribute('label', !V.live ? 'Not connected to Trama' : card ? 'The sound card plays' : 'No sound card');
  fill($('#card'), card
    ? `${card.name} · ${card.sample_rate / 1000} kHz${card.block_size ? ` · ${card.block_size}` : ''}`
    : 'no sound card: nothing plays');
  $('#card').title = card ? `${card.name}, ${card.sample_rate / 1000} kHz, ${card.channels} out${card.input ? `, ${card.input.channels} in` : ''}${card.block_size ? `, blocks of ${card.block_size} frames` : ''}` : '';
  const loose = looseWarnings();
  const warnings = $('#warnings');
  warnings.hidden = !loose.length;
  fill(warnings, `${loose.length} warning${loose.length === 1 ? '' : 's'}`);
}

function projectMenu(fromKeyboard) {
  const menu = $('#project-menu');
  menu.items = [
    { label: 'Save', keys: 'mod+s', run: save },
    { label: 'Save as…', keys: 'mod+shift+s', run: saveAs },
    { label: 'Open…', keys: 'mod+o', run: open },
    { label: 'Recent', items: recentItems(), disabled: !recentItems().length },
    '-',
    { label: 'Autosave', chosen: S.project.autosave, disabled: !S.project.folder, run: () => autosave(!S.project.autosave) },
    { label: 'Close the project', disabled: !S.project.folder, run: close },
  ];
  menu.openBelow($('#project'), fromKeyboard);
}

// The projects opened or saved lately, but the open one.
function recentItems() {
  return S.recent.filter((folder) => folder !== S.project.folder).map((folder) => ({
    label: folder.split('/').filter(Boolean).pop() || folder,
    value: folder,
    run: () => openFolder(folder),
  }));
}

export function startPanel() {
  $('#project').addEventListener('click', (event) => projectMenu(event.detail === 0));
  $('#view').addEventListener('change', (event) => {
    V.view = event.target.value;
    changed('lists');
  });
  $('#play').addEventListener('click', () => attempt(() => patch.press('clock', 'play')));
  $('#record').addEventListener('click', record);
  $('#tempo').addEventListener('change', (event) => {
    const bpm = event.target.value;
    if (bpm > 0) attempt(() => patch.control('clock', 'tempo', { move: { value: bpm } }));
  });
  $('#sound').addEventListener('click', soundDialog);
  $('#warnings').addEventListener('click', () => ask({
    heading: 'Warnings',
    body: html`<ul class="plain">${looseWarnings().map((w) => html`<li>${w}</li>`)}</ul>`,
    actions: [{ label: 'Close', look: 'primary' }],
  }));
  startList();
}
