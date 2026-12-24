// Drives the real window (a release build) through WebKitWebDriver. Only Node is needed: see README.md.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { accessSync, constants, cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { delimiter, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const HERE = dirname(fileURLToPath(import.meta.url));
export const REPO = resolve(HERE, '../../..');
const TARGET = process.env.CARGO_TARGET_DIR ?? join(REPO, 'target');
export const APP = process.env.APP ?? join(TARGET, 'release/animwright-app');
export const CLI = process.env.CLI ?? join(TARGET, 'release/animwright');
export const SHOTS = process.env.UI_TEST_SCREENSHOTS ?? join(HERE, 'screenshots');

export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/** Says what is missing, instead of a failure somewhere inside WebDriver. */
function ready() {
  for (const binary of [APP, CLI]) {
    try {
      accessSync(binary, constants.X_OK);
    } catch {
      assert.fail(`${binary} is missing. Build it first: cargo build --release -p animwright-app -p animwright-cli`);
    }
  }
  const found = (process.env.PATH ?? '').split(delimiter).some((folder) => {
    try {
      accessSync(join(folder, 'WebKitWebDriver'), constants.X_OK);
      return true;
    } catch {
      return false;
    }
  });
  assert.ok(found, 'WebKitWebDriver is not on the PATH. On Ubuntu: sudo apt-get install webkitgtk-webdriver (webkit2gtk-driver before 26.04)');
  assert.ok(process.env.DISPLAY, 'There is no display. Run the tests under xvfb-run (see README.md)');
}

const freePort = () => new Promise((done, fail) => {
  const server = createServer().on('error', fail);
  server.listen(0, '127.0.0.1', () => {
    const { port } = server.address();
    server.close(() => done(port));
  });
});

/** A folder of its own for one test: the home of the person, their settings, and the characters. */
function sandbox() {
  const root = mkdtempSync(join(tmpdir(), 'animwright-ui-'));
  const home = join(root, 'home');
  mkdirSync(home);
  const env = {
    ...process.env,
    HOME: home,
    XDG_CONFIG_HOME: join(home, '.config'),
    XDG_DATA_HOME: join(home, '.local/share'),
    XDG_CACHE_HOME: join(home, '.cache'),
    ANIMWRIGHT_SETTINGS: join(root, 'settings'),
    // An Animwright that the developer has open must not take over the one under test.
    DBUS_SESSION_BUS_ADDRESS: 'unix:path=/nonexistent',
    TAURI_WEBVIEW_AUTOMATION: 'true',
    TAURI_AUTOMATION: 'true',
    NO_PROXY: '127.0.0.1,localhost',
    no_proxy: '127.0.0.1,localhost',
  };
  return {
    root,
    env,
    /** A copy of an example, so that nothing is ever written into the repository. */
    example(name, as = name) {
      const to = join(root, as);
      cpSync(join(REPO, 'examples', name), to, { recursive: true, filter: (from) => !from.endsWith('.animwright') });
      return to;
    },
    remove: () => rmSync(root, { recursive: true, force: true }),
  };
}

/** Calls one tool of the MCP server, as a coding agent does. */
export async function mcp(box, name, args) {
  const child = spawn(CLI, ['mcp'], { env: box.env, stdio: ['pipe', 'pipe', 'inherit'] });
  const waiting = new Map();
  let buffer = '';
  child.stdout.on('data', (data) => {
    buffer += data;
    for (let end; (end = buffer.indexOf('\n')) >= 0; buffer = buffer.slice(end + 1)) {
      if (!buffer.slice(0, end).trim()) continue;
      const message = JSON.parse(buffer.slice(0, end));
      waiting.get(message.id)?.(message);
    }
  });
  let id = 0;
  const call = (method, params) => new Promise((done, fail) => {
    const n = ++id;
    const late = setTimeout(() => fail(new Error(`MCP ${method} did not answer`)), 60_000);
    waiting.set(n, (message) => { clearTimeout(late); done(message); });
    child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id: n, method, params })}\n`);
  });
  try {
    await call('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'ui-tests', title: 'Test Agent', version: '1' } });
    child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' })}\n`);
    const answer = await call('tools/call', { name, arguments: args });
    const text = (answer.result?.content ?? []).filter((c) => c.type === 'text').map((c) => c.text).join('\n');
    assert.ok(answer.result && !answer.result.isError, `MCP ${name} failed: ${answer.error?.message ?? text}`);
    return text;
  } finally {
    child.kill();
  }
}

/** The window under test. */
class Window {
  constructor(base) {
    this.base = base;
  }

  async call(method, path, body) {
    const response = await fetch(this.base + path, { method, headers: { 'content-type': 'application/json' }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(60_000) });
    const { value } = await response.json();
    if (value?.error) throw new Error(`${value.error}: ${value.message}`);
    return value;
  }

  async open(args) {
    const capabilities = { alwaysMatch: { 'webkitgtk:browserOptions': { binary: APP, args } } };
    const { sessionId } = await this.call('POST', '/session', { capabilities });
    this.session = `/session/${sessionId}`;
  }

  /** Runs a function in the page. */
  run(work, ...args) {
    return this.call('POST', `${this.session}/execute/sync`, { script: `return (${work}).apply(null, arguments)`, args });
  }

  /** Runs an async function in the page and waits for it. */
  async runAsync(work, ...args) {
    const script = `const done = arguments[arguments.length - 1];
      Promise.resolve((${work}).apply(null, [...arguments].slice(0, -1))).then((ok) => done({ ok }), (e) => done({ failed: String(e?.stack ?? e) }));`;
    const answer = await this.call('POST', `${this.session}/execute/async`, { script, args });
    assert.ok(!answer.failed, answer.failed);
    return answer.ok;
  }

  /** Waits until the function in the page returns something truthy, and returns that. */
  async until(what, work, ...args) {
    const end = Date.now() + 30_000;
    let last;
    for (;;) {
      try {
        const value = await this.run(work, ...args);
        if (value) return value;
      } catch (error) {
        last = error; // the page may be loading again
      }
      if (Date.now() > end) {
        const seen = await this.run(() => `${document.body.innerText.slice(0, 600)} | errors: ${JSON.stringify(window.__errors)}`).catch(String);
        assert.fail(`Waited 30 s for ${what}. ${last ? `Last error: ${last.message}. ` : ''}On the screen: ${seen.replace(/\n+/g, ' | ')}`);
      }
      await sleep(100);
    }
  }

  /** The text of an element as the person sees it. Empty when it is not on the screen. */
  text(selector) {
    return this.run((s) => document.querySelector(s)?.innerText ?? '', selector);
  }

  shown(selector) {
    return this.run((s) => !!document.querySelector(s)?.getClientRects().length, selector);
  }

  /** Waits for a button that is on the screen, by its name or its words, and presses it. */
  click(label, within = 'body') {
    return this.until(`the button "${label}" in ${within}`, (text, scope) => {
      const button = [...document.querySelectorAll(`${scope} button`)].find((b) => b.getClientRects().length && !b.disabled
        && b.getAttribute('aria-disabled') !== 'true' && (b.getAttribute('aria-label') === text || b.innerText.trim() === text));
      button?.click();
      return !!button;
    }, label, within);
  }

  /** Notes every complaint that the window shows from now on, as a toast goes away by itself. */
  watch() {
    return this.run(() => {
      window.__complaints ??= [];
      const toast = document.getElementById('toast');
      const note = () => { if (!toast.hidden && toast.classList.contains('bad')) window.__complaints.push(toast.textContent); };
      new MutationObserver(note).observe(toast, { attributes: true, childList: true });
      note();
    });
  }

  /** Nothing went wrong in the window, silently or aloud. */
  async clean(when = 'at the end') {
    const { errors, complaints } = await this.run(() => ({ errors: window.__errors, complaints: window.__complaints ?? [] }));
    assert.deepEqual(errors, [], `errors in the window ${when}`);
    assert.deepEqual(complaints, [], `complaints shown by the window ${when}`);
  }

  async launchScreen() {
    await this.until('the launch screen', () => !document.querySelector('#first').hidden && !!document.querySelector('#first h1'));
    await this.watch();
  }

  async character() {
    await this.until('the clips of the character', () => !document.querySelector('#work').hidden && !!document.querySelector('#clips button'));
    await this.watch();
  }

  /** As a person who drops a file on the window. */
  drop(path) {
    return this.runAsync((file) => window.__TAURI__.event.emit('tauri://drag-drop', { paths: [file], position: { x: 1, y: 1 } }), path);
  }

  /** Changes the language with the switch that is on the screen, and waits for the page to start over. */
  async switchLanguage() {
    await this.clean('before the language changes');
    const to = await this.run(() => {
      window.__before = true;
      const button = [...document.querySelectorAll('#first .language, #language')].find((b) => b.getClientRects().length);
      button.click();
      return document.documentElement.lang === 'uk' ? 'en' : 'uk';
    });
    await this.until(`the window in "${to}"`, (lang) => !window.__before && document.documentElement.lang === lang, to);
    await this.watch();
  }

  async screenshot(file) {
    // Two frames on, so that the picture is of what the page holds now.
    await this.runAsync(() => new Promise((done) => { requestAnimationFrame(() => requestAnimationFrame(() => done(true))); setTimeout(done, 500, true); })).catch(() => {});
    const data = await this.call('GET', `${this.session}/screenshot`);
    writeFileSync(file, Buffer.from(data, 'base64'));
  }
}

/** A real press of the mouse at a place of the page. */
export async function press(window, x, y) {
  const actions = [
    { type: 'pointerMove', x: Math.round(x), y: Math.round(y), origin: 'viewport' },
    { type: 'pointerDown', button: 0 },
    { type: 'pointerUp', button: 0 },
  ];
  await window.call('POST', `${window.session}/actions`, { actions: [{ type: 'pointer', id: 'mouse', parameters: { pointerType: 'mouse' }, actions }] });
}

async function startDriver(env) {
  const port = await freePort();
  const driver = spawn('WebKitWebDriver', [`--port=${port}`], { env, stdio: ['ignore', 'ignore', 'pipe'], detached: true });
  let said = '';
  driver.stderr.on('data', (data) => { said = (said + data).slice(-4000); });
  const base = `http://127.0.0.1:${port}`;
  // The whole group, so that no window is left behind when a test fails.
  const stop = () => { try { process.kill(-driver.pid, 'SIGKILL'); } catch { /* it is gone already */ } };
  for (let i = 0; ; i++) {
    try {
      await fetch(`${base}/status`);
      return { base, stop, log: () => said };
    } catch (error) {
      if (i > 100) {
        stop();
        throw new Error(`WebKitWebDriver did not start: ${said}`, { cause: error });
      }
      await sleep(50);
    }
  }
}

/**
 * A test with a window. `setup` makes the files and says what the program is started with. When the test
 * fails, a picture of the window is left in the folder of screenshots.
 */
export function scenario(name, setup, work) {
  test(name, { timeout: 120_000 }, async (context) => {
    ready();
    const box = sandbox();
    let driver;
    let window;
    try {
      const made = (await setup(box)) ?? {};
      driver = await startDriver(box.env);
      window = new Window(driver.base);
      await window.open(made.args ?? []);
      await work(window, box, made, context);
    } catch (error) {
      if (window?.session) {
        mkdirSync(SHOTS, { recursive: true });
        const file = join(SHOTS, `${name.replace(/[^a-z0-9]+/gi, '-')}.png`);
        await window.screenshot(file).then(() => context.diagnostic(`screenshot: ${file}`), (e) => context.diagnostic(`no screenshot: ${e.message}`));
      }
      if (driver?.log()) context.diagnostic(driver.log());
      throw error;
    } finally {
      if (window?.session) await window.call('DELETE', window.session).catch(() => {});
      driver?.stop();
      box.remove();
    }
  });
}
