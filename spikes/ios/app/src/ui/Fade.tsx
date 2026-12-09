import { Canvas, Fill, LinearGradient, vec } from '@shopify/react-native-skia';
import { useState } from 'react';
import { StyleSheet, View } from 'react-native';

/**
 * A linear gradient filling its parent, drawn with Skia (so it looks the same on iOS and in the web
 * preview). `to` is where it ends, in fractions of the box: [0, 1] is straight down, [1, 1] the diagonal.
 */
export function Fade({ colors, positions, to = [0, 1] }: { colors: string[]; positions?: number[]; to?: [number, number] }) {
  const [size, setSize] = useState({ w: 0, h: 0 });
  return (
    <View
      pointerEvents="none"
      style={StyleSheet.absoluteFill}
      onLayout={(e) => setSize({ w: e.nativeEvent.layout.width, h: e.nativeEvent.layout.height })}
    >
      {size.h > 0 ? (
        <Canvas style={StyleSheet.absoluteFill}>
          <Fill>
            <LinearGradient start={vec(0, 0)} end={vec(size.w * to[0], size.h * to[1])} colors={colors} positions={positions} />
          </Fill>
        </Canvas>
      ) : null}
    </View>
  );
}
