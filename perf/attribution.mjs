// Where the time from t0 to the first card goes, per side: milestones of the attribution runs (network, marks, probes,
// React commits, Home's display states) and the page's CPU between them, by what ran, from their profiles.
//   node attribution.mjs <runs-dir> <local-site> <nexus-site>
import fs from 'node:fs';
import path from 'node:path';
import { loadMaps, open, originalAt } from './sourcemap.mjs';

const median = (v) => {
  const s = v.filter((x) => typeof x === 'number' && Number.isFinite(x)).sort((a, b) => a - b);
  if (s.length === 0) return null;
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
};

/** A Nexus route as both builds spell it, whatever the origin. */
const routeOf = (url) => {
  const i = url.indexOf('/v1/');
  return i < 0 ? url : url.slice(i, i + 100);
};
const HOME_STREAM = /\/v1\/stream\/posts\/keys\?source=(?!author|post_replies)/;
const BY_IDS = /\/v1\/stream\/posts\/by_ids/;

/** Milestones of one run, ms from its t0. */
export function milestones(r) {
  const t0 = r.t0;
  const off = r.clock.wall - r.clock.perf;
  const reqs = r.requests.map((e) => ({ ...e, s: e.start - off - t0, e: e.end === undefined ? null : e.end - off - t0 }));
  const marks = (r.marks ?? []).map(([n, t]) => [n.replace(/^pubky:/, ''), t - t0]);
  const mark = (name) => marks.find(([n]) => n === name)?.[1] ?? null;
  const probes = marks
    .filter(([n]) => n.startsWith('probe '))
    .map(([n, t]) => {
      const rest = n.slice(6);
      const known = ['local first answer', 'local page wait', 'local answer', 'nexus answer', 'local hints', 'index request', 'index admitted', 'home reach check', 'users persisted', 'posts persisted', 'ask', 'decode', 'decoded', 'hydrate answered', 'hydrate files done', 'hydrate posts stored', 'hydrate done', 'card fetch', 'live delivered'];
      const name = known.find((k) => rest === k || rest.startsWith(`${k} `)) ?? rest;
      return { name, detail: rest.slice(name.length + 1), t };
    });
  const probe = (name, pred = () => true, after = -Infinity) => probes.find((p) => p.name === name && p.t >= after && pred(p.detail))?.t ?? null;
  const lastProbe = (name, before = Infinity) => probes.filter((p) => p.name === name && p.t <= before).at(-1)?.t ?? null;
  const reqEnd = (pred, after = -Infinity) => reqs.find((e) => e.method !== 'OPTIONS' && e.s >= after && pred(e.url))?.e ?? null;
  const m = {};
  m['first commit'] = (r.commits ?? []).find(([t]) => t >= t0)?.[0] - t0;
  if (Number.isNaN(m['first commit'])) m['first commit'] = null;
  m['session granted'] = r.kind === 'newdev' ? reqEnd((u) => u.includes('/auth/grant/session')) : null;
  m['gate passed'] = mark('gate passed');
  m['bootstrap done'] = mark('bootstrap done');
  const commit = (r.commits ?? []).find(([t, p]) => t >= t0 && p.startsWith('/home'));
  m['home route committed'] = commit ? commit[0] - t0 : null;
  const local = r.label.includes('local');
  const firstCardAt = r.feed?.firstCard ? r.feed.firstCard - t0 : Infinity;
  const homeAsks = probes.filter((p) => p.name === 'ask' && HOME_STREAM.test(p.detail));
  m['home stream first asked'] = homeAsks[0]?.t ?? null;
  m['home default reach applied'] = probe('home reach network');
  m['home reach counts loaded'] = probe('home reach check', (d) => d === 'false');
  // The source the first card came from: that of the last Home read before it, first asked when.
  const shownSource = /source=(\w+)/.exec(homeAsks.filter((p) => p.t <= firstCardAt).at(-1)?.detail ?? '')?.[1];
  const homeAsk = homeAsks.find((p) => p.detail.includes(`source=${shownSource}&`));
  m['home stream asked'] = homeAsk?.t ?? null;
  const homeRoute = homeAsk ? routeOf(homeAsk.detail) : null;
  const answerOf = (route, after) => probe(local ? 'local answer' : 'nexus answer', (d) => routeOf(d) === route, after);
  m['home stream answered'] = homeAsk ? answerOf(homeRoute, homeAsk.t) : null;
  const postsAsk = homeAsk ? probes.find((p) => p.name === 'ask' && BY_IDS.test(p.detail) && p.t >= homeAsk.t) : null;
  m['home posts asked'] = postsAsk?.t ?? null;
  m['home posts answered'] = postsAsk ? answerOf(routeOf(postsAsk.detail), postsAsk.t) : null;
  const states = r.feed?.states ?? [];
  m['first-run note shown'] = (states.find(([, s]) => s === 'first-run')?.[0] ?? t0 - 1) - t0;
  if (m['first-run note shown'] < 0) m['first-run note shown'] = null;
  const cards = states.find(([, s]) => s.startsWith('cards'));
  m['cards mounted'] = cards ? cards[0] - t0 : null;
  m['first card'] = r.feed?.firstCard ? r.feed.firstCard - t0 : null;
  // Home's page hydration, and the last delivery of the shared live reads before the first card, with its batch.
  const asked = m['home posts asked'] ?? Infinity;
  for (const step of ['hydrate answered', 'hydrate files done', 'hydrate posts stored', 'hydrate done']) m[`home ${step}`] = probe(step, undefined, asked);
  const shownAt = m['first card'] ?? Infinity;
  m['last live delivery before first card'] = lastProbe('live delivered', shownAt);
  m['its batch opened'] = m['last live delivery before first card'] === null ? null : lastProbe('live batch opened', m['last live delivery before first card']);
  // Reads a card made that missed locally and fetched, from Home's first ask to the first card, by kind.
  const fetches = probes.filter((p) => p.name === 'card fetch' && p.t >= (m['home stream first asked'] ?? Infinity) && p.t <= shownAt);
  m.cardFetches = Object.entries(Object.groupBy(fetches, (p) => p.detail.split(',')[0])).map(([k, v]) => `${k} ${v.length}`).join(', ');
  m['bootstrap answer'] = probe('bootstrap answer');
  m['bootstrap stored'] = probe('bootstrap stored');
  const answered = m['bootstrap answer'] ?? Infinity;
  for (const step of ['bootstrap files fetched', 'notifications persisted', 'users persisted', 'posts tx asked', 'posts tx entered', 'posts tx read', 'posts tx writes', 'posts persisted', 'bootstrap kept newer']) {
    m[step] = probe(step, undefined, answered);
  }
  m.shownSource = shownSource ?? null;
  if (local) {
    m['index started'] = mark('local index started');
    m['saved list read'] = reqEnd((u) => /\/index\/.*\/d\/\?limit/.test(u));
    m['hot read'] = reqEnd((u) => /\/index\/.*\/hot$/.test(u));
    // The account's index only: a visitor's ran before the sign-in.
    const since = m['index started'] ?? 0;
    m['first decode'] = probe('decode', undefined, since);
    const decoded = probe('decoded', undefined, since) ?? Infinity;
    for (const step of ['apply plan', 'apply batch', 'apply commit', 'apply committed']) m[`hot ${step}`] = probe(step, undefined, decoded);
    m['saved hot applied'] = probe('saved hot applied', undefined, since);
    m['build start'] = probe('build start', undefined, since);
    m['build members read'] = probe('build members read', undefined, since);
    m['build snapshot read'] = probe('build snapshot read', undefined, since);
    m['build derived'] = probe('build derived', undefined, since);
    m['build combined'] = probe('build combined', undefined, since);
    m['index ready'] = mark('local index ready');
    const ready = m['index ready'] ?? Infinity;
    const files = reqs.filter((e) => e.method === 'GET' && /\/index\/.*\/d\/[^?]+$/.test(e.url) && e.s < ready);
    m['saved files read'] = files.length ? Math.max(...files.map((e) => e.e ?? e.s)) : null;
    m['last decoded before ready'] = lastProbe('decoded', ready);
    m['last build start before ready'] = lastProbe('build start', ready);
    m['home index request'] = homeAsk ? probe('index request', (d) => routeOf(d) === homeRoute, homeAsk.t) : null;
    m['home index admitted'] = homeAsk ? probe('index admitted', (d) => routeOf(d) === homeRoute, homeAsk.t) : null;
    m['home page waits'] = homeAsk ? probe('local page wait', (d) => routeOf(d) === homeRoute, homeAsk.t) : null;
    m['first sync'] = mark('local index first sync');
    m.n = {
      savedFiles: files.length,
      buildsBeforeReady: probes.filter((p) => p.name === 'build start' && p.t >= since && p.t <= ready).length,
      buildsBeforeFirstCard: probes.filter((p) => p.name === 'build start' && p.t >= since && p.t <= (m['first card'] ?? Infinity)).length,
      decodesBeforeReady: probes.filter((p) => p.name === 'decode' && p.t >= since && p.t <= ready).length,
      homeAnswersBeforeFirstCard: probes.filter((p) => p.name === 'local answer' && HOME_STREAM.test(p.detail) && p.t <= (m['first card'] ?? Infinity)).length,
    };
  }
  m.asks = probes.filter((p) => p.name === 'ask').slice(0, 40).map((p) => [p.t, routeOf(p.detail).slice(0, 60)]);
  return m;
}

/** The category of a profile node, from its whole stack. */
function categorize(stack) {
  const leaf = stack[0];
  if (leaf.fn === '(idle)') return 'idle';
  if (leaf.fn === '(garbage collector)') return 'gc';
  if (leaf.fn === '(program)') return 'program';
  const has = (re) => stack.some((f) => f.src && re.test(f.src));
  // The indexer package as the app bundles it.
  if (has(/@synonymdev\/pubky-indexer\/dist\//)) {
    if (has(/pubky-indexer\/dist\/(savedIndex|indexFile|indexSealer|runtime\.saved)/)) return 'index: saved files';
    if (has(/pubky-indexer\/dist\/social\/(queries\/|nexusRouter)/)) return 'index: queries';
    if (has(/pubky-indexer\/dist\/crawler/)) return 'index: crawl';
    return 'index: view build, other';
  }
  if (has(/node_modules\/dexie\//)) return 'dexie';
  if (has(/(react-dom|scheduler)\//)) return 'react';
  if (has(/^webpack\//)) return 'module load';
  if (has(/^src\//)) return 'app, outside react';
  if (stack.some((f) => f.src)) return 'libraries';
  return 'unmapped JS';
}

/** Per sample: [ms from t0, duration ms, category, leaf label]. */
function samplesOf(r, profile, maps) {
  const byId = new Map(profile.nodes.map((n) => [n.id, n]));
  const parent = new Map();
  for (const n of profile.nodes) for (const c of n.children ?? []) parent.set(c, n.id);
  const frames = new Map();
  const frameOf = (n) => {
    if (frames.has(n.id)) return frames.get(n.id);
    const cf = n.callFrame;
    let src = null;
    let name = cf.functionName;
    if (cf.url) {
      let rel = null;
      try {
        rel = decodeURI(new URL(cf.url).pathname);
      } catch {}
      const entry = rel && maps.get(rel);
      if (entry) {
        const o = originalAt(open(entry), cf.lineNumber, cf.columnNumber);
        if (o) {
          src = o.source.replace(/^.*?(node_modules\/)/, '$1');
          name = `${src}:${o.line + 1} ${o.name ?? cf.functionName ?? ''}`.trim();
        }
      }
    }
    const f = { fn: cf.functionName, src, name };
    frames.set(n.id, f);
    return f;
  };
  const cats = new Map();
  const catOf = (id) => {
    if (cats.has(id)) return cats.get(id);
    const stack = [];
    for (let x = id; x !== undefined; x = parent.get(x)) stack.push(frameOf(byId.get(x)));
    const v = [categorize(stack), stack[0].name];
    cats.set(id, v);
    return v;
  };
  const out = [];
  let t = profile.startTime;
  const zero = profile.startTime;
  for (let i = 0; i < profile.samples.length; i++) {
    t += profile.timeDeltas[i];
    const dt = (profile.timeDeltas[i + 1] ?? 0) / 1000;
    const at = (t - zero) / 1000 + r.profileStartPerf - r.t0;
    const [cat, leaf] = catOf(profile.samples[i]);
    out.push([at, dt, cat, leaf]);
  }
  return out;
}

const COMMON = [
  'first commit',
  'session granted',
  'gate passed',
  'bootstrap done',
  'home route committed',
  'home stream first asked',
  'home stream asked',
  'home stream answered',
  'home posts asked',
  'home posts answered',
  'cards mounted',
  'home hydrate done',
  'last live delivery before first card',
  'first card',
];
const BOTH_EXTRA = [
  'home hydrate answered',
  'home hydrate files done',
  'home hydrate posts stored',
  'its batch opened',
  'bootstrap answer',
  'bootstrap files fetched',
  'notifications persisted',
  'users persisted',
  'posts tx asked',
  'posts tx entered',
  'posts tx read',
  'posts tx writes',
  'posts persisted',
  'bootstrap stored',
  'bootstrap kept newer',
  'home reach counts loaded',
  'home default reach applied',
];
const LOCAL_ONLY = [
  'index started',
  'saved list read',
  'hot read',
  'first decode',
  'saved files read',
  'last decoded before ready',
  'hot apply plan',
  'hot apply batch',
  'hot apply commit',
  'hot apply committed',
  'saved hot applied',
  'build start',
  'build members read',
  'build snapshot read',
  'build derived',
  'build combined',
  'last build start before ready',
  'index ready',
  'home index request',
  'home index admitted',
  'home page waits',
  'first-run note shown',
  'first sync',
];

/** Windows between the common milestones a run has, in order: [from, to, label]. */
function windowsOf(m) {
  const points = [['t0', 0], ...COMMON.filter((k) => typeof m[k] === 'number').map((k) => [k, m[k]])];
  const w = [];
  for (let i = 1; i < points.length; i++) w.push([points[i - 1][1], Math.max(points[i - 1][1], points[i][1]), `${points[i - 1][0]} to ${points[i][0]}`]);
  return w;
}

export function attribute(runsDir, mapsBySide, { prune = false } = {}) {
  const runs = fs
    .readdirSync(runsDir)
    .filter((f) => f.startsWith('prof.') && f.endsWith('.json'))
    .map((f) => JSON.parse(fs.readFileSync(path.join(runsDir, f), 'utf8')))
    .filter((r) => !r.error && r.kind !== 'seed');
  const groups = {};
  for (const r of runs) {
    const [side, kind] = r.label.slice(5).split('-');
    const m = milestones(r);
    const cpu = {};
    const prof = path.join(runsDir, `${r.label}.cpuprofile`);
    if (fs.existsSync(prof) && typeof r.profileStartPerf === 'number') {
      const samples = samplesOf(r, JSON.parse(fs.readFileSync(prof, 'utf8')), mapsBySide[side]);
      for (const [from, to, label] of windowsOf(m)) {
        const c = (cpu[label] = { ms: to - from, cats: {}, top: {} });
        for (const [at, dt, cat, leaf] of samples) {
          if (at < from || at >= to) continue;
          c.cats[cat] = (c.cats[cat] ?? 0) + dt;
          if (cat !== 'idle') c.top[leaf] = (c.top[leaf] ?? 0) + dt;
        }
        c.top = Object.fromEntries(Object.entries(c.top).sort((a, b) => b[1] - a[1]).slice(0, 12));
      }
      // One profile per side and kind is kept for reading by hand.
      if (prune && !r.label.endsWith('-1')) fs.rmSync(prof);
    }
    ((groups[kind] ??= {})[side] ??= []).push({ label: r.label, m, cpu });
  }
  fs.writeFileSync(path.join(runsDir, '..', 'attribution.json'), JSON.stringify(groups, null, 1));

  const f0 = (x) => (x === null ? 'n/a' : Math.round(x).toString());
  const cellOf = (list, get) => {
    const v = list.map(get).filter((x) => typeof x === 'number');
    return v.length ? `${f0(median(v))} (${f0(Math.min(...v))} to ${f0(Math.max(...v))})` : 'n/a';
  };
  const lines = ['## Attribution: t0 to the first card', '', 'Attribution runs (profiled and probed, outside the medians above). Median (min to max) ms from t0.'];
  for (const kind of ['newdev', 'warm']) {
    const g = groups[kind];
    if (!g) continue;
    const L = g.local ?? [];
    const N = g.nexus ?? [];
    lines.push('', `### ${kind === 'newdev' ? 'New device (t0 approval)' : 'Warm reload (t0 navigation)'}, local n=${L.length}, Nexus n=${N.length}`, '');
    lines.push('| milestone | local | Nexus | local - Nexus |', '|---|---|---|---:|');
    for (const k of COMMON) {
      const l = median(L.map((x) => x.m[k]));
      const n = median(N.map((x) => x.m[k]));
      lines.push(`| ${k} | ${cellOf(L, (x) => x.m[k])} | ${cellOf(N, (x) => x.m[k])} | ${l !== null && n !== null ? f0(l - n) : ''} |`);
    }
    for (const k of BOTH_EXTRA) {
      const l = median(L.map((x) => x.m[k]));
      const n = median(N.map((x) => x.m[k]));
      lines.push(`| ${k} | ${cellOf(L, (x) => x.m[k])} | ${cellOf(N, (x) => x.m[k])} | ${l !== null && n !== null ? f0(l - n) : ''} |`);
    }
    for (const k of LOCAL_ONLY) lines.push(`| ${k} | ${cellOf(L, (x) => x.m[k])} | | |`);
    lines.push('', `Card reads that missed and fetched before the first card: local ${L.map((x) => x.m.cardFetches || 'none').join('; ')}; Nexus ${N.map((x) => x.m.cardFetches || 'none').join('; ')}.`);
    lines.push('', `Home's first card came from source: local ${L.map((x) => x.m.shownSource).join(', ')}; Nexus ${N.map((x) => x.m.shownSource).join(', ')}.`);
    const ns = L.map((x) => x.m.n).filter(Boolean);
    if (ns.length) lines.push('', `Local counts (median): ${Object.keys(ns[0]).map((k) => `${k} ${median(ns.map((n) => n[k]))}`).join(', ')}.`);
    // Window by window, the page's CPU by category.
    const labels = [...new Set([...L, ...N].flatMap((x) => Object.keys(x.cpu)))];
    const order = (label) => COMMON.indexOf(label.split(' to ')[1]);
    labels.sort((a, b) => order(a) - order(b));
    const cats = [...new Set([...L, ...N].flatMap((x) => Object.values(x.cpu).flatMap((c) => Object.keys(c.cats))))].sort();
    if (labels.length) {
      lines.push('', 'Page CPU between milestones, ms (median per run; windows a run lacks are left out of its median).', '');
      lines.push(`| window | side | length | ${cats.join(' | ')} |`, `|---|---|---:|${cats.map(() => '---:').join('|')}|`);
      for (const label of labels) {
        for (const [side, list] of [['local', L], ['Nexus', N]]) {
          const has = list.filter((x) => x.cpu[label]);
          if (!has.length) continue;
          lines.push(`| ${label} | ${side} | ${f0(median(has.map((x) => x.cpu[label].ms)))} | ${cats.map((c) => f0(median(has.map((x) => x.cpu[label].cats[c] ?? 0)))).join(' | ')} |`);
        }
      }
    }
  }
  return lines.join('\n') + '\n';
}

if (process.argv[1] === new URL(import.meta.url).pathname) {
  const [runsDir, siteL, siteN] = process.argv.slice(2).map((p) => path.resolve(p));
  const maps = (site) => (site ? loadMaps(path.join(site, 'maps'), path.join(site, 'app')) : new Map());
  process.stdout.write(attribute(runsDir, { local: maps(siteL), nexus: maps(siteN) }));
}
