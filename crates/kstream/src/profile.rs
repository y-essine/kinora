//! The clients this crate pretends to be.
//!
//! YouTube's `player` response depends on the client in the request context.
//! The versions below are pinned on purpose: they are the newest ones that
//! still answer with direct `streamingData.adaptiveFormats[].url` links.
//! Newer iOS versions answer `OK` with `serverAbrStreamingUrl` only (no
//! per-format URLs), which would need a different, much larger protocol.
//!
//! `IOS` is tried first: it returns both direct streams and an HLS manifest,
//! and its URLs carry no signature or `n` parameter. `Android` and
//! `AndroidVr` are fallbacks for the day YouTube retires one of them. They
//! are real, shipped clients, so pretending to be them is a client spoof, not
//! a browser spoof: no Chromium, no JavaScript, no PO token.

use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfileId {
    Ios,
    Android,
    AndroidVr,
    /// Apple Vision Pro's app, yt-dlp's only default client that needs no
    /// player JavaScript. Its links are not held to the first 1 MiB.
    VisionOs,
    /// Only for diagnostics: the web client needs a PO token (BotGuard) and
    /// answers with signature-ciphered links, so it is never used for playback.
    Web,
}

impl ProfileId {
    /// Profiles tried for playback, best first.
    pub const PLAYBACK: [Self; 4] = [Self::VisionOs, Self::Ios, Self::Android, Self::AndroidVr];

    /// Every profile, for `probe --profile all`.
    pub const ALL: [Self; 5] = [Self::VisionOs, Self::Ios, Self::Android, Self::AndroidVr, Self::Web];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::Android => "android",
            Self::AndroidVr => "android_vr",
            Self::VisionOs => "visionos",
            Self::Web => "web",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "ios" => Some(Self::Ios),
            "android" => Some(Self::Android),
            "android_vr" | "vr" => Some(Self::AndroidVr),
            "visionos" => Some(Self::VisionOs),
            "web" => Some(Self::Web),
            _ => None,
        }
    }

    pub fn client_name(self) -> &'static str {
        match self {
            Self::Ios => "IOS",
            Self::Android => "ANDROID",
            Self::AndroidVr => "ANDROID_VR",
            Self::VisionOs => "VISIONOS",
            Self::Web => "WEB",
        }
    }

    pub fn client_version(self) -> &'static str {
        match self {
            Self::Ios => "20.10.4",
            Self::Android => "20.10.38",
            Self::AndroidVr => "1.65.10",
            Self::VisionOs => "1.02",
            Self::Web => "2.20250312.01.00",
        }
    }

    /// `X-YouTube-Client-Name`.
    pub fn client_number(self) -> &'static str {
        match self {
            Self::Ios => "5",
            Self::Android => "3",
            Self::AndroidVr => "28",
            Self::VisionOs => "101",
            Self::Web => "1",
        }
    }

    pub fn user_agent(self) -> &'static str {
        match self {
            Self::Ios => {
                "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)"
            }
            Self::Android => "com.google.android.youtube/20.10.38 (Linux; U; Android 14; en_US)",
            Self::AndroidVr => {
                "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12; en_US; Quest 3 Build/SQ3A.220605.009.A1) gzip"
            }
            Self::VisionOs => {
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15"
            }
            Self::Web => "Mozilla/5.0 (X11; Linux x86_64; rv:135.0) Gecko/20100101 Firefox/135.0",
        }
    }

    /// The phone and headset apps talk to `youtubei.googleapis.com` with no
    /// `Origin`/`Referer`; the others to `www.youtube.com`, with an `Origin`.
    pub fn is_mobile(self) -> bool {
        matches!(self, Self::Ios | Self::Android | Self::AndroidVr)
    }

    /// The `context.client` object, field for field what the real client sends.
    pub fn context(self) -> Value {
        match self {
            Self::Ios => json!({
                "clientName": self.client_name(),
                "clientVersion": self.client_version(),
                "deviceModel": "iPhone16,2",
                "osName": "iPhone",
                "osVersion": "18.3.2.22D82",
                "platform": "MOBILE",
                "hl": "en",
                "gl": "US",
            }),
            Self::Android => json!({
                "clientName": self.client_name(),
                "clientVersion": self.client_version(),
                "osName": "Android",
                "osVersion": "14",
                "androidSdkVersion": 34,
                "platform": "MOBILE",
                "hl": "en",
                "gl": "US",
            }),
            Self::AndroidVr => json!({
                "clientName": self.client_name(),
                "clientVersion": self.client_version(),
                "osName": "Android",
                "osVersion": "12",
                "androidSdkVersion": 32,
                "deviceModel": "Quest 3",
                "platform": "MOBILE",
                "hl": "en",
                "gl": "US",
            }),
            Self::VisionOs => json!({
                "clientName": self.client_name(),
                "clientVersion": self.client_version(),
                "deviceMake": "Apple",
                "deviceModel": "RealityDevice17,1",
                "userAgent": self.user_agent(),
                "osName": "visionOS",
                "osVersion": "26.5.23O471",
                "hl": "en",
                "gl": "US",
            }),
            Self::Web => json!({
                "clientName": self.client_name(),
                "clientVersion": self.client_version(),
                "platform": "DESKTOP",
                "hl": "en",
                "gl": "US",
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_round_trip() {
        for profile in ProfileId::ALL {
            assert_eq!(ProfileId::from_label(profile.label()), Some(profile));
        }
        assert_eq!(ProfileId::from_label("vr"), Some(ProfileId::AndroidVr));
        assert_eq!(ProfileId::from_label("nope"), None);
    }

    #[test]
    fn context_matches_the_header_version() {
        for profile in ProfileId::ALL {
            let ctx = profile.context();
            assert_eq!(ctx["clientName"], profile.client_name());
            assert_eq!(ctx["clientVersion"], profile.client_version());
        }
    }
}
