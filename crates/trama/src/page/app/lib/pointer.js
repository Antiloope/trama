// SPDX-License-Identifier: GPL-3.0-or-later

// Following a pointer from the moment it is pressed until it is let go,
// for everything that is dragged: boxes, cables, rows, zones of pads and
// the floor. A press that never went further than `threshold` px is a
// click, so a drag never also counts as one. A drag the browser takes
// away, or that letGo() stops, is cancelled: it is neither a click nor a
// drop.

const following = new Set();

// Calls `move(event)` for each move once the pointer has gone further than
// `threshold` px from `start`, and `end(event, moved, cancelled)` when it
// is let go or cancelled.
export function follow(start, { move, end, threshold = 4 }) {
  let moved = false;
  const onMove = (event) => {
    if (event.pointerId !== start.pointerId) return;
    if (!moved && Math.hypot(event.clientX - start.clientX, event.clientY - start.clientY) <= threshold) return;
    moved = true;
    move?.(event);
  };
  const stop = (event, cancelled) => {
    following.delete(stop);
    removeEventListener('pointermove', onMove);
    removeEventListener('pointerup', onEnd);
    removeEventListener('pointercancel', onEnd);
    end?.(event, moved && !cancelled, cancelled);
  };
  const onEnd = (event) => {
    if (event.pointerId === start.pointerId) stop(event, event.type === 'pointercancel');
  };
  following.add(stop);
  addEventListener('pointermove', onMove);
  addEventListener('pointerup', onEnd);
  addEventListener('pointercancel', onEnd);
}

// Cancels every drag under way, as when a second finger turns a drag into
// a pinch.
export function letGo(event) {
  for (const stop of [...following]) stop(event, true);
}

// The topmost element under the pointer that matches `selector`, looking
// through layers that cover it, such as the cables over the boxes.
export function under(event, selector) {
  for (const element of document.elementsFromPoint(event.clientX, event.clientY)) {
    const found = element.closest(selector);
    if (found) return found;
  }
  return null;
}
