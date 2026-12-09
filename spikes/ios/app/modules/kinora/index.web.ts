/**
 * The engine in a browser (react-native-web): the same API, backed by a JS mock with fixtures
 * (src/dev/mock). Metro picks this file over index.ts on web only; the native build is untouched.
 */
import type * as Native from './index';
import * as Mock from '../../src/dev/mock/engine';

/** A small synced fixture, with the same timing quirks as real LRCLIB data (a gap, a long line). */
export async function lyrics(_track: Parameters<typeof Native.lyrics>[0]): ReturnType<typeof Native.lyrics> {
  await new Promise((resolve) => setTimeout(resolve, 250));
  const lines: [number, string][] = [
    [0, ''],
    [8.5, 'We were walking through the night'],
    [12.2, 'Counting every streetlight'],
    [16, 'Nothing left to say out loud'],
    [20.4, ''],
    [24, 'And the radio was playing something slow'],
    [29.5, 'Something only we would know'],
    [35, 'So we let the city carry us'],
    [40, 'Wherever it wanted to go'],
  ];
  return {
    status: 'synced',
    lines,
    plain: lines.map(([, text]) => text).join('\n'),
    match: { trackName: 'Mock Song', artistName: 'Mock Artist', albumName: null, duration: 45 },
  };
}

// Compile-time check that the mock keeps the native module's exports (names and types).
const parity: typeof Native = { ...Mock, lyrics };
void parity;

export * from '../../src/dev/mock/engine';
