'use strict';
// Puts the language files (app/lang/*.json) into the single-file page, between two markers, and copies the page to the phone app.
// Run it after changing any file in app/lang:   node scripts/build-lang.js
const fs = require('node:fs');
const path = require('node:path');

const ROOT = path.resolve(__dirname, '..');
const LANG_DIR = path.join(ROOT, 'app', 'lang');
const PAGE = path.join(ROOT, 'app', 'index.html');
const PHONE = path.join(ROOT, 'mobile', 'android', 'app', 'src', 'main', 'assets', 'public', 'index.html');
const START = '/*LANG-DATA-START*/';
const END = '/*LANG-DATA-END*/';

const readJson = name => JSON.parse(fs.readFileSync(path.join(LANG_DIR, name), 'utf8'));
const holes = s => (String(s).match(/\{\w+\}/g) || []).sort().join();

function buildData() {
  const list = readJson('languages.json');
  const en = readJson('en.json');
  const table = {};
  for (const l of list) {
    const t = l.code === 'en' ? en : readJson(l.code + '.json');
    for (const k of Object.keys(en)) {
      if (typeof t[k] !== 'string' || !t[k].trim()) throw new Error(l.code + '.json is missing ' + k);
      if (/[<>\r\n]/.test(t[k])) throw new Error(l.code + '.json: ' + k + ' has markup or a line break');
      if (holes(t[k]) !== holes(en[k])) throw new Error(l.code + '.json: ' + k + ' changes the {placeholders}');
    }
    for (const k of Object.keys(t)) if (!(k in en)) throw new Error(l.code + '.json has an unknown key ' + k);
    table[l.code] = Object.fromEntries(Object.keys(en).map(k => [k, t[k]]));
  }
  const LS = new RegExp(String.fromCharCode(0x2028), 'g'), PS = new RegExp(String.fromCharCode(0x2029), 'g');
  const js = o => JSON.stringify(o).replace(/</g, '\\u003c').replace(LS, '\\u2028').replace(PS, '\\u2029');
  return 'var LANG_LIST=' + js(list) + ';\nvar LANG_TABLE=' + js(table) + ';';
}

function inject(html) {
  const a = html.indexOf(START), b = html.indexOf(END);
  if (a < 0 || b < a) throw new Error('The language markers are missing from app/index.html');
  return html.slice(0, a + START.length) + '\n' + buildData() + '\n' + html.slice(b);
}

if (require.main === module) {
  const html = fs.readFileSync(PAGE, 'utf8');
  const out = inject(html);
  fs.writeFileSync(PAGE, out);
  fs.writeFileSync(PHONE, out);
  console.log('Languages written into the page and the phone copy (' + (out.length - html.length) + ' characters changed).');
}

module.exports = { buildData, inject, START, END };
