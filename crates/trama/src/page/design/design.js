// SPDX-License-Identifier: GPL-3.0-or-later

// The design page: fills in what its specimens need that markup cannot
// say (swatches, menus, cables, the detail's leader lines) and makes the
// buttons that open things open them.

import { say, ICONS } from './parts.js';

const $ = (selector) => document.querySelector(selector);

// The theme: the system's unless one is chosen.
function useTheme(theme) {
  if (theme === 'system') delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
  for (const choice of [$('#theme'), $('#page-theme')]) {
    if (choice.value !== theme) choice.value = theme;
  }
  requestAnimationFrame(drawPatch);
}
$('#theme').addEventListener('change', (event) => useTheme(event.target.value));
$('#page-theme').addEventListener('change', (event) => useTheme(event.target.value));

// Colours: each swatch shows the value its token takes in this theme.
const SWATCHES = [
  'bg', 'surface', 'raised', 'highest', 'line', 'ink', 'mute', 'accent', 'on-accent', 'soft', 'on-soft', 'error',
  'audio', 'control', 'notes', 'clock', 'lights', 'lit', 'unlit',
  'zone-1', 'zone-2', 'zone-3', 'zone-4', 'zone-5', 'zone-6', 'zone-7', 'zone-8',
  'paper', 'plan-line', 'plan-edge', 'plan-label', 'plan-fill', 'well', 'hole',
];
function drawSwatches() {
  $('#swatches').replaceChildren(...SWATCHES.map((name) => {
    const swatch = document.createElement('div');
    swatch.className = 'swatch';
    const sample = document.createElement('i');
    sample.style.background = `var(--${name})`;
    const label = document.createElement('b');
    label.textContent = `--${name}`;
    const value = document.createElement('span');
    swatch.append(sample, label, value);
    return swatch;
  }));
  showSwatchValues();
}
function showSwatchValues() {
  for (const swatch of document.querySelectorAll('.swatch')) {
    const colour = getComputedStyle(swatch.querySelector('i')).backgroundColor;
    swatch.querySelector('span').textContent = hex(colour);
  }
}
function hex(colour) {
  const parts = colour.match(/[\d.]+/g)?.map(Number) ?? [];
  if (parts.length < 3) return colour;
  const code = `#${parts.slice(0, 3).map((n) => Math.round(n).toString(16).padStart(2, '0')).join('').toUpperCase()}`;
  return parts.length > 3 && parts[3] < 1 ? `${code} · ${Math.round(parts[3] * 100)} %` : code;
}
new MutationObserver(() => requestAnimationFrame(showSwatchValues)).observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => requestAnimationFrame(showSwatchValues));
drawSwatches();

// Icons.
$('#icons-grid').replaceChildren(...ICONS.map((name) => {
  const figure = document.createElement('figure');
  figure.innerHTML = `<t-icon name="${name}"></t-icon><figcaption>${name}</figcaption>`;
  return figure;
}));

// The main clock's 16 steps: the playing one glows.
$('#steps').replaceChildren(...Array.from({ length: 16 }, (_, i) => {
  const light = document.createElement('t-light');
  light.setAttribute('state', i === 5 ? 'live' : [0, 4, 8, 12].includes(i) ? 'fixed' : 'off');
  return light;
}));

// Menus.
const RECENT = [
  { label: 'sunday-loops' },
  { label: 'live-01' },
  { label: 'sketch' },
];
const PROJECT_MENU = [
  { label: 'Save', keys: 'mod+s' },
  { label: 'Save as…', keys: 'mod+shift+s' },
  { label: 'Open…', keys: 'mod+o' },
  { label: 'Recent', items: RECENT },
  '-',
  { label: 'Close the project' },
];
const BOX_MENU = [
  { label: 'Rename', keys: 'enter' },
  { label: 'Preset', items: [{ label: 'bass' }, { label: 'lead' }, { label: 'pad' }] },
  { label: 'Duplicate', keys: 'mod+d' },
  { label: 'Learn a control' },
  '-',
  { label: 'Remove', keys: 'backspace', danger: true },
];
let card = 'system';
function cardMenu() {
  return [['system', 'System default'], ['usb', 'USB audio 2'], ['hdmi', 'HDMI']].map(([value, label]) => ({
    label, value, chosen: value === card, run: () => { card = value; $('#menu-card').items = cardMenu(); },
  }));
}
$('#menu-project').items = PROJECT_MENU;
$('#menu-box').items = BOX_MENU;
$('#menu-card').items = cardMenu();
for (const menu of document.querySelectorAll('t-menu')) {
  menu.addEventListener('choose', (event) => say(`Chose ${event.detail.label}`));
}
const floating = document.createElement('t-menu');
floating.items = PROJECT_MENU;
floating.addEventListener('choose', (event) => say(`Chose ${event.detail.label}`));
document.body.append(floating);
$('#open-menu').addEventListener('click', (event) => floating.openBelow($('#open-menu'), event.detail === 0));

// Dialogs: the inline specimens stay; these open the real thing.
const modals = new Map();
for (const opener of document.querySelectorAll('[data-open]')) {
  opener.addEventListener('click', () => {
    const id = opener.dataset.open;
    if (!modals.has(id)) {
      const copy = $(`#${id}`).cloneNode(true);
      copy.removeAttribute('inline');
      copy.id = `${id}-modal`;
      for (const named of copy.querySelectorAll('[id]')) named.removeAttribute('id');
      document.body.append(copy);
      for (const close of copy.querySelectorAll('[data-close]')) close.addEventListener('click', () => copy.close(close.textContent));
      copy.querySelector('[danger]')?.addEventListener('click', () => copy.close('discard'));
      modals.set(id, copy);
    }
    modals.get(id).show();
  });
}
function showLatency() {
  const rate = Number($('#rate').value);
  const block = Number($('#block').value);
  $('#latency').textContent = (block / rate).toFixed(1);
}
$('#rate').addEventListener('change', showLatency);
$('#block').addEventListener('change', showLatency);
showLatency();

// Messages.
$('#say-info').addEventListener('click', () => say('Saved night-set'));
$('#say-undo').addEventListener('click', () => say('Removed bass', { action: { label: 'Undo', run: () => say('Put bass back') } }));
$('#say-problem').addEventListener('click', () => say('Could not open sunday-loops: the file is damaged.', { problem: true, action: { label: 'Details' } }));
let recording = null;
$('#say-live').addEventListener('click', () => {
  if (recording) return;
  const started = Date.now();
  recording = say('Recording to takes', { live: true });
  const time = document.createElement('span');
  time.slot = 'end';
  time.className = 'time';
  const stop = document.createElement('t-button');
  stop.slot = 'end';
  stop.setAttribute('look', 'drawn');
  stop.textContent = 'Stop';
  recording.element.append(time, stop);
  const tick = () => {
    const seconds = Math.floor((Date.now() - started) / 1000);
    time.textContent = `${String(Math.floor(seconds / 60)).padStart(2, '0')}:${String(seconds % 60).padStart(2, '0')}`;
  };
  tick();
  const timer = setInterval(tick, 500);
  stop.addEventListener('click', () => {
    clearInterval(timer);
    recording.end();
    recording = null;
    say(`Kept a take of ${time.textContent}`);
  });
});

// The patch: cables between the jacks, and choosing a box by its name.
// A click on a cable selects it.
const CABLES = [
  ['j-clock-out', 'j-seq-clock', 'clock'],
  ['j-seq-notes', 'j-bass-notes', 'notes'],
  ['j-keys-knob', 'j-bass-res', 'control', 'cable', { lit: true }],
  ['j-bass-out', 'j-mix-1', 'audio', 'cable', { count: 2 }],
  ['j-seq-lights', 'j-keys-lights', 'lights', 'light'],
  ['j-pedal', 'j-mix-level', 'control', 'missing'],
];
let chosenCable = '2';
function drawPatch() {
  const layer = $('#cables');
  layer.cables = CABLES.map(([from, to, kind, look, more], index) => ({
    from: layer.at($(`#${from}`)), to: layer.at($(`#${to}`)), kind, look, ...more, id: String(index), selected: String(index) === chosenCable,
  }));
  pointSheets();
}
$('#cables').addEventListener('choose', (event) => {
  chosenCable = event.detail;
  drawPatch();
});
for (const box of document.querySelectorAll('#patch t-box')) {
  box.shadowRoot.querySelector('.head').addEventListener('click', () => {
    for (const other of document.querySelectorAll('#patch t-box')) other.toggleAttribute('selected', other === box);
  });
}

// The detail: each sheet points at its box.
function pointSheets() {
  for (const [sheet, box] of [['#bass-sheet', '#bass-box'], ['#seq-sheet', '#seq-box']]) {
    const b = $(box);
    $(sheet).point(b.offsetLeft + b.offsetWidth / 2, b.offsetTop - 4, b.getAttribute('name'));
  }
  const beside = $('#lead-box');
  $('#lead-sheet').point(beside.offsetLeft + beside.offsetWidth, beside.offsetTop + 22, beside.getAttribute('name'));
}
function replay() {
  pointSheets();
  $('#bass-sheet').reveal();
  setTimeout(() => $('#seq-sheet').reveal(), 300);
  setTimeout(() => $('#lead-sheet').reveal(), 600);
}
$('#replay').addEventListener('click', replay);

addEventListener('resize', drawPatch);
document.fonts?.ready.then(drawPatch);
requestAnimationFrame(() => requestAnimationFrame(drawPatch));
