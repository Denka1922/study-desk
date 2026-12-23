'use strict';
// Checks the language files (app/lang/*.json). The interface (ui-rs) has them built in.
// Run it after changing any file in app/lang:   node scripts/build-lang.js
const fs = require('node:fs');
const path = require('node:path');

const ROOT = path.resolve(__dirname, '..');
const LANG_DIR = path.join(ROOT, 'app', 'lang');

const readJson = name => JSON.parse(fs.readFileSync(path.join(LANG_DIR, name), 'utf8'));
const PLURAL_EXTRA = /\.(zero|two|few|many)$/;
const holes = s => (String(s).match(/\{\w+\}/g) || []).sort().join();

function checkLanguages() {
  const list = readJson('languages.json');
  const en = readJson('en.json');
  for (const l of list) {
    const t = l.code === 'en' ? en : readJson(l.code + '.json');
    for (const k of Object.keys(en)) {
      if (typeof t[k] !== 'string' || !t[k].trim()) throw new Error(l.code + '.json is missing ' + k);
      if (/[<>\r\n]/.test(t[k])) throw new Error(l.code + '.json: ' + k + ' has markup or a line break');
      if (holes(t[k]) !== holes(en[k])) throw new Error(l.code + '.json: ' + k + ' changes the {placeholders}');
    }
    // Languages with more plural forms than English (Russian, Arabic ...) add keys such as "rel.in.few" next to an English "rel.in.other".
    for (const k of Object.keys(t)) {
      if (k in en) continue;
      const base = k.replace(PLURAL_EXTRA, '');
      if (base === k || !((base + '.other') in en)) throw new Error(l.code + '.json has an unknown key ' + k);
      if (typeof t[k] !== 'string' || !t[k].trim() || /[<>\r\n]/.test(t[k])) throw new Error(l.code + '.json: ' + k + ' is empty or has markup or a line break');
      const allowed = new Set(String(en[base + '.other']).match(/\{\w+\}/g) || []);
      for (const h of (t[k].match(/\{\w+\}/g) || [])) if (!allowed.has(h)) throw new Error(l.code + '.json: ' + k + ' uses ' + h + ' which the English text does not have');
    }
  }
  return list.length;
}

if (require.main === module) console.log(checkLanguages() + ' language files are fine.');

module.exports = { checkLanguages, PLURAL_EXTRA };
