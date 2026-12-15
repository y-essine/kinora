//! Kinora's own YouTube stream lookup.
//!
//! **Why this exists.** yt-dlp starts Python, loads a JavaScript runtime and
//! solves YouTube's signature challenge for every video: 5 to 10 seconds
//! before the first byte. RustyPipe solves the challenge in-process (~0.2 s)
//! but its links are throttled or refused because they lack a PO token. This
//! crate instead speaks to YouTube's InnerTube API exactly as the stock iOS
//! and Android clients do: those clients are handed direct media URLs with no
//! JavaScript challenge, no PO token and no browser.
//!
//! **Account safety.** Playback requests are deliberately anonymous. They
//! carry no cookies, so watching in Kinora cannot be tied to the user's
//! Google account and cannot get it flagged. The signed-in account is used
//! only for reading Home/Up next (see `kinora-core`), where the requests look
//! like the user's own browser.
//!
//! **What it returns.** A [`Playback`]: metadata, an HLS URL for live streams,
//! and direct audio/video streams. [`dash::manifest`] turns those into a
//! local DASH manifest (fast start, adapts upward) and
//! [`dash::audio_manifest`] into an audio-only one (the DJ).

pub mod dash;
pub mod model;
pub mod player;
pub mod profile;
pub mod visitor;

pub use model::{Attempt, Caption, Playback, Stream};
pub use player::{PlayerOptions, Youtube};
pub use profile::ProfileId;

use std::fmt;

/// A stream lookup failure, with what each client answered.
#[derive(Debug, Clone)]
pub struct Error {
    message: String,
    attempts: Vec<Attempt>,
}

impl Error {
    pub(crate) fn new(message: impl Into<String>, attempts: Vec<Attempt>) -> Self {
        Self {
            message: message.into(),
            attempts,
        }
    }

    /// What each client profile answered, in the order they were tried.
    pub fn attempts(&self) -> &[Attempt] {
        &self.attempts
    }

    /// One line per attempt, for a log message or `probe`.
    pub fn details(&self) -> String {
        self.attempts
            .iter()
            .map(|a| {
                format!(
                    "{}: {} ({:.0} ms)",
                    a.profile,
                    a.result,
                    a.elapsed.as_secs_f64() * 1000.0
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)?;
        if !self.attempts.is_empty() {
            write!(f, " [{}]", self.details())?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}
