'use strict';
// Opens the built interface (dist/) in a real Chrome and uses it like a person would.
//   BASE=http://127.0.0.1:8123/ SHOTS=shots node smoke.cjs
const { chromium } = require('playwright-core');
const fs = require('node:fs');

const BASE = process.env.BASE || 'http://127.0.0.1:8123/';
const SHOTS = process.env.SHOTS || '';
const KEY = 'study-desk-v1';
const failures = [];
const check = (name, ok, extra = '') => {
  console.log((ok ? 'ok   ' : 'FAIL ') + name + (ok ? '' : ' ' + extra));
  if (!ok) failures.push(name);
};

// What the classic page saves, including shortcuts and a group the new page does not edit yet.
const today = new Date();
const ymd = d => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
const plus = n => { const d = new Date(today); d.setDate(d.getDate() + n); return ymd(d); };
const SEED = {
  v: 1,
  events: [{ id: 'e1', type: 'exam', title: 'Calculus midterm', course: 'Calculus II', date: plus(5), endDate: '', time: '10:00', score: null, max: 100, note: '', group: 'g1' }],
  tasks: [{ id: 't1', title: 'Physics lab report', course: 'Physics', due: plus(2), done: false, note: '' }],
  links: [{ id: 'l1', name: 'Gmail', url: 'https://mail.google.com/' }],
  groups: [{ id: 'g1', name: 'Medicine', color: '#D6336C' }],
};

// a frozen page must fail the run, not leave it hanging
setTimeout(() => { console.log('FAIL watchdog: the test stopped making progress'); process.exit(1); }, 6 * 60 * 1000).unref();

// not page.waitForFunction: it needs eval inside the page, which the page's own security policy forbids
async function until(page, fn, arg) {
  for (let i = 0; i < 100; i++) {
    if (await page.evaluate(fn, arg)) return;
    await page.waitForTimeout(100);
  }
  throw new Error('timed out waiting for ' + fn);
}

(async () => {
  const browser = await chromium.launch(process.env.PW_CHANNEL === 'none' ? {} : { channel: 'chrome' });
  const ctx = await browser.newContext({ locale: 'en-US', viewport: { width: 1280, height: 800 } });
  const page = await ctx.newPage();
  const problems = [];
  page.on('pageerror', e => problems.push('pageerror: ' + e.message));
  page.on('console', m => { if (m.type() === 'error') problems.push('console: ' + m.text()); });
  const saved = () => page.evaluate(k => JSON.parse(localStorage.getItem(k) || 'null'), KEY);
  const go = name => page.getByRole('button', { name, exact: true }).first().click();
  const shot = async name => { if (SHOTS) { fs.mkdirSync(SHOTS, { recursive: true }); await page.screenshot({ path: `${SHOTS}/${name}.png` }); } };

  // 1. a first visit with nothing saved: opens, empty, and writes nothing by itself
  await page.goto(BASE);
  await page.locator('.side').waitFor({ timeout: 20000 });
  check('opens and shows the side menu', await page.locator('.nav-btn').count() === 10);
  check('opening the page writes no planner document', (await saved()) === null);
  check('English by default for an English browser', (await page.evaluate(() => document.documentElement.lang)) === 'en');

  // 2. open with the classic page's document
  await page.evaluate(([k, v]) => localStorage.setItem(k, JSON.stringify(v)), [KEY, SEED]);
  await page.reload();
  await page.locator('.side').waitFor();
  check('Overview shows the saved task', await page.getByText('Physics lab report').count() > 0);
  check('Overview shows the saved shortcut', await page.getByText('Gmail').count() > 0);
  await shot('overview');

  // 3. every screen opens with a heading
  for (const n of ['Calendar', 'To-Do', 'Grades', 'Settings', 'Overview']) {
    await go(n);
    check(`${n} opens`, await page.locator('h1').first().isVisible());
  }

  // 4. To-Do: add, complete, delete; saved in the classic page's shape
  await go('To-Do');
  await page.getByLabel('Title', { exact: true }).fill('Read chapter 4');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  check('a new assignment appears', await page.getByText('Read chapter 4').count() > 0);
  let doc = await saved();
  check('it is saved as a task', doc.tasks.length === 2 && doc.tasks.some(t => t.title === 'Read chapter 4' && t.done === false));
  check('shortcuts and groups are kept when saving', doc.links.length === 1 && doc.groups.length === 1 && doc.events[0].group === 'g1');
  check('the saved document keeps the classic shape', doc.v === 1 && ['events', 'tasks', 'links', 'groups'].every(k => Array.isArray(doc[k])));
  await page.getByRole('button', { name: 'Mark Read chapter 4 as done' }).click();
  doc = await saved();
  check('completing saves done', doc.tasks.find(t => t.title === 'Read chapter 4').done === true);
  await page.getByLabel('Title', { exact: true }).fill('   ');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  check('an empty title is refused with a message', await page.getByText('Enter a title.').count() > 0);
  check('and nothing was added', (await saved()).tasks.length === 2);
  await page.getByRole('button', { name: 'Delete Read chapter 4' }).click();
  await page.getByRole('button', { name: 'Yes', exact: true }).click();
  check('delete asks first and then removes', (await saved()).tasks.length === 1);
  await shot('todo');

  // 5. Calendar: month grid, add an exam with a score
  await go('Calendar');
  const cells = await page.locator('.cal-grid .cell').count();
  check('calendar grid is whole weeks', cells >= 28 && cells % 7 === 0, String(cells));
  await page.getByLabel('Title', { exact: true }).fill('Quiz 1');
  await page.getByLabel('Course', { exact: true }).fill('Physics');
  await page.getByLabel('Score', { exact: true }).fill('41');
  await page.getByLabel('Out of', { exact: true }).fill('50');
  await page.getByRole('button', { name: 'Add', exact: true }).first().click();
  doc = await saved();
  const quiz = doc.events.find(e => e.title === 'Quiz 1');
  check('an exam with a score is saved', !!quiz && quiz.type === 'exam' && quiz.score === 41 && quiz.max === 50 && quiz.date === ymd(today), JSON.stringify(quiz));
  await page.getByLabel('Title', { exact: true }).fill('Bad');
  await page.getByLabel('Score', { exact: true }).fill('abc');
  await page.getByRole('button', { name: 'Add', exact: true }).first().click();
  check('a bad score is refused', await page.getByText('The score must be a number.').count() > 0 && (await saved()).events.length === 2);
  await shot('calendar');

  // 6. Grades: the average, and adding a score to an exam that has none
  await go('Grades');
  check('average of the graded exam', (await page.locator('.glance').textContent()).includes('82%'));
  await page.locator('.g-row', { hasText: 'Calculus midterm' }).locator('input.score-in').fill('90');
  await page.locator('.g-row', { hasText: 'Calculus midterm' }).getByRole('button', { name: 'Add score' }).click();
  check('a score added from Grades is saved', (await saved()).events.find(e => e.id === 'e1').score === 90);
  check('overall average follows', (await page.locator('.glance').textContent()).includes('86%'));
  await shot('grades');

  // 6b. Editing an item, from To-Do and from Grades
  await go('To-Do');
  await page.locator('li', { hasText: 'Physics lab report' }).getByRole('button', { name: 'Edit', exact: true }).click();
  const ep = page.locator('#edit-panel');
  await ep.getByLabel('Title', { exact: true }).fill('Physics lab report 2');
  await ep.getByRole('button', { name: 'Save', exact: true }).click();
  doc = await saved();
  check('editing a task keeps its id and state', doc.tasks.length === 1 && doc.tasks[0].id === 't1' && doc.tasks[0].title === 'Physics lab report 2' && doc.tasks[0].done === false, JSON.stringify(doc.tasks));
  check('the edit panel closes after saving', await page.locator('#edit-panel').count() === 0);
  await page.locator('li', { hasText: 'Physics lab report 2' }).getByRole('button', { name: 'Edit', exact: true }).click();
  await page.locator('#edit-panel').getByLabel('Title', { exact: true }).fill('');
  await page.locator('#edit-panel').getByRole('button', { name: 'Save', exact: true }).click();
  check('an empty title is refused when editing', await page.getByText('Enter a title.').count() > 0 && (await saved()).tasks[0].title === 'Physics lab report 2');
  await page.locator('#edit-panel').getByRole('button', { name: 'Cancel', exact: true }).click();
  await go('Grades');
  await page.locator('.g-row', { hasText: 'Calculus midterm' }).getByRole('button', { name: 'Edit', exact: true }).click();
  await page.locator('#edit-panel').getByLabel('Title', { exact: true }).fill('Calculus final');
  await page.locator('#edit-panel').getByRole('button', { name: 'Save', exact: true }).click();
  const e1 = (await saved()).events.find(e => e.id === 'e1');
  check('editing an exam keeps its score and group', e1.title === 'Calculus final' && e1.score === 90 && e1.group === 'g1', JSON.stringify(e1));

  // 6c. Groups: create, put an item in it, delete it again
  await go('Calendar');
  const gcard = page.locator('section.card', { has: page.getByRole('heading', { name: 'Groups', exact: true }) });
  await gcard.getByLabel('Group name', { exact: true }).fill('Birthdays');
  await gcard.getByRole('button', { name: 'Add', exact: true }).click();
  doc = await saved();
  const bd = doc.groups.find(g => g.name === 'Birthdays');
  check('a group is created and the old one kept', !!bd && doc.groups.length === 2 && doc.groups.some(g => g.id === 'g1'), JSON.stringify(doc.groups));
  await page.getByLabel('Title', { exact: true }).fill('Mum birthday');
  await page.locator('.form-grid select').selectOption({ label: 'Birthdays' });
  await page.getByRole('button', { name: 'Add', exact: true }).first().click();
  check('an item can be put in a group', (await saved()).events.some(e => e.title === 'Mum birthday' && e.group === bd.id));
  await shot('calendar-groups');
  await gcard.getByRole('button', { name: 'Delete Birthdays', exact: true }).click();
  await gcard.getByRole('button', { name: 'Yes', exact: true }).click();
  doc = await saved();
  check('deleting a group keeps its items', doc.groups.length === 1 && doc.events.some(e => e.title === 'Mum birthday' && !e.group), JSON.stringify(doc.events.map(e => e.group)));

  // 6d. Shortcuts: add, a bad address, move, remove
  await go('Shortcuts');
  check('the shortcuts screen lists the saved one', await page.getByText('Gmail').count() > 0);
  await page.getByRole('button', { name: '+ Add shortcut', exact: true }).click();
  await page.getByLabel('Web address', { exact: true }).fill('not a web address');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  check('a bad address is refused', await page.getByText('Enter a valid web address', { exact: false }).count() > 0 && (await saved()).links.length === 1);
  await page.getByLabel('Web address', { exact: true }).fill('Drive.Google.com');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  doc = await saved();
  check('a shortcut is saved with https and a default name', doc.links.length === 2 && doc.links[1].url === 'https://drive.google.com/' && doc.links[1].name.length > 0, JSON.stringify(doc.links));
  check('the side menu lists the shortcuts, each with its address', await page.locator('.side .quick .lk').count() === 2 && await page.locator('.side .quick .lk').nth(1).getAttribute('href') === 'https://drive.google.com/');
  await shot('shortcuts');
  await page.getByRole('button', { name: 'Remove shortcuts', exact: true }).click();
  await page.getByRole('button', { name: 'Move Gmail later', exact: true }).click();
  check('a shortcut can be moved', (await saved()).links[0].url === 'https://drive.google.com/' && (await saved()).links[1].id === 'l1');
  await page.getByRole('button', { name: 'Remove Gmail', exact: true }).click();
  check('a shortcut can be removed', (await saved()).links.length === 1);

  // 7. Settings, the theme button and persistence after a reload
  await go('Settings');
  await page.getByRole('button', { name: 'Notifications', exact: true }).click();
  check('Notifications tab says reminders need the phone app', await page.getByText('Reminders work in the Study Desk phone and computer apps', { exact: false }).count() > 0);
  await page.getByRole('button', { name: 'Performance', exact: true }).click();
  check('Performance tab opens', await page.getByRole('heading', { name: 'Performance', exact: true }).count() > 0);
  await page.getByRole('button', { name: 'General', exact: true }).click();
  check('General tab has the storage and files cards', await page.getByRole('heading', { name: 'Storage', exact: true }).count() > 0 && await page.getByRole('heading', { name: 'Study Desk files', exact: true }).count() > 0);
  await page.locator('.theme-btn').click();
  check('theme button switches to light', (await page.evaluate(() => document.documentElement.getAttribute('data-theme'))) === 'light');
  await page.locator('.theme-btn').click();
  check('then to dark', (await page.evaluate(() => document.documentElement.getAttribute('data-theme'))) === 'dark');
  await shot('settings-dark');
  await page.reload();
  await page.locator('.side').waitFor();
  check('the theme survives a reload', (await page.evaluate(() => document.documentElement.getAttribute('data-theme'))) === 'dark');
  await go('To-Do');
  check('the planner survives a reload', await page.getByText('Physics lab report').count() > 0);

  // 8. language: Turkish, and a right-to-left one
  await go('Settings');
  await page.getByRole('button', { name: 'General', exact: true }).click();
  await page.locator('select').selectOption('tr');
  check('Turkish menu', await page.getByRole('button', { name: 'Yapılacaklar' }).count() > 0);
  await page.locator('select').selectOption('ar');
  check('Arabic switches to right-to-left', (await page.evaluate(() => document.documentElement.getAttribute('dir'))) === 'rtl');
  await page.locator('select').selectOption('en');

  // 8b. the example banner: shown for examples only, and removing them leaves the user's own items
  const withSample = await saved();
  withSample.tasks.push({ id: 'ts', title: 'Example task', course: '', due: plus(1), done: false, note: '', sample: true });
  await page.evaluate(([k, v]) => localStorage.setItem(k, JSON.stringify(v)), [KEY, withSample]);
  await page.reload();
  await page.locator('.side').waitFor();
  await go('Overview');
  check('the example banner shows', await page.getByText('These are example entries', { exact: false }).count() > 0);
  await page.getByRole('button', { name: 'Remove examples', exact: true }).click();
  doc = await saved();
  check('removing examples keeps the user items', !doc.tasks.some(t => t.id === 'ts') && doc.tasks.some(t => t.id === 't1'), JSON.stringify(doc.tasks.map(t => t.id)));
  check('and the banner goes away', await page.getByText('These are example entries', { exact: false }).count() === 0);

  // 9. a phone
  await page.setViewportSize({ width: 390, height: 844 });
  await go('Overview');
  check('phone: no sideways scrolling', await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1));
  await shot('phone-overview');

  // 10. inside the computer program: a stand-in for window.studyDesk.settings, as Electron and Tauri give it
  const prog = await browser.newContext({ locale: 'en-US', viewport: { width: 1280, height: 800 } });
  await prog.addInitScript(() => {
    const items = [
      { id: 'ai-model:small', group: 'ai', title: 'Small model', bytes: 2147483648, removable: true },
      { id: 'voice-engine', group: 'voice', title: 'Voice engine (shared)', bytes: 52428800, removable: false },
    ];
    window.__removed = [];
    window.__opened = [];
    window.studyDesk = { settings: {
      storage: async () => ({ items: items.filter(i => !window.__removed.includes(i.id)), usedBytes: items.filter(i => !window.__removed.includes(i.id)).reduce((n, i) => n + i.bytes, 0), freeBytes: 53687091200, diskBytes: 107374182400 }),
      removeStorage: async a => { window.__removed.push(a.id); return { removed: a.id }; },
      meters: async () => ({ at: 1, ram: { totalBytes: 17179869184, usedBytes: 8589934592, pct: 50 }, cpu: { pct: 12, cores: 8 }, gpu: { available: false, reason: 'mac', name: 'Test GPU', pct: null, vramUsedBytes: null, vramTotalBytes: null }, app: { ramBytes: 209715200, cpuPct: 3 } }),
      filesInfo: async () => ({ version: '1.2.1', platform: 'win32', arch: 'x64', totalRamBytes: 17179869184, cores: 8, gpuName: '', versions: {}, folders: [
        { id: 'program', title: 'Program', path: 'C:\\Study Desk', bytes: 104857600 }, { id: 'data', title: 'Your data', path: 'C:\\Users\\a\\data', bytes: 1048576 },
        { id: 'ai', title: 'AI', path: 'C:\\ai', bytes: 0 }, { id: 'voice', title: 'Voice', path: 'C:\\voice', bytes: 0 }] }),
      openFolder: async a => { window.__opened.push(a.id); return { opened: a.id }; },
    } };
  });
  const pp = await prog.newPage();
  const pprob = [];
  pp.on('pageerror', e => pprob.push('pageerror: ' + e.message));
  pp.on('console', m => { if (m.type() === 'error') pprob.push('console: ' + m.text()); });
  await pp.goto(BASE);
  await pp.locator('.side').waitFor({ timeout: 20000 });
  await pp.getByRole('button', { name: 'Settings', exact: true }).first().click();
  await pp.getByRole('button', { name: 'General', exact: true }).click();
  await pp.getByText('Study Desk uses 2 GB', { exact: false }).waitFor({ timeout: 10000 });
  check('Storage shows the total and the free space', await pp.getByText('50 GB is free', { exact: false }).count() > 0);
  check('Storage lists a model and a shared item', await pp.getByText('Small model').count() > 0 && await pp.getByText('Shared by all voices').count() > 0);
  await pp.getByRole('button', { name: 'Remove Small model', exact: true }).click();
  check('removing asks first', await pp.getByText('Remove Small model? This frees 2 GB.').count() > 0 && (await pp.evaluate(() => window.__removed.length)) === 0);
  await pp.getByRole('button', { name: 'Yes, remove', exact: true }).click();
  await pp.getByText('Small model').waitFor({ state: 'detached', timeout: 10000 });
  check('the program is asked to remove it, then the list refreshes', (await pp.evaluate(() => window.__removed)).join() === 'ai-model:small' && await pp.getByText('Small model').count() === 0);
  await pp.getByLabel('Limit in GB', { exact: true }).fill('abc');
  await pp.getByRole('button', { name: 'Save limit', exact: true }).click();
  check('a bad download limit is refused', await pp.getByText('Type a number of GB', { exact: false }).count() > 0);
  await pp.getByLabel('Limit in GB', { exact: true }).fill('20');
  await pp.getByRole('button', { name: 'Save limit', exact: true }).click();
  check('a download limit is saved like the classic page', (await pp.evaluate(() => JSON.parse(localStorage.getItem('study-desk-storage-v1')))).limitGb === 20);
  check('Files shows the version, system and folders', await pp.getByText('Windows · x64 · 16 GB RAM · 8 CPU').count() > 0 && await pp.getByText('C:\\Study Desk').count() > 0);
  await pp.getByRole('button', { name: 'Open the Program folder', exact: true }).click();
  check('a folder is opened by name', (await pp.evaluate(() => window.__opened)).join() === 'program');
  await pp.getByRole('button', { name: 'Performance', exact: true }).click();
  await pp.getByText('Memory (RAM)').waitFor({ timeout: 10000 });
  check('Performance shows the readings', await pp.getByText('8 GB of 16 GB').count() > 0 && await pp.getByText('Mac does not let apps read graphics usage.', { exact: false }).count() > 0 && await pp.getByRole('progressbar').count() === 2);
  check('and no note that the program is needed', await pp.getByText('Live meters are available in the Windows and Mac app.').count() === 0);
  if (SHOTS) await pp.screenshot({ path: `${SHOTS}/program-performance.png` });
  check('the program view has no console errors', pprob.length === 0, pprob.join(' | '));
  await prog.close();

  // 11. on the phone: a stand-in for Capacitor's LocalNotifications plugin
  const ph = await browser.newContext({ locale: 'en-US', viewport: { width: 390, height: 844 } });
  await ph.addInitScript(([key, doc]) => {
    if (!localStorage.getItem(key)) localStorage.setItem(key, JSON.stringify(doc));
    window.__scheduled = [];
    window.__cancelled = [];
    window.Capacitor = { Plugins: { LocalNotifications: {
      checkPermissions: async () => ({ display: 'granted' }),
      requestPermissions: async () => ({ display: 'granted' }),
      getPending: async () => ({ notifications: window.__scheduled.map(n => ({ id: n.id })) }),
      cancel: async a => { window.__cancelled.push(...a.notifications.map(n => n.id)); window.__scheduled = window.__scheduled.filter(n => !window.__cancelled.includes(n.id)); },
      schedule: async a => { window.__scheduled.push(...a.notifications); return { notifications: [] }; },
    } } };
  }, [KEY, SEED]);
  const pph = await ph.newPage();
  const phprob = [];
  pph.on('pageerror', e => phprob.push('pageerror: ' + e.message));
  pph.on('console', m => { if (m.type() === 'error') phprob.push('console: ' + m.text()); });
  await pph.goto(BASE);
  await pph.locator('.side').waitFor({ timeout: 20000 });
  await pph.getByRole('button', { name: 'Settings', exact: true }).first().click();
  await pph.getByRole('button', { name: 'Notifications', exact: true }).click();
  check('the phone shows the reminder controls, not the note', await pph.getByRole('switch', { name: 'Remind me about upcoming items' }).count() === 1 && await pph.getByText('Reminders work in the Study Desk phone and computer apps').count() === 0);
  check('nothing is scheduled while reminders are off', (await pph.evaluate(() => window.__scheduled.length)) === 0);
  await pph.getByRole('switch', { name: 'Remind me about upcoming items' }).check();
  await until(pph, () => window.__scheduled.length > 0);
  const sched = await pph.evaluate(() => window.__scheduled);
  check('turning reminders on schedules the open items', sched.some(n => n.body.includes('Physics lab report')) && sched.some(n => n.body.includes('Medicine: Calculus midterm')), JSON.stringify(sched.map(n => n.body)));
  check('each reminder has an id, a title and a time', sched.every(n => Number.isInteger(n.id) && n.title === 'Study Desk' && /^\d{4}-\d\d-\d\dT/.test(n.schedule.at)));
  check('the setting is saved like the classic page', (await pph.evaluate(() => JSON.parse(localStorage.getItem('sd-prefs-v1')))).nOn === true);
  await pph.getByLabel('When', { exact: true }).selectOption('0');
  await until(pph, () => window.__cancelled.length > 0);
  await pph.waitForTimeout(900);
  check('changing the lead time replaces the old reminders', (await pph.evaluate(() => window.__scheduled)).every(n => /(Today|in \d+ days?|Tomorrow)$/.test(n.body)) && (await pph.evaluate(() => window.__scheduled.length)) > 0);
  await pph.getByRole('button', { name: 'Send a test reminder', exact: true }).click();
  await pph.getByText('Test reminder on its way.').waitFor({ timeout: 10000 });
  await pph.getByRole('switch', { name: 'Remind me about upcoming items' }).uncheck();
  await until(pph, () => window.__scheduled.length === 0);
  check('turning reminders off clears them', true);
  check('the phone view has no console errors', phprob.length === 0, phprob.join(' | '));
  // the floating glass bar, and the interface size on a phone
  await until(pph, () => {
    const s = document.querySelector('.side'), f = document.querySelector('#sd-lens');
    return !!f && +f.getAttribute('width') === s.offsetWidth && +f.getAttribute('height') === s.offsetHeight;
  });
  check('the glass lens is the size of the bottom bar', await pph.evaluate(() => getComputedStyle(document.querySelector('.side')).backdropFilter.includes('sd-lens')));
  await pph.getByRole('button', { name: 'Appearance', exact: true }).click();
  await pph.getByRole('button', { name: '125%', exact: true }).click();
  await until(pph, () => document.documentElement.style.zoom === '1.25');
  check('a larger interface size applies on a phone, without sideways scrolling', await pph.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth));
  await pph.getByRole('button', { name: '100%', exact: true }).click();

  await ph.close();

  // 12. sync: a stand-in PC program (window.studyDesk.sync) and a stand-in phone (Capacitor's native HTTP) talking through node,
  //     with the same sealed messages the real program and the relay use (desktop/sync/crypto.js)
  const sc = require('../desktop/sync/crypto.js');
  const pcCtx = await browser.newContext({ locale: 'en-US', viewport: { width: 1280, height: 800 } });
  await pcCtx.addInitScript(([key, doc]) => {
    if (!localStorage.getItem(key)) localStorage.setItem(key, JSON.stringify(doc));
    if (!localStorage.getItem(key + ':ai')) localStorage.setItem(key + ':ai', JSON.stringify({ courses: [{ id: 'c1', topic: 'Synced course', level: 'beginner', language: 'English', createdAt: '2026-12-01',
      outline: { title: 'Synced course', summary: 's', lessons: [{ title: 'One', goal: 'g' }, { title: 'Two', goal: 'g' }, { title: 'Three', goal: 'g' }] }, lessons: [null, null, null], exam: null }] }));
    window.__published = [];
    window.__started = null;
    window.studyDesk = { sync: {
      start: async a => { window.__started = a; return { port: 47821, addresses: ['192.168.1.20'] }; },
      stop: async () => {}, forget: async () => { window.__forgot = true; }, status: async () => ({}),
      publish: async a => { window.__published.push(a.rev); },
      onRequest: cb => { window.__req = cb; return () => {}; },
      onStatus: cb => { window.__status = cb; return () => {}; },
    } };
  }, [KEY, SEED]);
  const pcPage = await pcCtx.newPage();
  const pcprob = [];
  pcPage.on('pageerror', e => pcprob.push('pageerror: ' + e.message));
  pcPage.on('console', m => { if (m.type() === 'error') pcprob.push('console: ' + m.text()); });
  await pcPage.goto(BASE);
  await pcPage.locator('.side').waitFor({ timeout: 20000 });
  await pcPage.getByRole('button', { name: 'Sync', exact: true }).click();
  await pcPage.getByRole('button', { name: 'Show QR code', exact: true }).click();
  await pcPage.locator('.qr svg').waitFor({ timeout: 10000 });
  const code = (await pcPage.locator('.code').innerText()).trim();
  check('the PC shows a pairing code and a QR picture', code.startsWith('SDSYNC1.') && await pcPage.locator('.qr svg').count() === 1);
  const started = await pcPage.evaluate(() => window.__started);
  check('the program is told to start with the mode and a device id', started.mode === 'wifi' && /^[0-9a-f]{16}$/.test(started.deviceId) && started.secretB64.length > 40);
  await until(pcPage, () => window.__published.length > 0);
  const pairing = JSON.parse(Buffer.from(code.slice(8), 'base64url').toString());
  check('the code carries the address the program reported', pairing.p === 47821 && pairing.a.join() === '192.168.1.20' && pairing.m === 'wifi');
  const keys = sc.deriveKeys(Buffer.from(pairing.s, 'base64url'));

  const pone = await browser.newContext({ locale: 'en-US', viewport: { width: 390, height: 844 } });
  await pone.addInitScript(([key, due]) => {
    if (!localStorage.getItem(key)) localStorage.setItem(key, JSON.stringify({ v: 1, events: [], tasks: [{ id: 't9', title: 'Phone only task', course: '', due, done: false, note: '' }], links: [], groups: [] }));
    window.Capacitor = { isNativePlatform: () => true, Plugins: { CapacitorHttp: { request: o => window.__http(o) } } };
  }, [KEY, plus(3)]);
  await pone.exposeFunction('__http', async o => {
    if (o.url !== 'http://192.168.1.20:47821/v1/x') throw new Error('no route to ' + o.url);
    const msg = sc.open(keys, o.data);
    let reply;
    if (msg.op === 'hello') reply = { ok: true, nonce: msg.nonce };
    else if (msg.op === 'peek') reply = { ok: true, rev: (await pcPage.evaluate(() => window.__published.at(-1))) };
    else if (msg.op === 'sync') { const r = await pcPage.evaluate(m => window.__req(m), { op: 'sync', rev: msg.rev, doc: msg.doc }); reply = { ok: true, ...r }; }
    else throw new Error('unknown op');
    return { status: 200, data: sc.seal(keys, reply) };
  });
  const phone = await pone.newPage();
  const pnprob = [];
  const phoneLog = [];
  phone.on('console', m => phoneLog.push(m.type() + ': ' + m.text()));
  phone.on('pageerror', e => pnprob.push('pageerror: ' + e.message));
  phone.on('console', m => { if (m.type() === 'error') pnprob.push('console: ' + m.text()); });
  await phone.goto(BASE);
  await phone.locator('.side').waitFor({ timeout: 20000 });
  await phone.getByRole('button', { name: 'Sync', exact: true }).click();
  await phone.getByRole('button', { name: 'Connect', exact: true }).waitFor();
  await phone.getByLabel('Pairing code', { exact: true }).fill('SDSYNC1.nonsense');
  await phone.getByRole('button', { name: 'Connect', exact: true }).click();
  await phone.getByText('That is not a Study Desk pairing code.', { exact: false }).waitFor();
  check('a wrong code is refused with a message', true);
  await phone.getByLabel('Pairing code', { exact: true }).fill(code);
  await phone.getByRole('button', { name: 'Connect', exact: true }).click();
  try { await phone.getByText(/^Synced \d\d:\d\d$/).waitFor({ timeout: 30000 }); } catch (e) {
    console.log('phone dialog: ' + (await phone.locator('.modal').innerText()).replace(/\n+/g, ' | '));
    console.log('phone log: ' + phoneLog.join(' | '));
    console.log('phone saved conn: ' + (await phone.evaluate(() => localStorage.getItem('sd-sync-conn'))));
    throw e;
  }
  check('the phone connects and reports a sync time', true);
  await phone.getByRole('button', { name: 'Close', exact: true }).click();
  check('the phone got the PC task', await phone.getByText('Physics lab report').count() > 0);
  check('the phone got the PC AI course', await phone.evaluate(k => (JSON.parse(localStorage.getItem(k + ':ai') || '{}').courses || []).some(c => c.id === 'c1'), KEY));
  const savedConn = await phone.evaluate(() => JSON.parse(localStorage.getItem('sd-sync-conn')));
  check('the phone remembers the connection and the PC address', savedConn.role === 'phone' && savedConn.last === '192.168.1.20:47821');
  await pcPage.getByRole('button', { name: 'Close', exact: true }).click();
  await pcPage.getByRole('button', { name: 'To-Do', exact: true }).click();
  await pcPage.getByText('Phone only task').waitFor({ timeout: 10000 });
  check('the PC got the phone task', true);
  const pcSaved = await pcPage.evaluate(k => JSON.parse(localStorage.getItem(k)), KEY);
  check('both devices hold both tasks', pcSaved.tasks.length === 2 && pcSaved.links.length === 1 && pcSaved.groups.length === 1);

  await pcPage.getByLabel('Title', { exact: true }).fill('Added on the PC');
  await pcPage.getByRole('button', { name: 'Add', exact: true }).click();
  await until(pcPage, n => window.__published.length > n, 1);
  await phone.getByRole('button', { name: 'Sync', exact: true }).click();
  await phone.getByRole('button', { name: 'Sync now', exact: true }).click();
  await phone.getByRole('button', { name: 'Close', exact: true }).click();
  await phone.getByRole('button', { name: 'To-Do', exact: true }).click();
  await phone.getByText('Added on the PC').waitFor({ timeout: 15000 });
  check('a change on the PC reaches the phone', true);
  await phone.getByLabel('Title', { exact: true }).fill('Added on the phone');
  await phone.getByRole('button', { name: 'Add', exact: true }).click();
  await pcPage.getByText('Added on the phone').waitFor({ timeout: 20000 });
  check('a change on the phone reaches the PC', true);
  await phone.getByRole('button', { name: 'Delete Phone only task' }).click();
  await phone.getByRole('button', { name: 'Yes', exact: true }).click();
  await pcPage.getByText('Phone only task').waitFor({ state: 'detached', timeout: 20000 });
  check('a deletion on the phone reaches the PC', true);

  await phone.getByRole('button', { name: 'Sync', exact: true }).click();
  await phone.getByRole('button', { name: 'Stop syncing', exact: true }).first().click();
  await phone.getByRole('button', { name: 'Stop syncing', exact: true }).last().click();
  await phone.getByRole('button', { name: 'Connect', exact: true }).waitFor();
  check('stopping forgets the connection on the phone', (await phone.evaluate(() => localStorage.getItem('sd-sync-conn'))) === null);
  await pcPage.getByRole('button', { name: 'Sync', exact: true }).click();
  await pcPage.getByRole('button', { name: 'Stop syncing', exact: true }).first().click();
  await pcPage.getByRole('button', { name: 'Stop syncing', exact: true }).last().click();
  await pcPage.getByRole('button', { name: 'Show QR code', exact: true }).waitFor();
  check('stopping on the PC tells the program to forget', await pcPage.evaluate(() => window.__forgot === true));
  check('the PC and phone views have no console errors', pcprob.length === 0 && pnprob.length === 0, pcprob.concat(pnprob).join(' | '));
  await pone.close();
  await pcCtx.close();

  // 13. AI Tutor with a stand-in Gemini: key form, course, lesson + quiz, chat, final exam, save to Grades
  {
    const aiCtx = await browser.newContext({ locale: 'en-US', viewport: { width: 1280, height: 900 } });
    const ai = await aiCtx.newPage();
    const aiprob = [];
    ai.on('pageerror', e => aiprob.push('pageerror: ' + e.message));
    ai.on('console', m => { if (m.type() === 'error') aiprob.push('console: ' + m.text()); });
    const q = (n, w) => `Q: Question ${n}?\nA) one\nB) two\nC) three\nD) four\nANSWER: B\nWHY: Because two ${w}.`;
    const lesson = '## Idea\nA short idea.\nTIP: Draw it.\n\n## More\nSecond part.\nKEY: First point\nKEY: Second point\nEXAMPLE: A worked one\nSTEP: do this\n' + [1, 2, 3, 4].map(n => q(n, 'fits')).join('\n');
    const exam = [1, 2, 3, 4, 5, 6].map(n => q(n, 'fits') + `\nLESSON: ${(n % 3) + 1}`).join('\n');
    const seen = [];
    // a stand-in for the desktop program's voice part: one installed voice pack, one to download, sound is a short silence
    await aiCtx.addInitScript(() => {
      const wav = () => {
        const n = 800, b = new ArrayBuffer(44 + n * 2), v = new DataView(b);
        const str = (o, t) => { for (let i = 0; i < t.length; i++) v.setUint8(o + i, t.charCodeAt(i)); };
        str(0, 'RIFF'); v.setUint32(4, 36 + n * 2, true); str(8, 'WAVEfmt '); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
        v.setUint32(24, 8000, true); v.setUint32(28, 16000, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true); str(36, 'data'); v.setUint32(40, n * 2, true);
        return b;
      };
      const pack = (id, title, installed) => ({ id, title, installed, languages: ['en'], sizeBytes: 5e6, blurb: 'A test voice.', voices: [{ id: 'v1', name: 'Ann' }] });
      window.__spoke = []; window.__installed = [];
      window.studyDesk = { voice: {
        speak: a => { window.__spoke.push(a); return Promise.resolve({ wav: new Uint8Array(wav()), cached: false }); },
        cancelSpeak: () => Promise.resolve(),
        status: () => Promise.resolve({ available: true, engine: { installed: true, sizeBytes: 0 }, packs: [pack('p1', 'Test voice', true), pack('p2', 'Other voice', window.__installed.includes('p2'))], studio: { found: false, voices: [] } }),
        install: a => { window.__installed.push(a.packId); return Promise.resolve(); },
        remove: () => Promise.resolve(), cancel: () => Promise.resolve(), onProgress: () => () => {},
      } };
    });
    await aiCtx.route('https://generativelanguage.googleapis.com/**', async route => {
      const body = JSON.parse(route.request().postData() || '{}');
      const sys = (body.systemInstruction && body.systemInstruction.parts[0].text) || '';
      seen.push(route.request().headers()['x-goog-api-key']);
      let text = 'Two because it is the middle one.';
      if (/Say OK|single word OK/.test(sys)) text = 'OK';
      else if (/course outline/.test(sys)) text = 'TITLE: Fractions made easy\nSUMMARY: A small course.\nLESSON: Parts of a whole | Understand parts\nLESSON: Adding | Add fractions\nLESSON: Comparing | Compare sizes';
      else if (/Write lesson/.test(sys)) text = lesson;
      else if (/final exam/.test(sys)) text = exam;
      else if (/speaking out loud/.test(sys)) text = /JustSaid|numerator/i.test(route.request().postData()) ? 'Good answer. One more question for you?' : 'Hello there. A fraction is a part of a whole. What did you understand?';
      else if (/revision lesson/.test(sys)) text = '## Again\nA different way.\nKEY: Remember this';
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ candidates: [{ content: { parts: [{ text }] }, finishReason: 'STOP' }] }) });
    });
    await ai.goto(BASE);
    await ai.locator('.side').waitFor();
    await ai.getByRole('button', { name: 'AI Tutor', exact: true }).click();
    check('the tutor starts on the key form when no key is saved', await ai.getByRole('heading', { name: 'Connect your AI service' }).count() + await ai.getByLabel('API key').count() > 0);
    await ai.getByRole('button', { name: 'Save and continue', exact: true }).click();
    check('saving without a key is refused', await ai.locator('.err').first().innerText() !== '');
    await ai.getByLabel('API key').fill('test-key-123');
    await ai.getByRole('button', { name: 'Test key', exact: true }).click();
    await ai.getByText('Key works', { exact: false }).waitFor({ timeout: 15000 });
    check('Test key reaches the service with the typed key', seen.includes('test-key-123'));
    await ai.getByRole('button', { name: 'Save and continue', exact: true }).click();
    await ai.getByLabel('What do you want to learn?').waitFor();
    check('the key is kept for the session only by default', (await ai.evaluate(() => [sessionStorage.getItem('sd-ai-key'), localStorage.getItem('sd-ai-key')])).join('|') === 'test-key-123|');
    await ai.getByLabel('What do you want to learn?').fill('Fractions');
    await ai.locator('select').nth(1).selectOption('3');
    await ai.getByRole('button', { name: 'Build my course', exact: true }).click();
    await ai.getByText('Fractions made easy').first().waitFor({ timeout: 20000 });
    const aiShot = async name => { if (SHOTS) await ai.screenshot({ path: `${SHOTS}/${name}.png`, fullPage: true }); };
    await aiShot('tutor-course');
    check('a course is built and shown', await ai.getByText('Parts of a whole').count() > 0);
    check('only the first lesson is open', await ai.locator('.ai-lesson-row button').nth(1).isDisabled());
    check('the exam waits for every quiz', await ai.getByRole('button', { name: 'Final exam', exact: true }).isDisabled());
    const stored = () => ai.evaluate(() => JSON.parse(localStorage.getItem('study-desk-v1:ai') || 'null'));
    check('the course is saved where the classic page keeps it', ((await stored()) || { courses: [] }).courses.length === 1);
    for (let i = 0; i < 3; i++) {
      if (i === 0) await ai.locator('.ai-lesson-row button').nth(0).click();   // later lessons open with "Next lesson"
      await ai.getByRole('button', { name: 'Check answers', exact: true }).waitFor({ timeout: 20000 });
      if (i === 0) {
        await ai.getByRole('button', { name: 'Check answers', exact: true }).click();
        check('an unanswered quiz is refused', (await ai.getByText('Answer every question first.').count()) > 0);
        await ai.getByLabel('Ask anything about this lesson').fill('Why two?');
        await ai.getByRole('button', { name: 'Ask', exact: true }).click();
        await ai.getByText('Two because it is the middle one.').waitFor({ timeout: 15000 });
        check('the tutor chat answers', true);
        await ai.getByRole('button', { name: 'Voice tutor', exact: true }).click();
        const card = ai.getByRole('dialog', { name: 'Voice tutor' });
        await card.getByRole('button', { name: 'Start', exact: true }).click();
        await card.locator('textarea').waitFor({ timeout: 20000 });
        const spoke = await ai.evaluate(() => window.__spoke);
        check('the voice reads the explanation with the installed pack', spoke.length > 0 && spoke[0].source === 'pack' && spoke[0].packId === 'p1', JSON.stringify(spoke[0]));
        await card.locator('textarea').fill('the numerator is on top');
        await card.locator('textarea').press('Enter');
        await card.getByText('One more question', { exact: false }).waitFor({ timeout: 20000 });
        check('a typed answer gets a spoken reply', true);
        await card.getByText('Voices and listening').click();
        await card.getByRole('button', { name: 'Download Other voice' }).click();
        await card.getByRole('button', { name: 'Remove Other voice' }).waitFor({ timeout: 10000 });
        check('a voice pack can be downloaded from the card', (await ai.evaluate(() => window.__installed)).includes('p2'));
        await card.getByRole('button', { name: 'Close the voice tutor' }).click();
        check('the voice card closes', await card.count() === 0);
        check('a lesson shows where you are', await ai.locator('.read-pos').innerText() === 'Lesson 1 of 3');
        await aiShot('tutor-lesson');
        await ai.setViewportSize({ width: 390, height: 844 });
        check('a lesson fits a phone without sideways scrolling', await ai.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth));
        await aiShot('tutor-lesson-phone');
        await ai.setViewportSize({ width: 1280, height: 900 });
      }
      // the right option is "two"; the program moves it to another letter on purpose
      for (let j = 0; j < 4; j++) await ai.locator('.ai-q').nth(j).locator('.ai-opt', { hasText: 'two' }).locator('input').check();
      await ai.getByRole('button', { name: 'Check answers', exact: true }).click();
      await ai.getByText('4/4', { exact: false }).first().waitFor({ timeout: 5000 });
      if (i < 2) await ai.getByRole('button', { name: 'Next lesson', exact: true }).click(); else await ai.getByRole('button', { name: 'Go to the final exam', exact: true }).click();
    }
    await ai.locator('.ai-dot').first().waitFor({ timeout: 20000 });
    check('the exam shows its questions', await ai.locator('.ai-dot').count() === 6);
    await aiShot('tutor-exam');
    await ai.locator('.ai-dot').nth(5).click();   // "Finish exam" is on the last question only
    await ai.getByRole('button', { name: 'Finish exam', exact: true }).click();
    check('finishing with unanswered questions is refused', (await ai.getByText('Unanswered:', { exact: false }).count()) > 0);
    for (let j = 0; j < 6; j++) { await ai.locator('.ai-dot').nth(j).click(); await ai.locator('.ai-opt', { hasText: 'two' }).locator('input').check(); }
    await ai.getByRole('button', { name: 'Finish exam', exact: true }).click();
    await ai.getByRole('button', { name: 'Save to Grades', exact: true }).waitFor({ timeout: 10000 });
    await aiShot('tutor-result');
    check('the exam result shows a score', await ai.getByText('100', { exact: false }).count() > 0);
    await ai.getByRole('button', { name: 'Save to Grades', exact: true }).click();
    check('the result is saved as a graded exam', ((await ai.evaluate(k => JSON.parse(localStorage.getItem(k) || 'null'), KEY)) || { events: [] }).events.some(e => /AI course/.test(e.title) && e.score === 6));
    await ai.getByRole('button', { name: '← Course', exact: true }).click();
    await ai.getByRole('button', { name: '← All courses', exact: true }).click();
    await aiShot('tutor-home');
    await ai.locator('.ai-course-card').first().click();
    await ai.getByRole('button', { name: 'Delete course', exact: true }).click();
    await ai.getByRole('button', { name: 'Yes, delete', exact: true }).click();
    await ai.getByLabel('What do you want to learn?').waitFor();
    check('deleting a course removes it', ((await stored()) || { courses: [1] }).courses.length === 0);
    check('the tutor view has no console errors', aiprob.length === 0, aiprob.join(' | '));
    await aiCtx.close();
  }

  // 14. the "new version" notice (only inside the program) and the AI lesson language setting
  {
    const release = JSON.stringify({ tag_name: 'v9.9.9', assets: [
      { name: 'Study-Desk-Setup-9.9.9.exe', browser_download_url: 'https://x.invalid/setup.exe', digest: 'sha256:' + 'a'.repeat(64), size: 7 },
      { name: 'v9.9.9.apk', browser_download_url: 'https://x.invalid/app.apk', digest: 'sha256:' + 'b'.repeat(64), size: 8 },
    ] });
    const upCtx = await browser.newContext({ locale: 'en-US', viewport: { width: 1280, height: 800 } });
    await upCtx.addInitScript(body => {
      window.installs = [];
      window.studyDesk = { updates: { version: 1,
        latest: () => Promise.resolve({ body, platform: 'win32', arch: 'x64' }),
        install: a => { window.installs.push(a); return window.installs.length === 1 ? Promise.reject({ message: 'The update did not work.' }) : Promise.resolve(true); },
      } };
    }, release);
    const up = await upCtx.newPage();
    await up.goto(BASE);
    await up.getByRole('dialog').getByText('9.9.9', { exact: false }).first().waitFor({ timeout: 10000 });
    check('a newer version is announced', true);
    await up.getByRole('button', { name: 'Update', exact: true }).click();
    await up.getByRole('alert').waitFor();
    check('a failed update says so and links the release page', (await up.getByRole('link', { name: 'Download it from the release page' }).count()) === 1);
    await up.getByRole('button', { name: 'Update', exact: true }).click();
    await up.getByRole('alert').waitFor({ state: 'detached' });
    check('"Update" hands the installer of this system to the program', JSON.stringify(await up.evaluate(() => window.installs[1])) === JSON.stringify({ sha256: 'a'.repeat(64), size: 7, url: 'https://x.invalid/setup.exe' }));
    await up.getByRole('button', { name: 'Later', exact: true }).click();
    check('"Later" closes the notice and remembers when', (await up.getByRole('dialog').count()) === 0 && Number(await up.evaluate(() => localStorage.getItem('sd-update-later'))) > 0);
    await up.reload();
    await up.waitForTimeout(3500);
    check('it stays away for the rest of the day', (await up.getByRole('dialog').count()) === 0);
    await up.evaluate(() => localStorage.setItem('sd-update-later', String(Date.now() - 86400001)));
    await up.reload();
    await up.getByRole('dialog').waitFor({ timeout: 10000 });
    check('a day later it is back', true);
    await up.getByRole('button', { name: 'Later', exact: true }).click();

    const phCtx = await browser.newContext({ locale: 'en-US', viewport: { width: 390, height: 844 } });
    await phCtx.addInitScript(body => {
      window.installs = [];
      window.Capacitor = { isNativePlatform: () => true, Plugins: {
        CapacitorHttp: { request: () => Promise.resolve({ status: 200, data: JSON.parse(body) }) },
        AppUpdate: { install: a => { window.installs.push(a); return Promise.reject({ message: 'allow' }); } },
      } };
    }, release);
    const ph = await phCtx.newPage();
    await ph.goto(BASE);
    await ph.getByRole('dialog').waitFor({ timeout: 10000 });
    await ph.getByRole('button', { name: 'Update', exact: true }).click();
    await ph.getByRole('alert').waitFor();
    check('phone: the APK is handed to the app, which asks for permission first', (await ph.evaluate(() => window.installs[0].url)) === 'https://x.invalid/app.apk' && /install apps/.test(await ph.getByRole('alert').textContent()));
    if (SHOTS) await ph.screenshot({ path: `${SHOTS}/update-phone.png` });
    await phCtx.close();

    await up.getByRole('button', { name: 'Settings', exact: true }).click();
    await up.getByRole('button', { name: 'General', exact: true }).or(up.getByRole('tab', { name: 'General', exact: true })).first().click();
    await up.getByLabel('Write AI lessons in this language').check();
    check('the lesson language choice is saved', (await up.evaluate(() => JSON.parse(localStorage.getItem('study-desk-lang-v1') || '{}').tutor)) === true);
    await upCtx.close();
  }

  // 20. steps under a task, weighted grades, timetable, focus timer, search, backup
  {
    const nCtx = await browser.newContext({ locale: 'en-US', viewport: { width: 1280, height: 900 }, acceptDownloads: true });
    const n = await nCtx.newPage();
    const probs = [];
    n.on('pageerror', e => probs.push('pageerror: ' + e.message));
    n.on('console', m => { if (m.type() === 'error') probs.push('console: ' + m.text()); });
    const doc = () => n.evaluate(k => JSON.parse(localStorage.getItem(k) || 'null'), KEY);
    const press = name => n.getByRole('button', { name, exact: true }).first().click();
    const see = async name => { if (SHOTS) await n.screenshot({ path: `${SHOTS}/${name}.png`, fullPage: true }); };
    await n.goto(BASE);
    await n.locator('.side').waitFor();
    await n.evaluate(([k, v]) => localStorage.setItem(k, JSON.stringify(v)), [KEY, { ...SEED, events: [...SEED.events,
      { id: 'w1', type: 'exam', title: 'Algebra midterm', course: 'Algebra', date: plus(-9), score: 40, max: 100, weight: 40 },
      { id: 'w2', type: 'exam', title: 'Algebra final', course: 'Algebra', date: plus(9), score: null, max: 100, weight: 60 }] }]);
    await n.reload();
    await n.locator('.side').waitFor();

    await press('To-Do');
    await press('Add steps');
    await n.locator('#sub-add').fill('Draw the graphs');
    await n.locator('#sub-add').press('Enter');
    await n.locator('.sub-row').first().waitFor();
    await n.waitForTimeout(150);
    check('the cursor stays in the step box', await n.evaluate(() => document.activeElement && document.activeElement.id === 'sub-add'));
    await n.locator('#sub-add').fill('Write the result');
    await n.locator('#sub-add').press('Enter');
    await n.locator('.sub-row input[type=checkbox]').first().check();
    check('steps are saved and counted', (await doc()).tasks[0].subs.length === 2 && await n.getByRole('button', { name: 'Steps 1/2', exact: true }).count() === 1, await n.locator('.steps-btn').first().innerText());
    await see('steps');

    await press('Grades');
    check('the grade needed on the final is worked out', await n.getByText('To reach 50, you need an average of 56.7', { exact: false }).count() === 1, (await n.locator('.note-bar').allInnerTexts()).join(' | '));
    await see('grades');

    await press('Timetable');
    await n.getByLabel('Course', { exact: true }).fill('Algebra');
    await n.getByLabel('Starts', { exact: true }).fill('09:00');
    await n.getByLabel('Ends', { exact: true }).fill('10:30');
    await n.getByLabel('Room', { exact: true }).fill('B1');
    await n.locator('#class-form button[type=submit]').click();
    await n.locator('.card.day').first().waitFor();
    check('a lesson is saved and listed under its day', (await doc()).classes.length === 1 && await n.locator('.card.day.today').getByText('B1').count() === 1);
    await see('timetable');
    await press('Overview');
    check('today\'s lessons are on the Overview', await n.getByRole('heading', { name: 'Today\'s lessons' }).count() === 1);
    await see('overview-new');

    await press('Focus');
    await n.getByLabel('Course', { exact: true }).fill('Algebra');
    await press('Start');
    // the screen refreshes twice a second, so wait for the first change instead of a fixed time
    await until(n, () => /^24:5\d$/.test(document.querySelector('.clock').innerText)).catch(() => {});
    check('the timer counts down', /^24:5\d$/.test(await n.locator('.clock').innerText()), await n.locator('.clock').innerText());
    await see('focus');
    await press('Pause');
    // a block that ends while the app is closed is still counted when it opens again
    await n.evaluate(() => localStorage.setItem('sd-focus-v1', JSON.stringify({ ends: Date.now() + 700, left: 0, rest: false, minutes: 25, course: 'Algebra' })));
    await n.reload();
    await n.locator('.side').waitFor();
    await n.waitForTimeout(1800);
    check('a finished block is recorded once', ((await doc()).sessions || []).length === 1 && (await doc()).sessions[0].minutes === 25, JSON.stringify((await doc()).sessions));
    await press('Focus');
    check('the break is offered after work', await n.getByRole('button', { name: 'Start break', exact: true }).count() === 1);
    check('the week shows the minutes', await n.locator('.focus-row').count() === 1);

    await press('Search');
    await n.locator('.search-in').fill('algebra');
    check('search finds exams and lessons', await n.locator('.agenda li').count() >= 3, String(await n.locator('.agenda li').count()));
    await see('search');
    await n.locator('.search-in').fill('zzzz');
    check('search says when nothing matches', await n.locator('.agenda li').count() === 0);

    await press('Settings');
    await press('General');
    const [dl] = await Promise.all([n.waitForEvent('download'), press('Save a backup')]);
    const file = fs.readFileSync(await dl.path(), 'utf8');
    const back = JSON.parse(file);
    check('the backup holds the planner and no AI key', back.app === 'study-desk' && back.planner.classes.length === 1 && !/api.?key|sd-ai-key/i.test(file), dl.suggestedFilename());
    await n.evaluate(k => localStorage.removeItem(k), KEY);
    await n.reload();
    await n.locator('.side').waitFor();
    await press('Settings');
    await press('General');
    await n.locator('.file-pick input').setInputFiles({ name: 'x.json', mimeType: 'application/json', buffer: Buffer.from('{"nope":1}') });
    await n.getByText('not a Study Desk backup', { exact: false }).waitFor({ timeout: 5000 });
    check('a file that is not a backup is refused', (await doc()) === null);
    await n.locator('.file-pick input').setInputFiles({ name: 'b.json', mimeType: 'application/json', buffer: Buffer.from(file) });
    await n.getByRole('alertdialog').waitFor();
    check('restoring asks first', (await doc()) === null);
    await see('backup');
    await n.getByRole('alertdialog').getByRole('button', { name: 'Replace', exact: true }).click();
    await until(n, k => !!localStorage.getItem(k), KEY);
    check('the backup comes back', (await doc()).classes.length === 1 && (await doc()).sessions.length === 1);

    await n.setViewportSize({ width: 390, height: 844 });
    for (const [name, shotName] of [['Timetable', 'timetable-phone'], ['Focus', 'focus-phone'], ['Search', 'search-phone'], ['To-Do', 'todo-phone'], ['Grades', 'grades-phone']]) {
      await press(name);
      check(`${name} fits a phone without sideways scrolling`, await n.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth));
      await see(shotName);
    }
    await press('Overview');
    await n.locator('.theme-btn').click();
    await n.locator('.theme-btn').click();
    await see('overview-phone-dark');
    await press('Focus');
    await see('focus-phone-dark');
    await n.setViewportSize({ width: 1280, height: 900 });
    await press('Timetable');
    await see('timetable-dark');
    check('the new screens have no console errors', probs.length === 0, probs.join(' | '));
    await nCtx.close();
  }

  // 21. a narrow phone with a long list: Edit must bring its form to the screen, Delete's question must fit
  {
    const tCtx = await browser.newContext({ locale: 'en-US', viewport: { width: 320, height: 700 }, hasTouch: true, isMobile: true });
    const t = await tCtx.newPage();
    await t.goto(BASE);
    await t.locator('.side').waitFor();
    await t.evaluate(([k, v]) => localStorage.setItem(k, JSON.stringify(v)), [KEY, { ...SEED,
      tasks: Array.from({ length: 29 }, (_, i) => ({ id: 't' + i, title: 'Read chapter ' + i, course: 'Physics', due: plus(1), done: false, note: '' })),
      classes: [{ id: 'c1', day: today.getDay(), start: '09:00', end: '10:30', course: 'Mathematics for engineers', room: 'B1', teacher: 'A very long teacher name' }] }]);
    await t.reload();
    await t.locator('.side').waitFor();
    const press = name => t.getByRole('button', { name, exact: true }).first().click();
    // the whole box is inside the screen's width
    const fits = sel => t.evaluate(s => [...document.querySelectorAll(s)].every(e => e.getBoundingClientRect().right <= document.documentElement.clientWidth + 1), sel);

    await press('To-Do');
    await t.locator('main .agenda li').first().getByRole('button', { name: 'Edit', exact: true }).click();
    const shown = () => t.evaluate(() => { const r = document.getElementById('edit-panel').getBoundingClientRect(); return r.top >= -1 && r.top < window.innerHeight / 2; });
    await until(t, () => !!document.getElementById('edit-panel'));
    await t.waitForTimeout(700);
    check('phone: Edit brings the form to the screen', await shown());
    await t.locator('#edit-panel').getByRole('button', { name: 'Cancel', exact: true }).click();
    // a second Edit, on another row, scrolls again
    await t.locator('main .agenda li').nth(1).getByRole('button', { name: 'Edit', exact: true }).click();
    await t.waitForTimeout(700);
    check('phone: Edit works a second time', await shown());

    await press('Timetable');
    await t.getByRole('button', { name: /^Delete/ }).first().click();
    await t.locator('.ask').waitFor();
    check('phone: the delete question fits the screen', await fits('.ask button') && await t.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1));
    const w = await t.locator('.agenda .t').first().evaluate(e => e.getBoundingClientRect().width);
    check('phone: the title stays readable beside the delete question', w >= 80, String(w));
    if (SHOTS) await t.screenshot({ path: `${SHOTS}/delete-phone.png` });
    await tCtx.close();
  }

  // 22. the phone app blocks social media and AI apps during focus work time
  {
    const bCtx = await browser.newContext({ locale: 'en-US', viewport: { width: 390, height: 844 } });
    await bCtx.addInitScript(() => {
      window.blockCalls = [];
      window.granted = { usage: false, overlay: false };
      const note = (name, arg) => { window.blockCalls.push({ name, arg }); return Promise.resolve({}); };
      window.Capacitor = { isNativePlatform: () => true, Plugins: {
        CapacitorHttp: { request: () => Promise.reject(new Error('offline')) },
        LocalNotifications: {
          schedule: () => Promise.resolve({}), cancel: () => Promise.resolve({}),
          checkPermissions: () => Promise.resolve({ display: 'granted' }), requestPermissions: () => Promise.resolve({ display: 'granted' }),
        },
        FocusBlock: {
          status: () => Promise.resolve({ ...window.granted }),
          allow: a => note('allow', a), start: a => note('start', a), stop: () => note('stop'),
        },
      } };
    });
    const b = await bCtx.newPage();
    await b.goto(BASE);
    await b.locator('.side').waitFor();
    const press = name => b.getByRole('button', { name, exact: true }).first().click();
    const last = () => b.evaluate(() => window.blockCalls.filter(c => c.name !== 'allow').pop());
    await press('Focus');
    const ready = () => b.getByText('Ready. Blocking starts with the focus timer.').count();
    await b.getByRole('button', { name: 'Allow usage access', exact: true }).waitFor();
    check('block: not ready before the permissions, and Backup keeps its own words', await ready() === 0 && await b.getByText('Allow restricted settings', { exact: false }).count() === 1);
    await b.getByRole('button', { name: 'Allow usage access', exact: true }).click();
    await press('Allow display over other apps');
    check('block: both permissions can be asked for', (await b.evaluate(() => window.blockCalls.filter(c => c.name === 'allow').map(c => c.arg.what).join())) === 'usage,overlay');
    if (SHOTS) await b.screenshot({ path: `${SHOTS}/block-ask.png`, fullPage: true });
    await b.evaluate(() => { window.granted = { usage: true, overlay: true }; });
    await b.getByText('Ready. Blocking starts with the focus timer.').waitFor({ timeout: 5000 });
    check('block: the card says when all is ready', await ready() === 1 && await b.getByRole('button', { name: 'Allow usage access', exact: true }).count() === 0 && await b.getByRole('heading', { name: 'App blocking', exact: true }).count() === 1);
    await press('Start');
    await until(b, () => window.blockCalls.some(c => c.name === 'start'));
    const order = (await last()).arg;
    const minutes = (order.until - Date.now()) / 60000;
    check('block: Start blocks social and AI apps until the work time ends', minutes > 24 && minutes <= 25 && order.apps.includes('com.zhiliaoapp.musically') && order.apps.includes('com.openai.chatgpt') && !order.apps.includes('com.android.chrome') && order.title === 'You are in focus mode', `${minutes} ${order.apps.length}`);
    await press('Pause');
    await until(b, () => window.blockCalls.at(-1).name === 'stop');
    check('block: Pause lifts it', true);
    await press('Continue');
    await until(b, () => window.blockCalls.at(-1).name === 'start');
    await press('Reset');
    await until(b, () => window.blockCalls.at(-1).name === 'stop');
    check('block: Continue blocks again and Reset lifts it', true);
    if (SHOTS) await b.screenshot({ path: `${SHOTS}/block-ready.png`, fullPage: true });
    await press('Settings');
    await b.getByRole('button', { name: 'Notifications', exact: true }).waitFor();
    check('phone: Settings has no Performance tab', await b.getByRole('button', { name: 'Performance', exact: true }).count() === 0);
    await press('Notifications');
    await b.getByText('Reminders work without internet.', { exact: false }).waitFor();
    check('phone: the reminder note says nothing about the computer tray', await b.getByText('tray', { exact: false }).count() === 0);
    await press('General');
    await b.getByRole('heading', { name: 'Language', exact: true }).waitFor();
    check('phone: no computer-only Storage or files cards', await b.getByRole('heading', { name: 'Storage', exact: true }).count() === 0 && await b.getByRole('heading', { name: 'Study Desk files', exact: true }).count() === 0);
    await bCtx.close();
  }

  check('no console errors or crashes', problems.length === 0, problems.join(' | '));
  await browser.close();
  if (failures.length) { console.error(`\n${failures.length} failed: ${failures.join('; ')}`); process.exit(1); }
  console.log('\nall browser checks passed');
})().catch(e => { console.error(e); process.exit(1); });
