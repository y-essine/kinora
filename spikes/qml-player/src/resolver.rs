//! Finds the stream of a video id. First by itself ([`kstream`], one request
//! as YouTube's visionOS app, a few hundred ms, no JavaScript), else it
//! asks `kinora-prepare --serve`, a helper
//! that loads Python and yt-dlp once and then answers in a few seconds
//! instead of starting everything for each track.
//!
//! - The helper starts in the background shortly after launch ([`Resolver::warm_up_after`]),
//!   is started again when it dies (the request that was in it is asked once
//!   more), and sleeps in a blocking read between requests: it costs no CPU
//!   while nothing is asked.
//! - What it answers is kept on disk (`resolved/<id>.json`, readable by the
//!   user only) until ten minutes before the link expires, so playing a track
//!   again, also after a restart, asks nobody.
//! - The answer is either a direct file (`Kind::Direct`) or, when YouTube
//!   offers nothing of the kind or the file is refused, an HLS manifest on
//!   disk (`Kind::Hls`), as `kinora-prepare` has always made them.
//!
//! Links are never logged: nothing here implements `Debug` for them, and
//! errors have them taken out.

use std::collections::HashMap;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};

/// A remembered link is dropped this long before it expires.
const MARGIN: u64 = 10 * 60;
/// How long the helper may take for one video.
const TIMEOUT: Duration = Duration::from_secs(60);
/// After a bot check, the account is used for this long (as `kinora-prepare` does).
const BOT_CHECK_HOLD: Duration = Duration::from_secs(30 * 60);

/// A file the player can open and range-request.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Direct {
    pub url: String,
    pub ext: String,
    pub size: Option<u64>,
    pub duration: Option<f64>,
    pub headers: Vec<(String, String)>,
    /// The itag: names the stream, for resuming a partial download.
    pub format: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Direct(Direct),
    /// A manifest file `kinora-prepare` wrote.
    Hls(PathBuf),
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolved {
    pub kind: Kind,
    /// Unix seconds.
    pub expires: u64,
}

impl std::fmt::Debug for Resolved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.kind {
            Kind::Direct(direct) => write!(f, "Resolved(direct {}, {} bytes)", direct.ext, direct.size.unwrap_or(0)),
            Kind::Hls(_) => f.write_str("Resolved(hls)"),
        }
    }
}

impl Direct {
    pub fn user_agent(&self) -> Option<&str> {
        self.headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// YouTube asks anonymous clients to sign in.
    BotCheck,
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BotCheck => f.write_str("YouTube asked to confirm this is not a bot"),
            Self::Other(why) => f.write_str(why),
        }
    }
}

/// How urgent a video is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prio {
    /// Heard now or next.
    Now,
    /// Coming up.
    Later,
}

pub struct Request {
    pub video: String,
    pub prio: Prio,
    /// Skip the direct file (it was refused): the manifest, from the
    /// extraction the helper still has.
    pub hls: bool,
    /// The account's cookies.txt, to be used by the helper if it has to.
    pub cookies: Option<PathBuf>,
}

enum Input {
    /// Start the helper now.
    Warm,
    Ask { video: String, body: Value, reply: oneshot::Sender<Result<Value, String>> },
    Cancel(Vec<String>),
    Line(u64, String),
    Closed(u64),
}

pub struct Resolver {
    input: mpsc::UnboundedSender<Input>,
    handle: Handle,
    /// Where `resolved/` is.
    root: PathBuf,
    /// Where manifests and the bot-check marker are.
    streams: PathBuf,
    /// The direct lookup, once [`Resolver::use_fast_lookup`] turned it on.
    fast: std::sync::OnceLock<kstream::Youtube>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The text of an error with links taken out.
fn scrub(text: &str) -> String {
    text.split_whitespace()
        .map(|word| if word.contains("://") { "<link>" } else { word })
        .collect::<Vec<_>>()
        .join(" ")
}

impl Resolver {
    /// `program` is the helper to run with `--serve`.
    pub fn new(handle: Handle, root: PathBuf, streams: PathBuf, program: &str) -> Self {
        let (input, receiver) = mpsc::unbounded_channel();
        let (program, again) = (program.to_owned(), input.clone());
        handle.spawn(actor(program, receiver, again));
        Self { input, handle, root, streams, fast: std::sync::OnceLock::new() }
    }

    /// Looks videos up directly before asking the helper. Only the visionOS
    /// client: its links are whole files, where the phone apps' stop after
    /// 1 MiB. Its visitor id is its own (in `dir`), never the account's.
    pub fn use_fast_lookup(&self, dir: PathBuf) {
        let options = kstream::PlayerOptions::new()
            .profiles(vec![kstream::ProfileId::VisionOs])
            .cache_dir(dir)
            .timeout(Duration::from_secs(5));
        if let Ok(youtube) = kstream::Youtube::new(options) {
            let _ = self.fast.set(youtube);
        }
    }

    /// The direct lookup's answer, or `None` to ask the helper.
    async fn fast(&self, video: &str) -> Option<Resolved> {
        let youtube = self.fast.get()?;
        let started = std::time::Instant::now();
        let playback = match youtube.player(video).await {
            Ok(playback) => playback,
            Err(e) => {
                crate::timing::note(video, "fast", &format!("failed: {}", scrub(&e.to_string())));
                return None;
            }
        };
        if playback.live {
            return None;
        }
        let stream = playback.best_audio()?;
        crate::timing::note(
            video,
            "fast",
            &format!("{:.0}ms via {}, itag {}", started.elapsed().as_secs_f64() * 1e3, playback.profile.label(), stream.itag),
        );
        let ext = if stream.mime.contains("webm") { "webm" } else { "m4a" };
        Some(Resolved {
            kind: Kind::Direct(Direct {
                url: stream.url.to_string(),
                ext: ext.to_owned(),
                size: stream.content_length,
                duration: playback.duration,
                headers: vec![("User-Agent".to_owned(), playback.profile.user_agent().to_owned())],
                format: stream.itag.to_string(),
            }),
            expires: now() + playback.expires_in.max(600),
        })
    }

    /// Starts the helper in the background once `delay` has passed, so Python
    /// and yt-dlp are loaded before the first track asks for them.
    pub fn warm_up_after(&self, delay: Duration) {
        let input = self.input.clone();
        self.handle.spawn(async move {
            tokio::time::sleep(delay).await;
            let _ = input.send(Input::Warm);
        });
    }

    fn memo_file(&self, video: &str) -> Option<PathBuf> {
        let safe = video.len() == 11 && video.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        safe.then(|| self.root.join("resolved").join(format!("{video}.json")))
    }

    /// What is remembered of a video, if it is good for a while yet.
    pub fn cached(&self, video: &str) -> Option<Resolved> {
        let text = std::fs::read_to_string(self.memo_file(video)?).ok()?;
        let resolved: Resolved = serde_json::from_str(&text).ok()?;
        let fresh = resolved.expires > now() + MARGIN;
        let there = match &resolved.kind {
            Kind::Hls(path) => path.exists(),
            Kind::Direct(_) => true,
        };
        (fresh && there).then_some(resolved)
    }

    fn remember(&self, video: &str, resolved: &Resolved) {
        let Some(file) = self.memo_file(video) else {
            return;
        };
        let Ok(text) = serde_json::to_vec(resolved) else {
            return;
        };
        let write = || -> std::io::Result<()> {
            let dir = file.parent().unwrap_or(Path::new("."));
            std::fs::create_dir_all(dir)?;
            let temporary = file.with_extension("json.part");
            {
                use std::io::Write;
                // (A stream link is as good as a password for a while.)
                let mut out = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temporary)?;
                out.write_all(&text)?;
            }
            std::fs::rename(temporary, file)
        };
        let _ = write();
    }

    /// Forgets a video's link (it was refused).
    pub fn forget(&self, video: &str) {
        if let Some(file) = self.memo_file(video) {
            let _ = std::fs::remove_file(file);
        }
        if let Some(youtube) = self.fast.get() {
            youtube.invalidate(video);
        }
    }

    /// Whether a recent bot check says to go straight to the account.
    pub fn bot_check_held(&self) -> bool {
        std::fs::metadata(self.streams.join(".bot-check"))
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < BOT_CHECK_HOLD))
    }

    /// Writes down that YouTube asked for a sign-in (read by the helper too).
    pub fn note_bot_check(&self) {
        let _ = std::fs::create_dir_all(&self.streams);
        let _ = std::fs::File::create(self.streams.join(".bot-check"));
    }

    /// Videos that are no longer wanted ahead of time: what still waits for
    /// the helper is dropped.
    pub fn cancel(&self, videos: &[String]) {
        if !videos.is_empty() {
            let _ = self.input.send(Input::Cancel(videos.to_vec()));
        }
    }

    /// The stream of a video: from what is remembered, else from the helper.
    pub async fn resolve(&self, request: Request) -> Result<Resolved, Error> {
        if !request.hls
            && let Some(known) = self.cached(&request.video)
        {
            return Ok(known);
        }
        if !request.hls
            && request.cookies.is_none()
            && let Some(found) = self.fast(&request.video).await
        {
            self.remember(&request.video, &found);
            return Ok(found);
        }
        let mut tried_again = false;
        let reply = loop {
            let (reply, answer) = oneshot::channel();
            let body = json!({
                "op": "resolve",
                "video": request.video,
                "out": self.streams.join(&request.video),
                "prio": u8::from(request.prio == Prio::Later),
                "mode": if request.hls { "hls" } else { "auto" },
                "cookies": request.cookies,
            });
            self.input
                .send(Input::Ask { video: request.video.clone(), body, reply })
                .map_err(|_| Error::Other("the resolver stopped".into()))?;
            let answer = tokio::time::timeout(TIMEOUT, answer).await;
            match answer {
                Ok(Ok(Ok(value))) => break value,
                Ok(Ok(Err(why))) if why == "stopped" && !tried_again => {
                    // The helper died with the request in it: once more, on a new one.
                    tried_again = true;
                }
                Ok(Ok(Err(why))) => return Err(Error::Other(why)),
                Ok(Err(_)) => return Err(Error::Other("the resolver stopped".into())),
                Err(_) => return Err(Error::Other("took too long to resolve".into())),
            }
        };
        if reply["ok"] != json!(true) {
            let why = reply["error"].as_str().unwrap_or("failed");
            return Err(if reply["bot_check"] == json!(true) { Error::BotCheck } else { Error::Other(scrub(why)) });
        }
        let resolved = parse(&reply).ok_or_else(|| Error::Other("an answer that makes no sense".into()))?;
        self.remember(&request.video, &resolved);
        Ok(resolved)
    }
}

fn parse(reply: &Value) -> Option<Resolved> {
    let expires = reply["expires"].as_u64().unwrap_or_else(|| now() + 3600);
    let kind = match reply["kind"].as_str()? {
        "direct" => {
            let headers = reply["headers"]
                .as_object()
                .map(|map| map.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect())
                .unwrap_or_default();
            Kind::Direct(Direct {
                url: reply["url"].as_str()?.to_owned(),
                ext: reply["ext"].as_str().filter(|e| e.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or("webm").to_owned(),
                size: reply["size"].as_u64(),
                duration: reply["duration"].as_f64(),
                headers,
                format: reply["format"].as_str().unwrap_or("").to_owned(),
            })
        }
        "hls" => Kind::Hls(PathBuf::from(reply["path"].as_str()?)),
        _ => return None,
    };
    Some(Resolved { kind, expires })
}

/// A running helper.
struct Server {
    generation: u64,
    stdin: ChildStdin,
    _child: Child,
}

/// Owns the helper: starts it when it is needed, writes its requests, and
/// matches its answers to the ones waiting.
async fn actor(program: String, mut input: mpsc::UnboundedReceiver<Input>, again: mpsc::UnboundedSender<Input>) {
    let mut server: Option<Server> = None;
    let mut generation = 0u64;
    let mut waiting: HashMap<u64, (String, oneshot::Sender<Result<Value, String>>)> = HashMap::new();
    let next = AtomicU64::new(1);

    while let Some(message) = input.recv().await {
        match message {
            Input::Warm => {
                if server.is_none() {
                    generation += 1;
                    server = start(&program, generation, again.clone()).ok();
                }
            }
            Input::Ask { video, mut body, reply } => {
                if server.is_none() {
                    generation += 1;
                    match start(&program, generation, again.clone()) {
                        Ok(started) => server = Some(started),
                        Err(why) => {
                            let _ = reply.send(Err(why));
                            continue;
                        }
                    }
                }
                let id = next.fetch_add(1, Ordering::Relaxed);
                body["id"] = json!(id);
                let line = format!("{body}\n");
                let Some(running) = server.as_mut() else {
                    continue;
                };
                if running.stdin.write_all(line.as_bytes()).await.is_err() || running.stdin.flush().await.is_err() {
                    let _ = reply.send(Err("stopped".into()));
                    server = None;
                    continue;
                }
                waiting.insert(id, (video, reply));
            }
            Input::Cancel(videos) => {
                if let Some(running) = server.as_mut() {
                    let line = format!("{}\n", json!({"op": "cancel", "videos": videos}));
                    let _ = running.stdin.write_all(line.as_bytes()).await;
                }
            }
            Input::Line(from, line) => {
                if server.as_ref().is_none_or(|running| running.generation != from) {
                    continue;
                }
                let Ok(value) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if let Some(id) = value["id"].as_u64()
                    && let Some((_, reply)) = waiting.remove(&id)
                {
                    let _ = reply.send(Ok(value));
                }
            }
            Input::Closed(from) => {
                if server.as_ref().is_some_and(|running| running.generation == from) {
                    server = None;
                    // Whoever was waiting is told, and asks again.
                    for (_, (_, reply)) in waiting.drain() {
                        let _ = reply.send(Err("stopped".into()));
                    }
                }
            }
        }
    }
}

fn start(program: &str, generation: u64, again: mpsc::UnboundedSender<Input>) -> Result<Server, String> {
    let mut command = kinora_core::helper::command(program);
    command
        .arg("--serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // (What it would say could hold a link.)
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|e| format!("could not start {program}: {e}"))?;
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if again.send(Input::Line(generation, line)).is_err() {
                return;
            }
        }
        let _ = again.send(Input::Closed(generation));
    });
    Ok(Server { generation, stdin, _child: child })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn rig(name: &str) -> (tokio::runtime::Runtime, PathBuf) {
        let dir = std::env::temp_dir().join(format!("kq-resolver-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        (runtime, dir)
    }

    /// A stand-in for `kinora-prepare --serve`: a shell script that answers
    /// every request with a direct file, and counts what it was asked.
    fn fake(dir: &Path, crash_first: bool) -> String {
        let script = dir.join("fake-prepare");
        let body = format!(
            r#"#!/bin/sh
count=0
[ -f "{dir}/started" ] && started=1
echo x >> "{dir}/started"
echo '{{"ready":true,"ms":1}}'
while read line; do
  case "$line" in
    *'"op":"resolve"'*)
      id=$(echo "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
      echo "$line" >> "{dir}/asked"
      if [ "{crash}" = "1" ] && [ -z "$started" ]; then exit 1; fi
      case "$line" in
        *botbotbot*) echo "{{\"id\":$id,\"ok\":false,\"error\":\"Sign in to confirm you're not a bot\",\"bot_check\":true}}" ;;
        *) echo "{{\"id\":$id,\"ok\":true,\"kind\":\"direct\",\"url\":\"http://127.0.0.1:1/x\",\"ext\":\"webm\",\"size\":1234,\"duration\":10.5,\"expires\":$(( $(date +%s) + 7200 )),\"headers\":{{\"User-Agent\":\"T/1\"}},\"format\":\"251\"}}" ;;
      esac ;;
  esac
done
"#,
            dir = dir.display(),
            crash = u8::from(crash_first)
        );
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script.display().to_string()
    }

    fn asked(dir: &Path) -> usize {
        std::fs::read_to_string(dir.join("asked")).map_or(0, |text| text.lines().count())
    }

    fn request(video: &str) -> Request {
        Request { video: video.to_owned(), prio: Prio::Now, hls: false, cookies: None }
    }

    #[test]
    fn it_resolves_remembers_and_asks_nobody_the_second_time() {
        let (runtime, dir) = rig("memo");
        let program = fake(&dir, false);
        let resolver = Resolver::new(runtime.handle().clone(), dir.join("cache"), dir.join("streams"), &program);
        let first = runtime.block_on(resolver.resolve(request("abcdefghijk"))).unwrap();
        let Kind::Direct(direct) = &first.kind else {
            panic!("not direct");
        };
        assert_eq!((direct.ext.as_str(), direct.size, direct.user_agent()), ("webm", Some(1234), Some("T/1")));
        assert_eq!(asked(&dir), 1);
        let second = runtime.block_on(resolver.resolve(request("abcdefghijk"))).unwrap();
        assert_eq!(first, second);
        assert_eq!(asked(&dir), 1, "remembered");

        // After a restart too, from disk; and the file is private.
        let again = Resolver::new(runtime.handle().clone(), dir.join("cache"), dir.join("streams"), &program);
        assert_eq!(runtime.block_on(again.resolve(request("abcdefghijk"))).unwrap(), first);
        assert_eq!(asked(&dir), 1);
        let mode = std::fs::metadata(dir.join("cache/resolved/abcdefghijk.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);

        // Forgotten (refused): asked again.
        resolver.forget("abcdefghijk");
        runtime.block_on(resolver.resolve(request("abcdefghijk"))).unwrap();
        assert_eq!(asked(&dir), 2);
        // Links that are about to expire are not reused.
        let mut stale = first.clone();
        stale.expires = now() + 60;
        resolver.remember("abcdefghijk", &stale);
        assert!(resolver.cached("abcdefghijk").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_helper_that_dies_is_started_again_and_the_request_asked_once_more() {
        let (runtime, dir) = rig("crash");
        let program = fake(&dir, true);
        let resolver = Resolver::new(runtime.handle().clone(), dir.join("cache"), dir.join("streams"), &program);
        let got = runtime.block_on(resolver.resolve(request("crashcrash1"))).unwrap();
        assert!(matches!(got.kind, Kind::Direct(_)));
        assert_eq!(asked(&dir), 2, "asked of the first, which died, and of the second");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bot_check_is_told_apart_and_noted() {
        let (runtime, dir) = rig("bot");
        let program = fake(&dir, false);
        let resolver = Resolver::new(runtime.handle().clone(), dir.join("cache"), dir.join("streams"), &program);
        // (The fake helper answers this one id with a bot check.)
        let error = runtime.block_on(resolver.resolve(request("botbotbot12"))).unwrap_err();
        assert_eq!(error, Error::BotCheck);
        assert!(!resolver.bot_check_held());
        resolver.note_bot_check();
        assert!(resolver.bot_check_held());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_helper_is_an_error_not_a_hang() {
        let (runtime, dir) = rig("missing");
        let resolver = Resolver::new(runtime.handle().clone(), dir.join("cache"), dir.join("streams"), "/nonexistent/kinora-prepare");
        let started = std::time::Instant::now();
        let error = runtime.block_on(resolver.resolve(request("abcdefghijk"))).unwrap_err();
        assert!(matches!(error, Error::Other(_)));
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn errors_and_debug_output_hold_no_link() {
        assert_eq!(scrub("Unable to download https://x.invalid/a?sig=1 failed"), "Unable to download <link> failed");
        let resolved = Resolved {
            kind: Kind::Direct(Direct {
                url: "https://secret.invalid/stream?sig=abc".into(),
                ext: "webm".into(),
                size: Some(1),
                duration: None,
                headers: vec![],
                format: "251".into(),
            }),
            expires: 1,
        };
        assert!(!format!("{resolved:?}").contains("secret"));
    }
}
