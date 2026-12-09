import { Canvas, Circle, Group, Path, Skia } from '@shopify/react-native-skia';
import { ink } from './tokens';

const LENS = Skia.Path.MakeFromSVGString('M100 59.6A46 46 0 0 1 100 140.4A46 46 0 0 1 100 59.6Z')!;

/** Kinora's mark, "Two decks": two records overlapping, the lens between them is the mix. */
export function Mark({ size = 72, left = '#3A3A40', right = '#8A8A92', lens = ink.text }: { size?: number; left?: string; right?: string; lens?: string }) {
  // The mark's box is 152x108 (from 24,46 in a 200 grid).
  const scale = size / 152;
  return (
    <Canvas style={{ width: size, height: 108 * scale }}>
      <Group transform={[{ scale }, { translateX: -24 }, { translateY: -46 }]}>
        <Circle cx={78} cy={100} r={46} color={left} />
        <Circle cx={122} cy={100} r={46} color={right} />
        <Path path={LENS} color={lens} />
      </Group>
    </Canvas>
  );
}
