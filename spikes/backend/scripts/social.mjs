#!/usr/bin/env node
// A pretend friend, to try the social side of the app (docs/social.md) with one real phone:
//   node scripts/social.mjs --as mira                      sign in as mira (made the first time), print what
//                                                          her socket receives, and take commands on stdin
//   node scripts/social.mjs --as mira "follow yessine" "msg yessine hello"
//                                                          run these first, then stay connected
//   node scripts/social.mjs --as mira --exit "now dQw4w9WgXcQ Song - Artist"
//                                                          run the commands and leave
// Options: --base URL (default https://kinora-api.yessine.xyz), --as NAME (kept in
// ~/.cache/kdev/guest-NAME.json, the same file as guest.mjs: one pretend person for both),
// --auto-accept (accept follow requests and message requests as they come), --echo (answer every
// message), --covers (give tracks the cover URL of their video id; this script never loads it),
// --exit (don't stay connected).
// Nothing is played and YouTube is never called: a track is only an id, a title and an artist.
//
// Commands (also `help`):
//   me | public on|off | share on|off | display TEXT | bio TEXT
//   follow NAME | unfollow NAME | requests | accept NAME|all | decline NAME | remove NAME
//   block NAME | unblock NAME | blocks | report NAME REASON
//   profile NAME | search TEXT | suggested | friends
//   msg NAME TEXT | track NAME VIDEOID [TITLE - ARTIST] | inbox | inbox requests | open NAME
//   read NAME | accept-msg NAME | delete NAME | unread
//   now VIDEOID [TITLE - ARTIST] | pause | resume | stop
//   like VIDEOID [TITLE - ARTIST] | unlike VIDEOID | playlist NAME VIDEOID...
//   quit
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
const as = opt('--as', null);
const autoAccept = flag('--auto-accept');
const echo = flag('--echo');
const covers = flag('--covers');
const leave = flag('--exit');
if (!as || flag('--help') || flag('-h')) {
  console.error(fs.readFileSync(new URL(import.meta.url), 'utf8').split('\n').slice(1, 25).map((l) => l.replace(/^\/\/ ?/, '')).join('\n'));
  process.exit(as ? 0 : 1);
}
const log = (...a) => console.log(new Date().toISOString().slice(11, 23), ...a);

// ------------------------------------------------------------------ account

const file = path.join(os.homedir(), '.cache', 'kdev', `guest-${as}.json`);
let tokens = null;
const keep = (t) => {
  tokens = t;
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify({ base, refresh: t.refresh }), { mode: 0o600 });
};

async function raw(method, route, body, token) {
  const res = await fetch(base + route, {
    method,
    headers: { ...(body ? { 'content-type': 'application/json' } : {}), ...(token ? { authorization: `Bearer ${token}` } : {}) },
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await res.text();
  let data = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {}
  return { status: res.status, ok: res.ok, data, text };
}

async function signIn() {
  try {
    const kept = JSON.parse(fs.readFileSync(file, 'utf8'));
    if (kept.base === base) {
      const r = await raw('POST', '/v1/auth/refresh', { refresh: kept.refresh });
      if (r.ok) {
        keep(r.data);
        return log(`signed in as ${as} (${r.data.user.id.slice(0, 8)})`);
      }
    }
  } catch {}
  const r = await raw('POST', '/v1/auth/register', { name: as, device: 'social.mjs' });
  if (!r.ok) throw new Error(`can't make the account ${as}: ${r.status} ${r.text}${r.status === 409 ? ' (the name is taken and its token is not on this machine: pick another --as)' : ''}`);
  keep(r.data);
  log(`new account ${as} (${r.data.user.id.slice(0, 8)}), private like every new profile: "public on" opens it`);
}

/** A call as this user; the access token lasts 15 minutes, so a 401 gets a new one once. */
async function call(method, route, body) {
  let r = await raw(method, route, body, tokens.access);
  if (r.status === 401) {
    const fresh = await raw('POST', '/v1/auth/refresh', { refresh: tokens.refresh });
    if (!fresh.ok) throw new Error(`signed out: ${fresh.status} ${fresh.text}`);
    keep(fresh.data);
    r = await raw(method, route, body, tokens.access);
  }
  if (!r.ok) throw new Error(`${method} ${route}: ${r.status} ${r.data?.message ?? r.text}`);
  return r.data;
}

// ------------------------------------------------------------------ what things look like

const who = (u) => `${u.name}${u.display ? ` "${u.display}"` : ''} [${u.public ? 'public' : 'private'}, ${u.followers} followers, ${u.following} following${u.rel.following !== 'none' ? `, I follow: ${u.rel.following}` : ''}${u.rel.follows_me ? ', follows me' : ''}]`;
const song = (t) => `${t.title || t.id} - ${t.artist || '?'} (${t.id})`;
const said = (m) => (m.track ? `[track] ${song(m.track)}${m.text ? ` "${m.text}"` : ''}` : m.text);
const playing = (n) => (n ? `${n.playing ? 'playing' : 'played'} ${song(n.track)}` : 'nothing');
const list = (title, rows) => {
  log(`${title}${rows.length ? '' : ': none'}`);
  rows.forEach((r) => console.log(`    ${r}`));
};

/** "VIDEOID Title - Artist" (the words after the id) as a track. */
function track(id, words) {
  const [title, artist] = words.join(' ').split(/\s+-\s+/);
  return {
    id,
    title: title || `Pretend song ${id}`,
    artist: artist || 'social.mjs',
    cover: covers ? `https://i.ytimg.com/vi/${id}/mqdefault.jpg` : null,
    duration: 212,
  };
}

const u = (name) => `/v1/users/${encodeURIComponent(name)}`;
const conversationWith = (name) => call('POST', '/v1/conversations', { to: name });
let last = null; // what "pause" and "resume" repeat

// ------------------------------------------------------------------ commands

const commands = {
  async me() {
    const p = await call('GET', '/v1/me/profile');
    log(`${who(p)}, sharing what I play: ${p.share_listening ? 'yes' : 'no'}${p.bio ? `, bio: ${p.bio}` : ''}`);
  },
  async public(v) {
    const p = await call('PATCH', '/v1/me/profile', { public: v !== 'off' });
    log(`profile is ${p.public ? 'public' : 'private'}`);
  },
  async share(v) {
    const p = await call('PATCH', '/v1/me/profile', { share_listening: v !== 'off' });
    log(`sharing what I play: ${p.share_listening ? 'yes' : 'no'}`);
  },
  async display(...w) {
    log(`display name: ${(await call('PATCH', '/v1/me/profile', { display: w.join(' ') })).display}`);
  },
  async bio(...w) {
    log(`bio: ${(await call('PATCH', '/v1/me/profile', { bio: w.join(' ') })).bio}`);
  },
  async follow(name) {
    const r = await call('POST', `${u(name)}/follow`);
    log(r.following === 'yes' ? `following ${name}` : `asked to follow ${name} (private: they accept or decline)`);
  },
  async unfollow(name) {
    await call('DELETE', `${u(name)}/follow`);
    log(`not following ${name} (or the request is cancelled)`);
  },
  async requests() {
    list('follow requests', (await call('GET', '/v1/me/requests')).map(who));
  },
  async accept(name) {
    const names = name && name !== 'all' ? [name] : (await call('GET', '/v1/me/requests')).map((r) => r.name);
    for (const n of names) {
      await call('POST', `/v1/me/requests/${encodeURIComponent(n)}/accept`);
      log(`accepted ${n}`);
    }
    if (!names.length) log('no follow request to accept');
  },
  async decline(name) {
    await call('DELETE', `/v1/me/requests/${encodeURIComponent(name)}`);
    log(`declined ${name}`);
  },
  async remove(name) {
    await call('DELETE', `/v1/me/followers/${encodeURIComponent(name)}`);
    log(`${name} no longer follows me`);
  },
  async block(name) {
    await call('POST', `${u(name)}/block`);
    log(`blocked ${name}`);
  },
  async unblock(name) {
    await call('DELETE', `${u(name)}/block`);
    log(`unblocked ${name}`);
  },
  async blocks() {
    list('blocked', (await call('GET', '/v1/me/blocks')).map(who));
  },
  async report(name, ...w) {
    await call('POST', `${u(name)}/report`, { reason: w.join(' ') || 'reported from social.mjs' });
    log(`reported ${name}`);
  },
  async profile(name) {
    const p = await call('GET', u(name));
    log(who(p));
    if (!p.visible) return console.log('    private: likes, playlists and listening are hidden');
    console.log(`    now: ${playing(p.now)}`);
    console.log(`    likes: ${p.likes.length ? p.likes.map(song).join('; ') : 'none'}`);
    console.log(`    playlists: ${p.playlists.length ? p.playlists.map((l) => `${l.name} (${l.count})`).join('; ') : 'none'}`);
  },
  async search(...w) {
    list(`search "${w.join(' ')}"`, (await call('GET', `/v1/users/search?q=${encodeURIComponent(w.join(' '))}`)).map(who));
  },
  async suggested() {
    list('suggested', (await call('GET', '/v1/users/suggested')).map((s) => `${s.reason}: ${who(s)}`));
  },
  async friends() {
    list('friends listening', (await call('GET', '/v1/me/friends/now')).map((n) => `${n.user.name}: ${playing(n)}`));
  },
  async msg(name, ...w) {
    const c = await conversationWith(name);
    const m = await call('POST', `/v1/conversations/${c.id}/messages`, { text: w.join(' ') });
    log(`to ${name}: ${said(m)} (#${m.id})`);
  },
  async track(name, id, ...w) {
    if (!id) throw new Error('track NAME VIDEOID [TITLE - ARTIST]');
    const c = await conversationWith(name);
    const m = await call('POST', `/v1/conversations/${c.id}/messages`, { track: track(id, w) });
    log(`to ${name}: ${said(m)} (#${m.id})`);
  },
  async inbox(what) {
    const requests = what === 'requests';
    const rows = await call('GET', `/v1/conversations?requests=${requests ? 1 : 0}`);
    list(requests ? 'message requests' : 'inbox', rows.map((c) => `${c.with.name}${c.unread ? ` (${c.unread} unread)` : ''}: ${c.last ? said(c.last) : ''}`));
  },
  async open(name) {
    const c = await conversationWith(name);
    const rows = await call('GET', `/v1/conversations/${c.id}/messages?limit=30`);
    list(`with ${name}${c.request ? ' (a request)' : ''}${c.seen ? `, they read up to #${c.seen}` : ''}`, rows.map((m) => `#${m.id} ${m.author === tokens.user.id ? 'me' : name}: ${said(m)}`));
  },
  async read(name) {
    const c = await conversationWith(name);
    if (!c.last) return log(`nothing to read with ${name}`);
    await call('POST', `/v1/conversations/${c.id}/read`, { upto: c.last.id });
    log(`read ${name}'s messages up to #${c.last.id}${c.request ? ' (a request: they are not told until it is accepted)' : ''}`);
  },
  async 'accept-msg'(name) {
    const c = await conversationWith(name);
    await call('POST', `/v1/conversations/${c.id}/accept`);
    log(`accepted the message request of ${name}`);
  },
  async delete(name) {
    const c = await conversationWith(name);
    await call('DELETE', `/v1/conversations/${c.id}`);
    log(c.request ? `declined the message request of ${name}` : `deleted the conversation with ${name} (for me)`);
  },
  async unread() {
    const n = await call('GET', '/v1/me/unread');
    log(`unread: ${n.messages} messages, ${n.requests} message requests, ${n.follow_requests} follow requests`);
  },
  async now(id, ...w) {
    if (!id) throw new Error('now VIDEOID [TITLE - ARTIST]');
    last = track(id, w);
    await call('POST', '/v1/me/now', { track: last, playing: true });
    log(`now playing ${song(last)}`);
  },
  async pause() {
    if (!last) throw new Error('nothing plays: now VIDEOID first');
    await call('POST', '/v1/me/now', { track: last, playing: false });
    log(`paused ${song(last)}`);
  },
  async resume() {
    if (!last) throw new Error('nothing plays: now VIDEOID first');
    await call('POST', '/v1/me/now', { track: last, playing: true });
    log(`playing ${song(last)} again`);
  },
  async stop() {
    last = null;
    await call('POST', '/v1/me/now', { track: null, playing: false });
    log('cleared what I play');
  },
  // Likes and playlists the way the app syncs them (library documents), so the profile has something to show.
  async like(id, ...w) {
    if (!id) throw new Error('like VIDEOID [TITLE - ARTIST]');
    const t = track(id, w);
    await call('PUT', `/v1/library/like/${encodeURIComponent(id)}`, { body: { track: t, at: Date.now() } });
    log(`liked ${song(t)}`);
  },
  async unlike(id) {
    await call('DELETE', `/v1/library/like/${encodeURIComponent(id)}`);
    log(`unliked ${id}`);
  },
  async playlist(name, ...ids) {
    if (!name || !ids.length) throw new Error('playlist NAME VIDEOID...');
    const id = `social-${name.toLowerCase().replace(/[^a-z0-9]+/g, '-')}`;
    const now = Date.now();
    await call('PUT', `/v1/library/playlist/${id}`, { body: { id, name, tracks: ids.map((i) => track(i, [])), created: now, updated: now } });
    log(`playlist ${name} with ${ids.length} songs`);
  },
  help() {
    console.log(fs.readFileSync(new URL(import.meta.url), 'utf8').split('\n').slice(15, 25).map((l) => l.replace(/^\/\/ ?/, '')).join('\n'));
  },
  quit() {
    process.exit(0);
  },
};

async function run(line) {
  const [cmd, ...rest] = line.trim().split(/\s+/);
  if (!cmd) return;
  const f = Object.hasOwn(commands, cmd) ? commands[cmd] : null;
  if (!f) return console.error(`unknown command "${cmd}" (help lists them)`);
  try {
    await f(...rest);
  } catch (e) {
    console.error(`  ${e.message}`);
  }
}

// ------------------------------------------------------------------ the socket

let ws = null;
let wait = 1000;
function connect() {
  ws = new WebSocket(`${base.replace(/^http/, 'ws')}/v1/me/socket`);
  const pings = setInterval(() => ws.readyState === WebSocket.OPEN && ws.send(JSON.stringify({ t: 'ping' })), 25_000);
  ws.onopen = () => ws.send(JSON.stringify({ t: 'hello', token: tokens.access }));
  ws.onmessage = (m) => void incoming(JSON.parse(m.data)).catch((e) => console.error(`  ${e.message}`));
  ws.onclose = async (e) => {
    clearInterval(pings);
    log(`socket closed (${e.code}), again in ${wait / 1000} s`);
    await new Promise((r) => setTimeout(r, wait));
    wait = Math.min(wait * 2, 30_000);
    // A fresh access token for the hello (the old one may be over).
    const fresh = await raw('POST', '/v1/auth/refresh', { refresh: tokens.refresh }).catch(() => null);
    if (fresh?.ok) keep(fresh.data);
    connect();
  };
  ws.onerror = () => {};
}

async function incoming(d) {
  if (d.t === 'pong') return;
  if (d.t === 'ready') {
    wait = 1000;
    return log('socket ready');
  }
  if (d.t === 'unread') return log(`<- unread: ${d.messages} messages, ${d.requests} message requests, ${d.follow_requests} follow requests`);
  if (d.t === 'follow') {
    log(`<- ${d.user.name} ${d.requested ? 'asks to follow me' : 'follows me'}`);
    if (d.requested && autoAccept) await run(`accept ${d.user.name}`);
    return;
  }
  if (d.t === 'accepted') return log(`<- ${d.user.name} accepted my follow request`);
  if (d.t === 'now') return log(`<- ${d.user.name}: ${playing(d.now)}`);
  if (d.t === 'read') return log(`<- read up to #${d.upto} in ${d.conversation.slice(0, 8)}`);
  if (d.t === 'message') {
    const mine = d.message.author === tokens.user.id;
    const other = d.conversation.with.name;
    log(`<- ${mine ? `me to ${other}` : other}${d.conversation.request ? ' (a request)' : ''}: ${said(d.message)} (#${d.message.id})`);
    if (mine) return;
    if (d.conversation.request && autoAccept) await run(`accept-msg ${other}`);
    if (echo) await run(`msg ${other} you said: ${d.message.text ?? song(d.message.track)}`);
    return;
  }
  log(`<- ${JSON.stringify(d)}`);
}

// ------------------------------------------------------------------ go

await signIn();
if (!leave) connect();
for (const line of args) await run(line);
if (leave) process.exit(0);

process.stdin.setEncoding('utf8');
let buffer = '';
let chain = Promise.resolve();
process.stdin.on('data', (chunk) => {
  buffer += chunk;
  const lines = buffer.split('\n');
  buffer = lines.pop();
  for (const l of lines) chain = chain.then(() => run(l));
});
process.on('SIGINT', () => process.exit(0));
