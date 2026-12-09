import AVFoundation
import ExpoModulesCore
import MediaPlayer
import UIKit
import WebKit

// The Rust core's C API (spikes/ios/core/src/ffi.rs). Strings it returns are freed with kinora_free.
@_silgen_name("kinora_start")
private func kinora_start(_ home: UnsafePointer<CChar>, _ listener: (@convention(c) () -> Void)?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_command")
private func kinora_command(_ json: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_snapshot")
private func kinora_snapshot() -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_search")
private func kinora_search(_ query: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_decks_watch")
private func kinora_decks_watch(_ on: Bool)
@_silgen_name("kinora_decks")
private func kinora_decks() -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_lyrics")
private func kinora_lyrics(_ request: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_waveform")
private func kinora_waveform(_ id: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_home")
private func kinora_home(_ chip: UnsafePointer<CChar>?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_home_more")
private func kinora_home_more(_ token: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_playlists")
private func kinora_playlists() -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_album")
private func kinora_album(_ id: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_cookies_path")
private func kinora_cookies_path() -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_set_signed_in")
private func kinora_set_signed_in(_ on: Bool)
@_silgen_name("kinora_signed_in")
private func kinora_signed_in() -> Bool
@_silgen_name("kinora_keep")
private func kinora_keep(_ name: UnsafePointer<CChar>, _ text: UnsafePointer<CChar>)
@_silgen_name("kinora_kept")
private func kinora_kept(_ name: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>?
@_silgen_name("kinora_flush")
private func kinora_flush()
@_silgen_name("kinora_free")
private func kinora_free(_ text: UnsafeMutablePointer<CChar>?)

/// Takes a string the core returned (or nil) and frees it.
private func take(_ text: UnsafeMutablePointer<CChar>?) -> String? {
  guard let text else { return nil }
  defer { kinora_free(text) }
  return String(cString: text)
}

/// What the lock screen needs from a snapshot.
private struct NowState: Decodable {
  struct Track: Decodable {
    let id: String
    let title: String
    let artist: String
    let cover: String?
    let duration: Double?
  }
  let phase: String
  let current: Track?
  let position: Double
  let duration: Double?
}

/// Kinora's DJ for JS: `command`, `snapshot`, `search`, and `onChange` whenever the engine has
/// something new (at most ~10 times a second for progress alone). Plays in the background and
/// shows on the lock screen / Control Center, which also control it (the iOS side of MPRIS).
public final class KinoraModule: Module {
  /// The module the engine's listener reaches (a C callback carries no context).
  fileprivate static weak var current: KinoraModule?
  private static var started = false
  private static var startError: String?

  private let nowQueue = DispatchQueue(label: "kinora.now-playing")
  private var lastPhase = ""
  private var lastTrack = ""
  private var lastPosition = 0.0
  private var artworkFor = ""
  private var sessionAt = Date.distantPast
  private var observers: [NSObjectProtocol] = []

  public func definition() -> ModuleDefinition {
    Name("Kinora")
    Events("onChange")

    OnCreate {
      KinoraModule.current = self
      self.startOnce()
      DispatchQueue.main.async {
        self.setUpRemote()
        // Kinora Dev keeps the screen on while it is open (the phone stays reachable for kdev shot/press).
        if Bundle.main.bundleIdentifier?.hasSuffix(".dev") == true { UIApplication.shared.isIdleTimerDisabled = true }
      }
      let center = NotificationCenter.default
      self.observers = [
        center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: nil) { [weak self] note in
          self?.interrupted(note)
        },
        center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: nil) { _ in
          kinora_flush()
        },
      ]
    }

    OnDestroy {
      self.observers.forEach(NotificationCenter.default.removeObserver)
      kinora_flush()
    }

    /// Null when started, else why not.
    Function("startError") { () -> String? in KinoraModule.startError }

    /// For the dev bridge (scripts/kdev): the bundle id ("Kinora Dev" ends in .dev) and the laptop's
    /// address, as scripts/ios-install.sh wrote it into ip.txt ("host:port", Metro's).
    Function("devInfo") { () -> [String: String] in
      let ip = Bundle.main.path(forResource: "ip", ofType: "txt")
        .flatMap { try? String(contentsOfFile: $0, encoding: .utf8) } ?? ""
      let host = ip.trimmingCharacters(in: .whitespacesAndNewlines).split(separator: ":").first.map(String.init) ?? ""
      return ["bundleId": Bundle.main.bundleIdentifier ?? "", "host": host]
    }

    /// One command as JSON (`{"cmd": "toggle"}`); returns an error message or null.
    Function("command") { (json: String) -> String? in
      json.withCString { take(kinora_command($0)) }
    }

    /// The engine's state now, as JSON.
    Function("snapshot") { () -> String in
      take(kinora_snapshot()) ?? "{}"
    }

    /// The Decks view is shown, or not: while it is, decks and waveforms are kept up to date.
    Function("watchDecks") { (on: Bool) in kinora_decks_watch(on) }

    /// Both decks now, with their tracks' analyses, as JSON.
    Function("decks") { () -> String in take(kinora_decks()) ?? "{}" }

    /// A track's waveform so far, as JSON (base64 bins).
    AsyncFunction("waveform") { (id: String) -> String in
      id.withCString { take(kinora_waveform($0)) } ?? "{}"
    }.runOnQueue(DispatchQueue.global(qos: .userInitiated))

    /// The account's Home: a chip's feed (its token, or nil for the first). JSON.
    AsyncFunction("home") { (chip: String?) -> String in
      let out: String?
      if let chip { out = chip.withCString { take(kinora_home($0)) } } else { out = take(kinora_home(nil)) }
      return out ?? "{\"error\":\"no answer\"}"
    }.runOnQueue(DispatchQueue.global(qos: .userInitiated))

    AsyncFunction("homeMore") { (token: String) -> String in
      token.withCString { take(kinora_home_more($0)) } ?? "{\"error\":\"no answer\"}"
    }.runOnQueue(DispatchQueue.global(qos: .userInitiated))

    AsyncFunction("playlists") { () -> String in
      take(kinora_playlists()) ?? "{\"error\":\"no answer\"}"
    }.runOnQueue(DispatchQueue.global(qos: .userInitiated))

    AsyncFunction("album") { (id: String) -> String in
      id.withCString { take(kinora_album($0)) } ?? "{\"error\":\"no answer\"}"
    }.runOnQueue(DispatchQueue.global(qos: .userInitiated))

    Function("signedIn") { () -> Bool in kinora_signed_in() }

    /// Google's sign-in in a web view; true once signed in.
    AsyncFunction("signIn") { (promise: Promise) in
      guard let path = take(kinora_cookies_path()) else { return promise.resolve(false) }
      DispatchQueue.main.async {
        guard let top = self.appContext?.utilities?.currentViewController() else { return promise.resolve(false) }
        let controller = SignInController(cookiesPath: path) { ok in
          if ok { kinora_set_signed_in(true) }
          promise.resolve(ok)
        }
        controller.modalPresentationStyle = .fullScreen
        top.present(controller, animated: true)
      }
    }

    /// Forgets the account, here and in the sign-in web view.
    AsyncFunction("signOut") { (promise: Promise) in
      kinora_set_signed_in(false)
      DispatchQueue.main.async {
        let store = WKWebsiteDataStore.default()
        store.fetchDataRecords(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes()) { records in
          let ours = records.filter { $0.displayName.contains("google") || $0.displayName.contains("youtube") }
          store.removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), for: ours) { promise.resolve(true) }
        }
      }
    }

    /// A small text kept for the next start (Home as last seen).
    Function("keep") { (name: String, text: String) in
      name.withCString { n in text.withCString { t in kinora_keep(n, t) } }
    }

    Function("kept") { (name: String) -> String? in
      name.withCString { take(kinora_kept($0)) }
    }

    /// App updates over the air (Ota.swift): what is running, what waits for the next launch.
    Function("otaStatus") { () -> [String: Any] in KinoraOta.status() }

    /// The JS is up and running: the update it came from is kept.
    Function("otaMarkGood") { KinoraOta.markGood() }

    /// Checks, downloads and installs a signed update for the next launch; rejects when a check fails.
    AsyncFunction("otaInstall") { (manifest: String, signature: String, base: String) async throws -> [String: Any] in
      try await KinoraOta.install(manifest: manifest, signature: signature, base: base)
    }

    /// Synced lyrics from LRCLIB (cached on disk); JSON `{status: "synced" | "plain" | "instrumental" | "none" | "error", ...}`.
    AsyncFunction("lyrics") { (request: String) -> String in
      request.withCString { take(kinora_lyrics($0)) } ?? "{\"status\":\"error\",\"message\":\"no answer\"}"
    }

    /// YouTube search; JSON `{tracks, lists, corrected}` or `{error}`.
    AsyncFunction("search") { (query: String) -> String in
      query.withCString { take(kinora_search($0)) } ?? "{\"error\":\"no answer\"}"
    }.runOnQueue(DispatchQueue.global(qos: .userInitiated))
  }

  private func startOnce() {
    guard !KinoraModule.started else { return }
    KinoraModule.started = true
    SessionGuard.install()
    let session = AVAudioSession.sharedInstance()
    do {
      try session.setCategory(.playback, mode: .default, options: [])
      try session.setActive(true)
    } catch {
      NSLog("Kinora: audio session: \(error)")
    }
    let listener: @convention(c) () -> Void = { KinoraModule.current?.changed() }
    KinoraModule.startError = NSHomeDirectory().withCString { take(kinora_start($0, listener)) }
    if let error = KinoraModule.startError { NSLog("Kinora: start: \(error)") }
  }

  /// From the engine's thread.
  fileprivate func changed() {
    guard let json = take(kinora_snapshot()) else { return }
    sendEvent("onChange", ["json": json])
    nowQueue.async { [weak self] in self?.updateNowPlaying(json) }
  }

  private func interrupted(_ note: Notification) {
    guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
      let type = AVAudioSession.InterruptionType(rawValue: raw)
    else { return }
    switch type {
    case .began:
      send(#"{"cmd":"pause"}"#)
    case .ended:
      let options = (note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt).map(AVAudioSession.InterruptionOptions.init)
      if options?.contains(.shouldResume) == true {
        try? AVAudioSession.sharedInstance().setActive(true)
        send(#"{"cmd":"play"}"#)
      }
    @unknown default: break
    }
  }

  private func send(_ json: String) {
    _ = json.withCString { take(kinora_command($0)) }
  }

  // MARK: Lock screen, Control Center, headphones

  private func setUpRemote() {
    UIApplication.shared.beginReceivingRemoteControlEvents()
    let center = MPRemoteCommandCenter.shared()
    center.playCommand.addTarget { [weak self] _ in self?.send(#"{"cmd":"play"}"#); return .success }
    center.pauseCommand.addTarget { [weak self] _ in self?.send(#"{"cmd":"pause"}"#); return .success }
    center.togglePlayPauseCommand.addTarget { [weak self] _ in self?.send(#"{"cmd":"toggle"}"#); return .success }
    center.nextTrackCommand.addTarget { [weak self] _ in self?.send(#"{"cmd":"next"}"#); return .success }
    center.previousTrackCommand.addTarget { [weak self] _ in self?.send(#"{"cmd":"previous"}"#); return .success }
    center.changePlaybackPositionCommand.addTarget { [weak self] event in
      guard let event = event as? MPChangePlaybackPositionCommandEvent else { return .commandFailed }
      self?.send("{\"cmd\":\"seek\",\"seconds\":\(event.positionTime)}")
      return .success
    }
  }

  /// Tells the system what plays. Progress between changes is the system's own extrapolation
  /// (rate 1), so it is only set again on a change of track or phase, or a jump (a seek).
  private func updateNowPlaying(_ json: String) {
    guard let data = json.data(using: .utf8), let now = try? JSONDecoder().decode(NowState.self, from: data) else { return }
    let center = MPNowPlayingInfoCenter.default()
    guard let track = now.current else {
      if !lastTrack.isEmpty {
        lastTrack = ""
        center.nowPlayingInfo = nil
        center.playbackState = .stopped
      }
      return
    }
    let playing = now.phase == "playing" || now.phase == "mixing" || now.phase == "starting"
    // mpv deactivates the audio session whenever one of its outputs closes (a deck that stops
    // after a mix, or goes idle), and iOS then drops the app from the lock screen and Control
    // Center. While something plays, the session is taken back, and what plays told again.
    if playing && (track.id != lastTrack || now.phase != lastPhase || Date().timeIntervalSince(sessionAt) > 10) {
      sessionAt = Date()
      claimSession()
      lastPhase = ""
    }
    let expected = lastPosition
    lastPosition = now.position
    let jumped = abs(now.position - expected) > 2.0
    guard track.id != lastTrack || now.phase != lastPhase || jumped else { return }
    let newTrack = track.id != lastTrack
    lastTrack = track.id
    lastPhase = now.phase
    var info = newTrack ? [String: Any]() : (center.nowPlayingInfo ?? [:])
    info[MPMediaItemPropertyTitle] = track.title
    info[MPMediaItemPropertyArtist] = track.artist
    if let duration = now.duration ?? track.duration { info[MPMediaItemPropertyPlaybackDuration] = duration }
    info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = now.position
    info[MPNowPlayingInfoPropertyPlaybackRate] = playing ? 1.0 : 0.0
    info[MPNowPlayingInfoPropertyMediaType] = MPNowPlayingInfoMediaType.audio.rawValue
    center.nowPlayingInfo = info
    center.playbackState = playing ? .playing : .paused
    if newTrack, let cover = track.cover, let url = URL(string: cover) { loadArtwork(url, for: track.id) }
  }

  /// The app's audio session, as the lock screen wants it: playback, not mixed with others, active.
  /// True when it had to be set again.
  @discardableResult
  private func claimSession() -> Bool {
    let session = AVAudioSession.sharedInstance()
    let wrong = session.category != .playback || session.categoryOptions.contains(.mixWithOthers)
    do {
      if wrong { try session.setCategory(.playback, mode: .default, options: []) }
      try session.setActive(true)
    } catch {
      NSLog("Kinora: audio session: \(error)")
    }
    return wrong
  }

  private func loadArtwork(_ url: URL, for id: String) {
    artworkFor = id
    URLSession.shared.dataTask(with: url) { [weak self] data, _, _ in
      guard let data, let image = UIImage(data: data) else { return }
      self?.nowQueue.async {
        guard let self, self.artworkFor == id, self.lastTrack == id else { return }
        var info = MPNowPlayingInfoCenter.default().nowPlayingInfo ?? [:]
        info[MPMediaItemPropertyArtwork] = MPMediaItemArtwork(boundsSize: image.size) { _ in image }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = info
      }
    }.resume()
  }
}
