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

import * as patch from '../actions/patch.js';
import { S, V, changed, clearPicks } from '../core/store.js';
import { canMeet, cableOf, columns, deviceList, isDevice, ownerOf, pairsOf, placeOf, reach } from '../core/patch.js';
import { zoneText } from '../core/zones.js';
import { $, $$ } from '../lib/html.js';
import { follow, under } from '../lib/pointer.js';
import { drawBoxes } from './boxes.js';
import { drawCables } from './cables.js';
import { attempt, say } from './messages.js';

const ENDS = '[data-sends], [data-receives], [data-group-sends], [data-group-receives]';
const SENDS = '[data-sends], [data-group-sends]';
const RECEIVES = '[data-receives], [data-group-receives]';

const stage = $('#stage');
const world = $('#world');
const boxes = $('#boxes');
const layer = $('#cables');
const sheet = $('#detail');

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

function sizeWorld() {
  // Room on the right for the detail's sheet, so the canvas can always
  // scroll a box out from under it.
  const right = 200 + (sheet.hidden ? 0 : sheet.offsetWidth);
  // Never smaller than what is in view, so the view does not jump when
  // a box goes or the sheet closes.
  let width = stage.scrollLeft + stage.clientWidth;
  let height = stage.scrollTop + stage.clientHeight;
  for (const box of boxes.children) {
    width = Math.max(width, box.offsetLeft + box.offsetWidth + right);
    height = Math.max(height, box.offsetTop + box.offsetHeight + 240);
  }
  world.style.width = `${width}px`;
  world.style.height = `${height}px`;
}

// Scrolls the canvas so the box named `name` is not under the detail's
// sheet.
export function uncover(name) {
  const box = $(`t-box[data-box="${CSS.escape(name)}"]`, boxes);
  if (!box || sheet.hidden) return;
  sizeWorld();
  const left = box.offsetLeft - stage.scrollLeft;
  const top = box.offsetTop - stage.scrollTop;
  const under = left + box.offsetWidth > sheet.offsetLeft
    && top < sheet.offsetTop + sheet.offsetHeight
    && top + box.offsetHeight > sheet.offsetTop;
  if (under) stage.scrollBy({ left: left + box.offsetWidth - sheet.offsetLeft + 32, behavior: 'smooth' });
}

// Where a point of the window is on the canvas.
export function onCanvas(x, y) {
  const origin = world.getBoundingClientRect();
  return { x: x - origin.left, y: y - origin.top };
}

// Where a box goes when nothing says where: the first place in the view,
// from its top left, that no box covers.
export function middleOfView() {
  const taken = $$('t-box', boxes).map((b) => ({ left: b.offsetLeft, top: b.offsetTop, right: b.offsetLeft + b.offsetWidth, bottom: b.offsetTop + b.offsetHeight }));
  const free = (x, y) => !taken.some((r) => x < r.right + 48 && x + 280 > r.left - 48 && y < r.bottom + 64 && y + 200 > r.top - 64);
  const left = stage.scrollLeft + 32;
  const top = stage.scrollTop + 32;
  for (let y = top; y < top + stage.clientHeight * 2; y += 40) {
    for (let x = left; x < left + Math.max(stage.clientWidth - 280, 40); x += 40) if (free(x, y)) return { x, y };
  }
  const right = Math.max(0, ...taken.map((r) => r.right));
  return { x: right + 96, y: top };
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
  stage.addEventListener('pointerdown', pressFloor);
  layer.addEventListener('choose', (event) => select({ type: 'cable', text: event.detail }));
  // A box rises when selected and when held; its cables follow it.
  boxes.addEventListener('transitionend', queueCables);
  addEventListener('resize', () => changed('page'));
  document.fonts?.ready.then(() => changed('patch'));
  boxes.addEventListener('keydown', typed);
  $('#arrange').addEventListener('click', arrangeAll);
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
    follow(event, { end: (e, moved) => !moved && toggleFold(foldBack.dataset.foldBack) });
    return;
  }
  const pad = target.closest('[data-pad]');
  if (pad) {
    pressPad(event, pad);
    return;
  }
  const box = target.closest('t-box');
  if (box && event.composedPath().some((node) => node.getAttribute?.('part') === 'head')) pressHead(event, box);
}

function pressFloor(event) {
  if (event.button !== 0 || ![stage, world, boxes].includes(event.target)) return;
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
    end(e, moved) {
      stage.classList.remove('panning');
      if (!moved) clearSelection();
    },
  });
}

function pressHead(event, box) {
  event.preventDefault();
  const name = box.dataset.box;
  const start = placeOf(name);
  follow(event, {
    move(e) {
      box.setAttribute('held', '');
      const place = { x: Math.max(0, start.x + e.clientX - event.clientX), y: Math.max(0, start.y + e.clientY - event.clientY) };
      S.layout.set(name, place);
      box.style.left = `${place.x}px`;
      box.style.top = `${place.y}px`;
      queueCables();
    },
    end(e, moved) {
      box.removeAttribute('held');
      if (moved) {
        attempt(() => patch.place(name, S.layout.get(name)));
        changed('patch');
      } else {
        select({ type: isDevice(name) ? 'device' : 'module', box: name });
      }
    },
  });
}

// What a jack, a chip or a folded group stands for, or null for a folded
// group that is not one end.
function endOf(element) {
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
    follow(event, { end: (e, moved) => !moved && toggleFold(jack.dataset.fold) });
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
    async end(e, moved) {
      layer.dragging = null;
      clearTargets();
      if (moving && started) S.connections.push(moving);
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
        else say(`Disconnected ${moving.text}`);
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
