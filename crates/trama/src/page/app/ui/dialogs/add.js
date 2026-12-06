// SPDX-License-Identifier: GPL-3.0-or-later

// Placing a module or a device from the panel's list or the finder: a
// small dialog with its name and, for a module, its settings with their
// defaults filled in, or a preset of its kind. The new box goes where the
// row was dropped, or where the finder says.

import * as patch from '../../actions/patch.js';
import { V, afterDraw, changed } from '../../core/store.js';
import { freeName } from '../../core/patch.js';
import { $, $$, html } from '../../lib/html.js';
import { attempt, say } from '../messages.js';
import { keepingChanges } from '../project.js';
import { ask, setting } from './dialog.js';

// What the dialog says of a new module of `kind`, which is then connected
// to `connecting` when that names something.
function leadOf(kind, connecting) {
  if (connecting) return `Once it is added, it is connected to ${connecting}.`;
  if (kind.inputs.some((p) => p.kind === 'clock')) return 'It follows a tempo: it plays once a clock is connected to it.';
  return 'It starts with nothing connected to it.';
}

// Adds a module of `kind` (one of GET /api/kinds) with its box at `at`,
// from `preset` when one is given. Answers its name, or null when it was
// not added.
export async function addModule(kind, at, { preset = '', connecting = '' } = {}) {
  const own = (await attempt(patch.presets) || []).filter((p) => p.kind === kind.kind);
  const fields = kind.settings.map((s) => {
    const label = `${s.name}${s.unit ? ` (${s.unit})` : ''}`;
    if (Array.isArray(s.default)) {
      const each = s.choices && s.choices.length ? `, each ${s.choices.join(' or ')}` : '';
      return setting(`${label}${each}`, html`<t-field data-setting="${s.name}" data-list value="${s.default.join(', ')}" label="${s.name}"></t-field>`);
    }
    if (s.choices && s.choices.length) {
      return setting(label, html`<t-select data-setting="${s.name}" value="${JSON.stringify(s.default)}" label="${s.name}">
        ${s.choices.map((c) => html`<option value="${JSON.stringify(c)}">${c}</option>`)}</t-select>`);
    }
    // Settings travel as 32-bit floats: six digits are all they hold.
    return setting(label, html`<t-field data-setting="${s.name}" data-number value="${Number(s.default.toPrecision(6))}" label="${s.name}"></t-field>`);
  });
  let name = '';

  const add = async (dialog) => {
    name = $('[data-name]', dialog).value.trim();
    const chosen = own.length ? $('[data-preset]', dialog).value : '';
    let module = { kind: kind.kind };
    if (chosen) {
      const found = await attempt(() => patch.preset(chosen));
      if (!found) return false;
      module = found.module;
    } else {
      for (const field of $$('[data-setting]', dialog)) {
        const { value } = field;
        if ('list' in field.dataset) module[field.dataset.setting] = value.split(/[\s,]+/).filter(Boolean);
        else if ('number' in field.dataset) {
          const number = Number(value.trim().replace(',', '.'));
          if (value.trim() === '' || Number.isNaN(number)) {
            say(`${field.dataset.setting} needs a number`, { problem: true });
            return false;
          }
          module[field.dataset.setting] = number;
        }
        else module[field.dataset.setting] = JSON.parse(value);
      }
    }
    return (await attempt(() => patch.add(name, module))) !== undefined;
  };

  const answer = await ask({
    heading: `Add a ${kind.kind}`,
    lead: leadOf(kind, connecting),
    body: html`<div class="settings">
      ${setting('Name', html`<t-field data-name value="${freeName(kind.kind.split('-').pop())}" label="Name"></t-field>`)}
      ${own.length ? setting('From a preset', html`<t-select data-preset value="${preset}" label="Preset">
        <option value="">None: the settings below</option>
        ${own.map((p) => html`<option value="${p.name}">${p.name}${p.factory ? " (Trama's)" : ''}</option>`)}</t-select>`) : ''}
      <div class="settings" data-settings ${preset ? 'hidden' : ''}>${fields}</div>
    </div>`,
    actions: [{ label: 'Cancel' }, { label: 'Add', value: 'added', look: 'primary', run: add }],
    ready(dialog) {
      $('[data-preset]', dialog)?.addEventListener('change', (event) => {
        $('[data-settings]', dialog).hidden = Boolean(event.target.value);
      });
    },
  });
  if (answer !== 'added') return null;
  await placed(name, at, 'module');
  return name;
}

// Adds `other`, a device plugged in that the project does not use, with
// its box at `at`. Answers its name, or null when it was not added.
export async function addDevice(other, at) {
  const bases = { grid: 'grid', gamepad: 'gamepad', 'midi-synth': 'synth', 'midi-controller': 'keys', 'audio-output': 'audio-out', 'audio-input': 'audio-in' };
  const base = bases[other.kind] || 'device';
  const device = other.kind === 'grid' ? { kind: 'grid', model: other.model, port: other.name }
    : ['gamepad', 'audio-output', 'audio-input'].includes(other.kind) ? { kind: other.kind, device: other.name }
      : { kind: other.kind, port: other.name };
  let name = '';
  const use = async (dialog) => {
    name = $('[data-name]', dialog).value.trim();
    return (await keepingChanges((discard) => patch.use(name, device, discard), 'add it')) !== undefined;
  };
  const answer = await ask({
    heading: `Add ${other.part || other.name}`,
    lead: `${other.kind}${other.model ? ` · ${other.model}` : ''}${other.group && other.group !== other.name ? ` · ${other.group}` : ''}`,
    body: setting('Name in the project', html`<t-field data-name value="${base === 'audio-out' || base === 'audio-in' ? base : freeName(base)}" label="Name in the project"></t-field>`),
    actions: [{ label: 'Cancel' }, { label: 'Add', value: 'added', look: 'primary', run: use }],
  });
  if (answer !== 'added') return null;
  await placed(name, at, 'device');
  return name;
}

// Puts the new box at `at` and selects it.
async function placed(name, at, type) {
  V.selected = { type, box: name };
  await attempt(() => patch.place(name, at));
  changed('page');
  afterDraw(() => document.querySelector(`t-box[data-box="${CSS.escape(name)}"]`)?.scrollIntoView({ block: 'nearest', inline: 'nearest' }));
}
