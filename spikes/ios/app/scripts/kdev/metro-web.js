// Metro additions for the web previews (kdev). Everything is gated on platform === 'web' or on a
// /__kdev/ URL, so the iOS bundle is unaffected.
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '../..');
const shims = {
  // expo-symbols draws nothing on web.
  'expo-symbols': path.join(root, 'src/dev/web/expo-symbols.web.tsx'),
};

module.exports = function withKdevWeb(config) {
  config.resolver.resolveRequest = (context, moduleName, platform) => {
    if (platform === 'web' && shims[moduleName]) {
      return { type: 'sourceFile', filePath: shims[moduleName] };
    }
    const found = context.resolveRequest(context, moduleName, platform);
    // A package.json "main" (modules/kinora) and the app's entry skip Metro's platform extensions:
    // look for a .web sibling of our own files by hand.
    if (platform === 'web' && found.type === 'sourceFile' && found.filePath.startsWith(root + path.sep) && !found.filePath.includes('node_modules')) {
      const ext = path.extname(found.filePath);
      const web = found.filePath.slice(0, -ext.length) + '.web' + ext;
      if (!found.filePath.includes('.web.') && fs.existsSync(web)) return { type: 'sourceFile', filePath: web };
    }
    return found;
  };

  // CanvasKit's wasm (Skia on web) straight from node_modules: no copy kept in the repo.
  const wasm = require.resolve('canvaskit-wasm/bin/full/canvaskit.wasm', { paths: [root, require.resolve('@shopify/react-native-skia/package.json')] });
  const enhance = config.server.enhanceMiddleware;
  config.server.enhanceMiddleware = (middleware, server) => {
    const inner = enhance ? enhance(middleware, server) : middleware;
    return (req, res, next) => {
      if (req.url && req.url.startsWith('/__kdev/canvaskit.wasm')) {
        res.setHeader('Content-Type', 'application/wasm');
        fs.createReadStream(wasm).pipe(res);
        return;
      }
      if (req.url && req.url.startsWith('/__kdev/font.ttf')) {
        // One font for Skia's text on web: KDEV_FONT, or the first of a few common system fonts.
        const font = [process.env.KDEV_FONT, '/usr/share/fonts/TTF/Roboto-Bold.ttf', '/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf', '/System/Library/Fonts/Helvetica.ttc']
          .find((f) => f && fs.existsSync(f));
        if (!font) {
          res.statusCode = 404;
          res.end();
        } else {
          res.setHeader('Content-Type', 'font/ttf');
          fs.createReadStream(font).pipe(res);
        }
        return;
      }
      return inner(req, res, next);
    };
  };
  return config;
};
