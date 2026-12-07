// expo-modules-autolinking gives the Swift module scanner a hard 5 s timeout. On this Linux box the
// full scan of ~26 Expo packages takes ~10 s, so `[Expo] Configure project` fails every build.
// Raise it to 60 s. Runs from `postinstall`, so it survives reinstalls; no-op once patched.
const fs = require('fs');
const path = require('path');

const file = path.join(
  path.dirname(require.resolve('expo-modules-autolinking/package.json', { paths: [require.resolve('expo/package.json')] })),
  'build/platforms/apple/moduleScanner.js'
);
const src = fs.readFileSync(file, 'utf8');
const out = src.replace(/scanModules\(roots, \{\s*timeout: 5000/, (m) => m.replace('5000', '60000'));
if (out !== src) {
  fs.writeFileSync(file, out);
  console.log('patched expo module scan timeout -> 60s');
} else if (!/timeout: 60000/.test(src)) {
  console.warn('patch-expo-scan-timeout: pattern not found; expo-modules-autolinking changed?');
}
