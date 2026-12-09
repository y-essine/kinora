import { Image } from 'expo-image';
import { StyleSheet, View } from 'react-native';
import { squareCover } from './Cover';
import { ink, motion } from './tokens';

/**
 * The ambient glow behind the player (as on the desktop): the cover reduced to soft patches of its
 * colours, strongest at the top behind the record and gone by the queue. A small thumbnail, blurred
 * and stretched: it costs what showing a small image costs. Darkened, so text on it keeps its contrast.
 */
export function Ambient({ cover, height }: { cover: string | null | undefined; height: number }) {
  return (
    <View pointerEvents="none" style={[styles.root, { height }]}>
      <Image
        source={squareCover(cover, true)}
        style={fill}
        contentFit="cover"
        blurRadius={40}
        transition={motion.colour}
        cachePolicy="memory-disk"
      />
      <View style={styles.dim} />
      <View style={styles.fade} />
    </View>
  );
}

const fill = { position: 'absolute', top: 0, left: 0, right: 0, bottom: 0 } as const;

const styles = StyleSheet.create({
  root: { position: 'absolute', top: 0, left: 0, right: 0, overflow: 'hidden', backgroundColor: ink.bg },
  dim: { ...fill, backgroundColor: 'rgba(11,11,13,0.45)' },
  fade: {
    ...fill,
    experimental_backgroundImage: 'linear-gradient(180deg, rgba(11,11,13,0) 0%, rgba(11,11,13,0.25) 45%, rgba(11,11,13,0.85) 80%, #0B0B0D 100%)',
  },
});
