import { useEffect, useState } from 'react';
import type { LiveSession, LiveState, SessionEvent } from '../../api/session';

/** What the live view needs of a session's channel (a LiveSession, or the dev demo's stand-in). */
export type Room = Pick<LiveSession, 'state' | 'send' | 'subscribe'>;

export function useRoom(room: Room): LiveState {
  const [s, setS] = useState(room.state);
  useEffect(() => {
    setS(room.state);
    return room.subscribe(setS);
  }, [room]);
  return s;
}

export type { SessionEvent };
