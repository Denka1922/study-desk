'use strict';
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');
const path = require('node:path');
const { pathToFileURL } = require('node:url');

const MAIN = path.resolve(__dirname, '../../desktop/main.js');

function makeFake({ lock = true, isPackaged = false, template = null, mic = null } = {}) {
  const log = { windows: [], openExternal: [], menu: 'unset', quit: 0, appHandlers: {}, reqPerm: null, checkPerm: null, order: [], ipc: {}, ipcChannels: [], serviceCreated: 0, shutdown: 0, serviceDeps: null, micAsked: [] };
  class BrowserWindow {
    constructor(opts) {
      this.opts = opts; this.handlers = {}; this.loaded = null; this.calls = [];
      this.webContents = {
        on: (ev, fn) => { this.handlers[ev] = fn; },
        setWindowOpenHandler: fn => { this.openHandler = fn; },
        send: (ch, payload) => { (this.sent = this.sent || []).push([ch, payload]); },
      };
      log.windows.push(this);
    }
    loadFile(p) { this.loaded = p; log.order.push('loadFile'); return Promise.resolve(); }
    isDestroyed() { return false; }
    isMinimized() { return true; }
    restore() { this.calls.push('restore'); }
    show() { this.calls.push('show'); }
    focus() { this.calls.push('focus'); }
    on(ev, fn) { this.handlers['window:' + ev] = fn; }
    hide() { this.hidden = true; this.calls.push('hide'); }
    isVisible() { return !this.hidden; }
  }
  class Tray { setToolTip() {} on() {} setContextMenu() {} destroy() {} }
  const electron = {
    app: {
      isPackaged,
      requestSingleInstanceLock: () => lock,
      whenReady: () => Promise.resolve(),
      on: (ev, fn) => { log.appHandlers[ev] = fn; },
      quit: () => { log.quit++; },
      getPath: name => path.join(path.sep, 'fake-user-data', name),
      getGPUInfo: async () => ({ gpuDevice: [] }),
      getVersion: () => '9.9.9',
      getAppMetrics: () => [],
    },
    ipcMain: { handle: (ch, fn) => { log.ipc[ch] = fn; log.ipcChannels.push(ch); log.order.push('ipc'); } },
    BrowserWindow,
    Tray,
    Notification: class { static isSupported() { return false; } },
    nativeImage: { createFromPath: () => ({ resize: () => ({}) }) },
    Menu: { setApplicationMenu: m => { log.menu = m; }, buildFromTemplate: t => { log.template = t; return { built: true }; } },
    shell: { openExternal: u => { log.openExternal.push(u); return Promise.resolve(); }, openPath: p => { log.openPath = (log.openPath || []).concat(p); return Promise.resolve(''); } },
    systemPreferences: mic ? { askForMediaAccess: async kind => { log.micAsked.push(kind); return mic === 'yes'; } } : undefined,
    session: { defaultSession: {
      setPermissionRequestHandler: fn => { log.reqPerm = fn; },
      setPermissionCheckHandler: fn => { log.checkPerm = fn; },
    } },
  };
  return { electron, log };
}

async function loadMain(opts = {}) {
  const { electron, log } = makeFake(opts);
  const realPlatform = Object.getOwnPropertyDescriptor(process, 'platform');
  // always pin the platform: these tests describe the Windows program unless a test asks for a Mac, so they must not depend on the computer running them
  Object.defineProperty(process, 'platform', { value: opts.platform || 'win32' });
  const orig = Module._load;
  const fakeService = { createAiService: deps => { log.serviceCreated++; log.serviceDeps = deps; return new Proxy({ shutdown: () => { log.shutdown++; return Promise.resolve(); } }, { get: (t, k) => (k in t ? t[k] : () => Promise.resolve({})) }); } };
  Module._load = function (request, ...rest) { if (request === 'electron') return electron; if (request === './ai/service') return fakeService; return orig.call(this, request, ...rest); };
  delete require.cache[MAIN];
  try { require(MAIN); await new Promise(r => setImmediate(r)); }
  finally { Module._load = orig; delete require.cache[MAIN]; Object.defineProperty(process, 'platform', realPlatform); }
  return log;
}

test('window is created with the locked-down settings', async () => {
  const log = await loadMain();
  assert.strictEqual(log.windows.length, 1);
  const w = log.windows[0];
  assert.strictEqual(w.opts.width, 1200); assert.strictEqual(w.opts.height, 800);
  assert.strictEqual(w.opts.minWidth, 360); assert.strictEqual(w.opts.minHeight, 600);
  assert.strictEqual(w.opts.title, 'Study Desk');
  assert.deepStrictEqual(w.opts.webPreferences, { contextIsolation: true, nodeIntegration: false, sandbox: true, preload: path.resolve(__dirname, '../../desktop/preload.js') });
  assert.strictEqual(log.menu, null);
});

test('it loads the app page from the development location, or from resources when packaged', async () => {
  const dev = await loadMain();
  assert.strictEqual(dev.windows[0].loaded, path.resolve(__dirname, '../../app/index.html'));
  process.resourcesPath = path.join(path.sep, 'res');
  try {
    const pk = await loadMain({ isPackaged: true });
    assert.strictEqual(pk.windows[0].loaded, path.join(path.sep, 'res', 'app', 'index.html'));
  } finally { delete process.resourcesPath; }
});

test('links: https goes to the browser, everything else stays refused, nothing navigates away', async () => {
  const log = await loadMain();
  const w = log.windows[0];
  for (const ev of ['will-navigate', 'will-redirect']) {
    let prevented = 0;
    w.handlers[ev]({ preventDefault: () => { prevented++; } }, 'https://example.com/x');
    assert.strictEqual(prevented, 1, ev + ' https');
    w.handlers[ev]({ preventDefault: () => { prevented++; } }, 'javascript:alert(1)');
    assert.strictEqual(prevented, 2, ev + ' js');
  }
  assert.deepStrictEqual(log.openExternal, ['https://example.com/x', 'https://example.com/x']);
  const own = pathToFileURL(path.resolve(__dirname, '../../app/index.html')).href + '#tutor';
  let prevented = 0;
  w.handlers['will-navigate']({ preventDefault: () => { prevented++; } }, own);
  assert.strictEqual(prevented, 0, 'own page hash navigation is not blocked');
});

test('new windows are never opened; https is routed to the browser', async () => {
  const log = await loadMain();
  const w = log.windows[0];
  assert.deepStrictEqual(w.openHandler({ url: 'https://example.com/y' }), { action: 'deny' });
  assert.deepStrictEqual(w.openHandler({ url: 'http://example.com/y' }), { action: 'deny' });
  assert.deepStrictEqual(w.openHandler({ url: 'javascript:1' }), { action: 'deny' });
  assert.deepStrictEqual(log.openExternal, ['https://example.com/y']);
});

test('all permission requests are denied', async () => {
  const log = await loadMain();
  let granted = 'unset';
  log.reqPerm({}, 'media', ok => { granted = ok; });
  assert.strictEqual(granted, false);
  assert.strictEqual(log.checkPerm({}, 'geolocation'), false);
});

test('only the microphone can be allowed: audio, for the app page in the app window', async () => {
  const log = await loadMain();
  const w = log.windows[0], url = pathToFileURL(w.loaded).href;
  const ask = (wc, p, d) => new Promise(res => log.reqPerm(wc, p, res, d));
  assert.strictEqual(await ask(w.webContents, 'media', { mediaTypes: ['audio'], requestingUrl: url, isMainFrame: true }), true);
  assert.strictEqual(await ask(w.webContents, 'media', { mediaTypes: ['audio', 'video'], requestingUrl: url, isMainFrame: true }), false, 'no camera');
  assert.strictEqual(await ask(w.webContents, 'media', { mediaTypes: ['audio'], requestingUrl: 'https://evil.example/', isMainFrame: true }), false);
  assert.strictEqual(await ask({}, 'media', { mediaTypes: ['audio'], requestingUrl: url, isMainFrame: true }), false, 'not the app window');
  assert.strictEqual(await ask(w.webContents, 'geolocation', { requestingUrl: url, isMainFrame: true }), false);
  assert.strictEqual(log.checkPerm(w.webContents, 'media', 'file:///', { mediaType: 'audio', requestingUrl: url, isMainFrame: true }), true);
  assert.strictEqual(log.checkPerm(w.webContents, 'media', 'file:///', { mediaType: 'video', requestingUrl: url, isMainFrame: true }), false);
  assert.deepStrictEqual(log.micAsked, [], 'on Windows the system is not asked');
});

test('on a Mac the system microphone question is asked, and its answer decides', async () => {
  for (const [mic, want] of [['yes', true], ['no', false]]) {
    const log = await loadMain({ platform: 'darwin', mic });
    const w = log.windows[0], url = pathToFileURL(w.loaded).href;
    const got = await new Promise(res => log.reqPerm(w.webContents, 'media', res, { mediaTypes: ['audio'], requestingUrl: url, isMainFrame: true }));
    assert.strictEqual(got, want, mic); assert.deepStrictEqual(log.micAsked, ['microphone']);
  }
});

test('second copy: quits; first copy: restores and focuses', async () => {
  const second = await loadMain({ lock: false });
  assert.strictEqual(second.quit, 1);
  assert.strictEqual(second.windows.length, 0);
  const first = await loadMain();
  first.appHandlers['second-instance']();
  assert.deepStrictEqual(first.windows[0].calls, ['restore', 'show', 'focus']);
});

test('the browser is given the cleaned-up address, not the raw string', async () => {
  const log = await loadMain();
  const w = log.windows[0];
  w.handlers['will-navigate']({ preventDefault() {} }, 'HTTPS://EXAMPLE.com/a b');
  assert.deepStrictEqual(log.openExternal, ['https://example.com/a%20b']);
  assert.deepStrictEqual(w.openHandler({ url: 'https://Example.com/x y' }), { action: 'deny' });
  assert.strictEqual(log.openExternal[1], 'https://example.com/x%20y');
});

test('on a Mac the app keeps a minimal menu so copy, paste, quit and hide work', async () => {
  const mac = await loadMain({ platform: 'darwin' });
  assert.deepStrictEqual(mac.menu, { built: true });
  assert.deepStrictEqual(mac.template.map(m => m.role), ['appMenu', 'editMenu', 'windowMenu']);
  const win = await loadMain({ platform: 'win32' });
  assert.strictEqual(win.menu, null, 'Windows keeps no menu bar');
});

test('the AI service is created once, its IPC is registered before the page loads, and it is shut down on quit', async () => {
  const { AI_CHANNELS } = require('../../desktop/ai/ipc');
  const log = await loadMain();
  assert.strictEqual(log.serviceCreated, 1);
  const { SYNC_CHANNELS } = require('../../desktop/sync/ipc');
  const { VOICE_CHANNELS } = require('../../desktop/voice/ipc');
  const { SETTINGS_CHANNELS } = require('../../desktop/settings/ipc');
  const { UPDATE_CHANNELS } = require('../../desktop/update');
  const { REMINDER_CHANNELS } = require('../../desktop/reminders');
  assert.deepStrictEqual([...log.ipcChannels].sort(), [...AI_CHANNELS, ...SYNC_CHANNELS, ...VOICE_CHANNELS, ...SETTINGS_CHANNELS, ...UPDATE_CHANNELS, ...REMINDER_CHANNELS].sort());
  assert.ok(log.order.indexOf('ipc') < log.order.indexOf('loadFile'), 'IPC first, then the page');
  assert.strictEqual(log.serviceDeps.dataDir, path.join(path.sep, 'fake-user-data', 'userData', 'ai'));
  assert.ok(typeof log.serviceDeps.hardwareReader === 'function' && log.serviceDeps.catalog && log.serviceDeps.engine && log.serviceDeps.runCli && log.serviceDeps.chatLocal && log.serviceDeps.download && log.serviceDeps.engineInstaller && log.serviceDeps.detectTools);
  log.appHandlers['before-quit'](); assert.strictEqual(log.shutdown, 1);
  log.appHandlers['window-all-closed'](); assert.strictEqual(log.shutdown, 2, 'calling shutdown twice is harmless');
});

test('closing the window hides it while reminders are on, and Quit still closes it', async () => {
  const log = await loadMain();
  const w = log.windows[0];
  const close = () => { let kept = false; w.handlers['window:close']({ preventDefault: () => { kept = true; } }); return kept; };
  assert.strictEqual(close(), false, 'reminders off: closes as before');
  const appFile = pathToFileURL(w.loaded).href;
  await log.ipc['study-desk:reminders:set']({ senderFrame: { url: appFile } }, { on: true });
  assert.strictEqual(close(), true);
  assert.deepStrictEqual(w.calls, ['hide']);
  log.appHandlers['before-quit']();
  assert.strictEqual(close(), false);
});

test('download progress is sent to the page window', async () => {
  const log = await loadMain();
  log.serviceDeps.onProgress({ phase: 'model', modelId: 'm', done: 1, total: 2 });
  assert.deepStrictEqual(log.windows[0].sent, [['study-desk:ai:progress', { phase: 'model', modelId: 'm', done: 1, total: 2 }]]);
});

test('a second copy of the app never creates the AI service', async () => {
  const second = await loadMain({ lock: false });
  assert.strictEqual(second.serviceCreated, 0);
});
