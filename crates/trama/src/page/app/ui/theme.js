// SPDX-License-Identifier: GPL-3.0-or-later

// The page's theme: the system's, unless the Sound dialog fixes dark or
// light, which this browser keeps.

const KEY = 'trama.theme';

export function theme() {
  return localStorage.getItem(KEY) || 'system';
}

export function useTheme(name) {
  if (name === 'dark' || name === 'light') {
    localStorage.setItem(KEY, name);
    document.documentElement.dataset.theme = name;
  } else {
    localStorage.removeItem(KEY);
    delete document.documentElement.dataset.theme;
  }
}
