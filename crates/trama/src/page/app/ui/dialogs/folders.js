// SPDX-License-Identifier: GPL-3.0-or-later

// Browsing the folders of the computer Trama runs on, which a browser
// cannot show a page, to open a project or to save one in a new folder.
// The path is a row of chips; folders and projects are rows.

import * as project from '../../actions/project.js';
import { $, fill, html } from '../../lib/html.js';
import { refused, say } from '../messages.js';
import { ask, setting } from './dialog.js';

// The folder chosen, or null. With `saving`, a new folder inside the one
// shown, named in a field.
export async function browse({ heading, saving }) {
  let here = null;
  let chosen = null;
  const join = (folder) => (here === '/' ? `/${folder}` : `${here}/${folder}`);

  const show = async (dialog, path) => {
    let list;
    try {
      list = await project.folders(path);
    } catch (error) {
      refused(error);
      if (path) show(dialog, null);
      return;
    }
    here = list.path;
    const parts = here.split('/').filter(Boolean);
    const crumbs = [['/', '/'], ...parts.map((part, i) => [part, `/${parts.slice(0, i + 1).join('/')}`])];
    // Plain text, not drawn buttons: those write in capitals, and folder
    // names keep their case.
    fill($('.crumbs', dialog), crumbs.map(([name, go], i) => html`${i > 1 ? html`<span>/</span>` : ''}<button type="button" data-go="${go}">${name}</button>`));
    fill($('.folders', dialog), html`
      ${list.parent ? html`<t-row data-go="${list.parent}">..</t-row>` : ''}
      ${list.folders.map((f) => html`<t-row data-go="${join(f.name)}" ${f.project ? html`data-project count="project"` : ''}>${f.name}</t-row>`)}
      ${list.folders.length ? '' : html`<t-empty shape="row">No folders here</t-empty>`}`);
  };

  const go = (dialog, row) => {
    if (!saving && row.hasAttribute('data-project')) {
      chosen = row.dataset.go;
      dialog.close('chosen');
    } else {
      show(dialog, row.dataset.go);
    }
  };

  const decide = (dialog) => {
    const typed = $('[data-typed]', dialog).value.trim();
    if (typed) {
      chosen = typed;
      return true;
    }
    if (!saving) {
      say('Pick a project, or type its folder', { problem: true });
      return false;
    }
    const folder = $('[data-new]', dialog).value.trim();
    if (!folder || folder.includes('/')) {
      say('Name the new folder', { problem: true });
      return false;
    }
    chosen = join(folder);
    return true;
  };

  await ask({
    heading,
    lead: saving ? 'The project goes in a new folder, inside the one shown.' : 'Open a folder marked project.',
    width: '520px',
    body: html`<div class="browser">
      <div class="crumbs"></div>
      <div class="folders" role="list"></div>
      ${saving ? setting('A new folder', html`<t-field data-new value="new-song" label="A new folder"></t-field>`) : ''}
      ${setting('Or a path', html`<t-field data-typed placeholder="/home/you/music/song" label="A path"></t-field>`)}
    </div>`,
    actions: [{ label: 'Cancel' }, { label: saving ? 'Save' : 'Open', look: 'primary', run: decide }],
    ready(dialog) {
      dialog.addEventListener('click', (event) => {
        const target = event.target.closest('[data-go]');
        if (target) go(dialog, target);
      });
      // Before the dialog's own ↵, which would press Open.
      $('.browser', dialog).addEventListener('keydown', (event) => {
        const row = event.target.closest('[data-go]');
        if (row && event.key === 'Enter') {
          event.preventDefault();
          go(dialog, row);
        }
      });
      show(dialog, null);
    },
  });
  return chosen;
}
