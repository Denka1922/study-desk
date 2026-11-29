'use strict';
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { dirSize, createStorage } = require('../../desktop/settings/storage');

function tree(spec, base) {
  for (const [name, v] of Object.entries(spec)) {
    const p = path.join(base, name);
    if (typeof v === 'number') { fs.mkdirSync(path.dirname(p), { recursive: true }); fs.writeFileSync(p, Buffer.alloc(v)); }
    else { fs.mkdirSync(p, { recursive: true }); tree(v, p); }
  }
}
function rig(spec, extra = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'sd-storage-'));
  tree(spec, root);
  const calls = [];
  const handlers = {
    removeAiModel: async id => { calls.push(['model', id]); },
    removeAiEngine: async () => { calls.push(['engine']); },
    removeVoicePack: async id => { calls.push(['voice', id]); },
    removeListenPack: async id => { calls.push(['listen', id]); },
    clearVoiceCache: async () => { calls.push(['cache']); },
  };
  const s = createStorage({
    aiDir: path.join(root, 'ai'), voiceDir: path.join(root, 'voice-data'),
    aiModels: [{ id: 'nemo-4b', title: 'Nemotron 4B', file: 'nemo-4b.gguf' }, { id: 'glm', title: 'GLM', file: 'glm.gguf' }],
    voicePacks: [{ id: 'kokoro', title: 'Kokoro' }], listenPacks: [{ id: 'parakeet', title: 'Parakeet' }],
    statfs: async () => ({ freeBytes: 5000, totalBytes: 20000 }), handlers, ...extra,
  });
  return { root, s, calls };
}

test('dirSize adds every file below a folder, and a missing folder is 0', async () => {
  const { root } = rig({ a: { 'x.bin': 100, sub: { 'y.bin': 50 } } });
  assert.strictEqual(await dirSize(path.join(root, 'a')), 150);
  assert.strictEqual(await dirSize(path.join(root, 'nope')), 0);
});

test('usage lists each installed AI model, voice pack, listener and the cache with its own size, and leaves out what is not installed', async () => {
  const { s } = rig({
    ai: { models: { 'nemo-4b.gguf': 1000, 'glm.gguf.part': 300 }, engine: { b1: { 'llama.exe': 200 } } },
    'voice-data': { voice: { packs: { kokoro: { 'm.onnx': 400 }, parakeet: { 'p.onnx': 600 } }, engine: { v1: { 'e.node': 80 } }, vad: { 's.onnx': 20 }, cache: { 'a.wav': 40 } } },
  });
  const u = await s.usage();
  const by = Object.fromEntries(u.items.map(i => [i.id, i]));
  assert.strictEqual(by['ai-model:nemo-4b'].bytes, 1000);
  assert.strictEqual(by['ai-model:nemo-4b'].title, 'Nemotron 4B');
  assert.strictEqual(by['ai-model:glm'].bytes, 300, 'a half-finished download still takes room');
  assert.strictEqual(by['ai-engine'].bytes, 200);
  assert.strictEqual(by['voice-pack:kokoro'].bytes, 400);
  assert.strictEqual(by['listen-pack:parakeet'].bytes, 600);
  assert.strictEqual(by['voice-engine'].bytes, 100);
  assert.strictEqual(by['voice-engine'].removable, false);
  assert.strictEqual(by['voice-cache'].bytes, 40);
  assert.strictEqual(by['voice-cache'].removable, true);
  assert.strictEqual(u.usedBytes, 1000 + 300 + 200 + 400 + 600 + 100 + 40);
  assert.deepStrictEqual([u.freeBytes, u.diskBytes], [5000, 20000]);
  assert.deepStrictEqual([...new Set(u.items.map(i => i.group))].sort(), ['ai', 'cache', 'listen', 'voice']);
});

test('nothing installed gives an empty list, not an error', async () => {
  const { s } = rig({});
  const u = await s.usage();
  assert.deepStrictEqual(u.items, []);
  assert.strictEqual(u.usedBytes, 0);
});

test('remove hands each id to the matching service so running models are stopped first', async () => {
  const { s, calls } = rig({});
  await s.remove('ai-model:glm'); await s.remove('ai-engine'); await s.remove('voice-pack:kokoro'); await s.remove('listen-pack:parakeet'); await s.remove('voice-cache');
  assert.deepStrictEqual(calls, [['model', 'glm'], ['engine'], ['voice', 'kokoro'], ['listen', 'parakeet'], ['cache']]);
});

test('remove refuses unknown ids, ids of things not in the catalog, and the shared voice engine', async () => {
  const { s, calls } = rig({});
  for (const id of ['', 'x', 'ai-model:nope', 'voice-pack:nope', 'listen-pack:nope', '../etc', 'voice-engine', 'ai-model:', 42, null, undefined]) {
    await assert.rejects(() => s.remove(id), e => e.kind === 'bad', String(id));
  }
  assert.deepStrictEqual(calls, []);
});

test('free space still shows when the disk reading fails', async () => {
  const { s } = rig({}, { statfs: async () => { throw new Error('no'); } });
  const u = await s.usage();
  assert.strictEqual(u.freeBytes, null); assert.strictEqual(u.diskBytes, null);
});
