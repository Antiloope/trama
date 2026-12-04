// SPDX-License-Identifier: GPL-3.0-or-later

// A module's presets: keeping its settings as one of the user's, and
// giving it one of its kind while it plays.

import * as patch from '../../actions/patch.js';
import { S } from '../../core/store.js';
import { $, html } from '../../lib/html.js';
import { attempt, say } from '../messages.js';
import { ask, setting } from './dialog.js';

export async function savePreset(module) {
  let name = '';
  const save = async (dialog) => {
    name = $('[data-name]', dialog).value.trim();
    return (await attempt(() => patch.savePreset(module, name))) !== undefined;
  };
  const answer = await ask({
    heading: `Save ${module} as a preset`,
    lead: 'Kept in presets/ in the user data folder, for any project.',
    body: setting('Preset name', html`<t-field data-name value="my-${module}" label="Preset name"></t-field>`),
    actions: [{ label: 'Cancel' }, { label: 'Save', value: 'saved', look: 'primary', run: save }],
  });
  if (answer === 'saved') say(`Saved the preset ${name}`);
}

export async function usePreset(module) {
  const kind = S.modules.get(module)?.kind;
  const all = await attempt(patch.presets);
  if (!all) return;
  const own = all.filter((p) => p.kind === kind);
  if (!own.length) {
    say(`There is no preset of a ${kind}`);
    return;
  }
  await ask({
    heading: `Use a preset on ${module}`,
    lead: 'Its settings change while it plays.',
    body: setting('Preset', html`<t-select data-preset value="${own[0].name}" label="Preset">${own.map((p) => html`<option value="${p.name}">${p.name}</option>`)}</t-select>`),
    actions: [{ label: 'Cancel' }, {
      label: 'Use',
      look: 'primary',
      run: async (dialog) => (await attempt(() => patch.usePreset($('[data-preset]', dialog).value, module))) !== undefined,
    }],
  });
}
