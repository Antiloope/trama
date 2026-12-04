// SPDX-License-Identifier: GPL-3.0-or-later

// Every part of the design system. A page that imports this module can
// use them all; one that needs a few imports those from parts/ instead.

import './parts/icon.js';
import './parts/light.js';
import './parts/keycap.js';
import './parts/button.js';
import './parts/choices.js';
import './parts/field.js';
import './parts/number.js';
import './parts/select.js';
import './parts/menu.js';
import './parts/dialog.js';
import './parts/message.js';
import './parts/banner.js';
import './parts/tooltip.js';
import './parts/section.js';
import './parts/frame.js';
import './parts/row.js';
import './parts/panel.js';
import './parts/empty.js';
import './parts/ladder.js';
import './parts/knob.js';
import './parts/fader.js';
import './parts/jack.js';
import './parts/box.js';
import './parts/cables.js';
import './parts/sheet.js';

export { say } from './parts/message.js';
export { hang } from './parts/cables.js';
export { ICONS, iconSvg } from './parts/icon.js';
export { shortcut, matches } from './parts/shared.js';
