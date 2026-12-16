//! What goes over the account's socket for Kinora Connect, as the server's
//! `docs/connect.md` has it. Reading is forgiving (a missing or `null` field
//! is its default, a device that makes no sense is left out), so a newer
//! server or another kind of client never breaks the list.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(from: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(from)?.unwrap_or_default())
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    #[serde(default, deserialize_with = "or_default")]
    pub title: String,
    #[serde(default, deserialize_with = "or_default")]
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    /// Seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
}

/// Reads what it can: something that makes no sense is `None`, not an error
/// (the device stays on the list).
fn if_sound<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(from)?).ok())
}

/// The video a device has open in Watch mode: it sits beside `track`, which
/// is `null` meanwhile, so another device can offer to go on with it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Video {
    pub id: String,
    #[serde(default, deserialize_with = "or_default")]
    pub title: String,
    #[serde(default, deserialize_with = "or_default")]
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    /// Seconds, true at `at`.
    #[serde(default, deserialize_with = "or_default")]
    pub position: f64,
    #[serde(default, deserialize_with = "or_default")]
    pub duration: f64,
    #[serde(default, deserialize_with = "or_default")]
    pub paused: bool,
    /// The server's clock (ms) when the position was true: it stamps it on
    /// receipt, as it does the state's, so it is never sent.
    #[serde(default, deserialize_with = "or_default", skip_serializing)]
    pub at: f64,
}

/// What a device plays, as others see it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct DeviceState {
    #[serde(default)]
    pub track: Option<Track>,
    /// Seconds, true at `at`.
    #[serde(default, deserialize_with = "or_default")]
    pub position: f64,
    #[serde(default, deserialize_with = "or_default")]
    pub playing: bool,
    /// The server's clock (ms) when the position was true.
    #[serde(default, deserialize_with = "or_default")]
    pub at: f64,
    /// `0.0..=1.0`, as a volume slider shows it.
    #[serde(default)]
    pub volume: Option<f64>,
    #[serde(default, deserialize_with = "or_default")]
    pub queue: Vec<Track>,
    #[serde(default, deserialize_with = "or_default")]
    pub mixing: bool,
    #[serde(default, deserialize_with = "if_sound")]
    pub video: Option<Video>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Device {
    pub id: String,
    #[serde(default, deserialize_with = "or_default")]
    pub name: String,
    #[serde(default, deserialize_with = "or_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "or_default")]
    pub app: String,
    /// False for a device that can only control.
    #[serde(default, deserialize_with = "or_default")]
    pub play: bool,
    /// False only for the device that played last and is gone.
    #[serde(default, deserialize_with = "or_default")]
    pub online: bool,
    #[serde(default)]
    pub state: Option<DeviceState>,
    #[serde(default, deserialize_with = "or_default")]
    pub since: f64,
}

/// The devices of a `devices` event or of `GET /v1/me/devices`; one that
/// cannot be read is left out.
pub fn devices_of(list: &Value) -> Vec<Device> {
    list.as_array()
        .map(|list| list.iter().filter_map(|one| serde_json::from_value(one.clone()).ok()).collect())
        .unwrap_or_default()
}

/// What one device asks of another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "c", rename_all = "camelCase")]
pub enum Cmd {
    Play,
    Pause,
    Seek {
        to: f64,
    },
    Next,
    Previous,
    /// `0.0..=1.0`.
    Volume {
        v: f64,
    },
    /// Adds to the end of Up next.
    Queue {
        track: Track,
    },
    /// Mixes into it now.
    PlayNow {
        track: Track,
    },
    /// Takes playback over: this song, from there, then these.
    Load {
        track: Track,
        #[serde(default, deserialize_with = "or_default")]
        position: f64,
        #[serde(default = "yes")]
        playing: bool,
        #[serde(default, deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
        queue: Vec<Track>,
    },
    /// Pause and let go (to the old device after a transfer).
    Stop,
}

fn yes() -> bool {
    true
}

/// This device's own state, as it tells the server (which stamps `at`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StateOut {
    pub track: Option<Track>,
    pub position: f64,
    pub playing: bool,
    pub volume: f64,
    pub queue: Vec<Track>,
    pub mixing: bool,
    /// The video open in Watch mode; left out when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<Video>,
}

/// Client to server.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Out {
    State {
        state: StateOut,
    },
    Command {
        to: String,
        id: String,
        cmd: Cmd,
    },
    Ack {
        id: String,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
}

/// Who this install is, in the socket's hello.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hello {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub app: &'static str,
    pub play: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn commands_read_and_write_as_the_server_has_them() {
        let load: Cmd = serde_json::from_value(json!({"c":"load","track":{"id":"abc","title":"T","artist":"A"},"position":12.5,"playing":true})).unwrap();
        assert_eq!(
            load,
            Cmd::Load { track: Track { id: "abc".into(), title: "T".into(), artist: "A".into(), ..Track::default() }, position: 12.5, playing: true, queue: Vec::new() }
        );
        assert_eq!(serde_json::to_value(Cmd::PlayNow { track: Track { id: "x".into(), ..Track::default() } }).unwrap()["c"], "playNow");
        assert_eq!(serde_json::to_value(Cmd::Seek { to: 3.0 }).unwrap(), json!({"c":"seek","to":3.0}));
        assert_eq!(serde_json::to_value(Cmd::Stop).unwrap(), json!({"c":"stop"}));
        assert!(serde_json::from_value::<Cmd>(json!({"c":"dance"})).is_err());
        // A load without `playing` plays (as the pretend device sends it).
        let bare: Cmd = serde_json::from_value(json!({"c":"load","track":{"id":"abc"}})).unwrap();
        assert!(matches!(bare, Cmd::Load { playing: true, .. }));
    }

    #[test]
    fn what_goes_out_is_tagged() {
        let ack = serde_json::to_value(Out::Ack { id: "1".into(), ok: true, error: None }).unwrap();
        assert_eq!(ack, json!({"t":"ack","id":"1","ok":true}));
        let state = serde_json::to_value(Out::State {
            state: StateOut { track: None, position: 0.0, playing: false, volume: 0.4, queue: Vec::new(), mixing: false, video: None },
        })
        .unwrap();
        assert_eq!(state["t"], "state");
        assert_eq!(state["state"]["track"], Value::Null);
        // Without a video nothing of one goes out: the music's report is what it was.
        assert!(state["state"].get("video").is_none());
        let video = Video { id: "vid".into(), title: "T".into(), channel: "C".into(), thumb: None, position: 61.5, duration: 600.0, paused: true, at: 1700.0 };
        let watching = serde_json::to_value(StateOut { track: None, position: 0.0, playing: false, volume: 0.4, queue: Vec::new(), mixing: false, video: Some(video) }).unwrap();
        assert_eq!(watching["video"], json!({"id":"vid","title":"T","channel":"C","position":61.5,"duration":600.0,"paused":true}));
        assert_eq!(watching["track"], Value::Null);
    }

    #[test]
    fn devices_are_read_forgivingly() {
        let list = json!([
            {"id":"a","name":"Phone","kind":"phone","app":"kinora","play":true,"online":true,"since":5,
             "state":{"track":{"id":"v","title":null,"artist":"X","cover":null},"position":3,"playing":true,"at":1000,"queue":null}},
            {"name":"no id"},
            {"id":"b","state":null}
        ]);
        let devices = devices_of(&list);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].state.as_ref().unwrap().track.as_ref().unwrap().title, "");
        assert_eq!(devices[0].state.as_ref().unwrap().at, 1000.0);
        assert!(devices[1].state.is_none() && !devices[1].online);
        assert!(devices[0].state.as_ref().unwrap().video.is_none());
        // A video beside a null track; one that makes no sense costs only itself.
        let watching = devices_of(&json!([
            {"id":"a","online":true,"state":{"track":null,"position":0,"playing":false,"at":5,
             "video":{"id":"v1","title":"A video","channel":null,"thumb":"https://i/x.jpg","position":42.5,"duration":600,"paused":false,"at":1000}}},
            {"id":"b","online":true,"state":{"track":null,"video":{"title":"no id"}}},
            {"id":"c","online":true,"state":{"track":null,"video":"what"}}
        ]));
        assert_eq!(watching.len(), 3);
        let video = watching[0].state.as_ref().unwrap().video.clone().unwrap();
        assert_eq!((video.id.as_str(), video.channel.as_str(), video.position, video.paused, video.at), ("v1", "", 42.5, false, 1000.0));
        assert!(watching[1].state.as_ref().unwrap().video.is_none() && watching[2].state.as_ref().unwrap().video.is_none());
    }
}
