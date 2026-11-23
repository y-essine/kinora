//! The system's media controls: MPRIS on Linux (media keys, `playerctl`, the
//! desktop's bar). Follows [`crate::engine::api::Snapshot`] and answers with
//! [`crate::engine::api::Command`]s, so it never touches a deck.
