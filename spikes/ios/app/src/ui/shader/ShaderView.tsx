import { Canvas, Fill, Shader, Skia, useClock, type SkRuntimeEffect } from '@shopify/react-native-skia';
import { useMemo, useState } from 'react';
import { StyleSheet, View, type StyleProp, type ViewStyle } from 'react-native';
import { useDerivedValue } from 'react-native-reanimated';
import { rgb, type Palette } from './shaders';

const cache = new Map<string, SkRuntimeEffect>();
function compile(sksl: string): SkRuntimeEffect | null {
  let effect = cache.get(sksl) ?? null;
  if (!effect) {
    effect = Skia.RuntimeEffect.Make(sksl);
    if (effect) cache.set(sksl, effect);
  }
  return effect;
}

/**
 * A live, full-bleed shader (ported from Orbit). Time comes from Skia's frame clock on the UI thread, so
 * nothing re-renders in React while it animates. A shader that fails to compile shows the palette's
 * darkest colour.
 */
export function ShaderView({
  source,
  palette,
  speed = 1,
  res = 1,
  style,
}: {
  source: string;
  palette: Palette;
  speed?: number;
  /**
   * Render resolution as a fraction of the view (the GPU upscales the result). Soft backgrounds look
   * the same at 1/3 and cost 9x less.
   */
  res?: number;
  style?: StyleProp<ViewStyle>;
}) {
  const effect = useMemo(() => compile(source), [source]);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const clock = useClock();
  const colors = useMemo(() => palette.map(rgb), [palette]);
  const w = size.w * res;
  const h = size.h * res;

  const uniforms = useDerivedValue(() => ({
    u_res: [w, h],
    u_time: (clock.value / 1000) * speed,
    c0: colors[0],
    c1: colors[1],
    c2: colors[2],
    c3: colors[3],
  }));

  return (
    <View
      style={[{ backgroundColor: palette[0], overflow: 'hidden' }, style]}
      onLayout={(e) => setSize({ w: e.nativeEvent.layout.width, h: e.nativeEvent.layout.height })}
    >
      {size.w > 0 && effect ? (
        // The scale sits on a plain view around the canvas: Skia's canvas on web ignores a transform of its own.
        <View
          style={
            res === 1
              ? StyleSheet.absoluteFill
              : { position: 'absolute', left: 0, top: 0, width: w, height: h, transform: [{ scale: 1 / res }], transformOrigin: 'top left' }
          }
        >
          <Canvas style={StyleSheet.absoluteFill}>
            <Fill>
              <Shader source={effect} uniforms={uniforms} />
            </Fill>
          </Canvas>
        </View>
      ) : null}
    </View>
  );
}
