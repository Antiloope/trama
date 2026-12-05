// SPDX-License-Identifier: GPL-3.0-or-later

// Talking to Trama's server: requests to its API, and the changes
// WebSocket. A request the server refuses throws an Error with the
// server's reason; its `unsaved` says it was refused to keep unsaved
// changes, which the same request with `discard` would lose.

export async function call(method, path, body, signal) {
  const response = await fetch(path, {
    method,
    headers: body === undefined ? {} : { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal,
  });
  if (response.status === 204) return null;
  const answer = await response.json().catch(() => null);
  if (!response.ok) {
    const error = new Error((answer && answer.error) || `${response.status} ${response.statusText}`);
    error.unsaved = Boolean(answer && answer.unsaved);
    throw error;
  }
  return answer;
}

export const get = (path, signal) => call('GET', path, undefined, signal);
export const post = (path, body, signal) => call('POST', path, body ?? {}, signal);

// Opens the changes WebSocket: `message` gets each event (a snapshot,
// then every change), `open` and `close` say when it starts and ends.
export function watch({ message, open, close }) {
  const socket = new WebSocket(`ws://${location.host}/api/changes`);
  socket.onmessage = (event) => message(JSON.parse(event.data));
  socket.onopen = () => open();
  socket.onclose = () => close();
  return socket;
}
