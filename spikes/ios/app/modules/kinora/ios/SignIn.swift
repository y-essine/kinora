import UIKit
import WebKit

/// Google's sign-in page for YouTube, in a web view of the app's own. Once YouTube's signed-in
/// cookies are there, they are written as a Netscape cookies.txt (YouTube and Google only) for the
/// core, which reads the account's Home and playlists with them. The phone gets a session of its
/// own: nothing is taken from another device.
final class SignInController: UIViewController, WKNavigationDelegate {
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
    cancel.tintColor = UIColor(red: 0.96, green: 0.65, blue: 0.14, alpha: 1)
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
    let next = "https://m.youtube.com/?app=m&persist_app=1"
    let allowed = CharacterSet.alphanumerics
    let url = "https://accounts.google.com/ServiceLogin?service=youtube&uilel=3&passive=true&continue="
      + (next.addingPercentEncoding(withAllowedCharacters: allowed) ?? next)
    webView.load(URLRequest(url: URL(string: url)!))
  }

  @objc private func cancelTapped() { finish(false) }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    guard let host = webView.url?.host, host.hasSuffix("youtube.com") else { return }
    checkCookies()
  }

  private func checkCookies() {
    webView.configuration.websiteDataStore.httpCookieStore.getAllCookies { [weak self] cookies in
      guard let self, !self.finished else { return }
      let kept = cookies.filter { Self.keep($0.domain) }
      let signedIn = kept.contains { $0.domain.hasSuffix("youtube.com") && Self.signedInNames.contains($0.name) }
      guard signedIn else { return }
      if self.write(kept) { self.finish(true) }
    }
  }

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
    DispatchQueue.main.async {
      self.dismiss(animated: true) { self.done(ok) }
    }
  }
}
