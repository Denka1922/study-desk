'use strict';
// Live RAM, CPU and graphics readings for the Settings page. Reads only; nothing is stored or sent anywhere.
const nodeOs = require('node:os');
const { execFile } = require('node:child_process');

const MB = 1048576;
const GPU_MIN_GAP_MS = 2000;

// nvidia-smi --query-gpu=utilization.gpu,memory.used,memory.total --format=csv,noheader,nounits
function parseNvidiaSmi(text) {
  let best = null;
  for (const line of String(text || '').split(/\r?\n/)) {
    const m = /^\s*(\d{1,3})\s*,\s*(\d+)\s*,\s*(\d+)\s*$/.exec(line);
    if (!m || Number(m[1]) > 100) continue;
    const r = { available: true, pct: Number(m[1]), vramUsedBytes: Number(m[2]) * MB, vramTotalBytes: Number(m[3]) * MB };
    if (!best || r.pct > best.pct) best = r;
  }
  return best;
}

// Windows "GPU Engine" counters, one "instance|percent" line each. Task Manager shows the busiest engine type.
function parseGpuEngines(text) {
  const sums = {};
  for (const line of String(text || '').split(/\r?\n/)) {
    const m = /engtype_([A-Za-z0-9]+)\|([0-9.]+)\s*$/.exec(line.trim());
    if (m) sums[m[1]] = (sums[m[1]] || 0) + Number(m[2]);
  }
  const vals = Object.values(sums);
  if (!vals.length) return null;
  return { available: true, pct: Math.min(100, Math.round(Math.max(...vals))), vramUsedBytes: null, vramTotalBytes: null };
}

const run = (cmd, args) => new Promise((resolve, reject) => {
  execFile(cmd, args, { timeout: 4000, windowsHide: true, maxBuffer: 1 << 20 }, (err, out) => (err ? reject(err) : resolve(String(out))));
});

const PS_COUNTERS = "(Get-Counter '\\GPU Engine(*)\\Utilization Percentage' -ErrorAction Stop).CounterSamples | ForEach-Object { $_.InstanceName + '|' + $_.CookedValue }";

async function readGpuDefault(d = {}) {
  const platform = d.platform || process.platform;
  const exec = d.exec || run;
  if (platform === 'darwin') return { available: false, reason: 'mac' };
  try {
    const r = parseNvidiaSmi(await exec('nvidia-smi', ['--query-gpu=utilization.gpu,memory.used,memory.total', '--format=csv,noheader,nounits']));
    if (r) return r;
  } catch (e) { /* no NVIDIA tool on this computer */ }
  if (platform === 'win32') {
    try {
      const r = parseGpuEngines(await exec('powershell', ['-NoProfile', '-NonInteractive', '-Command', PS_COUNTERS]));
      if (r) return r;
    } catch (e) { /* counters not available */ }
  }
  return { available: false, reason: 'unreadable' };
}

function createMeters(o = {}) {
  const os = o.os || nodeOs;
  const now = o.now || Date.now;
  const readGpu = o.readGpu || readGpuDefault;
  const getAppMetrics = o.getAppMetrics || (() => []);
  const gpuName = o.gpuName || (() => '');
  let prev = os.cpus().map(c => c.times);
  let gpuAt = -Infinity, gpuLast = { available: false, reason: 'unreadable' }, gpuRun = null;

  function cpu() {
    const cur = os.cpus().map(c => c.times);
    let busy = 0, all = 0;
    cur.forEach((t, i) => {
      const p = prev[i] || t;
      const idle = t.idle - p.idle;
      const total = ['user', 'nice', 'sys', 'idle', 'irq'].reduce((n, k) => n + (t[k] - p[k]), 0);
      busy += total - idle; all += total;
    });
    prev = cur;
    return { pct: all > 0 ? Math.round((busy / all) * 100) : null, cores: Math.max(1, cur.length) };
  }

  function gpu() {
    if (gpuRun) return gpuRun;
    if (now() - gpuAt < GPU_MIN_GAP_MS) return Promise.resolve(gpuLast);
    gpuAt = now();
    gpuRun = Promise.resolve().then(() => readGpu()).catch(() => ({ available: false, reason: 'unreadable' }))
      .then(r => { gpuLast = r; return r; }).finally(() => { gpuRun = null; });
    return gpuRun;
  }

  async function read() {
    const total = os.totalmem(), used = total - os.freemem();
    const procs = (() => { try { return getAppMetrics() || []; } catch (e) { return []; } })();
    const g = await gpu();
    return {
      at: now(),
      ram: { totalBytes: total, usedBytes: used, pct: Math.round((used / total) * 100) },
      cpu: cpu(),
      gpu: g.available
        ? { available: true, name: gpuName(), pct: g.pct, vramUsedBytes: g.vramUsedBytes == null ? null : g.vramUsedBytes, vramTotalBytes: g.vramTotalBytes == null ? null : g.vramTotalBytes }
        : { available: false, reason: g.reason || 'unreadable', name: gpuName(), pct: null, vramUsedBytes: null, vramTotalBytes: null },
      app: {
        ramBytes: procs.reduce((n, p) => n + ((p.memory && p.memory.workingSetSize) || 0) * 1024, 0),
        cpuPct: Math.round(procs.reduce((n, p) => n + ((p.cpu && p.cpu.percentCPUUsage) || 0), 0)),
      },
    };
  }

  return { read };
}

module.exports = { createMeters, parseNvidiaSmi, parseGpuEngines, readGpuDefault };
