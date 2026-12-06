// SPDX-License-Identifier: GPL-3.0-or-later

// Trama's web page: one more client of the server, like the command line.
// It keeps a copy of what the changes WebSocket says and draws it with the
// design system's parts; everything it changes goes through the API, and
// whatever the server refuses comes back with its reason. The page decides
// nothing the server decides: it only draws.
//
// Its modules come in layers, each using only those below it:
//
// - lib/: helpers that know nothing of Trama (markup, the pointer);
// - core/: what the page knows and works out, with no DOM (the store, the
//   patch, the API);
// - actions/: what the page asks the server, and keeping the store in step;
// - ui/: drawing the store with the parts, and what the person does;
// - main.js: starts it all, and draws again whenever the store changes.

import '/design/parts.js';
import { refreshOthers } from './actions/changes.js';
import { V, listen } from './core/store.js';
import { drawFilters, startFilters } from './ui/cables.js';
import { drawCanvas, startCanvas } from './ui/canvas.js';
import { drawBoxes } from './ui/boxes.js';
import { startConnection } from './ui/connection.js';
import { drawDetail, startDetail } from './ui/detail.js';
import { startFinder } from './ui/finder.js';
import { startKeys } from './ui/keys.js';
import { startMenus } from './ui/menus.js';
import { drawClock, drawPanel, startPanel } from './ui/panel.js';
import { startSheet } from './ui/sheet.js';
import { theme, useTheme } from './ui/theme.js';
import { $ } from './lib/html.js';

const OTHERS_EVERY = 10000;

useTheme(theme());

listen((what) => {
  // What modules show as they play changes often, and moves nothing.
  if (what.size === 1 && what.has('state')) {
    drawBoxes($('#boxes'));
    drawClock();
    return;
  }
  drawPanel();
  drawCanvas();
  drawDetail(what);
  drawFilters();
});

startPanel();
startCanvas();
startFilters();
startDetail();
startSheet();
startMenus();
startKeys();
startConnection();
startFinder();

setInterval(() => {
  if (V.live && !document.hidden) refreshOthers();
}, OTHERS_EVERY);
addEventListener('focus', refreshOthers);
