// The dev bridge's laptop side: the app (iPhone or web page) connects here by WebSocket, and the
// kdev CLI talks to it over HTTP on loopback. Run through `kdev serve`.
//   app -> server: {t:'hello', platform} {t:'log', level, msg} {t:'ack', id, ok} {t:'state', id, state}
//   server -> app: {t:'nav', id, screen, params} {t:'state', id} {t:'ping'}
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { WebSocketServer } from 'ws';

const PORT = Number(process.env.KDEV_PORT || 8093);
const DIR = process.env.KDEV_DIR || path.join(os.homedir(), '.cache', 'kdev');
const LOG = path.join(DIR, 'device.log');
fs.mkdirSync(DIR, { recursive: true });
try {
  if (fs.statSync(LOG).size > 5_000_000) fs.truncateSync(LOG);
} catch {}

const stamp = () => new Date().toISOString().slice(11, 23);
const write = (line) => fs.appendFileSync(LOG, `${stamp()} ${line}\n`);

const clients = new Set(); // { ws, platform, since, from }
const waiting = new Map(); // id -> (message) => void
let nextId = 1;

const loopback = (req) => ['127.0.0.1', '::1', '::ffff:127.0.0.1'].includes(req.socket.remoteAddress);

function ask(client, message, ms) {
  return new Promise((resolve) => {
    const id = nextId++;
    const timer = setTimeout(() => {
      waiting.delete(id);
      resolve(null);
    }, ms);
    waiting.set(id, (reply) => {
      clearTimeout(timer);
      waiting.delete(id);
      resolve(reply);
    });
    client.ws.send(JSON.stringify({ ...message, id }));
  });
}

const pick = (to) => [...clients].filter((c) => !to || c.platform === to);

async function body(req) {
  let text = '';
  for await (const chunk of req) text += chunk;
  return text ? JSON.parse(text) : {};
}

const server = http.createServer(async (req, res) => {
  const reply = (code, value) => {
    res.writeHead(code, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify(value));
  };
  if (!loopback(req)) return reply(403, { error: 'loopback only' });
  const url = new URL(req.url, 'http://x');
  try {
    if (url.pathname === '/status') {
      return reply(200, {
        pid: process.pid,
        port: PORT,
        clients: [...clients].map((c) => ({ platform: c.platform, from: c.from, since: c.since })),
      });
    }
    if (url.pathname === '/nav' && req.method === 'POST') {
      const { screen, params, to } = await body(req);
      const targets = pick(to);
      if (targets.length === 0) return reply(404, { error: `no app connected${to ? ` (${to})` : ''}` });
      const acks = await Promise.all(targets.map((c) => ask(c, { t: 'nav', screen, params: params || {} }, 3000)));
      const results = targets.map((c, i) => ({ platform: c.platform, shown: !!acks[i]?.ok, answered: !!acks[i] }));
      return reply(200, { screen, results });
    }
    if (url.pathname === '/state') {
      const targets = pick(url.searchParams.get('to') || undefined);
      const client = targets[targets.length - 1];
      if (!client) return reply(404, { error: 'no app connected' });
      const answer = await ask(client, { t: 'state' }, 5000);
      return answer ? reply(200, answer.state) : reply(504, { error: 'the app did not answer' });
    }
    if (url.pathname === '/do' && req.method === 'POST') {
      const { to, ...op } = await body(req);
      const targets = pick(to);
      const client = targets[targets.length - 1];
      if (!client) return reply(404, { error: 'no app connected' });
      const answer = await ask(client, { t: 'do', ...op }, op.op === 'eval' ? 30000 : 5000);
      return answer ? reply(answer.ok ? 200 : 500, { ok: answer.ok, value: answer.value }) : reply(504, { error: 'the app did not answer' });
    }
    reply(404, { error: 'not found' });
  } catch (e) {
    reply(500, { error: String(e) });
  }
});

const wss = new WebSocketServer({ server });
wss.on('connection', (ws, req) => {
  const client = { ws, platform: '?', since: Date.now(), from: req.socket.remoteAddress };
  clients.add(client);
  ws.on('message', (data) => {
    let m;
    try {
      m = JSON.parse(String(data));
    } catch {
      return;
    }
    if (m.t === 'hello') {
      client.platform = String(m.platform || '?');
      write(`[bridge] ${client.platform} connected from ${client.from}`);
    } else if (m.t === 'log') {
      write(`${client.platform} ${String(m.level || 'log').toUpperCase()} ${m.msg}`);
    } else if ((m.t === 'ack' || m.t === 'state' || m.t === 'result') && waiting.has(m.id)) {
      waiting.get(m.id)(m);
    }
  });
  ws.on('close', () => {
    clients.delete(client);
    write(`[bridge] ${client.platform} disconnected`);
  });
  ws.on('error', () => {});
});

server.listen(PORT, '0.0.0.0', () => write(`[bridge] listening on :${PORT} (pid ${process.pid})`));
process.on('SIGTERM', () => process.exit(0));
