// SPDX-License-Identifier: GPL-3.0-or-later

// The Sound dialog: this computer's settings, from GET /api/settings, and
// the page's theme. A new block size opens the project again with the
// sound card, so it asks about unsaved changes as leaving a project does.

import * as project from '../../actions/project.js';
import { S } from '../../core/store.js';
import { $, fill, html } from '../../lib/html.js';
import { attempt, say } from '../messages.js';
import { keepingChanges } from '../project.js';
import { theme, useTheme } from '../theme.js';
import { ask, setting } from './dialog.js';

// Gives the sound card blocks of `size` frames, which opens the project
// again. Says whether it did.
export async function applyBlockSize(size) {
  const done = await keepingChanges((discard) => project.blockSize(size, discard), 'apply');
  if (done === undefined) return false;
  say(`Blocks of ${size} frames`);
  return true;
}

export async function soundDialog() {
  const settings = await attempt(project.settings);
  if (!settings) return;
  const sizes = settings.block_sizes.includes(settings.block_size)
    ? settings.block_sizes
    : [...settings.block_sizes, settings.block_size].sort((a, b) => a - b);
  const rate = S.card ? S.card.sample_rate : null;
  const latency = (frames) => (rate ? `${(frames / rate * 1000).toFixed(1)} ms a block at ${rate / 1000} kHz. ` : '');

  const apply = async (dialog) => {
    const size = Number($('[data-block]', dialog).value);
    return size === settings.block_size || applyBlockSize(size);
  };

  await ask({
    heading: 'Sound',
    lead: S.card ? `${S.card.name}, ${S.card.sample_rate / 1000} kHz.` : 'No sound card: nothing plays.',
    width: '520px',
    body: html`<div class="settings">
      ${setting('Block size, in frames', html`<t-choices look="drawn" data-block value="${settings.block_size}" aria-label="Block size">
        ${sizes.map((frames) => html`<option value="${frames}">${frames}</option>`)}</t-choices>`)}
      <p class="hint" data-latency></p>
      <p class="hint">A new block size opens the project again with the sound card, so the music stops. It is kept for the next time Trama runs on this computer.</p>
      ${setting('Theme', html`<t-choices look="drawn" data-theme-choice value="${theme()}" aria-label="Theme">
        <option value="system">System</option><option value="dark">Dark</option><option value="light">Light</option></t-choices>`)}
    </div>`,
    actions: [{ label: 'Close' }, { label: 'Apply', look: 'primary', run: apply }],
    ready(dialog) {
      const hint = () => fill($('[data-latency]', dialog), `${latency(Number($('[data-block]', dialog).value))}Smaller blocks shorten the delay between playing and hearing, and cost more CPU.`);
      hint();
      $('[data-block]', dialog).addEventListener('change', hint);
      $('[data-theme-choice]', dialog).addEventListener('change', (event) => useTheme(event.target.value));
    },
  });
}
