'use strict';
const test = require('node:test');
const assert = require('node:assert');
const path = require('node:path');
const { pathToFileURL } = require('node:url');
const { createReminders, cleanList, due, lastWeekly, REMINDER_CHANNELS } = require('../../desktop/reminders');

const HOUR = 3600e3;
const at = (y, m, d, h, min) => new Date(y, m - 1, d, h, min).getTime(); // the computer's own clock
const APP = pathToFileURL(path.resolve('app.html')).href;

function make({ tray = true } = {}) {
  const log = { shown: [], handlers: {}, trays: [], quit: 0, clock: at(2026, 12, 28, 8, 0) }; // a Monday
  const win = { visible: true, calls: [], isDestroyed: () => false, isVisible: () => win.visible, isMinimized: () => false, show: () => { win.visible = true; win.calls.push('show'); }, focus: () => {}, restore: () => {} };
  class Notification {
    static isSupported() { return true; }
    constructor(o) { this.o = o; this.on_ = {}; }
    on(e, fn) { this.on_[e] = fn; }
    show() { log.shown.push(this); if (this.on_.show) this.on_.show(); }
  }
  class Tray {
    constructor() { if (!tray) throw new Error('none'); this.alive = true; log.trays.push(this); }
    setToolTip() {}
    on(e, fn) { this.click = fn; }
    setContextMenu(m) { this.menu = m; }
    destroy() { this.alive = false; }
  }
  const r = createReminders({
    ipcMain: { handle: (ch, fn) => { log.handlers[ch] = fn; } }, appFileUrl: APP, Notification, Tray, Menu: { buildFromTemplate: t => t },
    icon: () => 'icon', getWindow: () => win, quit: () => { log.quit++; }, now: () => log.clock, every: () => null,
  });
  const call = (name, arg, from = APP) => log.handlers['study-desk:reminders:' + name]({ senderFrame: { url: from } }, arg);
  return { r, log, win, call };
}

const list = (over = {}) => ({ on: true, dated: [], weekly: [], tray: { open: 'Aç', quit: 'Çık' }, ...over });

test('only the app may talk to the reminders', async () => {
  const { log, call } = make();
  assert.deepStrictEqual(Object.keys(log.handlers), REMINDER_CHANNELS);
  assert.deepStrictEqual(await call('set', list(), 'https://example.com/'), { ok: false });
  assert.deepStrictEqual(await call('set', list()), { ok: true, value: true });
});

test('a damaged list is cut down to what is safe to keep', () => {
  const c = cleanList({ on: 'yes', dated: [{ at: 'soon' }, { at: 5, title: 'x'.repeat(500), body: 7 }, null], weekly: [{ weekday: 7, hour: 1, minute: 1 }, { weekday: 1, hour: 9, minute: 0 }] });
  assert.strictEqual(c.on, false);
  assert.deepStrictEqual(c.dated, [{ at: 5, title: 'x'.repeat(100), body: '' }]);
  assert.strictEqual(c.weekly.length, 1);
  assert.strictEqual(c.tray.quit, 'Quit');
});

test('weekly lessons come due on the right day, stale ones are skipped', () => {
  const w = { weekday: 1, hour: 8, minute: 50, title: 't', body: 'maths' };
  assert.strictEqual(lastWeekly(w, at(2026, 12, 28, 9, 0)), at(2026, 12, 28, 8, 50));
  assert.strictEqual(lastWeekly(w, at(2026, 12, 28, 8, 0)), at(2026, 12, 21, 8, 50));
  const l = { dated: [{ at: at(2026, 12, 27, 9, 0) }], weekly: [w] };
  assert.strictEqual(due(l, at(2026, 12, 28, 8, 49), at(2026, 12, 28, 8, 50)).length, 1);
  assert.strictEqual(due(l, at(2026, 12, 28, 8, 50), at(2026, 12, 28, 8, 51)).length, 0, 'once only');
  assert.strictEqual(due(l, at(2026, 12, 26, 0, 0), at(2026, 12, 28, 10, 0)).length, 0, 'asleep for hours: nothing old');
});

test('a reminder rings once, also when the page sends a new list at that very moment', async () => {
  const { r, log, call } = make();
  await call('set', list({ dated: [{ at: log.clock + 60e3, title: 'Study Desk', body: 'exam' }] }));
  r.tick(); assert.strictEqual(log.shown.length, 0);
  log.clock += 61e3;
  await call('set', list()); // the new list no longer holds it
  r.tick();
  assert.deepStrictEqual(log.shown.map(n => n.o.body), ['exam']);
});

test('the focus timer rings once and can be taken back', async () => {
  const { r, log, call } = make();
  await call('focus', { at: log.clock + 25 * 60e3, title: 'Study Desk', body: 'done' });
  await call('focus', null);
  log.clock += HOUR; r.tick(); assert.strictEqual(log.shown.length, 0);
  await call('focus', { at: log.clock + 1000, title: 'Study Desk', body: 'done' });
  log.clock += 2000; r.tick(); r.tick(); assert.strictEqual(log.shown.length, 1);
});

test('closing hides only while there is something to wait for', async () => {
  const { r, log, win, call } = make();
  assert.strictEqual(r.keepRunning(), false);
  await call('set', list());
  assert.strictEqual(r.keepRunning(), true);
  const [t] = log.trays;
  assert.deepStrictEqual(t.menu.filter(i => i.label).map(i => i.label), ['Aç', 'Çık']);
  win.visible = false; t.click(); assert.strictEqual(win.visible, true);
  t.menu[2].click(); assert.strictEqual(log.quit, 1);
  await call('set', list({ on: false }));
  assert.strictEqual(r.keepRunning(), false);
  assert.strictEqual(t.alive, false);
});

test('the tray stays while the window is hidden, even after the last alarm', async () => {
  const { r, log, win, call } = make();
  await call('focus', { at: log.clock + 1000, title: 'Study Desk', body: 'done' });
  win.visible = false;
  log.clock += 2000; r.tick();
  assert.strictEqual(log.trays[0].alive, true, 'otherwise the window could not be brought back');
});

test('without a tray the window is never hidden', async () => {
  const { r, call } = make({ tray: false });
  await call('set', list());
  assert.strictEqual(r.keepRunning(), false);
});

test('the test reminder says whether it could be shown', async () => {
  const { log, call } = make();
  assert.deepStrictEqual(await call('test', { title: 'Study Desk', body: 'hello' }), { ok: true, value: true });
  assert.strictEqual(log.shown[0].o.body, 'hello');
});
