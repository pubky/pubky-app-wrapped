// One measured browser run against a served static export of pubky-app. Kinds:
//   seed    sign in on a fresh profile and keep it as the device the warm runs copy
//   newdev  sign in on a fresh profile (cold, empty storage); t0 is Ring's approval
//   warm    reload /home on a copy of the seed profile; t0 is the navigation start
//   busy    as warm, then open a profile `clickAfterMs` after the first card, back, a post, back
// `cpuProfile` adds a CPU profile of the page from t0 to the run's end, <label>.cpuprofile; `probes` (placed by
// sourcemap.mjs) are breakpoints that never pause and leave `pubky:probe` marks.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { launchChrome, sleep } from './cdp.mjs';

const HERE = path.dirname(new URL(import.meta.url).pathname);
const PAGE_JS = fs.readFileSync(path.join(HERE, 'page.js'), 'utf8');
const WIDTH = 412;
const HEIGHT = 915;
// Home counts as settled once its shown posts have not changed for this long.
const QUIET_MS = 5000;
const OBSERVE_MS = 120000;
const SEED_OBSERVE_MS = 600000;

const SHOWN = `[...document.querySelectorAll('[data-cy="post-card"]')].filter((c) => c.querySelector('[data-cy="post-text"], img, video') && ![...c.querySelectorAll('[data-slot="skeleton"]')].some((e) => !e.closest('[data-testid="network-tags-arriving"]'))).length`;
const PLACEHOLDER = `[...document.querySelectorAll('[data-slot="skeleton"], [data-testid="spinner"]')].filter((e) => !e.closest('[data-testid="network-tags-arriving"]')).some((e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && r.bottom > 0 && r.top < innerHeight; })`;
// A step's content: the page's first content painted. Settled: that and no placeholder in view.
const CONTENT = {
  profile: `location.pathname.startsWith('/profile/') && !!document.querySelector('[data-testid="page-container"] [data-cy="post-card"] [data-cy="post-text"]')`,
  post: `location.pathname.startsWith('/post/') && !!document.querySelector('[data-cy="single-post-card"] [data-cy="post-text"]')`,
  home: `location.pathname.startsWith('/home') && ${SHOWN} > 0`,
};

export async function runOnce({ kind, label, site, port, profile, fromProfile, net, clickAfterMs, cpuRate, latencyMs, out, cpuProfile = false, probes = [] }) {
  const app = `http://localhost:${port}`;
  const server = spawn('python3', [path.join(site, 'serve.py'), '--port', String(port), '--no-browser'], { stdio: 'ignore' });
  await sleep(800);
  if (server.exitCode !== null) throw new Error(`server for ${site} exited: port ${port} taken?`);
  if (kind === 'warm' || kind === 'busy') {
    fs.rmSync(profile, { recursive: true, force: true });
    fs.cpSync(fromProfile, profile, { recursive: true });
    for (const f of ['SingletonLock', 'SingletonSocket', 'SingletonCookie']) fs.rmSync(path.join(profile, f), { force: true });
  } else if (kind !== 'seed' || !fs.existsSync(profile)) {
    fs.rmSync(profile, { recursive: true, force: true });
  }
  const browser = await launchChrome({ profile, port: 9475, width: WIDTH, height: HEIGHT });
  const page = await browser.firstPage();
  const wall0 = Date.now();
  const log = (m) => console.error(`[${label}] ${((Date.now() - wall0) / 1000).toFixed(1)} s ${m}`);
  const r = { label, kind, cpuRate, latencyMs, workers: [] };
  const perf = () => page.eval('Math.round(performance.now())');
  try {
    // Dedicated workers (the store worker in local mode), for their heap. CDP throttles pages only, so they run at 1x.
    const workerSessions = [];
    browser.on(page.sessionId, (method, p) => {
      if (method !== 'Target.attachedToTarget') return;
      if (p.targetInfo.type === 'worker') {
        workerSessions.push(p.sessionId);
        r.workers.push(p.targetInfo.url.slice(-60));
      }
      browser.send('Runtime.runIfWaitingForDebugger', {}, p.sessionId).catch(() => {});
    });
    await page.send('Page.enable');
    await page.send('Runtime.enable');
    await page.send('Network.enable');
    await page.send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: false, flatten: true });
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: PAGE_JS });
    await page.send('Emulation.setDeviceMetricsOverride', { width: WIDTH, height: HEIGHT, deviceScaleFactor: 1, mobile: true });
    await page.send('Network.emulateNetworkConditions', { offline: false, latency: latencyMs, downloadThroughput: -1, uploadThroughput: -1 });
    if (cpuRate > 1) await page.send('Emulation.setCPUThrottlingRate', { rate: cpuRate });
    if (probes.length > 0) {
      await page.send('Debugger.enable');
      for (const p of probes) {
        const urlRegex = encodeURI(p.url).replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + '$';
        await page.send('Debugger.setBreakpointByUrl', { urlRegex, lineNumber: p.line, columnNumber: p.col, condition: p.condition });
      }
    }
    // Every request of the page in wall ms, placed on the page's clock by r.clock; Nexus's counted apart.
    r.nexusRequests = 0;
    r.requests = [];
    const open = new Map();
    page.on((method, p) => {
      if (method === 'Network.requestWillBeSent') {
        if (p.request.url.startsWith('data:')) return;
        if (p.request.url.startsWith('http://localhost:8080/')) r.nexusRequests += 1;
        const e = { url: p.request.url.replace(/^http:\/\/localhost:/, '').slice(0, 140), method: p.request.method, start: Date.now() };
        open.set(p.requestId, e);
        r.requests.push(e);
      } else if (method === 'Network.responseReceived') {
        const e = open.get(p.requestId);
        if (e) [e.status, e.sw] = [p.response.status, p.response.fromServiceWorker || undefined];
      } else if (method === 'Network.loadingFinished' || method === 'Network.loadingFailed') {
        const e = open.get(p.requestId);
        if (e) e.end = Date.now();
      }
    });
    const startProfile = async () => {
      if (!cpuProfile) return;
      await page.send('Profiler.enable');
      await page.send('Profiler.setSamplingInterval', { interval: 1000 });
      await page.send('Profiler.start');
      r.profileStartPerf = await perf();
    };

    if (kind === 'seed' || kind === 'newdev') {
      await signIn(page, app, net, log, async () => {
        r.t0 = await perf();
        await startProfile();
      });
      r.homeS = ((await perf()) - r.t0) / 1000;
    } else {
      await startProfile();
      await page.send('Page.navigate', { url: `${app}/home` });
      r.t0 = 0;
    }

    if (kind === 'busy') {
      const fc = await page.waitFor('window.__feed && window.__feed.firstCard', 60000, 100);
      if (!fc) throw new Error('no first card');
      r.firstCardS = (fc - r.t0) / 1000;
      const now = await perf();
      await sleep(Math.max(0, fc + clickAfterMs - now));
      r.nav = await navigate(page, log);
    } else {
      await observe(page, r, kind, net, log);
      r.heap = await heap(browser, page, workerSessions);
    }
    if (cpuProfile) fs.writeFileSync(path.join(out, `${label}.cpuprofile`), JSON.stringify((await page.send('Profiler.stop')).profile));
    r.clock = { perf: await perf(), wall: Date.now() };
    r.longTasks = await page.eval('window.__longTasks');
    r.marks = await page.eval("performance.getEntriesByType('mark').filter((m) => m.name.startsWith('pubky:')).map((m) => [m.name, Math.round(m.startTime)])");
    r.commits = await page.eval('window.__commits');
  } catch (e) {
    log(`error ${e.stack}`);
    r.error = String(e.stack);
    r.at = await page.eval('location.href + " " + document.body.innerText.slice(0, 200)').catch((x) => x.message);
  } finally {
    r.feed = await page.eval('window.__feed').catch(() => null);
    fs.writeFileSync(path.join(out, `${label}.json`), JSON.stringify(r));
    await browser.close();
    server.kill();
    if (kind !== 'seed') fs.rmSync(profile, { recursive: true, force: true });
  }
  return r;
}

/**
 * Signs in on /sign-in as the viewer, approving the app's request as Pubky Ring would, and resolves on /home.
 * `approved` runs right after the approval.
 */
export async function signIn(page, app, net, log, approved = async () => {}) {
  await page.send('Page.navigate', { url: `${app}/sign-in` });
  await page.waitFor(`document.readyState === 'complete'`, 60000);
  let clicked = false;
  for (let i = 0; i < 120 && !clicked; i++) {
    clicked =
      (await page.click('button[aria-label="Copy authentication link"]:not([disabled])')) ||
      (await page.click('button:not([disabled])', 'Continue with Pubky Ring'));
    if (!clicked) await sleep(500);
  }
  if (!clicked) throw new Error('no sign-in control');
  const authUrl = await page.waitFor('window.__auth', 30000);
  if (!authUrl) throw new Error('no auth link');
  await net.approve(authUrl);
  await approved();
  log('approved');
  const end = Date.now() + 120000;
  while (!(await page.eval('location.pathname').catch(() => '')).startsWith('/home')) {
    if (Date.now() > end) throw new Error(`not on /home after sign-in: ${await page.eval('location.pathname')}`);
    // The social v1 gate asks a grant without the done flag once.
    if (await page.click('#social-migration-confirm-navigation-continue-btn')) log('gate: continue');
    await sleep(250);
  }
}

/** Until Home has been quiet for QUIET_MS after its first card, and in local mode the index's first sync is done. */
async function observe(page, r, kind, net, log) {
  const end = Date.now() + (kind === 'seed' ? SEED_OBSERVE_MS : OBSERVE_MS);
  let savedSince = null;
  let savedCount = 0;
  while (Date.now() < end) {
    await sleep(500);
    const s = await page.eval(`(() => { const f = window.__feed; const m = performance.getEntriesByName('pubky:local index first sync')[0]; return { now: Math.round(performance.now()), first: f.firstCard, last: f.samples.length ? f.samples.at(-1)[0] : null, sync: m ? Math.round(m.startTime) : null, local: !!performance.getEntriesByName('pubky:local index started')[0] }; })()`).catch(() => null);
    if (!s || s.first === null) continue;
    const quiet = s.now - s.last >= QUIET_MS;
    const synced = !s.local || s.sync !== null;
    if (kind === 'seed' && s.local && synced) {
      // The seed device's saved copy is what the new device runs start from: wait until it stops changing.
      const files = (await net.savedFiles()).length;
      if (files !== savedCount) [savedCount, savedSince] = [files, Date.now()];
      if (files > 0 && Date.now() - savedSince > 15000) break;
      continue;
    }
    if (quiet && synced) break;
  }
  r.observedS = ((await page.eval('performance.now()')) - r.t0) / 1000;
  log(`observed ${r.observedS.toFixed(1)} s`);
}

async function heap(browser, page, workerSessions) {
  const used = async (sid) => {
    await browser.send('HeapProfiler.collectGarbage', {}, sid).catch(() => {});
    return (await browser.send('Runtime.getHeapUsage', {}, sid).catch(() => null))?.usedSize ?? null;
  };
  const workers = [];
  for (const sid of workerSessions) workers.push(await used(sid));
  return { page: await used(page.sessionId), workers };
}

/** Home to a profile, back, to a post, back: each step from the input to its content, and the route's commit. */
async function navigate(page, log) {
  const steps = [];
  const wait = (cond) =>
    page.eval(`new Promise((resolve) => { const t0 = window.__navAt ?? performance.now(); let ms = null; const check = () => { const now = performance.now(); const ok = ${cond}; if (ok && ms === null) ms = Math.round(now - t0); if (ok && !(${PLACEHOLDER})) resolve({ ms, settled: Math.round(now - t0), at: Math.round(t0) }); else if (now - t0 > 30000) resolve({ ms, settled: null, at: Math.round(t0), path: location.pathname }); else requestAnimationFrame(check); }; requestAnimationFrame(check); })`);
  const commitAfter = (at) =>
    page.eval(`(() => { const c = window.__commits.find(([t, p]) => t >= ${at} && !p.startsWith('/home')); return c ? c[0] - ${at} : null; })()`);
  for (const kind of ['profile', 'post']) {
    const target = await page.eval(`(() => { const cards = [...document.querySelectorAll('[data-cy="post-card"]')].filter((c) => { const r = c.getBoundingClientRect(); return r.width > 0 && r.top >= 60 && r.top < innerHeight - 120; }); for (const c of cards) { const e = ${kind === 'post' ? `c.querySelector('[data-cy="post-text"]')` : `[...c.querySelectorAll('a[href^="/profile/"]')].find((a) => a.getAttribute('href').length > 12 && a.getBoundingClientRect().width > 0)`}; if (!e) continue; const r = e.getBoundingClientRect(); const y = Math.round(r.top + Math.min(r.height / 2, 10)); for (let x = Math.round(r.left + 4); x < r.right - 2; x += 12) { const h = document.elementFromPoint(x, y); if (h && e.contains(h)${kind === 'post' ? ` && !h.closest('a, button')` : ''}) return { x, y }; } } return null; })()`);
    if (!target) {
      steps.push({ step: kind, ms: null, path: 'no target' });
      continue;
    }
    await page.eval(`window.__navAt = null; addEventListener('pointerdown', () => { window.__navAt = performance.now(); }, { capture: true, once: true }); true`);
    await page.tap(target);
    const s = await wait(CONTENT[kind]);
    s.routeCommit = await commitAfter(s.at);
    steps.push({ step: kind, ...s });
    log(`${kind} ${s.ms} ms, route commit ${s.routeCommit} ms`);
    await sleep(2000);
    await page.eval('window.__navAt = performance.now(); history.back(); true');
    steps.push({ step: `home after ${kind}`, ...(await wait(CONTENT.home)) });
    await sleep(2000);
    await page.eval('window.scrollTo(0, 0)');
    await sleep(500);
  }
  return steps;
}
