// SPDX-License-Identifier: GPL-3.0-or-later

// How well what is typed in the finder matches a result. Every word typed
// must match its name or one of its other words: the whole of a word
// first, then its start, the start of a part of it ("seq" in
// "step-sequencer"), anywhere in it, and last, in the name alone, its
// letters in order ("stsq"). The name counts more than the other words.

const WHOLE = 100;
const START = 80;
const PART = 60;
const INSIDE = 40;
const SPREAD = 10;
// What a match in a result's other words is worth against one in its name.
const ASIDE = 0.6;

const fold = (text) => String(text).toLowerCase();

// How well one typed word matches `text`, or 0. Letters in order are
// left out of a `strict` match, as across a sentence they match nearly
// anything.
function wordScore(word, text, strict = false) {
  if (!text) return 0;
  if (text === word) return WHOLE;
  if (text.startsWith(word)) return START;
  if (text.split(/[^a-z0-9]+/).some((part) => part.startsWith(word))) return PART;
  if (text.includes(word)) return INSIDE;
  if (strict) return 0;
  let at = -1;
  let first = -1;
  for (const letter of word) {
    at = text.indexOf(letter, at + 1);
    if (at < 0) return 0;
    if (first < 0) first = at;
  }
  // Letters close together count more than letters spread out.
  return SPREAD * (word.length / (at - first + 1));
}

// The words of `query`, ready to match.
export const wordsOf = (query) => fold(query).split(/\s+/).filter(Boolean);

// How well the words typed match a result named `name` with other words
// `aside`: 0 when one of them matches nothing.
export function score(words, name, aside = []) {
  if (!words.length) return 1;
  const own = fold(name);
  const others = aside.filter(Boolean).map(fold);
  let total = 0;
  for (const word of words) {
    const best = Math.max(wordScore(word, own), ...others.map((text) => wordScore(word, text, true) * ASIDE));
    if (!best) return 0;
    total += best;
  }
  // A short name the words cover most of is closer than a long one.
  return total + words.join('').length / Math.max(own.length, 1);
}
