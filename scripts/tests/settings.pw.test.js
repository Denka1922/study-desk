'use strict';
// The Settings page, run in the real page with a scripted desktop bridge (and without one, as on the phone).
const test = require('node:test');
const assert = require('node:assert');
const { loadPlaywright, pageWithExports, read } = require('./helpers');

const PG = pageWithExports(['ai', 'ui', 'stLimitCheck', 'lang', 'LANG_LIST', 'go']);
test.after(async () => { for (const b of Object.values(browsers)) await (await b).close().catch(() => {}); PG.cleanup(); });

const T = code => JSON.parse(read('app/lang/' + code + '.json'));
const EN = T('en');
const LIST = JSON.parse(read('app/lang/languages.json'));
const GB = 1024 ** 3, MB = 1024 ** 2;

const BRIDGE = `
(function () {
  var s = window.__set = { calls: [], meterCalls: 0, removed: [], opened: [], fail: {}, gate: null,
    usage: { items: [
      { id: 'ai-model:nemo', group: 'ai', title: 'Nemotron 4B', bytes: 2.5 * 1073741824, removable: true },
      { id: 'ai-engine', group: 'ai', title: 'AI engine', bytes: 200 * 1048576, removable: true },
      { id: 'voice-pack:kokoro', group: 'voice', title: 'Kokoro', bytes: 130 * 1048576, removable: true },
      { id: 'voice-engine', group: 'voice', title: 'Voice engine (shared)', bytes: 20 * 1048576, removable: false },
      { id: 'listen-pack:parakeet', group: 'listen', title: 'Parakeet', bytes: 600 * 1048576, removable: true },
      { id: 'voice-cache', group: 'cache', title: 'Spoken lines kept for replay', bytes: 40 * 1048576, removable: true } ],
      usedBytes: 0, freeBytes: 100 * 1073741824, diskBytes: 500 * 1073741824 },
    meters: { at: 1, ram: { totalBytes: 16 * 1073741824, usedBytes: 12 * 1073741824, pct: 75 }, cpu: { pct: 33, cores: 8 },
      gpu: { available: true, name: 'Test GPU', pct: 51, vramUsedBytes: 2 * 1073741824, vramTotalBytes: 8 * 1073741824 }, app: { ramBytes: 300 * 1048576, cpuPct: 4 } },
    info: { version: '1.2.3', platform: 'win32', arch: 'x64', osRelease: '10.0.22631', totalRamBytes: 16 * 1073741824, cores: 8, gpuName: 'Test GPU', versions: { electron: '45.0.0' },
      folders: [ { id: 'program', title: 'Program', path: 'C:\\\\Users\\\\someone\\\\AppData\\\\Local\\\\Programs\\\\Study Desk', bytes: 300 * 1048576 }, { id: 'data', title: 'Your data', path: 'C:\\\\Users\\\\someone\\\\AppData\\\\Roaming\\\\Study Desk', bytes: 3.4 * 1073741824 },
        { id: 'ai', title: 'AI downloads', path: 'C:\\\\x\\\\ai', bytes: 2.7 * 1073741824 }, { id: 'voice', title: 'Voice and listening downloads', path: 'C:\\\\x\\\\voice', bytes: 790 * 1048576 } ] } };
  s.usage.usedBytes = s.usage.items.reduce(function (n, i) { return n + i.bytes; }, 0);
  function call(name, v) { s.calls.push(name); if (s.fail[name]) return Promise.reject({ kind: 'bad', message: s.fail[name] }); var go = function () { return Promise.resolve(JSON.parse(JSON.stringify(v))); }; return s.gate && name === 'storage' ? s.gate.then(go) : go(); }
  window.studyDesk = { settings: { version: 1,
    storage: function () { return call('storage', s.usage); },
    removeStorage: function (a) { s.removed.push(a.id); s.usage.items = s.usage.items.filter(function (i) { return i.id !== a.id; }); s.usage.usedBytes = s.usage.items.reduce(function (n, i) { return n + i.bytes; }, 0); return call('removeStorage', { removed: a.id }); },
    meters: function () { s.meterCalls++; return call('meters', s.meters); },
    filesInfo: function () { return call('filesInfo', s.info); },
    openFolder: function (a) { s.opened.push(a.id); return call('openFolder', { opened: a.id }); } } };
})();`;

const browsers = {};
const browser = () => (browsers.b = browsers.b || Promise.resolve(loadPlaywright().chromium.launch()));
async function open(o = {}) {
  const ctx = await (await browser()).newContext({ viewport: { width: o.width || 1280, height: o.height || 900 }, locale: o.locale || 'en-US', permissions: [] });
  const page = await ctx.newPage();
  const errors = []; page.on('pageerror', e => errors.push(String(e)));
  if (o.bridge !== false) await page.addInitScript(BRIDGE);
  await page.addInitScript(`window.__clip=[];try{Object.defineProperty(navigator,'clipboard',{value:{writeText:function(t){window.__clip.push(t);return Promise.resolve();}},configurable:true});}catch(e){}`);
  if (o.pre) await page.addInitScript(o.pre);
  await page.goto(PG.url + (o.hash || '')); await page.waitForSelector('.glance, #view[data-vw]');
  return { page, ctx, errors, close: () => ctx.close() };
}
async function toSettings(o = {}) { const r = await open(o); await r.page.click('.side .nav-btn[data-view="settings"]'); await r.page.waitForSelector('#view[data-vw="settings"]'); if (o.tab !== 'look') await r.page.click('[data-act="st-tab"][data-tab="' + (o.tab || 'storage') + '"]'); return r; }
const tab = (page, id) => page.click('[data-act="st-tab"][data-tab="' + id + '"]');
const text = (page, sel) => page.locator(sel).innerText();

test('Settings is in the menu and opens with its eight sections, Appearance first', async () => {
  const { page, close, errors } = await toSettings({ tab: 'look' });
  assert.strictEqual(await text(page, '#view h1'), EN['settings.title']);
  const tabs = await page.locator('[data-act="st-tab"]').allInnerTexts();
  assert.deepStrictEqual(tabs.map(x => x.trim()), ['look', 'general', 'notify', 'storage', 'performance', 'files', 'language', 'about'].map(k => EN['settings.tab.' + k]));
  assert.strictEqual(await page.locator('[data-act="st-tab"][aria-pressed="true"]').count(), 1);
  assert.strictEqual(await page.locator('.side .nav-btn[data-view="settings"][aria-current="page"]').count(), 1);
  assert.deepStrictEqual(errors, []); await close();
});

test('on a phone, Settings opens from the top bar, and #settings opens it directly', async () => {
  const a = await open({ width: 390, height: 800 });
  await a.page.click('#settings-top'); await a.page.waitForSelector('#view[data-vw="settings"]');
  assert.ok(await a.page.locator('#settings-top').isVisible());
  assert.strictEqual(await a.page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), true, 'no sideways scrolling');
  await a.close();
  const b = await open({ hash: '#settings' }); await b.page.waitForSelector('#view[data-vw="settings"]'); await b.close();
});

test('Storage lists every download under its group with its size, and says how much is used and free', async () => {
  const { page, close } = await toSettings();
  await page.waitForSelector('.st-item');
  assert.deepStrictEqual(await page.locator('.st-group h3').allInnerTexts(), ['ai', 'voice', 'listen', 'cache'].map(g => EN['st.group.' + g]));
  assert.strictEqual(await page.locator('.st-item').count(), 6);
  const nemo = page.locator('.st-item[data-id="ai-model:nemo"]');
  assert.match(await nemo.innerText(), /Nemotron 4B/); assert.match(await nemo.innerText(), /2\.5 GB/);
  assert.match(await text(page, "#st-summary"), /3\.5 GB/); assert.match(await text(page, "#st-summary"), /100 GB/);
  assert.strictEqual(await page.locator('.st-item[data-id="voice-engine"] [data-act="st-remove"]').count(), 0, 'the shared engine cannot be removed');
  assert.match(await page.locator('.st-item[data-id="voice-engine"]').innerText(), new RegExp(EN['st.shared']));
  await close();
});

test('removing asks first; "Keep" changes nothing; "Yes, remove" calls the app once and the list updates', async () => {
  const { page, close } = await toSettings(); await page.waitForSelector('.st-item');
  await page.click('[data-act="st-remove"][data-id="ai-model:nemo"]');
  assert.match(await text(page, '.st-item[data-id="ai-model:nemo"]'), /Nemotron 4B\? This frees 2\.5 GB/);
  await page.click('[data-act="st-remove-no"]');
  assert.deepStrictEqual(await page.evaluate(() => window.__set.removed), []);
  await page.click('[data-act="st-remove"][data-id="ai-model:nemo"]'); await page.click('[data-act="st-remove-yes"]');
  await page.waitForFunction(() => !document.querySelector('.st-item[data-id="ai-model:nemo"]'));
  assert.deepStrictEqual(await page.evaluate(() => window.__set.removed), ['ai-model:nemo']);
  assert.match(await text(page, '#st-summary'), /990 MB|0\.9\d GB/);
  await close();
});

test('Storage says so when nothing is downloaded, and when the app cannot read it', async () => {
  const a = await toSettings({ pre: 'window.addEventListener("DOMContentLoaded",function(){});' });
  await a.page.evaluate(() => { window.__set.usage.items = []; window.__set.usage.usedBytes = 0; });
  await tab(a.page, 'performance'); await tab(a.page, 'storage'); await a.page.waitForSelector('#st-empty');
  assert.strictEqual(await text(a.page, '#st-empty'), EN['st.empty']);
  await a.page.evaluate(() => { window.__set.fail.storage = 'secret C:\\Users\\x'; });
  await tab(a.page, 'files'); await tab(a.page, 'storage'); await a.page.waitForSelector('#st-note');
  assert.strictEqual(await text(a.page, '#st-note'), EN['st.error']);
  assert.ok(!/secret|Users/.test(await a.page.content().then(h => h.replace(/<script[\s\S]*?<\/script>/g, ''))));
  await a.close();
});

test('download limit: a number is saved and remembered, text is refused, empty clears it', async () => {
  const { page, close } = await toSettings(); await page.waitForSelector('#st-limit');
  await page.fill('#st-limit', 'lots'); await page.click('[data-act="st-limit-save"]');
  assert.strictEqual(await text(page, '#st-limit-msg'), EN['st.limit.bad']);
  await page.fill('#st-limit', '5'); await page.click('[data-act="st-limit-save"]');
  assert.strictEqual(await text(page, '#st-limit-msg'), EN['st.limit.saved']);
  await page.reload(); await page.click('.side .nav-btn[data-view="settings"]'); await tab(page, 'storage'); await page.waitForSelector('#st-limit');
  assert.strictEqual(await page.inputValue('#st-limit'), '5');
  await page.fill('#st-limit', ''); await page.click('[data-act="st-limit-save"]');
  assert.strictEqual(await text(page, '#st-limit-msg'), EN['st.limit.cleared']);
  await close();
});

test('a download that would pass the limit is refused with the sizes, and fits when there is room', async () => {
  const { page, close } = await toSettings(); await page.waitForSelector('#st-limit');
  await page.fill('#st-limit', '4'); await page.click('[data-act="st-limit-save"]');
  const over = await page.evaluate(() => window.stLimitCheck(1.5 * 1073741824)); // 3.4 GB used + 1.5 GB > 4 GB
  assert.match(over, /1\.5 GB/); assert.match(over, /4 GB/);
  assert.strictEqual(await page.evaluate(() => window.stLimitCheck(0.5 * 1073741824)), '');
  await page.fill('#st-limit', ''); await page.click('[data-act="st-limit-save"]');
  assert.strictEqual(await page.evaluate(() => window.stLimitCheck(900 * 1073741824)), '', 'no limit, no block');
  await close();
});

test('with no limit set, or when usage cannot be read, a download is never blocked', async () => {
  const { page, close } = await open();
  assert.strictEqual(await page.evaluate(() => window.stLimitCheck(900 * 1073741824)), '');
  await page.evaluate(() => { localStorage.setItem('study-desk-storage-v1', JSON.stringify({ limitGb: 1 })); window.__set.fail.storage = 'x'; });
  assert.strictEqual(await page.evaluate(() => window.stLimitCheck(5 * 1073741824)), '', 'unreadable usage must not stop a download');
  await close();
});

test('the three download buttons ask the limit first', () => {
  const html = read('app/index.html');
  for (const fn of ['aiLocalInstall', 'vcInstall', 'vmInstall']) {
    const body = html.slice(html.indexOf('function ' + fn + '('), html.indexOf('\nfunction ', html.indexOf('function ' + fn + '(') + 10));
    assert.ok(body.includes('stLimitCheck('), fn + ' must call stLimitCheck');
  }
});

test('Performance shows RAM, CPU and GPU as bars with readable numbers, and Study Desk\'s own use', async () => {
  const { page, close } = await toSettings(); await tab(page, 'performance'); await page.waitForSelector('.st-meter[data-m="ram"] [role="progressbar"]');
  const val = m => page.locator('.st-meter[data-m="' + m + '"] [role="progressbar"]').getAttribute('aria-valuenow');
  assert.deepStrictEqual([await val('ram'), await val('cpu'), await val('gpu')], ['75', '33', '51']);
  assert.match(await page.locator('.st-meter[data-m="ram"] [role="progressbar"]').getAttribute('aria-label'), /75/);
  assert.match(await text(page, '.st-meter[data-m="ram"]'), /12 GB of 16 GB/);
  assert.match(await text(page, '.st-meter[data-m="cpu"]'), /8 cores/);
  assert.match(await text(page, '.st-meter[data-m="gpu"]'), /Test GPU/); assert.match(await text(page, '.st-meter[data-m="gpu"]'), /2 GB of 8 GB/);
  assert.match(await text(page, '#st-app'), /300 MB/); assert.match(await text(page, '#st-app'), /4%/);
  assert.strictEqual(await page.locator('.st-meter[data-m="ram"] i').evaluate(e => e.style.width), '75%');
  assert.deepStrictEqual(await page.locator('.st-meter i').evaluateAll(els => els.map(e => e.style.width)), ['75%', '33%', '51%']);
  await close();
});

test('an unreadable graphics card says why instead of showing 0 %', async () => {
  for (const [reason, key] of [['mac', 'pf.gpuMac'], ['unreadable', 'pf.gpuUnreadable']]) {
    const { page, close } = await toSettings(); await page.evaluate(r => { window.__set.meters.gpu = { available: false, reason: r, name: 'Apple GPU', pct: null, vramUsedBytes: null, vramTotalBytes: null }; }, reason);
    await tab(page, 'performance'); await page.waitForSelector('.st-meter[data-m="gpu"]');
    assert.match(await text(page, '.st-meter[data-m="gpu"]'), new RegExp(EN[key].replace(/[.*+?^${}()|[\]\\]/g, '\\$&')));
    assert.strictEqual(await page.locator('.st-meter[data-m="gpu"] [role="progressbar"]').count(), 0);
    await close();
  }
});

test('the meters refresh only while Performance is on screen', async () => {
  const { page, close } = await toSettings(); await tab(page, 'performance'); await page.waitForSelector('.st-meter');
  const n1 = await page.evaluate(() => window.__set.meterCalls);
  await page.evaluate(() => { window.__set.meters.cpu.pct = 90; });
  await page.waitForFunction(() => document.querySelector('.st-meter[data-m="cpu"] [role="progressbar"]').getAttribute('aria-valuenow') === '90', null, { timeout: 5000 });
  assert.ok(await page.evaluate(() => window.__set.meterCalls) > n1, 'it refreshed');
  await tab(page, 'storage'); await page.waitForTimeout(300);
  const n2 = await page.evaluate(() => window.__set.meterCalls); await page.waitForTimeout(3200);
  assert.strictEqual(await page.evaluate(() => window.__set.meterCalls), n2, 'no reading after leaving the section');
  await page.click('.side .nav-btn[data-view="calendar"]'); await page.waitForTimeout(100);
  await tab(page, 'storage').catch(() => {}); await close();
});

test('Study Desk files: version, computer, four folders with sizes, and a button to open each', async () => {
  const { page, close } = await toSettings(); await tab(page, 'files'); await page.waitForSelector('.st-folder');
  assert.match(await text(page, '#st-version'), /1\.2\.3/);
  assert.match(await text(page, '#st-system'), /Windows/); assert.match(await text(page, '#st-system'), /16 GB/); assert.match(await text(page, '#st-system'), /8/);
  assert.deepStrictEqual(await page.locator('.st-folder').evaluateAll(e => e.map(x => x.getAttribute('data-id'))), ['program', 'data', 'ai', 'voice']);
  assert.match(await text(page, '.st-folder[data-id="data"]'), /3\.4 GB/);
  await page.click('[data-act="st-open"][data-id="ai"]');
  assert.deepStrictEqual(await page.evaluate(() => window.__set.opened), ['ai']);
  await page.evaluate(() => { window.__set.fail.openFolder = 'The folder could not be opened.'; });
  await page.click('[data-act="st-open"][data-id="voice"]'); await page.waitForSelector('#st-note');
  assert.strictEqual(await text(page, '#st-note'), EN['fl.openError']);
  await close();
});

test('without the desktop app (the phone), the three desktop sections say so, start no readings, and Language and About still work', async () => {
  const { page, close } = await toSettings({ bridge: false, width: 390, height: 800 }).catch(async () => { const r = await open({ bridge: false, width: 390 }); await r.page.click('#settings-top'); await r.page.waitForSelector('#view[data-vw="settings"]'); return r; });
  for (const [id, key] of [['storage', 'st.desktopOnly'], ['performance', 'pf.desktopOnly'], ['files', 'fl.desktopOnly']]) {
    await tab(page, id); assert.strictEqual(await text(page, '#st-note'), EN[key], id);
    assert.strictEqual(await page.locator('.st-item, .st-meter, .st-folder').count(), 0);
  }
  await tab(page, 'language'); assert.ok(await page.locator('#st-lang').isVisible());
  await tab(page, 'about'); assert.ok(await page.locator('#st-gh').isVisible());
  assert.match(await page.locator('#st-rel').getAttribute('href'), /\/releases\/latest$/);
  assert.strictEqual(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), true);
  await close();
});

test('Language: twenty choices, each in its own name, in order', async () => {
  const { page, close } = await toSettings(); await tab(page, 'language');
  assert.deepStrictEqual(await page.locator('#st-lang option').allInnerTexts(), LIST.map(l => l.native));
  assert.deepStrictEqual(await page.locator('#st-lang option').evaluateAll(o => o.map(x => x.value)), LIST.map(l => l.code));
  assert.strictEqual(await page.inputValue('#st-lang'), 'en');
  assert.match(await text(page, '#st-lang-note'), /machine/i);
  const help = page.locator('#st-lang-help'); assert.match(await help.getAttribute('href'), /^https:\/\/github\.com\/[^/]+\/[^/]+\/tree\/main\/app\/lang$/);
  await close();
});

test('choosing a language changes the menu, the buttons, the page language and is remembered', async () => {
  const { page, close } = await toSettings(); await tab(page, 'language');
  await page.selectOption('#st-lang', 'tr');
  const tr = T('tr');
  assert.strictEqual(await page.evaluate(() => document.documentElement.lang), 'tr');
  assert.strictEqual(await page.evaluate(() => document.documentElement.dir), 'ltr');
  assert.strictEqual(await text(page, '#view h1'), tr['settings.title']);
  assert.strictEqual((await text(page, '.side .nav-btn[data-view="overview"]')).trim(), tr['nav.overview']);
  assert.strictEqual((await text(page, '.side .nav-btn[data-view="settings"]')).trim(), tr['nav.settings']);
  assert.strictEqual((await text(page, '#theme-side')).trim(), tr['theme.label'].replace('{mode}', tr['theme.auto']));
  assert.strictEqual(await page.locator('#st-lang').inputValue(), 'tr');
  await page.reload(); await page.waitForSelector('#view[data-vw]');
  assert.strictEqual((await text(page, '.side .nav-btn[data-view="overview"]')).trim(), tr['nav.overview']);
  await page.click('.side .nav-btn[data-view="calendar"]');
  assert.strictEqual(await text(page, '#view h1'), tr['view.calendar.title']);
  assert.strictEqual(await text(page, '#view .view-head .sub'), tr['view.calendar.sub']);
  await close();
});

test('the theme button keeps working in every language', async () => {
  const { page, close } = await toSettings(); await tab(page, 'language'); await page.selectOption('#st-lang', 'de');
  await page.click('#theme-side'); const de = T('de');
  assert.strictEqual((await text(page, '#theme-side')).trim(), de['theme.label'].replace('{mode}', de['theme.light']));
  await close();
});

test('first start follows the computer\'s language when it is one of the twenty, and falls back to English otherwise', async () => {
  for (const [loc, code] of [['tr-TR', 'tr'], ['zh-CN', 'zh'], ['pt-BR', 'pt'], ['es-MX', 'es'], ['fil-PH', 'fil'], ['ar-EG', 'ar'], ['en-GB', 'en'], ['ko-KR', 'en'], ['th-TH', 'en']]) {
    const { page, close } = await open({ locale: loc });
    assert.strictEqual(await page.evaluate(() => document.documentElement.lang), code, loc);
    await close();
  }
});

test('Arabic and Urdu read right to left, and nothing runs off the screen in any of the twenty languages', async () => {
  for (const width of [390, 1280]) {
    const { page, close } = await open({ width, height: 800 });
    if (width > 800) await page.click('.side .nav-btn[data-view="settings"]'); else await page.click('#settings-top');
    await page.waitForSelector('#view[data-vw="settings"]');
    for (const l of LIST) {
      await tab(page, 'language'); await page.selectOption('#st-lang', l.code);
      assert.strictEqual(await page.evaluate(() => document.documentElement.dir), l.dir, l.code);
      for (const id of ['storage', 'performance', 'files', 'language', 'about']) {
        await tab(page, id); await page.waitForTimeout(30);
        const over = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
        assert.ok(over <= 0, l.code + ' ' + id + ' at ' + width + 'px is ' + over + 'px too wide');
      }
    }
    await close();
  }
});

test('About: links to this build\'s GitHub page, the release of this version, updates, problems and privacy', async () => {
  const { page, close } = await toSettings(); await tab(page, 'about'); await page.waitForSelector('#st-gh');
  const repo = await page.locator('#st-gh').getAttribute('href');
  assert.match(repo, /^https:\/\/github\.com\/[^/]+\/[^/]+$/);
  assert.strictEqual(await page.locator('#st-rel').getAttribute('href'), repo + '/releases/tag/v1.2.3');
  assert.strictEqual(await page.locator('#st-upd').getAttribute('href'), repo + '/releases/latest');
  assert.strictEqual(await page.locator('#st-issues').getAttribute('href'), repo + '/issues');
  assert.strictEqual(await page.locator('#st-priv').getAttribute('href'), repo + '/blob/main/PRIVACY.md');
  for (const id of ['gh', 'rel', 'upd', 'issues', 'priv']) { const a = page.locator('#st-' + id); assert.strictEqual(await a.getAttribute('target'), '_blank'); assert.match(await a.getAttribute('rel'), /noopener/); }
  assert.match(await text(page, '#st-about-version'), /1\.2\.3/);
  await close();
});

test('"Copy details for a bug report" copies the version and kind of computer, and no names or folders', async () => {
  const { page, close } = await toSettings(); await tab(page, 'about'); await page.waitForSelector('[data-act="st-copy"]');
  await page.click('[data-act="st-copy"]'); await page.waitForSelector('#st-copy-msg');
  const clip = await page.evaluate(() => window.__clip[0]);
  assert.match(clip, /Study Desk 1\.2\.3/); assert.match(clip, /win32/); assert.match(clip, /16 GB/); assert.match(clip, /Test GPU/);
  assert.ok(!/someone|Users|AppData|C:\\|\/home\//.test(clip), clip);
  assert.strictEqual(await text(page, '#st-copy-msg'), EN['ab.copied']);
  await close();
});

test('if copying is refused, the same text is shown to select by hand', async () => {
  const { page, close } = await toSettings({ pre: 'Object.defineProperty(navigator,"clipboard",{value:{writeText:function(){return Promise.reject(new Error("no"));}},configurable:true});' });
  await tab(page, 'about'); await page.click('[data-act="st-copy"]'); await page.waitForSelector('#st-diag');
  assert.match(await text(page, '#st-diag'), /Study Desk 1\.2\.3/); assert.strictEqual(await text(page, '#st-copy-msg'), EN['ab.copyFailed']);
  await close();
});

test('"Write AI lessons in this language" sets the tutor language, and switching it off puts it back', async () => {
  const { page, close } = await toSettings(); await tab(page, 'language');
  await page.selectOption('#st-lang', 'tr'); assert.strictEqual(await page.evaluate(() => window.ai.lang), 'auto', 'off by default');
  await page.check('#st-lang-tutor'); assert.strictEqual(await page.evaluate(() => window.ai.lang), 'Turkish');
  await page.selectOption('#st-lang', 'zh'); assert.strictEqual(await page.evaluate(() => window.ai.lang), 'Simplified Chinese');
  await page.uncheck('#st-lang-tutor'); assert.strictEqual(await page.evaluate(() => window.ai.lang), 'auto');
  await page.check('#st-lang-tutor'); await page.selectOption('#st-lang', 'en'); assert.strictEqual(await page.evaluate(() => window.ai.lang), 'English');
  await page.reload(); await page.waitForSelector('#view[data-vw]'); assert.strictEqual(await page.evaluate(() => window.ai.lang), 'English', 'remembered');
  await close();
});

test('the tutor\'s own language list offers all twenty, so the choice is always shown', () => {
  const html = read('app/index.html');
  assert.ok(/var AI_LANGS=LANG_LIST\.map\(/.test(html), 'AI_LANGS is built from the language list');
});

test('a broken saved language falls back to English and never breaks the page', async () => {
  for (const bad of ['"; alert(1)', '__proto__', '{"code":5}', 'null', '[]']) {
    const { page, close, errors } = await open({ pre: 'try{localStorage.setItem("study-desk-lang-v1",' + JSON.stringify(bad) + ')}catch(e){}' });
    assert.strictEqual(await page.evaluate(() => document.documentElement.lang), 'en', bad);
    assert.deepStrictEqual(errors, [], bad); await close();
  }
});

test('the shared buttons (Cancel, Save, Add, Close, Done) follow the language, in the form windows too', async () => {
  const { page, close } = await toSettings(); await tab(page, 'language'); await page.selectOption('#st-lang', 'es');
  const es = T('es');
  await page.click('.side .nav-btn[data-view="todo"]');
  assert.strictEqual((await text(page, '#task-form button[type="submit"]')).trim(), es['common.add']);
  await page.click('.side .nav-btn[data-view="calendar"]'); await page.click('[data-act="new"]'); await page.waitForSelector('.modal');
  assert.strictEqual((await text(page, '.modal [data-act="close"]')).trim(), es['common.cancel']);
  assert.strictEqual((await text(page, '.modal button[type="submit"]')).trim(), es['common.save']);
  await close();
});

test('no translation key goes unused, so the language files only hold what the page needs', () => {
  const html = read('app/index.html'); const code = html.slice(0, html.indexOf('/*LANG-DATA-START*/')) + html.slice(html.indexOf('/*LANG-DATA-END*/'));
  const dynamic = /^((ait|ail)\.lv\.|settings\.tab\.|ap\.(bg|g)\.|nt\.(lead\d|b\.)|st\.group\.|fl\.folder\.|theme\.(auto|light|dark)$|view\.(calendar|todo|grades|links)\.(title|sub)$)/;
  const quoted = k => code.includes("'" + k + "'") || code.includes('"' + k + '"');
  // plural keys ("rel.in.one") are used through their base ("rel.in"); type names are built as 'type.' + kind
  const base = k => k.replace(/\.(zero|one|two|few|many|other)$/, '');
  const unused = Object.keys(EN).filter(k => !dynamic.test(k) && !/^type\./.test(k) && !quoted(k) && !quoted(base(k)));
  assert.deepStrictEqual(unused, []);
});
