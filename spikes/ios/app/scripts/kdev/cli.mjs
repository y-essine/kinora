// kdev: the Kinora iOS dev loop. See `kdev help` and spikes/ios/README.md ("Dev loop").
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const APP = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const DIR = process.env.KDEV_DIR || path.join(os.homedir(), '.cache', 'kdev');
const WEB_PORT = Number(process.env.KDEV_WEB_PORT || 8092);
const BRIDGE_PORT = Number(process.env.KDEV_PORT || 8093);
const METRO_PORT = Number(process.env.KDEV_METRO_PORT || 8091);
const PYMOBILE = process.env.PYMOBILEDEVICE3 || path.join(os.homedir(), 'pymobile3-venv/bin/pymobiledevice3');
const SHOTS = path.join(DIR, 'shots');
fs.mkdirSync(path.join(DIR, 'tmp'), { recursive: true });
fs.mkdirSync(SHOTS, { recursive: true });

const HELP = `kdev: the Kinora iOS dev loop

Web preview (headless Chromium, iPhone 16 Pro: 402x874 @3x, dark; no phone, no engine)
  kdev web-shot SCREEN [k=v ...] [--fixture NAME] [-o out.png] [--live] [--wait MS]
        SCREEN: home | search | player | decks | mini ... (search q=house, or search?q=house),
                or a route path: /recap slide=3, /whatsnew slide=1 (hold=1 stops the story's clock)
        fixtures: playing (default) | paused | mixing | empty | signedout | error
        --live: let the clock run (default freezes it so shots are repeatable)
  kdev web-shots [-o DIR]    the default set (home, search, player, mixing, decks ...) + contact.png
  kdev web-up | web-down     the web dev server (port ${WEB_PORT}); web-shot starts it if needed
  kdev web-console SCREEN    like web-shot, printing the page's console and errors instead of a PNG

Device (the real "Kinora Dev" app, through the dev bridge)
  kdev serve [--fg]          bridge server on :${BRIDGE_PORT} (the app connects to it; log in ~/.cache/kdev/device.log)
  kdev nav SCREEN [k=v ...] [--to ios|web]    open a screen in the connected app
  kdev state [--to ios|web]  the DJ snapshot (and decks) as JSON
  kdev logs [-f] [-n N]      the app's console, mirrored
  kdev shot [-o out.png]     screenshot of the iPhone, downscaled to 1/3 (pymobiledevice3)
  kdev tree                  what can be pressed and typed into on the screen now
  kdev press TEXT [--nth N]  press the Press whose text/label is (or contains) TEXT
  kdev type FIELD TEXT [--submit]   type into the Field named (or with placeholder) FIELD
  kdev eval 'CODE'           run JS in the app (async; Kinora and Platform in scope), print what it returns
  kdev perf [report|clear|on|off] [--json]   timings from the app, slowest p95 first: native calls (native.*),
        backend requests (METHOD /path, with the server's own time), JS stalls (frames over 50 ms), app start
        (recording is on by default in dev builds; clear, do the thing, report)
  kdev do ACTION... [--wait MS]     any of the above, then a screenshot (e.g. kdev do press Lyrics)
  kdev reload                fresh JS: Kinora Dev reloads from Metro (Release too), else Metro's own reload
  kdev metro                 Metro on :${METRO_PORT} for the phone (LAN, watch mode), in the background
  kdev syslog [-f] [-n N] [PATTERN]  the phone's own log (NSLog etc.) for Kinora, default pattern 'Kinora'

  kdev status                what is running
  kdev stop                  stop the bridge server and the web dev server

Files: ${DIR} (shots/, logs, pids). Port overrides: KDEV_WEB_PORT, KDEV_PORT, KDEV_METRO_PORT.`;

// ------------------------------------------------------------------ small helpers

const die = (message, code = 1) => {
  console.error(message);
  process.exit(code);
};

function parse(argv) {
  const flags = {};
  const rest = [];
  const boolean = new Set(['live', 'fg', 'f', 'compact', 'submit', 'json']);
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a.startsWith('--') || (a.startsWith('-') && a.length === 2)) {
      const name = a.replace(/^-+/, '');
      if (boolean.has(name)) flags[name] = true;
      else flags[name] = argv[++i];
    } else rest.push(a);
  }
  if (flags.o) flags.out = flags.o;
  return { flags, rest };
}

/** "search?q=house" and "q=house" words into a screen name and params. */
function screenArgs(words) {
  const [first, ...more] = words;
  if (!first) die('Which screen? (home, search, player, decks, mini ...)');
  const [screen, query = ''] = first.split('?');
  const params = Object.fromEntries(new URLSearchParams(query));
  for (const w of more) {
    const eq = w.indexOf('=');
    if (eq < 1) die(`Expected key=value, got "${w}"`);
    params[w.slice(0, eq)] = w.slice(eq + 1);
  }
  return { screen, params };
}

const pidFile = (name) => path.join(DIR, `${name}.pid`);
function readPid(name) {
  try {
    const pid = Number(fs.readFileSync(pidFile(name), 'utf8'));
    process.kill(pid, 0);
    return pid;
  } catch {
    return null;
  }
}

async function ping(url, ms = 1500) {
  try {
    const r = await fetch(url, { signal: AbortSignal.timeout(ms) });
    return r.ok;
  } catch {
    return false;
  }
}

async function until(fn, ms, step = 400) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (await fn()) return true;
    await new Promise((r) => setTimeout(r, step));
  }
  return false;
}

function launch(name, cmd, args, env = {}) {
  const log = fs.openSync(path.join(DIR, `${name}.log`), 'a');
  const child = spawn(cmd, args, {
    cwd: APP,
    detached: true,
    stdio: ['ignore', log, log],
    env: { ...process.env, ...env },
  });
  child.unref();
  fs.writeFileSync(pidFile(name), String(child.pid));
  return child.pid;
}

function killGroup(name) {
  const pid = readPid(name);
  if (!pid) return false;
  try {
    process.kill(-pid, 'SIGTERM'); // the whole group: npx, expo, metro
  } catch {
    try {
      process.kill(pid, 'SIGTERM');
    } catch {}
  }
  fs.rmSync(pidFile(name), { force: true });
  return true;
}

// ------------------------------------------------------------------ web

const webUrl = `http://127.0.0.1:${WEB_PORT}`;

async function webUp() {
  if (await ping(`${webUrl}/`)) return;
  console.error(`Starting the web dev server on :${WEB_PORT} (first run bundles for a while)...`);
  const env = {
    BROWSER: 'none',
    EXPO_NO_TELEMETRY: '1',
    TMPDIR: path.join(DIR, 'tmp'), // Metro's cache: not the small /tmp tmpfs
  };
  const clean = { ...process.env };
  delete clean.CI; // CI=1 turns the file watcher off
  const log = fs.openSync(path.join(DIR, 'web.log'), 'a');
  const child = spawn('npx', ['expo', 'start', '--web', '--port', String(WEB_PORT), '--host', 'localhost'], {
    cwd: APP,
    detached: true,
    stdio: ['ignore', log, log],
    env: { ...clean, ...env },
  });
  child.unref();
  fs.writeFileSync(pidFile('web'), String(child.pid));
  if (!(await until(() => ping(`${webUrl}/`, 3000), 120000, 1000))) {
    die(`The web dev server did not come up; see ${path.join(DIR, 'web.log')}`);
  }
}

function chromePath() {
  if (process.env.KDEV_CHROMIUM) return process.env.KDEV_CHROMIUM;
  const root = path.join(os.homedir(), '.cache', 'ms-playwright');
  const shells = fs.existsSync(root)
    ? fs.readdirSync(root).filter((d) => d.startsWith('chromium_headless_shell-')).sort().reverse()
    : [];
  for (const d of shells) {
    const exe = path.join(root, d, 'chrome-headless-shell-linux64', 'chrome-headless-shell');
    if (fs.existsSync(exe)) return exe;
  }
  die('No headless Chromium in ~/.cache/ms-playwright (npx playwright install chromium-headless-shell), or set KDEV_CHROMIUM.');
}

async function browser() {
  const { chromium } = await import('playwright-core');
  return chromium.launch({
    executablePath: chromePath(),
    headless: true,
    args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist', '--hide-scrollbars'],
  });
}

// iPhone 16 Pro in portrait: CSS size, scale, and the safe area (status bar, home indicator).
const PHONE = { viewport: { width: 402, height: 874 }, deviceScaleFactor: 3, insets: { top: 62, bottom: 34, left: 0, right: 0 } };

/** Opens the app on `screen` in a fresh page; resolves to { page, context, problems }. */
async function openApp(b, { screen, params = {}, fixture = 'playing', live = false, wait = 700 }) {
  const context = await b.newContext({
    viewport: PHONE.viewport,
    deviceScaleFactor: PHONE.deviceScaleFactor,
    isMobile: true,
    hasTouch: true,
    colorScheme: 'dark',
    // KDEV_REDUCED_MOTION=1: as with Settings > Accessibility > Motion > Reduce Motion on the iPhone.
    reducedMotion: process.env.KDEV_REDUCED_MOTION ? 'reduce' : 'no-preference',
    userAgent:
      'Mozilla/5.0 (iPhone; CPU iPhone OS 18_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Mobile/15E148 Safari/604.1',
  });
  const page = await context.newPage();
  const problems = [];
  page.on('pageerror', (e) => problems.push(`error: ${e.message}`));
  page.on('console', (m) => {
    if (m.type() === 'error') problems.push(`console.error: ${m.text()}`);
  });
  try {
    const cdp = await context.newCDPSession(page);
    await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: PHONE.insets });
  } catch (e) {
    problems.push(`safe area override unavailable: ${e.message}`);
  }
  const query = new URLSearchParams({ fixture, ...params });
  // A screen that starts with "/" is a route's own path (/recap, /whatsnew), not a dev screen name.
  const route = screen && screen.startsWith('/') ? screen : '/';
  if (screen && route === '/') query.set('screen', screen);
  if (!live) query.set('freeze', '1');
  await page.goto(`${webUrl}${route}?${query}`, { waitUntil: 'load', timeout: 180000 });
  await page.waitForFunction(
    () => window.__kdevError || (window.__kdevReady && (document.querySelector('#root')?.childElementCount ?? 0) > 0),
    null,
    { timeout: 180000 },
  );
  const failed = await page.evaluate(() => window.__kdevError || null);
  if (failed) problems.push(failed);
  await page.waitForLoadState('networkidle', { timeout: 30000 }).catch(() => {});
  await page.evaluate(async () => {
    await document.fonts?.ready;
    // Only images on screen (lazy ones off screen never load), and never more than 3 s.
    const onScreen = [...document.images].filter((i) => {
      const r = i.getBoundingClientRect();
      return !i.complete && r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth;
    });
    await Promise.race([
      Promise.all(onScreen.map((i) => new Promise((r) => { i.onload = i.onerror = r; }))),
      new Promise((r) => setTimeout(r, 3000)),
    ]);
  });
  await page.waitForTimeout(wait);
  return { page, context, problems };
}

const KNOWN = new Set(['playing', 'paused', 'mixing', 'empty', 'signedout', 'error']);

async function webShot(rest, flags) {
  const { screen, params } = screenArgs(rest);
  const fixture = flags.fixture || 'playing';
  if (!KNOWN.has(fixture)) die(`Unknown fixture "${fixture}" (${[...KNOWN].join(', ')})`);
  const out = path.resolve(flags.out || path.join(SHOTS, `${screen.replace(/^\//, '').replace(/\//g, '-')}-${fixture}.png`));
  await webUp();
  const b = await browser();
  try {
    const { page, context, problems } = await openApp(b, { screen, params, fixture, live: !!flags.live, wait: Number(flags.wait || 700) });
    await page.screenshot({ path: out, type: 'png' });
    await context.close();
    console.log(out);
    report(problems);
  } finally {
    await b.close();
  }
}

function report(problems) {
  const unique = [...new Set(problems)].filter((p) => !/favicon|DevTools/.test(p));
  for (const p of unique.slice(0, 8)) console.error(`  page ${p.slice(0, 300)}`);
}

const SET = [
  ['home', 'home', {}, 'playing'],
  ['home-signedout', 'home', {}, 'signedout'],
  ['search', 'search', { q: 'house' }, 'playing'],
  ['library', 'library', {}, 'playing'],
  ['session', 'session', {}, 'playing'],
  ['player', 'player', {}, 'playing'],
  ['player-mixing', 'player', {}, 'mixing'],
  ['lyrics', 'lyrics', {}, 'playing'],
  ['lyrics-mixing', 'lyrics', {}, 'mixing'],
  ['decks-mixing', 'decks', {}, 'mixing'],
];

async function webShots(flags) {
  const dir = path.resolve(flags.out || SHOTS);
  fs.mkdirSync(dir, { recursive: true });
  await webUp();
  const b = await browser();
  const files = [];
  try {
    for (const [name, screen, params, fixture] of SET) {
      const file = path.join(dir, `${name}.png`);
      const { page, context, problems } = await openApp(b, { screen, params, fixture, wait: Number(flags.wait || 900) });
      await page.screenshot({ path: file, type: 'png' });
      await context.close();
      files.push(file);
      console.log(file);
      report(problems);
    }
  } finally {
    await b.close();
  }
  const sheet = path.join(dir, 'contact.png');
  const args = [];
  for (const f of files) args.push('-label', path.basename(f, '.png'), f);
  // ImageMagick 7 (`magick montage`), else 6 (`montage`, e.g. on Ubuntu).
  const im = (cmd, a) => {
    const r7 = spawnSync('magick', [cmd, ...a], { stdio: 'inherit' });
    return r7.status === 0 ? r7 : spawnSync(cmd === 'montage' ? 'montage' : 'convert', a, { stdio: 'inherit' });
  };
  const r = im(
    'montage',
    [...args, '-tile', '5x2', '-geometry', '603x1311+14+14', '-background', '#16161a', '-fill', '#cfcfd4', '-pointsize', '26', sheet],
    { stdio: 'inherit' },
  );
  if (r.status !== 0) die('magick montage failed');
  console.log(sheet);
}

async function webConsole(rest, flags) {
  const { screen, params } = screenArgs(rest);
  await webUp();
  const b = await browser();
  try {
    const { page, context, problems } = await openApp(b, { screen, params, fixture: flags.fixture || 'playing', wait: 1500 });
    console.log(await page.evaluate(() => document.body.innerText.slice(0, 1500)));
    await context.close();
    for (const p of [...new Set(problems)]) console.log(p);
  } finally {
    await b.close();
  }
}

// ------------------------------------------------------------------ device bridge

const bridge = `http://127.0.0.1:${BRIDGE_PORT}`;

async function bridgeCall(pathname, init) {
  let r;
  try {
    r = await fetch(`${bridge}${pathname}`, { ...init, signal: AbortSignal.timeout(8000) });
  } catch {
    die('The bridge server is not running: kdev serve');
  }
  const json = await r.json().catch(() => ({}));
  return { ok: r.ok, json };
}

async function serve(flags) {
  if (await ping(`${bridge}/status`)) {
    console.log(`Bridge server already running on :${BRIDGE_PORT}`);
  } else if (flags.fg) {
    await import('./serve.mjs');
    console.log(`Bridge server on :${BRIDGE_PORT} (Ctrl-C stops it). Log: ${path.join(DIR, 'device.log')}`);
    return new Promise(() => {});
  } else {
    launch('serve', process.execPath, [path.join(APP, 'scripts/kdev/serve.mjs')]);
    if (!(await until(() => ping(`${bridge}/status`), 6000, 200))) die(`The bridge server did not start; see ${path.join(DIR, 'serve.log')}`);
    console.log(`Bridge server started on :${BRIDGE_PORT}. Log: ${path.join(DIR, 'device.log')}`);
  }
  const nets = Object.values(os.networkInterfaces()).flat().filter((n) => n && n.family === 'IPv4' && !n.internal).map((n) => n.address);
  console.log(`The app connects to ${nets.join(' or ')} (the host in its ip.txt; Kinora Dev builds only).`);
  console.log('The phone needs this once, in your terminal:\n  sudo ufw allow from 172.20.10.0/28 to any port 8093 proto tcp');
}

async function nav(rest, flags) {
  const { screen, params } = screenArgs(rest);
  const { ok, json } = await bridgeCall('/nav', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ screen, params, to: flags.to }),
  });
  if (!ok) die(json.error || 'failed');
  for (const r of json.results) {
    console.log(`${r.platform}: ${r.shown ? 'showing ' + screen : r.answered ? `no "${screen}" screen registered` : 'no answer'}`);
  }
}

async function state(flags) {
  const { ok, json } = await bridgeCall(`/state${flags.to ? `?to=${flags.to}` : ''}`);
  if (!ok) die(json.error || 'failed');
  // Cover art on web is a long data: URL; keep the output readable.
  const trim = (k, v) => (typeof v === 'string' && v.startsWith('data:') ? 'data:...' : v);
  console.log(flags.compact ? JSON.stringify(json, trim) : JSON.stringify(json, trim, 2));
}

function logs(flags) {
  const file = path.join(DIR, 'device.log');
  if (!fs.existsSync(file)) die(`No log yet (${file}); kdev serve, then open Kinora Dev.`);
  const args = ['-n', String(flags.n || 100)];
  if (flags.f) args.push('-f');
  spawn('tail', [...args, file], { stdio: 'inherit' });
}

function deviceShot(flags) {
  const out = path.resolve(flags.out || path.join(SHOTS, 'device.png'));
  const raw = path.join(DIR, 'tmp', 'device-full.png');
  const r = spawnSync(PYMOBILE, ['developer', 'dvt', 'screenshot', raw], { encoding: 'utf8' });
  if (r.status !== 0 || !fs.existsSync(raw)) {
    die(`No screenshot: is the phone plugged in, unlocked, and usbmuxd running?\n${(r.stderr || r.stdout || '').trim().split('\n').slice(-3).join('\n')}`);
  }
  // 16-bit 1290x2796 -> 8-bit 1/3 size, small enough to read.
  let m = spawnSync('magick', [raw, '-depth', '8', '-resize', '33.333%', out], { stdio: 'inherit' });
  if (m.status !== 0) m = spawnSync('convert', [raw, '-depth', '8', '-resize', '33.333%', out], { stdio: 'inherit' });
  fs.rmSync(raw, { force: true });
  if (m.status !== 0) die('magick failed');
  console.log(out);
}

async function bridgeDo(op) {
  const { ok, json } = await bridgeCall('/do', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(op),
  });
  return { ok: ok && json.ok !== false, value: json.value ?? json.error };
}

async function action(rest, flags) {
  const [op, ...args] = rest;
  let r;
  if (op === 'tree') r = await bridgeDo({ op: 'tree' });
  else if (op === 'press') r = await bridgeDo({ op: 'press', label: args.join(' '), nth: Number(flags.nth || 0) });
  else if (op === 'type') r = await bridgeDo({ op: 'type', field: args[0], text: args.slice(1).join(' '), submit: !!flags.submit });
  else if (op === 'eval') r = await bridgeDo({ op: 'eval', code: args.join(' ') });
  else if (op === 'nav') return nav(args, flags);
  else die(`kdev do: unknown action ${op}`);
  if (op === 'tree' && r.ok) {
    console.log('press:', r.value.presses.map((x) => JSON.stringify(x)).join('  '));
    console.log('type: ', r.value.fields.map((x) => JSON.stringify(x)).join('  '));
  } else console.log(typeof r.value === 'string' ? r.value : JSON.stringify(r.value, null, 2));
  if (!r.ok) process.exitCode = 1;
}

const ago = (ms) => (ms < 1000 ? `${Math.round(ms)} ms` : ms < 60000 ? `${(ms / 1000).toFixed(0)} s` : `${(ms / 60000).toFixed(1)} min`) + ' ago';
const num = (n) => (n >= 100 ? String(Math.round(n)) : n.toFixed(1));

/** Plain text table: header row, then rows, each column padded (first column left, rest right). */
function table(head, rows) {
  const widths = head.map((h, i) => Math.max(h.length, ...rows.map((r) => String(r[i]).length)));
  const line = (r) => r.map((c, i) => (i === 0 ? String(c).padEnd(widths[i]) : String(c).padStart(widths[i]))).join('  ');
  return [line(head), ...rows.map(line)].join('\n');
}

function printPerf(r) {
  const secs = (r.now - r.since) / 1000;
  console.log(`perf: ${r.recording ? 'recording' : 'OFF'}, ${secs.toFixed(0)} s of data, ms (p50/p95 over the last 256 per name)`);
  const a = r.app || {};
  if (a.bundleToRootMs != null) console.log(`app start: JS loaded at ${num(a.jsLoadedAtMs)} ms, root rendered ${num(a.bundleToRootMs)} ms later (at ${num(a.rootRenderedAtMs)} ms since the JS runtime started)`);
  else console.log('app start: root not rendered yet');
  console.log('');
  if (r.rows.length === 0) console.log('(no spans yet)');
  else {
    const srv = r.rows.some((x) => x.serverP95 !== undefined);
    const head = ['name', 'n', 'p50', 'p95', 'max', 'mean', 'err', ...(srv ? ['srv p50', 'srv p95'] : [])];
    const rows = r.rows.map((x) => [x.name, x.count, num(x.p50), num(x.p95), num(x.max), num(x.mean), x.errors || '', ...(srv ? [x.serverP50 === undefined ? '' : num(x.serverP50), x.serverP95 === undefined ? '' : num(x.serverP95)] : [])]);
    console.log(table(head, rows));
  }
  if (r.worst.length) {
    console.log('\nworst single spans');
    console.log(table(['name', 'ms', 'srv', 'ok', 'when'], r.worst.map((w) => [w.name, num(w.ms), w.server === undefined ? '' : num(w.server), w.ok ? '' : 'FAIL', ago(r.now - w.at)])));
  }
  const st = r.stalls;
  console.log(`\njs stalls (frames over ${st.thresholdMs} ms): ${st.count}${st.count ? `, total ${num(st.totalMs)} ms, p95 ${num(st.p95Ms)} ms, max ${num(st.maxMs)} ms` : ''}`);
  if (st.worst.length) console.log(table(['ms', 'when'], st.worst.map((s) => [num(s.ms), ago(r.now - s.at)])));
}

async function perf(rest, flags) {
  const action = rest[0] || 'report';
  if (!['report', 'clear', 'on', 'off'].includes(action)) die('kdev perf [report|clear|on|off] [--json]');
  let value;
  if (flags.from) value = JSON.parse(fs.readFileSync(flags.from, 'utf8')); // a saved `--json` report
  else {
    const r = await bridgeDo({ op: 'perf', action });
    if (!r.ok) die(`perf failed: ${typeof r.value === 'string' ? r.value : JSON.stringify(r.value)}`);
    value = r.value;
  }
  if (flags.json || action !== 'report') {
    console.log(JSON.stringify(value, null, flags.json ? 2 : 0));
    return;
  }
  printPerf(value);
}

async function reload() {
  // Kinora Dev reloads itself (it fetches its JS from Metro when Metro is up, even in Release).
  const viaBridge = await fetch(`${bridge}/do`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ op: 'reload' }),
    signal: AbortSignal.timeout(4000),
  }).then((r) => r.ok).catch(() => false);
  if (viaBridge) return console.log('Kinora Dev is reloading (JS from Metro)');
  // No bridge: restart Kinora Dev over USB; at launch it takes its JS from Metro (stops the audio).
  const bundle = 'XTL-HQH877F4J9.dev.yessine.kinora.dev';
  const pid = spawnSync(PYMOBILE, ['developer', 'dvt', 'process-id-for-bundle-id', bundle], { encoding: 'utf8' }).stdout.trim().split('\n').pop();
  if (pid && pid !== '0' && /^\d+$/.test(pid)) spawnSync(PYMOBILE, ['developer', 'dvt', 'kill', pid]);
  const launched = spawnSync(PYMOBILE, ['developer', 'dvt', 'launch', bundle], { encoding: 'utf8' });
  if (launched.status === 0) return console.log('No bridge: restarted Kinora Dev over USB (JS from Metro)');
  const { default: WebSocket } = await import('ws');
  await new Promise((resolve) => {
    const ws = new WebSocket(`ws://127.0.0.1:${METRO_PORT}/message`);
    const done = (msg) => {
      console.log(msg);
      resolve();
    };
    const t = setTimeout(() => done('Metro did not answer'), 4000);
    ws.on('open', () => {
      ws.send(JSON.stringify({ version: 2, method: 'reload' }));
      setTimeout(() => {
        clearTimeout(t);
        ws.close();
        done(`Reload sent to Metro on :${METRO_PORT}`);
      }, 300);
    });
    ws.on('error', () => {
      clearTimeout(t);
      done(`Metro is not running on :${METRO_PORT} (cd app && npx expo start --lan --port ${METRO_PORT})`);
    });
  });
}

async function metro() {
  if (await ping(`http://127.0.0.1:${METRO_PORT}/status`)) return console.log(`Metro already running on :${METRO_PORT}`);
  // CI=1 would turn off watching.
  launch('metro', 'npx', ['expo', 'start', '--lan', '--port', String(METRO_PORT)], { CI: '', EXPO_NO_TELEMETRY: '1' });
  if (!(await until(() => ping(`http://127.0.0.1:${METRO_PORT}/status`), 60000, 500))) die(`Metro did not start; see ${path.join(DIR, 'metro.log')}`);
  console.log(`Metro on :${METRO_PORT} (log ${path.join(DIR, 'metro.log')}). First bundle for the phone takes ~30 s.`);
}

function syslog(rest, flags) {
  const pattern = rest.join(' ') || 'Kinora';
  // The live log only (there is no history over USB): start it, then do the thing to watch.
  const child = spawn(PYMOBILE, ['syslog', 'live'], { stdio: ['ignore', 'pipe', 'inherit'] });
  let buf = '';
  let shown = 0;
  const max = Number(flags.n || (flags.f ? Infinity : 200));
  const ms = flags.f ? Infinity : Number(flags.wait || 15000);
  if (ms !== Infinity) setTimeout(() => child.kill(), ms);
  child.stdout.on('data', (d) => {
    buf += d;
    const lines = buf.split('\n');
    buf = lines.pop();
    for (const l of lines) {
      if (!l.includes(pattern)) continue;
      console.log(l.slice(0, 400));
      if (++shown >= max) child.kill();
    }
  });
}

async function status() {
  const web = await ping(`${webUrl}/`);
  console.log(`web dev server  :${WEB_PORT}  ${web ? 'running' : 'stopped'}${readPid('web') ? ` (pid ${readPid('web')})` : ''}`);
  const s = await fetch(`${bridge}/status`).then((r) => r.json()).catch(() => null);
  console.log(`bridge server   :${BRIDGE_PORT}  ${s ? 'running' : 'stopped'}`);
  console.log(`metro           :${METRO_PORT}  ${(await ping(`http://127.0.0.1:${METRO_PORT}/status`)) ? 'running' : 'stopped'}`);
  if (s) for (const c of s.clients) console.log(`  app: ${c.platform} from ${c.from}`);
}

function stop() {
  console.log(killGroup('web') ? 'web dev server stopped' : 'web dev server was not running');
  console.log(killGroup('serve') ? 'bridge server stopped' : 'bridge server was not running');
  console.log(killGroup('metro') ? 'metro stopped' : 'metro was not running');
}

// ------------------------------------------------------------------ main

const [cmd, ...argv] = process.argv.slice(2);
const { flags, rest } = parse(argv);

switch (cmd) {
  case 'web-shot':
    await webShot(rest, flags);
    break;
  case 'web-shots':
    await webShots(flags);
    break;
  case 'web-console':
    await webConsole(rest, flags);
    break;
  case 'web-up':
    await webUp();
    console.log(`web dev server on ${webUrl}`);
    break;
  case 'web-down':
    console.log(killGroup('web') ? 'web dev server stopped' : 'web dev server was not running');
    break;
  case 'serve':
    await serve(flags);
    break;
  case 'nav':
    await nav(rest, flags);
    break;
  case 'state':
    await state(flags);
    break;
  case 'logs':
    logs(flags);
    break;
  case 'shot':
    deviceShot(flags);
    break;
  case 'reload':
    await reload();
    break;
  case 'tree':
  case 'press':
  case 'type':
  case 'eval':
    await action([cmd, ...rest], flags);
    break;
  case 'perf':
    await perf(rest, flags);
    break;
  case 'do':
    await action(rest, flags);
    await new Promise((r) => setTimeout(r, Number(flags.wait || 700)));
    deviceShot({});
    break;
  case 'metro':
    await metro();
    break;
  case 'syslog':
    syslog(rest, flags);
    break;
  case 'status':
    await status();
    break;
  case 'stop':
    stop();
    break;
  case undefined:
  case 'help':
  case '--help':
  case '-h':
    console.log(HELP);
    break;
  default:
    console.error(`Unknown command "${cmd}"\n`);
    console.error(HELP);
    process.exit(2);
}
