// Medians and spreads of the runs in a directory, as Markdown, plus results.json beside it.
//   node summary.mjs <runs-dir>
import fs from 'node:fs';
import path from 'node:path';

const median = (v) => {
  const s = v.filter((x) => typeof x === 'number').sort((a, b) => a - b);
  if (s.length === 0) return null;
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
};

/** Home's fill after the first card: when it last changed, how often its size changed, how often what it shows did. */
function fill(r) {
  const f = r.feed;
  if (!f || f.firstCard === null) return {};
  const after = f.samples.filter(([t]) => t >= f.firstCard);
  let sizeChanges = 0;
  for (let i = 1; i < after.length; i++) if (after[i][1].length !== after[i - 1][1].length) sizeChanges++;
  return {
    settleS: (after.at(-1)[0] - r.t0) / 1000,
    sizeChanges,
    listChanges: after.length - 1,
    finalSize: after.at(-1)[1].length,
  };
}

function longTasks(r) {
  const lt = (r.longTasks ?? []).filter(([start]) => start >= r.t0);
  return { totalMs: lt.reduce((a, [, d]) => a + d, 0), maxMs: lt.reduce((a, [, d]) => Math.max(a, d), 0) };
}

const mark = (r, name) => {
  const m = (r.marks ?? []).find(([n]) => n === `pubky:${name}`);
  return m ? (m[1] - r.t0) / 1000 : null;
};

/** One row of numbers per run, by the metric names the tables use. */
function metrics(r) {
  const m = {};
  if (r.kind === 'newdev' || r.kind === 'warm') {
    const fc = r.feed?.firstCard;
    m.firstCardS = fc ? (fc - r.t0) / 1000 : null;
    if (r.kind === 'newdev') m.homeS = r.homeS ?? null;
    const f = fill(r);
    Object.assign(m, { settleS: f.settleS, sizeChanges: f.sizeChanges, listChanges: f.listChanges, finalSize: f.finalSize });
    m.syncS = mark(r, 'local index first sync');
    m.readyS = mark(r, 'local index ready');
    m.bootstrapS = mark(r, 'bootstrap done');
    const lt = longTasks(r);
    m.longTaskTotalMs = lt.totalMs;
    m.longTaskMaxMs = lt.maxMs;
    m.heapPageMB = r.heap?.page ? r.heap.page / 2 ** 20 : null;
    m.heapWorkersMB = r.heap ? r.heap.workers.reduce((a, b) => a + (b ?? 0), 0) / 2 ** 20 : null;
  } else if (r.kind === 'busy') {
    m.firstCardS = r.firstCardS ?? null;
    for (const s of r.nav ?? []) {
      const k = s.step.replace(/ /g, '_');
      m[`${k}Ms`] = s.ms;
      if (s.routeCommit !== undefined) m[`${k}RouteCommitMs`] = s.routeCommit;
    }
    const steps = ['profile', 'home_after_profile', 'post', 'home_after_post'].map((k) => m[`${k}Ms`]);
    m.navTotalMs = steps.every((x) => typeof x === 'number') ? steps.reduce((a, b) => a + b, 0) : null;
  }
  m.nexusRequests = r.nexusRequests;
  m.error = r.error ? r.error.split('\n')[0] : undefined;
  return m;
}

const ROWS = [
  ['newdev', 'firstCardS', 'new device: approval to first card, s', 2],
  ['newdev', 'homeS', 'new device: approval to /home, s', 2],
  ['newdev', 'bootstrapS', 'new device: approval to bootstrap done, s', 2],
  ['newdev', 'readyS', 'new device: approval to local index ready, s', 2],
  ['newdev', 'settleS', 'new device: Home settled (5 s quiet), s', 1],
  ['newdev', 'sizeChanges', 'new device: Home size changes after the first card', 0],
  ['newdev', 'listChanges', 'new device: Home shown-list changes after the first card', 0],
  ['newdev', 'syncS', 'new device: index first sync done, s', 1],
  ['newdev', 'longTaskTotalMs', 'new device: long tasks total, ms', 0],
  ['newdev', 'longTaskMaxMs', 'new device: long task max, ms', 0],
  ['newdev', 'heapPageMB', 'new device: page JS heap after settle, MB', 1],
  ['newdev', 'heapWorkersMB', 'new device: workers JS heap after settle, MB', 1],
  ['warm', 'firstCardS', 'warm reload: first card, s', 2],
  ['warm', 'readyS', 'warm reload: local index ready, s', 2],
  ['warm', 'settleS', 'warm reload: Home settled (5 s quiet), s', 1],
  ['warm', 'sizeChanges', 'warm reload: Home size changes after the first card', 0],
  ['warm', 'listChanges', 'warm reload: Home shown-list changes after the first card', 0],
  ['warm', 'syncS', 'warm reload: index first sync done, s', 1],
  ['warm', 'longTaskTotalMs', 'warm reload: long tasks total, ms', 0],
  ['warm', 'longTaskMaxMs', 'warm reload: long task max, ms', 0],
  ['warm', 'heapPageMB', 'warm reload: page JS heap after settle, MB', 1],
  ['warm', 'heapWorkersMB', 'warm reload: workers JS heap after settle, MB', 1],
  ['busy1', 'profileRouteCommitMs', 'busy click 1 s after first card: route commit, ms', 0],
  ['busy1', 'profileMs', 'busy click 1 s after first card: profile content, ms', 0],
  ['busy8', 'profileRouteCommitMs', 'busy click 8 s after first card: route commit, ms', 0],
  ['busy8', 'profileMs', 'nav: Home to profile content, ms', 0],
  ['busy8', 'home_after_profileMs', 'nav: profile back to Home, ms', 0],
  ['busy8', 'postMs', 'nav: Home to post content, ms', 0],
  ['busy8', 'postRouteCommitMs', 'nav: post route commit, ms', 0],
  ['busy8', 'home_after_postMs', 'nav: post back to Home, ms', 0],
  ['busy8', 'navTotalMs', 'nav: four steps summed, ms', 0],
];

export function summarize(dir, rig = {}) {
  const runs = fs
    .readdirSync(dir)
    .filter((f) => f.endsWith('.json'))
    .map((f) => JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8')))
    .filter((r) => r.kind !== 'seed' && !r.label.startsWith('prof.'));
  const by = {};
  for (const r of runs) {
    const [side, kind] = r.label.split('-');
    ((by[side] ??= {})[kind] ??= []).push({ label: r.label, ...metrics(r) });
  }
  const cell = (side, kind, key, digits) => {
    const v = (by[side]?.[kind] ?? []).map((m) => m[key]).filter((x) => typeof x === 'number');
    if (v.length === 0) return 'n/a';
    const f = (x) => x.toFixed(digits);
    return `${f(median(v))} (${f(Math.min(...v))} to ${f(Math.max(...v))}, n=${v.length})`;
  };
  const ratio = (kind, key) => {
    const l = median((by.local?.[kind] ?? []).map((m) => m[key]));
    const n = median((by.nexus?.[kind] ?? []).map((m) => m[key]));
    return l !== null && n ? (l / n).toFixed(2) : '';
  };
  const lines = [
    '## pubky-app local index against its Nexus twin',
    '',
    `Rig: ${JSON.stringify(rig)}`,
    '',
    'Median (min to max, n). Ratio is median local over median Nexus.',
    '',
    '| metric | local | Nexus | local / Nexus |',
    '|---|---|---|---:|',
    ...ROWS.map(([kind, key, name, d]) => `| ${name} | ${cell('local', kind, key, d)} | ${cell('nexus', kind, key, d)} | ${ratio(kind, key)} |`),
  ];
  const errors = runs.filter((r) => r.error).map((r) => `- ${r.label}: ${r.error.split('\n')[0]}`);
  if (errors.length) lines.push('', 'Failed runs:', ...errors);
  const nx = (by.local ? Object.values(by.local).flat() : []).reduce((a, m) => a + (m.nexusRequests ?? 0), 0);
  lines.push('', `Nexus requests made by local runs: ${nx}.`, '');
  fs.writeFileSync(path.join(dir, '..', 'results.json'), JSON.stringify({ rig, runs: by }, null, 1));
  return lines.join('\n');
}

if (process.argv[1] === new URL(import.meta.url).pathname) {
  process.stdout.write(summarize(path.resolve(process.argv[2])));
}
