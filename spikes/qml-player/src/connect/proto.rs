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
            state: StateOut { track: None, position: 0.0, playing: false, volume: 0.4, queue: Vec::new(), mixing: false },
        })
        .unwrap();
        assert_eq!(state["t"], "state");
        assert_eq!(state["state"]["track"], Value::Null);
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
    }
}
