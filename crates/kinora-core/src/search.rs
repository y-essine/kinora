//! Searching for music: songs first, then what holds songs.
//!
//! YouTube Music answers with songs as it knows them (artists, album, a
//! square cover, a length), so that is asked first. Regular YouTube is the
//! fallback when YouTube Music gives nothing: its videos become tracks with
//! the channel standing in for the artist.
//!
//! It comes in two parts, so that typing stays cheap: [`search`] for the
//! tracks (one request), and [`lists`] for the albums and playlists (two
//! more), which a frontend asks for once the tracks are on screen.
//!
//! A search is anonymous: it needs no account and tells YouTube nothing about
//! one. Every result plays through the DJ: a [`Track`] as a seed
//! ([`crate::dj::DjSeed::Video`]) or as a queued track, a [`PlaylistCard`] with
//! [`PlaylistCard::dj_seed`], an [`AlbumCard`] after [`album_playlist`] found
//! the playlist it plays as.

use std::path::PathBuf;
use std::time::Duration;

use rustypipe::model::{AlbumItem, AlbumType, MusicPlaylistItem, Thumbnail, TrackItem, TrackType, VideoItem};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::Error;
use crate::dj::{Album, Artist, Track, TrackKind};
use crate::playlist::{PlaylistCard, PlaylistKind, normalize_id};
use crate::youtube::rusty_pipe;

/// The side, in pixels, covers are asked for: sharp on a large now-playing
/// picture, still a small download.
pub const COVER_SIDE: u32 = 544;

/// Where a page of results came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SearchSource {
    /// YouTube Music: songs with artists, albums and covers.
    #[default]
    Music,
    /// Regular YouTube videos (the fallback).
    YouTube,
}

/// An album as a search lists it. Its id is YouTube Music's browse id
/// (`MPREb_…`), which nothing plays: ask [`album_playlist`] for the playlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumCard {
    pub id: String,
    pub title: String,
    /// "Daft Punk", "Daft Punk & Pharrell Williams", or "Various artists".
    pub artists: String,
    pub year: Option<u16>,
    /// "Album", "EP" or "Single".
    pub kind: String,
    pub thumbnail: Option<Url>,
}

/// What a search found: tracks from [`search`], albums and playlists from
/// [`lists`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SearchPage {
    /// Songs first, then music videos, without repeats.
    pub tracks: Vec<Track>,
    pub albums: Vec<AlbumCard>,
    pub playlists: Vec<PlaylistCard>,
    /// What YouTube searched for instead, when it took the query for a typo.
    pub corrected: Option<String>,
    pub source: SearchSource,
}

impl SearchPage {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.albums.is_empty() && self.playlists.is_empty()
    }
}

/// The tracks for `query`: YouTube Music's songs and music videos, one
/// request; regular YouTube's videos, one more, only when that found none.
///
/// Fails when nothing could be asked; an answer without results is an empty
/// page, not an error.
pub async fn search(storage_dir: PathBuf, query: &str) -> Result<SearchPage, Error> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(SearchPage::default());
    }
    let rp = rusty_pipe(storage_dir).await?;
    let ask = rp.query().unauthenticated();

    let mut page = SearchPage::default();
    let mut failure = None;
    match ask.music_search_tracks(query).await {
        Ok(found) => {
            page.corrected = found.corrected_query;
            page.tracks.extend(found.items.items.iter().filter_map(track));
        }
        Err(e) => failure = Some(e),
    }
    tidy(&mut page);
    if !page.tracks.is_empty() {
        return Ok(page);
    }

    match ask.search::<VideoItem, _>(query).await {
        Ok(found) => {
            page.tracks = found.items.items.iter().filter_map(video).collect();
            page.corrected = page.corrected.or(found.corrected_query);
            page.source = SearchSource::YouTube;
            tidy(&mut page);
            Ok(page)
        }
        // YouTube Music answered and had nothing: that is the answer.
        Err(_) if failure.is_none() => Ok(page),
        Err(e) => Err(e.into()),
    }
}

/// The albums and playlists for `query` (YouTube Music's own playlists, not
/// everyone's): two requests at the same time. One of them failing leaves
/// the other's results; both failing is an error.
pub async fn lists(storage_dir: PathBuf, query: &str) -> Result<SearchPage, Error> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(SearchPage::default());
    }
    let rp = rusty_pipe(storage_dir).await?;
    let ask = rp.query().unauthenticated();
    let (albums, playlists) = futures::join!(ask.music_search_albums(query), ask.music_search_playlists(query, false));

    let mut page = SearchPage::default();
    let mut failure = None;
    match albums {
        Ok(found) => page.albums.extend(found.items.items.iter().filter_map(album)),
        Err(e) => failure = Some(e),
    }
    match playlists {
        Ok(found) => page.playlists.extend(found.items.items.iter().filter_map(playlist)),
        Err(e) => failure = failure.or(Some(e)),
    }
    tidy(&mut page);
    match failure {
        Some(e) if page.is_empty() => Err(e.into()),
        _ => Ok(page),
    }
}

/// The playlist an album plays as (`OLAK5uy_…`), from its browse id. One request.
pub async fn album_playlist(storage_dir: PathBuf, album_id: &str) -> Result<String, Error> {
    let rp = rusty_pipe(storage_dir).await?;
    let album = rp.query().unauthenticated().music_album(album_id).await?;
    album
        .playlist_id
        .as_deref()
        .and_then(normalize_id)
        .ok_or_else(|| "YouTube Music does not say how to play this album.".into())
}

/// Songs before videos, each track once, each list once.
fn tidy(page: &mut SearchPage) {
    let mut seen = std::collections::HashSet::new();
    page.tracks.retain(|t| seen.insert(t.id.clone()));
    page.tracks.sort_by_key(|t| t.kind != TrackKind::Song);
    let mut seen = std::collections::HashSet::new();
    page.albums.retain(|a| seen.insert(a.id.clone()));
    let mut seen = std::collections::HashSet::new();
    page.playlists.retain(|p| seen.insert(p.id.clone()));
}

fn track(item: &TrackItem) -> Option<Track> {
    if item.unavailable || item.id.len() != 11 || item.name.trim().is_empty() {
        return None;
    }
    let kind = match item.track_type {
        TrackType::Track => TrackKind::Song,
        TrackType::Video => TrackKind::MusicVideo,
        // Podcast episodes are not music.
        _ => return None,
    };
    Some(Track {
        id: item.id.clone(),
        title: item.name.trim().to_owned(),
        artists: item
            .artists
            .iter()
            .filter(|a| !a.name.trim().is_empty())
            .map(|a| Artist {
                name: a.name.trim().to_owned(),
                channel_id: a.id.clone(),
            })
            .collect(),
        album: item.album.as_ref().map(|a| Album {
            name: a.name.clone(),
            id: Some(a.id.clone()).filter(|id| !id.is_empty()),
        }),
        duration: item.duration.map(|s| Duration::from_secs(s.into())),
        thumbnail: cover(&item.cover),
        year: None,
        kind,
    })
}

fn video(item: &VideoItem) -> Option<Track> {
    if item.is_short || item.is_upcoming || item.is_live || item.id.len() != 11 {
        return None;
    }
    // A song is minutes long; hour-long uploads are sets and compilations,
    // which are fine, but a stream without a length is not playable as one.
    let seconds = item.duration?;
    let artist = item.channel.as_ref().map(|c| {
        let name = c.name.trim();
        let name = name.strip_suffix(" - Topic").unwrap_or(name);
        Artist {
            name: name.strip_suffix("VEVO").unwrap_or(name).trim().to_owned(),
            channel_id: Some(c.id.clone()).filter(|id| !id.is_empty()),
        }
    });
    Some(Track {
        id: item.id.clone(),
        title: item.name.trim().to_owned(),
        artists: artist.into_iter().filter(|a| !a.name.is_empty()).collect(),
        album: None,
        duration: Some(Duration::from_secs(seconds.into())),
        thumbnail: cover(&item.thumbnail),
        year: None,
        kind: TrackKind::Video,
    })
}

fn album(item: &AlbumItem) -> Option<AlbumCard> {
    if item.id.is_empty() || item.name.trim().is_empty() {
        return None;
    }
    let names: Vec<&str> = item.artists.iter().map(|a| a.name.trim()).filter(|n| !n.is_empty()).collect();
    let artists = match names.as_slice() {
        [] if item.by_va => "Various artists".to_owned(),
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} & {last}", rest.join(", ")),
    };
    let kind = match item.album_type {
        AlbumType::Ep => "EP",
        AlbumType::Single => "Single",
        _ => "Album",
    };
    Some(AlbumCard {
        id: item.id.clone(),
        title: item.name.trim().to_owned(),
        artists,
        year: item.year,
        kind: kind.to_owned(),
        thumbnail: cover(&item.cover),
    })
}

fn playlist(item: &MusicPlaylistItem) -> Option<PlaylistCard> {
    if item.is_podcast || item.name.trim().is_empty() {
        return None;
    }
    let id = normalize_id(&item.id)?;
    Some(PlaylistCard {
        kind: PlaylistKind::of(&id),
        title: item.name.trim().to_owned(),
        thumbnail: cover(&item.thumbnail),
        owner: item
            .channel
            .as_ref()
            .map(|c| c.name.clone())
            .or_else(|| item.from_ytm.then(|| "YouTube Music".to_owned())),
        owner_id: item.channel.as_ref().map(|c| c.id.clone()),
        video_count: item.track_count.and_then(|n| u32::try_from(n).ok()),
        first_video_id: None,
        id,
    })
}

/// The largest picture, at [`COVER_SIDE`] when its address says its size.
fn cover(thumbnails: &[Thumbnail]) -> Option<Url> {
    let best = thumbnails.iter().max_by_key(|t| t.width)?;
    Url::parse(&cover_at(&best.url, COVER_SIDE)).ok()
}

/// The same picture at another size. YouTube Music's covers carry their size
/// in the address (`…=w120-h120-l90-rj`); any other address comes back as it
/// is. A list asks for small ones, the player for a large one.
pub fn cover_at(url: &str, side: u32) -> String {
    let Some(at) = url.rfind("=w") else {
        return url.to_owned();
    };
    let (head, tail) = (&url[..at], &url[at + 2..]);
    let Some((width, rest)) = tail.split_once("-h") else {
        return url.to_owned();
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let (height, options) = rest.split_at(digits);
    match (width.parse::<u32>(), height.parse::<u32>()) {
        (Ok(w), Ok(h)) if w > 0 && h > 0 => {
            // A wide picture stays wide.
            let wide = side * w / h;
            format!("{head}=w{wide}-h{side}{options}")
        }
        _ => url.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn track_item(id: &str, kind: &str) -> TrackItem {
        serde_json::from_value(json!({
            "id": id,
            "name": " Get Lucky ",
            "duration": 249,
            "cover": [
                {"url": "https://lh3.googleusercontent.com/abc=w60-h60-l90-rj", "width": 60, "height": 60},
                {"url": "https://lh3.googleusercontent.com/abc=w120-h120-l90-rj", "width": 120, "height": 120}
            ],
            "artists": [{"id": "UCdaft", "name": "Daft Punk"}, {"id": null, "name": "Pharrell Williams"}],
            "artist_id": "UCdaft",
            "album": {"id": "MPREb_x", "name": "Random Access Memories"},
            "view_count": null,
            "track_type": kind,
            "track_nr": null,
            "by_va": false,
            "unavailable": false
        }))
        .expect("a track item")
    }

    #[test]
    fn a_song_keeps_what_youtube_music_says() {
        let song = track(&track_item("abcdefghijk", "track")).expect("a track");
        assert_eq!(song.title, "Get Lucky");
        assert_eq!(song.artists_line(), "Daft Punk & Pharrell Williams");
        assert_eq!(song.artists[0].channel_id.as_deref(), Some("UCdaft"));
        assert_eq!(song.album.as_ref().map(|a| a.name.as_str()), Some("Random Access Memories"));
        assert_eq!(song.duration, Some(Duration::from_secs(249)));
        assert_eq!(song.kind, TrackKind::Song);
        assert_eq!(
            song.thumbnail.as_ref().map(Url::as_str),
            Some("https://lh3.googleusercontent.com/abc=w544-h544-l90-rj")
        );
        assert_eq!(track(&track_item("abcdefghijk", "video")).unwrap().kind, TrackKind::MusicVideo);
    }

    #[test]
    fn episodes_and_broken_items_are_left_out() {
        assert!(track(&track_item("abcdefghijk", "episode")).is_none());
        assert!(track(&track_item("short", "track")).is_none());
        let mut gone = track_item("abcdefghijk", "track");
        gone.unavailable = true;
        assert!(track(&gone).is_none());
    }

    #[test]
    fn covers_are_resized_by_their_address() {
        assert_eq!(cover_at("https://x/y=w120-h120-l90-rj", 544), "https://x/y=w544-h544-l90-rj");
        assert_eq!(cover_at("https://x/y=w400-h225-l90-rj", 90), "https://x/y=w160-h90-l90-rj");
        assert_eq!(cover_at("https://x/y=w60-h60", 96), "https://x/y=w96-h96");
        let plain = "https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg?sqp=-oaymwE=";
        assert_eq!(cover_at(plain, 544), plain);
        assert_eq!(cover_at("https://x/y=wide-hat", 544), "https://x/y=wide-hat");
    }

    #[test]
    fn a_page_lists_songs_first_and_everything_once() {
        let mut page = SearchPage {
            tracks: vec![
                track(&track_item("vvvvvvvvvvv", "video")).unwrap(),
                track(&track_item("sssssssssss", "track")).unwrap(),
                track(&track_item("vvvvvvvvvvv", "video")).unwrap(),
                track(&track_item("ttttttttttt", "track")).unwrap(),
            ],
            ..SearchPage::default()
        };
        tidy(&mut page);
        let ids: Vec<&str> = page.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["sssssssssss", "ttttttttttt", "vvvvvvvvvvv"]);
        assert!(!page.is_empty());
        assert!(SearchPage::default().is_empty());
    }

    #[test]
    fn albums_and_playlists_become_cards() {
        let item: AlbumItem = serde_json::from_value(json!({
            "id": "MPREb_x",
            "name": "Discovery",
            "cover": [{"url": "https://lh3.googleusercontent.com/d=w226-h226-l90-rj", "width": 226, "height": 226}],
            "artists": [],
            "artist_id": null,
            "album_type": "ep",
            "year": 2001,
            "by_va": true
        }))
        .unwrap();
        let card = album(&item).unwrap();
        assert_eq!((card.kind.as_str(), card.artists.as_str(), card.year), ("EP", "Various artists", Some(2001)));

        let item: MusicPlaylistItem = serde_json::from_value(json!({
            "id": "VLRDCLAK5uy_abc",
            "name": "Electronic Essentials",
            "thumbnail": [],
            "channel": null,
            "track_count": 80,
            "from_ytm": true,
            "is_podcast": false
        }))
        .unwrap();
        let card = playlist(&item).unwrap();
        assert_eq!(card.id, "RDCLAK5uy_abc");
        assert_eq!(card.kind, PlaylistKind::Playlist);
        assert_eq!(card.owner.as_deref(), Some("YouTube Music"));
        assert_eq!(card.video_count, Some(80));
    }
}
