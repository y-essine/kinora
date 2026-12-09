// "Kinora Dev" (bundle id *.dev) takes its JavaScript from the laptop's Metro when Metro answers, even in
// a Release build: a UI change is then `kdev reload` (seconds), not a native rebuild. Any other build, or
// no Metro within half a second, runs the JS bundled in the app as usual.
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

module.exports = function withDevBundle(config) {
  return withAppDelegate(config, (c) => {
    let src = c.modResults.contents;
    if (!src.includes('KinoraDevBundle')) {
      const bundled = 'return Bundle.main.url(forResource: "main", withExtension: "jsbundle")';
      if (!src.includes(bundled)) throw new Error('with-dev-bundle: AppDelegate has no bundled-JS line to patch');
      src = src.replace(bundled, `return KinoraDevBundle.url() ?? Bundle.main.url(forResource: "main", withExtension: "jsbundle")`);
      src += HELPER;
    }
    c.modResults.contents = src;
    return c;
  });
};
