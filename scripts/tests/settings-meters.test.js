'use strict';
const test = require('node:test');
const assert = require('node:assert');
const { createMeters, parseNvidiaSmi, parseGpuEngines, readGpuDefault } = require('../../desktop/settings/meters');

const GB = 1024 ** 3;
function fakeOs(seq) {
  let i = 0;
  return { totalmem: () => 16 * GB, freemem: () => 4 * GB, cpus: () => { const s = seq[Math.min(i++, seq.length - 1)]; return s.map(t => ({ times: t })); } };
}

test('RAM is total minus free, as a whole percent', async () => {
  const m = createMeters({ os: fakeOs([[{ user: 0, nice: 0, sys: 0, idle: 0, irq: 0 }]]), getAppMetrics: () => [], readGpu: async () => ({ available: false }) });
  const r = await m.read();
  assert.deepStrictEqual(r.ram, { totalBytes: 16 * GB, usedBytes: 12 * GB, pct: 75 });
});

test('CPU is the busy share of the time since the last reading, over all cores', async () => {
  const a = [{ user: 100, nice: 0, sys: 100, idle: 800, irq: 0 }, { user: 0, nice: 0, sys: 0, idle: 1000, irq: 0 }];
  const b = [{ user: 200, nice: 0, sys: 200, idle: 1000, irq: 0 }, { user: 0, nice: 0, sys: 0, idle: 1200, irq: 0 }]; // core0: 200 busy / 400, core1: 0 / 200
  const m = createMeters({ os: fakeOs([a, b]), getAppMetrics: () => [], readGpu: async () => ({ available: false }) });
  const r = await m.read();
  assert.strictEqual(r.cpu.pct, 33, 'busy 200 of 600 ticks');
  assert.strictEqual(r.cpu.cores, 2);
});

test('CPU is null, not zero, when no time has passed between readings', async () => {
  const same = [{ user: 5, nice: 0, sys: 5, idle: 5, irq: 0 }];
  const m = createMeters({ os: fakeOs([same, same]), getAppMetrics: () => [], readGpu: async () => ({ available: false }) });
  assert.strictEqual((await m.read()).cpu.pct, null);
});

test('the app\'s own use adds up all its processes', async () => {
  const m = createMeters({
    os: fakeOs([[{ user: 0, nice: 0, sys: 0, idle: 0, irq: 0 }]]),
    getAppMetrics: () => [{ memory: { workingSetSize: 100000 }, cpu: { percentCPUUsage: 2.4 } }, { memory: { workingSetSize: 50000 }, cpu: { percentCPUUsage: 1.2 } }],
    readGpu: async () => ({ available: false }),
  });
  const r = await m.read();
  assert.strictEqual(r.app.ramBytes, 150000 * 1024, 'Electron reports kilobytes');
  assert.strictEqual(r.app.cpuPct, 4);
});

test('an unreadable graphics card is reported as unavailable with a reason, never as 0 %', async () => {
  const m = createMeters({ os: fakeOs([[{ user: 0, nice: 0, sys: 0, idle: 0, irq: 0 }]]), getAppMetrics: () => [], readGpu: async () => ({ available: false, reason: 'mac' }), gpuName: () => 'Apple GPU' });
  const r = await m.read();
  assert.deepStrictEqual(r.gpu, { available: false, reason: 'mac', name: 'Apple GPU', pct: null, vramUsedBytes: null, vramTotalBytes: null });
});

test('a failing GPU reader does not break the other meters', async () => {
  const m = createMeters({ os: fakeOs([[{ user: 0, nice: 0, sys: 0, idle: 0, irq: 0 }]]), getAppMetrics: () => [], readGpu: async () => { throw new Error('boom'); } });
  const r = await m.read();
  assert.strictEqual(r.gpu.available, false);
  assert.strictEqual(r.ram.pct, 75);
});

test('GPU is read at most once every two seconds, and two overlapping reads share one run', async () => {
  let runs = 0, t = 1000;
  const m = createMeters({ os: fakeOs([[{ user: 0, nice: 0, sys: 0, idle: 0, irq: 0 }]]), getAppMetrics: () => [], now: () => t,
    readGpu: async () => { runs++; await new Promise(r => setTimeout(r, 20)); return { available: true, pct: 10, vramUsedBytes: null, vramTotalBytes: null }; } });
  await Promise.all([m.read(), m.read()]);
  assert.strictEqual(runs, 1);
  t += 500; await m.read(); assert.strictEqual(runs, 1, 'too soon');
  t += 2000; await m.read(); assert.strictEqual(runs, 2);
});

test('nvidia-smi output is parsed into percent and memory in bytes', () => {
  assert.deepStrictEqual(parseNvidiaSmi('37, 2048, 8192\n'), { available: true, pct: 37, vramUsedBytes: 2048 * 1048576, vramTotalBytes: 8192 * 1048576 });
  assert.deepStrictEqual(parseNvidiaSmi('10, 100, 200\n55, 1, 2\n').pct, 55, 'the busiest card is shown');
  for (const bad of ['', 'garbage', 'N/A, N/A, N/A', '120, 1, 2']) assert.strictEqual(parseNvidiaSmi(bad), null, bad);
});

test('Windows GPU engine counters are summed per engine type and the busiest type is shown, like Task Manager', () => {
  const text = [
    'pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D|20.5',
    'pid_2_luid_0x0_0x1_phys_0_eng_0_engtype_3D|30',
    'pid_2_luid_0x0_0x1_phys_0_eng_1_engtype_Copy|10',
    'pid_3_luid_0x0_0x1_phys_0_eng_0_engtype_VideoDecode|5',
  ].join('\r\n');
  assert.deepStrictEqual(parseGpuEngines(text), { available: true, pct: 51, vramUsedBytes: null, vramTotalBytes: null });
  assert.strictEqual(parseGpuEngines(['a_engtype_3D|90', 'b_engtype_3D|90'].join('\n')).pct, 100, 'never above 100');
  assert.strictEqual(parseGpuEngines(''), null);
  assert.strictEqual(parseGpuEngines('nonsense'), null);
});

test('readGpuDefault tries nvidia-smi first, then the Windows counters, and says so plainly on a Mac', async () => {
  const ran = [];
  const exec = (cmd) => { ran.push(cmd); return Promise.reject(Object.assign(new Error('nf'), { code: 'ENOENT' })); };
  assert.deepStrictEqual(await readGpuDefault({ platform: 'darwin', exec }), { available: false, reason: 'mac' });
  assert.deepStrictEqual(ran, ['nvidia-smi'].slice(0, 0), 'no program is started on a Mac');
  const ok = (cmd) => { ran.push(cmd); return Promise.resolve(cmd === 'nvidia-smi' ? '12, 100, 400\n' : ''); };
  const r = await readGpuDefault({ platform: 'win32', exec: ok });
  assert.strictEqual(r.pct, 12);
  const ran2 = [];
  const win = (cmd) => { ran2.push(cmd); return cmd === 'nvidia-smi' ? Promise.reject(new Error('x')) : Promise.resolve('p_engtype_3D|7'); };
  assert.strictEqual((await readGpuDefault({ platform: 'win32', exec: win })).pct, 7);
  assert.deepStrictEqual(ran2.map(c => c.replace(/\.exe$/, '')), ['nvidia-smi', 'powershell']);
  assert.deepStrictEqual(await readGpuDefault({ platform: 'linux', exec: () => Promise.reject(new Error('x')) }), { available: false, reason: 'unreadable' });
});
