import ExpoModulesCore
import UIKit

/// The colours of a cover, to tint the player, the mini-player and the lyrics with it.
public class KinoraPaletteModule: Module {
  private static let cache = NSCache<NSString, NSDictionary>()
  private static let session: URLSession = {
    let config = URLSessionConfiguration.default
    config.urlCache = URLCache(memoryCapacity: 8 << 20, diskCapacity: 64 << 20)
    config.requestCachePolicy = .returnCacheDataElseLoad
    return URLSession(configuration: config)
  }()

  public func definition() -> ModuleDefinition {
    Name("KinoraPalette")

    AsyncFunction("colors") { (url: String) async -> [String: String]? in
      if let hit = Self.cache.object(forKey: url as NSString) as? [String: String] { return hit }
      guard let address = URL(string: url),
            let (data, _) = try? await Self.session.data(from: address),
            let image = UIImage(data: data),
            let colors = Palette.of(image)
      else { return nil }
      Self.cache.setObject(colors as NSDictionary, forKey: url as NSString)
      return colors
    }
  }
}

/// Picks colours from a small copy of the image: the most present colourful hue for the
/// background, the most vivid one for the accent, each set to a lightness white text reads on.
enum Palette {
  struct HSB { var h: CGFloat; var s: CGFloat; var b: CGFloat }

  static func of(_ image: UIImage) -> [String: String]? {
    guard let pixels = sample(image) else { return nil }
    let colours = pixels.map(hsb)
    // YouTube thumbnails are often letterboxed: black bars weigh nothing.
    let lit = colours.filter { $0.b > 0.08 }
    guard !lit.isEmpty else { return neutral() }

    // 12 hues x 3 saturations x 3 brightnesses.
    var buckets = [Int: (count: CGFloat, sum: HSB, vivid: CGFloat)]()
    for c in lit {
      let key = Int(c.h * 11.999) * 9 + Int(c.s * 2.999) * 3 + Int(c.b * 2.999)
      var entry = buckets[key] ?? (0, HSB(h: 0, s: 0, b: 0), 0)
      entry.count += 1
      entry.sum.h += c.h; entry.sum.s += c.s; entry.sum.b += c.b
      entry.vivid += c.s * c.b
      buckets[key] = entry
    }
    func mean(_ e: (count: CGFloat, sum: HSB, vivid: CGFloat)) -> HSB {
      HSB(h: e.sum.h / e.count, s: e.sum.s / e.count, b: e.sum.b / e.count)
    }
    let colourful = buckets.values.filter { mean($0).s > 0.18 }
    let total = CGFloat(lit.count)
    // Mostly grey covers: grey tints, not a hue picked from a few pixels.
    guard let base = colourful.max(by: { $0.count * (0.4 + mean($0).s) < $1.count * (0.4 + mean($1).s) }),
          colourful.reduce(0, { $0 + $1.count }) / total > 0.08
    else { return neutral() }
    let vivid = colourful.max(by: { $0.vivid < $1.vivid }) ?? base

    let b = mean(base), v = mean(vivid)
    let sat = min(max(b.s, 0.35), 0.75)
    return [
      "background": hex(HSB(h: b.h, s: sat, b: 0.36)),
      "surface": hex(HSB(h: b.h, s: sat, b: 0.56)),
      "deep": hex(HSB(h: b.h, s: sat * 0.8, b: 0.12)),
      "muted": hex(HSB(h: b.h, s: 0.22, b: 0.96)),
      "dim": hex(HSB(h: b.h, s: min(sat + 0.1, 0.85), b: 0.2)),
      "accent": hex(HSB(h: v.h, s: min(max(v.s, 0.5), 0.9), b: 0.95)),
    ]
  }

  static func neutral() -> [String: String] {
    ["background": "#2C2C30", "surface": "#4A4A50", "deep": "#111113", "muted": "#D8D6D2", "dim": "#1E1E21",
     "accent": "#F4F2EE"]
  }

  /// RGBA pixels of a 32-px-wide copy.
  static func sample(_ image: UIImage) -> [(CGFloat, CGFloat, CGFloat)]? {
    guard let cg = image.cgImage else { return nil }
    let ratio = Double(cg.height) / Double(max(cg.width, 1))
    let w = 32, h = max(1, min(64, Int(32 * ratio)))
    var raw = [UInt8](repeating: 0, count: w * h * 4)
    guard let ctx = CGContext(data: &raw, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                              space: CGColorSpaceCreateDeviceRGB(),
                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return nil }
    ctx.interpolationQuality = .medium
    ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
    var out: [(CGFloat, CGFloat, CGFloat)] = []
    out.reserveCapacity(w * h)
    for i in stride(from: 0, to: raw.count, by: 4) {
      let r = CGFloat(raw[i]) / 255
      let g = CGFloat(raw[i + 1]) / 255
      let b = CGFloat(raw[i + 2]) / 255
      out.append((r, g, b))
    }
    return out
  }

  static func hsb(_ rgb: (CGFloat, CGFloat, CGFloat)) -> HSB {
    var h: CGFloat = 0, s: CGFloat = 0, b: CGFloat = 0
    UIColor(red: rgb.0, green: rgb.1, blue: rgb.2, alpha: 1).getHue(&h, saturation: &s, brightness: &b, alpha: nil)
    return HSB(h: h, s: s, b: b)
  }

  static func hex(_ c: HSB) -> String {
    var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0
    UIColor(hue: c.h, saturation: c.s, brightness: c.b, alpha: 1).getRed(&r, green: &g, blue: &b, alpha: nil)
    return String(format: "#%02X%02X%02X", Int(r * 255 + 0.5), Int(g * 255 + 0.5), Int(b * 255 + 0.5))
  }
}
