import { router } from 'expo-router';
import { useSyncExternalStore } from 'react';
import { ApiError } from '../api/client';
import { toast } from '../ui/Toast';
import { openSocket, request, socialUser } from './transport';
import type { Socket } from './socket';
import {
  shownName,
  type ChatMessage,
  type Conversation,
  type Following,
  type FriendNow,
  type Message,
  type MyProfile,
  type PlaylistTracks,
  type Now,
  type Profile,
  type SocketEvent,
  type Suggested,
  type Track,
  type Unread,
  type UserCard,
} from './types';

/**
 * Everything social the app knows, in one shared store: fetched when a screen first asks, kept fresh by
 * the realtime channel, and changed optimistically (a follow or a message shows at once, and is put back
 * or marked failed when the server says no). Screens read it through the hooks in ./hooks.
 */

export type Thread = {
  /** Oldest first. */
  items: ChatMessage[];
  loaded: boolean;
  loading: boolean;
  /** There are older messages to fetch. */
  more: boolean;
};
const NO_THREAD: Thread = { items: [], loaded: false, loading: false, more: false };
const PAGE = 50;

export type SocialState = {
  me: MyProfile | null;
  unread: Unread;
  conversations: Conversation[] | null;
  messageRequests: Conversation[] | null;
  threads: Record<string, Thread>;
  friendsNow: FriendNow[] | null;
  /** By lower-case name; `null` once the server said there is no such profile (or it is blocked). */
  profiles: Record<string, Profile | null>;
  followRequests: UserCard[] | null;
  suggested: Suggested[] | null;
  blocks: UserCard[] | null;
  /** Followers / following lists by `name/kind`; 'private' when the profile is not visible. */
  lists: Record<string, UserCard[] | 'private'>;
  /** The results of the people searches on screen, by who asked ('people', 'send'). */
  searches: Record<string, UserCard[]>;
  /** Resources whose last fetch failed (by the same keys as the fetches). */
  failed: Record<string, boolean>;
};

const NO_UNREAD: Unread = { messages: 0, requests: 0, follow_requests: 0 };
const EMPTY: SocialState = {
  me: null,
  unread: NO_UNREAD,
  conversations: null,
  messageRequests: null,
  threads: {},
  friendsNow: null,
  profiles: {},
  followRequests: null,
  suggested: null,
  blocks: null,
  lists: {},
  searches: {},
  failed: {},
};

let state: SocialState = EMPTY;
/** Bumped when the account changes: answers to the old account's requests are dropped. */
let generation = 0;
const listeners = new Set<() => void>();

function set(patch: Partial<SocialState>) {
  state = { ...state, ...patch };
  listeners.forEach((l) => l());
}
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
};

export const socialState = () => state;
export function useSocialState<T>(pick: (s: SocialState) => T): T {
  return useSyncExternalStore(
    subscribe,
    () => pick(state),
    () => pick(state),
  );
}

const key = (name: string) => name.toLowerCase();
const enc = encodeURIComponent;
const myId = () => socialUser()?.id ?? null;

/** What to tell the user when a request failed. */
export function errorText(e: unknown): string {
  if (!(e instanceof ApiError)) return 'Something went wrong';
  if (e.status === 0) return 'You’re offline. Try again in a moment.';
  if (e.status === 429) return 'That’s a lot at once. Wait a little.';
  if (e.status === 403) return 'You can’t do that right now.';
  if (e.status === 404) return 'That account isn’t available.';
  return 'Something went wrong';
}

// ------------------------------------------------------------------ fetching

const inflight = new Map<string, Promise<void>>();

/** One fetch per resource at a time; marks it failed (and clears that) for the screens' retry states. */
function fetchInto<T>(what: string, path: string, apply: (value: T) => void, missing?: () => void): Promise<void> {
  if (!socialUser()) return Promise.resolve();
  const running = inflight.get(what);
  if (running) return running;
  const mine = generation;
  const run = (async () => {
    try {
      const value = await request<T>('GET', path);
      if (mine !== generation) return;
      apply(value);
      if (state.failed[what]) set({ failed: { ...state.failed, [what]: false } });
    } catch (e) {
      if (mine !== generation) return;
      if (missing && e instanceof ApiError && (e.status === 404 || e.status === 403)) return missing();
      set({ failed: { ...state.failed, [what]: true } });
    } finally {
      inflight.delete(what);
    }
  })();
  inflight.set(what, run);
  return run;
}

export const loadMe = () => fetchInto<MyProfile>('me', '/v1/me/profile', (me) => set({ me }));
export const loadUnread = () => fetchInto<Unread>('unread', '/v1/me/unread', (unread) => set({ unread: { ...NO_UNREAD, ...unread } }));
export const loadConversations = () =>
  fetchInto<Conversation[]>('conversations', '/v1/conversations?requests=0', (got) => {
    // The server lists only conversations with something in them: keep the ones opened here and not written in yet.
    const fresh = state.conversations?.filter((c) => !c.last && !got.some((g) => g.id === c.id)) ?? [];
    set({ conversations: [...fresh, ...got] });
  });
export const loadMessageRequests = () => fetchInto<Conversation[]>('messageRequests', '/v1/conversations?requests=1', (messageRequests) => set({ messageRequests }));
export const loadFriendsNow = () => fetchInto<FriendNow[]>('friendsNow', '/v1/me/friends/now', (friendsNow) => set({ friendsNow }));
export const loadFollowRequests = () => fetchInto<UserCard[]>('followRequests', '/v1/me/requests', (followRequests) => set({ followRequests }));
export const loadSuggested = () => fetchInto<Suggested[]>('suggested', '/v1/users/suggested', (suggested) => set({ suggested }));
export const loadBlocks = () => fetchInto<UserCard[]>('blocks', '/v1/me/blocks', (blocks) => set({ blocks }));

export const profileKey = (name: string) => `profile/${key(name)}`;
export function loadProfile(name: string) {
  const k = key(name);
  return fetchInto<Profile>(
    profileKey(name),
    `/v1/users/${enc(name)}`,
    (p) => set({ profiles: { ...state.profiles, [k]: p } }),
    () => set({ profiles: { ...state.profiles, [k]: null } }),
  );
}

export type ListKind = 'followers' | 'following';
export const listKey = (name: string, kind: ListKind) => `${key(name)}/${kind}`;
export function loadList(name: string, kind: ListKind) {
  const k = listKey(name, kind);
  return fetchInto<UserCard[]>(
    `list/${k}`,
    `/v1/users/${enc(name)}/${kind}`,
    (list) => set({ lists: { ...state.lists, [k]: list } }),
    () => set({ lists: { ...state.lists, [k]: 'private' } }),
  );
}

/**
 * Searches people by name for one screen (`scope`). The results live in the store, so a follow tapped
 * in them shows at once. False when the search failed.
 */
export async function searchUsers(scope: string, q: string): Promise<boolean> {
  const mine = generation;
  try {
    const found = await request<UserCard[]>('GET', `/v1/users/search?q=${enc(q)}`);
    if (mine === generation) set({ searches: { ...state.searches, [scope]: found } });
    return true;
  } catch {
    return false;
  }
}

export function clearSearch(scope: string) {
  if (!(scope in state.searches)) return;
  const searches = { ...state.searches };
  delete searches[scope];
  set({ searches });
}

// ------------------------------------------------------------------ people

/** Applies a change to a person everywhere they are shown (profile, lists, conversations, activity). */
function patchUser(name: string, change: (u: UserCard) => UserCard) {
  const k = key(name);
  const is = (u: UserCard) => key(u.name) === k;
  const each = <T extends UserCard>(list: T[] | null): T[] | null => (list?.some(is) ? list.map((u) => (is(u) ? ({ ...u, ...change(u) } as T) : u)) : list);
  const convs = (list: Conversation[] | null) => (list?.some((c) => is(c.with)) ? list.map((c) => (is(c.with) ? { ...c, with: change(c.with) } : c)) : list);
  const profile = state.profiles[k];
  const lists: SocialState['lists'] = {};
  for (const [id, list] of Object.entries(state.lists)) lists[id] = list === 'private' ? list : (each(list) ?? list);
  const searches: SocialState['searches'] = {};
  for (const [id, list] of Object.entries(state.searches)) searches[id] = each(list) ?? list;
  set({
    searches,
    profiles: profile ? { ...state.profiles, [k]: { ...profile, ...change(profile) } } : state.profiles,
    conversations: convs(state.conversations),
    messageRequests: convs(state.messageRequests),
    friendsNow: state.friendsNow?.some((f) => is(f.user)) ? state.friendsNow.map((f) => (is(f.user) ? { ...f, user: change(f.user) } : f)) : state.friendsNow,
    followRequests: each(state.followRequests),
    suggested: each(state.suggested),
    blocks: each(state.blocks),
    lists,
  });
}

const withFollowing = (following: Following, by: number) => (u: UserCard) => ({ ...u, followers: Math.max(0, u.followers + by), rel: { ...u.rel, following } });
const bumpMine = (by: number) => state.me && set({ me: { ...state.me, following: Math.max(0, state.me.following + by) } });

/** Follows (a public profile) or asks to (a private one). Shows at once; put back if the server refuses. */
export async function follow(u: UserCard) {
  if (u.rel.following !== 'none') return;
  const now: Following = u.public ? 'yes' : 'requested';
  patchUser(u.name, withFollowing(now, now === 'yes' ? 1 : 0));
  if (now === 'yes') bumpMine(1);
  try {
    const got = await request<{ following: Following }>('POST', `/v1/users/${enc(u.name)}/follow`);
    if (got?.following && got.following !== now) patchUser(u.name, withFollowing(got.following, got.following === 'yes' ? 1 : -1));
    if ((got?.following ?? now) === 'yes') {
      // Their music and activity are visible now.
      void loadProfile(u.name);
      void loadFriendsNow();
    }
  } catch (e) {
    patchUser(u.name, withFollowing('none', now === 'yes' ? -1 : 0));
    if (now === 'yes') bumpMine(-1);
    toast(errorText(e));
  }
}

/** Unfollows, or takes back a request. */
export async function unfollow(u: UserCard) {
  const was = u.rel.following;
  if (was === 'none') return;
  patchUser(u.name, withFollowing('none', was === 'yes' ? -1 : 0));
  if (was === 'yes') bumpMine(-1);
  if (state.friendsNow) set({ friendsNow: state.friendsNow.filter((f) => key(f.user.name) !== key(u.name)) });
  try {
    await request('DELETE', `/v1/users/${enc(u.name)}/follow`);
    if (was === 'yes') void loadProfile(u.name);
  } catch (e) {
    patchUser(u.name, withFollowing(was, was === 'yes' ? 1 : 0));
    if (was === 'yes') bumpMine(1);
    toast(errorText(e));
  }
}

const dropRequest = (name: string) => {
  const had = state.followRequests?.some((u) => key(u.name) === key(name));
  set({
    followRequests: state.followRequests?.filter((u) => key(u.name) !== key(name)) ?? null,
    unread: had ? { ...state.unread, follow_requests: Math.max(0, state.unread.follow_requests - 1) } : state.unread,
  });
};

export async function answerFollowRequest(u: UserCard, accept: boolean) {
  const before = { followRequests: state.followRequests, unread: state.unread, me: state.me };
  dropRequest(u.name);
  if (accept) {
    patchUser(u.name, (c) => ({ ...c, rel: { ...c.rel, follows_me: true } }));
    if (state.me) set({ me: { ...state.me, followers: state.me.followers + 1 } });
  }
  try {
    await request(accept ? 'POST' : 'DELETE', accept ? `/v1/me/requests/${enc(u.name)}/accept` : `/v1/me/requests/${enc(u.name)}`);
  } catch (e) {
    set(before);
    toast(errorText(e));
  }
}

export async function removeFollower(u: UserCard) {
  const mine = socialUser()?.name;
  const k = mine ? listKey(mine, 'followers') : null;
  const before = { lists: state.lists, me: state.me };
  const list = k ? state.lists[k] : undefined;
  if (k && Array.isArray(list)) set({ lists: { ...state.lists, [k]: list.filter((x) => x.id !== u.id) } });
  if (state.me) set({ me: { ...state.me, followers: Math.max(0, state.me.followers - 1) } });
  patchUser(u.name, (c) => ({ ...c, rel: { ...c.rel, follows_me: false } }));
  try {
    await request('DELETE', `/v1/me/followers/${enc(u.name)}`);
  } catch (e) {
    set(before);
    toast(errorText(e));
  }
}

/** Blocks: they vanish from everything here, both ways. */
export async function block(u: UserCard): Promise<boolean> {
  try {
    await request('POST', `/v1/users/${enc(u.name)}/block`);
  } catch (e) {
    toast(errorText(e));
    return false;
  }
  const not = (x: UserCard) => x.id !== u.id;
  const lists: SocialState['lists'] = {};
  for (const [id, list] of Object.entries(state.lists)) lists[id] = list === 'private' ? list : list.filter(not);
  set({
    profiles: { ...state.profiles, [key(u.name)]: null },
    conversations: state.conversations?.filter((c) => not(c.with)) ?? null,
    messageRequests: state.messageRequests?.filter((c) => not(c.with)) ?? null,
    friendsNow: state.friendsNow?.filter((f) => not(f.user)) ?? null,
    followRequests: state.followRequests?.filter(not) ?? null,
    suggested: state.suggested?.filter(not) ?? null,
    blocks: state.blocks ? [{ ...u, rel: { following: 'none', follows_me: false } }, ...state.blocks.filter(not)] : null,
    lists,
  });
  void loadUnread();
  void loadMe();
  return true;
}

export async function unblock(u: UserCard) {
  const before = state.blocks;
  set({ blocks: state.blocks?.filter((x) => x.id !== u.id) ?? null });
  try {
    await request('DELETE', `/v1/users/${enc(u.name)}/block`);
    const profiles = { ...state.profiles };
    delete profiles[key(u.name)];
    set({ profiles });
  } catch (e) {
    set({ blocks: before });
    toast(errorText(e));
  }
}

export async function report(u: UserCard, reason: string): Promise<boolean> {
  try {
    await request('POST', `/v1/users/${enc(u.name)}/report`, { reason: reason.slice(0, 500) });
    return true;
  } catch (e) {
    toast(errorText(e));
    return false;
  }
}

/** The songs of one of a profile's playlists (null: not visible to me, gone, or offline). */
export async function fetchPlaylist(name: string, id: string): Promise<PlaylistTracks | null> {
  try {
    return await request<PlaylistTracks>('GET', `/v1/users/${enc(name)}/playlists/${enc(id)}`);
  } catch {
    return null;
  }
}

/** Changes my profile; the switches flip at once and flip back if the server refuses. */
export async function updateProfile(patch: Partial<Pick<MyProfile, 'display' | 'bio' | 'public' | 'share_listening'>>): Promise<boolean> {
  const before = state.me;
  if (before) set({ me: { ...before, ...patch } });
  try {
    const me = await request<MyProfile>('PATCH', '/v1/me/profile', patch);
    if (me) set({ me });
    // Going public accepts everyone who was waiting.
    if (patch.public) {
      void loadFollowRequests();
      void loadUnread();
    }
    return true;
  } catch (e) {
    set({ me: before });
    toast(errorText(e));
    return false;
  }
}

// ------------------------------------------------------------------ conversations

export const findConversation = (id: string, s: SocialState = state): Conversation | null =>
  s.conversations?.find((c) => c.id === id) ?? s.messageRequests?.find((c) => c.id === id) ?? null;

/** Puts a conversation where it belongs (inbox or requests), newest activity first. */
function upsertConversation(c: Conversation) {
  const others = (list: Conversation[] | null) => list?.filter((x) => x.id !== c.id) ?? null;
  const top = (list: Conversation[] | null) => [c, ...(others(list) ?? [])].sort((a, b) => (b.last?.at ?? 0) - (a.last?.at ?? 0));
  if (c.request) set({ messageRequests: top(state.messageRequests), conversations: others(state.conversations) });
  else set({ conversations: top(state.conversations), messageRequests: others(state.messageRequests) });
}

function patchConversation(id: string, change: (c: Conversation) => Conversation) {
  const each = (list: Conversation[] | null) => (list?.some((c) => c.id === id) ? list.map((c) => (c.id === id ? change(c) : c)) : list);
  set({ conversations: each(state.conversations), messageRequests: each(state.messageRequests) });
}

/** The conversation with someone (made if there is none yet). */
export async function openConversation(name: string): Promise<Conversation | null> {
  const known = state.conversations?.find((c) => key(c.with.name) === key(name)) ?? state.messageRequests?.find((c) => key(c.with.name) === key(name));
  if (known) return known;
  try {
    const c = await request<Conversation>('POST', '/v1/conversations', { to: name });
    upsertConversation(c);
    return c;
  } catch (e) {
    toast(errorText(e));
    return null;
  }
}

/** The chat on screen, if any: its new messages are read at once and raise no toast. */
let openChat: string | null = null;
export function setOpenChat(id: string | null) {
  openChat = id;
}

const thread = (id: string) => state.threads[id] ?? NO_THREAD;
const setThread = (id: string, patch: Partial<Thread>) => set({ threads: { ...state.threads, [id]: { ...thread(id), ...patch } } });

/** Server messages by id (a refetch or the socket may bring one twice), then mine still on their way. */
function merge(have: ChatMessage[], got: Message[]): ChatMessage[] {
  const byId = new Map<string, ChatMessage>();
  for (const m of have) if (!m.pending && !m.failed) byId.set(String(m.id), m);
  for (const m of got) byId.set(String(m.id), m);
  const sent = [...byId.values()].sort((a, b) => a.at - b.at);
  return [...sent, ...have.filter((m) => m.pending || m.failed)];
}

/** The newest page of a conversation (again after a reconnect: merged into what is there). */
export async function loadThread(id: string) {
  if (!socialUser() || thread(id).loading) return;
  const mine = generation;
  setThread(id, { loading: true });
  try {
    const got = await request<Message[]>('GET', `/v1/conversations/${enc(id)}/messages?limit=${PAGE}`);
    if (mine !== generation) return;
    const t = thread(id);
    setThread(id, { items: merge(t.items, got), loaded: true, loading: false, more: t.loaded ? t.more : got.length >= PAGE });
    if (state.failed[`thread/${id}`]) set({ failed: { ...state.failed, [`thread/${id}`]: false } });
  } catch {
    if (mine !== generation) return;
    setThread(id, { loading: false });
    set({ failed: { ...state.failed, [`thread/${id}`]: true } });
  }
}

export async function loadOlder(id: string) {
  const t = thread(id);
  const oldest = t.items.find((m) => !m.pending && !m.failed);
  if (!t.loaded || t.loading || !t.more || !oldest) return;
  const mine = generation;
  setThread(id, { loading: true });
  try {
    const got = await request<Message[]>('GET', `/v1/conversations/${enc(id)}/messages?before=${enc(String(oldest.id))}&limit=${PAGE}`);
    if (mine !== generation) return;
    setThread(id, { items: merge(thread(id).items, got), loading: false, more: got.length >= PAGE });
  } catch {
    if (mine === generation) setThread(id, { loading: false });
  }
}

let localId = 0;

async function deliver(conversation: string, local: ChatMessage) {
  try {
    const sent = await request<Message>('POST', `/v1/conversations/${enc(conversation)}/messages`, {
      ...(local.text ? { text: local.text } : {}),
      ...(local.track ? { track: local.track } : {}),
    });
    const t = thread(conversation);
    // The socket may have brought it already (the server tells all my devices).
    const rest = t.items.filter((m) => m.id !== local.id && String(m.id) !== String(sent.id));
    setThread(conversation, { items: merge(rest, [sent]) });
    patchConversation(conversation, (c) => ({ ...c, last: sent }));
    return true;
  } catch (e) {
    setThread(conversation, { items: thread(conversation).items.map((m) => (m.id === local.id ? { ...m, pending: false, failed: true } : m)) });
    if (e instanceof ApiError && e.status !== 0) toast(e.status === 403 ? 'They aren’t taking messages from you right now.' : errorText(e));
    return false;
  }
}

/** Sends text or a song: it is in the chat at once (pending), and stays there to retry if it fails. */
export function sendMessage(conversation: string, body: { text?: string; track?: Track }): Promise<boolean> {
  const author = myId() ?? '';
  const local: ChatMessage = {
    id: `local-${++localId}`,
    conversation,
    author,
    at: Date.now(),
    text: body.text?.trim().slice(0, 2000) || null,
    track: body.track ?? null,
    kind: body.track ? 'track' : 'text',
    pending: true,
  };
  setThread(conversation, { items: [...thread(conversation).items, local] });
  const c = findConversation(conversation);
  if (c) upsertConversation({ ...c, last: local });
  return deliver(conversation, local);
}

export function retryMessage(conversation: string, id: Message['id']): Promise<boolean> {
  const failed = thread(conversation).items.find((m) => m.id === id && m.failed);
  if (!failed) return Promise.resolve(false);
  const again: ChatMessage = { ...failed, failed: false, pending: true, at: Date.now() };
  setThread(conversation, { items: [...thread(conversation).items.filter((m) => m.id !== id), again] });
  return deliver(conversation, again);
}

export function discardMessage(conversation: string, id: Message['id']) {
  setThread(conversation, { items: thread(conversation).items.filter((m) => m.id !== id) });
}

/** Sends a song to someone by name (the song sheet's "Send to a friend"). */
export async function sendTrackTo(name: string, track: Track): Promise<boolean> {
  const c = await openConversation(name);
  return c ? sendMessage(c.id, { track }) : false;
}

/** Marks everything in a conversation read (told to the server only when something was unread). */
export function markRead(id: string) {
  const c = findConversation(id);
  const newest = thread(id).items.findLast((m) => !m.pending && !m.failed && m.author !== myId());
  if (!c || !newest || c.unread === 0) return;
  patchConversation(id, (x) => ({ ...x, unread: 0 }));
  if (!c.request) set({ unread: { ...state.unread, messages: Math.max(0, state.unread.messages - c.unread) } });
  request('POST', `/v1/conversations/${enc(id)}/read`, { upto: newest.id }).then(
    () => void loadUnread(),
    () => {},
  );
}

/** Accepts a message request: it moves to the inbox. */
export async function acceptConversation(id: string) {
  const c = findConversation(id);
  if (!c?.request) return;
  const before = { conversations: state.conversations, messageRequests: state.messageRequests, unread: state.unread };
  upsertConversation({ ...c, request: false });
  set({ unread: { ...state.unread, requests: Math.max(0, state.unread.requests - 1), messages: state.unread.messages + c.unread } });
  try {
    await request('POST', `/v1/conversations/${enc(id)}/accept`);
    void loadUnread();
  } catch (e) {
    set(before);
    toast(errorText(e));
  }
}

/** Deletes a conversation for me (for a request: declines it). */
export async function deleteConversation(id: string): Promise<boolean> {
  const c = findConversation(id);
  const before = { conversations: state.conversations, messageRequests: state.messageRequests, unread: state.unread };
  set({
    conversations: state.conversations?.filter((x) => x.id !== id) ?? null,
    messageRequests: state.messageRequests?.filter((x) => x.id !== id) ?? null,
    unread: c?.request ? { ...state.unread, requests: Math.max(0, state.unread.requests - 1) } : state.unread,
  });
  try {
    await request('DELETE', `/v1/conversations/${enc(id)}`);
    const threads = { ...state.threads };
    delete threads[id];
    set({ threads });
    void loadUnread();
    return true;
  } catch (e) {
    set(before);
    toast(errorText(e));
    return false;
  }
}

/** One line for a conversation row or a toast. */
export function previewOf(m: Message | null, me: string | null): string {
  if (!m) return 'Say hi';
  const mine = m.author === me;
  if (m.track) return `${mine ? 'You sent' : 'Sent'} ${m.track.title}${m.text ? `: ${m.text}` : ''}`;
  return `${mine ? 'You: ' : ''}${m.text ?? ''}`;
}

// ------------------------------------------------------------------ realtime

function onEvent(e: SocketEvent) {
  switch (e.t) {
    case 'message': {
      const { message, conversation } = e;
      const mine = message.author === myId();
      const t = state.threads[conversation.id];
      if (t?.loaded) {
        // Mine comes back here too (the server tells all my devices): it replaces the copy still on its way.
        const twin = mine ? t.items.find((m) => m.pending && m.text === message.text && m.track?.id === message.track?.id) : null;
        setThread(conversation.id, { items: merge(twin ? t.items.filter((m) => m !== twin) : t.items, [message]) });
      }
      upsertConversation(conversation);
      if (mine) break;
      if (openChat === conversation.id) markRead(conversation.id);
      else if (!conversation.request)
        toast(`${shownName(conversation.with)}: ${previewOf(message, null)}`, () => router.push({ pathname: '/chat/[id]', params: { id: conversation.id } }));
      break;
    }
    case 'read':
      if (e.by === myId()) patchConversation(e.conversation, (c) => ({ ...c, unread: 0 }));
      else patchConversation(e.conversation, (c) => ({ ...c, seen: e.upto }));
      break;
    case 'follow': {
      const name = shownName(e.user);
      if (e.requested) {
        set({ followRequests: state.followRequests ? [e.user, ...state.followRequests.filter((u) => u.id !== e.user.id)] : null });
        toast(`${name} wants to follow you`, () => router.push('/follow-requests'));
      } else {
        patchUser(e.user.name, (u) => ({ ...u, rel: { ...u.rel, follows_me: true } }));
        if (state.me) set({ me: { ...state.me, followers: state.me.followers + 1 } });
        toast(`${name} started following you`, () => router.push({ pathname: '/user/[name]', params: { name: e.user.name } }));
      }
      break;
    }
    case 'accepted':
      patchUser(e.user.name, () => e.user);
      bumpMine(1);
      if (state.profiles[key(e.user.name)]) void loadProfile(e.user.name);
      void loadFriendsNow();
      toast(`${shownName(e.user)} accepted your follow request`, () => router.push({ pathname: '/user/[name]', params: { name: e.user.name } }));
      break;
    case 'now':
      takeNow(e.user, e.now);
      break;
    case 'unread':
      set({ unread: { messages: e.messages ?? 0, requests: e.requests ?? 0, follow_requests: e.follow_requests ?? 0 } });
      break;
  }
}

/** A friend's activity changed: playing first, newest first; gone when they cleared it. */
function takeNow(user: UserCard, now: Now | null) {
  const profile = state.profiles[key(user.name)];
  if (profile?.visible) set({ profiles: { ...state.profiles, [key(user.name)]: { ...profile, now } } });
  if (!state.friendsNow) return;
  const rest = state.friendsNow.filter((f) => f.user.id !== user.id);
  const next = now ? [{ ...now, user }, ...rest] : rest;
  set({ friendsNow: next.sort((a, b) => Number(b.playing) - Number(a.playing) || b.at - a.at) });
}

/** After a drop: what may have been missed while the channel was down. */
function refetch() {
  void loadUnread();
  if (state.conversations) void loadConversations();
  if (state.messageRequests) void loadMessageRequests();
  if (state.friendsNow) void loadFriendsNow();
  if (state.followRequests) void loadFollowRequests();
  if (openChat) void loadThread(openChat);
}

let socket: Socket | null = null;
let startedFor: string | null = null;

/** Starts (or, signed out, stops) the social layer for the account in use. Called from the root. */
export function startSocial(user: string | null) {
  if (user === startedFor) return;
  startedFor = user;
  socket?.stop();
  socket = null;
  generation++;
  inflight.clear();
  set(EMPTY);
  if (!user) return;
  void loadMe();
  void loadUnread();
  socket = openSocket({ onEvent, onLive: (again) => again && refetch() });
}

/** Back in the app after a while: the badges may be stale if the channel dropped in the background. */
export function refreshSocial() {
  if (startedFor) refetch();
}
