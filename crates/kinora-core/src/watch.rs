//! YouTube as a place to watch videos: what a video page needs (its
//! description, chapters and what comes next), a search for videos, channels
//! and playlists, a channel's uploads, a playlist's videos and the account's
//! subscription feed, as plain values a frontend can list.
//!
//! All of it is read through RustyPipe. Only the subscription feed, "Watch
//! later", "Liked videos" and a personalised Up next use the account;
//! everything else is asked anonymously. Nothing here plays anything: the
//! streams come from `kstream`, without the account.
//!
//! Not tried against YouTube from Kinora's tests (they never go online): it
//! relies on RustyPipe's parsers, as [`crate::account::playlists`] does.

use std::path::PathBuf;

use pcore::Video;
use rustypipe::model::richtext::ToPlaintext;
use rustypipe::model::{ChannelItem, PlaylistItem, Thumbnail, VideoItem, YouTubeItem};
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::account::sign_in;
use crate::playlist::{LIKED_VIDEOS, WATCH_LATER};
use crate::youtube::rusty_pipe;

/// The width a card's picture is asked for: sharp on a dense screen, far
/// from the largest there is.
const CARD_WIDTH: u32 = 480;
/// How many videos of a playlist are read (it plays as a queue).
const PLAYLIST_LIMIT: usize = 200;

/// A video as a card shows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub channel_id: String,
    pub thumb: String,
    /// Length in seconds; 0 when unknown or live.
    pub seconds: f64,
    pub views: Option<u64>,
    /// When it was uploaded, as YouTube words it ("3 days ago"); may be empty.
    pub age: String,
    pub live: bool,
    /// A Short. Lists carry them marked; whether they show is the frontend's
    /// choice ("Hide Shorts"). Never set for the Home feed, which does not say.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub short: bool,
}

/// A channel as a card shows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChannelCard {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub subscribers: Option<u64>,
    pub handle: String,
}

/// A playlist as a card shows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ListCard {
    pub id: String,
    pub title: String,
    pub thumb: String,
    pub owner: String,
    pub count: Option<u64>,
}

/// What a search found.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub clips: Vec<Clip>,
    pub channels: Vec<ChannelCard>,
    pub lists: Vec<ListCard>,
    /// What was searched for instead, or nothing.
    pub corrected: String,
}

/// A named point of a video.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub name: String,
    /// Seconds from the start.
    pub start: f64,
}

/// What a video's page shows around the picture.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Details {
    pub clip: Clip,
    pub description: String,
    pub likes: Option<u32>,
    /// The uploader's chapters, as YouTube lists them; empty when the video
    /// has none (a frontend may then read them from the description, see
    /// [`chapters_in`]).
    pub chapters: Vec<Chapter>,
    pub channel: ChannelCard,
    /// What YouTube would play next.
    pub next: Vec<Clip>,
}

/// A channel's page: who it is and its latest uploads.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChannelPage {
    pub channel: ChannelCard,
    pub banner: String,
    pub about: String,
    pub clips: Vec<Clip>,
}

/// A playlist and its videos, in order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ListPage {
    pub list: ListCard,
    pub clips: Vec<Clip>,
}

/// The smallest picture at least `width` wide, else the largest there is.
fn picture(thumbnails: &[Thumbnail], width: u32) -> String {
    thumbnails
        .iter()
        .filter(|t| t.width >= width)
        .min_by_key(|t| t.width)
        .or_else(|| thumbnails.iter().max_by_key(|t| t.width))
        .map(|t| t.url.clone())
        .unwrap_or_default()
}

/// How long ago `then` (Unix seconds) was, in YouTube's words.
pub fn age(then: i64, now: i64) -> String {
    let seconds = now - then;
    if then <= 0 || seconds < 0 {
        return String::new();
    }
    let said = |count: i64, unit: &str| format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" });
    match seconds {
        s if s < 60 => "just now".to_owned(),
        s if s < 3600 => said(s / 60, "minute"),
        s if s < 86_400 => said(s / 3600, "hour"),
        s if s < 7 * 86_400 => said(s / 86_400, "day"),
        s if s < 30 * 86_400 => said(s / (7 * 86_400), "week"),
        s if s < 365 * 86_400 => said(s / (30 * 86_400), "month"),
        s => said(s / (365 * 86_400), "year"),
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Clip {
    fn from_item(item: &VideoItem) -> Self {
        let (channel, channel_id) = item.channel.as_ref().map(|c| (c.name.clone(), c.id.clone())).unwrap_or_default();
        Self {
            id: item.id.clone(),
            title: item.name.clone(),
            channel,
            channel_id,
            thumb: picture(&item.thumbnail, CARD_WIDTH),
            seconds: item.duration.map_or(0.0, f64::from),
            views: item.view_count,
            age: item
                .publish_date_txt
                .clone()
                .or_else(|| item.publish_date.map(|d| age(d.unix_timestamp(), now())))
                .unwrap_or_default(),
            live: item.is_live,
            short: item.is_short,
        }
    }

    /// A video of the Home feed or of Up next.
    pub fn from_video(video: &Video) -> Self {
        Self {
            id: video.id.id.clone(),
            title: video.title.clone(),
            channel: video.uploader.name.trim().to_owned(),
            channel_id: video.uploader.id.id.clone(),
            thumb: video.thumbnail.as_ref().map(ToString::to_string).unwrap_or_default(),
            seconds: video.duration.map_or(0.0, |d| d.num_seconds().max(0) as f64),
            views: video.views,
            age: age(video.uploaded.timestamp(), now()),
            live: video.is_live == Some(true),
            short: false,
        }
    }
}

/// What a list shows: nothing that is only announced. Shorts stay, marked.
fn clips<'a>(items: impl IntoIterator<Item = &'a VideoItem>) -> Vec<Clip> {
    items.into_iter().filter(|v| !v.is_upcoming).map(Clip::from_item).collect()
}

impl ChannelCard {
    fn from_item(item: &ChannelItem) -> Self {
        Self {
            id: item.id.clone(),
            name: item.name.clone(),
            avatar: picture(&item.avatar, 88),
            subscribers: item.subscriber_count,
            handle: item.handle.clone().unwrap_or_default(),
        }
    }
}

impl ListCard {
    fn from_item(item: &PlaylistItem) -> Self {
        Self {
            id: item.id.clone(),
            title: item.name.clone(),
            thumb: picture(&item.thumbnail, CARD_WIDTH),
            owner: item.channel.as_ref().map(|c| c.name.clone()).unwrap_or_default(),
            count: item.video_count,
        }
    }
}

/// Videos, channels and playlists for `query`, anonymously: one request.
pub async fn search(storage_dir: PathBuf, query: &str) -> Result<Found, Error> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Found::default());
    }
    let rp = rusty_pipe(storage_dir).await?;
    let result = rp.query().unauthenticated().search::<YouTubeItem, _>(query).await?;
    let mut found = Found { corrected: result.corrected_query.unwrap_or_default(), ..Found::default() };
    for item in &result.items.items {
        match item {
            YouTubeItem::Video(video) if !video.is_upcoming => found.clips.push(Clip::from_item(video)),
            YouTubeItem::Video(_) => {}
            YouTubeItem::Channel(channel) => found.channels.push(ChannelCard::from_item(channel)),
            YouTubeItem::Playlist(list) => found.lists.push(ListCard::from_item(list)),
        }
    }
    Ok(found)
}

/// A video's page: one request. With `cookies` it is asked signed in, so Up
/// next is the account's; when signing in fails it is asked anonymously.
pub async fn details(storage_dir: PathBuf, cookies: Option<PathBuf>, video_id: &str) -> Result<Details, Error> {
    let rp = rusty_pipe(storage_dir).await?;
    let mut signed_in = false;
    if let Some(path) = cookies {
        match sign_in(&rp, &path).await {
            Ok(()) => signed_in = true,
            Err(e) => log::warn!("Watch: signing in failed, asking anonymously: {e}"),
        }
    }
    let query = if signed_in { rp.query().authenticated() } else { rp.query().unauthenticated() };
    let details = query.video_details(video_id).await?;
    let channel = ChannelCard {
        id: details.channel.id.clone(),
        name: details.channel.name.clone(),
        avatar: picture(&details.channel.avatar, 88),
        subscribers: details.channel.subscriber_count,
        handle: String::new(),
    };
    Ok(Details {
        clip: Clip {
            id: details.id.clone(),
            title: details.name.clone(),
            channel: channel.name.clone(),
            channel_id: channel.id.clone(),
            thumb: String::new(),
            seconds: 0.0,
            views: Some(details.view_count),
            age: details.publish_date_txt.clone().unwrap_or_default(),
            live: details.is_live,
            short: false,
        },
        description: details.description.to_plaintext(),
        likes: details.like_count,
        chapters: details.chapters.iter().map(|c| Chapter { name: c.name.clone(), start: f64::from(c.position) }).collect(),
        channel,
        next: clips(details.recommended.items.iter().filter(|v| v.id != video_id)),
    })
}

/// A channel and its latest uploads, anonymously: one request.
pub async fn channel(storage_dir: PathBuf, channel_id: &str) -> Result<ChannelPage, Error> {
    let rp = rusty_pipe(storage_dir).await?;
    let channel = rp.query().unauthenticated().channel_videos(channel_id).await?;
    let card = ChannelCard {
        id: channel.id.clone(),
        name: channel.name.clone(),
        avatar: picture(&channel.avatar, 160),
        subscribers: channel.subscriber_count,
        handle: channel.handle.clone().unwrap_or_default(),
    };
    let mut clips = clips(&channel.content.items);
    // (A channel's own list leaves the channel out of each video.)
    for clip in &mut clips {
        if clip.channel.is_empty() {
            clip.channel = card.name.clone();
            clip.channel_id = card.id.clone();
        }
    }
    Ok(ChannelPage { banner: picture(&channel.banner, 1280), about: channel.description.clone(), channel: card, clips })
}

/// A playlist's videos, [`PLAYLIST_LIMIT`] at most. "Watch later" and "Liked
/// videos" are the account's and need `cookies`; any other playlist is asked
/// signed in when there are cookies (a private one then plays too), and
/// anonymously otherwise.
pub async fn playlist(storage_dir: PathBuf, cookies: Option<PathBuf>, playlist_id: &str) -> Result<ListPage, Error> {
    let rp = rusty_pipe(storage_dir).await?;
    let personal = matches!(playlist_id, WATCH_LATER | LIKED_VIDEOS);
    let mut signed_in = false;
    if let Some(path) = cookies {
        match sign_in(&rp, &path).await {
            Ok(()) => signed_in = true,
            Err(e) if personal => return Err(format!("Signing in to YouTube failed: {e}").into()),
            Err(e) => log::warn!("Watch: signing in failed, asking anonymously: {e}"),
        }
    }
    if personal && !signed_in {
        return Err("No YouTube account is set up.".into());
    }
    let query = if signed_in { rp.query().authenticated() } else { rp.query().unauthenticated() };
    let mut list = query.playlist(playlist_id).await?;
    list.videos.extend_limit(&query, PLAYLIST_LIMIT).await?;
    Ok(ListPage {
        list: ListCard {
            id: list.id.clone(),
            title: list.name.clone(),
            thumb: picture(&list.thumbnail, CARD_WIDTH),
            owner: list.channel.as_ref().map(|c| c.name.clone()).unwrap_or_default(),
            count: Some(list.video_count),
        },
        clips: clips(list.videos.items.iter().take(PLAYLIST_LIMIT)),
    })
}

/// The latest uploads of the channels the account follows: one request.
pub async fn subscription_feed(storage_dir: PathBuf, cookies: PathBuf) -> Result<Vec<Clip>, Error> {
    let rp = rusty_pipe(storage_dir).await?;
    sign_in(&rp, &cookies).await.map_err(|e| format!("Signing in to YouTube failed: {e}"))?;
    let feed = rp.query().authenticated().subscription_feed().await?;
    Ok(clips(&feed.items))
}

/// The chapters a description lists: lines that start (or end) with a time
/// (`0:00 Intro`, `[12:30] Demo`, `1:02:03 - The end`). They count only when
/// there are at least three, the first is at 0:00 and they go upward, as
/// YouTube itself asks of uploaders.
pub fn chapters_in(description: &str) -> Vec<Chapter> {
    let mut found: Vec<Chapter> = Vec::new();
    for line in description.lines() {
        let line = line.trim();
        let tidy = |name: &str| name.trim_matches(|c: char| c.is_whitespace() || "-–—:|·•".contains(c)).to_owned();
        let first = line.split_whitespace().next().unwrap_or("");
        let last = line.split_whitespace().last().unwrap_or("");
        let chapter = if let Some(start) = timestamp(first) {
            Some(Chapter { name: tidy(&line[first.len()..]), start })
        } else {
            timestamp(last).map(|start| Chapter { name: tidy(&line[..line.len() - last.len()]), start })
        };
        if let Some(chapter) = chapter.filter(|c| !c.name.is_empty()) {
            found.push(chapter);
        }
    }
    let upward = found.windows(2).all(|pair| pair[0].start < pair[1].start);
    if found.len() >= 3 && found[0].start == 0.0 && upward { found } else { Vec::new() }
}

/// The seconds a word like `1:02:03`, `12:30` or `[0:00]` stands for.
pub fn timestamp(word: &str) -> Option<f64> {
    let word = word.trim_matches(|c: char| "()[]-–—,.".contains(c));
    let parts: Vec<&str> = word.split(':').collect();
    let digits = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    // Minutes and seconds have two digits once something stands before them.
    if !(2..=3).contains(&parts.len()) || !parts.iter().all(digits) || parts[0].len() > 3 || parts[1..].iter().any(|p| p.len() != 2) {
        return None;
    }
    let mut seconds = 0u64;
    for (index, part) in parts.iter().enumerate() {
        let value: u64 = part.parse().ok()?;
        if index > 0 && value >= 60 {
            return None;
        }
        seconds = seconds * 60 + value;
    }
    Some(seconds as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_as_youtube_writes_them() {
        assert_eq!(timestamp("0:00"), Some(0.0));
        assert_eq!(timestamp("12:30"), Some(750.0));
        assert_eq!(timestamp("1:02:03"), Some(3723.0));
        assert_eq!(timestamp("[4:05]"), Some(245.0));
        assert_eq!(timestamp("(10:00)"), Some(600.0));
        assert_eq!(timestamp("100:00:00"), Some(360_000.0));
        for not in ["", "12", "1:2", "1:75", "a:10", "12:30pm", "1:2:3:4", "16:9:1", "::"] {
            assert_eq!(timestamp(not), None, "{not}");
        }
    }

    #[test]
    fn chapters_are_read_from_a_description() {
        let description = "A talk about tea.\n\n0:00 Intro\n1:30 - Water\n[4:05] Leaves\n12:00 Steeping (the long part)\n1:02:03 Questions\n\nMusic: nobody";
        let chapters = chapters_in(description);
        let names: Vec<&str> = chapters.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Intro", "Water", "Leaves", "Steeping (the long part)", "Questions"]);
        assert_eq!(chapters[1].start, 90.0);
        assert_eq!(chapters[4].start, 3723.0);
        // The time after the name.
        let trailing = chapters_in("Intro 0:00\nMiddle 2:00\nEnd 5:10");
        assert_eq!(trailing.len(), 3);
        assert_eq!((trailing[2].name.as_str(), trailing[2].start), ("End", 310.0));
    }

    #[test]
    fn a_few_times_in_a_text_are_not_chapters() {
        // Fewer than three, not from the start, or not going upward.
        assert!(chapters_in("0:00 Intro\n1:00 The rest").is_empty());
        assert!(chapters_in("0:30 Intro\n1:00 Middle\n2:00 End").is_empty());
        assert!(chapters_in("0:00 Intro\n3:00 Middle\n2:00 End").is_empty());
        assert!(chapters_in("See you at 10:30 tomorrow").is_empty());
    }

    #[test]
    fn ages_are_worded_like_youtube() {
        let now = 1_800_000_000;
        assert_eq!(age(now - 30, now), "just now");
        assert_eq!(age(now - 60, now), "1 minute ago");
        assert_eq!(age(now - 3 * 3600, now), "3 hours ago");
        assert_eq!(age(now - 86_400, now), "1 day ago");
        assert_eq!(age(now - 15 * 86_400, now), "2 weeks ago");
        assert_eq!(age(now - 70 * 86_400, now), "2 months ago");
        assert_eq!(age(now - 800 * 86_400, now), "2 years ago");
        // Unknown (the feed says 1970) or in the future: nothing.
        assert_eq!(age(0, now), "");
        assert_eq!(age(now + 50, now), "");
    }

    #[test]
    fn the_card_picture_is_the_smallest_that_is_wide_enough() {
        let of = |width: u32| -> Thumbnail {
            serde_json::from_value(serde_json::json!({ "url": format!("https://i.ytimg.com/{width}.jpg"), "width": width, "height": width * 9 / 16 })).unwrap()
        };
        let all = [of(168), of(336), of(720), of(1280)];
        assert!(picture(&all, 480).ends_with("/720.jpg"));
        assert!(picture(&all[..2], 480).ends_with("/336.jpg"));
        assert_eq!(picture(&[], 480), "");
    }
}
