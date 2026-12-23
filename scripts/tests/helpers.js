'use strict';
const fs = require('node:fs');
const path = require('node:path');
const ROOT = path.resolve(__dirname, '..', '..');
function read(rel) { return fs.readFileSync(path.join(ROOT, rel), 'utf8'); }
function walk(dir, skip = []) {
  const out = [];
  const base = path.resolve(dir);
  (function rec(d) {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const full = path.join(d, e.name);
      const rel = path.relative(ROOT, full).split(path.sep).join('/');
      if (skip.some(s => rel === s || rel.startsWith(s + '/') || e.name === s)) continue;
      if (e.isDirectory()) rec(full); else if (e.isFile()) out.push(full);
    }
  })(base);
  return out;
}
function loadPlaywright() {
  try { return require('playwright'); } catch (e) { return require('/opt/npm-tools/node_modules/playwright'); }
}
module.exports = { ROOT, read, walk, loadPlaywright };
