'use strict';
// Study Desk's own folders: where the program and its data live, how big they are, and a safe "open folder".
// The page names a folder by id (program, data, ai, voice); it can never hand over a path.
const fs = require('node:fs');
const path = require('node:path');

class FilesError extends Error { constructor(m) { super(m || 'That folder is not known.'); this.kind = 'bad'; } }

function createFiles(o) {
  const dirs = {
    program: { title: 'Program', path: path.dirname(o.execPath) },
    data: { title: 'Your data', path: o.userData },
    ai: { title: 'AI downloads', path: o.aiDir },
    voice: { title: 'Voice and listening downloads', path: o.voiceDir },
  };
  const ids = Object.keys(dirs);

  async function info() {
    const folders = [];
    for (const id of ids) folders.push({ id, title: dirs[id].title, path: dirs[id].path, bytes: await o.dirSize(dirs[id].path) });
    return { version: o.version, platform: o.platform, arch: o.arch, osRelease: o.osRelease, totalRamBytes: o.totalRamBytes, cores: o.cores, gpuName: o.gpuName || '', versions: o.versions || {}, folders };
  }

  async function open(id) {
    if (typeof id !== 'string' || !ids.includes(id)) throw new FilesError();
    await fs.promises.mkdir(dirs[id].path, { recursive: true }).catch(() => {});
    const problem = await o.openPath(dirs[id].path);
    if (problem) throw new FilesError('The folder could not be opened.');
    return { opened: id };
  }

  return { info, open };
}

module.exports = { createFiles, FilesError };
