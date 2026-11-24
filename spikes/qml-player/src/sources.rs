//! What is known about the streams the decks and decoders are handed: which
//! video a link belongs to (so a decoder can use the local file instead) and
//! the user agent it was resolved with. Memory only, and never printed.

use std::collections::HashMap;
use std::sync::Mutex;

struct Source {
    id: String,
    user_agent: Option<String>,
}

/// Links are few (the tracks of a session); this is a cap, not a cache policy.
const MOST: usize = 64;

static SOURCES: Mutex<Option<HashMap<String, Source>>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<HashMap<String, Source>>> {
    SOURCES.lock().unwrap_or_else(|e| e.into_inner())
}

/// `uri` is the stream of `id`, to be opened with `user_agent`.
pub fn register(uri: &str, id: &str, user_agent: Option<&str>) {
    let mut guard = lock();
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() >= MOST {
        map.clear();
    }
    map.insert(uri.to_owned(), Source { id: id.to_owned(), user_agent: user_agent.map(str::to_owned) });
}

/// The video a link was registered for.
pub fn id_of(uri: &str) -> Option<String> {
    lock().as_ref()?.get(uri).map(|source| source.id.clone())
}

/// The user agent a link was resolved with.
pub fn user_agent_for(uri: &str) -> Option<String> {
    lock().as_ref()?.get(uri)?.user_agent.clone()
}

/// A per-file option for mpv: `%length%` keeps commas in the value.
pub fn mpv_option(name: &str, value: &str) -> String {
    format!("{name}=%{}%{value}", value.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_registered_link_finds_its_video_and_agent() {
        register("https://example.invalid/a", "abcdefghijk", Some("Agent (x, y)"));
        assert_eq!(id_of("https://example.invalid/a").as_deref(), Some("abcdefghijk"));
        assert_eq!(user_agent_for("https://example.invalid/a").as_deref(), Some("Agent (x, y)"));
        assert_eq!(id_of("/some/file.opus"), None);
        assert_eq!(mpv_option("user-agent", "a,b"), "user-agent=%3%a,b");
    }
}
