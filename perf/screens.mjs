// Pictures of the local index's sync UI: the header indicator and its open details in each state the test stack
// reaches, the Network settings page section by section and the read source card, in both themes at a desktop and a
// phone width.
//   node screens.mjs <out-dir> <local-site> <nexus-local-site>
// The local site reads the local index alone; the nexus-local one offers both sources, which shows the read source card.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { launchChrome, sleep } from './cdp.mjs';
import { createNetwork } from './network.mjs';
import { signIn } from './run.mjs';

const [out, siteLocal, siteBoth] = process.argv.slice(2).map((p) => path.resolve(p));
const profiles = path.join(out, '..', 'screen-profiles');
fs.mkdirSync(out, { recursive: true });

const WIDTHS = {
  desktop: { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false },
  phone: { width: 390, height: 844, deviceScaleFactor: 2, mobile: true },
};
const THEMES = ['dark', 'light'];
const SECTIONS = ['reach', 'history', 'storage', 'saved-copy', 'activity', 'what-works', 'developer'];
const SYNC = '[data-testid="network-sync"]';
const DETAILS = '[data-testid="network-sync-details"]';
const t0 = Date.now();
const log = (m) => console.error(`${((Date.now() - t0) / 1000).toFixed(0)} s ${m}`);
const shots = [];

async function open(site, port, name) {
  const server = spawn('python3', [path.join(site, 'serve.py'), '--port', String(port), '--no-browser'], { stdio: 'ignore' });
  await sleep(800);
  const profile = path.join(profiles, name);
  fs.rmSync(profile, { recursive: true, force: true });
  const browser = await launchChrome({ profile, port: 9475, ...WIDTHS.desktop });
  const page = await browser.firstPage();
  await page.send('Page.enable');
  await page.send('Runtime.enable');
  await page.send('Network.enable');
  await page.send('Page.addScriptToEvaluateOnNewDocument', { source: fs.readFileSync(path.join(path.dirname(new URL(import.meta.url).pathname), 'page.js'), 'utf8') });
  await page.send('Emulation.setDeviceMetricsOverride', WIDTHS.desktop);
  return { app: `http://localhost:${port}`, page, close: async () => (await browser.close(), server.kill()) };
}

const setTheme = (page, theme) =>
  page.eval(`localStorage.setItem('pubky-theme', '${theme}'); dispatchEvent(new StorageEvent('storage', { key: 'pubky-theme', newValue: '${theme}' })); true`);

const rectOf = (page, selector) =>
  page.eval(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return null; const r = e.getBoundingClientRect(); return r.width > 0 ? { x: r.left + scrollX, y: r.top + scrollY, width: r.width, height: r.height } : null; })()`);

/** A PNG of the page, cut to `clip` in CSS pixels of the document when given. */
async function capture(page, file, clip, beyond = true) {
  const params = { format: 'png', captureBeyondViewport: beyond };
  if (clip) params.clip = { x: Math.max(0, clip.x), y: Math.max(0, clip.y), width: clip.width, height: clip.height, scale: 1 };
  const { data } = await page.send('Page.captureScreenshot', params);
  fs.writeFileSync(path.join(out, file), Buffer.from(data, 'base64'));
  shots.push(file);
  log(`shot ${file}`);
}

const around = (rects, pad, viewport) => {
  const x = Math.min(...rects.map((r) => r.x)) - pad;
  const y = Math.min(...rects.map((r) => r.y)) - pad;
  const right = Math.max(...rects.map((r) => r.x + r.width)) + pad;
  const bottom = Math.max(...rects.map((r) => r.y + r.height)) + pad;
  return viewport.mobile
    ? { x: 0, y: 0, width: viewport.width, height: Math.min(bottom, viewport.height) }
    : { x, y, width: right - x, height: bottom - y };
};

async function escape(page) {
  for (const type of ['keyDown', 'keyUp']) await page.send('Input.dispatchKeyEvent', { type, key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
}

/** The indicator closed, its header row, then open with its details, in every theme and width. */
async function indicator(page, state) {
  for (const [width, viewport] of Object.entries(WIDTHS)) {
    await page.send('Emulation.setDeviceMetricsOverride', viewport);
    for (const theme of THEMES) {
      await setTheme(page, theme);
      await escape(page);
      // The header and the details sit at the top of the viewport.
      await page.eval('scrollTo(0, 0)');
      if (!(await page.waitFor(`!!document.querySelector('${SYNC}')`, 20000))) {
        log(`${state}: no indicator at ${width}`);
        continue;
      }
      await sleep(700);
      const ring = await rectOf(page, SYNC);
      // The header row: the indicator's nearest ancestor that spans most of the width.
      const header = await page.eval(`(() => { for (let e = document.querySelector('${SYNC}'); e; e = e.parentElement) { const r = e.getBoundingClientRect(); if (r.width >= innerWidth * 0.6 && r.height < 160) return { x: r.left, y: r.top + scrollY, width: r.width, height: r.height }; } return null; })()`);
      // Header and details are fixed to the viewport: a capture beyond it would move them.
      await capture(page, `${state}-header-${theme}-${width}.png`, header ?? around([ring], 24, viewport), false);
      // A render while it opens can close it again: open until it stays.
      let details = null;
      for (let tries = 0; tries < 3 && !details; tries++) {
        if (!(await rectOf(page, DETAILS))) await page.click(SYNC);
        await sleep(900);
        details = await rectOf(page, DETAILS);
      }
      if (!details) {
        log(`${state}: details did not open at ${width} ${theme}`);
        continue;
      }
      await capture(page, `${state}-panel-${theme}-${width}.png`, around([ring, details], 16, viewport), false);
      await escape(page);
    }
  }
  await page.send('Emulation.setDeviceMetricsOverride', WIDTHS.desktop);
  await setTheme(page, 'dark');
}

const stateIs = (page, attribute, value, ms) => page.waitFor(`document.querySelector('${SYNC}')?.getAttribute('${attribute}') === '${value}'`, ms, 250);

async function sections(page, app) {
  await page.send('Page.navigate', { url: `${app}/settings/network` });
  if (!(await page.waitFor(`!!document.querySelector('[data-testid="network-section-developer"]')`, 60000))) throw new Error('no network sections');
  for (const [width, viewport] of Object.entries(WIDTHS)) {
    await page.send('Emulation.setDeviceMetricsOverride', viewport);
    for (const theme of THEMES) {
      await setTheme(page, theme);
      await sleep(1000);
      for (const id of SECTIONS) {
        const rect = await rectOf(page, `[data-testid="network-section-${id}"]`);
        if (rect) await capture(page, `settings-${id}-${theme}-${width}.png`, around([rect], 8, { ...viewport, mobile: false }));
        else log(`no section ${id}`);
      }
    }
  }
  await page.send('Emulation.setDeviceMetricsOverride', WIDTHS.desktop);
  await setTheme(page, 'dark');
}

async function readSource(page, label) {
  for (const [width, viewport] of Object.entries(WIDTHS)) {
    await page.send('Emulation.setDeviceMetricsOverride', viewport);
    for (const theme of THEMES) {
      await setTheme(page, theme);
      await sleep(800);
      const rect = await rectOf(page, '[data-testid="network-read-source"]');
      if (rect) await capture(page, `read-source-${label}-${theme}-${width}.png`, around([rect], 8, { ...viewport, mobile: false }));
      else log(`no read source card (${label})`);
    }
  }
  await page.send('Emulation.setDeviceMetricsOverride', WIDTHS.desktop);
  await setTheme(page, 'dark');
}

const net = createNetwork({ users: 40, follows: 15, rounds: 6 });
log(`seeded ${JSON.stringify(await net.seed())}`);
await net.nexusCaughtUp();
log('Nexus caught up');
const failures = [];
const step = async (name, fn) => {
  try {
    await fn();
  } catch (e) {
    failures.push(`${name}: ${e.message}`);
    log(`${name} failed: ${e.stack}`);
  }
};

// The local build on a new device: its first sync slowed down by latency, so the syncing states last.
{
  const { app, page, close } = await open(siteLocal, 8475, 'local');
  try {
    await page.send('Network.emulateNetworkConditions', { offline: false, latency: 600, downloadThroughput: -1, uploadThroughput: -1 });
    await page.send('Emulation.setCPUThrottlingRate', { rate: 4 });
    await signIn(page, app, net, log);
    await step('syncing', async () => {
      if (!(await stateIs(page, 'data-sync-state', 'syncing', 60000))) throw new Error('never syncing');
      await indicator(page, 'syncing');
    });
    await step('feed ready', async () => {
      if (await stateIs(page, 'data-sync-state', 'feedReady', 60000)) await indicator(page, 'feed-ready');
      else log('feed ready never shown');
    });
    await page.send('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
    await page.send('Emulation.setCPUThrottlingRate', { rate: 1 });
    await step('synced', async () => {
      if (!(await stateIs(page, 'data-sync-state', 'synced', 300000))) throw new Error('never synced');
      await indicator(page, 'synced');
    });
    await step('settings', () => sections(page, app));
    await step('paused', async () => {
      if (!(await page.click('[data-testid="network-activity-pause"][data-action="pause"]'))) throw new Error('no pause button');
      if (!(await stateIs(page, 'data-network-state', 'paused', 30000))) throw new Error('never paused');
      await indicator(page, 'paused');
      await page.click('[data-testid="network-activity-pause"][data-action="resume"]');
      await stateIs(page, 'data-sync-state', 'synced', 60000);
    });
    await step('offline', async () => {
      await page.send('Network.emulateNetworkConditions', { offline: true, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
      if (!(await stateIs(page, 'data-network-state', 'offline', 30000))) throw new Error('never offline');
      await indicator(page, 'offline');
      await page.send('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
      await stateIs(page, 'data-sync-state', 'synced', 60000);
    });
    // Ten sync intervals without a sync: the page's clock moved on, until the next interval's sync.
    await step('stale', async () => {
      await page.eval('(() => { const real = Date.now.bind(Date); Date.now = () => real() + 11 * 60 * 1000; return true; })()');
      // The indicator reads the clock every half minute.
      if (!(await stateIs(page, 'data-sync-state', 'stale', 45000))) throw new Error('never stale');
      await indicator(page, 'stale');
    });
  } finally {
    await close();
  }
}

// The build offering both sources: the read source card reading Nexus, then with the indexer turned off, reading P2P.
await step('read source', async () => {
  const { app, page, close } = await open(siteBoth, 8476, 'both');
  try {
    await signIn(page, app, net, log);
    await page.send('Page.navigate', { url: `${app}/settings/network` });
    if (!(await page.waitFor(`!!document.querySelector('[data-testid="network-read-source"]')`, 60000))) throw new Error('no read source card');
    await readSource(page, 'nexus');
    if (!(await page.click('#read-source-use-nexus'))) throw new Error('no indexer switch');
    if (!(await page.waitFor(`!!document.querySelector('${SYNC}')`, 60000))) throw new Error('no indicator after the switch');
    await sleep(2000);
    await readSource(page, 'p2p');
    if (await stateIs(page, 'data-sync-state', 'synced', 300000)) await indicator(page, 'switched-synced');
  } finally {
    await close();
  }
});

fs.writeFileSync(path.join(out, 'index.md'), [...shots.map((s) => `- ${s}`), ...failures.map((f) => `- FAILED ${f}`)].join('\n') + '\n');
log(`${shots.length} pictures, ${failures.length} steps failed`);
process.exit(failures.length > 0 && shots.length === 0 ? 1 : 0);
