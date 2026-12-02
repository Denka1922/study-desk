'use strict';
// The views, pop-ups and status texts must come out in the chosen language, not only the menu.
// For each language we open every view (with the sample data), collect the visible text and the aria-label / placeholder /
// title attributes, and check that none of the English wording of those views is left over.
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const { loadPlaywright, pageWithExports, ROOT } = require('./helpers');

const PG = pageWithExports(['go']);
const LANGS = ['tr', 'es', 'ar', 'ru', 'de', 'ja', 'hi'];
const GROUPS = /^(ov|cal|td|gr|lk|md|ch|type|rel|due)\./;
const dict = code => JSON.parse(fs.readFileSync(path.join(ROOT, 'app', 'lang', code + '.json'), 'utf8'));
const EN = dict('en');
// Wording that is also part of the sample data (course names, titles), so it can legitimately stay English.
const SAMPLE = /Calculus|Physics|Literature|Data Structures|Google|Gmail|YouTube|Wikipedia|Khan|midterm|quiz|essay|lab report|problem set|homework|presentation|Reading response|project/i;

function leftovers(code, seen) {
  const L = dict(code);
  const out = [];
  for (const k of Object.keys(EN)) {
    if (!GROUPS.test(k)) continue;
    const en = EN[k];
    if (typeof en !== 'string' || en.length < 6 || /[{}]/.test(en) || SAMPLE.test(en)) continue;
    if (L[k] === en) continue; // the language writes it the same (a loanword); nothing to find
    if (seen.includes(en)) out.push(k + ' = ' + JSON.stringify(en));
  }
  return out;
}

const browsers = {};
const browser = () => (browsers.b = browsers.b || Promise.resolve(loadPlaywright().chromium.launch()));
async function openPage(code) {
  const ctx = await (await browser()).newContext({ viewport: { width: 1280, height: 900 }, locale: 'en-US' });
  const page = await ctx.newPage();
  const errors = []; page.on('pageerror', e => errors.push(String(e)));
  await page.addInitScript(c => { try { localStorage.setItem('study-desk-lang-v1', JSON.stringify({ code: c, tutor: false })); } catch (e) {} }, code);
  await page.goto(PG.url);
  await page.waitForSelector('.glance, #view[data-vw]');
  return { ctx, page, errors };
}
// Everything a person can read or hear on the page right now.
const snapshot = page => page.evaluate(() => {
  const parts = [document.body.innerText];
  document.querySelectorAll('[aria-label],[placeholder],[title]').forEach(e => ['aria-label', 'placeholder', 'title'].forEach(a => { const v = e.getAttribute(a); if (v) parts.push(v); }));
  return parts.join('\n');
});

for (const code of LANGS) {
  test('every view, pop-up and status text is in ' + code + ' (no English left over)', async () => {
    const { ctx, page, errors } = await openPage(code);
    try {
      let seen = await snapshot(page);
      for (const v of ['overview', 'calendar', 'todo', 'grades', 'links']) {
        await page.evaluate(x => window.go(x), v);
        seen += '\n' + await snapshot(page);
      }
      // filters on the to-do list
      await page.evaluate(() => window.go('todo'));
      for (const i of [0, 1, 2]) {
        const b = (await page.$$('[data-act="filter"]'))[i];
        if (b) { await b.click(); seen += '\n' + await snapshot(page); }
      }
      // shortcuts in edit mode and the add-shortcut pop-up
      await page.evaluate(() => window.go('links'));
      const edit = await page.$('[data-act="toggle-edit-links"]'); if (edit) { await edit.click(); seen += '\n' + await snapshot(page); }
      const addL = await page.$('[data-act="add-link"]'); if (addL) { await addL.click(); seen += '\n' + await snapshot(page); await page.keyboard.press('Escape'); }
      // the add-item pop-up, once per kind
      await page.evaluate(() => window.go('overview'));
      const nw = await page.$('[data-act="new"]');
      if (nw) {
        await nw.click();
        for (const k of ['exam', 'assignment', 'project', 'other']) {
          const tb = await page.$('.type-btn[data-type="' + k + '"]');
          if (tb) { await tb.click(); seen += '\n' + await snapshot(page); }
        }
        // saving an empty form shows a translated error
        const sub = await page.$('#item-form button[type="submit"], #item-form .btn.primary');
        if (sub) { await sub.click(); seen += '\n' + await snapshot(page); }
      }
      assert.deepStrictEqual(leftovers(code, seen), [], code + ' still shows English wording');
      assert.deepStrictEqual(errors, [], 'page errors');
    } finally { await ctx.close(); }
  });
}

test('the check itself can fail: English text is caught as left over in every language', async () => {
  const { ctx, page } = await openPage('en');
  try {
    let seen = await snapshot(page);
    for (const v of ['calendar', 'todo', 'grades', 'links']) { await page.evaluate(x => window.go(x), v); seen += '\n' + await snapshot(page); }
    for (const code of LANGS) assert.ok(leftovers(code, seen).length >= 5, code + ': the checker found almost nothing in plain English text');
  } finally { await ctx.close(); }
});

test('English output stays as it was (the English file is the source)', async () => {
  const { ctx, page, errors } = await openPage('en');
  try {
    let seen = await snapshot(page);
    for (const v of ['calendar', 'todo', 'grades', 'links']) { await page.evaluate(x => window.go(x), v); seen += '\n' + await snapshot(page); }
    for (const must of ['Pending', 'Calendar', 'To-Do', 'Grades', 'Shortcuts']) assert.ok(seen.includes(must), 'English text missing: ' + must);
    assert.deepStrictEqual(errors, []);
  } finally { await ctx.close(); }
});

test.after(async () => { try { await (await browsers.b).close(); } catch (e) {} PG.cleanup(); });
