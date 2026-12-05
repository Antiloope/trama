// SPDX-License-Identifier: GPL-3.0-or-later

// What the page tells the person: short messages at the bottom centre,
// and the server's reason whenever it refuses a request.

import { say } from '/design/parts.js';

export { say };

export function refused(error) {
  say(error.message, { problem: true });
}

// Runs a request: what it answers, or undefined once it has said why the
// server refused it.
export async function attempt(work) {
  try {
    return await work();
  } catch (error) {
    refused(error);
    return undefined;
  }
}
