import UIKit
import WebKit

/// Google's sign-in page for YouTube, in a web view of the app's own. Once YouTube's signed-in
/// cookies are there, they are written as a Netscape cookies.txt (YouTube and Google only) for the
/// core, which reads the account's Home and playlists with them. The phone gets a session of its
/// own: nothing is taken from another device.
///
/// Google ends the sign-in on m.youtube.com, a universal link: left alone, iOS hands it to the
/// YouTube app and the web view stays blank behind. So YouTube pages always open inside the web view
/// (WebKit's "allow without trying an app link"); the sign-in is done once a YouTube page has loaded
/// with the signed-in cookies (it sets the last of them itself, e.g. LOGIN_INFO). Coming back to the
/// app checks again, in case another app took over anyway. Every page opened is logged (host and path
/// only): `kdev syslog 'Kinora sign-in'`.
final class SignInController: UIViewController, WKNavigationDelegate, WKHTTPCookieStoreObserver {
  private let cookiesPath: String
  private let done: (Bool) -> Void
  private var webView: WKWebView!
  private var finished = false

  /// What a signed-in YouTube session always has.
  private static let signedInNames: Set<String> = ["SAPISID", "__Secure-3PAPISID"]

  init(cookiesPath: String, done: @escaping (Bool) -> Void) {
    self.cookiesPath = cookiesPath
    self.done = done
    super.init(nibName: nil, bundle: nil)
  }

  required init?(coder: NSCoder) { fatalError("not used") }

  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = UIColor(red: 0.04, green: 0.04, blue: 0.043, alpha: 1)
    let config = WKWebViewConfiguration()
    config.websiteDataStore = .default()
    webView = WKWebView(frame: .zero, configuration: config)
    // Google refuses sign-in in web views that say they are one; this is Safari's own.
    webView.customUserAgent =
      "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1"
    webView.navigationDelegate = self
    webView.translatesAutoresizingMaskIntoConstraints = false

    let bar = UIView()
    bar.translatesAutoresizingMaskIntoConstraints = false
    let title = UILabel()
    title.text = "Sign in to YouTube"
    title.textColor = .white
    title.font = .systemFont(ofSize: 16, weight: .semibold)
    title.translatesAutoresizingMaskIntoConstraints = false
    let cancel = UIButton(type: .system)
    cancel.setTitle("Cancel", for: .normal)
    cancel.tintColor = .white
    cancel.addTarget(self, action: #selector(cancelTapped), for: .touchUpInside)
    cancel.translatesAutoresizingMaskIntoConstraints = false
    bar.addSubview(title)
    bar.addSubview(cancel)
    view.addSubview(bar)
    view.addSubview(webView)
    NSLayoutConstraint.activate([
      bar.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
      bar.leadingAnchor.constraint(equalTo: view.leadingAnchor),
      bar.trailingAnchor.constraint(equalTo: view.trailingAnchor),
      bar.heightAnchor.constraint(equalToConstant: 48),
      title.centerXAnchor.constraint(equalTo: bar.centerXAnchor),
      title.centerYAnchor.constraint(equalTo: bar.centerYAnchor),
      cancel.leadingAnchor.constraint(equalTo: bar.leadingAnchor, constant: 16),
      cancel.centerYAnchor.constraint(equalTo: bar.centerYAnchor),
      webView.topAnchor.constraint(equalTo: bar.bottomAnchor),
      webView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
      webView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
      webView.bottomAnchor.constraint(equalTo: view.bottomAnchor),
    ])
    // Through YouTube's own sign-in handler: it turns Google's cookies into a YouTube session (LOGIN_INFO).
    // Going straight to a YouTube page leaves that out: Home still works on Google's cookies, but
    // anything that checks the session (the account's playlists) says the sign-in did not work.
    let next = "https://www.youtube.com/signin?action_handle_signin=true&app=desktop&hl=en&next=%2F"
    let allowed = CharacterSet.alphanumerics
    let url = "https://accounts.google.com/ServiceLogin?service=youtube&uilel=3&passive=true&continue="
      + (next.addingPercentEncoding(withAllowedCharacters: allowed) ?? next)
    config.websiteDataStore.httpCookieStore.add(self)
    NotificationCenter.default.addObserver(
      self, selector: #selector(becameActive), name: UIApplication.didBecomeActiveNotification, object: nil)
    webView.load(URLRequest(url: URL(string: url)!))
  }

  deinit {
    NotificationCenter.default.removeObserver(self)
  }

  @objc private func cancelTapped() { finish(false) }

  /// Back from the YouTube app (or anything else that opened over the sign-in).
  @objc private func becameActive() {
    log("back in the app")
    checkCookies()
  }

  func cookiesDidChange(in cookieStore: WKHTTPCookieStore) { checkCookies() }

  /// WebKit's private "allow, but never as an app link" policy (`_WKNavigationActionPolicyAllowWithoutTryingAppLink`).
  private static let allowInPlace = WKNavigationActionPolicy(rawValue: WKNavigationActionPolicy.allow.rawValue + 2) ?? .allow

  func webView(
    _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
    decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
  ) {
    let url = action.request.url
    let host = url?.host ?? ""
    // Host and path only: the query of these pages carries sign-in tokens.
    if action.targetFrame?.isMainFrame ?? true { log("open \(host)\(url?.path ?? "")") }
    let youtube = host == "youtube.com" || host.hasSuffix(".youtube.com")
    decisionHandler(youtube ? Self.allowInPlace : .allow)
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    let host = webView.url?.host ?? ""
    log("loaded \(host)\(webView.url?.path ?? "")")
    // A YouTube page (not Google's accounts.youtube.com hop) that loaded: YouTube has set its cookies.
    // LOGIN_INFO normally comes with it; if not, give the page a moment before settling for less.
    if (host == "youtube.com" || host.hasSuffix(".youtube.com")) && host != "accounts.youtube.com" {
      checkCookies()
      DispatchQueue.main.asyncAfter(deadline: .now() + 4) { [weak self] in self?.checkCookies(final: true) }
    }
  }

  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
    log("failed: \(error.localizedDescription)")
  }

  func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
    log("failed to open: \(error.localizedDescription)")
  }

  /// `final`: a YouTube page has loaded, so SAPISID is enough. Otherwise (the cookie observer, coming
  /// back to the app) wait for LOGIN_INFO too, which YouTube's page sets last.
  private func checkCookies(final: Bool = false) {
    webView.configuration.websiteDataStore.httpCookieStore.getAllCookies { [weak self] cookies in
      guard let self, !self.finished else { return }
      let kept = cookies.filter { Self.keep($0.domain) }
      let names = Set(kept.filter { $0.domain.hasSuffix("youtube.com") }.map(\.name))
      let signedIn = !names.isDisjoint(with: Self.signedInNames) && (final || names.contains("LOGIN_INFO"))
      self.log("cookies: \(kept.count) kept, signed in \(signedIn) (final \(final), LOGIN_INFO \(names.contains("LOGIN_INFO")))")
      guard signedIn else { return }
      if self.write(kept) {
        self.log("signed in")
        self.finish(true)
      }
    }
  }

  /// In the device log: `kdev syslog 'Kinora sign-in'`.
  private func log(_ text: String) { NSLog("Kinora sign-in: %@", text) }

  private static func keep(_ domain: String) -> Bool {
    let d = domain.hasPrefix(".") ? String(domain.dropFirst()) : domain
    return d == "youtube.com" || d.hasSuffix(".youtube.com") || d == "google.com" || d.hasSuffix(".google.com")
  }

  /// Netscape cookies.txt, as yt-dlp and the core read it.
  private func write(_ cookies: [HTTPCookie]) -> Bool {
    var lines = ["# Netscape HTTP Cookie File"]
    let farAway = Int(Date().addingTimeInterval(60 * 60 * 24 * 365).timeIntervalSince1970)
    for c in cookies {
      let domain = c.domain
      let sub = domain.hasPrefix(".") ? "TRUE" : "FALSE"
      let expiry = c.expiresDate.map { Int($0.timeIntervalSince1970) } ?? farAway
      lines.append([domain, sub, c.path, c.isSecure ? "TRUE" : "FALSE", String(expiry), c.name, c.value].joined(separator: "\t"))
    }
    let text = lines.joined(separator: "\n") + "\n"
    do {
      try FileManager.default.createDirectory(
        at: URL(fileURLWithPath: cookiesPath).deletingLastPathComponent(), withIntermediateDirectories: true)
      try text.write(toFile: cookiesPath, atomically: true, encoding: .utf8)
      try FileManager.default.setAttributes(
        [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication, .posixPermissions: 0o600],
        ofItemAtPath: cookiesPath)
      return true
    } catch {
      NSLog("Kinora: could not save the sign-in: \(error)")
      return false
    }
  }

  private func finish(_ ok: Bool) {
    guard !finished else { return }
    finished = true
    webView.configuration.websiteDataStore.httpCookieStore.remove(self)
    DispatchQueue.main.async {
      self.dismiss(animated: true) { self.done(ok) }
    }
  }
}
