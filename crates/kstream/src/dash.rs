//! Turn direct streams into a local DASH manifest.
//!
//! GStreamer/Clapper can play a bare `googlevideo` URL, but a manifest gives
//! it the byte ranges of the initialization and index segments, so seeking
//! and adaptive switching work and playback starts without waiting to learn
//! the file layout. The manifest is a few hundred bytes on disk; building it
//! costs microseconds. This is the "prepared" file the app hands the player.

use std::fmt::Write as _;

use crate::{Error, Playback};

/// A DASH manifest for one video family and one audio family.
///
/// `include_video` is false for the DJ: an audio-only manifest decodes no
/// video and starts sooner.
pub fn manifest(playback: &Playback, include_video: bool) -> Result<String, Error> {
    let audio = playback.audio_for_manifest();
    let video = if include_video {
        playback.video_for_manifest()
    } else {
        Vec::new()
    };
    build(playback, &video, &audio)
}

/// A minimal manifest for the fast preview: the lowest video rendition and the
/// best audio only. YouTube's direct URLs serve only the first megabyte
/// without a PO token, so a low-bitrate rendition stretches that budget until
/// the reliable HLS stream is ready.
pub fn preview_manifest(playback: &Playback, include_video: bool) -> Result<String, Error> {
    let mut audio = playback.audio_for_manifest();
    if let Some(best) = audio.pop() {
        audio = vec![best];
    }
    let mut video = if include_video {
        playback.video_for_manifest()
    } else {
        Vec::new()
    };
    if let Some(lowest) = video.first().copied() {
        video = vec![lowest];
    }
    build(playback, &video, &audio)
}

fn build(
    playback: &Playback,
    video: &[&crate::Stream],
    audio: &[&crate::Stream],
) -> Result<String, Error> {
    if audio.is_empty() && video.is_empty() {
        return Err(Error::new(
            "YouTube offered no streams DASH can play",
            Vec::new(),
        ));
    }

    let mut mpd = String::with_capacity(4096);
    let _ = write!(
        mpd,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" profiles="urn:mpeg:dash:profile:isoff-on-demand:2011" type="static" mediaPresentationDuration="PT{:.3}S" minBufferTime="PT1.5S">
<Period>
"#,
        playback.duration.unwrap_or(0.0)
    );

    if !video.is_empty() {
        let _ = writeln!(
            mpd,
            r#"<AdaptationSet contentType="video" mimeType="{}" subsegmentAlignment="true">"#,
            video[0].mime_type()
        );
        for stream in video {
            let _ = writeln!(
                mpd,
                r#"<Representation id="{}" codecs="{}" bandwidth="{}" width="{}" height="{}" frameRate="{}">"#,
                stream.itag,
                stream.codec,
                stream.bitrate,
                stream.width.unwrap_or(0),
                stream.height.unwrap_or(0),
                stream.fps.unwrap_or(30)
            );
            segment(&mut mpd, stream);
            let _ = writeln!(mpd, "</Representation>");
        }
        let _ = writeln!(mpd, "</AdaptationSet>");
    }

    if !audio.is_empty() {
        let _ = writeln!(
            mpd,
            r#"<AdaptationSet contentType="audio" mimeType="{}" subsegmentAlignment="true">"#,
            audio[0].mime_type()
        );
        for stream in audio {
            let _ = writeln!(
                mpd,
                r#"<Representation id="{}" codecs="{}" bandwidth="{}" audioSamplingRate="48000">"#,
                stream.itag, stream.codec, stream.bitrate
            );
            segment(&mut mpd, stream);
            let _ = writeln!(mpd, "</Representation>");
        }
        let _ = writeln!(mpd, "</AdaptationSet>");
    }

    let _ = write!(mpd, "</Period>\n</MPD>\n");
    Ok(mpd)
}

fn segment(mpd: &mut String, stream: &crate::Stream) {
    let (Some((init_start, init_end)), Some((index_start, index_end))) =
        (stream.init_range, stream.index_range)
    else {
        return;
    };
    let _ = writeln!(
        mpd,
        r#"<BaseURL>{}</BaseURL>
<SegmentBase indexRange="{}-{}"><Initialization range="{}-{}"/></SegmentBase>"#,
        xml_escape(stream.url.as_str()),
        index_start,
        index_end,
        init_start,
        init_end
    );
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use url::Url;

    use super::*;
    use crate::profile::ProfileId;
    use crate::{Playback, Stream};

    fn stream(itag: u32, mime: &str, codec: &str, bitrate: u64) -> Stream {
        Stream {
            itag,
            mime: mime.to_owned(),
            codec: codec.to_owned(),
            bitrate,
            width: None,
            height: None,
            fps: None,
            url: Url::parse(&format!(
                "https://rr1---sn-x.googlevideo.com/videoplayback?itag={itag}&a=1&b=2"
            ))
            .unwrap(),
            init_range: Some((0, 722)),
            index_range: Some((723, 1018)),
            content_length: Some(1_000_000),
            audio_track: None,
            audio_default: true,
            hdr: false,
            ciphered: false,
        }
    }

    fn playback() -> Playback {
        Playback {
            video_id: "abc".into(),
            profile: ProfileId::Ios,
            title: "A video".into(),
            duration: Some(213.089),
            live: false,
            hls_url: None,
            expires_in: 21_600,
            expires_at: Instant::now() + Duration::from_secs(3600),
            audio: vec![
                stream(139, "audio/mp4; codecs=\"mp4a.40.5\"", "mp4a.40.5", 50_152),
                stream(140, "audio/mp4; codecs=\"mp4a.40.2\"", "mp4a.40.2", 130_677),
            ],
            video: vec![stream(
                137,
                "video/mp4; codecs=\"avc1.640028\"",
                "avc1.640028",
                4_334_157,
            )],
            visitor_data: None,
            format_count: 3,
            tracking: None,
        }
    }

    #[test]
    fn audio_only_manifest_has_no_video_and_escapes_urls() {
        let mpd = manifest(&playback(), false).unwrap();
        assert!(mpd.contains(r#"contentType="audio""#));
        assert!(!mpd.contains(r#"contentType="video""#));
        assert!(mpd.contains("&amp;a=1&amp;b=2"));
        assert!(mpd.contains(r#"indexRange="723-1018""#));
        assert!(mpd.contains(r#"mediaPresentationDuration="PT213.089S""#));
    }

    #[test]
    fn video_manifest_prefers_h264() {
        let mpd = manifest(&playback(), true).unwrap();
        assert!(mpd.contains("avc1.640028"));
        assert!(mpd.contains("mp4a.40.2"));
    }

    #[test]
    fn the_preview_uses_one_low_video_and_one_audio_rendition() {
        let mpd = preview_manifest(&playback(), true).unwrap();
        assert!(mpd.contains(r#"id="140""#));
        assert!(!mpd.contains(r#"id="139""#));
    }

    #[test]
    fn no_playable_streams_is_an_error() {
        let mut playback = playback();
        playback.audio.clear();
        playback.video.clear();
        assert!(manifest(&playback, true).is_err());
    }
}
