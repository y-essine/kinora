# `kstream` — Kinora's direct YouTube stream lookup

`kstream` is the library behind Kinora's fast playback, plus the lab binary we
use to test it. It replaces yt-dlp on the hot path with one direct HTTP request
to YouTube's InnerTube API, made the way the stock iOS/Android YouTube clients
make it.

```
yt-dlp (old path):   ~5-10 s per track   (Python + JavaScript runtime + signature challenge)
kstream (new path):  ~0.2-0.5 s per track (one POST, direct CDN links)
```

No Chromium, no headless browser, no JavaScript engine, no PO token and — for
playback — no account cookies.

## Why this works

YouTube's `player` response depends on the client named in the request
context. The iOS client still receives plain `streamingData.adaptiveFormats[]`
entries with a direct `url` field: signed CDN links that need no signature
deciphering. The web client instead returns `signatureCipher` and wants a PO
token (BotGuard), which is where yt-dlp's JavaScript runtime and the 403s come
from. Pretending to be the iOS client avoids both.

The client versions in `src/profile.rs` are pinned on purpose: they are the
newest ones that still return direct URLs. Newer iOS versions answer `OK` with
only `serverAbrStreamingUrl` (no per-format URLs), which is a different and much
larger protocol. `android` and `android_vr` are fallbacks for the day YouTube
retires the pinned iOS version.

## The 1 MiB wall

The iOS/Android URLs are **not a full playback source**. Without a PO token,
YouTube serves exactly the first megabyte of a URL: `Range: bytes=0-1023`
answers 206, but any range that starts above zero — or a range larger than
1 MiB — answers 403. A DASH player that fetches fragments therefore dies after
about 13 s of video (or ~60 s of 130 kbit/s audio): the first fragments play,
then every later range is refused.

The web/embedded clients require a PO token and a `signatureTimestamp` (`sts`).
With both, the anonymous `web_embedded` client returns an **HLS master**, but
its variant playlists carry an **`n` signature** that must be transformed with
YouTube's JavaScript player; that is the 5-10 s Node/JS step yt-dlp does.

So the app uses the direct lookup as a **preview**, not as the whole stream:

- the preview manifest contains only the lowest video rendition (144p) and one
  audio rendition, so its 1 MiB lasts as long as possible;
- at the same time, `kinora-prepare` (yt-dlp) builds the reliable HLS stream;
- when the preview hits the wall, the player switches to the reliable HLS at
  the current position; the DJ's next track waits for it before warming, so
  the 5-10 s run happens while the current track is still playing.

The true no-yt-dlp path is a **JS `n`-sig solver** (RustyPipe's QuickJS
deobfuscator, or a small Node helper) applied to the anonymous `web_embedded`
HLS. That is the next step if the preview is not enough; it does not need a
browser or an account.

## Account safety

The playback lookup is **anonymous**:

- no `Cookie` header, no `SAPISIDHASH`, no account visitor data;
- the request cannot be tied to the user's Google account, so it cannot get the
  account flagged;
- the account is still used for Home / Up next / subscriptions, and those
  requests are made to look like the user's browser (`X-YouTube-Client-Name`,
  `X-YouTube-Client-Version`, `Referer`, `Sec-Fetch-*`, cookies and
  `SAPISIDHASH`, plus a stable visitor id).

If both the direct lookup and RustyPipe fail, Kinora falls back to yt-dlp. Only
the last-resort `signed_in_playback_uri` uses the account's cookies for media,
and it logs a warning when it does. That path is only reached when everything
anonymous failed.

**Watch history.** The `player` response also carries the two `s.youtube.com`
stats URLs a browser uses to mark a video watched. Kinora sends those two GETs
with the account's cookies and visitor id (`account::mark_watched`), so the
account sees the same watch-history traffic its browser would send — and no
Python process is started per video. If a video was played through the old
path, it falls back to `yt-dlp --mark-watched`. This is the part to verify live
on the first run at home: play one video, wait 30 s, and check YouTube's
history.

## The lab binary

```sh
cargo build -p kstream            # target/debug/kstream
./target/debug/kstream help
```

The binary never touches Kinora's cache or settings. It uses
`$XDG_CACHE_HOME/kstream` unless `KSTREAM_CACHE` says otherwise.

### `probe` — what each client answers, and how fast

```sh
kstream probe dQw4w9WgXcQ --formats --speed
kstream probe dQw4w9WgXcQ --profile all
```

For each profile it prints the lookup time, playability, how many audio/video
formats came back, the HLS availability, and (with `--speed`) the time to the
first byte and the throughput of a 256 KiB range request to the best audio URL.

`--speed` is deliberately small. The googlevideo CDN can be slow on one network
and fast on another; measure it on the connection you actually use.

### `resolve` — write the manifest Kinora would hand Clapper

```sh
kstream resolve dQw4w9WgXcQ                  # ~/.cache/kstream/manifests/<id>.mpd
kstream resolve dQw4w9WgXcQ --audio          # <id>.audio.mpd (the DJ's path)
kstream resolve dQw4w9WgXcQ --json           # metadata, no signed URLs
kstream resolve dQw4w9WgXcQ --direct         # print the audio URL instead
```

The manifest is a local file with `BaseURL` pointing at the signed CDN URL and
`SegmentBase` ranges for the init and index segments. It is a few hundred bytes;
building it costs microseconds.

### `play` — A/B against yt-dlp

```sh
kstream play dQw4w9WgXcQ --audio             # kstream + mpv
kstream play dQw4w9WgXcQ --audio --with-yt-dlp
```

`KSTREAM_PLAYER` picks another player (default: `gst-play-1.0` when it is
installed, else `mpv`). GStreamer is what the app uses, and it plays the local
DASH manifest. mpv's libav DASH demuxer answers these iOS URLs with 403 for its
range requests, so it is only the fallback. The command prints the time from
start to a playable URI, so the difference is visible before the player opens.

### `bench` — repeated lookups

```sh
kstream bench dQw4w9WgXcQ kJQP7kiw5Fk --rounds 3 --speed
```

`bench` invalidates the in-process cache before every round, so each line is a
real lookup. It sleeps 300 ms between requests and refuses more than 30 lookups
without `--yes`; keep benchmarks small.

### `diag` / `cache clear`

```sh
kstream diag          # profiles, cached visitor id, YouTube reachability
kstream cache clear   # remove the visitor id and manifests
```

`diag` is the only command that always contacts YouTube, even without a video.

## Reading the numbers

There are three different times, and they are easy to confuse:

1. **Lookup time** — the POST to `youtube.com/youtubei/v1/player`. This is what
   `probe`/`bench` print, and what the app shows as `kstream: prepared ...`.
2. **Time to first byte** — the first range request to `googlevideo.com`. It
   includes DNS/TLS to a CDN edge and is often 0.3-0.8 s on a fresh connection.
3. **Throughput** — how fast the CDN serves the media. It depends on the edge,
   the ISP and the time of day, not on `kstream`.

On 2026-11-23, from a connection where Cloudflare measured ~6 MB/s, the
googlevideo edge served audio at 38-120 KiB/s even for a URL extracted by
yt-dlp with a valid `n` parameter. That is a CDN/network property, not an
extraction bug; it is why the final benchmark has to run on the connection the
app will use. A 128 kbit/s audio stream needs only ~16 KiB/s, so even that edge
streams ahead of realtime; startup is dominated by the lookup and the first
buffer, not by the whole file.

## What it does not do

- **Direct DASH as a full stream**: not possible without a PO token (see *The
  1 MiB wall*); it is a preview, and the reliable HLS takes over.
- **DRM / age-restricted / private videos**: not supported; the caller falls
  back to yt-dlp (with the account, if connected).
- **Live streams**: the direct lookup returns an HLS manifest when YouTube
  offers one; otherwise the RustyPipe/yt-dlp path handles it. Live HLS is not
  turned into a DASH manifest.
- **TLS fingerprint (JA3/JA4) spoofing**: the HTTP client uses reqwest's native
  TLS, not Firefox's exact ClientHello. The account requests match the
  browser's headers, cookies and visitor id, which is what YouTube's InnerTube
  checks in practice. If YouTube ever starts rejecting non-browser TLS
  fingerprints, the next step is a `wreq`/BoringSSL impersonation client (it is
  a dependency swap, not a protocol change). It is not needed for the mobile
  client path: that path is a real shipped client, not a browser.

## Troubleshooting

| Symptom | What it means |
|---|---|
| `UNPLAYABLE: The page needs to be reloaded.` | YouTube wants a PO token for that client (usually the web client). Use `ios`; it is the default. |
| `OK but server-ABR only` | The pinned client version was retired. Add a newer/older version to `src/profile.rs` and check with `kstream probe --profile android_vr`. |
| `HTTP 403` on a media URL | The signed link expired, was used from another IP, or was rate-limited. The app re-resolves after its cache expires; the lab's `resolve` always gets a fresh URL. |
| `LOGIN_REQUIRED` / bot check | The IP is flagged. The app falls back to yt-dlp and, as a last resort, the account. Wait it out; do not loop `bench`. |
| Speed far below the connection | Check the CDN edge in the URL (`rr4---sn-...`) and test at another time. Compare with `kstream url <id> | xargs curl -r 0-1048575 -o /dev/null -w '%{speed_download}'`. |

## Files

| File | What |
|---|---|
| `src/profile.rs` | the client profiles (versions, UA, context) |
| `src/player.rs` | the `player` request, parsing, cache, fallback order |
| `src/model.rs` | `Playback` / `Stream` and stream selection |
| `src/dash.rs` | DASH and audio-only manifest generation |
| `src/visitor.rs` | the stable visitor id, shared with the account requests |
| `src/bin/kstream.rs` | the lab CLI |

### Measured on 2026-11-24 (home connection)

`dev/stream-bench.sh dQw4w9WgXcQ`:

| | kstream | yt-dlp |
|---|---|---|
| cold lookup | **236 ms** | **5085 ms** |
| warm lookup | **124-129 ms** | — |
| first byte | **503 ms** | 41 ms, then **HTTP 403** |
| 256 KiB transfer | **213 ms** (~1.2 MiB/s after connect; 358 KiB/s including TTFB) | 0 B |

The yt-dlp URL was refused (403) by a plain `curl` range request: a web-client
media URL wants the request context it was issued for. That does not mean the
app's Clapper/yt-dlp fallback cannot play it, but it does show why the fallback
was painful: **5.1 s before a URL, versus 0.24 s cold / 0.13 s warm** from the
direct lookup. Those numbers make the fast preview instant; the reliable HLS
preparation is the 5-10 s yt-dlp run, hidden behind the current track.

**First in-app test (2026-11-24):** the lookup was 0.27 s, but the first
manifest stalled: its audio was WebM/Opus and GStreamer's DASH demuxer failed
on the Matroska init segment ("got eos and didn't receive a complete header
object"). The manifest builder now prefers **AAC/MP4** audio (Opus only when a
video has no AAC), and `gst-play-1.0` then played the same manifest to 100 %
buffered in ~1.5 s. Opus is still available for the raw direct URL path.
Then the 1 MiB cap showed up (see *The 1 MiB wall*), which is why the app now
treats that manifest as a preview and prepares the reliable HLS in parallel.

## First run at home (checklist)

1. `kstream diag` — visitor fetch and YouTube reachability.
2. `kstream probe <a music video> --formats --speed` — check `ios` answers
   `OK`, has direct URLs, and note the first-byte/throughput numbers.
3. `kstream bench <id> <id> --rounds 3 --speed` — lookup times, or
   `dev/stream-bench.sh <id> <id>` for kstream vs yt-dlp in one go.
4. `kstream play <id> --audio` and `kstream play <id> --audio --with-yt-dlp` —
   compare start to a playable URI.
5. `./dev/build.sh && ./dev/run.sh` with `RUST_LOG=kinora=info`, open a video,
   and look for `kstream: prepared ... in 0.xx s` followed by
   `Playing prepared ...`. No `Fast start failed` / `using yt-dlp` lines.
6. Start the DJ on a mix and watch the log: audio tracks should come from
   `kstream: prepared audio ...`, not `Prepared ... (audio) in 5.x s`.
7. Play one video with the account connected, wait 30 s, and check YouTube's
   history for the watch-history beacon (`Marked ... with the browser's
   watch-history beacon` in the log). If it did not appear, the fallback
   `yt-dlp --mark-watched` still runs.
