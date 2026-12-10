/**
 * A stand-in for the social API (spikes/backend/docs/social.md) for the web preview: made-up people,
 * conversations and listening activity, kept in memory. src/social/transport.web.ts routes the social
 * layer here, so every social screen renders without a server.
 *
 * URL query `social=` (comma separated): signedout (no Kinora account), empty (a new account: nobody
 * followed, no messages), flaky (sending a message fails), incoming (a message arrives a moment after start).
 */
import { ApiError, type User } from '../../api/client';
import type { Socket, SocketHandlers } from '../../social/socket';
import type { Conversation, Following, Message, MyProfile, Now, Profile, SocketEvent, Suggested, Track, Unread, UserCard } from '../../social/types';
import { art } from './art';
import { songs } from './catalog';

const query = typeof location !== 'undefined' ? new URLSearchParams(location.search) : new URLSearchParams();
const flags = new Set((query.get('social') ?? '').split(',').filter(Boolean));
const frozen = query.has('freeze');
const empty = flags.has('empty');

const ME: User = { id: 'u-me', email: null, name: 'sam' };
export const socialUser = (): User | null => (flags.has('signedout') ? null : ME);
export const useSocialUser = socialUser;

const track = (i: number): Track => {
  const s = songs[i % songs.length];
  return { id: s.id, title: s.title, artist: s.artist, cover: s.cover, duration: s.duration };
};
const START = Date.now();
const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

type Person = {
  id: string;
  name: string;
  display: string | null;
  bio: string | null;
  public: boolean;
  followers: number;
  following: number;
  /** Me to them, and them to me. */
  mine: Following;
  theirs: boolean;
  share: boolean;
  now: Now | null;
  likes: number[];
  playlists: [string, number][];
  blocked?: boolean;
  /** They asked to follow me. */
  asked?: boolean;
  reason?: string;
};

const person = (p: Partial<Person> & { name: string }): Person => ({
  id: `u-${p.name}`,
  display: null,
  bio: null,
  public: true,
  followers: 0,
  following: 0,
  mine: 'none',
  theirs: false,
  share: true,
  now: null,
  likes: [],
  playlists: [],
  ...p,
});

const PEOPLE: Person[] = [
  person({ name: 'mia', display: 'Mia Laurent', bio: 'House on weekdays, disco on weekends. Lyon.', followers: 214, following: 180, mine: 'yes', theirs: true, now: { track: track(3), playing: true, at: START - 2 * MIN }, likes: [3, 0, 6, 9, 12, 14, 1, 5], playlists: [['After hours', 42], ['Sunday reset', 18], ['Gym', 31]] }),
  person({ name: 'leo', display: 'Leo Marchetti', bio: 'Digging for B-sides.', followers: 98, following: 143, mine: 'yes', theirs: true, now: { track: track(8), playing: true, at: START - 6 * MIN }, likes: [8, 11, 2, 4, 7], playlists: [['Warehouse', 56], ['Slow ones', 12]] }),
  person({ name: 'kai', display: 'Kai', bio: null, public: false, followers: 41, following: 67, mine: 'yes', theirs: true, now: { track: track(5), playing: false, at: START - 3 * HOUR }, likes: [5, 13, 10], playlists: [['Night bus', 23]] }),
  person({ name: 'noor', display: 'Noor Haddad', bio: 'Radio host. Send me things I have not heard.', followers: 1320, following: 402, mine: 'yes', theirs: false, now: { track: track(12), playing: false, at: START - 26 * HOUR }, likes: [12, 15, 0, 9], playlists: [['On air', 88]] }),
  person({ name: 'ines', display: 'Inès Morel', bio: 'Mostly techno. Sometimes not.', public: false, followers: 76, following: 91, reason: 'Followed by mia and leo' }),
  person({ name: 'zoe', display: 'Zoe Tanaka', bio: 'Tokyo → Berlin. Vinyl only (not really).', followers: 502, following: 233, theirs: true, likes: [1, 6, 14, 3, 10, 2], playlists: [['Kissa', 27], ['Run', 40]], now: { track: track(1), playing: true, at: START - 1 * MIN }, reason: 'Follows you' }),
  person({ name: 'ravi', display: 'Ravi Menon', bio: null, followers: 12, following: 30, reason: 'Also likes Nova Drift', likes: [0, 6, 14], playlists: [] }),
  person({ name: 'bokbok', display: 'Bok Bok', bio: 'Night Slugs.', followers: 8421, following: 120, mine: 'requested', public: false }),
  person({ name: 'dana', display: 'Dana Whitfield', public: false, followers: 9, following: 14, reason: 'New on Kinora' }),
  person({ name: 'theo', display: 'Théo Blanc', bio: 'Bass player.', public: false, followers: 33, following: 58, asked: true }),
  person({ name: 'june', display: 'June Park', followers: 150, following: 149, asked: true }),
  person({ name: 'ash', display: 'Ash Meridian', bio: 'Official.', followers: 20400, following: 3, reason: 'Also likes Ash Meridian', likes: [8, 11], playlists: [['Cathedral of Wires', 9]] }),
  person({ name: 'oldfoe', display: 'Old Foe', blocked: true }),
];
if (empty) {
  for (const p of PEOPLE) {
    p.mine = 'none';
    p.theirs = false;
    p.asked = false;
    if (p.name === 'zoe') p.reason = 'Popular on Kinora';
    if (p.name === 'ines') p.reason = 'New on Kinora';
  }
}
const byName = (name: string) => PEOPLE.find((p) => p.name === name.toLowerCase());

let me: MyProfile = {
  id: ME.id,
  name: 'sam',
  display: 'Sam Okafor',
  bio: 'Two decks and a dream.',
  seed: ME.id,
  public: false,
  followers: empty ? 0 : PEOPLE.filter((p) => p.theirs).length,
  following: empty ? 0 : PEOPLE.filter((p) => p.mine === 'yes').length,
  rel: { following: 'none', follows_me: false },
  share_listening: true,
};

const card = (p: Person): UserCard => ({
  id: p.id,
  name: p.name,
  display: p.display,
  bio: p.bio,
  seed: p.id,
  public: p.public,
  followers: p.followers,
  following: p.following,
  rel: { following: p.mine, follows_me: p.theirs },
});
const visible = (p: Person) => p.public || p.mine === 'yes';
const profile = (p: Person): Profile => {
  const v = visible(p);
  return {
    ...card(p),
    visible: v,
    now: v && p.share ? p.now : null,
    likes: v ? p.likes.map(track) : null,
    playlists: v ? p.playlists.map(([name, count], i) => ({ id: `${p.id}-pl${i}`, name, count, cover: art(name + p.name) })) : null,
  };
};

// ------------------------------------------------------------------ messages

let nextMessage = 1;
const messages = new Map<string, Message[]>();
type Chat = { id: string; with: string; request: boolean; unread: number; seen: number | null };
const chats: Chat[] = [];

function say(conversation: string, author: string, ago: number, body: string | Track): Message {
  const m: Message = {
    id: nextMessage++,
    conversation,
    author,
    at: START - ago,
    text: typeof body === 'string' ? body : null,
    track: typeof body === 'string' ? null : body,
    kind: typeof body === 'string' ? 'text' : 'track',
  };
  messages.set(conversation, [...(messages.get(conversation) ?? []), m]);
  return m;
}

function seed() {
  chats.push({ id: 'c-mia', with: 'mia', request: false, unread: 0, seen: null });
  say('c-mia', 'u-mia', 2 * DAY + 3 * HOUR, 'did you hear the new Pale Harbor yet');
  say('c-mia', ME.id, 2 * DAY + 3 * HOUR - 2 * MIN, 'not yet, is it good?');
  say('c-mia', 'u-mia', 2 * DAY + 3 * HOUR - 3 * MIN, track(1));
  say('c-mia', 'u-mia', 2 * DAY + 3 * HOUR - 3 * MIN - 20_000, 'start here. the second half is unreal');
  say('c-mia', ME.id, DAY + 2 * HOUR, 'ok you were right');
  say('c-mia', ME.id, DAY + 2 * HOUR - MIN, 'played it three times on the way home');
  say('c-mia', 'u-mia', 50 * MIN, 'told you 😌');
  say('c-mia', 'u-mia', 49 * MIN, 'what are you on right now?');
  say('c-mia', ME.id, 31 * MIN, track(0));
  const last = say('c-mia', ME.id, 30 * MIN, 'this one. it mixes into Glass Hours perfectly');
  chats[0].seen = Number(last.id);

  chats.push({ id: 'c-leo', with: 'leo', request: false, unread: 2, seen: null });
  say('c-leo', ME.id, 5 * HOUR, 'are we still on for saturday?');
  say('c-leo', 'u-leo', 14 * MIN, 'yes. bringing the good speaker');
  say('c-leo', 'u-leo', 12 * MIN, track(8));

  chats.push({ id: 'c-kai', with: 'kai', request: false, unread: 0, seen: null });
  say('c-kai', 'u-kai', 3 * DAY, 'that playlist is still on repeat');
  say('c-kai', ME.id, 3 * DAY - HOUR, 'adding more this week');

  chats.push({ id: 'c-noor', with: 'noor', request: false, unread: 0, seen: null });
  say('c-noor', ME.id, 9 * DAY, track(12));

  chats.push({ id: 'c-ravi', with: 'ravi', request: true, unread: 0, seen: null });
  say('c-ravi', 'u-ravi', 4 * HOUR, 'hey! saw you like Nova Drift too. have you heard their live set?');
  chats.push({ id: 'c-dana', with: 'dana', request: true, unread: 0, seen: null });
  say('c-dana', 'u-dana', 2 * DAY, track(6));
}
if (!empty) seed();

const conversation = (c: Chat): Conversation => ({
  id: c.id,
  with: card(byName(c.with)!),
  last: messages.get(c.id)?.at(-1) ?? null,
  unread: c.unread,
  request: c.request,
  seen: c.seen,
});
const lastAt = (c: Chat) => messages.get(c.id)?.at(-1)?.at ?? 0;
const unread = (): Unread => ({
  messages: chats.filter((c) => !c.request).reduce((n, c) => n + c.unread, 0),
  requests: chats.filter((c) => c.request).length,
  follow_requests: PEOPLE.filter((p) => p.asked).length,
});

// ------------------------------------------------------------------ realtime

const sockets = new Set<SocketHandlers>();
const emit = (e: SocketEvent) => sockets.forEach((s) => s.onEvent(e));

export function openSocket(handlers: SocketHandlers): Socket {
  sockets.add(handlers);
  setTimeout(() => handlers.onLive(false), 0);
  let timer: ReturnType<typeof setTimeout> | undefined;
  if (flags.has('incoming')) {
    timer = setTimeout(() => {
      const c = chats.find((x) => x.id === 'c-leo');
      if (!c) return;
      c.unread++;
      emit({ t: 'message', message: say(c.id, 'u-leo', 0, 'doors at nine, don’t be late'), conversation: conversation(c) });
      emit({ t: 'unread', ...unread() });
    }, 250);
  }
  return {
    stop() {
      clearTimeout(timer);
      sockets.delete(handlers);
    },
  };
}

/** A live preview answers back: the message is read, then a short reply comes. */
function answer(c: Chat, sent: Message) {
  if (frozen || c.request) return;
  const who = byName(c.with)!;
  setTimeout(() => {
    c.seen = Number(sent.id);
    emit({ t: 'read', conversation: c.id, upto: Number(sent.id), by: who.id });
  }, 1400);
  setTimeout(() => {
    const reply = say(c.id, who.id, 0, sent.track ? 'ooh, queueing it' : 'ha, yes');
    emit({ t: 'message', message: { ...reply, at: Date.now() }, conversation: conversation(c) });
  }, 3200);
}

// ------------------------------------------------------------------ the API

const no = (status: number, code: string): never => {
  throw new ApiError(status, code, code);
};

export async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  await new Promise((r) => setTimeout(r, 30));
  if (!socialUser()) no(401, 'signed_out');
  return route(method, path, (body ?? {}) as Record<string, unknown>) as T;
}

function route(method: string, path: string, body: Record<string, unknown>): unknown {
  const [plain, search = ''] = path.split('?');
  const q = new URLSearchParams(search);
  const seg = plain.replace(/^\/v1\//, '').split('/').map(decodeURIComponent);
  const is = (m: string, ...pattern: string[]) => m === method && pattern.length === seg.length && pattern.every((p, i) => p === '*' || p === seg[i]);
  const them = () => {
    const p = byName(seg[1] ?? '');
    return p && !p.blocked ? p : no(404, 'not_found');
  };
  const chat = () => chats.find((c) => c.id === seg[1]) ?? no(404, 'not_found');

  if (is('GET', 'me', 'profile')) return me;
  if (is('PATCH', 'me', 'profile')) {
    me = { ...me, ...body };
    if (body.public) for (const p of PEOPLE) if (p.asked) (p.asked = false), (p.theirs = true), me.followers++;
    return me;
  }
  if (is('GET', 'me', 'unread')) return unread();
  if (is('POST', 'me', 'now')) return null;
  if (is('GET', 'me', 'friends', 'now'))
    return PEOPLE.filter((p) => p.mine === 'yes' && p.share && p.now && !p.blocked)
      .map((p) => ({ ...p.now!, user: card(p) }))
      .sort((a, b) => Number(b.playing) - Number(a.playing) || b.at - a.at);
  if (is('GET', 'me', 'requests')) return PEOPLE.filter((p) => p.asked).map(card);
  if (is('POST', 'me', 'requests', '*', 'accept')) {
    const p = byName(seg[2]);
    if (p) (p.asked = false), (p.theirs = true), me.followers++;
    return null;
  }
  if (is('DELETE', 'me', 'requests', '*')) {
    const p = byName(seg[2]);
    if (p) p.asked = false;
    return null;
  }
  if (is('DELETE', 'me', 'followers', '*')) {
    const p = byName(seg[2]);
    if (p?.theirs) (p.theirs = false), me.followers--;
    return null;
  }
  if (is('GET', 'me', 'blocks')) return PEOPLE.filter((p) => p.blocked).map(card);

  if (is('GET', 'users', 'search')) {
    const want = (q.get('q') ?? '').trim().toLowerCase();
    return want ? PEOPLE.filter((p) => !p.blocked && (p.name.includes(want) || (p.display ?? '').toLowerCase().includes(want))).map(card) : [];
  }
  if (is('GET', 'users', 'suggested'))
    return PEOPLE.filter((p) => p.reason && p.mine === 'none' && !p.blocked).map((p): Suggested => ({ ...card(p), reason: p.reason! }));
  if (is('GET', 'users', '*')) {
    if (seg[1].toLowerCase() === me.name) return { ...me, visible: true, now: null, likes: [0, 3, 8, 1, 12, 6].map(track), playlists: [{ id: 'mine-1', name: 'Kitchen disco', count: 34, cover: art('Kitchen disco') }, { id: 'mine-2', name: 'Long drive', count: 51, cover: art('Long drive') }] } satisfies Profile;
    return profile(them());
  }
  if (is('GET', 'users', '*', 'playlists', '*')) {
    const mine = seg[1].toLowerCase() === me.name;
    const p = mine ? null : them();
    if (p && !visible(p)) no(403, 'private');
    const i = Number(/(\d+)$/.exec(seg[3])?.[1] ?? 0);
    const name = mine ? ['Kitchen disco', 'Long drive'][i - 1] : p!.playlists[i]?.[0];
    if (!name) return no(404, 'not_found');
    return { id: seg[3], name, tracks: Array.from({ length: 9 }, (_, n) => track(n * 3 + i * 2 + name.length)).filter((t, n, all) => all.findIndex((x) => x.id === t.id) === n) };
  }
  if (is('GET', 'users', '*', 'followers') || is('GET', 'users', '*', 'following')) {
    const mine = seg[1].toLowerCase() === me.name;
    if (!mine && !visible(them())) no(403, 'private');
    const followers = seg[2] === 'followers';
    if (mine) return PEOPLE.filter((p) => !p.blocked && (followers ? p.theirs : p.mine === 'yes')).map(card);
    // Someone else's: a plausible handful that is not them.
    return PEOPLE.filter((p) => !p.blocked && p.name !== seg[1].toLowerCase()).slice(followers ? 0 : 2, followers ? 6 : 9).map(card);
  }
  if (is('POST', 'users', '*', 'follow')) {
    const p = them();
    p.mine = p.public ? 'yes' : 'requested';
    if (p.mine === 'yes') p.followers++, me.following++;
    return { following: p.mine };
  }
  if (is('DELETE', 'users', '*', 'follow')) {
    const p = them();
    if (p.mine === 'yes') p.followers--, me.following--;
    p.mine = 'none';
    return null;
  }
  if (is('POST', 'users', '*', 'block')) {
    const p = them();
    Object.assign(p, { blocked: true, mine: 'none', theirs: false, asked: false });
    for (let i = chats.length - 1; i >= 0; i--) if (chats[i].with === p.name) chats.splice(i, 1);
    return null;
  }
  if (is('DELETE', 'users', '*', 'block')) {
    const p = byName(seg[1]);
    if (p) p.blocked = false;
    return null;
  }
  if (is('POST', 'users', '*', 'report')) return null;

  if (is('GET', 'conversations')) {
    const requests = q.get('requests') === '1';
    return chats.filter((c) => c.request === requests && messages.get(c.id)?.length).sort((a, b) => lastAt(b) - lastAt(a)).map(conversation);
  }
  if (is('POST', 'conversations')) {
    const p = byName(String(body.to ?? ''));
    if (!p || p.blocked) return no(404, 'not_found');
    let c = chats.find((x) => x.with === p.name);
    if (!c) chats.push((c = { id: `c-${p.name}`, with: p.name, request: false, unread: 0, seen: null }));
    return conversation(c);
  }
  if (is('GET', 'conversations', '*', 'messages')) {
    const all = messages.get(chat().id) ?? [];
    const before = q.get('before');
    const upto = before ? all.findIndex((m) => String(m.id) === before) : all.length;
    const limit = Number(q.get('limit') ?? 50);
    return all.slice(Math.max(0, upto - limit), Math.max(0, upto));
  }
  if (is('POST', 'conversations', '*', 'messages')) {
    const c = chat();
    if (flags.has('flaky')) no(0, 'offline');
    const sent = say(c.id, ME.id, 0, (body.track as Track | undefined) ?? String(body.text ?? ''));
    sent.at = Date.now();
    if (body.track && body.text) sent.text = String(body.text);
    answer(c, sent);
    return sent;
  }
  if (is('POST', 'conversations', '*', 'read')) {
    chat().unread = 0;
    return null;
  }
  if (is('POST', 'conversations', '*', 'accept')) {
    chat().request = false;
    return null;
  }
  if (is('DELETE', 'conversations', '*')) {
    const i = chats.findIndex((c) => c.id === seg[1]);
    if (i >= 0) chats.splice(i, 1);
    return null;
  }
  return no(404, `no mock for ${method} ${plain}`);
}
