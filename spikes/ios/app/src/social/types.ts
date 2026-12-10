import type { TrackView } from '../../modules/kinora';

/**
 * The social API's shapes (spikes/backend/docs/social.md): profiles, follows, messages and what friends
 * are listening to. Times are ms since the epoch; a user is addressed by name, a message's author by id.
 */
export type Track = TrackView;

export type Following = 'none' | 'requested' | 'yes';
export type UserCard = {
  id: string;
  name: string;
  display: string | null;
  bio: string | null;
  seed: string;
  public: boolean;
  followers: number;
  following: number;
  rel: { following: Following; follows_me: boolean };
};
export type MyProfile = UserCard & { share_listening: boolean };
export type Now = { track: Track; playing: boolean; at: number };
export type FriendNow = Now & { user: UserCard };
export type ProfilePlaylist = { id: string; name: string; count: number; cover: string | null };
/** One of a profile's playlists, with its songs. */
export type PlaylistTracks = { id: string; name: string; tracks: Track[] };
/** `likes` and `playlists` are null when the profile is not visible to me. */
export type Profile = UserCard & { visible: boolean; now: Now | null; likes: Track[] | null; playlists: ProfilePlaylist[] | null };
export type Suggested = UserCard & { reason: string };

export type Message = {
  /** An integer that only grows (a newer message has a bigger id). Mine not sent yet: "local-N". */
  id: number | string;
  conversation: string;
  author: string;
  at: number;
  text: string | null;
  track: Track | null;
  kind: 'text' | 'track';
};
export type Conversation = {
  id: string;
  with: UserCard;
  last: Message | null;
  unread: number;
  request: boolean;
  /** The newest message the other side has read (null: none, or they haven't accepted my request). */
  seen: number | null;
};
export type Unread = { messages: number; requests: number; follow_requests: number };

/** What the server pushes on /v1/me/socket. */
export type SocketEvent =
  | { t: 'message'; message: Message; conversation: Conversation }
  | { t: 'read'; conversation: string; upto: number; by: string }
  | { t: 'follow'; user: UserCard; requested: boolean }
  | { t: 'accepted'; user: UserCard }
  | { t: 'now'; user: UserCard; now: Now | null }
  | ({ t: 'unread' } & Unread)
  | { t: 'ready'; user: string }
  | { t: 'error'; message: string }
  | { t: 'pong' };

/** A message as the chat shows it: mine may still be on their way, or have failed (tap to retry). */
export type ChatMessage = Message & { pending?: boolean; failed?: boolean };

export const shownName = (u: Pick<UserCard, 'name' | 'display'>) => u.display?.trim() || u.name;
