'use strict';
// What Study Desk keeps on the disk (AI models, voices, listening models, caches) and how to remove each piece.
// Removing goes through the services that own the files, so a running model is stopped before its file is deleted.
const fs = require('node:fs');
const path = require('node:path');

class StorageError extends Error { constructor(m) { super(m || 'That item is not known.'); this.kind = 'bad'; } }

// Total size of everything below dir. A missing folder is 0. Links are not followed.
async function dirSize(dir) {
  let total = 0;
  let entries;
  try { entries = await fs.promises.readdir(dir, { withFileTypes: true }); } catch (e) { return 0; }
  for (const e of entries) {
    const full = path.join(dir, e.name);
    if (e.isDirectory()) total += await dirSize(full);
    else if (e.isFile()) { try { total += (await fs.promises.stat(full)).size; } catch (err) { /* gone while counting */ } }
  }
  return total;
}

async function fileSize(file) { try { return (await fs.promises.stat(file)).size; } catch (e) { return 0; } }

async function defaultStatfs(dir) {
  let d = dir;
  for (let i = 0; i < 8 && !fs.existsSync(d); i++) d = path.dirname(d);
  const s = await fs.promises.statfs(d);
  return { freeBytes: Number(s.bavail) * Number(s.bsize), totalBytes: Number(s.blocks) * Number(s.bsize) };
}

function createStorage(o) {
  const { aiDir, voiceDir, handlers } = o;
  const aiModels = o.aiModels || [], voicePacks = o.voicePacks || [], listenPacks = o.listenPacks || [];
  const voiceRoot = path.join(voiceDir, 'voice');
  const packs = id => path.join(voiceRoot, 'packs', id);

  async function usage() {
    const items = [];
    const add = (id, group, title, bytes, removable) => { if (bytes > 0) items.push({ id, group, title, bytes, removable }); };
    for (const m of aiModels) {
      const f = path.join(aiDir, 'models', m.file);
      add('ai-model:' + m.id, 'ai', m.title, (await fileSize(f)) + (await fileSize(f + '.part')), true);
    }
    add('ai-engine', 'ai', 'AI engine', await dirSize(path.join(aiDir, 'engine')), true);
    for (const p of voicePacks) add('voice-pack:' + p.id, 'voice', p.title, await dirSize(packs(p.id)), true);
    for (const p of listenPacks) add('listen-pack:' + p.id, 'listen', p.title, await dirSize(packs(p.id)), true);
    add('voice-engine', 'voice', 'Voice engine (shared)', (await dirSize(path.join(voiceRoot, 'engine'))) + (await dirSize(path.join(voiceRoot, 'vad'))), false);
    add('voice-cache', 'cache', 'Spoken lines kept for replay', await dirSize(path.join(voiceRoot, 'cache')), true);
    let free = null, disk = null;
    try { const s = await (o.statfs || (() => defaultStatfs(aiDir)))(); free = s.freeBytes; disk = s.totalBytes; } catch (e) { /* the disk could not be read */ }
    return { items, usedBytes: items.reduce((n, i) => n + i.bytes, 0), freeBytes: free, diskBytes: disk };
  }

  async function remove(id) {
    if (typeof id !== 'string') throw new StorageError();
    const [kind, rest] = id.split(/:(.*)/s);
    if (id === 'ai-engine') { await handlers.removeAiEngine(); return { removed: id }; }
    if (id === 'voice-cache') { await handlers.clearVoiceCache(); return { removed: id }; }
    if (kind === 'ai-model' && aiModels.some(m => m.id === rest)) { await handlers.removeAiModel(rest); return { removed: id }; }
    if (kind === 'voice-pack' && voicePacks.some(p => p.id === rest)) { await handlers.removeVoicePack(rest); return { removed: id }; }
    if (kind === 'listen-pack' && listenPacks.some(p => p.id === rest)) { await handlers.removeListenPack(rest); return { removed: id }; }
    throw new StorageError();
  }

  return { usage, remove };
}

module.exports = { dirSize, createStorage, StorageError };
