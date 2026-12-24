// Every text of the window has its Ukrainian, and nothing is translated that is not said. No window is needed.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { REPO } from './lib.mjs';

const UI = join(REPO, 'crates/app/ui');
/** The name of the app is the same in every language. */
const SAME = new Set(['Animwright', '']);

/** Words, signs and strings of a JavaScript file. Comments and patterns are left out. */
function tokens(code) {
  const out = [];
  let at = 0;
  const string = (quote) => {
    let text = '';
    for (at++; at < code.length && code[at] !== quote; at++) {
      if (code[at] === '\\') {
        const next = code[++at];
        if (next === 'u') { text += String.fromCharCode(parseInt(code.slice(at + 1, at + 5), 16)); at += 4; } else text += next === 'n' ? '\n' : next;
      } else if (quote === '`' && code[at] === '$' && code[at + 1] === '{') {
        // Code inside a template is read as code, and the text around it is no key.
        at += 2;
        read('}');
        text += '\0';
      } else text += code[at];
    }
    at++;
    out.push({ string: text });
  };
  /** Reads until the closing brace of a template's `${`. */
  const read = (until) => {
    for (let depth = 0; at < code.length;) {
      const c = code[at];
      const rest = code.slice(at);
      const skip = rest.match(/^(\s+|\/\/[^\n]*|\/\*[\s\S]*?\*\/)/);
      if (skip) { at += skip[0].length; continue; }
      if (c === '\'' || c === '"' || c === '`') { string(c); continue; }
      // A slash begins a pattern where no value stands before it.
      const before = out.at(-1);
      if (c === '/' && (!before || (before.sign && !')]}'.includes(before.sign)) || before.word === 'return')) {
        const pattern = rest.match(/^\/(\\.|\[(\\.|[^\]\\])*\]|[^/\\[\n])+\/[a-z]*/);
        if (pattern) { at += pattern[0].length; out.push({ word: 'pattern' }); continue; }
      }
      const word = rest.match(/^[\p{L}\p{N}_$]+/u);
      if (word) { at += word[0].length; out.push({ word: word[0] }); continue; }
      const sign = rest.match(/^(===|!==|\?\?|\?\.|=>|[^\s])/)[0];
      if (until && sign === '}' && depth === 0) return;
      if (sign === '{') depth++;
      if (sign === '}') depth--;
      at += sign.length;
      out.push({ sign });
    }
  };
  read();
  return out;
}

/** The strings in argument `n` of every call of `name`, except those that are only compared with. */
function said(list, name, n) {
  const found = [];
  list.forEach((token, i) => {
    if (token.word !== name || list[i + 1]?.sign !== '(' || list[i - 1]?.word === 'function' || list[i - 1]?.sign === '.') return;
    for (let j = i + 2, depth = 0, argument = 0; j < list.length && argument <= n; j++) {
      const { sign, string } = list[j];
      if (depth === 0 && sign === ')') break;
      if ('([{'.includes(sign)) depth++;
      else if (')]}'.includes(sign)) depth--;
      else if (depth === 0 && sign === ',') argument++;
      else if (argument === n && string !== undefined && ![list[j - 1].sign, list[j + 1]?.sign].some((s) => s === '===' || s === '!==')) found.push(string);
    }
  });
  return found;
}

const files = readdirSync(UI).filter((file) => file.endsWith('.js') && file !== 'uk.js');
const code = files.map((file) => ({ file, list: tokens(readFileSync(join(UI, file), 'utf8')) }));
/** Texts that the page itself holds, and that are translated when it starts. */
const page = [...readFileSync(join(UI, 'index.html'), 'utf8').matchAll(/(?:aria-label|data-tip|placeholder|data-text)="([^"]*)"/g)].map((m) => m[1]);
const { uk } = await import(pathToFileURL(join(UI, 'uk.js')));

test('every text of the window has a line in uk.js', () => {
  const needed = code.flatMap(({ file, list }) => [...said(list, 't', 0), ...said(list, 'count', 1)].map((text) => ({ file, text })));
  assert.ok(needed.length > 300, `only ${needed.length} texts were found, so the reading of the code is broken`);
  const missing = [...needed, ...page.map((text) => ({ file: 'index.html', text }))].filter(({ text }) => !SAME.has(text) && !Object.hasOwn(uk, text));
  assert.deepEqual(missing.map(({ file, text }) => `${file}: ${text}`), []);
});

test('every line of uk.js is still used', () => {
  // A text may be chosen first and translated later, so any string of the code counts.
  const used = new Set([...page, ...code.flatMap(({ list }) => list.flatMap((t) => (t.string === undefined ? [] : [t.string])))]);
  assert.deepEqual(Object.keys(uk).filter((key) => !used.has(key)), []);
});
