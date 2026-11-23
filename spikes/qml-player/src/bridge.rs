//! What QML sees of `kinora-core`.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::LazyLock;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use kinora_core::streams;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        type KCore = super::KCoreRust;

        /// Gets a playable URI for a YouTube ID or a local path; answers with `prepared`.
        #[qinvokable]
        fn prepare(self: Pin<&mut Self>, deck: i32, video: &QString);

        #[qinvokable]
        fn env(self: &Self, name: &QString) -> QString;

        #[qsignal]
        fn prepared(self: Pin<&mut Self>, deck: i32, uri: QString, error: QString);
    }

    impl cxx_qt::Threading for KCore {}
}

#[derive(Default)]
pub struct KCoreRust {
    prepares: u32,
}

static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime")
});

/// Music by default: no video is fetched or decoded. `KQ_VIDEO` shows video,
/// and scripted runs (`KQ_TEST`) use video unless `KQ_AUDIO` is set.
fn audio_mode() -> bool {
    let set = |name| std::env::var_os(name).is_some();
    set("KQ_AUDIO") || (!set("KQ_TEST") && !set("KQ_VIDEO"))
}

async fn resolve(video: String) -> Result<String, String> {
    if video.starts_with('/') {
        return Ok(format!("file://{video}"));
    }
    let cache = std::env::var_os("KQ_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("kinora-qml-spike"));
    // The account is only used by kinora-prepare after a YouTube bot check.
    let cookies = match std::env::var_os("KINORA_COOKIES") {
        Some(path) => Some(PathBuf::from(path)),
        None => match std::env::var("KQ_ACCOUNT_CMD") {
            Ok(command) if !command.is_empty() => {
                kinora_core::account::cookies_file(&command).await.ok().flatten()
            }
            _ => None,
        },
    };
    if audio_mode() {
        streams::prepare_audio_with_ytdlp(cache, video.clone(), cookies)
            .await
            .map_err(|e| e.to_string())?;
        return streams::prepared_audio(&video).ok_or_else(|| "nothing was prepared".to_owned());
    }
    streams::prepare_with_ytdlp(cache, video.clone(), cookies)
        .await
        .map_err(|e| e.to_string())?;
    let uri = streams::prepared(&video).ok_or_else(|| "nothing was prepared".to_owned())?;
    Ok(narrowed(&uri).unwrap_or(uri))
}

/// A copy of a prepared HLS manifest holding one variant. FFmpeg opens every
/// variant of a master playlist, which is slow and can hang on YouTube's.
fn narrowed(uri: &str) -> Option<String> {
    let path = uri.strip_prefix("file://").filter(|p| p.ends_with(".m3u8"))?;
    let single = single_variant(&std::fs::read_to_string(path).ok()?, MAX_HEIGHT)?;
    let out = format!("{}.single.m3u8", path.strip_suffix(".m3u8")?);
    std::fs::write(&out, single).ok()?;
    Some(format!("file://{out}"))
}

const MAX_HEIGHT: u32 = 1080;

fn attribute<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let start = line.find(&format!("{key}="))? + key.len() + 1;
    let rest = &line[start..];
    match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => rest.split(',').next(),
    }
}

/// The tallest variant up to `max_height`, preferring H.264 (hardware decoded
/// almost everywhere), with its audio rendition marked as the default.
fn single_variant(manifest: &str, max_height: u32) -> Option<String> {
    let lines: Vec<&str> = manifest.lines().collect();
    let height = |line: &str| -> Option<u32> {
        attribute(line, "RESOLUTION")?.split('x').nth(1)?.parse().ok()
    };
    let (index, info) = lines
        .iter()
        .enumerate()
        .filter(|(i, l)| l.starts_with("#EXT-X-STREAM-INF") && *i + 1 < lines.len())
        .filter(|(_, l)| height(l).is_some_and(|h| h <= max_height))
        .max_by_key(|(_, l)| {
            let h264 = attribute(l, "CODECS").is_some_and(|c| c.contains("avc1"));
            let bandwidth = attribute(l, "BANDWIDTH").and_then(|b| b.parse::<u64>().ok());
            (height(l), h264, bandwidth)
        })?;

    let mut out = String::from("#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS\n");
    if let Some(group) = attribute(info, "AUDIO") {
        let audio = lines.iter().find(|l| {
            l.starts_with("#EXT-X-MEDIA")
                && attribute(l, "TYPE") == Some("AUDIO")
                && attribute(l, "GROUP-ID") == Some(group)
        })?;
        out.push_str(&audio.replace("DEFAULT=NO", "DEFAULT=YES"));
        out.push('\n');
    }
    out.push_str(info);
    out.push('\n');
    out.push_str(lines[index + 1]);
    out.push('\n');
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::single_variant;

    const MASTER: &str = "#EXTM3U\n\
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"233\",DEFAULT=NO,URI=\"https://a/low\"\n\
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"234\",DEFAULT=NO,URI=\"https://a/high\"\n\
#EXT-X-STREAM-INF:BANDWIDTH=900,CODECS=\"avc1.4D401E,mp4a.40.2\",RESOLUTION=854x480,AUDIO=\"233\"\nhttps://v/480\n\
#EXT-X-STREAM-INF:BANDWIDTH=4000,CODECS=\"vp09.00,mp4a.40.2\",RESOLUTION=1920x1080,AUDIO=\"234\"\nhttps://v/1080-vp9\n\
#EXT-X-STREAM-INF:BANDWIDTH=3000,CODECS=\"avc1.640028,mp4a.40.2\",RESOLUTION=1920x1080,AUDIO=\"234\"\nhttps://v/1080-h264\n\
#EXT-X-STREAM-INF:BANDWIDTH=9000,CODECS=\"avc1.640033,mp4a.40.2\",RESOLUTION=3840x2160,AUDIO=\"234\"\nhttps://v/2160\n";

    #[test]
    fn keeps_the_tallest_h264_variant_and_its_audio() {
        let out = single_variant(MASTER, 1080).unwrap();
        assert!(out.contains("https://v/1080-h264"));
        assert!(!out.contains("https://v/2160") && !out.contains("vp9") && !out.contains("https://v/480"));
        assert!(out.contains("URI=\"https://a/high\"") && out.contains("DEFAULT=YES"));
        assert!(!out.contains("https://a/low"));
    }

    #[test]
    fn nothing_to_pick_gives_none() {
        assert_eq!(single_variant("#EXTM3U\n", 1080), None);
    }
}

impl qobject::KCore {
    pub fn prepare(mut self: Pin<&mut Self>, deck: i32, video: &QString) {
        self.as_mut().rust_mut().prepares += 1;
        let video = video.to_string();
        let thread = self.qt_thread();
        RUNTIME.spawn(async move {
            let (uri, error) = match resolve(video).await {
                Ok(uri) => (uri, String::new()),
                Err(error) => (String::new(), error),
            };
            let _ = thread.queue(move |object: Pin<&mut qobject::KCore>| {
                object.prepared(deck, QString::from(uri.as_str()), QString::from(error.as_str()));
            });
        });
    }

    pub fn env(&self, name: &QString) -> QString {
        let name = name.to_string();
        if name == "KQ_AUDIO_MODE" {
            return QString::from(if audio_mode() { "1" } else { "" });
        }
        let value = std::env::var(name).unwrap_or_default();
        QString::from(value.as_str())
    }
}
