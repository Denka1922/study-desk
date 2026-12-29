'use strict';
// Reminders on the computer. The page hands over the list and this program keeps the clock, because the
// window may be hidden: while reminders are on (or a focus timer runs), closing it leaves Study Desk in the tray.

const PREFIX = 'study-desk:reminders:';
const REMINDER_CHANNELS = [PREFIX + 'set', PREFIX + 'focus', PREFIX + 'test'];
const HOUR = 3600e3;
const TICK_MS = 15e3;
// Older than this (computer was asleep or off) and a reminder is no longer worth showing.
const STALE_DATED = 12 * HOUR;
const STALE_WEEKLY = HOUR / 2;

const text = (v, max) => (typeof v === 'string' ? v.slice(0, max) : '');
const note = o => ({ title: text(o && o.title, 100), body: text(o && o.body, 300) });
const whole = (v, max) => Number.isInteger(v) && v >= 0 && v <= max;
const timed = o => !!o && Number.isFinite(o.at);

// Only what is needed, in bounded sizes; anything else in the message is dropped.
function cleanList(a) {
  const list = (v, max) => (Array.isArray(v) ? v.slice(0, max) : []);
  return {
    on: !!a && a.on === true,
    dated: list(a && a.dated, 2000).filter(timed).map(o => ({ at: o.at, ...note(o) })),
    weekly: list(a && a.weekly, 200).filter(o => o && whole(o.weekday, 6) && whole(o.hour, 23) && whole(o.minute, 59))
      .map(o => ({ weekday: o.weekday, hour: o.hour, minute: o.minute, ...note(o) })),
    tray: { open: text(a && a.tray && a.tray.open, 60) || 'Open Study Desk', quit: text(a && a.tray && a.tray.quit, 60) || 'Quit' },
  };
}

// The last time (up to `now`) this weekly lesson reminder was due, on the computer's own clock. weekday 0 is Sunday.
function lastWeekly(w, now) {
  const d = new Date(now);
  d.setHours(w.hour, w.minute, 0, 0);
  d.setDate(d.getDate() - ((d.getDay() - w.weekday + 7) % 7));
  if (d.getTime() > now) d.setDate(d.getDate() - 7);
  return d.getTime();
}

// What came due after `from` and up to `to`.
function due(list, from, to) {
  const inside = (at, stale) => at > from && at <= to && to - at <= stale;
  return [
    ...list.dated.filter(o => inside(o.at, STALE_DATED)),
    ...list.weekly.filter(o => inside(lastWeekly(o, to), STALE_WEEKLY)),
  ];
}

function plainUrl(u) { try { const x = new URL(u); x.hash = ''; x.search = ''; return x.href; } catch (e) { return null; } }

function createReminders({ ipcMain, appFileUrl, Notification, Tray, Menu, icon, getWindow, quit, now = Date.now, every = setInterval }) {
  const appHref = plainUrl(appFileUrl);
  const showing = new Set(); // a shown notification must stay referenced or its click is lost
  let list = cleanList(null);
  let focus = null;
  let tray = null;
  let trayBroken = false;
  let last = now();

  const open = () => {
    const win = getWindow();
    if (!win || win.isDestroyed()) return;
    if (win.isMinimized()) win.restore();
    win.show();
    win.focus();
  };

  // Resolves false only when the system says it could not show it.
  function show({ title, body }) {
    if (!Notification.isSupported()) return Promise.resolve(false);
    const n = new Notification({ title, body });
    showing.add(n);
    n.on('click', () => { showing.delete(n); open(); });
    n.on('close', () => showing.delete(n));
    return new Promise(resolve => {
      const wait = setTimeout(() => resolve(true), 3000);
      const done = ok => { clearTimeout(wait); resolve(ok); };
      n.on('show', () => done(true));
      n.on('failed', () => { showing.delete(n); done(false); });
      n.show();
    });
  }

  const wanted = () => list.on || !!focus;

  // The tray icon is there whenever closing would hide the window, and stays while the window is hidden.
  function updateTray() {
    const win = getWindow();
    const hidden = !!win && !win.isDestroyed() && !win.isVisible();
    if (!wanted() && !hidden) {
      if (tray) { tray.destroy(); tray = null; }
      return;
    }
    if (trayBroken) return;
    try {
      if (!tray) {
        tray = new Tray(icon());
        tray.setToolTip('Study Desk');
        tray.on('click', open);
      }
      tray.setContextMenu(Menu.buildFromTemplate([{ label: list.tray.open, click: open }, { type: 'separator' }, { label: list.tray.quit, click: quit }]));
    } catch (e) {
      trayBroken = true; // no tray, no hiding: a window that cannot be brought back is worse than a missed reminder
      console.error('No tray icon:', e && e.message);
    }
  }

  function tick() {
    const to = now();
    const items = due(list, last, to);
    if (focus && focus.at <= to) {
      if (to - focus.at <= STALE_DATED) items.push(focus);
      focus = null;
      updateTray();
    }
    last = to;
    for (const item of items) show(item).catch(() => {});
  }

  const run = {
    set: a => {
      tick(); // what is due now must not be lost: the new list leaves out everything already past
      list = cleanList(a);
      updateTray();
      return true;
    },
    focus: a => {
      tick();
      focus = timed(a) ? { at: a.at, ...note(a) } : null;
      updateTray();
      return true;
    },
    test: a => show(note(a)),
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

  const timer = every(tick, TICK_MS);
  if (timer && timer.unref) timer.unref();

  return {
    tick,
    // True when closing the window should hide it instead.
    keepRunning: () => wanted() && !!tray,
  };
}

module.exports = { createReminders, cleanList, due, lastWeekly, REMINDER_CHANNELS };
