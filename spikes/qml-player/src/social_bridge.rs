//! What QML sees of Kinora's server beyond the devices (`KinoraApi`): the
//! calls of the social side (profiles, follows, messages: the contract is
//! `spikes/backend/docs/social.md` on the iOS branch) and what the account's
//! socket pushes about them.
//!
//! Every call goes through the account's one HTTP client
//! ([`crate::connect::auth::Store::call`]): it carries the access token,
//! renews it (one refresh at a time, whoever asks) and tries once more after
//! a 401. QML asks with [`request`](qobject::KinoraApi::request) and gets the
//! answer in `answered`, under the ticket it was given; the screens decide
//! what to do with it. Nothing of a token ever reaches QML.

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use serde_json::{Value, json};

use crate::connect::{self, auth::ApiError};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        type KinoraApi = super::KinoraApiRust;

        /// The answer to a `request`: the HTTP status (0: the server could
        /// not be reached; 401: not signed in) and its JSON (`null` for none;
        /// `{message}` with an error).
        #[qsignal]
        fn answered(self: Pin<&mut KinoraApi>, ticket: i32, status: i32, body: QString);
        /// Something the account's socket said (`message`, `read`, `follow`,
        /// `accepted`, `now`, `unread`), as its JSON.
        #[qsignal]
        fn pushed(self: Pin<&mut KinoraApi>, event: QString);

        /// Asks the server as the account: `method` is GET, POST, PATCH, PUT
        /// or DELETE, `path` starts with `/v1/`, `body` is JSON or "". The
        /// ticket comes back with the answer.
        #[qinvokable]
        fn request(self: Pin<&mut KinoraApi>, method: &QString, path: &QString, body: &QString) -> i32;
    }

    impl cxx_qt::Threading for KinoraApi {}
    impl cxx_qt::Initialize for KinoraApi {}
}

#[derive(Default)]
pub struct KinoraApiRust {
    tickets: i32,
}

/// The socket's news is already on its way to the Qt thread.
static PENDING: AtomicBool = AtomicBool::new(false);

fn qs(text: &str) -> QString {
    QString::from(text)
}

/// A call's outcome as QML gets it: a status and JSON.
pub fn outcome(result: Result<Value, ApiError>) -> (i32, String) {
    match result {
        Ok(value) => (200, value.to_string()),
        Err(ApiError::Offline) => (0, "null".to_owned()),
        Err(ApiError::SignedOut) => (401, json!({ "message": "Sign in to Kinora first" }).to_string()),
        Err(ApiError::Status(status, said)) => (i32::from(status), json!({ "message": said }).to_string()),
    }
}

/// What a screen may ask for: a known method, and a path of the API.
pub fn allowed(method: &str, path: &str) -> Option<reqwest::Method> {
    let method = match method {
        "GET" => reqwest::Method::GET,
        "POST" => reqwest::Method::POST,
        "PATCH" => reqwest::Method::PATCH,
        "PUT" => reqwest::Method::PUT,
        "DELETE" => reqwest::Method::DELETE,
        _ => return None,
    };
    (path.starts_with("/v1/") && !path.contains(char::is_whitespace) && !path.starts_with("/v1/auth/")).then_some(method)
}

impl cxx_qt::Initialize for qobject::KinoraApi {
    fn initialize(self: Pin<&mut Self>) {
        let thread = self.qt_thread();
        connect::on_social(Box::new(move || {
            if !PENDING.swap(true, Ordering::AcqRel) {
                let queued = thread.queue(|mut api: Pin<&mut qobject::KinoraApi>| {
                    PENDING.store(false, Ordering::Release);
                    for event in connect::take_social() {
                        api.as_mut().pushed(qs(&event));
                    }
                });
                if queued.is_err() {
                    PENDING.store(false, Ordering::Release);
                }
            }
        }));
    }
}

fn reply(thread: &cxx_qt::CxxQtThread<qobject::KinoraApi>, ticket: i32, status: i32, body: String) {
    let _ = thread.queue(move |api: Pin<&mut qobject::KinoraApi>| api.answered(ticket, status, qs(&body)));
}

impl qobject::KinoraApi {
    pub fn request(mut self: Pin<&mut Self>, method: &QString, path: &QString, body: &QString) -> i32 {
        let ticket = self.rust().tickets.wrapping_add(1).max(1);
        self.as_mut().rust_mut().tickets = ticket;
        let path = path.to_string();
        let body = Some(body.to_string()).filter(|text| !text.is_empty()).and_then(|text| serde_json::from_str::<Value>(&text).ok());
        // (Always answered later, never from inside this call.)
        let at_once = match (allowed(&method.to_string(), &path), connect::store()) {
            (None, _) => Some((400, json!({ "message": "not a call of the API" }).to_string())),
            (_, None) => Some((0, "null".to_owned())),
            (Some(method), Some(store)) => {
                let thread = self.qt_thread();
                let running = connect::spawn(async move {
                    let (status, body) = outcome(store.call(method, &path, body).await);
                    reply(&thread, ticket, status, body);
                });
                // (The demo has no runtime: no server is asked.)
                (!running).then(|| (0, "null".to_owned()))
            }
        };
        if let Some((status, body)) = at_once {
            reply(&self.qt_thread(), ticket, status, body);
        }
        ticket
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_calls_of_the_api_are_let_through() {
        assert_eq!(allowed("GET", "/v1/users/search?q=mi"), Some(reqwest::Method::GET));
        assert_eq!(allowed("DELETE", "/v1/users/mira/follow"), Some(reqwest::Method::DELETE));
        assert_eq!(allowed("TRACE", "/v1/me"), None);
        assert_eq!(allowed("GET", "/health"), None);
        assert_eq!(allowed("GET", "/v1/users/a b"), None);
        // (Tokens are the account store's business, never a screen's.)
        assert_eq!(allowed("POST", "/v1/auth/refresh"), None);
    }

    #[test]
    fn an_outcome_is_a_status_and_json() {
        assert_eq!(outcome(Ok(json!({ "following": "yes" }))), (200, r#"{"following":"yes"}"#.to_owned()));
        assert_eq!(outcome(Ok(Value::Null)), (200, "null".to_owned()));
        assert_eq!(outcome(Err(ApiError::Offline)).0, 0);
        assert_eq!(outcome(Err(ApiError::SignedOut)).0, 401);
        let (status, body) = outcome(Err(ApiError::Status(403, "this profile is private".into())));
        assert_eq!(status, 403);
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["message"], "this profile is private");
    }
}
