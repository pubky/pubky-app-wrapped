// Minimal CDP client over the browser websocket, flat sessions.
import { spawn } from 'node:child_process';
import fs from 'node:fs';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function launchChrome({ profile, port, width, height }) {
  fs.mkdirSync(profile, { recursive: true });
  const proc = spawn(
    process.env.CHROME ?? 'google-chrome',
    [
      '--headless=new',
      '--no-sandbox',
      '--disable-gpu',
      '--no-first-run',
      '--no-default-browser-check',
      '--hide-scrollbars',
      `--user-data-dir=${profile}`,
      `--remote-debugging-port=${port}`,
      `--window-size=${width},${height}`,
      'about:blank',
    ],
    { stdio: 'ignore' },
  );
  let version;
  for (let i = 0; i < 80 && !version; i++) {
    await sleep(250);
    try {
      version = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
    } catch {}
  }
  if (!version) throw new Error('chrome did not start');
  const browser = new Browser(version.webSocketDebuggerUrl, proc);
  await browser.open();
  return browser;
}

export class Browser {
  constructor(url, proc) {
    Object.assign(this, { url, proc, id: 0, pending: new Map(), listeners: new Map() });
  }
  open() {
    this.ws = new WebSocket(this.url);
    this.ws.onmessage = (m) => {
      const d = JSON.parse(m.data);
      if (d.id && this.pending.has(d.id)) {
        const { resolve, reject } = this.pending.get(d.id);
        this.pending.delete(d.id);
        d.error ? reject(new Error(`${d.error.message} ${d.error.data ?? ''}`)) : resolve(d.result);
        return;
      }
      for (const fn of this.listeners.get(d.sessionId ?? '') ?? []) fn(d.method, d.params);
    };
    return new Promise((r) => (this.ws.onopen = r));
  }
  send(method, params = {}, sessionId) {
    const id = ++this.id;
    this.ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    return new Promise((resolve, reject) => this.pending.set(id, { resolve, reject }));
  }
  on(sessionId, fn) {
    const list = this.listeners.get(sessionId ?? '') ?? [];
    list.push(fn);
    this.listeners.set(sessionId ?? '', list);
  }
  async firstPage() {
    const { targetInfos } = await this.send('Target.getTargets');
    const { targetId } = targetInfos.find((t) => t.type === 'page');
    const { sessionId } = await this.send('Target.attachToTarget', { targetId, flatten: true });
    return new Page(this, sessionId);
  }
  async close() {
    await this.send('Browser.close').catch(() => {});
    await sleep(1000);
    try {
      this.proc.kill();
    } catch {}
  }
}

export class Page {
  constructor(browser, sessionId) {
    Object.assign(this, { browser, sessionId });
  }
  send(method, params) {
    return this.browser.send(method, params, this.sessionId);
  }
  on(fn) {
    this.browser.on(this.sessionId, fn);
  }
  async eval(expression) {
    const r = await this.send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  }
  async waitFor(expression, timeoutMs = 30000, everyMs = 250) {
    const end = Date.now() + timeoutMs;
    while (Date.now() < end) {
      try {
        const v = await this.eval(expression);
        if (v) return v;
      } catch {}
      await sleep(everyMs);
    }
    return null;
  }
  /** Clicks the centre of the first visible element matching `selector` whose text includes `text`, if given. */
  async click(selector, text) {
    const box = await this.eval(`(() => {
      const els = [...document.querySelectorAll(${JSON.stringify(selector)})].filter((e) => {
        const r = e.getBoundingClientRect();
        return r.width > 0 && r.height > 0 && (${JSON.stringify(text ?? null)} === null || e.textContent.includes(${JSON.stringify(text ?? '')}));
      });
      if (!els.length) return null;
      els[0].scrollIntoView({ block: 'nearest' });
      const r = els[0].getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`);
    if (!box) return false;
    await this.tap(box);
    return true;
  }
  async tap({ x, y }) {
    for (const type of ['mousePressed', 'mouseReleased']) {
      await this.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 });
    }
  }
}
