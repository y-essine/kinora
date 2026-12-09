import CryptoKit
import Foundation

/// Over-the-air JavaScript updates: a release build can run a newer JS bundle than the one built into
/// it, fetched from Kinora's own server (spikes/backend/src/ota.rs, published by scripts/kinora-publish).
///
/// - An update is a manifest signed with the publisher's Ed25519 key (`OtaKey.swift` holds the public
///   half). Nothing is installed unless that signature and every file's SHA-256 check out, so the
///   server and the network can withhold an update but not change one.
/// - An update is made for one native build (`runtime`); any other is refused.
/// - An installed update is first on trial: when the app is opened twice with it and the JS never
///   says it is up (`markGood`), it is dropped for the one before it, or the JS built into the app.
/// - Kinora Dev (bundle id ending in .dev) never uses any of this: its JS comes from Metro.
///
/// On disk: Application Support/ota/state.json and one folder per update (`<id>/main.jsbundle`,
/// `<id>/assets/…` so React Native finds images next to the bundle, `<id>/manifest.json`).
public enum KinoraOta {
  /// Launches an update gets to call `markGood` before it is dropped.
  private static let maxAttempts = 2

  struct Entry: Codable {
    var id: String
    /// The manifest's time, milliseconds since 1970.
    var created: Int64
    /// The bundle's path inside the update's folder.
    var bundle: String
  }

  struct State: Codable {
    /// The installed app this state belongs to (see `binary`): another one starts from nothing.
    var binary = ""
    /// What the next launch loads; nil is the JS built into the app.
    var current: Entry?
    /// The last one known to work, kept while `current` is on trial.
    var previous: Entry?
    var trying = false
    var attempts = 0
    /// The newest manifest acted on (also a "back to built-in" one): what the server is asked about.
    var applied: String?
    /// The newest manifest time accepted: nothing older is installed again.
    var floor: Int64 = 0
    /// Updates that failed their trial on this build.
    var bad: [String] = []
  }

  struct Manifest: Decodable {
    struct File: Decodable {
      var path: String
      var sha256: String
      var size: Int
    }
    var v: Int
    var id: String
    var channel: String
    var runtime: String
    var created: Int64
    var bundle: String?
    var files: [File]
  }

  struct Failure: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
  }

  // MARK: Which build this is

  public static let isDev = Bundle.main.bundleIdentifier?.hasSuffix(".dev") == true
  public static let channel = isDev ? "dev" : "main"
  public static var enabled: Bool {
    #if DEBUG
      // A Debug build's JS comes from Metro.
      return false
    #else
      return !isDev && !runtime.isEmpty && !OtaKey.publicKey.isEmpty
    #endif
  }

  /// The native build: a hash of the linker's UUIDs of the app's executable and of every framework
  /// shipped in it. Any change to native code (Swift, the Rust core, a pod, Hermes) changes it, with
  /// no step to remember; scripts/ota/runtime.mjs computes the same from the built .app on the laptop.
  public static let runtime: String = {
    guard let exe = Bundle.main.executableURL, let own = machUUID(exe) else { return "" }
    var lines = ["\(exe.lastPathComponent)=\(own)"]
    if let dir = Bundle.main.privateFrameworksURL,
      let items = try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)
    {
      for item in items.filter({ $0.pathExtension == "framework" }).sorted(by: { $0.lastPathComponent < $1.lastPathComponent }) {
        let name = item.deletingPathExtension().lastPathComponent
        if let uuid = machUUID(item.appendingPathComponent(name)) { lines.append("\(name)=\(uuid)") }
      }
    }
    return String(hex(SHA256.hash(data: Data(lines.joined(separator: "\n").utf8))).prefix(16))
  }()

  /// LC_UUID of a Mach-O file (thin 64-bit, or the arm64 slice of a fat one), as lowercase hex.
  static func machUUID(_ url: URL) -> String? {
    guard let file = try? FileHandle(forReadingFrom: url) else { return nil }
    defer { try? file.close() }
    func read(_ offset: UInt64, _ count: Int) -> [UInt8] {
      guard (try? file.seek(toOffset: offset)) != nil, let data = try? file.read(upToCount: count) else { return [] }
      return [UInt8](data)
    }
    func le(_ b: [UInt8], _ at: Int) -> UInt32 {
      at + 4 <= b.count ? UInt32(b[at]) | UInt32(b[at + 1]) << 8 | UInt32(b[at + 2]) << 16 | UInt32(b[at + 3]) << 24 : 0
    }
    func be(_ b: [UInt8], _ at: Int) -> UInt32 {
      at + 4 <= b.count ? UInt32(b[at]) << 24 | UInt32(b[at + 1]) << 16 | UInt32(b[at + 2]) << 8 | UInt32(b[at + 3]) : 0
    }
    var start: UInt64 = 0
    var head = read(0, 4096)
    if be(head, 0) == 0xCAFE_BABE {
      let count = Int(min(be(head, 4), 16))
      guard let slice = (0..<count).first(where: { be(head, 8 + $0 * 20) == 0x0100_000C }) else { return nil }
      start = UInt64(be(head, 8 + slice * 20 + 8))
      head = read(start, 32)
    }
    guard le(head, 0) == 0xFEED_FACF else { return nil }
    let commands = read(start + 32, Int(min(le(head, 20), 4 << 20)))
    var at = 0
    for _ in 0..<le(head, 16) {
      let size = Int(le(commands, at + 4))
      guard size >= 8, at + size <= commands.count else { return nil }
      if le(commands, at) == 0x1B, size >= 24 { return hex(commands[(at + 8)..<(at + 24)]) }
      at += size
    }
    return nil
  }

  static func hex<S: Sequence>(_ bytes: S) -> String where S.Element == UInt8 {
    bytes.map { String(format: "%02x", $0) }.joined()
  }

  // MARK: State on disk

  private static let lock = NSLock()
  private static let root: URL = {
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
      ?? URL(fileURLWithPath: NSTemporaryDirectory())
    return base.appendingPathComponent("ota", isDirectory: true)
  }()
  /// The state is read and written under the lock (from the launch, the JS thread and the install task).
  private static func locked<T>(_ body: () throws -> T) rethrows -> T {
    lock.lock()
    defer { lock.unlock() }
    return try body()
  }

  private static var stateURL: URL { root.appendingPathComponent("state.json") }

  private static func folder(_ id: String) -> URL { root.appendingPathComponent(id, isDirectory: true) }

  private static func load() -> State {
    (try? Data(contentsOf: stateURL)).flatMap { try? JSONDecoder().decode(State.self, from: $0) } ?? State()
  }

  private static func save(_ state: State) {
    try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    if let data = try? JSONEncoder().encode(state) { try? data.write(to: stateURL, options: .atomic) }
  }

  private static var embeddedBundle: URL? { Bundle.main.url(forResource: "main", withExtension: "jsbundle") }

  /// When the JS built into the app was made, milliseconds since 1970 (0 when unknown).
  private static let embeddedTime: Int64 = {
    let date = embeddedBundle.flatMap { try? $0.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate }
    return date.map { Int64($0.timeIntervalSince1970 * 1000) } ?? 0
  }()

  /// This installed app: the native build and the JS built into it. An install over the cable changes
  /// it (even with the same native code), and whatever was downloaded for the app before is dropped:
  /// it could be older than the JS that just came with the app.
  private static let binary: String = {
    let size = embeddedBundle.flatMap { try? $0.resourceValues(forKeys: [.fileSizeKey]).fileSize } ?? 0
    return "\(runtime):\(size):\(embeddedTime)"
  }()

  // MARK: Launch

  private static let launch: (url: URL?, running: Entry?) = {
    guard enabled else { return (nil, nil) }
    lock.lock()
    defer { lock.unlock() }
    let fm = FileManager.default
    var state = load()
    if state.binary != binary {
      state = State(binary: binary, floor: state.floor)
    }
    if let failed = state.current, state.trying, state.attempts >= maxAttempts {
      NSLog("Kinora update %@ never came up in %d launches: dropped", failed.id, state.attempts)
      state.bad.append(failed.id)
      state.current = state.previous
      state.previous = nil
      state.trying = false
      state.attempts = 0
    }
    if let current = state.current, !fm.fileExists(atPath: folder(current.id).appendingPathComponent(current.bundle).path) {
      // Its files are gone (should not happen): the one before it if it is on trial, else the built-in JS.
      state.current = state.trying ? state.previous : nil
      state.previous = nil
      state.trying = false
      state.attempts = 0
      if let back = state.current, !fm.fileExists(atPath: folder(back.id).appendingPathComponent(back.bundle).path) { state.current = nil }
    }
    if state.current == nil { state.trying = false }
    if state.trying { state.attempts += 1 }
    save(state)
    // Folders nothing points at any more (a dropped update, a download that was cut short).
    let keep = Set(["state.json", state.current?.id, state.previous?.id].compactMap { $0 })
    for name in (try? fm.contentsOfDirectory(atPath: root.path)) ?? [] where !keep.contains(name) {
      try? fm.removeItem(at: root.appendingPathComponent(name))
    }
    guard let current = state.current else { return (nil, nil) }
    NSLog("Kinora: JS from update %@%@", current.id, state.trying ? " (on trial)" : "")
    return (folder(current.id).appendingPathComponent(current.bundle), current)
  }()

  /// The JS bundle to start with when an update is installed for this build; nil for the built-in one.
  /// Decided once per process, so a reload keeps the same bundle.
  public static func launchURL() -> URL? { launch.url }

  /// The JS is up: the update it came from is kept, and the one before it is no longer needed.
  public static func markGood() {
    guard enabled, let running = launch.running else { return }
    lock.lock()
    defer { lock.unlock() }
    var state = load()
    guard state.trying, state.current?.id == running.id else { return }
    state.trying = false
    state.attempts = 0
    if let old = state.previous { try? FileManager.default.removeItem(at: folder(old.id)) }
    state.previous = nil
    save(state)
    NSLog("Kinora update %@ is good", running.id)
  }

  /// For the JS (`data/ota.ts`) and Settings > About.
  public static func status() -> [String: Any] {
    let state = enabled ? locked { load() } : State()
    func view(_ e: Entry?) -> Any { e.map { ["id": $0.id, "created": Double($0.created)] as [String: Any] } ?? NSNull() }
    let running = launch.running
    let pending = state.current.flatMap { $0.id == running?.id ? nil : $0 }
    return [
      "enabled": enabled,
      "runtime": runtime,
      "channel": channel,
      "running": view(running),
      "pending": view(pending),
      // Back on the built-in JS at the next launch, though an update is running now.
      "reverting": running != nil && state.current == nil && state.binary == binary,
      "applied": state.applied ?? NSNull(),
    ]
  }

  // MARK: Install

  private static func safeName(_ s: String) -> Bool {
    !s.isEmpty && s.count <= 64 && !s.hasPrefix(".") && !s.hasPrefix("tmp-") && s != "state.json" && s.unicodeScalars.allSatisfy { $0.isASCII && (CharacterSet.alphanumerics.contains($0) || "._-".unicodeScalars.contains($0)) }
  }

  private static func safePath(_ p: String) -> Bool {
    p.count <= 400 && p.split(separator: "/", omittingEmptySubsequences: false).allSatisfy { part in
      !part.isEmpty && part != "." && part != ".."
        && part.unicodeScalars.allSatisfy { $0.isASCII && (CharacterSet.alphanumerics.contains($0) || "._-@+".unicodeScalars.contains($0)) }
    }
  }

  /// Checks a manifest from the server, downloads its files (`<base>/v1/app/blobs/<sha256>`), checks each
  /// one and puts the update in place for the next launch. Returns `status()`. Throws without changing
  /// anything when a check fails.
  public static func install(manifest text: String, signature: String, base: String) async throws -> [String: Any] {
    guard enabled else { throw Failure("updates are off in this build") }
    guard let key = Data(base64Encoded: OtaKey.publicKey).flatMap({ try? Curve25519.Signing.PublicKey(rawRepresentation: $0) }),
      let sig = Data(base64Encoded: signature), key.isValidSignature(sig, for: Data(text.utf8))
    else { throw Failure("the update's signature is not Kinora's") }
    guard let manifest = try? JSONDecoder().decode(Manifest.self, from: Data(text.utf8)), manifest.v == 1, safeName(manifest.id) else {
      throw Failure("the update's manifest can't be read")
    }
    guard manifest.runtime == runtime, manifest.channel == channel else { throw Failure("the update is for another build") }

    let before = locked { load() }
    if before.applied == manifest.id { return status() }
    if manifest.created <= max(before.floor, embeddedTime) || before.bad.contains(manifest.id) {
      // Not newer than what this phone has (or than the JS its app came with), or it failed its trial here:
      // left alone, and remembered so the server is not asked about it again.
      locked {
        var state = load()
        state.binary = binary
        state.applied = manifest.id
        save(state)
      }
      NSLog("Kinora update %@ skipped: not newer than what is here", manifest.id)
      return status()
    }

    let fm = FileManager.default
    var entry: Entry?
    if !manifest.files.isEmpty {
      // No files means "back to the JS built into the app".
      guard let bundle = manifest.bundle, manifest.files.contains(where: { $0.path == bundle }) else { throw Failure("the update names no bundle") }
      guard manifest.files.allSatisfy({ safePath($0.path) && $0.size >= 0 }) else { throw Failure("the update has a file path that is not allowed") }
      // Files this phone has already (images rarely change): by hash, from the updates in place.
      var have: [String: URL] = [:]
      for old in [before.current, before.previous].compactMap({ $0 }) {
        let dir = folder(old.id)
        guard let known = (try? Data(contentsOf: dir.appendingPathComponent("manifest.json"))).flatMap({ try? JSONDecoder().decode(Manifest.self, from: $0) }) else { continue }
        for f in known.files where safePath(f.path) { have[f.sha256] = dir.appendingPathComponent(f.path) }
      }
      let tmp = root.appendingPathComponent("tmp-\(manifest.id)", isDirectory: true)
      try? fm.removeItem(at: tmp)
      try fm.createDirectory(at: tmp, withIntermediateDirectories: true)
      do {
        let session = URLSession(configuration: .ephemeral)
        defer { session.finishTasksAndInvalidate() }
        for file in manifest.files {
          var data = have[file.sha256].flatMap { try? Data(contentsOf: $0) }
          if data == nil || hex(SHA256.hash(data: data!)) != file.sha256 {
            guard let url = URL(string: "\(base)/v1/app/blobs/\(file.sha256)") else { throw Failure("bad server address") }
            let (body, response) = try await session.data(from: url)
            guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw Failure("the server did not send \(file.path)") }
            data = body
          }
          guard let bytes = data, bytes.count == file.size, hex(SHA256.hash(data: bytes)) == file.sha256 else {
            throw Failure("\(file.path) is not the file that was signed")
          }
          let dest = tmp.appendingPathComponent(file.path)
          try fm.createDirectory(at: dest.deletingLastPathComponent(), withIntermediateDirectories: true)
          try bytes.write(to: dest)
        }
        try Data(text.utf8).write(to: tmp.appendingPathComponent("manifest.json"))
        try Data(signature.utf8).write(to: tmp.appendingPathComponent("manifest.sig"))
      } catch {
        try? fm.removeItem(at: tmp)
        throw error
      }
      do {
        try locked {
          try? fm.removeItem(at: folder(manifest.id))
          try fm.moveItem(at: tmp, to: folder(manifest.id))
        }
      } catch {
        try? fm.removeItem(at: tmp)
        throw error
      }
      entry = Entry(id: manifest.id, created: manifest.created, bundle: bundle)
    }

    // Read before the lock: deciding the launch takes the lock itself.
    let running = launch.running?.id
    let placed = entry
    locked {
    var state = load()
    if state.trying {
      // The one in place never got to prove itself: the last good one stays the fallback.
      if let waiting = state.current, waiting.id != running, waiting.id != manifest.id { try? fm.removeItem(at: folder(waiting.id)) }
    } else {
      state.previous = state.current
    }
    state.current = placed
    state.trying = placed != nil
    state.attempts = 0
    if placed == nil { state.previous = nil }
    state.applied = manifest.id
    state.floor = max(state.floor, manifest.created)
    state.binary = binary
    save(state)
    }
    NSLog("Kinora update %@ installed for the next launch", manifest.id)
    return status()
  }
}
