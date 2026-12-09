import { useEffect, useState } from 'react';
import * as Kinora from '../../modules/kinora';

/**
 * Whether a YouTube account is signed in, shared by every screen: signing in or out on Home updates
 * Library at once (each screen used to read it once and keep what it saw).
 */
const listeners = new Set<(on: boolean) => void>();
const tell = () => {
  const on = Kinora.signedIn();
  listeners.forEach((l) => l(on));
};

export async function signInYouTube(): Promise<boolean> {
  const ok = await Kinora.signIn();
  tell();
  return ok;
}

export async function signOutYouTube(): Promise<void> {
  await Kinora.signOut();
  tell();
}

export function useYouTubeSignedIn(): boolean {
  const [on, setOn] = useState(() => Kinora.signedIn());
  useEffect(() => {
    listeners.add(setOn);
    setOn(Kinora.signedIn());
    return () => {
      listeners.delete(setOn);
    };
  }, []);
  return on;
}
