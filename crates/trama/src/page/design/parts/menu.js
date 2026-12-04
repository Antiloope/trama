// SPDX-License-Identifier: GPL-3.0-or-later

// <t-menu>: a drawn menu floating over everything, on frosted glass with a
// 1 px line of ink. Its rows are drawn until touched: the row under the
// pointer or the keyboard rises and lights its left edge.
//
// `items` is a list of { label, value, keys, chosen, danger, disabled,
// items, run } and "-" for a line between groups. `keys` is a shortcut
// ("mod+s"), shown at the right; `chosen` shows a dot of ink; `danger`
// is red, for what removes something; `items` opens a submenu. Choosing a
// row runs its `run`, fires `choose` with the item as `detail`, and closes
// the menu.
//
// openAt(x, y), openBelow(element) and close() show and hide it; a click
// outside, Escape and scrolling the page close it too. ↑ ↓ move, → opens a submenu and ←
// closes it, ↵ chooses. With `inline` it is shown in place and stays open.

import { define, shade, escape, shortcut, FROST } from './shared.js';

const STYLE = `
:host([inline]) { display: block; }
:host([popover]) {
  position: fixed;
  inset: auto;
  margin: 0;
  padding: 0;
  border: 0;
  background: transparent;
  overflow: visible;
  color: var(--ink);
}
.sheet {
  min-width: var(--menu-width, 200px);
  max-width: 340px;
  padding: 6px;
  border-radius: var(--radius-menu);
  ${FROST}
  box-shadow: inset 0 0 0 1px var(--plan-edge), var(--float-shadow);
  font-family: var(--font-ui);
  font-size: var(--text-body);
  color: var(--ink);
}
.sheet:focus-visible { outline: none; }
.row {
  position: relative;
  display: grid;
  grid-template-columns: 12px 1fr auto;
  align-items: center;
  gap: 6px;
  height: var(--row);
  padding: 0 10px 0 8px;
  border-radius: var(--radius-item);
  cursor: pointer;
  white-space: nowrap;
  transition: background var(--quick) var(--ease), box-shadow var(--quick) var(--ease), transform var(--quick) var(--ease);
}
.row.active {
  background: var(--object);
  box-shadow: var(--object-shadow);
  transform: translateY(-1px);
}
.row::before {
  content: "";
  position: absolute;
  left: 3px;
  top: 8px;
  bottom: 8px;
  width: 3px;
  border-radius: 2px;
}
.row.active::before { background: var(--lit); box-shadow: 0 0 6px var(--lit); }
.sheet:focus-visible .row.active { outline: var(--focus-ring); }
.dot { width: 5px; height: 5px; border-radius: 50%; justify-self: center; }
.chosen .dot { background: var(--accent); }
.side { font-family: var(--font-mono); font-size: var(--text-caps); color: var(--mute); padding-left: 16px; }
.danger { color: var(--error); }
.disabled { opacity: 0.45; pointer-events: none; }
.line { height: 1px; margin: 5px 8px; background: var(--plan-line); }
`;

class Menu extends HTMLElement {
  static observedAttributes = ['inline'];

  constructor() {
    super();
    this.root = shade(this, STYLE, '<div class="sheet" role="menu" tabindex="-1"></div>');
    this.sheet = this.root.querySelector('.sheet');
    this.list = [];
    this.active = -1;
    this.parentMenu = null;
    this.sheet.addEventListener('pointermove', (event) => {
      const row = event.target.closest('.row');
      if (row && Number(row.dataset.index) !== this.active) this.hover(Number(row.dataset.index));
    });
    this.sheet.addEventListener('click', (event) => {
      const row = event.target.closest('.row');
      if (row) this.choose(Number(row.dataset.index), false);
    });
    this.sheet.addEventListener('keydown', (event) => this.key(event));
    this.outside = (event) => {
      if (!event.composedPath().includes(this)) this.close();
    };
    // What it was opened beside has moved away from it.
    this.scrolled = () => this.close(false);
  }

  get items() { return this.list; }
  set items(items) {
    this.list = items ?? [];
    this.active = -1;
    this.render();
  }

  connectedCallback() {
    if (!this.hasAttribute('inline') && !this.hasAttribute('popover')) this.setAttribute('popover', 'manual');
    this.render();
  }

  attributeChangedCallback() {
    if (this.hasAttribute('inline')) this.removeAttribute('popover');
  }

  get open() { return this.hasAttribute('inline') || this.matches(':popover-open'); }

  openAt(x, y, fromKeyboard = false) {
    this.opener = this.opener ?? deepActive();
    if (!this.matches(':popover-open')) this.showPopover();
    const size = this.sheet.getBoundingClientRect();
    const left = Math.max(4, Math.min(x, innerWidth - size.width - 4));
    const top = Math.max(4, Math.min(y, innerHeight - size.height - 4));
    this.style.left = `${left}px`;
    this.style.top = `${top}px`;
    this.active = fromKeyboard ? this.next(-1, 1) : -1;
    this.render();
    this.sheet.focus({ preventScroll: true });
    if (!this.parentMenu) {
      document.addEventListener('pointerdown', this.outside, true);
      addEventListener('scroll', this.scrolled, true);
      addEventListener('resize', this.scrolled);
    }
  }

  openBelow(element, fromKeyboard = false) {
    const around = element.getBoundingClientRect();
    this.style.setProperty('--menu-width', `${Math.max(200, around.width)}px`);
    this.openAt(around.left, around.bottom + 6, fromKeyboard);
  }

  close(restoreFocus = true) {
    this.submenu?.close(false);
    if (this.hasAttribute('inline')) return;
    document.removeEventListener('pointerdown', this.outside, true);
    removeEventListener('scroll', this.scrolled, true);
    removeEventListener('resize', this.scrolled);
    if (this.matches(':popover-open')) this.hidePopover();
    const opener = this.opener;
    this.opener = null;
    if (restoreFocus && opener?.isConnected) opener.focus({ preventScroll: true });
    this.dispatchEvent(new Event('close'));
  }

  topMenu() {
    return this.parentMenu ? this.parentMenu.topMenu() : this;
  }

  next(from, step) {
    const n = this.list.length;
    for (let i = 1; i <= n; i++) {
      const index = (from + step * i + n * 2) % n;
      const item = this.list[index];
      if (item !== '-' && !item.disabled) return index;
    }
    return -1;
  }

  hover(index) {
    this.active = index;
    this.render();
    clearTimeout(this.subTimer);
    const item = this.list[index];
    if (item?.items) this.subTimer = setTimeout(() => this.openSub(index, false), 150);
    else this.submenu?.close(false);
  }

  openSub(index, fromKeyboard) {
    const item = this.list[index];
    if (!item?.items) return;
    if (!this.submenu) {
      this.submenu = document.createElement('t-menu');
      this.submenu.parentMenu = this;
      this.root.append(this.submenu);
    }
    this.submenu.items = item.items;
    const row = this.sheet.querySelector(`.row[data-index="${index}"]`).getBoundingClientRect();
    const width = 200;
    const x = row.right + 8 + width > innerWidth ? row.left - width - 8 : row.right + 8;
    this.submenu.opener = this.sheet;
    this.submenu.openAt(x, row.top - 6, fromKeyboard);
    if (!fromKeyboard) this.sheet.focus({ preventScroll: true });
  }

  choose(index, fromKeyboard) {
    const item = this.list[index];
    if (!item || item === '-' || item.disabled) return;
    if (item.items) {
      this.openSub(index, fromKeyboard);
      return;
    }
    const top = this.topMenu();
    top.close();
    item.run?.();
    top.dispatchEvent(new CustomEvent('choose', { detail: item, bubbles: true, composed: true }));
  }

  key(event) {
    const k = event.key;
    if (k === 'ArrowDown' || k === 'ArrowUp') {
      this.active = this.next(this.active, k === 'ArrowDown' ? 1 : -1);
      this.render();
    } else if (k === 'Home' || k === 'End') {
      this.active = k === 'Home' ? this.next(-1, 1) : this.next(this.list.length, -1);
      this.render();
    } else if (k === 'ArrowRight') {
      this.openSub(this.active, true);
    } else if (k === 'ArrowLeft' && this.parentMenu) {
      this.close();
    } else if (k === 'Enter' || k === ' ') {
      this.choose(this.active, true);
    } else if (k === 'Escape') {
      this.close();
    } else if (k === 'Tab') {
      this.topMenu().close();
      return;
    } else {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
  }

  render() {
    this.sheet.innerHTML = this.list.map((item, index) => {
      if (item === '-') return '<div class="line" role="separator"></div>';
      const classes = ['row', index === this.active && 'active', item.chosen && 'chosen', item.danger && 'danger', item.disabled && 'disabled'].filter(Boolean).join(' ');
      const side = item.items ? '›' : shortcut(item.keys);
      const role = item.chosen != null ? 'menuitemradio' : 'menuitem';
      return `<div class="${classes}" role="${role}" data-index="${index}"${item.chosen != null ? ` aria-checked="${Boolean(item.chosen)}"` : ''}${item.items ? ' aria-haspopup="menu"' : ''}${item.disabled ? ' aria-disabled="true"' : ''}>
        <span class="dot"></span><span>${escape(item.label)}</span><span class="side">${escape(side)}</span></div>`;
    }).join('');
  }
}

// The element that has the focus, inside shadow roots too.
function deepActive() {
  let active = document.activeElement;
  while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
  return active;
}

define('t-menu', Menu);
