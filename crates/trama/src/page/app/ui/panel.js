// SPDX-License-Identifier: GPL-3.0-or-later

// The side panel: the project and its menu, the view keys and the list,
// the main clock, and a footer with the Sound dialog, the warnings that
// belong to no box, and the sound card's state.

import * as patch from '../actions/patch.js';
import { S, V, changed } from '../core/store.js';
import { looseWarnings, portOf } from '../core/patch.js';
import { $, fill, html } from '../lib/html.js';
import { ask } from './dialogs/dialog.js';
import { soundDialog } from './dialogs/sound.js';
import { drawList, startList } from './list.js';
import { attempt } from './messages.js';
import { autosave, close, open, projectName, save, saveAs } from './project.js';

export function drawPanel() {
  fill($('#project-name'), S.project.folder ? projectName() : 'scratch project');
  $('#project-state').hidden = !S.project.unsaved;
  $('#project').title = S.project.folder || 'The scratch project, which saves itself';
  $('#view').value = V.view;
  drawClock();
  drawFooter();
  drawList();
}

// The main clock: play and stop, and its tempo.
export function drawClock() {
  const frame = $('#clock');
  frame.hidden = !S.modules.has('clock');
  if (frame.hidden) return;
  const clock = S.transport.get('clock') || { playing: false, bpm: 120 };
  const play = $('#play');
  play.on = clock.playing;
  play.setAttribute('icon', clock.playing ? 'stop' : 'play');
  fill(play, clock.playing ? 'Stop' : 'Play');
  const tempo = $('#tempo');
  const span = (portOf('clock', 'tempo', 'inputs') || {}).span;
  if (span) {
    const [low, high] = span.split('..');
    tempo.setAttribute('min', low);
    tempo.setAttribute('max', high);
  }
  if (!tempo.matches(':focus-within') && tempo.value !== clock.bpm) tempo.value = clock.bpm;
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
    '-',
    { label: 'Autosave', chosen: S.project.autosave, disabled: !S.project.folder, run: () => autosave(!S.project.autosave) },
    { label: 'Close the project', disabled: !S.project.folder, run: close },
  ];
  menu.openBelow($('#project'), fromKeyboard);
}

export function startPanel() {
  $('#project').addEventListener('click', (event) => projectMenu(event.detail === 0));
  $('#view').addEventListener('change', (event) => {
    V.view = event.target.value;
    changed('lists');
  });
  $('#play').addEventListener('click', () => attempt(() => patch.press('clock', 'play')));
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
