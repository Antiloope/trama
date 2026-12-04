// SPDX-License-Identifier: GPL-3.0-or-later

// The cables of the canvas, drawn by <t-cables> between the jacks of the
// boxes, and the filter keys at the bottom left that show or hide the
// cables of each kind.

import { V, changed } from '../core/store.js';
import { cableOf, cables } from '../core/patch.js';
import { $, $$, fill, flag, html } from '../lib/html.js';

const KINDS = ['audio', 'control', 'notes', 'clock', 'lights'];

export function drawCables() {
  const layer = $('#cables');
  const sockets = new Map($$('t-jack[data-anchor]').map((jack) => [jack.dataset.anchor, jack]));
  const at = (anchor) => sockets.has(anchor) && layer.at(sockets.get(anchor));
  const selected = V.selected && V.selected.type === 'cable' ? cableOf(V.selected.text) : null;
  const shown = [];
  for (const cable of cables()) {
    if (V.hidden.has(cable.kind)) continue;
    const from = at(cable.a);
    const to = at(cable.b);
    if (!from || !to) continue;
    shown.push({
      from,
      to,
      kind: cable.kind,
      look: cable.lightOnly ? 'light' : cable.missing ? 'missing' : 'cable',
      lit: cable.lit && !V.hidden.has('lights'),
      count: cable.connections.length,
      id: cable.connections[0].text,
      selected: Boolean(selected && selected.key === cable.key),
    });
  }
  layer.cables = shown;
}

export function drawFilters() {
  fill($('#filters'), KINDS.map((kind) => html`<t-button toggle light="${kind}" data-kind="${kind}" ${flag('on', !V.hidden.has(kind))}
    label="${V.hidden.has(kind) ? 'Show' : 'Hide'} the ${kind === 'lights' ? 'lights back' : `${kind} cables`}">${kind === 'lights' ? 'light' : kind}</t-button>`));
}

export function startFilters() {
  $('#filters').addEventListener('change', (event) => {
    const kind = event.target.dataset.kind;
    if (!kind) return;
    if (event.target.on) V.hidden.delete(kind);
    else V.hidden.add(kind);
    changed('page');
  });
}
