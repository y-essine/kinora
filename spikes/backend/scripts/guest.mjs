#!/usr/bin/env node
// A pretend second phone, to try sessions with one real phone:
//   node scripts/guest.mjs ABCDEF                  join the session with that code and print what happens
//   node scripts/guest.mjs ABCDEF --chatty         ...and send a chat line and a reaction every few seconds
//   node scripts/guest.mjs --create party          start a session (prints its code) for the phone to join
// Options: --base URL (default https://kinora-api.yessine.xyz), --as NAME (guest account, default "guest").
// Sign-in codes are read from the server's log (KINORA_LOG_CODES=1) through `~/vps/bin/kinora codes`, or
// from --code-cmd "<shell command printing log lines>" for a local server.
import { execSync } from 'node:child_process';

const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const i = args.indexOf(name);
  if (i < 0) return fallback;
  const v = args[i + 1];
  args.splice(i, 2);
  return v;
};
const flag = (name) => {
  const i = args.indexOf(name);
  if (i >= 0) args.splice(i, 1);
  return i >= 0;
};
const base = opt('--base', 'https://kinora-api.yessine.xyz');
const as = opt('--as', 'guest');
const codeCmd = opt('--code-cmd', `${process.env.HOME}/vps/bin/kinora codes 50`);
const create = opt('--create', null);
const chatty = flag('--chatty');
const code = args[0];
if (!create && !code) {
  console.error('usage: guest.mjs CODE [--chatty] | --create party|listen|remote  [--base URL] [--as NAME]');
  process.exit(1);
}
const email = `${as}@kinora.test`;
const log = (...a) => console.log(new Date().toISOString().slice(11, 23), ...a);

async function call(method, path, body, token) {
  const res = await fetch(base + path, {
    method,
    headers: { ...(body ? { 'content-type': 'application/json' } : {}), ...(token ? { authorization: `Bearer ${token}` } : {}) },
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${text}`);
  return text ? JSON.parse(text) : null;
}

async function signIn() {
  let tried = null;
  await call('POST', '/v1/auth/code', { email });
  for (let i = 0; i < 30; i++) {
    await new Promise((r) => setTimeout(r, 1000));
    const lines = execSync(codeCmd, { encoding: 'utf8' }).split('\n').filter((l) => l.includes(email));
    const m = lines.at(-1)?.match(/code[=: "]+(\d{6})/);
    if (m && m[1] !== tried) {
      tried = m[1];
      // An older code from a previous run may still be last in the log: then wait for the new one.
      const t = await call('POST', '/v1/auth/verify', { email, code: m[1], device: 'guest.mjs' }).catch(() => null);
      if (!t) continue;
      await call('PATCH', '/v1/me', { name: as }, t.access).catch(() => {});
      log(`signed in as ${email} (${t.user.id.slice(0, 8)})`);
      return t;
    }
  }
  throw new Error('no sign-in code in the log after 30 s');
}

const t = await signIn();
const session = create
  ? await call('POST', '/v1/sessions', { mode: create }, t.access)
  : await call('POST', '/v1/sessions/join', { code }, t.access);
log(`${create ? 'started' : 'joined'} ${session.mode} session ${session.code} (${session.id.slice(0, 8)})`);

const ws = new WebSocket(`${base.replace(/^http/, 'ws')}/v1/sessions/${session.id}/ws?token=${encodeURIComponent(t.access)}`);
let timer;
ws.onopen = () => {
  ws.send(JSON.stringify({ t: 'hello', after: 0 }));
  ws.send(JSON.stringify({ t: 'ping', c: Date.now() }));
  setInterval(() => ws.send(JSON.stringify({ t: 'ping', c: Date.now() })), 25_000);
  if (chatty) {
    let n = 0;
    timer = setInterval(() => {
      n++;
      ws.send(JSON.stringify({ t: 'event', body: n % 2 ? { kind: 'chat', text: `hello from ${as} #${n}` } : { kind: 'reaction', emoji: '🔥' } }));
    }, 4000);
  }
};
ws.onmessage = (m) => {
  const d = JSON.parse(m.data);
  if (d.t === 'pong') return log(`clock: rtt ${Date.now() - d.c} ms`);
  if (d.t === 'welcome') return log(`welcome: seq ${d.seq}, ${d.members.length} online, ${d.events.length} past events`);
  if (d.t === 'event') return log(`#${d.seq} ${d.author === t.user.id ? 'me' : d.author.slice(0, 8)}: ${JSON.stringify(d.body)}`);
  log(d.t, JSON.stringify(d));
};
ws.onclose = (e) => {
  clearInterval(timer);
  log(`closed (${e.code})`);
  process.exit(0);
};
process.on('SIGINT', () => ws.close());
