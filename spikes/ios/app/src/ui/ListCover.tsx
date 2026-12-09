import type { SymbolViewProps } from 'expo-symbols';
import { View } from 'react-native';
import type { TrackView } from '../../modules/kinora';
import { Cover } from './Cover';
import { GeneratedCover } from './GeneratedCover';

/** A list's cover: its first four songs' covers in a square (one when fewer), or a generated one. */
export function ListCover({
  title,
  tracks,
  size,
  radius,
  glyph,
}: {
  title: string;
  tracks: TrackView[];
  size: number;
  radius: number;
  glyph?: SymbolViewProps['name'];
}) {
  const covers = tracks.map((t) => t.cover).filter((c): c is string => !!c);
  if (glyph || covers.length === 0) return <GeneratedCover title={title} size={size} radius={radius} glyph={glyph} />;
  if (covers.length < 4) return <Cover url={covers[0]} size={size} radius={radius} />;
  const half = size / 2;
  return (
    <View style={{ width: size, height: size, borderRadius: radius, overflow: 'hidden', flexDirection: 'row', flexWrap: 'wrap' }}>
      {covers.slice(0, 4).map((c, i) => (
        <Cover key={i} url={c} size={half} radius={0} />
      ))}
    </View>
  );
}
