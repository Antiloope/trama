// SPDX-License-Identifier: GPL-3.0-or-later

// The panel's list, which its view keys choose: the kinds of module and
// the gear (Modules), the takes its recorders wrote (Takes), the
// project's samples (Sounds), or the projects of this computer
// (Projects). Dragging a row of Modules onto the canvas places it where it
// is dropped; a click places it near the top of the view, or shows a box
// that is placed already. Resting the pointer on a row shows what it
// stands for at a glance. A click on a project opens it.

import * as patch from '../actions/patch.js';
import { S, V, afterDraw, changed } from '../core/store.js';
import { deviceList, gearColours, isLive } from '../core/patch.js';
import { $, fill, flag, html } from '../lib/html.js';
import { follow } from '../lib/pointer.js';
import { middleOfView, onCanvas, overCanvas, reveal } from './canvas.js';
import { addDevice, addModule } from './dialogs/add.js';
import { glanceAt, hideGlance } from './glance.js';
import { attempt } from './messages.js';
import { open, openFolder } from './project.js';

const list = $('#list');

const jacksOf = (device) => gearColours(device.kind, device.offers);

const VIEWS = { modules, takes, sounds, projects };

export function drawList() {
  fill(list, (VIEWS[V.view] || modules)());
}

function modules() {
  const count = (kind) => [...S.modules.values()].filter((m) => m.kind === kind).length;
  const plumbing = S.others.filter((o) => o.system).length;
  return html`
    <t-section>Modules</t-section>
    ${S.kinds.map((k) => html`<t-row role="button" data-kind="${k.kind}" count="${count(k.kind) || ''}" title="Drag onto the canvas to add a ${k.kind}">${k.kind}</t-row>`)}
    <t-section>Gear${plumbing ? html`<t-button slot="end" look="drawn" toggle data-show-all ${flag('on', V.showAll)}>${V.showAll ? 'Hide system' : `Show all · ${plumbing}`}</t-button>` : ''}</t-section>
    ${deviceList().map((d) => html`<t-row role="button" data-device="${d.name}" jacks="${jacksOf(d)}" state="${isLive(d) ? 'placed' : 'missing'}" title="${d.looks_for}">${d.name}</t-row>`)}
    ${othersByGear()}`;
}

// The devices plugged in that the project does not use, with the ports
// of one piece of gear together. A device on its own is one row; one with
// several ports keeps its name above them, so a following device is never
// read as one of its ports.
function othersByGear() {
  const groups = [];
  S.others.forEach((other, i) => {
    if (other.system && !V.showAll) return;
    const last = groups[groups.length - 1];
    if (last && last.name === other.group) last.items.push([other, i]);
    else groups.push({ name: other.group, items: [[other, i]] });
  });
  const row = ([other, i], label) => html`<t-row role="button" data-other="${i}" jacks="${jacksOf(other)}" state="new" title="${other.group || other.name}: drag onto the canvas to add it">${label}</t-row>`;
  return groups.map((group) => {
    const [only] = group.items;
    return group.items.length === 1 && !only[0].part
      ? row(only, only[0].name)
      : html`<div class="gear" role="group" aria-label="${group.name}"><span class="gear-name">${group.name}</span>${group.items.map((item) => row(item, item[0].part || item[0].name))}</div>`;
  });
}

function sounds() {
  return html`<t-section>Samples · ${S.samples.length}</t-section>
    ${S.samples.length
    ? S.samples.map((s) => html`<t-row data-static tabindex="-1" count="${(s.frames / s.sample_rate).toFixed(1)} s" title="${s.file}">${s.file}</t-row>`)
    : html`<t-empty shape="row">No samples in this project</t-empty>`}`;
}

// The takes, by recorder, each recorder's newest first; a recorder that
// records says so on its title.
function takes() {
  if (!S.recordings.length) {
    return html`<t-section>Takes</t-section><t-empty shape="row">No takes yet: a recorder writes them here</t-empty>`;
  }
  const byRecorder = new Map();
  for (const take of S.recordings) {
    if (!byRecorder.has(take.recorder)) byRecorder.set(take.recorder, []);
    byRecorder.get(take.recorder).push(take);
  }
  return [...byRecorder].map(([recorder, list]) => {
    const state = S.takes.get(recorder) || 'stopped';
    const light = state === 'stopped' ? ''
      : html`<t-light slot="end" state="${state === 'recording' ? 'live' : 'fixed'}" colour="record" ${flag('pulse', state === 'recording')} label="${recorder} is ${state}"></t-light>`;
    return html`<t-section>${recorder} · ${list.length}${light}</t-section>
      ${list.map((t) => html`<t-row data-static tabindex="-1" count="${duration(t.seconds)}" title="${t.folder}, ${t.channels === 1 ? 'mono' : 'stereo'}">${when(t.time)}</t-row>`)}`;
  });
}

// A take's folder name, 2026-12-06-21-30-05, as a date and a time.
function when(time) {
  const [y, mo, d, h, mi, sec, again] = time.split('-');
  if (!sec) return time;
  return `${y}-${mo}-${d} ${h}:${mi}:${sec}${again ? ` (${again})` : ''}`;
}

function duration(seconds) {
  const whole = Math.round(seconds);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`;
}

const baseName = (path) => path.split('/').filter(Boolean).pop() || path;

// The projects opened or saved lately, then those beside the open one.
function projects() {
  const open = S.project.folder;
  const row = (path) => html`<t-row role="button" data-project="${path}" count="${path === open ? 'open' : ''}" title="${path}">${baseName(path)}</t-row>`;
  const around = S.around;
  const join = (name) => (around.path === '/' ? `/${name}` : `${around.path}/${name}`);
  const beside = around ? around.folders.filter((f) => f.project).map((f) => join(f.name)).filter((path) => !S.recent.includes(path)) : [];
  const openButton = html`<t-button slot="end" look="drawn" data-open>Open…</t-button>`;
  if (!S.recent.length && !beside.length) {
    return html`<t-section>Projects${openButton}</t-section><t-empty shape="row">No projects yet: save this one with <t-keycap keys="mod+s"></t-keycap></t-empty>`;
  }
  return html`
    ${S.recent.length ? html`<t-section>Recent${openButton}</t-section>${S.recent.map(row)}` : ''}
    ${beside.length ? html`<t-section title="${around.path}">In ${baseName(around.path)}${S.recent.length ? '' : openButton}</t-section>${beside.map(row)}` : ''}`;
}

// What a row stands for.
function itemOf(row) {
  if (row.dataset.kind) return { kind: S.kinds.find((k) => k.kind === row.dataset.kind) };
  if (row.dataset.other) return { other: S.others[Number(row.dataset.other)] };
  if (row.dataset.device) return { device: row.dataset.device };
  if (row.dataset.project) return { project: row.dataset.project };
  return null;
}

function placeAt(item, at) {
  if (item.kind) addModule(item.kind, at);
  else if (item.other) addDevice(item.other, at);
  else if (item.device) {
    attempt(() => patch.place(item.device, at));
    changed('patch');
  }
}

function choose(item) {
  if (item.project) {
    if (item.project !== S.project.folder) openFolder(item.project);
  } else if (item.device) {
    V.selected = { type: 'device', box: item.device };
    changed('page');
    afterDraw(() => reveal(item.device));
  } else {
    placeAt(item, middleOfView());
  }
}

export function startList() {
  list.addEventListener('pointerover', (event) => {
    const row = event.target.closest('t-row');
    const item = row && itemOf(row);
    if (item && !item.project && event.pointerType !== 'touch') glanceAt(row, item);
    else hideGlance();
  });
  list.addEventListener('pointerleave', hideGlance);
  addEventListener('scroll', hideGlance, true);
  list.addEventListener('pointerdown', (event) => {
    hideGlance();
    const row = event.target.closest('t-row');
    const item = row && itemOf(row);
    if (!item || event.button !== 0) return;
    event.preventDefault();
    if (item.project) {
      follow(event, { end: (e, moved, cancelled) => moved || cancelled || choose(item) });
      return;
    }
    let ghost = null;
    follow(event, {
      move(e) {
        if (!ghost) {
          ghost = document.createElement('div');
          ghost.className = 'ghost';
          ghost.textContent = row.textContent;
          document.body.append(ghost);
        }
        ghost.style.left = `${e.clientX}px`;
        ghost.style.top = `${e.clientY}px`;
        ghost.classList.toggle('over', overCanvas(e));
      },
      end(e, moved, cancelled) {
        ghost?.remove();
        if (cancelled) return;
        if (!moved) choose(item);
        else if (overCanvas(e)) {
          const at = onCanvas(e.clientX, e.clientY);
          placeAt(item, { x: Math.max(0, at.x - 40), y: Math.max(0, at.y - 20) });
        }
      },
    });
  });
  list.addEventListener('keydown', (event) => {
    const row = event.target.closest('t-row');
    const item = row && itemOf(row);
    if (item && (event.key === 'Enter' || event.key === ' ')) {
      event.preventDefault();
      choose(item);
    }
  });
  list.addEventListener('click', (event) => {
    if (event.target.closest('[data-open]')) open();
  });
  list.addEventListener('change', (event) => {
    if (!event.target.matches('[data-show-all]')) return;
    V.showAll = event.target.on;
    changed('lists');
  });
}
