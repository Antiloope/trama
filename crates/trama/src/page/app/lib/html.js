// SPDX-License-Identifier: GPL-3.0-or-later

// Markup written as templates. html`<t-row>${name}</t-row>` escapes what
// it is given, keeps what another html`` gave, joins lists, and leaves out
// null, undefined and false, so a view writes its markup in one piece and
// nothing it shows can turn into markup.

class Markup {
  constructor(text) {
    this.text = text;
  }

  toString() {
    return this.text;
  }
}

export function escape(text) {
  return String(text).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

function part(value) {
  if (value == null || value === false) return '';
  if (value instanceof Markup) return value.text;
  if (Array.isArray(value)) return value.map(part).join('');
  return escape(value);
}

export function html(strings, ...values) {
  let text = strings[0];
  values.forEach((value, i) => {
    text += part(value) + strings[i + 1];
  });
  return new Markup(text);
}

// A boolean attribute: html`<t-box ${flag('selected', on)}>`.
export function flag(name, on) {
  return new Markup(on ? name : '');
}

const shown = new WeakMap();

// Puts `markup` in `element`, unless it is there already, so what has not
// changed keeps its focus, its hover and its transitions. Says whether it
// changed.
export function fill(element, markup) {
  const text = part(markup);
  if (shown.get(element) === text) return false;
  shown.set(element, text);
  element.innerHTML = text;
  return true;
}

export const $ = (selector, root = document) => root.querySelector(selector);
export const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
