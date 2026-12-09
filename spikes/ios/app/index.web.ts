// Web entry (react-native-web, for the kdev previews): CanvasKit for Skia (the Decks) loads first,
// with one font standing in for the system font manager (CanvasKit has none), then the app.
// Native builds use index.ts.
import { registerRootComponent } from 'expo';
import { LoadSkiaWeb } from '@shopify/react-native-skia/lib/module/web';

const w = window as unknown as { __kdevReady?: boolean; __kdevError?: string };

async function boot() {
  try {
    await LoadSkiaWeb({ locateFile: (file: string) => `/__kdev/${file}` });
    const { Skia } = require('@shopify/react-native-skia') as typeof import('@shopify/react-native-skia');
    const res = await fetch('/__kdev/font.ttf');
    if (res.ok) {
      const data = Skia.Data.fromBytes(new Uint8Array(await res.arrayBuffer()));
      const face = Skia.Typeface.MakeFreeTypeFaceFromData(data);
      // matchFont() (the Decks' labels) asks the system font manager, which CanvasKit lacks.
      (Skia.FontMgr as { System: () => unknown }).System = () => ({ matchFamilyStyle: () => face });
    }
  } catch (e) {
    w.__kdevError = `CanvasKit setup failed: ${e}`;
  }
  registerRootComponent(require('./src/App').default);
  w.__kdevReady = true;
}

boot();
