import { Image } from 'expo-image';
import { useState } from 'react';
import type { StyleProp, ImageStyle } from 'react-native';
import { ink, radius as radii } from './tokens';

const YT = /^https?:\/\/i\d?\.ytimg\.com\/vi(?:_webp)?\/([\w-]{11})\/[\w]+\.(?:jpg|webp)/;

/**
 * A square cover from a YouTube thumbnail: video thumbnails come 4:3 with black bars, so a square
 * crop of them shows the bars. hq720 (16:9, no bars, 1280 px) cropped to a square looks like a
 * cover; mqdefault (16:9, small) when hq720 is missing. Music covers (already square) are untouched.
 */
export function squareCover(url: string | null | undefined, fallback = false): string | undefined {
  if (!url) return undefined;
  const m = YT.exec(url);
  if (!m) return url;
  return `https://i.ytimg.com/vi/${m[1]}/${fallback ? 'mqdefault' : 'hq720'}.jpg`;
}

export function Cover({
  url,
  size,
  radius = radii.tile,
  style,
  recyclingKey,
}: {
  url: string | null | undefined;
  size: number;
  radius?: number;
  style?: StyleProp<ImageStyle>;
  recyclingKey?: string;
}) {
  const [fallback, setFallback] = useState(false);
  return (
    <Image
      source={squareCover(url, fallback)}
      onError={() => setFallback(true)}
      contentFit="cover"
      transition={150}
      recyclingKey={recyclingKey}
      cachePolicy="memory-disk"
      style={[{ width: size, height: size, borderRadius: radius, backgroundColor: ink.raised }, style]}
    />
  );
}
