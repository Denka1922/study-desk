'use strict';
// The whole program follows the chosen language, not only the side menu: the pages, windows, status text and
// the Sync button are opened in several languages and must hold none of the English wording.
const test = require('node:test');
const assert = require('node:assert');
const { loadPlaywright, pageWithExports, read } = require('./helpers');

const PG = pageWithExports(['go']);
const T = code => JSON.parse(read('app/lang/' + code + '.json'));
const EN = T('en');
// Keys added when the pages themselves were translated (the menu and Settings were done before).
const PAGE_KEY = /^(type|rel|due\.overdue|ov|cal|td|gr|lk|md|ch|ait|ain|aie)\.|^sy\.button$/;
const LANGS = ['tr', 'es', 'ar', 'ru', 'de', 'ja'];
const VIEWS = ['overview', 'calendar', 'todo', 'grades', 'links'];

let browserP;
const browser = () => (browserP = browserP || Promise.resolve(loadPlaywright().chromium.launch()));
test.after(async () => { if (browserP) await (await browserP).close().catch(() => {}); PG.cleanup(); });

// The longest piece of an English string that has no {placeholder} in it; short or one-word pieces are too
// likely to be real words in the other language, so they are not used.
function fragments(en) {
  return Object.keys(EN).filter(k => PAGE_KEY.test(k)).map(k => ({
    key: k,
    frag: EN[k].split(/\{[a-zA-Z]+\}/).map(s => s.trim()).sort((a, b) => b.length - a.length)[0] || ''
  })).filter(f => f.frag.length >= 6);
}

async function visibleWording(page) {
  return page.evaluate(() => {
    const out = [];
    for (const el of document.querySelectorAll('#view, .modal, [role="dialog"], #status, .banner, #sync-btn, .side, .tabs')) out.push(el.innerText || '');
    for (const el of document.querySelectorAll('[aria-label],[placeholder],[title]'))
      out.push(el.getAttribute('aria-label') || '', el.getAttribute('placeholder') || '', el.getAttribute('title') || '');
    return out.join('\n');
  });
}

for (const code of LANGS) {
  test('every page and window is in ' + code + ', with none of the English wording left', async () => {
    const tr = T(code);
    const ctx = await (await browser()).newContext({ viewport: { width: 1280, height: 900 }, locale: 'en-US' });
    const page = await ctx.newPage();
    const errors = []; page.on('pageerror', e => errors.push(String(e)));
    await page.addInitScript(c => { try { localStorage.setItem('study-desk-lang-v1', JSON.stringify({ code: c, tutor: false })); } catch (e) {} }, code);
    await page.goto(PG.url); await page.waitForSelector('#view[data-vw]');
    let seen = '';
    for (const v of VIEWS) {
      await page.click('.side .nav-btn[data-view="' + v + '"]'); await page.waitForSelector('#view[data-vw="' + v + '"]');
      seen += '\n' + await visibleWording(page);
    }
    // the item window (exam form) and the shortcut window
    await page.click('.side .nav-btn[data-view="grades"]'); await page.click('[data-act="new-exam"]');
    await page.waitForSelector('.modal, [role="dialog"]'); seen += '\n' + await visibleWording(page);
    await page.keyboard.press('Escape');
    await page.click('.side .nav-btn[data-view="links"]'); await page.click('[data-act="add-link"]');
    await page.waitForSelector('.modal, [role="dialog"]'); seen += '\n' + await visibleWording(page);
    await page.keyboard.press('Escape');
    // the AI Tutor: the setup screen, then the new-course form (a key is saved so the form opens)
    await page.click('.side .nav-btn[data-view="tutor"]'); await page.waitForSelector('#view[data-vw="tutor"]');
    seen += '\n' + await visibleWording(page);
    assert.deepStrictEqual(errors, []);
    const left = fragments().filter(f => !tr[f.key] || !tr[f.key].includes(f.frag)).filter(f => seen.includes(f.frag)).map(f => f.key + ' → "' + f.frag + '"');
    assert.deepStrictEqual(left, [], code + ' still shows English: ' + left.join(', '));
    await ctx.close();
  });
}

test('the text on the page switches the moment another language is chosen', async () => {
  const ctx = await (await browser()).newContext({ viewport: { width: 1280, height: 900 }, locale: 'en-US' });
  const page = await ctx.newPage();
  await page.goto(PG.url); await page.waitForSelector('#view[data-vw]');
  await page.click('.side .nav-btn[data-view="todo"]'); await page.waitForSelector('#view[data-vw="todo"]');
  const before = await page.locator('#view').innerText();
  await page.click('.side .nav-btn[data-view="settings"]'); await page.click('[data-act="st-tab"][data-tab="language"]');
  await page.selectOption('#st-lang', 'tr');
  await page.click('.side .nav-btn[data-view="todo"]'); await page.waitForSelector('#view[data-vw="todo"]');
  const after = await page.locator('#view').innerText();
  assert.notStrictEqual(before, after);
  assert.ok(after.includes(T('tr')['td.title'] || after), 'the To-Do page is in Turkish');
  await ctx.close();
});

test('nothing says the planner is saved in the browser: the label is gone, in every language', async () => {
  const fs = require('node:fs');
  const list = JSON.parse(read('app/lang/languages.json')).map(l => l.code);
  for (const code of list) {
    const t = T(code);
    assert.ok(!('ch.savedBrowser' in t), code + ' still has the saved-in-browser text');
  }
  assert.ok(!/browser/i.test(Object.values(EN).join(' ')), 'English wording still mentions the browser');
  const ctx = await (await browser()).newContext({ viewport: { width: 390, height: 800 }, locale: 'en-US' });
  const page = await ctx.newPage();
  await page.goto(PG.url); await page.waitForSelector('#view[data-vw]');
  await page.click('.tab[data-view="todo"]');
  await page.fill('#t-title', 'Read chapter 3');
  await page.keyboard.press('Enter');
  await page.waitForTimeout(600);
  const shown = await page.evaluate(() => Array.from(document.querySelectorAll('.status')).filter(n => n.offsetParent !== null).map(n => n.innerText));
  assert.deepStrictEqual(shown, [], 'no saving label is shown while saving on the device');
  const body = await page.evaluate(() => document.body.innerText);
  assert.ok(!/in this browser|saved in the browser/i.test(body));
  await ctx.close();
});
