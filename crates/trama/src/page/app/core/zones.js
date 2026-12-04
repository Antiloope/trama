// SPDX-License-Identifier: GPL-3.0-or-later

// A zone of a grid's pads, marked by dragging across them: from the pad
// where the drag started (r1, c1) to the one under the pointer (r2, c2),
// or a run of the buttons beside the rows. It is written as a point of the
// device, as a connection takes it.

import { V } from './store.js';

const span = (a, b) => [Math.min(a, b), Math.max(a, b)];

export function zoneText() {
  const z = V.zone;
  if (!z) return null;
  const [r1, r2] = span(z.r1, z.r2);
  if (z.beside) return r1 === r2 ? `${z.device}.row_button:${r1}` : `${z.device}.row_buttons:${r1}-${r2}`;
  const [c1, c2] = span(z.c1, z.c2);
  return r1 === r2 && c1 === c2 ? `${z.device}.pad:${r1},${c1}` : `${z.device}.pads:${r1}-${r2},${c1}-${c2}`;
}

// The zone as a connection's point describes it.
export function zonePart() {
  const z = V.zone;
  const [r1, r2] = span(z.r1, z.r2);
  if (z.beside) return r1 === r2 ? { is: 'row-button', row: r1 } : { is: 'row-buttons', rows: [r1, r2] };
  const [c1, c2] = span(z.c1, z.c2);
  return r1 === r2 && c1 === c2 ? { is: 'pad', row: r1, column: c1 } : { is: 'pads', rows: [r1, r2], columns: [c1, c2] };
}

// Whether the pad in row `r`, column `c` (or the button beside row `r`)
// is in the zone being marked.
export function inZone(device, r, c, beside) {
  const z = V.zone;
  if (!z || z.device !== device || Boolean(z.beside) !== beside) return false;
  const [r1, r2] = span(z.r1, z.r2);
  if (r < r1 || r > r2) return false;
  if (beside) return true;
  const [c1, c2] = span(z.c1, z.c2);
  return c >= c1 && c <= c2;
}

// The pads and buttons a point of a grid covers.
export function cells(part) {
  switch (part.is) {
    case 'pads': return { rows: part.rows, columns: part.columns };
    case 'pad': return { rows: [part.row, part.row], columns: [part.column, part.column] };
    case 'row-buttons': return { beside: part.rows };
    case 'row-button': return { beside: [part.row, part.row] };
    default: return null;
  }
}
