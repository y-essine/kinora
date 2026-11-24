//! `kstream`: the lab bench for Kinora's direct YouTube stream lookup.
//!
//! This binary is deliberately separate from the app. It exists so the
//! extraction path can be measured, compared and broken without building or
//! clicking through Kinora. The app uses the same library (`kstream`).
//!
//! See README.md for what the numbers mean and why the app uses this path.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use kstream::player::PlayerOptions;
use kstream::{Playback, ProfileId, Stream, Youtube, dash};
use serde_json::{Value, json};
use url::Url;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const HELP: &str = "\
kstream — Kinora's direct YouTube stream lab

USAGE
  kstream probe <video>... [--profile ios|android|android_vr|web|all] [--speed] [--formats]
  kstream resolve <video> [--audio] [--direct] [--opus] [--out DIR] [--json] [--json-urls]
  kstream url <video> [--audio|--video] [--opus]
  kstream play <video> [--audio] [--with-yt-dlp]
  kstream bench <video>... [--rounds N] [--speed] [--yes]
  kstream diag
  kstream cache clear

  <video> is an id (dQw4w9WgXcQ), a watch URL or a youtu.be URL.

OPTIONS
  --profile P   client to try: ios (default first), android, android_vr, web, all
  --speed       also fetch the first 256 KiB of the best audio URL and time it
  --formats     print every format in probe
  --audio       audio-only manifest (the DJ's path)
  --direct      print the media URL instead of writing a manifest
  --opus        prefer Opus over AAC when printing a direct URL
  --video       direct URL of the best video stream
  --hls         use the HLS master URL (recommended for playback)
  --out DIR     where manifests go (default: CACHE/manifests)
  --json        resolve: print metadata as JSON instead of the path
  --json-urls   include the signed media URLs in that JSON
  --rounds N    bench: lookups per video (default 3)
  --with-yt-dlp play: resolve with yt-dlp instead, for comparison
  --yes         allow a bench with more than 30 lookups

ENVIRONMENT
  KSTREAM_CACHE   cache directory (default: $XDG_CACHE_HOME/kstream)
  KSTREAM_PLAYER  player for `play` (default: mpv)

NOTES
  Playback lookups are anonymous: no cookies, so nothing is tied to an
  account. `probe` and `bench` send a few requests to YouTube; keep them
  small. Signed CDN URLs embed your IP: do not paste them into issues.
";

#[derive(Debug, Clone)]
struct Flags {
    profile: Vec<ProfileId>,
    speed: bool,
    formats: bool,
    audio: bool,
    direct: bool,
    opus: bool,
    video: bool,
    hls: bool,
    json: bool,
    json_urls: bool,
    with_ytdlp: bool,
    out: Option<PathBuf>,
    rounds: usize,
    yes: bool,
    positionals: Vec<String>,
}

impl Default for Flags {
    fn default() -> Self {
        Self {
            profile: ProfileId::PLAYBACK.to_vec(),
            speed: false,
            formats: false,
            audio: false,
            direct: false,
            opus: false,
            video: false,
            hls: false,
            json: false,
            json_urls: false,
            with_ytdlp: false,
            out: None,
            rounds: 3,
            yes: false,
            positionals: Vec::new(),
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kstream: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: Vec<String>) -> Result<()> {
    let Some(command) = args.first().cloned() else {
        print!("{HELP}");
        return Ok(());
    };
    if matches!(command.as_str(), "help" | "--help" | "-h") {
        print!("{HELP}");
        return Ok(());
    }
    let flags = parse_flags(&args[1..])?;
    match command.as_str() {
        "probe" => probe(&flags).await,
        "resolve" => resolve(&flags).await,
        "url" => print_url(&flags).await,
        "play" => play(&flags).await,
        "bench" => bench(&flags).await,
        "diag" => diag().await,
        "cache" => match flags.positionals.first().map(String::as_str) {
            Some("clear") => cache_clear(),
            _ => Err("usage: kstream cache clear".into()),
        },
        other => Err(format!("unknown command `{other}` (try `kstream help`)").into()),
    }
}

fn parse_flags(args: &[String]) -> Result<Flags> {
    let mut flags = Flags::default();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (arg.as_str(), None),
        };
        let mut next_value = |what: &str| -> Result<String> {
            if let Some(value) = &inline {
                return Ok(value.clone());
            }
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("{what} needs a value").into())
        };
        match name {
            "--profile" | "-p" => flags.profile = parse_profiles(&next_value("--profile")?)?,
            "--speed" => flags.speed = true,
            "--formats" => flags.formats = true,
            "--audio" | "-a" => flags.audio = true,
            "--direct" => flags.direct = true,
            "--opus" => flags.opus = true,
            "--video" => flags.video = true,
            "--hls" => flags.hls = true,
            "--json" => flags.json = true,
            "--json-urls" => {
                flags.json = true;
                flags.json_urls = true;
            }
            "--with-yt-dlp" => flags.with_ytdlp = true,
            "--out" | "-o" => flags.out = Some(PathBuf::from(next_value("--out")?)),
            "--rounds" => {
                let value = next_value("--rounds")?;
                flags.rounds = value
                    .parse()
                    .map_err(|_| format!("--rounds needs a number, not `{value}`"))?;
                if flags.rounds == 0 {
                    return Err("--rounds must be at least 1".into());
                }
            }
            "--yes" | "-y" => flags.yes = true,
            "--help" | "-h" => {
                print!("{HELP}");
                std::process::exit(0);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}` (try `kstream help`)").into());
            }
            _ => flags.positionals.push(arg.clone()),
        }
        i += 1;
    }
    Ok(flags)
}

fn parse_profiles(value: &str) -> Result<Vec<ProfileId>> {
    if value == "all" {
        return Ok(ProfileId::ALL.to_vec());
    }
    let mut profiles = Vec::new();
    for label in value.split(',') {
        let profile = ProfileId::from_label(label.trim()).ok_or_else(|| {
            format!("unknown profile `{label}` (ios, android, android_vr, web, all)")
        })?;
        profiles.push(profile);
    }
    if profiles.is_empty() {
        return Err("--profile needs at least one profile".into());
    }
    Ok(profiles)
}

fn client(flags: &Flags) -> Result<Youtube> {
    let options = PlayerOptions::new()
        .profiles(flags.profile.clone())
        .cache_dir(cache_dir());
    Ok(Youtube::new(options)?)
}

fn cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("KSTREAM_CACHE") {
        return PathBuf::from(dir);
    }
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME") {
        return PathBuf::from(dir).join("kstream");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".cache").join("kstream");
    }
    std::env::temp_dir().join("kstream")
}

fn video_id(input: &str) -> String {
    if let Ok(url) = Url::parse(input) {
        if let Some((_, value)) = url.query_pairs().find(|(key, _)| key == "v") {
            return value.into_owned();
        }
        let host = url.host_str().unwrap_or("");
        let path = url.path().trim_start_matches('/');
        if host.ends_with("youtu.be") || host.ends_with("music.youtube.com") {
            if let Some(id) = path.split('/').next().filter(|s| !s.is_empty()) {
                return id.to_owned();
            }
        }
        if let Some(id) = path
            .strip_prefix("shorts/")
            .or_else(|| path.strip_prefix("embed/"))
            .or_else(|| path.strip_prefix("live/"))
            .and_then(|rest| rest.split('/').next())
            .filter(|s| !s.is_empty())
        {
            return id.to_owned();
        }
    }
    input.trim().to_owned()
}

fn ids(flags: &Flags) -> Result<Vec<String>> {
    if flags.positionals.is_empty() {
        return Err("give at least one video id or URL (try `kstream help`)".into());
    }
    Ok(flags
        .positionals
        .iter()
        .map(|input| video_id(input))
        .collect())
}

fn one_id(flags: &Flags) -> Result<String> {
    let mut ids = flags.positionals.clone();
    if ids.len() != 1 {
        return Err("give exactly one video id or URL".into());
    }
    Ok(video_id(&ids.remove(0)))
}

fn millis(duration: Duration) -> String {
    format!("{:.0}", duration.as_secs_f64() * 1000.0)
}

async fn probe(flags: &Flags) -> Result<()> {
    let yt = client(flags)?;
    for input in ids(flags)? {
        println!("{input}");
        for profile in &flags.profile {
            match yt.player_with(&input, &[*profile]).await {
                Ok((playback, attempts)) => {
                    let elapsed = attempts.first().map(|a| a.elapsed).unwrap_or_default();
                    println!(
                        "  {:<10} {:>7} ms  {}",
                        profile.label(),
                        millis(elapsed),
                        playback.summary()
                    );
                    if flags.formats {
                        for stream in &playback.audio {
                            println!("      audio {}", stream.short());
                        }
                        for stream in &playback.video {
                            println!("      video {}", stream.short());
                        }
                    }
                    if flags.speed {
                        report_speed(&yt, &playback).await;
                    }
                }
                Err(error) => {
                    for attempt in error.attempts() {
                        println!(
                            "  {:<10} {:>7} ms  {}",
                            attempt.profile.label(),
                            millis(attempt.elapsed),
                            attempt.result
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

async fn report_speed(yt: &Youtube, playback: &Playback) {
    let Some(stream) = playback.best_mp4_audio().or_else(|| playback.best_audio()) else {
        println!("      speed: no direct audio URL");
        return;
    };
    match fetch_speed(yt, stream, playback.profile.user_agent(), 256 * 1024).await {
        Ok(speed) => println!(
            "      speed: first byte {} ms, {} KiB in {} ms ({}, HTTP {})",
            millis(speed.ttfb),
            speed.bytes / 1024,
            millis(speed.total.saturating_sub(speed.ttfb)),
            speed.rate(),
            speed.status
        ),
        Err(error) => println!("      speed: {error}"),
    }
}

struct Speed {
    ttfb: Duration,
    total: Duration,
    bytes: usize,
    status: u16,
}

impl Speed {
    fn rate(&self) -> String {
        let seconds = self.total.as_secs_f64().max(0.001);
        let kib = self.bytes as f64 / 1024.0 / seconds;
        format!("{kib:.0} KiB/s")
    }
}

async fn fetch_speed(yt: &Youtube, stream: &Stream, user_agent: &str, limit: u64) -> Result<Speed> {
    let started = Instant::now();
    let response = yt
        .http()
        .get(stream.url.clone())
        .header(
            reqwest::header::RANGE,
            format!("bytes=0-{}", limit.saturating_sub(1)),
        )
        .header(reqwest::header::USER_AGENT, user_agent)
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .timeout(Duration::from_secs(20))
        .send()
        .await?;
    let status = response.status().as_u16();
    let ttfb = started.elapsed();
    let bytes = response.bytes().await?;
    if !(200..300).contains(&status) {
        return Err(format!("googlevideo answered HTTP {status}").into());
    }
    Ok(Speed {
        ttfb,
        total: started.elapsed(),
        bytes: bytes.len(),
        status,
    })
}

async fn resolve(flags: &Flags) -> Result<()> {
    let yt = client(flags)?;
    let id = one_id(flags)?;

    if flags.direct {
        let started = Instant::now();
        let playback = yt.player(&id).await?;
        let stream = pick(&playback, flags).ok_or("no matching stream")?;
        println!("{}", stream.url);
        eprintln!(
            "# {} ms via {} | {}",
            millis(started.elapsed()),
            playback.profile.label(),
            stream.short()
        );
        return Ok(());
    }

    let started = Instant::now();
    let playback = yt.player(&id).await?;
    let extraction = started.elapsed();
    let manifest_started = Instant::now();
    let mpd = dash::manifest(&playback, !flags.audio)?;
    let manifest_time = manifest_started.elapsed();
    let path = manifest_path(flags, &id)?;
    write_atomic(&path, mpd.as_bytes())?;

    if flags.json {
        let value = playback_json(&playback, Some(&path), flags.json_urls);
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        println!("{}", path.display());
    }
    eprintln!(
        "# {} ms lookup ({}) + {} ms manifest | {} | {} bytes",
        millis(extraction),
        playback.profile.label(),
        millis(manifest_time),
        playback.summary(),
        mpd.len()
    );
    Ok(())
}

fn manifest_path(flags: &Flags, id: &str) -> Result<PathBuf> {
    let dir = flags
        .out
        .clone()
        .unwrap_or_else(|| cache_dir().join("manifests"));
    std::fs::create_dir_all(&dir)?;
    let name = if flags.audio {
        format!("{id}.audio.mpd")
    } else {
        format!("{id}.mpd")
    };
    Ok(dir.join(name))
}

fn pick<'a>(playback: &'a Playback, flags: &Flags) -> Option<&'a Stream> {
    if flags.video {
        return playback.video_for_manifest().last().copied();
    }
    if flags.opus {
        playback.best_audio()
    } else {
        playback.best_mp4_audio().or_else(|| playback.best_audio())
    }
}

async fn print_url(flags: &Flags) -> Result<()> {
    let yt = client(flags)?;
    let id = one_id(flags)?;
    let started = Instant::now();
    let playback = yt.player(&id).await?;
    if flags.hls {
        let hls = playback.hls_url.clone().ok_or("no HLS manifest")?;
        println!("{hls}");
        eprintln!(
            "# {} ms via {} | HLS master",
            millis(started.elapsed()),
            playback.profile.label()
        );
        return Ok(());
    }
    let stream = pick(&playback, flags).ok_or("no matching stream")?;
    println!("{}", stream.url);
    eprintln!(
        "# {} ms via {} | {}",
        millis(started.elapsed()),
        playback.profile.label(),
        stream.short()
    );
    Ok(())
}

async fn play(flags: &Flags) -> Result<()> {
    let id = one_id(flags)?;
    let started = Instant::now();
    let source = if flags.with_ytdlp {
        let output = tokio::process::Command::new("yt-dlp")
            .args([
                "--no-warnings",
                "-f",
                if flags.audio { "bestaudio" } else { "best" },
                "-g",
            ])
            .arg(format!("https://www.youtube.com/watch?v={id}"))
            .output()
            .await
            .map_err(|e| format!("could not run yt-dlp: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "yt-dlp failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )
            .into());
        }
        let stdout = String::from_utf8(output.stdout)?;
        stdout
            .lines()
            .next()
            .ok_or("yt-dlp printed no URL")?
            .to_owned()
    } else {
        let yt = client(flags)?;
        let playback = yt.player(&id).await?;
        let mpd = dash::manifest(&playback, !flags.audio)?;
        let path = manifest_path(flags, &id)?;
        write_atomic(&path, mpd.as_bytes())?;
        eprintln!(
            "# {} ms lookup via {} | {}",
            millis(started.elapsed()),
            playback.profile.label(),
            playback.summary()
        );
        path.to_string_lossy().into_owned()
    };

    // GStreamer is what the app itself uses (Clapper), and it plays the local
    // DASH manifest correctly. mpv is only the fallback: its libav DASH
    // demuxer sends range requests these iOS URLs answer with 403.
    let player = std::env::var("KSTREAM_PLAYER").unwrap_or_else(|_| {
        if on_path("gst-play-1.0") {
            "gst-play-1.0".to_owned()
        } else {
            "mpv".to_owned()
        }
    });
    let mut command = tokio::process::Command::new(&player);
    if player == "gst-play-1.0" {
        command.arg("--no-interactive");
        if flags.audio {
            command.arg("--videosink=fakesink");
        }
    } else if player == "mpv" {
        command.args(["--no-config", "--really-quiet"]);
        if flags.audio {
            command.arg("--no-video");
        }
    }
    command.arg(&source);
    eprintln!("# playing {}", source);
    match command.status().await {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{player} exited with {status}").into()),
        Err(error) => {
            eprintln!("could not run {player}: {error}\nopen this yourself:\n{source}");
            Ok(())
        }
    }
}

async fn bench(flags: &Flags) -> Result<()> {
    let yt = client(flags)?;
    let ids = ids(flags)?;
    let lookups = ids.len() * flags.rounds;
    if lookups > 30 && !flags.yes {
        return Err(format!("{lookups} lookups is a lot; rerun with --yes if you mean it").into());
    }
    for id in ids {
        let mut times = Vec::new();
        for round in 1..=flags.rounds {
            yt.invalidate(&id);
            let started = Instant::now();
            match yt.player(&id).await {
                Ok(playback) => {
                    let elapsed = started.elapsed();
                    times.push(elapsed);
                    println!(
                        "{id}  round {round}/{:<2} {:>7} ms  {}",
                        flags.rounds,
                        millis(elapsed),
                        playback.profile.label()
                    );
                    if flags.speed && round == 1 {
                        report_speed(&yt, &playback).await;
                    }
                }
                Err(error) => {
                    println!("{id}  round {round}/{:<2} failed: {error}", flags.rounds);
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        if !times.is_empty() {
            times.sort();
            let min = times.first().copied().unwrap_or_default();
            let median = times[times.len() / 2];
            let max = times.last().copied().unwrap_or_default();
            println!(
                "{id}  min {} ms  median {} ms  max {} ms  ({} of {})",
                millis(min),
                millis(median),
                millis(max),
                times.len(),
                flags.rounds
            );
        }
    }
    Ok(())
}

async fn diag() -> Result<()> {
    println!("kstream {}", env!("CARGO_PKG_VERSION"));
    println!("os: {} {}", std::env::consts::OS, std::env::consts::ARCH);
    println!("cache: {}", cache_dir().display());
    let yt = client(&Flags::default())?;
    println!(
        "visitor: {}",
        match yt.visitor_data() {
            Some(visitor) => format!("cached ({} chars)", visitor.len()),
            None => "none yet".to_owned(),
        }
    );
    println!("profiles:");
    for profile in ProfileId::ALL {
        println!(
            "  {:<10} client {:<2} v{:<14} UA {}",
            profile.label(),
            profile.client_number(),
            profile.client_version(),
            profile.user_agent()
        );
    }
    let started = Instant::now();
    match yt.ensure_visitor().await {
        Some(visitor) => println!(
            "visitor fetch: ok ({} chars) in {} ms",
            visitor.len(),
            millis(started.elapsed())
        ),
        None => println!("visitor fetch: failed"),
    }
    let started = Instant::now();
    match yt
        .http()
        .get("https://www.youtube.com/generate_204")
        .header(reqwest::header::USER_AGENT, ProfileId::Ios.user_agent())
        .timeout(Duration::from_secs(8))
        .send()
        .await
    {
        Ok(response) => println!(
            "youtube reachable: HTTP {} in {} ms",
            response.status(),
            millis(started.elapsed())
        ),
        Err(error) => println!("youtube unreachable: {error}"),
    }
    Ok(())
}

fn cache_clear() -> Result<()> {
    let dir = cache_dir();
    if !dir.exists() {
        println!("{} (already empty)", dir.display());
        return Ok(());
    }
    let resolved = dir.canonicalize()?;
    if resolved.parent().is_none() || resolved == std::env::temp_dir() {
        return Err(format!("refusing to remove {}", resolved.display()).into());
    }
    std::fs::remove_dir_all(&resolved)?;
    println!("cleared {}", resolved.display());
    Ok(())
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

fn playback_json(playback: &Playback, manifest: Option<&Path>, with_urls: bool) -> Value {
    let streams = |streams: &[Stream]| -> Vec<Value> {
        streams
            .iter()
            .map(|stream| stream_json(stream, with_urls))
            .collect()
    };
    json!({
        "video_id": playback.video_id,
        "profile": playback.profile.label(),
        "title": playback.title,
        "duration": playback.duration,
        "live": playback.live,
        "expires_in": playback.expires_in,
        "hls": playback.hls_url.is_some(),
        "hls_url": if with_urls { playback.hls_url.as_ref().map(|u| u.as_str()) } else { None },
        "watch_history_urls": playback.tracking.is_some(),
        "format_count": playback.format_count,
        "audio": streams(&playback.audio),
        "video": streams(&playback.video),
        "manifest": manifest.map(|path| path.display().to_string()),
    })
}

fn stream_json(stream: &Stream, with_url: bool) -> Value {
    let mut value = json!({
        "itag": stream.itag,
        "mime": stream.mime,
        "codec": stream.codec,
        "bitrate": stream.bitrate,
        "width": stream.width,
        "height": stream.height,
        "fps": stream.fps,
        "default_audio": stream.audio_default,
        "ciphered": stream.ciphered,
        "dash_ready": stream.dash_ready(),
    });
    if with_url {
        value["url"] = json!(stream.url.as_str());
    }
    value
}
