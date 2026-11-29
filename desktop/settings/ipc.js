'use strict';
// The only doorway from the page to the Settings service. Every call is checked: who is asking, and what exactly was sent.
const PREFIX = 'study-desk:settings:';
const NAMES = ['storage:usage', 'storage:remove', 'meters:read', 'files:info', 'files:open'];
const SETTINGS_CHANNELS = NAMES.map(n => PREFIX + n);

const ID_RE = /^[a-z0-9]+(?:-[a-z0-9]+)*(?::[a-z0-9._-]{1,60})?$/;
const FOLDERS = ['program', 'data', 'ai', 'voice'];

class BadRequest extends Error { constructor(m) { super(m || 'The request was not valid.'); this.kind = 'bad'; } }
const isObj = v => v && typeof v === 'object' && !Array.isArray(v);
const need = (c, m) => { if (!c) throw new BadRequest(m); };
const none = () => undefined;
const VALIDATE = {
  'storage:usage': none, 'meters:read': none, 'files:info': none,
  'storage:remove': a => { need(isObj(a) && typeof a.id === 'string' && a.id.length <= 80 && ID_RE.test(a.id)); return { id: a.id }; },
  'files:open': a => { need(isObj(a) && FOLDERS.includes(a.id)); return { id: a.id }; },
};
const RUN = {
  'storage:usage': s => s.storageUsage(), 'meters:read': s => s.readMeters(), 'files:info': s => s.filesInfo(),
  'storage:remove': (s, a) => s.storageRemove(a.id), 'files:open': (s, a) => s.openFolder(a.id),
};

function plainUrl(u) { try { const x = new URL(u); x.hash = ''; x.search = ''; return x.href; } catch (e) { return null; } }

// Only our own short messages go back to the page: never a system error text, which can hold a user name or a path.
function failure(e) {
  const known = e && (e.kind === 'bad') && typeof e.message === 'string' && e.message.length <= 120;
  return { ok: false, error: { kind: 'bad', message: known ? e.message : 'Settings could not read that. Try again.' } };
}

function registerSettingsIpc({ ipcMain, service, appFileUrl }) {
  const appHref = plainUrl(appFileUrl);
  for (const name of NAMES) {
    ipcMain.handle(PREFIX + name, async (event, arg) => {
      try {
        const from = event && event.senderFrame && plainUrl(event.senderFrame.url);
        if (!appHref || from !== appHref) throw new BadRequest('This request did not come from the app.');
        const clean = VALIDATE[name](arg);
        return { ok: true, value: await RUN[name](service, clean) };
      } catch (e) { return failure(e); }
    });
  }
}

module.exports = { registerSettingsIpc, SETTINGS_CHANNELS };
