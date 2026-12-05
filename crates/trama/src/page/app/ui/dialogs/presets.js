// SPDX-License-Identifier: GPL-3.0-or-later

// Keeping a module's settings as one of the user's presets.

import * as patch from '../../actions/patch.js';
import { $, html } from '../../lib/html.js';
import { attempt, say } from '../messages.js';
import { ask, setting } from './dialog.js';

// Asks for a name and saves `module` as that preset; says whether it was
// saved.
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
  return answer === 'saved';
}
