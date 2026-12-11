'use strict';
// Puts the one page the Tauri program shows into src-tauri/dist (the language files are already inside the page).
// Run before building the Tauri program; `tauri build` calls it by itself (see src-tauri/tauri.conf.json).
const fs = require('node:fs');
const path = require('node:path');

const root = path.join(__dirname, '..');
const from = path.join(root, 'app', 'index.html');
const dist = path.join(root, 'src-tauri', 'dist');

fs.mkdirSync(dist, { recursive: true });
fs.copyFileSync(from, path.join(dist, 'index.html'));
console.log('Copied app/index.html to src-tauri/dist (' + fs.statSync(from).size + ' bytes).');
