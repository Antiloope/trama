// SPDX-License-Identifier: GPL-3.0-or-later

// The connection to the server. While it is lost, a banner across the top
// of the canvas says so and counts down to the next try, waiting longer
// each time, and the canvas dims and cannot be touched.

import { apply } from '../actions/changes.js';
import { watch } from '../core/api.js';
import { V, changed } from '../core/store.js';
import { $ } from '../lib/html.js';

const FIRST_WAIT = 1000;
const LONGEST_WAIT = 8000;

let wait = FIRST_WAIT;
let retry = null;
let countdown = null;

function connect() {
  clearTimeout(retry);
  clearInterval(countdown);
  watch({
    message: apply,
    open() {
      wait = FIRST_WAIT;
      V.live = true;
      showLost(false);
      changed('patch');
    },
    close() {
      V.live = false;
      changed('patch');
      tryAgain();
    },
  });
}

function tryAgain() {
  let left = Math.ceil(wait / 1000);
  showLost(true, left);
  countdown = setInterval(() => showLost(true, Math.max(0, --left)), 1000);
  retry = setTimeout(connect, wait);
  wait = Math.min(wait * 2, LONGEST_WAIT);
}

function showLost(lost, left) {
  $('#lost').hidden = !lost;
  $('#canvas').classList.toggle('lost', lost);
  if (lost) $('#lost-text').textContent = `Lost the connection to Trama. Trying again in ${left} s`;
}

export function startConnection() {
  $('#lost-retry').addEventListener('click', connect);
  connect();
}
