// SPDX-License-Identifier: GPL-3.0-or-later

// <t-dialog heading="Save night-set first?">: a drawn sheet on frosted
// glass over a floor that darkens and cannot be touched. The heading asks
// the question; slot="lead" explains it in one line; the default slot
// holds the rest; slot="actions" holds the buttons, with one look="primary"
// at the right and any `danger` one apart at the left. One that asks no
// question, such as a finder, has no heading and names itself with
// `label` for a screen reader.
//
// show() opens it and moves the focus in; Escape cancels and ↵ presses
// the primary button. close(value) closes it, gives the focus back to what
// opened it, and fires `close` with `value` as `detail`. With `inline` it
// is shown in place, for the design page.

import { define, shade, escape, FROST } from './shared.js';

const STYLE = `
:host { display: contents; }
dialog {
  width: min(var(--dialog-width, 460px), calc(100vw - 32px));
  max-height: calc(100vh - 64px);
  padding: 0;
  border: 0;
  border-radius: var(--radius-box);
  ${FROST}
  box-shadow: inset 0 0 0 1px var(--plan-edge), var(--float-shadow);
  color: var(--ink);
  font-family: var(--font-ui);
  overflow: auto;
}
dialog:focus-visible { outline: none; }
dialog::backdrop { background: var(--scrim, rgba(8, 7, 10, 0.55)); }
dialog[open] { display: flex; flex-direction: column; gap: 16px; padding: 22px 22px 18px; }
:host([inline]) dialog { position: static; margin: 0; }
h2 { margin: 0; font-size: var(--text-title); font-weight: 600; line-height: 1.2; }
.lead { margin: -8px 0 0; font-size: var(--text-body); line-height: 1.5; color: var(--mute); }
.lead:not(.filled) { display: none; }
.actions { display: flex; align-items: center; justify-content: flex-end; gap: 8px; padding-top: 4px; }
::slotted([danger]) { margin-right: auto; }
`;

class Dialog extends HTMLElement {
  static observedAttributes = ['heading', 'label', 'inline'];

  constructor() {
    super();
    const root = shade(this, STYLE, `<dialog part="dialog" tabindex="-1" aria-labelledby="heading">
      <h2 id="heading"></h2><p class="lead"><slot name="lead"></slot></p>
      <slot></slot><div class="actions"><slot name="actions"></slot></div></dialog>`);
    this.dialog = root.querySelector('dialog');
    this.heading = root.querySelector('h2');
    const lead = root.querySelector('slot[name="lead"]');
    lead.addEventListener('slotchange', () => root.querySelector('.lead').classList.toggle('filled', lead.assignedNodes().length > 0));
    this.dialog.addEventListener('close', () => {
      const opener = this.opener;
      this.opener = null;
      if (opener?.isConnected) opener.focus({ preventScroll: true });
      this.dispatchEvent(new CustomEvent('close', { detail: this.dialog.returnValue }));
    });
    this.dialog.addEventListener('keydown', (event) => {
      if (event.key !== 'Enter' || event.defaultPrevented) return;
      const from = event.composedPath()[0];
      if (from.closest?.('button, textarea, [role="menu"], [role="radiogroup"]')) return;
      const primary = this.querySelector('[slot="actions"][look="primary"]');
      if (primary && !primary.hasAttribute('disabled')) {
        event.preventDefault();
        primary.click();
      }
    });
  }

  attributeChangedCallback(name, _, value) {
    if (name === 'heading' || name === 'label') {
      const heading = this.getAttribute('heading');
      this.heading.innerHTML = escape(heading);
      this.heading.hidden = !heading;
      if (heading) {
        this.dialog.setAttribute('aria-labelledby', 'heading');
        this.dialog.removeAttribute('aria-label');
      } else {
        this.dialog.removeAttribute('aria-labelledby');
        this.dialog.setAttribute('aria-label', this.getAttribute('label') ?? '');
      }
    }
    if (name === 'inline') this.dialog.toggleAttribute('open', value != null);
  }

  get open() { return this.dialog.open; }

  show() {
    if (this.dialog.open) return;
    let active = document.activeElement;
    while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
    this.opener = active;
    this.dialog.returnValue = '';
    this.dialog.showModal();
    // The browser focuses the first button, Cancel, which ↵ would press:
    // with no field to fill, the focus stays on the dialog instead.
    if (!this.querySelector(':not([slot="actions"]):is(t-field, t-select, t-choices, t-number, input, textarea, select)')) this.dialog.focus();
  }

  close(value = '') {
    if (this.dialog.open && !this.hasAttribute('inline')) this.dialog.close(value);
  }
}

define('t-dialog', Dialog);
