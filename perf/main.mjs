// Seeds the test network, then measures the local and the Nexus build against it, alternating sides each round.
//   node main.mjs <out-dir> <local-site> <nexus-site>
// env: RUNS (5), CPU_RATE (4), LATENCY_MS (100), CHURN (5 new posts before each round), PROFILE (1: profiled extra runs)
import fs from 'node:fs';
import path from 'node:path';
import { createNetwork } from './network.mjs';
import { runOnce } from './run.mjs';
import { summarize } from './summary.mjs';

const [out, siteL, siteN] = process.argv.slice(2).map((p) => path.resolve(p));
const RUNS = Number(process.env.RUNS ?? 5);
const cpuRate = Number(process.env.CPU_RATE ?? 4);
const latencyMs = Number(process.env.LATENCY_MS ?? 100);
const CHURN = Number(process.env.CHURN ?? 5);
const runsDir = path.join(out, 'runs');
const profiles = path.join(out, '..', 'profiles');
fs.mkdirSync(runsDir, { recursive: true });

const sides = {
  local: { site: siteL, port: 8475 },
  nexus: { site: siteN, port: 8476 },
};
const net = createNetwork();
const t = Date.now();
const seeded = await net.seed();
console.error(`seeded in ${((Date.now() - t) / 1000).toFixed(0)} s: ${JSON.stringify(seeded)}`);
await net.nexusCaughtUp();
console.error(`Nexus caught up after ${((Date.now() - t) / 1000).toFixed(0)} s`);

const base = (side) => ({ ...sides[side], net, cpuRate, latencyMs, out: runsDir });
for (const side of Object.keys(sides)) {
  const r = await runOnce({ ...base(side), kind: 'seed', label: `${side}-seed`, profile: path.join(profiles, `seed-${side}`) });
  if (r.error) throw new Error(`${side} seed failed`);
}
for (let i = 1; i <= RUNS; i++) {
  await net.churn(CHURN);
  await net.nexusCaughtUp();
  for (const side of i % 2 ? ['local', 'nexus'] : ['nexus', 'local']) {
    const common = { ...base(side), fromProfile: path.join(profiles, `seed-${side}`), profile: path.join(profiles, 'run') };
    await runOnce({ ...common, kind: 'newdev', label: `${side}-newdev-${i}` });
    await runOnce({ ...common, kind: 'warm', label: `${side}-warm-${i}` });
    await runOnce({ ...common, kind: 'busy', label: `${side}-busy1-${i}`, clickAfterMs: 1000 });
    await runOnce({ ...common, kind: 'busy', label: `${side}-busy8-${i}`, clickAfterMs: 8000 });
  }
}
// Profiled runs apart from the measured ones, which the profiler would slow.
if (process.env.PROFILE !== '0') {
  for (const side of Object.keys(sides)) {
    const common = { ...base(side), fromProfile: path.join(profiles, `seed-${side}`), profile: path.join(profiles, 'run'), cpuProfile: true };
    await runOnce({ ...common, kind: 'newdev', label: `prof.${side}-newdev` });
    await runOnce({ ...common, kind: 'warm', label: `prof.${side}-warm` });
  }
}
const rig = { runs: RUNS, cpuRate, latencyMs, churn: CHURN, network: seeded };
fs.writeFileSync(path.join(out, 'summary.md'), summarize(runsDir, rig));
process.exit(0);
