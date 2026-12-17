// Seeds the test network, then measures the local and the Nexus build against it, alternating sides each round.
//   node main.mjs <out-dir> <local-site> <nexus-site>
// env: RUNS (5), CPU_RATE (4), LATENCY_MS (100), CHURN (5 new posts before each round), PROFILE (5: attribution rounds,
// profiled and probed, apart from the measured ones)
import fs from 'node:fs';
import path from 'node:path';
import { attribute } from './attribution.mjs';
import { createNetwork } from './network.mjs';
import { PROBES } from './probes.mjs';
import { runOnce } from './run.mjs';
import { loadMaps, placeProbe } from './sourcemap.mjs';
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
// Each build's probes, placed through its source maps.
for (const [side, s] of Object.entries(sides)) {
  s.maps = loadMaps(path.join(s.site, 'maps'), path.join(s.site, 'app'));
  s.probes = PROBES.flatMap((probe) => {
    const places = placeProbe(s.maps, probe);
    console.error(`${side} probe ${probe.name}: ${places.map((p) => `${p.url}:${p.line}:${p.col}`).join(' ') || 'not placed'}`);
    return places;
  });
}
const net = createNetwork();
const t = Date.now();
const seeded = await net.seed();
console.error(`seeded in ${((Date.now() - t) / 1000).toFixed(0)} s: ${JSON.stringify(seeded)}`);
await net.nexusCaughtUp();
console.error(`Nexus caught up after ${((Date.now() - t) / 1000).toFixed(0)} s`);

const base = (side) => ({ site: sides[side].site, port: sides[side].port, net, cpuRate, latencyMs, out: runsDir });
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
// Attribution rounds apart from the measured ones, which the profiler and the probes would slow.
const PROFILE = Number(process.env.PROFILE ?? 5);
for (let i = 1; i <= PROFILE; i++) {
  await net.churn(CHURN);
  await net.nexusCaughtUp();
  for (const side of i % 2 ? ['local', 'nexus'] : ['nexus', 'local']) {
    const common = { ...base(side), fromProfile: path.join(profiles, `seed-${side}`), profile: path.join(profiles, 'run'), cpuProfile: true, probes: sides[side].probes };
    await runOnce({ ...common, kind: 'newdev', label: `prof.${side}-newdev-${i}` });
    await runOnce({ ...common, kind: 'warm', label: `prof.${side}-warm-${i}` });
  }
}
const rig = { runs: RUNS, cpuRate, latencyMs, churn: CHURN, network: seeded };
let summary = summarize(runsDir, rig);
if (PROFILE > 0) summary += '\n' + attribute(runsDir, { local: sides.local.maps, nexus: sides.nexus.maps }, { prune: true });
fs.writeFileSync(path.join(out, 'summary.md'), summary);
process.exit(0);
