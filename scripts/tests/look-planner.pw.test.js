'use strict';
// 1.2 features, run in the real page: appearance (glass, colour, gradient), days shown in "Coming up", calendar groups,
// phone reminders (with a scripted LocalNotifications plugin), the version in the menu, and no scroll bar at the top.
const test = require('node:test');
const assert = require('node:assert');
const { loadPlaywright, pageWithExports, read } = require('./helpers');

const PG = pageWithExports(['PREFS', 'state', 'syncItems', 'ntPlan', 'normalize', 'today', 'addDays']);
const browsers = {};
const browser = () => (browsers.b = browsers.b || Promise.resolve(loadPlaywright().chromium.launch()));
test.after(async () => { for (const b of Object.values(browsers)) await (await b).close().catch(() => {}); PG.cleanup(); });
const EN = JSON.parse(read('app/lang/en.json'));

const NOTIF = `
(function () {
  var n = window.__nt = { perm: 'prompt', scheduled: [], cancelled: [], pending: [], asked: 0 };
  window.Capacitor = { Plugins: { LocalNotifications: {
    checkPermissions: function () { return Promise.resolve({ display: n.perm }); },
    requestPermissions: function () { n.asked++; if (n.perm === 'prompt') n.perm = 'granted'; return Promise.resolve({ display: n.perm }); },
    getPending: function () { return Promise.resolve({ notifications: n.pending }); },
    cancel: function (a) { n.cancelled = n.cancelled.concat(a.notifications); n.pending = []; return Promise.resolve(); },
    schedule: function (a) { n.scheduled = n.scheduled.concat(a.notifications.map(function (x) { return { id: x.id, title: x.title, body: x.body, at: +new Date(x.schedule.at) }; })); n.pending = a.notifications.map(function (x) { return { id: x.id }; }); return Promise.resolve({}); }
  } } };
})();`;

async function open(o = {}) {
  const ctx = await (await browser()).newContext({ viewport: { width: o.width || 1280, height: o.height || 900 }, locale: 'en-US' });
  const page = await ctx.newPage();
  const errors = []; page.on('pageerror', e => errors.push(String(e)));
  if (o.pre) await page.addInitScript(o.pre);
  await page.goto(PG.url); await page.waitForSelector('.glance');
  return { page, ctx, errors, close: () => ctx.close() };
}
const toSettings = async (page, tab) => { await page.evaluate(() => { location.hash = '#settings'; }); await page.waitForSelector('#view[data-vw="settings"]'); await page.click('[data-act="st-tab"][data-tab="' + tab + '"]'); };

test('there is no scroll bar at the top of the page', async () => {
  const { page, close, errors } = await open();
  await page.evaluate(() => window.scrollTo(0, 400)); await page.waitForTimeout(300);
  assert.strictEqual(await page.locator('#sd-progress').count(), 0);
  assert.deepStrictEqual(errors, []); await close();
});

test('the menu shows the version at its bottom, and it is the version of the app', async () => {
  const { page, close } = await open();
  const v = JSON.parse(read('mobile/version.json')).versionName;
  assert.strictEqual(await page.locator('.side .side-foot .app-ver').innerText(), EN['ab.version'].replace('{v}', v));
  const box = await page.evaluate(() => { const a = document.querySelector('.side-foot .app-ver').getBoundingClientRect(), s = document.querySelector('.side').getBoundingClientRect(); return { aBottom: a.bottom, sBottom: s.bottom, aLeft: a.left, sLeft: s.left }; });
  assert.ok(box.sBottom - box.aBottom < 40 && box.aLeft - box.sLeft < 40, JSON.stringify(box));
  await close();
});

test('every place that carries the version agrees', () => {
  const v = JSON.parse(read('mobile/version.json')).versionName;
  assert.match(read('app/index.html'), new RegExp("var APP_VERSION='" + v.replace(/\./g, '\\.') + "'"));
  assert.match(read('src-tauri/Cargo.toml'), new RegExp('version = "' + v.replace(/\./g, '\\.') + '"'));
  assert.strictEqual(JSON.parse(read('src-tauri/tauri.conf.json')).version, v);
});

test('Liquid glass can be turned off: the menu and the phone bar become plain solid surfaces, and the choice is remembered', async () => {
  const { page, close } = await open();
  const blur = sel => page.evaluate(s => getComputedStyle(document.querySelector(s)).backdropFilter, sel);
  assert.notStrictEqual(await blur('.side'), 'none');
  await toSettings(page, 'look');
  await page.uncheck('#lk-glass');
  assert.strictEqual(await page.getAttribute('html', 'data-glass'), 'off');
  assert.strictEqual(await blur('.side'), 'none');
  await page.reload(); await page.waitForSelector('#view[data-vw]');
  assert.strictEqual(await page.getAttribute('html', 'data-glass'), 'off');
  assert.strictEqual(await blur('.side'), 'none');
  await close();
});

test('background: a colour, a preset gradient and two custom colours, kept after a reload, reset by one button', async () => {
  const { page, close, errors } = await open();
  const bg = () => page.evaluate(() => { const c = getComputedStyle(document.body); return { img: c.backgroundImage, col: c.backgroundColor, x: document.documentElement.hasAttribute('data-bgx') }; });
  await toSettings(page, 'look');
  assert.strictEqual((await bg()).x, false);
  await page.click('[data-act="lk-bg"][data-v="color"]');
  await page.click('[data-act="lk-color"][data-v="#0B8F63"]');
  let b = await bg(); assert.strictEqual(b.x, true); assert.strictEqual(b.img, 'none');
  await page.click('[data-act="lk-bg"][data-v="gradient"]');
  await page.click('[data-act="lk-g"][data-v="sunset"]');
  b = await bg(); assert.match(b.img, /linear-gradient/);
  await page.click('[data-act="lk-g"][data-v="custom"]');
  await page.fill('#lk-c1', '#ff0000'); await page.fill('#lk-c2', '#0000ff');
  await page.fill('#lk-angle', '90');
  assert.deepStrictEqual(await page.evaluate(() => { const p = JSON.parse(localStorage.getItem('sd-prefs-v1')); return [p.bg, p.g, p.c1, p.c2, p.angle]; }), ['gradient', 'custom', '#FF0000', '#0000FF', 90]);
  assert.match((await bg()).img, /90deg/);
  await page.reload(); await page.waitForSelector('#view[data-vw]');
  assert.match((await bg()).img, /linear-gradient/);
  await toSettings(page, 'look'); await page.click('[data-act="lk-reset"]');
  assert.strictEqual((await bg()).x, false);
  assert.deepStrictEqual(errors, []); await close();
});

const lum = (page, expr) => page.evaluate(e => {
  const cx = document.createElement('canvas').getContext('2d', { willReadFrequently: true }); cx.canvas.width = cx.canvas.height = 1;
  const rgb = c => { cx.clearRect(0, 0, 1, 1); cx.fillStyle = '#000'; cx.fillStyle = c; cx.fillRect(0, 0, 1, 1); return [...cx.getImageData(0, 0, 1, 1).data].slice(0, 3); };
  const L = m => { const c = m.map(v => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }); return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]; };
  return L(rgb(eval(e)));
}, expr);
const contrast = (a, b) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);

test('menu and page follow the theme whatever background is chosen: the colour only tints, and text stays readable', async () => {
  const { page, close } = await open();
  await toSettings(page, 'look'); await page.click('[data-act="lk-bg"][data-v="color"]');
  const tone = sel => lum(page, 'getComputedStyle(document.querySelector("' + sel + '")).backgroundColor');
  for (const theme of ['light', 'dark']) {
    await page.click('[data-act="lk-theme"][data-v="' + theme + '"]');
    for (const col of ['#000000', '#FFFFFF', '#0B1F4A', '#FFE8A3']) {
      await page.fill('#lk-color', col); await page.fill('#lk-strength', '70');
      const bg = await lum(page, 'getComputedStyle(document.body).backgroundColor');
      assert.strictEqual(bg > 0.179, theme === 'light', theme + ' page with ' + col + ' keeps the tone of the theme');
      const ink = await lum(page, 'getComputedStyle(document.body).color');
      assert.ok(contrast(bg, ink) >= 4.5, theme + ' ' + col + ' text ' + contrast(bg, ink));
      const side = await lum(page, 'getComputedStyle(document.querySelector(".side")).color');
      assert.strictEqual(side > 0.179, theme === 'dark', theme + ' menu text matches the theme');
      assert.strictEqual(await page.getAttribute('html', 'data-menu'), null);
    }
  }
  await close();
});

test('the dark theme uses #252525 for its black, and the light theme uses it for its text', async () => {
  const { page, close } = await open();
  await page.evaluate(() => { localStorage.setItem('sd-theme', 'dark'); }); await page.reload(); await page.waitForSelector('.glance');
  assert.strictEqual(await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--bg').trim().toUpperCase()), '#252525');
  assert.strictEqual(await page.evaluate(() => getComputedStyle(document.body).backgroundColor), 'rgb(37, 37, 37)');
  await page.evaluate(() => { localStorage.setItem('sd-theme', 'light'); }); await page.reload(); await page.waitForSelector('.glance');
  assert.strictEqual(await page.evaluate(() => getComputedStyle(document.body).color), 'rgb(37, 37, 37)');
  const html = read('app/index.html'); assert.ok(!/#11141B|#171A23|#0E1220/i.test(html), 'the old blue-black values are gone');
  await close();
});

test('the theme button is a sun, a moon or a half circle, and still says the mode to screen readers', async () => {
  const { page, close } = await open();
  const icon = () => page.evaluate(() => document.querySelector('#theme-side use').getAttribute('href'));
  assert.strictEqual(await page.evaluate(() => document.querySelector('#theme-side').textContent.trim()), '');
  assert.strictEqual(await icon(), '#i-auto');
  await page.click('#theme-side'); assert.strictEqual(await icon(), '#i-sun');
  assert.match(await page.getAttribute('#theme-side', 'aria-label'), /Light/);
  await page.click('#theme-side'); assert.strictEqual(await icon(), '#i-moon');
  await close();
});

test('Settings has a section list beside the cards (a row on a phone), and the version at the bottom right', async () => {
  const { page, close } = await open();
  await toSettings(page, 'look');
  const box = await page.evaluate(() => { const n = document.querySelector('.st-nav').getBoundingClientRect(), p = document.querySelector('#st-panel').getBoundingClientRect(); return { nl: n.left, nr: n.right, pl: p.left, nt: n.top, pt: p.top }; });
  assert.ok(box.nr <= box.pl + 1 && Math.abs(box.nt - box.pt) < 8, JSON.stringify(box));
  assert.strictEqual((await page.locator('#st-panel .st-card').count()), 3);
  assert.strictEqual(await page.locator('.st-ver').innerText(), EN['ab.version'].replace('{v}', JSON.parse(read('mobile/version.json')).versionName));
  await close();
  const m = await open({ width: 390, height: 800 });
  await m.page.click('#settings-top'); await m.page.waitForSelector('#view[data-vw="settings"]');
  const mb = await m.page.evaluate(() => { const n = document.querySelector('.st-nav').getBoundingClientRect(), p = document.querySelector('#st-panel').getBoundingClientRect(); return { nb: n.bottom, pt: p.top, over: document.documentElement.scrollWidth - innerWidth }; });
  assert.ok(mb.nb <= mb.pt + 1 && mb.over <= 0, JSON.stringify(mb));
  await m.close();
});

test('the pointer no longer drags a light across the cards', async () => {
  const { page, close } = await open();
  assert.ok(!/spotlight|--mx|radial-gradient\(280px/.test(read('app/index.html')));
  await page.mouse.move(400, 400); await page.mouse.move(420, 430); await page.waitForTimeout(300);
  assert.strictEqual(await page.evaluate(() => !!document.querySelector('[style*="--mx"]')), false);
  await close();
});

test('Appearance has theme, accent colour, interface size, corners and animations; each one applies at once and reset undoes them', async () => {
  const { page, close, errors } = await open();
  await toSettings(page, 'look');
  const root = a => page.getAttribute('html', a);
  await page.click('[data-act="lk-theme"][data-v="dark"]'); assert.strictEqual(await root('data-theme'), 'dark');
  await page.click('[data-act="lk-theme"][data-v="auto"]'); assert.strictEqual(await root('data-theme'), null);
  await page.click('[data-act="lk-accent"][data-v="#D6336C"]');
  assert.strictEqual(await page.evaluate(() => document.documentElement.style.getPropertyValue('--accent').toUpperCase()), '#D6336C');
  await page.fill('#lk-accent', '#0b8f63'); assert.strictEqual(await page.evaluate(() => JSON.parse(localStorage.getItem('sd-prefs-v1')).accent), '#0B8F63');
  await page.click('[data-act="lk-size"][data-v="125"]');
  assert.strictEqual(await page.evaluate(() => document.documentElement.style.zoom), '1.25');
  assert.strictEqual(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1), true);
  await page.click('[data-act="lk-round"][data-v="sharp"]');
  assert.strictEqual(await page.evaluate(() => getComputedStyle(document.querySelector('.panel')).borderTopLeftRadius), '8px');
  await page.click('[data-act="lk-round"][data-v="round"]');
  assert.strictEqual(await page.evaluate(() => getComputedStyle(document.querySelector('.panel')).borderTopLeftRadius), '30px');
  await page.uncheck('#lk-motion'); assert.strictEqual(await root('data-motion'), 'off');
  assert.strictEqual(await page.evaluate(() => getComputedStyle(document.querySelector('.btn')).transitionDuration), '0s');
  await page.reload(); await page.waitForSelector('#view[data-vw]');
  assert.strictEqual(await root('data-motion'), 'off'); assert.strictEqual(await root('data-round'), 'round');
  await toSettings(page, 'look'); await page.click('[data-act="lk-reset"]');
  for (const a of ['data-motion', 'data-round']) assert.strictEqual(await root(a), null, a);
  assert.deepStrictEqual(await page.evaluate(() => [document.documentElement.style.zoom, document.documentElement.style.getPropertyValue('--accent')]), ['', '']);
  assert.deepStrictEqual(errors, []); await close();
});

test('"Coming up" shows as many days as chosen, from 1 to 30', async () => {
  const { page, close } = await open();
  const list = () => page.locator('[data-vw="overview"] .agenda').first().locator('li').count();
  const title = () => page.locator('[data-vw="overview"] .two h3').first().innerText();
  const items = await page.evaluate(() => { const t = today(), keep = []; state.events = []; state.tasks = []; [0, 2, 6, 13, 20, 29].forEach((n, i) => state.events.push({ id: 'e' + i, type: 'other', title: 'Item ' + n, course: '', date: addDays(t, n), endDate: '', time: '', score: null, max: 100, note: '' })); return 6; });
  assert.strictEqual(items, 6);
  const set = async n => { await toSettings(page, 'general'); await page.fill('#gn-range', String(n)); await page.evaluate(() => { location.hash = '#overview'; }); await page.waitForSelector('[data-vw="overview"] .glance'); };
  await page.evaluate(() => { location.hash = '#overview'; });
  await set(1); assert.strictEqual(await list(), 1); assert.strictEqual(await title(), 'Coming up, next 1 day');
  await set(3); assert.strictEqual(await list(), 2); assert.strictEqual(await title(), 'Coming up, next 3 days');
  await set(7); assert.strictEqual(await list(), 3);
  await set(14); assert.strictEqual(await list(), 4);
  await set(30); assert.strictEqual(await list(), 6);
  await toSettings(page, 'general'); await page.click('[data-act="gn-range"][data-v="7"]');
  assert.strictEqual(await page.inputValue('#gn-range'), '7');
  await page.reload(); await page.waitForSelector('#view[data-vw]');
  assert.strictEqual(await page.evaluate(() => PREFS.range), 7);
  await close();
});

test('calendar groups: make one on the calendar, give an item to it, see its colour, rename it, delete it', async () => {
  const { page, close, errors } = await open();
  await page.evaluate(() => { state.events = []; state.tasks = []; });
  await page.click('.side .nav-btn[data-view="calendar"]'); await page.waitForSelector('.grp-bar');
  assert.strictEqual(await page.locator('.grp-chip').count(), 0);
  await page.click('[data-act="grp-new"]');
  await page.click('#grp-form button[type="submit"]'); assert.strictEqual(await page.innerText('#g-err'), EN['cal.errGroupName']);
  await page.fill('#g-name', 'Medicine'); await page.click('#g-colors [data-v="#D6336C"]'); await page.click('#grp-form button[type="submit"]');
  assert.strictEqual(await page.locator('.grp-chip').innerText(), 'Medicine');
  assert.strictEqual(await page.evaluate(() => state.groups.length + state.groups[0].color), '1#D6336C');
  // an item in the group
  await page.click('.view-actions [data-act="new"]');
  await page.click('.type-btn[data-type="other"]'); await page.fill('#f-title', 'Take pills');
  assert.deepStrictEqual(await page.locator('#f-group option').allInnerTexts(), [EN['md.noGroup'], 'Medicine']);
  await page.selectOption('#f-group', { label: 'Medicine' }); await page.click('#item-form button[type="submit"]');
  assert.strictEqual(await page.evaluate(() => !!state.events[0].group), true);
  const chip = await page.evaluate(() => { const e = document.querySelector('.cal-grid .day.sel .ev, .cal-grid .ev'); return getComputedStyle(e).getPropertyValue('--c').trim() + '|' + document.querySelector('.dayp .pill').textContent; });
  assert.strictEqual(chip.toLowerCase(), '#d6336c|medicine');
  // it follows into the sync document, and survives the strict reader
  assert.strictEqual(await page.evaluate(() => Object.values(syncItems()).map(x => x.k).sort().join()), 'event,group');
  assert.strictEqual(await page.evaluate(() => normalize(JSON.parse(JSON.stringify(state))).events[0].group === state.groups[0].id), true);
  // rename, then delete: the item stays, without a group
  await page.click('[data-act="grp-edit"]'); await page.fill('#g-name', 'Pills'); await page.click('#grp-form button[type="submit"]');
  assert.strictEqual(await page.locator('.grp-chip').innerText(), 'Pills');
  await page.click('[data-act="grp-edit"]'); await page.click('#g-del'); await page.click('#g-del-yes');
  assert.strictEqual(await page.evaluate(() => state.groups.length + '|' + state.events.length + '|' + ('group' in state.events[0])), '0|1|false');
  assert.deepStrictEqual(errors, []); await close();
});

test('a group id that does not exist is dropped when the document is read, and groups are limited to forty', async () => {
  const { page, close } = await open();
  const r = await page.evaluate(() => {
    const g = []; for (let i = 0; i < 45; i++) g.push({ id: 'g' + i, name: 'G' + i, color: '#112233' });
    const n = normalize({ groups: g.concat([{ id: 'bad', name: '', color: 'x' }, { id: 'g1', name: 'dup', color: '#fff' }]), events: [{ id: 'a', type: 'other', title: 't', date: '2026-01-02', group: 'g1' }, { id: 'b', type: 'other', title: 't', date: '2026-01-02', group: 'nope' }] });
    return [n.groups.length, n.events[0].group, 'group' in n.events[1], normalize({ groups: [{ id: 'z', name: 'Z', color: 'red' }] }).groups[0].color];
  });
  assert.deepStrictEqual(r, [40, 'g1', false, '#7C8499']);
  await close();
});

test('on a computer the Reminders section says it belongs to the phone app', async () => {
  const { page, close } = await open();
  await toSettings(page, 'notify');
  assert.strictEqual(await page.innerText('#nt-note'), EN['nt.phoneOnly']);
  assert.strictEqual(await page.locator('#nt-on').count(), 0);
  await close();
});

test('phone reminders: ask once, plan the open items before their day at the chosen time, skip done ones, and replace the plan when something changes', async () => {
  const { page, close, errors } = await open({ pre: NOTIF, width: 390, height: 800 });
  await page.evaluate(() => {
    const t = today(); state.events = []; state.tasks = [];
    state.events.push({ id: 'ex1', type: 'exam', title: 'Maths', course: 'Maths', date: addDays(t, 5), endDate: '', time: '', score: null, max: 100, note: '' });
    state.events.push({ id: 'ex2', type: 'other', title: 'Old', course: '', date: addDays(t, -3), endDate: '', time: '', score: null, max: 100, note: '' });
    state.tasks.push({ id: 'tk1', title: 'Essay', course: '', due: addDays(t, 3), done: false, note: '' });
    state.tasks.push({ id: 'tk2', title: 'Done one', course: '', due: addDays(t, 3), done: true, note: '' });
  });
  await page.evaluate(() => { location.hash = '#settings'; }); await page.waitForSelector('#view[data-vw="settings"]');
  await page.click('[data-act="st-tab"][data-tab="notify"]');
  assert.strictEqual(await page.locator('#nt-note').count(), 0);
  await page.check('#nt-on'); await page.waitForTimeout(900);
  let n = await page.evaluate(() => window.__nt);
  assert.strictEqual(n.asked, 1);
  assert.strictEqual(await page.evaluate(() => PREFS.nOn), true);
  assert.deepStrictEqual(n.scheduled.map(x => x.body), ['Assignment due soon: Essay · Tomorrow', 'Your exam is coming up: Maths · Tomorrow']);
  assert.ok(n.scheduled.every(x => x.title === 'Study Desk'));
  const at = new Date(n.scheduled[0].at); assert.strictEqual(at.getHours() + ':' + String(at.getMinutes()).padStart(2, '0'), '9:00');
  // a different time and lead
  await page.selectOption('#nt-lead', '0'); await page.fill('#nt-time', '07:30'); await page.waitForTimeout(900);
  n = await page.evaluate(() => window.__nt);
  assert.ok(n.cancelled.length >= 2, 'the old plan was cleared first');
  const last = n.scheduled.slice(-2); assert.strictEqual(new Date(last[0].at).getHours(), 7); assert.match(last[0].body, /Today$/);
  // finishing an item removes its reminder
  await page.evaluate(() => { document.querySelector('.tabbar [data-view="todo"]').click(); });
  await page.waitForSelector('[data-vw="todo"] .bubble'); await page.locator('[data-vw="todo"] .task', { hasText: 'Essay' }).locator('.bubble').click(); await page.waitForTimeout(900);
  n = await page.evaluate(() => window.__nt);
  assert.strictEqual(n.pending.length, 1);
  // off: everything is cancelled
  await page.evaluate(() => { location.hash = '#settings'; }); await page.click('[data-act="st-tab"][data-tab="notify"]'); await page.uncheck('#nt-on'); await page.waitForTimeout(900);
  assert.strictEqual(await page.evaluate(() => window.__nt.pending.length), 0);
  assert.deepStrictEqual(errors, []); await close();
});

test('phone reminders: a refused permission switches them off and says why; the test reminder arrives in a few seconds', async () => {
  const { page, close } = await open({ pre: NOTIF + 'window.__nt.perm="denied";', width: 390, height: 800 });
  await page.evaluate(() => { location.hash = '#settings'; }); await page.click('[data-act="st-tab"][data-tab="notify"]');
  await page.click('#nt-on');
  assert.strictEqual(await page.innerText('#nt-msg'), EN['nt.denied']);
  assert.strictEqual(await page.isChecked('#nt-on'), false);
  await page.evaluate(() => { window.__nt.perm = 'granted'; });
  await page.click('[data-act="nt-test"]');
  assert.strictEqual(await page.innerText('#nt-msg'), EN['nt.testSent']);
  const t = await page.evaluate(() => window.__nt.scheduled.slice(-1)[0]);
  assert.strictEqual(t.body, EN['nt.testBody']);
  assert.ok(t.at - Date.now() < 5000 && t.at - Date.now() > 0);
  await close();
});

test('group items are announced with the group name, and the new screens fit a phone in all twenty languages', async () => {
  const { page, close } = await open({ pre: NOTIF, width: 360, height: 800 });
  const r = await page.evaluate(() => {
    const t = today(); state.groups = [{ id: 'g1', name: 'Birthdays', color: '#D6336C' }]; state.tasks = [];
    state.events = [{ id: 'b1', type: 'other', title: 'Ada', course: '', date: addDays(t, 2), endDate: '', time: '', score: null, max: 100, note: '', group: 'g1' }];
    PREFS.nLead = 1; return ntPlan(Date.now()).map(x => x.body);
  });
  assert.deepStrictEqual(r, ['Birthdays: Ada · Tomorrow']);
  const langs = JSON.parse(read('app/lang/languages.json')).map(l => l.code);
  for (const code of langs) {
    await page.evaluate(c => { localStorage.setItem('study-desk-lang-v1', JSON.stringify({ code: c })); }, code);
    await page.reload(); await page.waitForSelector('#view[data-vw]');
    for (const tab of ['look', 'general', 'notify']) {
      await page.evaluate(() => { location.hash = '#settings'; }); await page.waitForSelector('#view[data-vw="settings"]');
      await page.click('[data-act="st-tab"][data-tab="' + tab + '"]');
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1), code + ' ' + tab + ' fits');
    }
    await page.evaluate(() => { location.hash = '#calendar'; }); await page.waitForSelector('.grp-bar');
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1), code + ' calendar fits');
  }
  await close();
});
