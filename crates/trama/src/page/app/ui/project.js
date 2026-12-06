// SPDX-License-Identifier: GPL-3.0-or-later

// Saving, opening and closing projects, as the project menu and its
// shortcuts do them, and what happens when that would lose unsaved
// changes: save them first, go on without them, or stay.

import * as project from '../actions/project.js';
import { S } from '../core/store.js';
import { ask } from './dialogs/dialog.js';
import { browse } from './dialogs/folders.js';
import { attempt, refused, say } from './messages.js';

export const projectName = () => (S.project.folder ? S.project.folder.split('/').filter(Boolean).pop() : 'the scratch project');

// Saves what is open, asking for a folder when it has none. Says whether
// it was saved.
export async function save() {
  if (!S.project.folder) return saveAs();
  const done = (await attempt(() => project.save())) !== undefined;
  if (done) say(`Saved ${projectName()}`);
  return done;
}

export async function saveAs() {
  const folder = await browse({ heading: S.project.folder ? 'Save as' : 'Save the scratch project as', saving: true });
  if (!folder) return false;
  const done = (await attempt(() => project.save(folder))) !== undefined;
  if (done) say(`Saved ${projectName()}`);
  return done;
}

export async function open() {
  const folder = await browse({ heading: 'Open a project', saving: false });
  if (folder) await openFolder(folder);
}

export function openFolder(folder) {
  return keepingChanges((discard) => project.load(folder, discard), 'open');
}

export function close() {
  return keepingChanges((discard) => project.unload(discard), 'close');
}

export function autosave(on) {
  return attempt(() => project.autosave(on));
}

// Runs `work(discard)`, and when the server refuses it to keep unsaved
// changes, asks what to do with them; `verb` names what `work` does, on
// the button that saves first. What `work` answers, or undefined.
export async function keepingChanges(work, verb) {
  try {
    return await work(false);
  } catch (error) {
    if (!error.unsaved) {
      refused(error);
      return undefined;
    }
    const choice = await ask({
      heading: `Save ${projectName()} first?`,
      lead: `${error.message}.`,
      actions: [
        { label: "Don't save", value: 'discard', danger: true },
        { label: 'Cancel' },
        { label: `Save and ${verb}`, value: 'save', look: 'primary' },
      ],
    });
    if (choice === 'discard' || (choice === 'save' && (await save()))) return attempt(() => work(true));
    return undefined;
  }
}
