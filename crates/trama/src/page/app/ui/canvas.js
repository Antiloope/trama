// SPDX-License-Identifier: GPL-3.0-or-later

// The canvas: a dotted floor that pans when dragged, with the boxes and
// the cables on it. What a pointer does here:
//
// - on a box's name: a click selects the box, a drag moves it;
// - on a jack: a click selects it, Shift+click picks it, a drag draws a
//   cable that connects where it is dropped (only the jacks it can go to
//   light up); a drag from an input that has a cable moves that cable;
// - on a folded group: a click unfolds it, and its fold button folds it
//   back;
// - across a grid's pads: marks a zone;
// - on a cable: selects it;
// - on the bare floor: a click clears the selection, a drag pans.
//
// It zooms with its control, Ctrl or ⌘ and the wheel (a trackpad's pinch
// comes as that), and two fingers on a touch screen, which also pan; a
// second finger stops what the first one was dragging. The boxes and
// cables are drawn at their places on the canvas, and the world that holds
// them is scaled: a point of the window is turned into one of the canvas
// by onCanvas(). A box with the keyboard's focus moves with the arrows.

import * as patch from '../actions/patch.js';
import { remember } from '../actions/undo.js';
import { S, V, changed, clearPicks } from '../core/store.js';
import { canMeet, cableOf, columns, deviceList, isDevice, ownerOf, pairsOf, placeOf, reach } from '../core/patch.js';
import { zoneText } from '../core/zones.js';
import { $, $$ } from '../lib/html.js';
import { follow, letGo, under } from '../lib/pointer.js';
import { drawBoxes } from './boxes.js';
import { drawCables } from './cables.js';
import { offerUndo } from './edit.js';
import { attempt, say } from './messages.js';
import { renameBox } from './rename.js';
import { placeSheet } from './sheet.js';

export const ENDS = '[data-sends], [data-receives], [data-group-sends], [data-group-receives]';
const SENDS = '[data-sends], [data-group-sends]';
const RECEIVES = '[data-receives], [data-group-receives]';

const stage = $('#stage');
const extent = $('#extent');
const world = $('#world');
const boxes = $('#boxes');
const layer = $('#cables');

export function drawCanvas() {
  drawBoxes(boxes);
  const unplaced = [...S.modules.keys(), ...deviceList().map((d) => d.name)].some((n) => !S.layout.has(n) && !V.arranged.has(n));
  if (unplaced) {
    V.arranged = arrange();
    drawBoxes(boxes);
  }
  sizeWorld();
  drawCables();
  const bare = !S.connections.length && !S.devices.size && [...S.modules.keys()].every((name) => name === 'clock');
  $('#empty').hidden = !bare;
}

let cablesQueued = false;
export function queueCables() {
  if (cablesQueued) return;
  cablesQueued = true;
  requestAnimationFrame(() => {
    cablesQueued = false;
    drawCables();
    placeSheet({ move: false });
  });
}

// Places for every box, in columns: devices that send, modules by how far
// they are from them, devices that receive.
function arrange() {
  const sizes = new Map($$('t-box', boxes).map((b) => [b.dataset.box, { width: b.offsetWidth, height: b.offsetHeight }]));
  const places = new Map();
  let x = 32;
  for (const column of columns()) {
    let y = 32;
    let widest = 0;
    for (const name of column) {
      const size = sizes.get(name) || { width: 220, height: 160 };
      places.set(name, { x, y });
      y += size.height + 64;
      widest = Math.max(widest, size.width);
    }
    x += widest + 96;
  }
  return places;
}

// Gives every box the place it would have in columns, and keeps it.
export async function arrangeAll() {
  const places = arrange();
  for (const [name, place] of places) S.layout.set(name, place);
  changed('patch');
  for (const [name, place] of places) await attempt(() => patch.place(name, place));
}

// Sizes the world, in the canvas's units, and what scrolls, in the
// window's, for the view to scroll to `scroll`.
function sizeWorld(scroll = { left: stage.scrollLeft, top: stage.scrollTop }) {
  const zoom = V.zoom;
  const right = 200;
  // Never smaller than what is in view, so the view does not jump when
  // a box goes or the sheet closes.
  let width = (Math.max(0, scroll.left) + stage.clientWidth) / zoom;
  let height = (Math.max(0, scroll.top) + stage.clientHeight) / zoom;
  for (const box of boxes.children) {
    width = Math.max(width, box.offsetLeft + box.offsetWidth + right);
    height = Math.max(height, box.offsetTop + box.offsetHeight + 240);
  }
  world.style.width = `${width}px`;
  world.style.height = `${height}px`;
  extent.style.width = `${width * zoom}px`;
  extent.style.height = `${height * zoom}px`;
}

// Where a point of the window is on the canvas.
export function onCanvas(x, y) {
  const origin = world.getBoundingClientRect();
  return { x: (x - origin.left) / V.zoom, y: (y - origin.top) / V.zoom };
}

// Scrolls box `name` into view.
export function reveal(name) {
  const smoothly = !matchMedia('(prefers-reduced-motion: reduce)').matches;
  $(`t-box[data-box="${CSS.escape(name)}"]`, boxes)?.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: smoothly ? 'smooth' : 'auto' });
}

// ---------- zoom ----------

export const ZOOMS = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2];
const clampZoom = (zoom) => Math.min(ZOOMS[ZOOMS.length - 1], Math.max(ZOOMS[0], zoom));

// Scales the canvas to `zoom`, keeping where it was the point of the
// canvas at `anchor`, in px from the view's top left; by default, the
// middle of the view.
export function zoomTo(zoom, anchor = { x: stage.clientWidth / 2, y: stage.clientHeight / 2 }) {
  const at = { x: (stage.scrollLeft + anchor.x) / V.zoom, y: (stage.scrollTop + anchor.y) / V.zoom };
  V.zoom = clampZoom(zoom);
  showZoom({ left: at.x * V.zoom - anchor.x, top: at.y * V.zoom - anchor.y });
}

// The next zoom of the control's steps, in or out.
export function zoomStep(direction) {
  const zoom = V.zoom;
  const next = direction > 0 ? ZOOMS.find((z) => z > zoom + 0.001) : [...ZOOMS].reverse().find((z) => z < zoom - 0.001);
  zoomTo(next ?? zoom);
}

// Scales and scrolls the canvas so every box is in view, at 100 % at
// most.
export function fit() {
  const rects = boxRects();
  if (!rects.length) {
    zoomTo(1);
    return;
  }
  const margin = 32;
  const left = Math.min(...rects.map((r) => r.left));
  const top = Math.min(...rects.map((r) => r.top));
  const width = Math.max(...rects.map((r) => r.right)) - left;
  const height = Math.max(...rects.map((r) => r.bottom)) - top;
  V.zoom = clampZoom(Math.min(1, (stage.clientWidth - 2 * margin) / width, (stage.clientHeight - 2 * margin) / height));
  showZoom({
    left: left * V.zoom - (stage.clientWidth - width * V.zoom) / 2,
    top: top * V.zoom - (stage.clientHeight - height * V.zoom) / 2,
  });
}

function showZoom(scroll) {
  stage.style.setProperty('--zoom', V.zoom);
  sizeWorld(scroll);
  stage.scrollLeft = scroll.left;
  stage.scrollTop = scroll.top;
  const percent = `${Math.round(V.zoom * 100)}%`;
  const reset = $('#zoom [data-zoom="reset"]');
  if (reset.textContent !== percent) reset.textContent = percent;
  reset.setAttribute('label', `Zoom: ${percent}. Press for 100%`);
  placeSheet({ move: false });
}

function wheel(event) {
  if (!event.ctrlKey && !event.metaKey) return;
  event.preventDefault();
  const area = stage.getBoundingClientRect();
  // A notch of a mouse's wheel is a step; a trackpad's pinch comes in
  // many small ones.
  const delta = Math.max(-25, Math.min(25, event.deltaMode === 1 ? event.deltaY * 16 : event.deltaY));
  zoomTo(V.zoom * Math.exp(-delta * 0.01), { x: event.clientX - area.left, y: event.clientY - area.top });
}

// Two fingers on a touch screen: they zoom as they spread and pan as they
// move together.
const touches = new Map();
let pinch = null;

function middleOf(a, b) {
  const area = stage.getBoundingClientRect();
  return { x: (a.x + b.x) / 2 - area.left, y: (a.y + b.y) / 2 - area.top };
}

function touchDown(event) {
  if (event.pointerType !== 'touch') return;
  touches.set(event.pointerId, { x: event.clientX, y: event.clientY });
  if (touches.size !== 2 || pinch) return;
  event.preventDefault();
  event.stopPropagation();
  letGo(event);
  const [a, b] = [...touches.values()];
  const middle = middleOf(a, b);
  pinch = {
    ids: [...touches.keys()],
    distance: Math.max(1, Math.hypot(a.x - b.x, a.y - b.y)),
    zoom: V.zoom,
    at: { x: (stage.scrollLeft + middle.x) / V.zoom, y: (stage.scrollTop + middle.y) / V.zoom },
  };
}

function touchMove(event) {
  if (!touches.has(event.pointerId)) return;
  touches.set(event.pointerId, { x: event.clientX, y: event.clientY });
  if (!pinch) return;
  const [a, b] = pinch.ids.map((id) => touches.get(id));
  const middle = middleOf(a, b);
  V.zoom = clampZoom(pinch.zoom * Math.hypot(a.x - b.x, a.y - b.y) / pinch.distance);
  showZoom({ left: pinch.at.x * V.zoom - middle.x, top: pinch.at.y * V.zoom - middle.y });
}

function touchUp(event) {
  touches.delete(event.pointerId);
  if (pinch && pinch.ids.includes(event.pointerId)) pinch = null;
}

function startZoom() {
  stage.addEventListener('wheel', wheel, { passive: false });
  stage.addEventListener('pointerdown', touchDown, { capture: true });
  addEventListener('pointermove', touchMove);
  addEventListener('pointerup', touchUp);
  addEventListener('pointercancel', touchUp);
  $('#zoom').addEventListener('click', (event) => {
    const which = event.target.closest('[data-zoom]')?.dataset.zoom;
    if (which === 'in') zoomStep(1);
    else if (which === 'out') zoomStep(-1);
    else if (which === 'reset') zoomTo(1);
    else if (which === 'fit') fit();
  });
  showZoom({ left: stage.scrollLeft, top: stage.scrollTop });
}

const boxRects = () => $$('t-box', boxes).map((b) => ({ left: b.offsetLeft, top: b.offsetTop, right: b.offsetLeft + b.offsetWidth, bottom: b.offsetTop + b.offsetHeight }));
const freeAmong = (rects) => (x, y) => !rects.some((r) => x < r.right + 48 && x + 280 > r.left - 48 && y < r.bottom + 64 && y + 200 > r.top - 64);

// Where a box goes when nothing says where: the first place in the view,
// from its top left, that no box covers.
export function middleOfView() {
  const taken = boxRects();
  const free = freeAmong(taken);
  const left = stage.scrollLeft / V.zoom + 32;
  const top = stage.scrollTop / V.zoom + 32;
  const width = stage.clientWidth / V.zoom;
  const height = stage.clientHeight / V.zoom;
  for (let y = top; y < top + height * 2; y += 40) {
    for (let x = left; x < left + Math.max(width - 280, 40); x += 40) if (free(x, y)) return { x, y };
  }
  const right = Math.max(0, ...taken.map((r) => r.right));
  return { x: right + 96, y: top };
}

// Where a new box goes: beside box `name`, at its right, or below that
// where a box is in the way; with no box, in the middle of the view.
export function landing(name) {
  const box = name && $(`t-box[data-box="${CSS.escape(name)}"]`, boxes);
  if (!box) return middleOfView();
  const free = freeAmong(boxRects());
  const x = box.offsetLeft + box.offsetWidth + 48;
  for (let y = box.offsetTop; y < box.offsetTop + 2000; y += 40) if (free(x, y)) return { x, y };
  return { x, y: box.offsetTop };
}

export const overCanvas = (event) => Boolean(under(event, '#stage'));

function select(selected) {
  V.selected = selected;
  changed('page');
}

export function clearSelection() {
  V.selected = null;
  V.zone = null;
  clearPicks();
  changed('page');
}

export function startCanvas() {
  world.addEventListener('pointerdown', press);
  world.addEventListener('dblclick', (event) => {
    const box = event.target.closest('t-box');
    if (box && event.composedPath().some((node) => node.getAttribute?.('part') === 'name')) renameBox(box);
  });
  stage.addEventListener('pointerdown', pressFloor);
  layer.addEventListener('choose', (event) => select({ type: 'cable', text: event.detail }));
  // A box rises when selected and when held; its cables follow it.
  boxes.addEventListener('transitionend', queueCables);
  addEventListener('resize', () => changed('page'));
  document.fonts?.ready.then(() => changed('patch'));
  boxes.addEventListener('keydown', typed);
  boxes.addEventListener('keydown', nudge);
  startZoom();
}

function press(event) {
  if (event.button !== 0) return;
  const target = event.target;
  if (target.closest('.typed')) return;
  // Jacks sit under the cables' plugs.
  const jack = target === layer ? under(event, ENDS) : target.closest(`${ENDS}, [data-fold]`);
  if (jack) {
    pressJack(event, jack);
    return;
  }
  const foldBack = target.closest('[data-fold-back]');
  if (foldBack) {
    event.preventDefault();
    follow(event, { end: (e, moved, cancelled) => moved || cancelled || toggleFold(foldBack.dataset.foldBack) });
    return;
  }
  const pad = target.closest('[data-pad]');
  if (pad) {
    pressPad(event, pad);
    return;
  }
  // Anything else of a box moves it, but what has its own use.
  const box = target.closest('t-box');
  if (box && !target.closest('button, input, select, textarea, t-field, t-button, t-select, [data-sends]')) pressBox(event, box);
}

function pressFloor(event) {
  if (event.button !== 0 || ![stage, extent, world, boxes].includes(event.target)) return;
  // The scrollbars belong to the stage too: leave them to the browser.
  const area = stage.getBoundingClientRect();
  if (event.clientX >= area.left + stage.clientWidth || event.clientY >= area.top + stage.clientHeight) return;
  event.preventDefault();
  const left = stage.scrollLeft;
  const top = stage.scrollTop;
  follow(event, {
    move(e) {
      stage.classList.add('panning');
      stage.scrollLeft = left - (e.clientX - event.clientX);
      stage.scrollTop = top - (e.clientY - event.clientY);
    },
    end(e, moved, cancelled) {
      stage.classList.remove('panning');
      if (!moved && !cancelled) clearSelection();
    },
  });
}

function pressBox(event, box) {
  event.preventDefault();
  const name = box.dataset.box;
  const start = placeOf(name);
  follow(event, {
    move(e) {
      box.setAttribute('held', '');
      const place = {
        x: Math.max(0, Math.round(start.x + (e.clientX - event.clientX) / V.zoom)),
        y: Math.max(0, Math.round(start.y + (e.clientY - event.clientY) / V.zoom)),
      };
      S.layout.set(name, place);
      box.style.left = `${place.x}px`;
      box.style.top = `${place.y}px`;
      queueCables();
    },
    end(e, moved, cancelled) {
      box.removeAttribute('held');
      if (moved || (cancelled && S.layout.get(name) !== start)) {
        attempt(() => patch.place(name, S.layout.get(name)));
        changed('patch');
      } else if (!cancelled) {
        select({ type: isDevice(name) ? 'device' : 'module', box: name });
      }
    },
  });
}

// What a jack, a chip or a folded group stands for, or null for a folded
// group that is not one end.
export function endOf(element) {
  const d = element.dataset;
  if (d.sends) return { side: 'sends', point: d.sends };
  if (d.receives) return { side: 'receives', point: d.receives };
  if (d.groupSends) return { side: 'sends', group: d.groupSends };
  if (d.groupReceives) return { side: 'receives', group: d.groupReceives };
  return null;
}

function pressJack(event, jack) {
  event.preventDefault();
  const end = endOf(jack);
  if (!end) {
    follow(event, { end: (e, moved, cancelled) => moved || cancelled || toggleFold(jack.dataset.fold) });
    return;
  }
  if (event.shiftKey && end.point) {
    const list = V.picked[end.side];
    const at = list.indexOf(end.point);
    if (at >= 0) list.splice(at, 1);
    else list.push(end.point);
    changed('page');
    return;
  }
  // An input with one cable gives it up, to be moved or let go.
  const feeding = end.side === 'receives' && end.point ? S.connections.filter((c) => c.to.text === end.point) : [];
  const moving = feeding.length === 1 ? feeding[0] : null;
  const origin = moving ? { side: 'sends', point: moving.from.text } : end;
  const cable = moving && cableOf(moving.text);
  const from = (cable && $$('t-jack[data-anchor]').find((j) => j.dataset.anchor === cable.a)) || jack;
  const kind = (cable && cable.kind) || jack.getAttribute('kind') || 'control';
  const count = reach(origin).points.length;
  let started = false;
  follow(event, {
    move(e) {
      if (!started) {
        started = true;
        markTargets(origin, moving ? jack : null);
        if (moving) {
          S.connections = S.connections.filter((c) => c !== moving);
          drawCables();
        }
      }
      layer.dragging = { from: layer.at(from), to: onCanvas(e.clientX, e.clientY), kind, count };
    },
    async end(e, moved, cancelled) {
      layer.dragging = null;
      clearTargets();
      if (moving && started) S.connections.push(moving);
      if (cancelled) {
        drawCables();
        return;
      }
      const kept = moving && remember([moving]);
      if (!moved) {
        if (started) drawCables();
        else if (end.group) toggleFold(jack.dataset.fold);
        else clicked(end);
        return;
      }
      const other = under(e, origin.side === 'sends' ? RECEIVES : SENDS);
      if (moving) {
        if (other && endOf(other).point === end.point) {
          drawCables();
          return;
        }
        const done = await attempt(() => patch.disconnect([moving]));
        if (done === undefined) return;
        if (other) await drop(origin, endOf(other), { map: moving.map, curve: moving.curve });
        else offerUndo(`Disconnected ${moving.text}`, kept);
        changed('patch');
        return;
      }
      if (other) {
        drop(origin, endOf(other));
        return;
      }
      const fold = under(e, '[data-fold]');
      if (fold && !endOf(fold)) {
        toggleFold(fold.dataset.fold);
        say('Unfolded: drop the cable on one of its jacks');
      }
    },
  });
}

// Lights the ends a cable from `origin` can go to and dims the others.
function markTargets(origin, also) {
  for (const element of $$(ENDS, world)) {
    const meets = element === also || canMeet(origin, endOf(element));
    element.toggleAttribute('target', meets);
    element.toggleAttribute('dim', !meets);
  }
}

function clearTargets() {
  for (const element of $$('[target], [dim]', world)) {
    element.removeAttribute('target');
    element.removeAttribute('dim');
  }
}

// What a click on a jack does, for the keyboard's Space: a folded group
// unfolds, and a jack is selected.
export function chooseJack(jack) {
  const end = endOf(jack);
  if (!end || end.group) toggleFold(jack.dataset.fold);
  else clicked(end);
}

function clicked(end) {
  const device = isDevice(ownerOf(end.point));
  if (end.side === 'receives') select(device ? { type: 'point', point: end.point } : { type: 'input', point: end.point });
  else {
    if (V.zone && end.point !== zoneText()) V.zone = null;
    select(device ? { type: 'point', point: end.point } : { type: 'output', point: end.point });
  }
}

function toggleFold(key) {
  if (V.unfolded.has(key)) V.unfolded.delete(key);
  else V.unfolded.add(key);
  changed('patch');
}

// Connects what a drag from `origin` reached at `target`: one cable, or
// one for each pair of a bundle.
export async function drop(origin, target, extra) {
  const { pairs, many } = pairsOf(origin, target);
  if (many) clearPicks();
  if (pairs.length === 1) {
    const made = await attempt(() => patch.connect(pairs[0][0], pairs[0][1], extra));
    if (made) {
      if (V.zone && zoneText() === pairs[0][0]) V.zone = null;
      select({ type: 'cable', text: made[0].text });
    }
  } else if (pairs.length) {
    const { made, refused, why } = await patch.connectMany(pairs);
    if (made.length) V.selected = { type: 'cable', text: made[0].text };
    changed('patch');
    if (refused) say(`${made.length} connected, ${refused} refused: ${why}`, { problem: true });
    else say(`Connected ${made.length} cables`);
  } else {
    say('Nothing to connect there', { problem: true });
  }
}

function pressPad(event, pad) {
  event.preventDefault();
  const [device, r, c] = pad.dataset.pad.split('|');
  V.zone = c === 'beside' ? { device, beside: true, r1: Number(r), r2: Number(r) } : { device, r1: Number(r), c1: Number(c), r2: Number(r), c2: Number(c) };
  paintZone();
  follow(event, {
    threshold: 0,
    move(e) {
      const over = under(e, '[data-pad]');
      if (!over) return;
      const [overDevice, row, column] = over.dataset.pad.split('|');
      const z = V.zone;
      if (overDevice !== z.device || (column === 'beside') !== Boolean(z.beside)) return;
      z.r2 = Number(row);
      if (!z.beside) z.c2 = Number(column);
      paintZone();
    },
    end() {
      select({ type: 'point', point: zoneText() });
    },
  });
}

function paintZone() {
  const z = V.zone;
  const [r1, r2] = [Math.min(z.r1, z.r2), Math.max(z.r1, z.r2)];
  const [c1, c2] = [Math.min(z.c1, z.c2), Math.max(z.c1, z.c2)];
  for (const element of $$('[data-pad]', world)) {
    const [device, r, c] = element.dataset.pad.split('|');
    const row = Number(r);
    const inside = device === z.device && (c === 'beside') === Boolean(z.beside) && row >= r1 && row <= r2
      && (z.beside || (Number(c) >= c1 && Number(c) <= c2));
    element.toggleAttribute('data-chosen', inside);
  }
}

// The arrows move the box that has the keyboard's focus a square of the
// plan at a time, or four with Shift; it is saved once they rest.
const NUDGES = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
const nudged = new Map();

function nudge(event) {
  const step = NUDGES[event.key];
  const box = event.target;
  if (!step || box.localName !== 't-box' || event.altKey || event.ctrlKey || event.metaKey) return;
  event.preventDefault();
  const name = box.dataset.box;
  const size = event.shiftKey ? 48 : 12;
  const from = placeOf(name);
  const place = { x: Math.max(0, from.x + step[0] * size), y: Math.max(0, from.y + step[1] * size) };
  S.layout.set(name, place);
  box.style.left = `${place.x}px`;
  box.style.top = `${place.y}px`;
  queueCables();
  box.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  clearTimeout(nudged.get(name));
  nudged.set(name, setTimeout(() => {
    nudged.delete(name);
    attempt(() => patch.place(name, S.layout.get(name)));
    changed('patch');
  }, 400));
}

// A point of a MIDI controller typed in its box, which becomes a chip to
// drag to an input.
function typed(event) {
  const holder = event.target.closest('[data-typed]');
  if (!holder || event.key !== 'Enter') return;
  const field = holder.querySelector('t-field');
  const text = field.value.trim();
  if (!/^(key:\d+,\d+|keys:\d+(,\d+-\d+)?|knob:\d+,\d+|bend:\d+)$/.test(text)) {
    say('Write it as key:1,60, keys:1,36-59, knob:1,74 or bend:1', { problem: true });
    return;
  }
  const device = holder.dataset.typed;
  if (!V.typed.has(device)) V.typed.set(device, []);
  V.typed.get(device).push(`${device}.${text}`);
  field.value = '';
  changed('patch');
}
