'use strict';
const test = require('node:test');
const assert = require('node:assert');
const path = require('node:path');
const { EventEmitter } = require('node:events');
const { registerUpdateIpc, checkArg, UPDATE_CHANNELS } = require('../../desktop/update');

const APP = 'file:///app/index.html';
const BASE = 'https://github.com/Denka1922/study-desk/releases/download/v9.9.9/';
const SHA = 'a'.repeat(64);
const good = { url: BASE + 'Study-Desk-Setup-9.9.9.exe', sha256: SHA, size: 100 };

function setup(extra = {}) {
  const handlers = new Map();
  const log = { downloads: [], spawned: [], opened: [], quit: 0 };
  registerUpdateIpc({
    ipcMain: { handle: (ch, fn) => handlers.set(ch, fn) },
    appFileUrl: APP, platform: 'win32', arch: 'x64', tempDir: '/tmp/x',
    openPath: async p => { log.opened.push(p); return ''; },
    quit: () => { log.quit++; },
    fetchImpl: async () => ({ ok: true, status: 200, text: async () => '{"tag_name":"v9.9.9"}' }),
    download: async o => { log.downloads.push(o); },
    spawnImpl: (file, args, opts) => { log.spawned.push([file, args, opts]); const c = new EventEmitter(); c.unref = () => {}; setImmediate(() => c.emit('spawn')); return c; },
    ...extra,
  });
  const call = (name, arg, from = APP) => handlers.get('study-desk:update:' + name)({ senderFrame: { url: from } }, arg);
  return { handlers, log, call };
}

test('the page gets the release text, together with which system it runs on', async () => {
  const s = setup();
  assert.deepStrictEqual([...s.handlers.keys()], UPDATE_CHANNELS);
  assert.deepStrictEqual(await s.call('latest'), { ok: true, value: { body: '{"tag_name":"v9.9.9"}', platform: 'win32', arch: 'x64' } });
  assert.deepStrictEqual(await s.call('latest', undefined, 'https://evil.example/'), { ok: false });
});

test('only an installer of this project, for this system, with its checksum, is accepted', () => {
  assert.strictEqual(checkArg(good, 'win32').name, 'Study-Desk-Setup-9.9.9.exe');
  assert.strictEqual(checkArg({ ...good, url: BASE + 'Study-Desk-9.9.9-mac-arm64.dmg' }, 'darwin').name, 'Study-Desk-9.9.9-mac-arm64.dmg');
  const bad = [
    { ...good, url: 'https://evil.example/Study-Desk-Setup-9.9.9.exe' },
    { ...good, url: BASE.replace('study-desk', 'other') + 'Study-Desk-Setup-9.9.9.exe' },
    { ...good, url: BASE + '../../../../x/y/releases/download/v1.0.0/Study-Desk-Setup-9.9.9.exe' },
    { ...good, url: BASE + 'evil.exe' },
    { ...good, sha256: 'abc' }, { ...good, size: 0 }, { ...good, size: 1e12 }, null,
  ];
  for (const a of bad) assert.throws(() => checkArg(a, 'win32'), JSON.stringify(a));
  assert.throws(() => checkArg(good, 'darwin'));
  assert.throws(() => checkArg(good, 'linux'));
});

test('Windows: the checked download is started and the program closes', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const s = setup();
  assert.deepStrictEqual(await s.call('install', good), { ok: true, value: true });
  const dest = path.join('/tmp/x', 'study-desk-update', 'Study-Desk-Setup-9.9.9.exe');
  assert.deepStrictEqual(s.log.downloads, [{ url: good.url, sha256: SHA, sizeBytes: 100, destPath: dest }]);
  assert.strictEqual(s.log.spawned[0][0], dest);
  t.mock.timers.tick(500);
  assert.strictEqual(s.log.quit, 1);
});

test('nothing is started and nothing closes when the download fails', async () => {
  const s = setup({ download: async () => { throw new Error('checksum'); } });
  assert.deepStrictEqual(await s.call('install', good), { ok: false });
  assert.deepStrictEqual([s.log.spawned.length, s.log.opened.length, s.log.quit], [0, 0, 0]);
});

test('Mac: the disk image is opened', async () => {
  const s = setup({ platform: 'darwin', arch: 'arm64', quit: () => {} });
  assert.deepStrictEqual(await s.call('install', { ...good, url: BASE + 'Study-Desk-9.9.9-mac-arm64.dmg' }), { ok: true, value: true });
  assert.strictEqual(s.log.opened.length, 1);
  assert.strictEqual(s.log.spawned.length, 0);
});
