// SPDX-License-Identifier: GPL-3.0-or-later

// What the page asks of the project as a whole, its takes, and this
// computer's settings and recent projects. Leaving a project, or a new block size, is refused while it
// would lose unsaved changes, unless `discard` says to lose them.

import { get, post } from '../core/api.js';

export const save = (folder) => post('/api/save', folder ? { folder } : {});
export const load = (folder, discard) => post('/api/load', { folder, discard: Boolean(discard) });
export const unload = (discard) => post('/api/unload', { discard: Boolean(discard) });
export const autosave = (on) => post('/api/autosave', { on });

export const folders = (path) => get(`/api/folders${path ? `?path=${encodeURIComponent(path)}` : ''}`);
export const sketch = (folder) => get(`/api/sketch?path=${encodeURIComponent(folder)}`);
export const recent = () => get('/api/recent');
export const takes = () => get('/api/takes');

export const settings = () => get('/api/settings');
export const blockSize = (size, discard) => post('/api/settings', { block_size: size, discard: Boolean(discard) });
