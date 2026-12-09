#!/usr/bin/env node
// A pretend second phone, to try sessions with one real phone:
//   node scripts/guest.mjs ABCDEF                  join the session with that code and print what happens
//   node scripts/guest.mjs ABCDEF --chatty         ...and send a chat line and a reaction every few seconds
//   node scripts/guest.mjs --create party          start a session (prints its code) for the phone to join
//   node scripts/guest.mjs --create listen --host-playing dQw4w9WgXcQ
//                                                  be a pretend host of a listen session: publish a playback state
//                                                  for that video id (a clock that runs; nothing is played and
//                                                  YouTube is never called). Options: --title T --artist A
//                                                  --duration SECONDS (default 212) --from SECONDS (default 0).
//                                                  Then type on stdin: pause | play | seek SECONDS | track VIDEOID | quit
//   node scripts/guest.mjs ABCDEF --follow         be a pretend guest: print each state of the host, and the drift of
//                                                  a pretend player that started on the host's first state and has
//                                                  run on this machine's clock since (how steady the host's
//                                                  timeline is: on a good network it stays within a few tens of ms).
// Options: --base URL (default https://kinora-api.yessine.xyz), --as NAME (a name-only account, made the
// first time and kept in ~/.cache/kdev/guest-NAME.json).
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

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
const create = opt('--create', null);
const chatty = flag('--chatty');
const follow = flag('--follow');
const hostPlaying = opt('--host-playing', null);
const title = opt('--title', 'Pretend song');
const artist = opt('--artist', 'guest.mjs');
const duration = Number(opt('--duration', '212'));
const from = Number(opt('--from', '0'));
const code = args[0];
if (!create && !code) {
  console.error('usage: guest.mjs CODE [--chatty] [--follow] | --create party|listen|remote [--host-playing VIDEOID]  [--base URL] [--as NAME]');
  process.exit(1);
}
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
  const file = path.join(os.homedir(), '.cache', 'kdev', `guest-${as}.json`);
  try {
    const kept = JSON.parse(fs.readFileSync(file, 'utf8'));
    if (kept.base === base) {
      const t = await call('POST', '/v1/auth/refresh', { refresh: kept.refresh });
      fs.writeFileSync(file, JSON.stringify({ base, refresh: t.refresh }), { mode: 0o600 });
      log(`signed in as ${as} (${t.user.id.slice(0, 8)})`);
      return t;
    }
  } catch {}
  const t = await call('POST', '/v1/auth/register', { name: as, device: 'guest.mjs' });
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify({ base, refresh: t.refresh }), { mode: 0o600 });
  log(`new account ${as} (${t.user.id.slice(0, 8)})`);
  return t;
}

const t = await signIn();
const session = create
  ? await call('POST', '/v1/sessions', { mode: create }, t.access)
  : await call('POST', '/v1/sessions/join', { code }, t.access);
log(`${create ? 'started' : 'joined'} ${session.mode} session ${session.code} (${session.id.slice(0, 8)})`);

const ws = new WebSocket(`${base.replace(/^http/, 'ws')}/v1/sessions/${session.id}/ws?token=${encodeURIComponent(t.access)}`);
const sendJson = (m) => ws.readyState === WebSocket.OPEN && ws.send(JSON.stringify(m));

// The server's clock, as the app estimates it: from the quickest of the recent pings.
let samples = [];
let offset = 0;
const serverNow = () => Date.now() + offset;
const ping = () => sendJson({ t: 'ping', c: Date.now() });
function pong(d) {
  const now = Date.now();
  const rtt = now - d.c;
  samples = [...samples, { rtt, offset: d.s - (d.c + rtt / 2), at: now }].filter((x) => now - x.at < 120_000).slice(-12);
  const best = samples.reduce((a, b) => (b.rtt < a.rtt ? b : a));
  if (Math.round(best.offset) !== offset || samples.length === 6) log(`clock: server ${best.offset >= 0 ? '+' : ''}${Math.round(best.offset)} ms, best round trip ${best.rtt} ms`);
  offset = Math.round(best.offset);
}

// --host-playing: a pretend engine (a position that runs with the clock), published like the app's host does.
const fake = { track: { id: hostPlaying, title, artist, cover: null, duration }, base: from, since: 0, playing: true };
const fakePos = () => (fake.playing ? fake.base + (serverNow() - fake.since) / 1000 : fake.base);
function publish(why) {
  let position = fakePos();
  if (fake.playing && position >= fake.track.duration) {
    // The song is over: again from the start.
    fake.base = position = 0;
    fake.since = serverNow();
  }
  const body = { track: fake.track, position: Math.round(position * 1000) / 1000, playing: fake.playing, rate: 1, mixing: false, at: serverNow() };
  sendJson({ t: 'state', body });
  if (why) log(`host: ${why}: ${fake.track.id} at ${position.toFixed(2)} s, ${fake.playing ? 'playing' : 'paused'}`);
}
function hostCommand(line) {
  const [cmd, arg] = line.trim().split(/\s+/);
  if (cmd === 'pause' && fake.playing) {
    fake.base = fakePos();
    fake.playing = false;
  } else if (cmd === 'play' && !fake.playing) {
    fake.since = serverNow();
    fake.playing = true;
  } else if (cmd === 'seek' && isFinite(Number(arg))) {
    fake.base = Number(arg);
    fake.since = serverNow();
  } else if (cmd === 'track' && arg) {
    fake.track = { ...fake.track, id: arg, title: `Pretend song ${arg}` };
    fake.base = 0;
    fake.since = serverNow();
  } else if (cmd === 'quit') return ws.close();
  else return console.error('pause | play | seek SECONDS | track VIDEOID | quit');
  publish(cmd);
}

// --follow: a pretend player. It jumps to where the host is when the host's song, pause or position
// changes for real (a seek), and otherwise runs on this clock; the drift is what a phone would have to correct.
const player = { id: null, base: 0, since: 0, playing: false };
function followState(d) {
  const h = d.body;
  const now = serverNow();
  const expected = h.playing ? h.position + ((now - h.at) / 1000) * (h.rate || 1) : h.position;
  const own = player.playing ? player.base + (now - player.since) / 1000 : player.base;
  const drift = (own - expected) * 1000;
  const what = `${h.track ? `${h.track.id} "${h.track.title}"` : 'nothing'} at ${h.position.toFixed(2)} s, ${h.playing ? 'playing' : 'paused'}${h.mixing ? ', mixing' : ''}`;
  const age = `sent ${Math.round(now - h.at)} ms ago`;
  if (!h.track) return log(`host: ${what}`);
  if (player.id !== h.track.id || player.playing !== h.playing || Math.abs(drift) > 300) {
    const why = player.id !== h.track.id ? 'new song' : player.playing !== h.playing ? (h.playing ? 'resumed' : 'paused') : `jumped ${Math.round(-drift)} ms`;
    Object.assign(player, { id: h.track.id, base: expected, since: now, playing: h.playing });
    return log(`host: ${what} (${age}) -> ${why}, following from ${expected.toFixed(2)} s`);
  }
  log(`host: ${what} (${age}), drift ${drift >= 0 ? '+' : ''}${drift.toFixed(0)} ms`);
}

let timer;
ws.onopen = () => {
  sendJson({ t: 'hello', after: 0 });
  // A quick burst for a good first clock, then a steady ping (it also keeps the socket open).
  for (let i = 0; i < 6; i++) setTimeout(ping, i * 150);
  setInterval(ping, 10_000);
  if (chatty) {
    let n = 0;
    timer = setInterval(() => {
      n++;
      sendJson({ t: 'event', body: n % 2 ? { kind: 'chat', text: `hello from ${as} #${n}` } : { kind: 'reaction', emoji: '🔥' } });
    }, 4000);
  }
  if (hostPlaying) {
    // Once the clock is known: start, then a state every two seconds (and on each command).
    setTimeout(() => {
      fake.since = serverNow();
      publish('start');
      setInterval(() => publish(null), 2000);
      process.stdin.setEncoding('utf8');
      let buffer = '';
      process.stdin.on('data', (chunk) => {
        buffer += chunk;
        const lines = buffer.split('\n');
        buffer = lines.pop();
        lines.filter((l) => l.trim()).forEach(hostCommand);
      });
    }, 1200);
  }
};
ws.onmessage = (m) => {
  const d = JSON.parse(m.data);
  if (d.t === 'pong') return pong(d);
  if (d.t === 'welcome') {
    log(`welcome: seq ${d.seq}, ${d.members.length} online, ${d.events.length} past events${d.state === undefined ? ' (this server does not relay playback states yet)' : ''}`);
    if (d.state && (follow || !hostPlaying)) followState(d.state);
    return;
  }
  if (d.t === 'state') return hostPlaying && d.author === t.user.id ? null : followState(d);
  if (d.t === 'event') return log(`#${d.seq} ${d.author === t.user.id ? 'me' : d.author.slice(0, 8)}: ${JSON.stringify(d.body)}`);
  log(d.t, JSON.stringify(d));
};
ws.onclose = (e) => {
  clearInterval(timer);
  log(`closed (${e.code})`);
  process.exit(0);
};
process.on('SIGINT', () => ws.close());
