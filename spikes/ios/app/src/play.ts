import * as Haptics from "expo-haptics";
import * as Kinora from "../modules/kinora";
import type { Item } from "../modules/kinora";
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
    default:
      return Kinora.send({ cmd: "start", seed: item.iid });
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
