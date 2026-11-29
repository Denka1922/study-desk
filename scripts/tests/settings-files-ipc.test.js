'use strict';
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { createFiles } = require('../../desktop/settings/files');
const { registerSettingsIpc, SETTINGS_CHANNELS } = require('../../desktop/settings/ipc');

const APP = 'file:///C:/Program%20Files/Study%20Desk/resources/app/index.html';
const ok = { senderFrame: { url: APP } };

function filesRig() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'sd-files-'));
  const opened = [];
  const f = createFiles({
    version: '1.2.3', platform: 'win32', arch: 'x64', osRelease: '10.0.22631', totalRamBytes: 16 * 1024 ** 3, cores: 8, gpuName: 'GeForce', versions: { electron: '45.3.0', chrome: '140' },
    execPath: path.join(root, 'prog', 'Study Desk.exe'), userData: path.join(root, 'data'), aiDir: path.join(root, 'data', 'ai'), voiceDir: path.join(root, 'data', 'voice-data'),
    dirSize: async () => 7, openPath: async p => { opened.push(p); return ''; },
  });
  return { f, root, opened };
}

test('info gives the version, the system and four folders with their sizes', async () => {
  const { f, root } = filesRig();
  const i = await f.info();
  assert.strictEqual(i.version, '1.2.3');
  assert.deepStrictEqual([i.platform, i.arch, i.cores, i.gpuName], ['win32', 'x64', 8, 'GeForce']);
  assert.deepStrictEqual(i.folders.map(x => x.id), ['program', 'data', 'ai', 'voice']);
  assert.strictEqual(i.folders[0].path, path.join(root, 'prog'));
  assert.ok(i.folders.every(x => x.bytes === 7 && typeof x.path === 'string'));
});

test('open takes only a folder id, never a path, and makes the folder first so it always opens', async () => {
  const { f, root, opened } = filesRig();
  await f.open('ai');
  assert.deepStrictEqual(opened, [path.join(root, 'data', 'ai')]);
  assert.ok(fs.existsSync(path.join(root, 'data', 'ai')));
  for (const bad of ['C:\\Windows', '../x', 'logs', '', null, undefined, 3, { id: 'ai' }]) await assert.rejects(() => f.open(bad), e => e.kind === 'bad', String(bad));
  assert.strictEqual(opened.length, 1);
});

test('open reports a failure from the system instead of pretending it worked', async () => {
  const { f } = filesRig();
  const g = createFiles({ ...{ version: '1', platform: 'linux', arch: 'x64', osRelease: '', totalRamBytes: 1, cores: 1, gpuName: '', versions: {}, execPath: '/a/b', userData: os.tmpdir(), aiDir: os.tmpdir(), voiceDir: os.tmpdir(), dirSize: async () => 0 }, openPath: async () => 'The folder could not be opened.' });
  await assert.rejects(() => g.open('data'), /could not be opened/);
  assert.ok(f);
});

function ipcRig() {
  const handlers = new Map(); const touched = [];
  const ipcMain = { handle: (ch, fn) => { handlers.set(ch, fn); } };
  const service = new Proxy({}, { get: (_, n) => (...a) => { touched.push([n, a]); return Promise.resolve({ said: n }); } });
  registerSettingsIpc({ ipcMain, service, appFileUrl: APP });
  return { handlers, touched, call: (name, ev, arg) => handlers.get('study-desk:settings:' + name)(ev, arg) };
}

test('the settings doorway registers exactly its listed channels under study-desk:settings:', () => {
  const r = ipcRig();
  assert.deepStrictEqual([...r.handlers.keys()].sort(), [...SETTINGS_CHANNELS].sort());
  assert.deepStrictEqual(SETTINGS_CHANNELS.map(c => c.replace('study-desk:settings:', '')).sort(), ['files:info', 'files:open', 'meters:read', 'storage:remove', 'storage:usage']);
});

test('calls from anywhere but the app page are refused without touching the service', async () => {
  const r = ipcRig();
  for (const url of ['https://evil.example/', 'file:///C:/other.html', '', undefined]) assert.strictEqual((await r.call('storage:usage', { senderFrame: { url } })).ok, false, String(url));
  assert.strictEqual((await r.call('meters:read', {})).ok, false);
  assert.strictEqual(r.touched.length, 0);
  assert.strictEqual((await r.call('storage:usage', ok)).ok, true);
});

test('arguments are checked: remove needs a plain id, open needs one of four folder names', async () => {
  const r = ipcRig();
  for (const arg of [undefined, {}, { id: 3 }, { id: '' }, { id: 'a b' }, { id: '../x' }, { id: 'x'.repeat(100) }, 'ai-engine', { id: 'ai-engine', extra: 1 }.extra]) assert.strictEqual((await r.call('storage:remove', ok, arg)).ok, false, JSON.stringify(arg));
  assert.strictEqual((await r.call('storage:remove', ok, { id: 'ai-model:nemo-4b' })).ok, true);
  for (const arg of [undefined, { id: 'C:\\' }, { id: 'logs' }, { path: '/etc' }]) assert.strictEqual((await r.call('files:open', ok, arg)).ok, false, JSON.stringify(arg));
  for (const id of ['program', 'data', 'ai', 'voice']) assert.strictEqual((await r.call('files:open', ok, { id })).ok, true, id);
  assert.deepStrictEqual(r.touched.map(t => t[0]), ['storageRemove', 'openFolder', 'openFolder', 'openFolder', 'openFolder']);
});

test('a service error comes back as a short message, not a stack trace or a path', async () => {
  const handlers = new Map();
  registerSettingsIpc({ ipcMain: { handle: (c, f) => handlers.set(c, f) }, appFileUrl: APP, service: { storageUsage: async () => { throw Object.assign(new Error('EACCES: C:\\Users\\someone\\secret'), { stack: 'at x' }); } } });
  const res = await handlers.get('study-desk:settings:storage:usage')(ok);
  assert.strictEqual(res.ok, false);
  assert.ok(!/someone|EACCES|at x/.test(JSON.stringify(res)));
  assert.ok(res.error.message.length > 5);
});

// ---- preload --------------------------------------------------------------------------------------------------------
const Module = require('node:module');
function loadPreload(reply) {
  const exposed = [], invoked = [];
  const electron = { contextBridge: { exposeInMainWorld: (n, a) => exposed.push([n, a]) }, ipcRenderer: {
    invoke: (c, a) => { invoked.push([c, a]); return Promise.resolve(reply ? reply(c, a) : { ok: true, value: { c } }); }, on() {}, removeListener() {} } };
  const PRE = path.resolve(__dirname, '../../desktop/preload.js'), orig = Module._load;
  Module._load = function (req, ...rest) { return req === 'electron' ? electron : orig.call(this, req, ...rest); };
  delete require.cache[PRE];
  try { require(PRE); } finally { Module._load = orig; delete require.cache[PRE]; }
  return { exposed, invoked };
}

test('preload gives the page studyDesk.settings with five methods, touching only settings channels', async () => {
  const p = loadPreload(); const s = p.exposed[0][1].settings;
  assert.deepStrictEqual(Object.keys(s).sort(), ['filesInfo', 'meters', 'openFolder', 'removeStorage', 'storage', 'version']);
  await s.storage(); await s.removeStorage({ id: 'ai-engine' }); await s.meters(); await s.filesInfo(); await s.openFolder({ id: 'ai' });
  assert.deepStrictEqual(p.invoked.map(x => x[0]).sort(), [...SETTINGS_CHANNELS].sort());
});

test('preload unwraps settings answers and rejects with a plain {kind, message}', async () => {
  const p = loadPreload(c => (c.endsWith(':meters:read') ? { ok: false, error: { kind: 'bad', message: 'nope' } } : { ok: true, value: 5 }));
  const s = p.exposed[0][1].settings;
  assert.strictEqual(await s.storage(), 5);
  await assert.rejects(() => s.meters(), e => !(e instanceof Error) && e.kind === 'bad' && e.message === 'nope');
});
