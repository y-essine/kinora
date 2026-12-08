import AVFoundation
import ObjectiveC

/// mpv gives each deck an audio output of its own, and closing one (the outgoing deck after a mix,
/// a deck going idle) deactivates the app's whole audio session. With the session exclusive (so the
/// app owns the lock screen), that stops the deck that still plays, and mpv never starts it again:
/// the track hangs where it was. So the app's session is never deactivated by the app itself; iOS
/// still interrupts it for calls and the like, and the module takes it back after.
enum SessionGuard {
  private static var installed = false

  static func install() {
    guard !installed else { return }
    installed = true
    swap(NSSelectorFromString("setActive:withOptions:error:"), NSSelectorFromString("kinora_setActive:options:error:"))
    swap(NSSelectorFromString("setActive:error:"), NSSelectorFromString("kinora_setActive:error:"))
  }

  private static func swap(_ original: Selector, _ replacement: Selector) {
    guard let a = class_getInstanceMethod(AVAudioSession.self, original),
      let b = class_getInstanceMethod(AVAudioSession.self, replacement)
    else {
      NSLog("Kinora: could not guard \(original)")
      return
    }
    method_exchangeImplementations(a, b)
  }
}

extension AVAudioSession {
  // (After the swap, calling these names runs the system's own implementations.)
  @objc dynamic func kinora_setActive(_ active: Bool, options: AVAudioSession.SetActiveOptions) throws {
    if !active { return }
    try kinora_setActive(active, options: options)
  }

  @objc dynamic func kinora_setActive(_ active: Bool) throws {
    if !active { return }
    try kinora_setActive(active)
  }
}
