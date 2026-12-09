//! Request timing: every response gets `Server-Timing: app;dur=<ms>` (the clients read it to split a
//! request into server time and network time), every request is logged at info with target
//! `kinora::timing` (method, matched route, status, ms), and a slow one (over [`SLOW_MS`]) at warn.
//!
//! The time is from the request reaching this layer to the response head being ready: it does not
//! include the body going out, and for a WebSocket upgrade it is the handshake only.

use std::time::Instant;

use axum::{
    extract::{MatchedPath, Request},
    http::{HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
};

/// A request slower than this gets a warn line.
pub const SLOW_MS: f64 = 300.0;

static SERVER_TIMING: HeaderName = HeaderName::from_static("server-timing");

pub async fn timing(req: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = req.method().clone();
    // The route pattern ("/v1/library/{kind}/{key}"), so ids never end up in the log's cardinality.
    let route = req.extensions().get::<MatchedPath>().map(|m| m.as_str().to_owned());
    let mut res = next.run(req).await;
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    let route = route
        .or_else(|| res.extensions().get::<MatchedPath>().map(|m| m.as_str().to_owned()))
        .unwrap_or_else(|| "(unmatched)".into());
    let status = res.status().as_u16();
    if ms > SLOW_MS {
        tracing::warn!(target: "kinora::timing", %method, route = %route, status, ms = format_args!("{ms:.1}"), "slow request");
    } else {
        tracing::info!(target: "kinora::timing", %method, route = %route, status, ms = format_args!("{ms:.1}"), "request");
    }
    if let Ok(v) = HeaderValue::from_str(&format!("app;dur={ms:.1}")) {
        res.headers_mut().insert(SERVER_TIMING.clone(), v);
    }
    res
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        sync::{Arc, Mutex},
        time::Duration,
    };

    use axum::{Router, middleware::from_fn, routing::get};

    use super::*;

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Buf {
        type Writer = Buf;
        fn make_writer(&'a self) -> Buf {
            self.clone()
        }
    }

    #[tokio::test]
    async fn header_on_every_response_and_route_pattern_in_the_log() {
        let buf = Buf::default();
        let _guard = tracing::subscriber::set_default(
            tracing_subscriber::fmt().with_writer(buf.clone()).with_ansi(false).with_max_level(tracing::Level::INFO).finish(),
        );
        let app = Router::new()
            .route("/item/{id}", get(|| async { "ok" }))
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(350)).await;
                    "slow"
                }),
            )
            .layer(from_fn(timing));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let ok = reqwest::get(format!("{base}/item/12345")).await.unwrap();
        let st = ok.headers()["server-timing"].to_str().unwrap().to_owned();
        assert!(st.starts_with("app;dur="), "{st}");
        let missing = reqwest::get(format!("{base}/nope")).await.unwrap();
        assert_eq!(missing.status(), 404);
        assert!(missing.headers().contains_key("server-timing"));
        let slow = reqwest::get(format!("{base}/slow")).await.unwrap();
        let dur: f64 = slow.headers()["server-timing"].to_str().unwrap().trim_start_matches("app;dur=").parse().unwrap();
        assert!(dur >= 300.0, "{dur}");

        let log = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert!(log.contains("kinora::timing"), "{log}");
        assert!(log.contains("route=/item/{id}"), "{log}");
        assert!(!log.contains("12345"), "{log}");
        assert!(log.contains("(unmatched)"), "{log}");
        assert!(log.lines().any(|l| l.contains("WARN") && l.contains("route=/slow")), "{log}");
    }
}
