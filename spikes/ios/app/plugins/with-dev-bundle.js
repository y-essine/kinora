// Where a Release build takes its JavaScript from, in this order:
// 1. "Kinora Dev" (bundle id *.dev): the laptop's Metro when it answers within half a second, so a UI
//    change is `kdev reload` (seconds), not a native rebuild.
// 2. Any other build: an update fetched over the air and verified for this native build, when one is
//    installed (KinoraOta in modules/kinora/ios/Ota.swift; never for Kinora Dev).
// 3. The JS bundled in the app.
const { withAppDelegate } = require('expo/config-plugins');

const HELPER = `
/// See plugins/with-dev-bundle.js.
enum KinoraDevBundle {
  static func url() -> URL? {
    guard Bundle.main.bundleIdentifier?.hasSuffix(".dev") == true,
      let path = Bundle.main.path(forResource: "ip", ofType: "txt"),
      let text = try? String(contentsOfFile: path, encoding: .utf8)
    else { return nil }
    let hostPort = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !hostPort.isEmpty, let status = URL(string: "http://\\(hostPort)/status") else { return nil }
    var request = URLRequest(url: status)
    request.timeoutInterval = 0.5
    let done = DispatchSemaphore(value: 0)
    var up = false
    URLSession.shared.dataTask(with: request) { data, _, _ in
      up = data.map { String(decoding: $0, as: UTF8.self).contains("running") } ?? false
      done.signal()
    }.resume()
    _ = done.wait(timeout: .now() + 0.7)
    guard up else { return nil }
    NSLog("Kinora Dev: JS from Metro at %@", hostPort)
    return URL(string: "http://\\(hostPort)/.expo/.virtual-metro-entry.bundle?platform=ios&dev=false&minify=false&lazy=false&transform.engine=hermes&unstable_transformProfile=hermes-stable")
  }
}
`;

const BUNDLED = 'Bundle.main.url(forResource: "main", withExtension: "jsbundle")';

/** The AppDelegate with the bundle line patched; the same text when it already is. Exported for tests. */
function patch(src) {
  if (!src.includes('KinoraDevBundle')) {
    if (!src.includes(`return ${BUNDLED}`)) throw new Error('with-dev-bundle: AppDelegate has no bundled-JS line to patch');
    src = src.replace(`return ${BUNDLED}`, `return KinoraDevBundle.url() ?? ${BUNDLED}`);
    src += HELPER;
  }
  if (!src.includes('KinoraOta.launchURL()')) {
    const dev = `return KinoraDevBundle.url() ?? ${BUNDLED}`;
    if (!src.includes(dev)) throw new Error('with-dev-bundle: AppDelegate has no dev-bundle line to patch');
    src = src.replace(dev, `return KinoraDevBundle.url() ?? KinoraOta.launchURL() ?? ${BUNDLED}`);
  }
  // KinoraOta lives in the app's own native module (pod KinoraEngine). `internal`, as Expo's generated
  // modules provider imports it in the same target (Swift refuses a mix of access levels).
  const line = 'internal import KinoraEngine';
  if (!src.includes(`${line}\n`)) src = src.replace(/^internal import Expo$/m, `internal import Expo\n${line}`);
  if (!src.includes(`${line}\n`)) throw new Error('with-dev-bundle: AppDelegate has no `internal import Expo` line to add the import after');
  return src;
}

module.exports = function withDevBundle(config) {
  return withAppDelegate(config, (c) => {
    c.modResults.contents = patch(c.modResults.contents);
    return c;
  });
};
module.exports.patch = patch;
