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

(async () => {
  const browser = await chromium.launch({ channel: 'chrome' });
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
  check('opens and shows the side menu', await page.locator('.nav-btn').count() === 5);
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
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  doc = await saved();
  const quiz = doc.events.find(e => e.title === 'Quiz 1');
  check('an exam with a score is saved', !!quiz && quiz.type === 'exam' && quiz.score === 41 && quiz.max === 50 && quiz.date === ymd(today), JSON.stringify(quiz));
  await page.getByLabel('Title', { exact: true }).fill('Bad');
  await page.getByLabel('Score', { exact: true }).fill('abc');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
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

  // 7. Settings, the theme button and persistence after a reload
  await go('Settings');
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

  // 9. a phone
  await page.setViewportSize({ width: 390, height: 844 });
  await go('Overview');
  check('phone: no sideways scrolling', await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1));
  await shot('phone-overview');

  check('no console errors or crashes', problems.length === 0, problems.join(' | '));
  await browser.close();
  if (failures.length) { console.error(`\n${failures.length} failed: ${failures.join('; ')}`); process.exit(1); }
  console.log('\nall browser checks passed');
})().catch(e => { console.error(e); process.exit(1); });
