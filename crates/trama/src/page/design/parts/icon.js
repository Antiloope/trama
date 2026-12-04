// SPDX-License-Identifier: GPL-3.0-or-later

// <t-icon name="settings">: icons are drawn in ink on a 16 px square, with
// 1.5 px lines and round ends. The error icon is the one filled exception.

import { define, shade } from './shared.js';

const DRAWN = {
  settings: '<circle cx="8" cy="8" r="2.25"/><path d="M8 1.75v1.6M8 12.65v1.6M1.75 8h1.6M12.65 8h1.6M3.58 3.58l1.13 1.13M11.29 11.29l1.13 1.13M3.58 12.42l1.13-1.13M11.29 4.71l1.13-1.13"/>',
  person: '<circle cx="8" cy="5.5" r="2.75"/><path d="M2.75 14c.6-2.6 2.7-4 5.25-4s4.65 1.4 5.25 4"/>',
  search: '<circle cx="7" cy="7" r="4.25"/><path d="M10.25 10.25 13.5 13.5"/>',
  play: '<path d="M5 3.25v9.5l7.5-4.75z"/>',
  stop: '<rect x="4" y="4" width="8" height="8" rx="1.5"/>',
  record: '<circle cx="8" cy="8" r="4.25"/>',
  plus: '<path d="M8 3v10M3 8h10"/>',
  minus: '<path d="M3 8h10"/>',
  close: '<path d="M4 4l8 8M12 4l-8 8"/>',
  check: '<path d="M3.5 8.5l3 3 6-7"/>',
  more: '<path d="M6 3.5L10.5 8 6 12.5"/>',
  open: '<path d="M3.5 6L8 10.5 12.5 6"/>',
  folder: '<path d="M2 4.5c0-.7.55-1.25 1.25-1.25h3l1.5 1.5h5c.7 0 1.25.55 1.25 1.25v5.75c0 .7-.55 1.25-1.25 1.25h-9.5C2.55 13 2 12.45 2 11.75z"/>',
  sound: '<path d="M2.5 6h2.5l3.5-3v10l-3.5-3h-2.5z"/><path d="M11 5.25c.8.75 1.25 1.7 1.25 2.75s-.45 2-1.25 2.75"/>',
  undo: '<path d="M5.5 3.5L2.5 6.5l3 3"/><path d="M2.5 6.5h7a4 4 0 0 1 0 8h-2"/>',
  zoom: '<circle cx="7" cy="7" r="4.25"/><path d="M10.25 10.25 13.5 13.5M5 7h4M7 5v4"/>',
};

const FILLED = {
  error: '<circle cx="8" cy="8" r="7" fill="var(--error)"/><rect x="7.1" y="3.8" width="1.8" height="5.4" rx=".9" fill="#FFFFFF"/><circle cx="8" cy="11.6" r="1.05" fill="#FFFFFF"/>',
};

export const ICONS = [...Object.keys(DRAWN), ...Object.keys(FILLED)];

// The icon as SVG markup, for parts that draw one inside themselves.
export function iconSvg(name, size = 16) {
  const common = `viewBox="0 0 16 16" width="${size}" height="${size}" aria-hidden="true"`;
  if (FILLED[name]) return `<svg ${common}>${FILLED[name]}</svg>`;
  const body = DRAWN[name] ?? '';
  return `<svg ${common} fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;
}

class Icon extends HTMLElement {
  static observedAttributes = ['name', 'size'];

  constructor() {
    super();
    this.root = shade(this, ':host { display: inline-flex; flex: none; line-height: 0; }', '');
  }

  attributeChangedCallback() {
    this.root.innerHTML = this.root.querySelector('style').outerHTML
      + iconSvg(this.getAttribute('name'), Number(this.getAttribute('size')) || 16);
  }

  connectedCallback() {
    this.attributeChangedCallback();
  }
}

define('t-icon', Icon);
