'use strict';
// Updates: the page may ask what the newest release is, and have one of its installers fetched, checked (SHA-256) and opened.
const os = require('node:os');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { downloadVerified } = require('./ai/download');

const API = 'https://api.github.com/repos/Denka1922/study-desk/releases/latest';
const FILES = '^https://github\\.com/Denka1922/study-desk/releases/download/v?\\d+\\.\\d+\\.\\d+/';
const NAMES = { win32: 'Study-Desk-Setup-\\d+\\.\\d+\\.\\d+\\.exe', darwin: 'Study-Desk-\\d+\\.\\d+\\.\\d+-mac-(?:arm64|x64)\\.dmg' };
const PREFIX = 'study-desk:update:';
const UPDATE_CHANNELS = [PREFIX + 'latest', PREFIX + 'install'];
const MAX_BYTES = 500e6;

// Only an installer for this system, from this project's releases, together with its checksum.
function checkArg(a, platform) {
  const name = NAMES[platform];
  const m = name && a && typeof a.url === 'string' && new RegExp(FILES + '(' + name + ')$').exec(a.url);
  if (!m || !/^[0-9a-f]{64}$/.test(a.sha256) || !Number.isInteger(a.size) || a.size <= 0 || a.size > MAX_BYTES) throw new Error('not an update of this program');
  return { url: a.url, sha256: a.sha256, sizeBytes: a.size, name: m[1] };
}

// Windows: run the setup program. Mac: open the disk image, the user drags the app over the old one.
async function launch(file, { platform, spawnImpl, openPath }) {
  if (platform !== 'win32') {
    const problem = await openPath(file);
    if (problem) throw new Error(problem);
    return;
  }
  await new Promise((resolve, reject) => {
    const child = spawnImpl(file, [], { detached: true, stdio: 'ignore' });
    child.once('error', reject);
    child.once('spawn', resolve);
    child.unref();
  });
}

function plainUrl(u) { try { const x = new URL(u); x.hash = ''; x.search = ''; return x.href; } catch (e) { return null; } }

function registerUpdateIpc({ ipcMain, appFileUrl, platform, arch, tempDir = os.tmpdir(), openPath, quit, fetchImpl = fetch, download = downloadVerified, spawnImpl = spawn }) {
  const appHref = plainUrl(appFileUrl);
  let installing = false;
  const run = {
    latest: async () => {
      const res = await fetchImpl(API, { headers: { accept: 'application/vnd.github+json', 'user-agent': 'Study-Desk-update-check' }, signal: AbortSignal.timeout(12000) });
      if (!res.ok) throw new Error('status ' + res.status);
      return { body: await res.text(), platform, arch };
    },
    install: async arg => {
      const want = checkArg(arg, platform);
      if (installing) throw new Error('already installing');
      installing = true;
      try {
        const destPath = path.join(tempDir, 'study-desk-update', want.name);
        await download({ url: want.url, sha256: want.sha256, sizeBytes: want.sizeBytes, destPath });
        await launch(destPath, { platform, spawnImpl, openPath });
        setTimeout(quit, 500); // after the answer has reached the page; the installer needs the program closed
        return true;
      } finally { installing = false; }
    },
  };
  for (const name of Object.keys(run)) {
    ipcMain.handle(PREFIX + name, async (event, arg) => {
      try {
        const from = event && event.senderFrame && plainUrl(event.senderFrame.url);
        if (!appHref || from !== appHref) throw new Error('not from the app');
        return { ok: true, value: await run[name](arg) };
      } catch (e) { return { ok: false }; }
    });
  }
}

module.exports = { registerUpdateIpc, checkArg, UPDATE_CHANNELS };
