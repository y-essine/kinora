import * as Haptics from "expo-haptics";
import * as Kinora from "../modules/kinora";
import type { Item, TrackView } from "../modules/kinora";
import { noteSource } from "./data/history";
import { hasSession } from "./useDj";

/**
 * Plays what was tapped: a song mixes in now (or starts a session), a mix, playlist or album
 * starts a session of its own, "My Mix" the account's endless one.
 */
export async function playItem(item: Item): Promise<string | null> {
  Haptics.selectionAsync();
  noteSource(item);
  const snap = Kinora.snapshot();
  switch (item.kind) {
    case "song":
    case "video":
      return hasSession(snap)
        ? Kinora.send({ cmd: "playNow", item })
        : Kinora.send({ cmd: "start", seed: item.iid });
    case "mymix":
      return Kinora.send({ cmd: "start", seed: "mymix" });
    case "album": {
      const found = await Kinora.album(item.iid);
      if (Kinora.failed(found)) return found.error;
      return Kinora.send({ cmd: "start", seed: found.playlist });
    }
    default: {
      // "Mix - <song>" is YouTube's radio of that song (`RD` + its id): start it as the song's radio,
      // which begins with that song, the one on the mix's cover. As a playlist, YouTube Music's first
      // page of it often starts somewhere else.
      const song = /^RD([\w-]{11})$/.exec(item.iid)?.[1];
      return Kinora.send({ cmd: "start", seed: song ?? item.iid });
    }
  }
}

/** Adds a song to the queue (or starts a session with it). */
export function queueItem(item: Item): string | null {
  Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
  const snap = Kinora.snapshot();
  return hasSession(snap)
    ? Kinora.send({ cmd: "enqueue", item })
    : Kinora.send({ cmd: "start", seed: item.iid });
}

export const isTrack = (item: Item) =>
  item.kind === "song" || item.kind === "video";

export const trackItem = (t: TrackView): Item => ({
  kind: "video",
  iid: t.id,
  title: t.title,
  subtitle: t.artist,
  cover: t.cover ?? "",
  thumb: t.cover ?? "",
  seconds: t.duration ?? 0,
  badge: "",
  wide: false,
});

/**
 * Plays a list of songs (favourites, a playlist of one's own): the first mixes in now (or starts a
 * session), the rest go right after it, in order. The DJ still mixes between them.
 */
export function playTracks(tracks: TrackView[], shuffle = false): string | null {
  if (tracks.length === 0) return null;
  Haptics.selectionAsync();
  const list = shuffle ? [...tracks].sort(() => Math.random() - 0.5) : tracks;
  const [first, ...rest] = list;
  const snap = Kinora.snapshot();
  const error = hasSession(snap)
    ? Kinora.send({ cmd: "playNow", item: trackItem(first) })
    : Kinora.send({ cmd: "start", seed: first.id });
  if (error) return error;
  // "Play next" in reverse keeps them in order right after the first (a new session first builds its
  // queue, so give it a moment).
  const queueRest = () => {
    for (const t of [...rest].reverse()) Kinora.send({ cmd: "playNext", item: trackItem(t) });
  };
  if (hasSession(snap)) queueRest();
  else setTimeout(queueRest, 1500);
  return null;
}
