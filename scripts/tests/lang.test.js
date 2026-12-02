'use strict';
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const { read, ROOT } = require('./helpers');
const { buildData, inject, START, END, PLURAL_EXTRA } = require('../build-lang');
const ownKeys = t => Object.keys(t).filter(k => !(PLURAL_EXTRA.test(k) && !(k in en)));

const LANG_DIR = path.join(ROOT, 'app', 'lang');
const list = JSON.parse(read('app/lang/languages.json'));
const en = JSON.parse(read('app/lang/en.json'));
const table = code => JSON.parse(read('app/lang/' + code + '.json'));

// Ethnologue 2026 (as listed by Wikipedia, "List of languages by total number of speakers"), top 25, in rank order. Three entries are not
// shippable as an interface language and are replaced on purpose, see app/lang/README.md: Nigerian Pidgin (no standard written form),
// Egyptian Arabic (covered by Arabic) and Western Punjabi (taught in Urdu). Filipino, the next language with a written standard, takes the 20th place.
const EXPECTED = ['en', 'zh', 'hi', 'es', 'ar', 'fr', 'bn', 'pt', 'id', 'ur', 'ru', 'de', 'ja', 'mr', 'vi', 'te', 'sw', 'ha', 'tr', 'fil'];

test('twenty languages, in the order of how many people speak them', () => {
  assert.deepStrictEqual(list.map(l => l.code), EXPECTED);
  assert.strictEqual(new Set(list.map(l => l.native)).size, 20);
});

test('every language has its own file with exactly the English keys, and the right reading direction', () => {
  assert.deepStrictEqual(fs.readdirSync(LANG_DIR).filter(f => /^[a-z]+\.json$/.test(f) && f !== 'languages.json').map(f => f.slice(0, -5)).sort(), [...EXPECTED].sort());
  for (const l of list) {
    const t = table(l.code);
    assert.deepStrictEqual(ownKeys(t), Object.keys(en), l.code + ' keys');
    for (const k of Object.keys(t).filter(k => !(k in en))) assert.ok((k.replace(PLURAL_EXTRA, '') + '.other') in en, l.code + ' extra key ' + k);
    assert.strictEqual(l.dir, ['ar', 'ur'].includes(l.code) ? 'rtl' : 'ltr', l.code + ' direction');
    assert.ok(/^[A-Za-z][A-Za-z \-]{0,29}$/.test(l.name), l.code + ' English name is usable as the AI tutor language');
    assert.ok(l.tags.length >= 1 && l.tags.every(x => /^[a-z]{2,3}$/.test(x)));
  }
});

test('placeholders survive translation, and no text carries markup or line breaks', () => {
  for (const l of list) {
    const t = table(l.code);
    for (const k of Object.keys(en)) {
      const v = t[k];
      assert.strictEqual(typeof v, 'string', l.code + ' ' + k);
      assert.ok(v.trim().length > 0, l.code + ' ' + k + ' is empty');
      assert.ok(!/[<>\n\r]/.test(v), l.code + ' ' + k + ' has markup or a line break');
      assert.deepStrictEqual((v.match(/\{\w+\}/g) || []).sort(), (en[k].match(/\{\w+\}/g) || []).sort(), l.code + ' ' + k + ' placeholders');
    }
  }
});

test('translations are real: no language except English is mostly English', () => {
  for (const l of list.filter(x => x.code !== 'en')) {
    const t = table(l.code);
    const same = Object.keys(en).filter(k => t[k] === en[k]).length;
    assert.ok(same <= Math.ceil(Object.keys(en).length * 0.15), l.code + ' keeps ' + same + ' strings identical to English');
  }
});

test('short labels stay short enough for the menu and the phone tab bar', () => {
  for (const l of list) {
    const t = table(l.code);
    for (const k of Object.keys(en).filter(x => /^(nav\.|theme\.(auto|light|dark)|common\.|settings\.tab\.)/.test(x))) assert.ok([...t[k]].length <= 30, l.code + ' ' + k + ': ' + t[k]);
  }
});

test('the page carries exactly the language files, and the phone copy is the same page', () => {
  const html = read('app/index.html');
  assert.ok(html.includes(START) && html.includes(END), 'markers are in the page');
  assert.strictEqual(inject(html), html, 'run: node scripts/build-lang.js');
  assert.strictEqual(read('mobile/android/app/src/main/assets/public/index.html'), html);
  const data = buildData();
  assert.ok(data.startsWith('var LANG_LIST=') && data.includes('var LANG_TABLE='));
  assert.ok(!/<\/script/i.test(data));
});

test('the build step refuses a language file that is incomplete', () => {
  const real = fs.readFileSync;
  const broken = { ...en }; delete broken['st.title'];
  fs.readFileSync = function (p, ...a) { return String(p).endsWith(path.join('lang', 'tr.json')) ? JSON.stringify(broken) : real.call(this, p, ...a); };
  try { assert.throws(() => buildData(), /tr\.json.*st\.title/s); } finally { fs.readFileSync = real; }
});

test('the translation guide says where the list comes from and how to help', () => {
  const g = read('app/lang/README.md');
  assert.match(g, /Ethnologue/); assert.match(g, /Nigerian Pidgin/); assert.match(g, /Western Punjabi/); assert.match(g, /machine/i); assert.match(g, /en\.json/);
});
