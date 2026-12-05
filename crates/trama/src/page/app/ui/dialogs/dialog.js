// SPDX-License-Identifier: GPL-3.0-or-later

// Every dialog of the page is a <t-dialog>, opened by ask(): its heading
// asks, one line explains, and its actions sit at the bottom, the primary
// one at the right and a destructive one apart at the left. Escape
// cancels and ↵ presses the primary action.

import { fill, flag, html } from '../../lib/html.js';

// Opens a dialog and gives back the `value` of the action that closed it,
// or '' when it was cancelled.
//
// - `body` is markup between the lead and the actions.
// - Each action is { label, value, look, danger, run }. `look` is primary
//   or drawn (the default). `run(dialog)` runs before the dialog closes,
//   and keeps it open by answering false, so a field can be put right.
// - `ready(dialog)` gets the dialog before it opens, to wire its fields.
export function ask({ heading, lead, body, actions, width, ready }) {
  const dialog = document.createElement('t-dialog');
  dialog.setAttribute('heading', heading);
  if (width) dialog.style.setProperty('--dialog-width', width);
  fill(dialog, html`${lead ? html`<span slot="lead">${lead}</span>` : ''}${body}${actions.map((action, index) => html`
    <t-button slot="actions" look="${action.look || 'drawn'}" ${flag('danger', action.danger)} data-action="${index}">${action.label}</t-button>`)}`);
  document.body.append(dialog);
  return new Promise((resolve) => {
    let answer = '';
    dialog.addEventListener('click', async (event) => {
      const button = event.target.closest('[data-action]');
      if (!button || button.hasAttribute('disabled')) return;
      const action = actions[Number(button.dataset.action)];
      if (action.run) {
        button.setAttribute('disabled', '');
        const keep = (await action.run(dialog)) === false;
        button.removeAttribute('disabled');
        if (keep) return;
      }
      answer = action.value ?? '';
      dialog.close(answer);
    });
    dialog.addEventListener('close', () => {
      dialog.remove();
      resolve(answer);
    });
    ready?.(dialog);
    dialog.show();
  });
}

// Asks whether to go ahead with what `label` does: true when it is to.
export async function confirm({ heading, lead, label }) {
  const answer = await ask({ heading, lead, actions: [{ label: 'Cancel' }, { label, value: 'yes', look: 'primary' }] });
  return answer === 'yes';
}

// A labelled field of a dialog: its name above it in DM Mono.
export const setting = (label, field) => html`<label class="setting"><span>${label}</span>${field}</label>`;
