import { useEffect, useRef } from 'react';
import { AppState } from 'react-native';
import { useSnap } from '../state/dj';
import { shownTrack } from '../state/handover';
import { playing } from '../useDj';
import {
  findConversation,
  listKey,
  loadBlocks,
  loadConversations,
  loadFollowRequests,
  loadFriendsNow,
  loadList,
  loadMe,
  loadMessageRequests,
  loadProfile,
  loadSuggested,
  loadThread,
  loadUnread,
  markRead,
  profileKey,
  refreshSocial,
  setOpenChat,
  startSocial,
  useSocialState,
  type ListKind,
  type Thread,
} from './store';
import { request, useSocialUser } from './transport';

/** Who is signed in to Kinora (null: the social screens show the "pick a name" prompt). */
export { useSocialUser } from './transport';

/** Runs `load` when the screen appears and when the account changes. */
function useLoad(load: () => unknown, dep?: string) {
  const user = useSocialUser()?.id;
  useEffect(() => {
    if (user) void load();
  }, [user, dep]);
}

/** Badge counts: unread messages, message requests, follow requests. */
export const useUnread = () => useSocialState((s) => s.unread);

/** My own profile and privacy switches (null until fetched, or signed out). */
export function useMe() {
  useLoad(loadMe);
  return useSocialState((s) => s.me);
}

/** The inbox (or, with `requests`, the message requests), newest activity first; null while loading. */
export function useConversations(requests = false) {
  useLoad(requests ? loadMessageRequests : loadConversations);
  return {
    conversations: useSocialState((s) => (requests ? s.messageRequests : s.conversations)),
    failed: useSocialState((s) => !!s.failed[requests ? 'messageRequests' : 'conversations']),
    reload: requests ? loadMessageRequests : loadConversations,
  };
}

const NO_THREAD: Thread = { items: [], loaded: false, loading: false, more: false };

/**
 * One conversation and its messages. While mounted it is "the open chat": what arrives is marked read
 * and raises no toast.
 */
export function useConversation(id: string) {
  const user = useSocialUser()?.id;
  const conversation = useSocialState((s) => findConversation(id, s));
  const thread = useSocialState((s) => s.threads[id] ?? NO_THREAD);
  const failed = useSocialState((s) => !!s.failed[`thread/${id}`]);
  const known = !!conversation;
  useEffect(() => {
    if (!user) return;
    void loadThread(id);
    // Opened from a toast or a link before the inbox was ever fetched.
    if (!known) {
      void loadConversations();
      void loadMessageRequests();
    }
  }, [user, id]);
  useEffect(() => {
    setOpenChat(id);
    return () => setOpenChat(null);
  }, [id]);
  // Read what is on screen (not a request: accepting comes first, and the sender must not see "Seen").
  const newest = thread.items.at(-1)?.id;
  useEffect(() => {
    if (thread.loaded && conversation && !conversation.request && conversation.unread > 0) markRead(id);
  }, [id, thread.loaded, newest, conversation?.unread, conversation?.request]);
  return { conversation, thread, failed };
}

/** People I follow and what they play: playing now first. */
export function useFriendsNow() {
  useLoad(loadFriendsNow);
  return useSocialState((s) => s.friendsNow);
}

/** A profile by name: undefined while loading, null when there is no such account (or it is blocked). */
export function useProfile(name: string) {
  useLoad(() => loadProfile(name), name);
  return {
    profile: useSocialState((s) => s.profiles[name.toLowerCase()]),
    failed: useSocialState((s) => !!s.failed[profileKey(name)]),
    reload: () => loadProfile(name),
  };
}

/** Incoming follow requests, newest first. */
export function useRequests() {
  useLoad(loadFollowRequests);
  return { requests: useSocialState((s) => s.followRequests), failed: useSocialState((s) => !!s.failed.followRequests), reload: loadFollowRequests };
}

export function useSuggested() {
  useLoad(loadSuggested);
  return useSocialState((s) => s.suggested);
}

export function useBlocks() {
  useLoad(loadBlocks);
  return useSocialState((s) => s.blocks);
}

/** Someone's followers or following ('private' when their profile is not visible to me). */
export function useFollowList(name: string, kind: ListKind) {
  useLoad(() => loadList(name, kind), `${name}/${kind}`);
  return useSocialState((s) => s.lists[listKey(name, kind)]);
}

/** How long the song must stay the same before friends are told (skipping through a queue tells nobody). */
const NOW_DEBOUNCE = 1500;
const NOW_REPEAT = 10 * 60_000;

/**
 * Once, at the root: the realtime channel for the signed-in account, fresh badges on return to the app,
 * and "what I'm listening to" posted on a track change and on play/pause while sharing is on.
 */
export function useSocial() {
  const user = useSocialUser()?.id ?? null;
  useEffect(() => {
    startSocial(user);
  }, [user]);
  useEffect(() => {
    const sub = AppState.addEventListener('change', (s) => {
      if (s === 'active') refreshSocial();
    });
    return () => sub.remove();
  }, []);

  const snap = useSnap();
  const track = shownTrack(snap);
  const isPlaying = playing(snap);
  const sharing = useSocialState((s) => s.me?.share_listening ?? null);
  /** What the server was told last ("" = nothing playing). */
  const told = useRef<string | null>(null);
  useEffect(() => {
    told.current = null;
  }, [user]);
  useEffect(() => {
    // Until my profile is known, say nothing: sharing may be off.
    if (!user || sharing === null) return;
    const body = sharing && track ? { track: { id: track.id, title: track.title, artist: track.artist, cover: track.cover, duration: track.duration }, playing: isPlaying } : { track: null, playing: false };
    const what = body.track ? `${body.track.id}/${body.playing}` : '';
    if (what === told.current || (what === '' && told.current === null && sharing)) return;
    const timer = setTimeout(() => {
      told.current = what;
      request('POST', '/v1/me/now', body).catch(() => {
        told.current = null;
      });
    }, NOW_DEBOUNCE);
    return () => clearTimeout(timer);
  }, [user, sharing, track?.id, isPlaying]);
  // The server takes a song as over after 15 minutes without news: say it again through a long one.
  useEffect(() => {
    if (!user || !sharing || !track || !isPlaying) return;
    const body = { track: { id: track.id, title: track.title, artist: track.artist, cover: track.cover, duration: track.duration }, playing: true };
    const again = setInterval(() => void request('POST', '/v1/me/now', body).catch(() => {}), NOW_REPEAT);
    return () => clearInterval(again);
  }, [user, sharing, track?.id, isPlaying]);
}

