// SPDX-License-Identifier: GPL-3.0-or-later

// What the parts share: defining them, their shadow roots, the styles of
// objects and drawn things, the kinds of ports, and shortcuts written the
// way this computer writes them.

export function define(name, constructor) {
  if (!customElements.get(name)) customElements.define(name, constructor);
}

// Gives `host` a shadow root holding `css` and `html`.
export function shade(host, css, html, delegatesFocus = false) {
  const root = host.attachShadow({ mode: 'open', delegatesFocus });
  root.innerHTML = `<style>${BASE}${css}</style>${html}`;
  return root;
}

export function escape(text) {
  return String(text ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

export const KINDS = ['audio', 'control', 'notes', 'clock', 'lights'];

// The colour of a light: the accent, red for record, or a kind of port.
export function lightColour(name) {
  if (KINDS.includes(name)) return `var(--${name})`;
  if (name === 'record' || name === 'error') return 'var(--error)';
  return 'var(--lit)';
}

export const MAC = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);

const MAC_KEYS = { mod: '⌘', shift: '⇧', alt: '⌥', ctrl: '⌃' };
const OTHER_KEYS = { mod: 'Ctrl', shift: 'Shift', alt: 'Alt', ctrl: 'Ctrl' };
const NAMED = { enter: '↵', escape: 'esc', esc: 'esc', tab: '⇥', backspace: '⌫', delete: '⌦', up: '↑', down: '↓', left: '←', right: '→', space: 'Space' };

// "mod+shift+s" as this computer writes it: ⇧⌘S on a Mac, Ctrl+Shift+S
// elsewhere. A modifier is mod (⌘ or Ctrl), shift, alt or ctrl.
export function shortcut(spec) {
  if (!spec) return '';
  const parts = String(spec).toLowerCase().split('+');
  const key = parts.pop();
  const shown = NAMED[key] ?? key.toUpperCase();
  if (MAC) {
    const order = ['ctrl', 'alt', 'shift', 'mod'];
    return order.filter((m) => parts.includes(m)).map((m) => MAC_KEYS[m]).join('') + shown;
  }
  const order = ['mod', 'ctrl', 'alt', 'shift'];
  const mods = [...new Set(order.filter((m) => parts.includes(m)).map((m) => OTHER_KEYS[m]))];
  return [...mods, shown].join('+');
}

// Whether a keydown is the shortcut `spec`.
export function matches(event, spec) {
  const parts = String(spec).toLowerCase().split('+');
  const key = parts.pop();
  const mod = MAC ? event.metaKey : event.ctrlKey;
  return event.key.toLowerCase() === key
    && mod === parts.includes('mod')
    && event.shiftKey === parts.includes('shift')
    && event.altKey === parts.includes('alt');
}

// Styles every shadow root starts with.
const BASE = `
:host { box-sizing: border-box; }
*, *::before, *::after { box-sizing: border-box; }
[hidden] { display: none !important; }
button { font: inherit; color: inherit; margin: 0; }
:focus { outline: none; }
:focus-visible { outline: var(--focus-ring); outline-offset: 0; }
@keyframes pulse { 50% { opacity: 0.25; } }
@media (prefers-reduced-motion: reduce) { .pulse { animation: none !important; } }
`;

// A raised object: round, lit from above, sinks when pressed.
export const OBJECT = `
.object {
  background: var(--object);
  box-shadow: var(--object-shadow);
  color: var(--ink);
  border: 0;
  transition: transform var(--quick) var(--ease), box-shadow var(--quick) var(--ease), background var(--quick) var(--ease);
}
.object:active, .object.pressed {
  background: var(--object-pressed);
  box-shadow: var(--object-pressed-shadow);
  transform: translateY(1px);
}
.object.on {
  background: var(--object-on);
  box-shadow: var(--object-on-shadow);
  transform: translateY(-2px);
}
`;

// A drawn thing you can touch: a 1 px line of ink, DM Mono capitals.
export const DRAWN = `
.drawn {
  background: transparent;
  box-shadow: inset 0 0 0 1px var(--plan-edge);
  color: var(--ink);
  border: 0;
  font-family: var(--font-mono);
  font-size: var(--text-caps);
  letter-spacing: 0.06em;
  text-transform: uppercase;
  transition: background var(--quick) var(--ease), box-shadow var(--quick) var(--ease);
}
.drawn:hover { background: var(--plan-hover); box-shadow: inset 0 0 0 1px var(--accent); }
.drawn:active, .drawn.on { background: var(--plan-fill); }
.drawn.on::before {
  content: "";
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--accent);
  flex: none;
}
.drawn.danger { color: var(--error); box-shadow: inset 0 0 0 1px var(--error-line); }
.drawn.danger:hover { background: var(--error-fill); box-shadow: inset 0 0 0 1px var(--error); }
`;

// A short line of light set in the base under an option.
export const LAMP = `
.lamp {
  display: block;
  height: 3px;
  border-radius: 2px;
  background: var(--unlit);
  transition: background var(--quick) var(--ease), box-shadow var(--quick) var(--ease);
}
.lamp.lit {
  background: var(--lamp, var(--lit));
  box-shadow: 0 0 6px var(--lamp, var(--lit));
}
`;

// Squared paper: the plan's 12 px grid.
export const PAPER = `
background-color: var(--paper);
background-image:
  linear-gradient(var(--grid) 1px, transparent 1px),
  linear-gradient(90deg, var(--grid) 1px, transparent 1px);
background-size: var(--plan-grid) var(--plan-grid);
`;

// Frosted glass with the plan's grid, for what floats.
export const FROST = `
background-color: var(--frost);
background-image:
  linear-gradient(var(--grid) 1px, transparent 1px),
  linear-gradient(90deg, var(--grid) 1px, transparent 1px);
background-size: var(--plan-grid) var(--plan-grid);
-webkit-backdrop-filter: blur(var(--frost-blur));
backdrop-filter: blur(var(--frost-blur));
`;
