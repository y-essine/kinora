//! The DJ engine: a [`DjDriver`] over two decks, with no UI toolkit in it.
//!
//! This is the loop of the GTK frontend's `src/gui/dj.rs`, on the
//! [`Deck`] and [`Services`] contract instead of video pages:
//!
//! - while a track plays, the next one is prepared and held loaded and paused
//!   on the other deck (*warm*), and the transition is planned from the decks'
//!   real lengths, again on every tick, so a seek replans it by itself;
//! - at the planned start both fade on the equal-power curve times the master
//!   volume. The gains are worked out from the clock on every tick, so a late
//!   tick causes no jump;
//! - a cut (short or live tracks, crossfade 0) waits for the end of the track;
//! - Next and Previous are the same crossfade, asked for by hand;
//! - a track that cannot be prepared or loaded is dropped while the music goes
//!   on. Several in a row end the session in [`Phase::Error`], but only once
//!   what is playing has ended;
//! - the queue is topped up in the background;
//! - with "Match Beats", two steady tracks are blended bar on bar: the
//!   incoming one stretched to the outgoing tempo, or, for tempos 8 to 15 %
//!   apart, both meeting in the middle after the outgoing track's tempo ramp
//!   ([`RAMP_MOST`]). Tempos that cannot meet swap drops where the outgoing
//!   track's last build ends ([`SWAP_SHARE`]), else the outgoing track is
//!   echoed out.
//!   A blend never has both tracks singing in one bar: it is made shorter
//!   until the voices are apart, else the outgoing voice goes first
//!   ([`VOCAL_SHORTEST`], [`VOCAL_MIDS`]).
//!
//! [`DjDriver::tick`] never blocks: everything slow is a [`Services`] call
//! whose answer is polled. An answer belongs to the request that holds its
//! receiver and to a session's generation, so a late one has nowhere to land.
//!
//! # The session and the decks
//!
//! As in GTK, the session moves on when a transition *starts*
//! (`advance`/`skip`/`back`), not when it ends: from then on the queue no
//! longer holds the incoming track, so no edit of the queue can pull it from
//! under a running fade. The engine keeps what is heard itself ([`Heard`]);
//! [`Snapshot::current`] is that track until the fade is over, and
//! [`Snapshot::incoming`] the one on its way. If the incoming track fails or
//! a seek calls the fade off, the session is put back ([`DjEngine::unwind`]).

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use kinora_core::beats::{self, BeatGrid, BeatMatch, NoMatch, TrackBeats};

use crate::key::Key;
use kinora_core::dj::{
    DEFAULT_CROSSFADE, DjSeed, DjSession, MAX_CROSSFADE, RadioPage, RadioRequest, Track,
    TransitionPlan, equal_power, plan_transition,
};

use super::api::{
    self, BeatView, Command, Deck, DeckEvent, DeckRole, DeckState, DeckView, DjDriver, FADE_BAR_CHOICES,
    GridFrom, MIX_IN_BARS, Phase, Services, Shape, Snapshot, SyncView, TrackView, Transition, Energy, bars_for_plain, plain_fade_for,
};
use super::order::{self, Arranger};

/// The next track is got ready once the current one has been on for this long.
const WARM_AFTER: f64 = 3.0;
/// "Previous" within this many seconds of where a track came in goes back one
/// track; later it starts the track over.
const RESTART_AFTER: f64 = 3.0;
/// A track that played this long counts as working: the failures in a row
/// start again from zero.
const PROVEN_AFTER: f64 = 3.0;
/// This many tracks failing in a row end the session.
const MAX_FAILURES: u32 = 4;
/// Give up on a session, a stream, a load or a page of tracks after this long.
const REQUEST_TIMEOUT: f64 = 40.0;
/// After a failed request for more tracks, wait before asking again...
const REFILL_PAUSE: f64 = 15.0;
/// ...but not that long when the music has stopped for lack of tracks.
const STARVED_REFILL_PAUSE: f64 = 1.0;
/// How many of the next tracks are got ready ahead of time ([`order::AHEAD`]
/// of them while the queue is put in order: see [`DjEngine::arrange`]).
const PREFETCH: usize = 2;
/// A fade cut short (another change of track), or a deck brought back to full
/// volume, takes this long.
const CUT_SHORT: f64 = 0.15;

// ---- Start on the Beat ----

/// A warm track waits this long for its entry to be worked out before it
/// counts as ready (at its start).
const ENTRY_WAIT: f64 = 12.0;
/// A track asked for by hand waits only this long for it.
const ENTRY_WAIT_NOW: f64 = 0.4;
/// A deck that does not get to its entry in this long plays from where it is.
const ENTRY_SEEK_TIMEOUT: f64 = 2.5;
/// A deck this close to its entry is there, in seconds.
const ENTRY_THERE: f64 = 0.25;

// ---- Beat matching ----

/// The outgoing beats are asked for this long before the planned fade.
const GRID_AHEAD: f64 = 20.0;
/// How much of the outgoing track they are read from, in seconds.
const GRID_WINDOW: f64 = 12.0;
/// A track shorter than this has too little to find its beats in.
const SHORTEST_TAIL: f64 = 5.0;
/// Beats read for a stretch this close to where the fade starts still count.
const GRID_FRESH: f64 = 4.0;
/// A fade waits this long, at most, for beats that have not arrived.
const BEATS_WAIT: f64 = 0.6;
/// After a matched fade, the track goes back to its own tempo over this
/// many of its bars at least, and by this much of its tempo a bar at most (on
/// average: the way back is smooth at both ends). A stretch of 8 % takes
/// twenty bars: in the four it took before, the tempo was heard to move.
const HOME_BARS: f64 = 8.0;
const HOME_PER_BAR: f64 = 0.004;
/// A bar of a track whose tempo is not known, for the way home (120 BPM).
const HOME_BAR: f64 = 2.0;
/// A held track that is let go later than this after its beat waits for the
/// next one instead (at most [`MOST_REHELD`] times).
const LET_GO_LATE: f64 = 0.015;
const MOST_REHELD: u8 = 3;
/// Half a tick: a beat due before the next tick is better taken on this one.
const LET_GO_EARLY: f64 = 0.01;
/// The incoming track is held at least this long, in seconds.
const SHORTEST_HOLD: f64 = 0.04;
/// The incoming track starts this many beats (a bar) before its cue, unheard:
/// a deck lands up to two of the sound server's blocks (about 20 ms each) late
/// when it starts, which its clock tells at once, and the bar puts it right
/// before anything is heard.
const PREROLL_BEATS: f64 = 4.0;
/// Unheard, beats this far apart are put right...
const PREROLL_FROM: f64 = 0.001;
/// ...by up to this much faster or slower (no one hears it).
const PREROLL_MOST: f64 = 0.08;
/// Heard (a fallback: the start was put right unheard), beats further apart
/// than this are nudged together, in seconds...
const NUDGE_FROM: f64 = 0.004;
/// ...by playing a little faster or slower, gently: by this much at most,
/// for about this long.
const NUDGE_MOST: f64 = 0.01;
const NUDGE_OVER: f64 = 1.0;
/// A tempo set now is heard about this much later.
const NUDGE_HEARD: f64 = 0.6;
/// A deck's clock is to be trusted to a millisecond once it has played for
/// this long (measured: from the first reading, 0.16 s in).
const CLOCK_SETTLES: f64 = 0.15;
/// How often the beats are compared during a fade.
const READ_EVERY: f64 = 0.05;
/// A rate is only sent to a deck when it changed by this much.
const RATE_STEP: f64 = 0.0005;

// ---- Phrases and the bass swap ----

/// A matched mix is set going this long (heard) before the bar it starts on,
/// so that the incoming track is held for that bar and lets go on it.
const PHRASE_LEAD: f64 = 1.0;
/// A fade by bars ends this long before the outgoing track does.
const END_MARGIN: f64 = 0.5;
/// Fades are this many bars: as set, or the one nearest the crossfade setting.
const FADE_BARS: [u32; 3] = [4, 8, 16];
/// A mix starts on a phrase when one ends this close (in bars) before the
/// latest bar it could start on; else on the last four-bar line.
const PHRASE_REACH: f64 = 8.0;
/// During a fade, the incoming track's bass is gone (below the isolator's
/// 250 Hz split) until the swap.
const BASS_CUT: f64 = -48.0;

/// How far under its line what is heard may fall in a blend (dB; see
/// [`DjEngine::step_level`]): a mix with a hole in it is not smooth.
const LEVEL_DIP: f64 = 4.0;

/// How far over its line a Smooth blend may rise (dB): the incoming track
/// does not come in with a loud part.
const LEVEL_OVER: f64 = 3.0;
/// Fades shorter than this keep both bass lines.
const BASS_SWAP_SHORTEST: f64 = 4.0;
/// The swap takes this long at most (a beat, when the beat is known).
const BASS_RAMP: f64 = 0.25;
/// A track taken out by filter (asked for by hand, or full to its end): a
/// high-pass rising from here to here over the second half of the fade.
const FILTER_FROM: f64 = 30.0;
const FILTER_TO: f64 = 1500.0;
/// A track's last fall (its outro) is where a mix goes only from this share
/// of the track on: an earlier one is a breakdown with more to come. Nor
/// does a mix by bars start before it: whatever the analysis says, a track
/// plays most of itself.
const EXIT_SHARE: f64 = 0.7;
/// A mix never brings the next track in past this share of it: a drop found
/// later than that comes in from its intro instead (not reached on the fade).
const ENTRY_SHARE: f64 = 0.3;
/// A mix that cannot match the beats echoes the outgoing track out: its
/// last beat of a bar sent into its echo, then only the echo, repeating on
/// the incoming beat over this many of them (the echo's tail, see
/// `mpv_deck::ECHO_TAPS`), while the incoming track comes in on its bar one.
const ECHO_BEATS: f64 = 8.0;

/// How loud the incoming track starts under an echo, rising to full over
/// [`ECHO_RISE_BEATS`]: in at once on its bar one, but not a slam.
const ECHO_IN_FROM: f64 = 0.55;
const ECHO_RISE_BEATS: f64 = 2.0;

/// An echo's send opens no sooner than this (seconds): its beat must be in
/// the outgoing chain first.
/// A bar this far under the track's loud bars (dB) is not echoed out: it is
/// fading (see [`Dj::echo_place`]).
const ECHO_LOUD: f64 = -6.0;
/// An incoming intro this much quieter (dB) than the outgoing track where it
/// is echoed out: the incoming track comes in on its drop (see
/// [`Dj::echo_drop`]).
const ECHO_QUIETER: f64 = 4.0;
const ECHO_SOONEST: f64 = 0.06;

// ---- Tempos too far apart to stretch one track ----

/// Tempos up to this far apart are still blended bar on bar: both tracks
/// meet in the middle. Before the blend the outgoing track moves to the
/// geometric middle tempo, alone; the incoming one comes in stretched by the
/// other half, which stays within [`beats::MAX_STRETCH`]; after the blend it
/// goes home slowly (see [`HOME_PER_BAR`]). Further apart, a half is more
/// than a track is stretched, and working DJs do not ride a tempo that far
/// either (Kim et al. 2020: 94.5 % of the tempo changes in real mixes are
/// under 10 %).
const RAMP_MOST: f64 = 0.15;
/// The outgoing track's tempo moves by about half a percent a bar at most,
/// on average over its ramp (and the hair more that lets half of a 15 % gap
/// fit in sixteen bars)...
const RAMP_PER_BAR: f64 = 0.0052;
/// ...so the ramp starts eight bars before the blend, or as many more eights
/// as that takes (sixteen, for a track at its own tempo): on a line of the
/// phrases the blend goes by.
const RAMP_PHRASE: f64 = 8.0;
/// The ramp is over this many bars before the blend. The incoming track
/// starts its unheard bar within them, so from there to the end of the blend
/// the outgoing tempo holds still: the bars are lined up, and the beats
/// followed, against one tempo, as in any other matched mix.
const RAMP_REST: f64 = 2.0;
/// A drop swap (tempos that cannot meet: the outgoing track is cut where its
/// last build or breakdown ends, on that downbeat, and the incoming track's
/// drop plays instead, at its own tempo) is only for a build that ends from
/// this share of the track on: an earlier one has too much music after it.
/// (The build before a last drop ends around two thirds of a track; what
/// is skipped is that drop and the outro.)
const SWAP_SHARE: f64 = 0.6;
/// The swap is a crossfade this short, over just before the downbeat: the
/// first hit of the drop is heard whole, and nothing of the outgoing
/// track's own downbeat under it. (A tick is 20 ms.)
const SWAP_FADE: f64 = 0.04;
const SWAP_EARLY: f64 = 0.05;
/// A swap lines the two tracks up like two beats this far apart (heard):
/// the cut in the one, the drop in the other.
const SWAP_SPAN: f64 = 60.0;

/// The rate at which a track of `out_bpm` meets one of `in_bpm` in the
/// middle (the geometric one: both are stretched by the same share), when
/// they are at most [`RAMP_MOST`] apart, beat for beat.
fn meeting_rate(out_bpm: f64, in_bpm: f64) -> Option<f64> {
    let apart = in_bpm / out_bpm;
    (apart.is_finite() && apart.max(1.0 / apart) <= 1.0 + RAMP_MOST).then(|| apart.sqrt())
}

/// How much of a track plays unheard before the drop it is swapped in on:
/// a bar, or the whole beats there are before it.
fn swap_preroll(shape: &Shape, drop: f64) -> f64 {
    ((drop - 0.02) / shape.beat()).floor().clamp(0.0, PREROLL_BEATS) * shape.beat()
}

/// A matched mix is a DJ's EQ blend over its fade (0 to 1), not a plain
/// crossfade: the incoming track comes in thin (its highs and mids down, its
/// bass out until the swap halfway) at 0.8 by a quarter and full by half; the
/// outgoing one stays full to halfway while its highs, then mids, go down,
/// then fades. (ClubCraft's, OpenMixing's and Vande Veire's curves agree.)
fn ramp(x: f64, from: f64, to: f64, start: f64, end: f64) -> f64 {
    start + (end - start) * ((x - from) / (to - from)).clamp(0.0, 1.0)
}

fn blend_in(x: f64) -> (f64, f64, f64) {
    let volume = if x < 0.25 { ramp(x, 0.0, 0.25, 0.0, 0.8) } else { ramp(x, 0.25, 0.5, 0.8, 1.0) };
    (volume, ramp(x, 0.25, 0.6, -10.0, 0.0), ramp(x, 0.0, 0.5, -12.0, 0.0))
}

fn blend_out(x: f64) -> (f64, f64, f64) {
    (ramp(x, 0.5, 1.0, 1.0, 0.0), ramp(x, 0.5, 0.9, 0.0, -10.0), ramp(x, 0.25, 0.75, 0.0, -15.0))
}

// ---- Two voices ----
//
// Two voices over each other is the clash a listener hears first, so a blend
// never has both tracks singing in the same bar (see `Shape::sung`). One
// track singing over the other's instrumental is what a blend is for: it is
// left alone. The choices, in order:
//
// 1. the blend as planned, when no bar of it has both voices;
// 2. a blend half as long, and half of that (see [`VOCAL_SHORTEST`]). It
//    ends where the planned one would (the incoming drop still lands on the
//    outgoing track's exit), so it starts later in both tracks: past the
//    outgoing voice's last bars, and over less of the incoming intro;
// 3. the blend as planned, with the outgoing voice taken out early (see
//    [`VOCAL_MIDS`]) for the incoming one.

/// The fewest bars a blend is shortened to, to keep two voices apart.
const VOCAL_SHORTEST: f64 = 4.0;
/// When no length keeps them apart, the outgoing track's mids (its voice) go
/// down to this, in dB, over this first share of the fade: gone as the
/// incoming track's own mids start to come up (see [`blend_in`]).
const VOCAL_MIDS: f64 = -24.0;
const VOCAL_MIDS_BY: f64 = 0.25;

/// The outgoing track's mids over a fade (0 to 1) that takes its voice out early.
fn mids_out_early(x: f64) -> f64 {
    ramp(x, 0.0, VOCAL_MIDS_BY, 0.0, VOCAL_MIDS)
}

/// Whether both tracks sing in one of the `bars` bars a blend has them
/// together: the outgoing one from `at`, the incoming one from `start` (its
/// first `looped` seconds played twice).
fn both_sing(out: &Shape, at: f64, inn: &Shape, start: f64, looped: Option<f64>, bars: f64) -> bool {
    (0..(bars - 0.05).ceil().max(0.0) as usize).any(|bar| {
        let middle = bar as f64 + 0.5;
        let into = middle * inn.bar();
        let into = looped.filter(|looped| into >= *looped).map_or(into, |looped| into - looped);
        out.sung_at(at + middle * out.bar()) && inn.sung_at(start + into)
    })
}

/// Where a blend of `fade` seconds (of `out`, `length` seconds long) can
/// go in it, the first choice first: where it starts, how long it takes
/// there, and whether the track is filtered out. Never from before
/// [`EXIT_SHARE`] of the track.
///
/// Smooth: ending on its last phrase, so that the incoming drop lands
/// as it leaves, over its outro when it has one (four bars at least, from
/// where it last falls from full): the incoming intro under the outgoing
/// outro. An outro shorter than the fade does not shorten it: the blend
/// starts before the outro, under the outgoing track's last full bars
/// (a short blend is sudden, and the outgoing track gone before the
/// incoming drop leaves a hole). Punchy: ending where it falls into its
/// outro (the incoming drop takes over there). Either way, else: ending
/// on its last phrase (or four-bar line) before its end, filtered out.
fn blend_places(out: &Shape, length: f64, fade: f64, energy: Energy) -> [Option<(f64, f64, bool)>; 2] {
    let bar = out.bar();
    let latest = length - END_MARGIN;
    let earliest = length * EXIT_SHARE;
    let exit = out.exit.filter(|exit| *exit <= latest && *exit >= earliest);
    let last = {
        let four = out.bars_before(latest, 4);
        if out.phrase_bars >= 4 {
            let phrase = out.bars_before(latest, out.phrase_bars);
            if latest - phrase <= PHRASE_REACH * bar { phrase } else { four }
        } else {
            four
        }
    };
    let first = match energy {
        Energy::Punchy => exit.map(|exit| (exit - fade, fade, false)),
        Energy::Smooth => exit.and_then(|exit| (last - exit >= 4.0 * bar - 0.01).then_some((last - fade, fade, false))),
    };
    [first, Some((last - fade, fade, true))].map(|place| place.filter(|(at, _, _)| *at >= earliest - 0.01))
}

/// What keeping two voices apart needs to know of the outgoing track while
/// the next one is got ready.
#[derive(Clone, Copy)]
struct VoiceRoom {
    out: Shape,
    /// How long it is, and where a blend goes in it (see [`blend_places`]).
    length: f64,
    energy: Energy,
    /// A blend can still start after this place of it.
    ahead: f64,
    /// The bars a fade is set to.
    set: f64,
}

impl VoiceRoom {
    /// Whether a blend that brings `inn` in `bars` bars before its drop (see
    /// [`Shape::mix_in`]; `cap`: and is no longer than them) has both tracks
    /// singing in one bar.
    fn clash(&self, inn: &Shape, entry: f64, bars: f64, cap: bool) -> bool {
        let (start, looped, lead) = inn.mix_in(entry, bars);
        let fade = lead.unwrap_or(if cap { self.set.min(bars) } else { self.set });
        let bar = self.out.bar();
        let place = blend_places(&self.out, self.length, fade * bar, self.energy)
            .into_iter()
            .flatten()
            .find(|(at, _, _)| *at > self.ahead && *at > 0.0);
        place.is_some_and(|(at, fade, _)| both_sing(&self.out, at, inn, start, looped, fade / bar))
    }

    /// How many bars before its drop `inn` comes in: `want`, or the first
    /// half or quarter of it (not under [`VOCAL_SHORTEST`]) that keeps the
    /// two voices apart, and then whether the blend is cut to that. None
    /// does: `want`. A shorter blend chosen before (`kept`) stays while it
    /// keeps them apart: once the longer one's start is past, that one
    /// would be looked at on another ending, and seem fine.
    fn bars(&self, inn: &Shape, entry: f64, want: f64, kept: Option<f64>) -> (f64, Option<f64>) {
        if let Some(kept) = kept.filter(|kept| *kept < want && !self.clash(inn, entry, *kept, true)) {
            return (kept, Some(kept));
        }
        if !self.clash(inn, entry, want, false) {
            return (want, None);
        }
        let mut bars = want / 2.0;
        while bars >= VOCAL_SHORTEST {
            if !self.clash(inn, entry, bars, true) {
                return (bars, Some(bars));
            }
            bars /= 2.0;
        }
        (want, None)
    }
}

/// Keys found with less of a margin than this are left out of a mix's choices.
pub(super) const KEY_SURE: f64 = 0.02;

/// How many bars a mix may overlap two keys: as set when they go together
/// (the same, relative, a step round the Camelot wheel), at most eight for a
/// looser match (an energy lift, a diagonal step) and for a clash: a clash
/// keeps the incoming mids down instead (see [`keys_clash`]): four bars
/// were sudden. Either key unsure: as set.
fn key_bars(set: f64, out: Option<(Key, f64)>, inn: Option<(Key, f64)>) -> f64 {
    match (out.filter(|key| key.1 >= KEY_SURE), inn.filter(|key| key.1 >= KEY_SURE)) {
        (Some((out, _)), Some((inn, _))) if out.compatibility(inn) < 0.9 => set.min(MIX_IN_BARS),
        _ => set,
    }
}

/// Two sure keys that do not go together: their harmonies (the mids) are
/// kept apart in a blend.
fn keys_clash(out: Option<(Key, f64)>, inn: Option<(Key, f64)>) -> bool {
    match (out.filter(|key| key.1 >= KEY_SURE), inn.filter(|key| key.1 >= KEY_SURE)) {
        (Some((out, _)), Some((inn, _))) => out.compatibility(inn) < 0.4,
        _ => false,
    }
}

/// Every track is brought to this loudness (LUFS, about the quietest of club
/// masters: measured -4 to -9 on a deep house session): a louder one is turned
/// down, by this much at most; a quieter one is left (the decks cannot go over
/// full volume).
const LOUDNESS_TARGET: f64 = -9.0;
const LOUDNESS_MOST_DOWN: f64 = 12.0;
/// A heard track's level moves to its loudness this fast (dB a second); one
/// not heard yet moves at once.
const LOUDNESS_GLIDE: f64 = 3.0;
/// A track's whole analysis is looked for this often until it is there.
const SHAPE_EVERY: f64 = 1.0;

/// A request to [`Services`] under way, for one session.
struct Ask<T> {
    generation: u64,
    answer: Receiver<T>,
}

enum Answer<T> {
    Waiting,
    Ready(T),
    /// The other side is gone, or this request is of an old session.
    Lost,
}

impl<T> Ask<T> {
    fn poll(&self, generation: u64) -> Answer<T> {
        if self.generation != generation {
            return Answer::Lost;
        }
        match self.answer.try_recv() {
            Ok(value) => Answer::Ready(value),
            Err(TryRecvError::Empty) => Answer::Waiting,
            Err(TryRecvError::Disconnected) => Answer::Lost,
        }
    }
}

/// What a deck said since the last tick. An event its state contradicts is
/// about what it held before (or a seek since), and is left out: `Ended` and
/// `Failed` count from the state itself, with the event giving the reason.
#[derive(Default)]
struct Seen {
    loaded: bool,
    ended: bool,
    failed: Option<String>,
}

fn read<D: Deck>(deck: &mut D) -> Seen {
    let events = deck.poll_events();
    let state = deck.state();
    let mut seen = Seen {
        ended: state == DeckState::Ended,
        ..Seen::default()
    };
    for event in events {
        match event {
            DeckEvent::Loaded => {
                seen.loaded |= matches!(state, DeckState::Paused | DeckState::Playing);
            }
            DeckEvent::Failed(why) if state == DeckState::Failed => seen.failed = Some(why),
            DeckEvent::Failed(_) | DeckEvent::Ended => {}
        }
    }
    if state == DeckState::Failed && seen.failed.is_none() {
        seen.failed = Some("the player failed".to_owned());
    }
    seen
}

fn seconds(value: f64) -> Duration {
    if value.is_finite() && value > 0.0 {
        Duration::from_secs_f64(value.min(1e9))
    } else {
        Duration::ZERO
    }
}

fn length_of(track: &Track) -> Option<f64> {
    track.duration.map(|d| d.as_secs_f64())
}

fn progress(at: f64, began: f64, fade: f64) -> f64 {
    if fade <= 0.0 {
        if at >= began { 1.0 } else { 0.0 }
    } else {
        ((at - began) / fade).clamp(0.0, 1.0)
    }
}

/// A track being got ready on the deck that is not heard.
struct Cue {
    track: Track,
    /// Asked for (Next, Previous, the first track, a cut): the session is on
    /// it already, and it takes over as soon as it is ready. Otherwise it is
    /// the session's next track, warm.
    now: bool,
    /// Asked for by hand (Next, Previous, a picked track): [`Self::now`]
    /// from the start, not from the session moving on to it.
    by_hand: bool,
    /// The first track of a session: it starts at its start.
    first: bool,
    /// When the stream, then the load, was asked for.
    asked: f64,
    prepare: Option<Ask<Result<String, String>>>,
    uri: Option<String>,
    load_sent: bool,
    loaded_at: Option<f64>,
    /// Where the deck is heard from (its cue).
    start: f64,
    /// It is held this long (of its own seconds) before [`Self::start`], and
    /// plays that unheard: see [`PREROLL_BEATS`].
    preroll: f64,
    /// It plays this much from [`Self::start`] twice (a short intro).
    looped: Option<f64>,
    /// Bars from its cue (loop included) to its drop: the fade, so that the
    /// drop lands where the outgoing track ends its part.
    lead: Option<f64>,
    /// Its blend is at most this many bars: shortened, to keep its voice and
    /// the outgoing track's apart (see [`VoiceRoom::bars`]).
    cap: Option<f64>,
    /// Told to go to [`Self::start`], at this time.
    seeking: Option<f64>,
    /// Waiting to hear where its entry is.
    waiting_entry: bool,
    beats_ask: Option<Ask<Option<TrackBeats>>>,
    beats_asked: bool,
    /// The last request also looked for the entry.
    beats_for_entry: bool,
    known: Option<TrackBeats>,
    /// A refused link was asked for again (once).
    retried: bool,
    /// The whole track's analysis, once it is there.
    shape: Option<Shape>,
    shape_seen: f64,
    /// Asked for by hand, mixed by bars: where in the outgoing track the mix
    /// goes (the next four-bar line) and its fade, once worked out.
    on_line: Option<Plan>,
}

impl Cue {
    fn new(
        track: Track,
        now: bool,
        first: bool,
        ask: Ask<Result<String, String>>,
        at: f64,
    ) -> Self {
        Self {
            track,
            now,
            by_hand: now,
            first,
            asked: at,
            prepare: Some(ask),
            uri: None,
            load_sent: false,
            loaded_at: None,
            start: 0.0,
            preroll: 0.0,
            looped: None,
            lead: None,
            cap: None,
            seeking: None,
            waiting_entry: false,
            beats_ask: None,
            beats_asked: false,
            beats_for_entry: false,
            known: None,
            retried: false,
            shape: None,
            shape_seen: f64::NEG_INFINITY,
            on_line: None,
        }
    }

    /// Loaded and resting where it should be, as far as that is known.
    fn usable(&self) -> bool {
        self.loaded_at.is_some() && self.seeking.is_none()
    }

    /// [`Self::usable`], and no longer waiting to hear about its entry.
    fn ready(&self, now: f64) -> bool {
        let Some(loaded) = self.loaded_at.filter(|_| self.seeking.is_none()) else {
            return false;
        };
        let wait = if self.now { ENTRY_WAIT_NOW } else { ENTRY_WAIT };
        !self.waiting_entry || now - loaded >= wait
    }
}

/// The beats of the track that is heard, for the stretch before a fade.
struct TailGrid {
    /// Where in the track that stretch ends.
    until: f64,
    ask: Option<Ask<Option<BeatGrid>>>,
    grid: Option<BeatGrid>,
}

/// The track on the live deck.
struct Heard {
    track: Track,
    uri: String,
    /// Where it came in.
    start: f64,
    since: f64,
    proven: bool,
    known: Option<TrackBeats>,
    /// The rate its deck is at.
    rate: f64,
    grid: Option<TailGrid>,
    shape: Option<Shape>,
    shape_seen: f64,
}

#[derive(Clone, Copy)]
enum Stage {
    /// The incoming track rests, until the beats are known.
    Waiting { since: f64 },
    /// It rests until its beats will land on the outgoing ones.
    Held { due: f64, reheld: u8 },
    /// Both play, on the curve.
    Running { began: f64 },
    /// An echo out: the incoming track rests until it starts, so that its
    /// bar one comes a beat of its own after the outgoing track's last beat
    /// (see [`DjEngine::echo_timing`]).
    Due { due: f64 },
}

/// A mix by bars: where in the outgoing track it starts, how long its fade
/// takes (heard), and whether the outgoing track is filtered out.
#[derive(Clone, Copy, Debug)]
struct Plan {
    at: f64,
    fade: f64,
    filter_out: bool,
    /// The outgoing track's tempo is ramped first: see [`RampPlan`].
    ramp: Option<RampPlan>,
}

/// The ramp a mix needs: the outgoing track reaches the rate `to` between
/// these two places of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RampPlan {
    to: f64,
    from_at: f64,
    to_at: f64,
}

/// A ramp under way on the live deck, for the mix into `track`. The rate
/// goes by where the track is, not by the clock: smooth in its beats, and a
/// pause holds it.
#[derive(Clone, Debug)]
struct Ramp {
    track: String,
    /// The rate the deck was at when it began.
    from: f64,
    plan: RampPlan,
    /// The tick the plan last asked for it: not asked for, it is dropped.
    seen: f64,
}

/// A nudge under way.
#[derive(Clone, Copy)]
struct Nudge {
    /// When to go back to the matched rate.
    until: Option<f64>,
    /// When it has been heard in full and the beats can be compared again.
    heard: f64,
    /// The rate the deck is at until [`Self::until`].
    rate: f64,
}

enum Decision {
    Wait,
    /// A plain crossfade, and why.
    Plain(SyncView),
    Match(BeatMatch),
}

fn no_match(why: NoMatch) -> SyncView {
    match why {
        NoMatch::OutOfRange(bpm) => SyncView::OutOfRange { bpm },
        NoMatch::TooFar(stretch) => SyncView::TooFar { stretch },
    }
}

/// The grid a track's fade in goes by when it starts at `start`, and which
/// of its analyses that is.
fn grid_from(known: &TrackBeats, start: f64) -> Option<(BeatGrid, GridFrom)> {
    let at_entry = known
        .entry
        .is_some_and(|entry| entry.start > 0.0 && (start - entry.start).abs() < 1.0);
    let from = if at_entry {
        GridFrom::Entry
    } else {
        GridFrom::Intro
    };
    known.grid_at(start).map(|grid| (grid, from))
}

/// The beat matching of one fade.
struct BeatSync {
    incoming: Option<BeatGrid>,
    arriving_in: Option<Ask<Option<TrackBeats>>>,
    /// What arrived for the incoming track, for its own fade later.
    known_in: Option<TrackBeats>,
    outgoing: Option<BeatGrid>,
    arriving_out: Option<Ask<Option<BeatGrid>>>,
    matched: Option<BeatMatch>,
    /// The incoming track plays at the matched rate from here on.
    matched_from: f64,
    let_go: Option<f64>,
    last_read: f64,
    readings: Vec<f64>,
    nudge: Option<Nudge>,
    error: Option<f64>,
    /// Both tracks' bars (one "beat" per bar), when both are known: the
    /// incoming track then lets go so that bar one lands on bar one.
    bars: Option<(BeatGrid, BeatGrid)>,
}

impl BeatSync {
    /// Are both tracks' beats there, and do the tempos match?
    fn decide(&mut self, generation: u64, from: f64, rate_out: f64, waited: f64) -> Decision {
        if self.incoming.is_none() {
            match self.arriving_in.as_ref().map(|ask| ask.poll(generation)) {
                Some(Answer::Ready(Some(known))) => {
                    self.arriving_in = None;
                    self.known_in = Some(known);
                    match known.grid_at(from).filter(BeatGrid::is_usable) {
                        Some(grid) => self.incoming = Some(grid),
                        None => return Decision::Plain(SyncView::NoBeatIn),
                    }
                }
                Some(Answer::Waiting) => {}
                Some(Answer::Ready(None)) => return Decision::Plain(SyncView::NoBeatIn),
                _ => return Decision::Plain(SyncView::Late),
            }
        }
        if self.outgoing.is_none() {
            match self.arriving_out.as_ref().map(|ask| ask.poll(generation)) {
                Some(Answer::Ready(Some(grid))) if grid.is_usable() => {
                    self.arriving_out = None;
                    self.outgoing = Some(grid);
                }
                Some(Answer::Waiting) => {}
                Some(Answer::Ready(_)) => return Decision::Plain(SyncView::NoBeatOut),
                _ => return Decision::Plain(SyncView::Late),
            }
        }
        let (Some(incoming), Some(outgoing)) = (self.incoming, self.outgoing) else {
            return if waited < BEATS_WAIT {
                Decision::Wait
            } else {
                Decision::Plain(SyncView::Late)
            };
        };
        match beats::match_tempo(outgoing.bpm, rate_out, incoming.bpm, beats::MAX_STRETCH) {
            Ok(matched) => Decision::Match(matched),
            Err(why) => Decision::Plain(no_match(why)),
        }
    }
}

/// A transition from the live deck to the other one.
struct Mix {
    track: Track,
    uri: String,
    start: f64,
    /// See [`Cue::preroll`].
    preroll: f64,
    /// See [`Cue::looped`].
    looped: Option<f64>,
    /// The outgoing track is taken out by a rising high-pass.
    filter_out: bool,
    /// The outgoing track is echoed out, on this beat (heard seconds).
    echo_out: Option<f64>,
    known: Option<TrackBeats>,
    /// How long the fade takes.
    fade: f64,
    /// A drop swap: nothing overlaps, and [`Self::sync`] lines up the cut
    /// and the drop, not beats (see [`SWAP_SPAN`]).
    cut: bool,
    stage: Stage,
    sync: Option<BeatSync>,
    /// Without [`Self::sync`]: why this is a plain crossfade.
    why: SyncView,
    /// The incoming deck's rate.
    rate: f64,
    /// The outgoing track has ended or failed.
    out_gone: bool,
    /// The incoming track's whole analysis.
    shape: Option<Shape>,
    /// When the bass lines swap, and over how long.
    swap: Option<(f64, f64)>,
    /// Both tracks sing in the blend: the outgoing track's mids go early
    /// (see [`VOCAL_MIDS`]).
    mids_early: bool,
    /// The outgoing and incoming gains last set (before trims and master):
    /// a mix cut short or called off goes on from them, not from a jump.
    gains: (f64, f64),
    /// Where the outgoing curves are (0 to 1): the blend's progress, or
    /// behind it while the incoming track is still too quiet (see
    /// [`DjEngine::step_level`]).
    out_x: f64,
    /// The most of its curve the incoming volume may be (see
    /// [`DjEngine::step_level`]).
    in_most: f64,
    /// The outgoing curves are waiting (behind the blend's progress).
    waiting: bool,
    /// Asked for by hand (Next, a track picked): no waiting for a bar.
    by_hand: bool,
}

/// A deck fading out quickly before it is stopped.
#[derive(Clone, Copy)]
struct Tail {
    deck: usize,
    from: f64,
    at: f64,
    /// How long it takes (seconds).
    over: f64,
}

struct Refill {
    request: RadioRequest,
    ask: Ask<Result<RadioPage, String>>,
    asked: f64,
}

/// See the module's documentation.
pub struct DjEngine<D: Deck> {
    decks: [D; 2],
    /// The deck of the track that is heard; the other one is for the next.
    live: usize,
    /// The gains last sent to the decks (`NAN`: unknown).
    gains: [f64; 2],
    /// Each deck's share for its track's loudness, and when it was last moved.
    trims: [f64; 2],
    trims_at: f64,
    /// The bass each deck was told, in dB.
    basses: [f64; 2],
    services: Arc<dyn Services>,
    clock: Box<dyn Fn() -> f64 + Send>,
    /// Counts sessions.
    generation: u64,
    session: Option<DjSession>,
    starting: Option<(Ask<Result<DjSession, String>>, f64)>,
    refill: Option<Refill>,
    refill_after: f64,
    heard: Option<Heard>,
    cue: Option<Cue>,
    mix: Option<Mix>,
    tail: Option<Tail>,
    /// The live deck comes back to full volume: from this share, since then.
    recover: Option<(f64, f64)>,
    /// The live deck goes back to its own tempo: from this rate, since
    /// then, over this long.
    ease: Option<(f64, f64, f64)>,
    /// The live deck moves to the tempo it will be mixed at.
    ramp: Option<Ramp>,
    paused: bool,
    paused_at: Option<f64>,
    master: f64,
    crossfade: f64,
    /// Mixes by bars last this many bars; `None`: the nearest to `crossfade`.
    fade_bars: Option<u32>,
    match_beats: bool,
    start_on_beat: bool,
    transition: Transition,
    /// Where in both tracks a matched mix goes.
    energy: Energy,
    dev_log: crate::devlog::Level,
    failures: u32,
    /// Too many tracks failed while one still plays: what to say when it ends.
    gave_up: Option<String>,
    error: Option<String>,
    beat: BeatView,
    /// What [`Services::coming`] was last told.
    told: Option<(Vec<String>, Vec<String>)>,
    /// Puts the next tracks in the order that mixes best (see [`order`]).
    arranger: Arranger,
}

impl<D: Deck> DjEngine<D> {
    pub fn new(deck_a: D, deck_b: D, services: Arc<dyn Services>) -> Self {
        let origin = Instant::now();
        Self::with_clock(deck_a, deck_b, services, move || {
            origin.elapsed().as_secs_f64()
        })
    }

    /// With `clock` (monotonic seconds) instead of the real time.
    pub fn with_clock(
        deck_a: D,
        deck_b: D,
        services: Arc<dyn Services>,
        clock: impl Fn() -> f64 + Send + 'static,
    ) -> Self {
        Self {
            decks: [deck_a, deck_b],
            live: 0,
            gains: [f64::NAN; 2],
            trims: [1.0; 2],
            trims_at: 0.0,
            basses: [0.0; 2],
            services,
            clock: Box::new(clock),
            generation: 0,
            session: None,
            starting: None,
            refill: None,
            refill_after: 0.0,
            heard: None,
            cue: None,
            mix: None,
            tail: None,
            recover: None,
            ease: None,
            ramp: None,
            paused: false,
            paused_at: None,
            master: 1.0,
            crossfade: DEFAULT_CROSSFADE.as_secs_f64(),
            fade_bars: None,
            match_beats: false,
            start_on_beat: false,
            transition: Transition::Auto,
            energy: Energy::Smooth,
            dev_log: crate::devlog::Level::default(),
            failures: 0,
            gave_up: None,
            error: None,
            beat: BeatView::default(),
            told: None,
            arranger: Arranger::default(),
        }
    }

    /// Tells the services which tracks are heard or on their way and which
    /// come after them (two, or more while they are put in order: their
    /// analyses are what the order goes by), when that changed.
    fn tell_services(&mut self) {
        let ahead = if self.match_beats { order::AHEAD } else { PREFETCH };
        let mut now: Vec<String> = Vec::new();
        for id in [
            self.heard.as_ref().map(|heard| &heard.track.id),
            self.mix.as_ref().map(|mix| &mix.track.id),
            self.cue.as_ref().filter(|cue| cue.now).map(|cue| &cue.track.id),
        ]
        .into_iter()
        .flatten()
        {
            if !now.contains(id) {
                now.push(id.clone());
            }
        }
        let next: Vec<String> = self.session.as_ref().map_or_else(Vec::new, |session| {
            session
                .upcoming()
                .iter()
                .map(|track| track.id.clone())
                .filter(|id| !now.contains(id))
                .take(ahead)
                .collect()
        });
        let told = (now, next);
        if self.told.as_ref() != Some(&told) {
            self.services.coming(&told.0, &told.1);
            self.told = Some(told);
        }
    }

    /// While "Match Beats" is on, the next few tracks are kept in the order
    /// that mixes best (see [`order`]), again whenever a track changes, an
    /// analysis arrives or the queue does. The next track stays next once it
    /// is being got ready: what is on the other deck is never swapped.
    fn arrange(&mut self, now: f64) {
        if !self.match_beats {
            return;
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let cued = self
            .cue
            .as_ref()
            .is_some_and(|cue| !cue.now && session.peek_next().is_some_and(|next| next.id == cue.track.id));
        self.arranger.arrange(session, self.services.as_ref(), cued, now);
    }

    fn other(&self) -> usize {
        1 - self.live
    }

    fn ask<T>(&self, answer: Receiver<T>) -> Ask<T> {
        Ask {
            generation: self.generation,
            answer,
        }
    }

    // ---- The decks ----

    /// Stop a deck and forget what it said.
    fn clear(&mut self, deck: usize) {
        self.decks[deck].stop();
        let _ = self.decks[deck].poll_events();
        self.gains[deck] = f64::NAN;
        // (A deck's bass is back to 0 with its next load.)
        self.basses[deck] = 0.0;
    }

    fn set_bass(&mut self, deck: usize, db: f64) {
        // (In half-dB steps: a ramp is a few dozen commands, and ends on its mark.)
        let db = (db * 2.0).round() / 2.0;
        if self.basses[deck] != db {
            self.basses[deck] = db;
            self.decks[deck].set_bass(db);
        }
    }

    /// Both bass lines back, after a mix that was cut short or called off.
    fn bass_home(&mut self) {
        self.set_bass(0, 0.0);
        self.set_bass(1, 0.0);
        // (And any filter or echo off.)
        for deck in 0..2 {
            self.decks[deck].set_filter(None);
            self.decks[deck].set_echo(0.0, 1.0);
            self.decks[deck].set_eq(0.0, 0.0);
        }
    }

    /// Asks for the whole analysis of the heard and the next track until it
    /// is there (it comes once the file is downloaded and read).
    fn refresh_shapes(&mut self, now: f64) {
        let services = self.services.clone();
        if let Some(heard) = self.heard.as_mut()
            && heard.shape.is_none()
            && now - heard.shape_seen >= SHAPE_EVERY
        {
            heard.shape_seen = now;
            heard.shape = services.shape_of(&heard.track.id);
        }
        if let Some(cue) = self.cue.as_mut()
            && cue.shape.is_none()
            && now - cue.shape_seen >= SHAPE_EVERY
        {
            cue.shape_seen = now;
            cue.shape = services.shape_of(&cue.track.id);
        }
    }

    /// Both tracks' analyses, when both are steady and their tempos match
    /// beat for beat (not at half or double).
    fn steady_pair(&self, incoming: Option<Shape>) -> Option<(Shape, Shape, BeatMatch)> {
        let heard = self.heard.as_ref()?;
        let (out, inn) = (heard.shape.filter(Shape::is_steady)?, incoming.filter(Shape::is_steady)?);
        let matched = beats::match_tempo(out.bpm, heard.rate, inn.bpm, beats::MAX_STRETCH).ok()?;
        (matched.multiple == 1.0).then_some((out, inn, matched))
    }

    /// The fade by bars as set (or nearest the crossfade setting), in
    /// seconds of the outgoing track, for bars of `bar` seconds heard at `rate`.
    fn fade_by_bars(&self, bar: f64, rate: f64) -> Option<f64> {
        if let Some(bars) = self.fade_bars {
            return (bars > 0).then(|| f64::from(bars) * bar);
        }
        let wanted = self.crossfade * rate / bar;
        FADE_BARS
            .into_iter()
            .min_by(|a, b| (f64::from(*a) / wanted).ln().abs().total_cmp(&(f64::from(*b) / wanted).ln().abs()))
            .map(|bars| f64::from(bars) * bar)
    }

    /// A track asked for by hand, mixed by bars: on the outgoing track's
    /// first four-bar line that leaves time to get ready, with a fade by
    /// bars (four, when the longer one would outlast the track). `None`: no
    /// such plan; it is mixed at once, as before.
    /// How long (of the outgoing track's own seconds) the cue plays unheard
    /// before its fade: its pre-roll's beats, at the outgoing tempo.
    fn preroll_out(&self) -> f64 {
        let Some(cue) = self.cue.as_ref().filter(|cue| cue.preroll > 0.0) else {
            return 0.0;
        };
        self.steady_pair(cue.shape).map_or(0.0, |(out, inn, _)| cue.preroll / inn.beat() * out.beat())
    }

    fn line_plan(&self) -> Option<Plan> {
        if !self.match_beats || self.decks[self.live].state() != DeckState::Playing {
            return None;
        }
        let cue = self.cue.as_ref()?;
        let (out, _, _) = self.steady_pair(cue.shape)?;
        let rate = self.heard.as_ref().map_or(1.0, |heard| heard.rate);
        let length = self.decks[self.live].duration()?;
        let position = self.decks[self.live].position();
        let bar = out.bar();
        let earliest = position + PHRASE_LEAD * rate + self.preroll_out();
        let mut at = out.bars_before(earliest, 4);
        if at < earliest {
            at += 4.0 * bar;
        }
        let mut fade = self.lead_fade(bar, rate)?;
        if at + fade > length - END_MARGIN {
            fade = 4.0 * bar;
        }
        // (Asked for at any moment, likely in the middle of a part: the
        // outgoing track is filtered out.)
        (at + fade <= length - END_MARGIN).then_some(Plan { at, fade: fade / rate, filter_out: true, ramp: None })
    }

    /// The fade by bars, of the outgoing track's own seconds: as many bars
    /// as the cue takes to reach its drop (which then lands as the fade
    /// ends), else as set. `None`: set to cuts.
    fn lead_fade(&self, bar: f64, rate: f64) -> Option<f64> {
        let set = self.fade_by_bars(bar, rate)?;
        let cue = self.cue.as_ref();
        // (Shorter, when that keeps two voices apart.)
        let set = cue.and_then(|cue| cue.cap).map_or(set, |cap| set.min(cap * bar));
        Some(cue.and_then(|cue| cue.lead).map_or(set, |lead| lead * bar))
    }

    /// What the next track's blend is checked against for two voices (see
    /// [`VoiceRoom`]): only for a mix that is planned by phrases.
    fn voice_room(&self) -> Option<VoiceRoom> {
        let heard = self.heard.as_ref().filter(|_| self.match_beats)?;
        let out = heard.shape.filter(Shape::is_steady).filter(|out| out.sung.any())?;
        let deck = &self.decks[self.live];
        let length = deck.duration()?;
        let bar = out.bar();
        Some(VoiceRoom {
            out,
            length,
            energy: self.energy,
            ahead: deck.position() + 0.1 * heard.rate + self.preroll_out(),
            set: self.fade_by_bars(bar, heard.rate)? / bar,
        })
    }

    /// Where (in the outgoing track) and for how long (heard) a matched mix
    /// goes, by bars: a fade of 4, 8 or 16 bars that ends just before the
    /// track does, starting on a phrase when one is near, else on a four-bar
    /// line. `None`: no such plan, or too late for one.
    ///
    /// Tempos too far apart for the incoming track alone (see
    /// [`RAMP_MOST`]) get the same plan at the tempo both meet at, with the
    /// ramp that takes the outgoing track there first, when there is still
    /// the time for it. All of it is in places of the outgoing track, so the
    /// ramp moves nothing: the incoming drop still lands on the exit.
    fn phrase_plan(&self, position: f64, length: f64) -> Option<Plan> {
        let cue = self.cue.as_ref()?;
        let heard = self.heard.as_ref()?;
        let (out, inn) = (heard.shape.filter(Shape::is_steady)?, cue.shape.filter(Shape::is_steady)?);
        // The rate the outgoing track is at during the blend: where its ramp
        // takes it, once one is under way; else the one it plays at, when the
        // incoming track can match that; else the middle of the two tempos.
        let under_way = self.ramp.as_ref().filter(|ramp| ramp.track == cue.track.id).map(|ramp| ramp.plan);
        let (rate, ramp_to) = match under_way {
            Some(ramp) => (ramp.to, Some(ramp.to)),
            None if self.steady_pair(cue.shape).is_some() => (heard.rate, None),
            None => {
                let to = meeting_rate(out.bpm, inn.bpm)?;
                (to, Some(to))
            }
        };
        let bar = out.bar();
        let fade = self.lead_fade(bar, rate)?;
        // Over the outgoing outro (smooth) or ending where it starts
        // (punchy), else on its last phrase, filtered out (see
        // [`blend_places`]). (Still ahead, with the time to get ready.)
        let ahead = position + 0.1 * heard.rate + self.preroll_out();
        blend_places(&out, length, fade, self.energy)
            .into_iter()
            .flatten()
            .map(|(at, fade, filter_out)| Plan { at, fade: fade / rate, filter_out, ramp: None })
            .filter(|plan| plan.at > ahead && plan.at > 0.0)
            .find_map(|plan| match ramp_to {
                None => Some(plan),
                Some(to) => {
                    let ramp = self.ramp_plan(plan.at, bar, position, heard.rate, to, under_way)?;
                    Some(Plan { ramp: Some(ramp), ..plan })
                }
            })
    }

    /// The ramp to the rate `to` for a blend from `at` of the outgoing track
    /// (bars of `bar` seconds, now at `position` and at `rate`): from eight
    /// bars before the blend, or as many more eights as [`RAMP_PER_BAR`]
    /// asks for, to [`RAMP_REST`] bars before it. The one `under_way` is
    /// kept while it ends there. Too late for its start, it begins where the
    /// track is if that still leaves it its bars. `None`: it does not.
    fn ramp_plan(&self, at: f64, bar: f64, position: f64, rate: f64, to: f64, under_way: Option<RampPlan>) -> Option<RampPlan> {
        let to_at = at - RAMP_REST * bar;
        if let Some(ramp) = under_way.filter(|ramp| (ramp.to_at - to_at).abs() < 0.05) {
            return Some(ramp);
        }
        let needed = (to / rate - 1.0).abs() / RAMP_PER_BAR;
        let bars = (RAMP_PHRASE * ((needed + RAMP_REST) / RAMP_PHRASE).ceil()).max(RAMP_PHRASE);
        let from_at = at - bars * bar;
        if position <= from_at {
            Some(RampPlan { to, from_at, to_at })
        } else {
            (to_at - position >= needed * bar).then_some(RampPlan { to, from_at: position, to_at })
        }
    }

    /// The ramp a plan asks for, started and kept: see [`Self::step_ramp`].
    fn keep_ramp(&mut self, plan: Option<RampPlan>, position: f64, now: f64) {
        let (Some(plan), Some(heard), Some(cue)) = (plan, self.heard.as_ref(), self.cue.as_ref()) else {
            return;
        };
        if position < plan.from_at {
            return;
        }
        match self.ramp.as_mut().filter(|ramp| ramp.track == cue.track.id && ramp.plan == plan) {
            Some(ramp) => ramp.seen = now,
            None => {
                crate::timing::note(
                    &cue.track.id,
                    "mix",
                    &format!(
                        "tempo ramp: the outgoing track from {:.4} to {:.4} of its tempo, between {:.3} and {:.3}",
                        heard.rate, plan.to, plan.from_at, plan.to_at
                    ),
                );
                self.ramp = Some(Ramp { track: cue.track.id.clone(), from: heard.rate, plan, seen: now });
                self.ease = None;
            }
        }
    }

    /// Where the outgoing track is cut for a drop swap into the cue, and the
    /// place of the cue (its drop) that plays from there: when the two
    /// tempos cannot be brought together (too far apart for a stretch and
    /// for a ramp, or a ramp's time is gone, or a track too unsteady for
    /// one), the outgoing track has a build or a breakdown that ends late
    /// in it and still ahead, and the incoming one has a drop. Better than
    /// an echo out: the build's tension is answered, on its downbeat, and no
    /// two tempos are ever heard together.
    ///
    /// Only for Auto mixes that are punchy: a swap is drop on drop.
    fn swap_plan(&self) -> Option<(f64, f64)> {
        if !self.match_beats || self.crossfade <= 0.0 || self.transition != Transition::Auto || self.energy != Energy::Punchy {
            return None;
        }
        let heard = self.heard.as_ref()?;
        let cue = self.cue.as_ref().filter(|cue| !cue.now && !cue.first)?;
        let (out, inn) = (heard.shape.filter(|shape| shape.bpm > 1.0)?, cue.shape.filter(|shape| shape.bpm > 1.0)?);
        let deck = &self.decks[self.live];
        let (position, length) = (deck.position(), deck.duration()?);
        let at = out.build_end.filter(|at| *at >= length * SWAP_SHARE && *at <= length - END_MARGIN)?;
        let drop = inn.drop.filter(|drop| drop.is_finite() && *drop >= 0.0)?;
        // (Tempos that a stretch brings together are blended, by bars or,
        // for an unsteady track, by the beats read around the fade.)
        if beats::match_tempo(out.bpm, heard.rate, inn.bpm, beats::MAX_STRETCH).is_ok() || self.phrase_plan(position, length).is_some() {
            return None;
        }
        // (Still ahead, with the time for the cue's unheard bar.)
        (at > position + (0.1 + swap_preroll(&inn, drop)) * heard.rate).then_some((at, drop))
    }

    /// Where an echo out of the outgoing track (`length` seconds long, at
    /// `position`) goes, when the two tempos cannot meet: the bar line its
    /// last beat leads into, and how long before it (of the track) the mix
    /// begins, so that the send opens on the beat before it. At its exit,
    /// else its last four-bar line; either way, back by four bars while the
    /// bar before is quiet (faded out: nothing to echo).
    fn echo_place(&self, position: f64, length: f64) -> Option<(f64, f64)> {
        let echo = match self.transition {
            Transition::Auto => self.match_beats,
            Transition::Echo => true,
            Transition::Blend | Transition::Filter => false,
        };
        if !echo || self.crossfade <= 0.0 {
            return None;
        }
        let heard = self.heard.as_ref()?;
        let cue = self.cue.as_ref().filter(|cue| !cue.now && !cue.first)?;
        let (out, inn) = (heard.shape.filter(|shape| shape.bpm > 1.0 && shape.bars_sure)?, cue.shape.filter(|shape| shape.bpm > 1.0)?);
        if beats::match_tempo(out.bpm, heard.rate, inn.bpm, beats::MAX_STRETCH).is_ok() {
            return None;
        }
        let (bar, latest, earliest) = (out.bar(), length - END_MARGIN, length * EXIT_SHARE);
        let mut at = out.exit.filter(|exit| (earliest..=latest).contains(exit)).unwrap_or_else(|| out.bars_before(latest, 4));
        let first = out.downbeat.rem_euclid(bar);
        while at - 4.0 * bar >= earliest {
            let before = (((at - first) / bar).round() as usize).checked_sub(1).and_then(|index| out.levels.bar(index));
            if before.is_none_or(|level| level >= ECHO_LOUD) {
                break;
            }
            at -= 4.0 * bar;
        }
        // (Past it already: the next bar line.)
        let lead = out.beat() + 0.5 * bar;
        if at - lead < position {
            at = out.bars_before(position + lead + bar, 1);
        }
        (at <= latest).then_some((at, lead))
    }

    /// Where the cue comes in on an echo out, when not over its intro: its
    /// drop, when the bars before it are [`ECHO_QUIETER`] dB quieter than
    /// the outgoing track where it is echoed (a level that falls, and stays
    /// down until the drop, is a hole; the drop on the echo is a DJ's cut).
    fn echo_drop(&self) -> Option<f64> {
        let deck = &self.decks[self.live];
        let (at, _) = self.echo_place(deck.position(), deck.duration()?)?;
        let out = self.heard.as_ref()?.shape?;
        let inn = self.cue.as_ref()?.shape.filter(|shape| shape.bpm > 1.0)?;
        let drop = inn.drop.filter(|drop| drop.is_finite() && *drop > 0.0)?;
        let level = |shape: &Shape, at: f64| {
            let bar = shape.bar();
            let index = ((at - shape.downbeat.rem_euclid(bar)) / bar).floor();
            (index >= 0.0).then(|| shape.levels.bar(index as usize)).flatten()
        };
        let out_level = level(&out, at - 0.5 * out.bar())?;
        let intro = (1..=8).filter_map(|bars| level(&inn, drop - (f64::from(bars) - 0.5) * inn.bar())).fold(None, |most: Option<f64>, level| Some(most.map_or(level, |most| most.max(level))))?;
        let dropped = level(&inn, drop + 0.5 * inn.bar())?;
        (intro < out_level - ECHO_QUIETER && dropped >= out_level - ECHO_QUIETER).then_some(drop)
    }

    /// The bass lines during a fade: the incoming one is down until the swap,
    /// then the outgoing one is.
    fn step_bass(&mut self, now: f64) {
        let Some(mix) = self.mix.as_ref() else {
            return;
        };
        let (Stage::Running { began }, Some((swap, ramp))) = (mix.stage, mix.swap) else {
            return;
        };
        // (On the outgoing curves' time: the bass lines swap as the
        // outgoing track leaves, see [`Self::step_level`].)
        let now = now.min(began + mix.out_x * mix.fade);
        let done = ((now - (swap - ramp)) / ramp).clamp(0.0, 1.0);
        let (live, other) = (self.live, self.other());
        self.set_bass(other, BASS_CUT * (1.0 - done));
        self.set_bass(live, BASS_CUT * done);
    }

    /// A matched mix's mids and highs, on both decks (see [`blend_in`]).
    fn step_eq(&mut self, now: f64) {
        let Some(mix) = self.mix.as_ref().filter(|mix| mix.sync.is_some() && mix.echo_out.is_none() && !mix.cut) else {
            return;
        };
        let Stage::Running { began } = mix.stage else {
            return;
        };
        let x = progress(now, began, mix.fade);
        let x_out = mix.out_x.min(x);
        let ((_, in_mid, in_high), (_, out_mid, out_high)) = (blend_in(x), blend_out(x_out));
        let out_mid = if mix.mids_early { out_mid.min(mids_out_early(x_out)) } else { out_mid };
        let (live, other) = (self.live, self.other());
        self.decks[other].set_eq(in_mid, in_high);
        self.decks[live].set_eq(out_mid, out_high);
    }

    /// A track echoed out: its first beat from the fade on goes into its
    /// echo, then nothing more of it but the echo.
    fn step_echo(&mut self, now: f64) {
        // (Waiting to start, its bar one is as far off as its pre-roll.)
        let Some((Some(beat), began)) = self.mix.as_ref().map(|mix| {
            let began = match mix.stage {
                Stage::Running { began } => Some(began),
                Stage::Due { due } => Some(due + mix.preroll / mix.rate.max(0.01)),
                _ => None,
            };
            (mix.echo_out, began)
        }) else {
            return;
        };
        let Some(began) = began else {
            return;
        };
        let into = now - began;
        // (The incoming bar one is `began`: the beat before it is sent.)
        let (send, dry) = if into < -beat { (0.0, 1.0) } else if into < 0.0 { (1.0, 1.0) } else { (0.0, 0.0) };
        let live = self.live;
        self.decks[live].set_echo(send, dry);
    }

    /// A track taken out by filter: over the second half of the fade, a
    /// high-pass rises (evenly in pitch) from [`FILTER_FROM`] to [`FILTER_TO`].
    fn step_filter(&mut self, now: f64) {
        let Some(mix) = self.mix.as_ref().filter(|mix| mix.filter_out) else {
            return;
        };
        let Stage::Running { began } = mix.stage else {
            return;
        };
        let done = progress(now, began, mix.fade);
        let hz = (done > 0.5).then(|| FILTER_FROM * (FILTER_TO / FILTER_FROM).powf((done - 0.5) * 2.0));
        let live = self.live;
        self.decks[live].set_filter(hz);
    }

    fn set_gain(&mut self, deck: usize, gain: f64) {
        let gain = (gain * self.trims[deck]).clamp(0.0, 1.0);
        // (`NAN` differs from everything: a deck of unknown gain is told.)
        if self.gains[deck] != gain {
            self.gains[deck] = gain;
            self.decks[deck].set_gain(gain);
        }
    }

    /// Each deck's share for its track's loudness (see [`LOUDNESS_TARGET`]),
    /// moved toward the track's own: gently while heard.
    fn step_trims(&mut self, now: f64) {
        let since = (now - self.trims_at).clamp(0.0, 1.0);
        self.trims_at = now;
        let (live, other) = (self.live, self.other());
        let incoming = self.mix.as_ref().map_or_else(|| self.cue.as_ref().and_then(|cue| cue.shape), |mix| mix.shape);
        let heard = self.heard.as_ref().and_then(|heard| heard.shape);
        for (deck, shape) in [(live, heard), (other, incoming)] {
            let wanted = shape.and_then(|shape| shape.loudness).map_or(0.0, |loudness| (LOUDNESS_TARGET - loudness).clamp(-LOUDNESS_MOST_DOWN, 0.0));
            let now_db = 20.0 * self.trims[deck].max(1e-6).log10();
            let silent = !(self.gains[deck] > 0.0);
            let db = if silent { wanted } else { now_db + (wanted - now_db).clamp(-LOUDNESS_GLIDE * since, LOUDNESS_GLIDE * since) };
            self.trims[deck] = 10f64.powf(db / 20.0);
        }
    }

    /// Send both decks the volume they should be at now.
    /// Rule zero of a blend: what is heard stays about as loud all through
    /// it, along a line (in dB) from the outgoing track's level as the
    /// blend began to the incoming track's level as it ends (from both
    /// tracks' bar levels, see [`Levels`], and what the EQ takes out).
    /// - Under the line by more than [`LEVEL_DIP`]: the outgoing track's
    ///   curves (volume, mids, highs, bass) wait, so that it leaves only as
    ///   fast as the incoming one builds. It never comes back up; what is
    ///   left of it at the end leaves over a bar, on the incoming drop
    ///   (see [`Self::finish_mix`]).
    /// - Over it by more than [`LEVEL_OVER`] (Smooth only): the incoming
    ///   track is held down, so that it never slams in with a loud part.
    ///
    /// Either track's levels not known: the curves as they are.
    fn step_level(&mut self, now: f64) {
        let at = self.paused_at.unwrap_or(now);
        let Some(mix) = self.mix.as_ref() else {
            return;
        };
        let Stage::Running { began } = mix.stage else {
            return;
        };
        let x = progress(at, began, mix.fade);
        let kept = self.level_kept(mix, began, at, x);
        if let Some(mix) = self.mix.as_mut() {
            (mix.out_x, mix.in_most) = match kept {
                Some((out_x, in_most)) => (out_x.max(mix.out_x).min(x), in_most),
                None => (x, 1.0),
            };
            mix.waiting = mix.out_x < x - 0.01;
        }
    }

    /// See [`Self::step_level`]: where the outgoing curves are, and the
    /// most the incoming volume may be.
    fn level_kept(&self, mix: &Mix, began: f64, at: f64, x: f64) -> Option<(f64, f64)> {
        if mix.sync.is_none() || mix.echo_out.is_some() || mix.cut {
            return None;
        }
        let (live, other) = (self.live, self.other());
        let heard = self.heard.as_ref()?;
        let (a, b) = (heard.shape?, mix.shape?);
        if !a.levels.any() || !b.levels.any() {
            return None;
        }
        let (a_at, b_at) = (self.decks[live].position(), self.decks[other].position());
        let (a_rate, b_rate) = (heard.rate.max(0.1), mix.rate.max(0.1));
        let a_began = a_at - (at - began) * a_rate;
        let b_ends = b_at + (began + mix.fade - at).max(0.0) * b_rate;
        let from = a.level_over(a_began - 4.0 * a.bar(), a_began)?;
        let to = b.level_over(b_ends, b_ends + 2.0 * b.bar())?;
        let (a_level, b_level) = (a.level_near(a_at)?, b.level_near(b_at)?);
        let power = |db: f64| 10f64.powf(db / 10.0);
        let bands = |bass: f64, mid: f64, high: f64| 10.0 * ((power(bass) + power(mid) + power(high)) / 3.0).log10();
        let (in_volume, in_mid, in_high) = blend_in(x);
        let b_power = power(b_level + bands(self.basses[other], in_mid, in_high));
        let a_power = |x_out: f64| {
            let (volume, mid, high) = blend_out(x_out);
            let mid = if mix.mids_early { mid.min(mids_out_early(x_out)) } else { mid };
            volume * volume * power(a_level + bands(self.bass_out(mix, began + x_out * mix.fade), mid, high))
        };
        let line = from + (to - from) * x;
        // The outgoing curves wait while what is heard would fall under the floor.
        let floor = power(line - LEVEL_DIP);
        let earliest = mix.out_x;
        let mut out_x = x;
        while out_x > earliest && a_power(out_x) + in_volume * in_volume * b_power < floor {
            out_x = (out_x - 0.01).max(earliest);
        }
        let mut in_most = 1.0;
        let ceiling = power(line + LEVEL_OVER);
        if self.energy == Energy::Smooth && a_power(out_x) + in_volume * in_volume * b_power > ceiling {
            let room = (ceiling - a_power(out_x)).max(0.0);
            in_most = ((room / b_power).sqrt() / in_volume.max(1e-3)).clamp(0.3, 1.0);
        }
        Some((out_x, in_most))
    }

    /// The outgoing bass (dB) at `t` on the swap ([`Mix::swap`]).
    fn bass_out(&self, mix: &Mix, t: f64) -> f64 {
        match mix.swap {
            Some((swap, ramp)) => BASS_CUT * ((t - (swap - ramp)) / ramp).clamp(0.0, 1.0),
            None => self.basses[self.live],
        }
    }

    fn push_gains(&mut self, now: f64) {
        self.step_trims(now);
        let master = self.master;
        let (live, other) = (self.live, self.other());
        if let Some(mix) = &self.mix {
            let (out, inc) = match mix.stage {
                Stage::Running { began } => {
                    let at = self.paused_at.unwrap_or(now);
                    let x = progress(at, began, mix.fade);
                    let gains = equal_power(x);
                    if mix.sync.is_some() && mix.echo_out.is_none() && !mix.cut {
                        (blend_out(mix.out_x.min(x)).0, blend_in(x).0 * mix.in_most)
                    } else {
                        // (Echoed out, the track's own level stays: its echo
                        // fades by itself. The incoming one is in from its
                        // bar one, rising a little.)
                        match mix.echo_out {
                            Some(beat) => {
                                let rise = ((at - began) / (ECHO_RISE_BEATS * beat)).clamp(0.0, 1.0);
                                (1.0, if at < began { 0.0 } else { ECHO_IN_FROM + (1.0 - ECHO_IN_FROM) * rise })
                            }
                            None => (gains.outgoing, gains.incoming),
                        }
                    }
                }
                _ => (1.0, 0.0),
            };
            if let Some(mix) = self.mix.as_mut() {
                mix.gains = (out, inc);
            }
            self.set_gain(live, out * master);
            self.set_gain(other, inc * master);
        } else if self.heard.is_some() {
            let share = match self.recover {
                Some((from, at)) => {
                    let done = (now - at) / CUT_SHORT;
                    if done >= 1.0 {
                        self.recover = None;
                        1.0
                    } else {
                        from + (1.0 - from) * done.max(0.0)
                    }
                }
                None => 1.0,
            };
            self.set_gain(live, share * master);
        }
    }

    fn step_tail(&mut self, now: f64) {
        let Some(tail) = self.tail else {
            return;
        };
        let done = (now - tail.at) / tail.over;
        if done >= 1.0 {
            self.clear(tail.deck);
            self.tail = None;
        } else {
            self.set_gain(tail.deck, tail.from * (1.0 - done.max(0.0)) * self.master);
        }
    }

    /// The live deck goes back to its own tempo, from wherever it is: over
    /// [`HOME_BARS`] of its bars, or as many more as [`HOME_PER_BAR`] asks for.
    fn ease_home(&mut self, now: f64) {
        self.ease = self.heard.as_ref().filter(|heard| (heard.rate - 1.0).abs() > 1e-6).map(|heard| {
            let bar = heard
                .shape
                .filter(|shape| shape.bpm > 1.0)
                .map(|shape| shape.bar())
                .or(heard.known.and_then(|known| known.grid_at(heard.start)).filter(BeatGrid::is_usable).map(|grid| 4.0 * grid.period()))
                .unwrap_or(HOME_BAR);
            let bars = ((heard.rate - 1.0).abs() / HOME_PER_BAR).max(HOME_BARS);
            (heard.rate, now, bars * bar)
        });
    }

    fn step_ease(&mut self, now: f64) {
        if self.paused || self.mix.is_some() || self.ramp.is_some() {
            return;
        }
        let (Some((from, began, over)), Some(heard)) = (self.ease, self.heard.as_mut()) else {
            return;
        };
        let done = ((now - began) / over).clamp(0.0, 1.0);
        // (Smooth at both ends.)
        let eased = done * done * (3.0 - 2.0 * done);
        let rate = if done >= 1.0 {
            1.0
        } else {
            from + (1.0 - from) * eased
        };
        if done >= 1.0 || (rate - heard.rate).abs() >= RATE_STEP {
            heard.rate = rate;
            self.decks[self.live].set_rate(rate);
        }
        if done >= 1.0 {
            self.ease = None;
        }
    }

    /// The live deck's tempo on its ramp: by where the track is, smooth at
    /// both ends, and held at the end until the mix begins. A ramp its plan
    /// no longer asks for (a seek, another next track, a setting) is
    /// dropped, and the track goes home from where it is; unless the next
    /// track was asked for by hand: it is mixed in a moment, at this tempo.
    fn step_ramp(&mut self, now: f64) {
        let Some(ramp) = self.ramp.as_ref() else {
            return;
        };
        let live = self.live;
        if self.paused || self.decks[live].state() != DeckState::Playing {
            return;
        }
        if ramp.seen != now {
            self.ramp = None;
            if !self.cue.as_ref().is_some_and(|cue| cue.now) {
                self.ease_home(now);
            }
            return;
        }
        let Some(heard) = self.heard.as_mut() else {
            return;
        };
        let RampPlan { to, from_at, to_at } = ramp.plan;
        let done = ((self.decks[live].position() - from_at) / (to_at - from_at).max(1e-6)).clamp(0.0, 1.0);
        let eased = done * done * (3.0 - 2.0 * done);
        let rate = if done >= 1.0 { to } else { ramp.from + (to - ramp.from) * eased };
        if (rate - heard.rate).abs() >= RATE_STEP || (done >= 1.0 && heard.rate != to) {
            heard.rate = rate;
            self.decks[live].set_rate(rate);
        }
    }

    // ---- Sessions ----

    /// Back to nothing, with the settings kept.
    fn reset(&mut self) {
        for deck in 0..2 {
            self.clear(deck);
            self.decks[deck].set_rate(1.0);
        }
        self.session = None;
        self.starting = None;
        self.refill = None;
        self.refill_after = 0.0;
        self.heard = None;
        self.cue = None;
        self.mix = None;
        self.tail = None;
        self.recover = None;
        self.ease = None;
        self.ramp = None;
        self.paused = false;
        self.paused_at = None;
        self.failures = 0;
        self.gave_up = None;
        self.error = None;
        self.beat = BeatView::default();
        self.arranger = Arranger::default();
    }

    fn start(&mut self, seed: DjSeed, now: f64) {
        self.reset();
        self.generation += 1;
        let ask = self.ask(self.services.start(seed));
        self.starting = Some((ask, now));
    }

    fn poll_start(&mut self, now: f64) {
        let Some((ask, asked)) = &self.starting else {
            return;
        };
        let answer = match ask.poll(self.generation) {
            Answer::Waiting if now - asked < REQUEST_TIMEOUT => return,
            Answer::Waiting => Err("no answer in time".to_owned()),
            Answer::Ready(answer) => answer,
            Answer::Lost => Err("the request was lost".to_owned()),
        };
        self.starting = None;
        match answer {
            Ok(mut session) => {
                let first = session
                    .current()
                    .cloned()
                    .or_else(|| session.advance().cloned());
                self.session = Some(session);
                match first {
                    Some(track) => self.cue_now(track, true, now),
                    None => self.fail("The DJ could not find music to play".to_owned()),
                }
            }
            Err(why) => self.fail(format!("The DJ could not start: {why}")),
        }
    }

    /// Stop the music and say why. The session is kept: Play or Next tries
    /// once more.
    fn fail(&mut self, message: String) {
        for deck in 0..2 {
            self.clear(deck);
        }
        self.heard = None;
        self.cue = None;
        self.mix = None;
        self.tail = None;
        self.recover = None;
        self.ease = None;
        self.ramp = None;
        self.gave_up = None;
        self.paused = false;
        self.paused_at = None;
        self.error = Some(message);
    }

    fn retry(&mut self) {
        if self.session.is_some() {
            self.error = None;
            self.failures = MAX_FAILURES - 1;
        }
    }

    fn poll_refill(&mut self, now: f64) {
        if let Some(refill) = &self.refill {
            let answer = match refill.ask.poll(self.generation) {
                Answer::Waiting if now - refill.asked < REQUEST_TIMEOUT => return,
                Answer::Waiting => Err("no answer in time".to_owned()),
                Answer::Ready(answer) => answer,
                Answer::Lost => Err("the request was lost".to_owned()),
            };
            let Some(refill) = self.refill.take() else {
                return;
            };
            let Some(session) = self.session.as_mut() else {
                return;
            };
            match answer {
                Ok(page) => {
                    session.extend(&refill.request, page);
                }
                Err(_) => {
                    session.fetch_failed(&refill.request);
                    let pause = if self.heard.is_some() {
                        REFILL_PAUSE
                    } else {
                        STARVED_REFILL_PAUSE
                    };
                    self.refill_after = now + pause;
                }
            }
            return;
        }
        if now < self.refill_after {
            return;
        }
        let Some(request) = self.session.as_ref().and_then(DjSession::refill_request) else {
            return;
        };
        let ask = self.ask(self.services.refill(request.clone()));
        self.refill = Some(Refill {
            request,
            ask,
            asked: now,
        });
    }

    // ---- Getting a track ready ----

    fn new_cue(&self, track: Track, now_flag: bool, first: bool, now: f64) -> Cue {
        let ask = self.ask(self.services.prepare(&track.id));
        Cue::new(track, now_flag, first, ask, now)
    }

    fn drop_cue(&mut self) {
        if let Some(cue) = self.cue.take()
            && cue.load_sent
        {
            self.clear(self.other());
        }
    }

    /// `track`, which the session is on, is to take over as soon as it is
    /// ready.
    fn cue_now(&mut self, track: Track, first: bool, now: f64) {
        if let Some(cue) = self.cue.as_mut()
            && cue.track.id == track.id
        {
            cue.now = true;
            cue.by_hand = true;
            return;
        }
        self.drop_cue();
        self.cue = Some(self.new_cue(track, true, first, now));
    }

    /// The session's next track is the one that is warm, or is got ready.
    fn ensure_warm(&mut self, now: f64) {
        let Some(heard) = &self.heard else {
            return;
        };
        if self.cue.as_ref().is_some_and(|cue| cue.now) {
            return;
        }
        let due = now - heard.since >= WARM_AFTER;
        let next = self
            .session
            .as_ref()
            .and_then(|session| session.peek_next().cloned());
        let same = match (&self.cue, &next) {
            (Some(cue), Some(next)) => cue.track.id == next.id,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.drop_cue();
        if due
            && self.gave_up.is_none()
            && let Some(next) = next
        {
            self.cue = Some(self.new_cue(next, false, false, now));
        }
    }

    /// One step of getting the cue ready; `Err`: it cannot be played.
    fn advance_cue(&mut self, seen: Seen, now: f64) -> Result<(), String> {
        let other = 1 - self.live;
        let generation = self.generation;
        let want_entry = self.start_on_beat;
        let want_beats = self.match_beats || want_entry;
        let tail_busy = self.tail.is_some();
        let snap_bars = self.match_beats;
        // (Eight bars before the drop, or sixteen for a long fade; shorter
        // for keys that do not go together.)
        let set_bars = self.fade_bars.filter(|bars| *bars > 0).map_or(MIX_IN_BARS, |bars| f64::from(bars).max(MIX_IN_BARS));
        let heard_key = self.heard.as_ref().and_then(|heard| heard.shape).and_then(|shape| shape.key);
        let cue_key = self.cue.as_ref().and_then(|cue| cue.shape).and_then(|shape| shape.key);
        let want_bars = key_bars(set_bars, heard_key, cue_key);
        let swap_on = self.swap_plan().map(|(_, drop)| drop).or_else(|| self.echo_drop());
        let voices = self.voice_room();
        // (No further in than [`ENTRY_SHARE`] of it.)
        let entry_cap = self
            .cue
            .as_ref()
            .and_then(|cue| cue.loaded_at.and_then(|_| self.decks[other].duration()).or_else(|| length_of(&cue.track)))
            .map(|length| length * ENTRY_SHARE);
        let Some(cue) = self.cue.as_mut() else {
            return Ok(());
        };

        if let Some(ask) = &cue.prepare {
            match ask.poll(generation) {
                Answer::Waiting if now - cue.asked < REQUEST_TIMEOUT => {}
                Answer::Waiting => return Err("its stream took too long".to_owned()),
                Answer::Ready(Ok(uri)) => {
                    cue.prepare = None;
                    cue.uri = Some(uri);
                }
                Answer::Ready(Err(why)) => return Err(why),
                Answer::Lost => return Err("its stream was not found".to_owned()),
            }
        }

        // (What the deck said is about this load only once it was sent.)
        if cue.load_sent && cue.loaded_at.is_none() {
            if let Some(why) = seen.failed {
                // A link on the internet that was refused: once more, and the
                // services give a stream that is not that link.
                let remote = cue.uri.as_deref().is_some_and(|uri| uri.starts_with("http"));
                if remote && !cue.retried {
                    cue.retried = true;
                    cue.load_sent = false;
                    cue.uri = None;
                    cue.asked = now;
                    self.services.refused(&cue.track.id);
                    cue.prepare = Some(Ask {
                        generation,
                        answer: self.services.prepare(&cue.track.id),
                    });
                    self.decks[other].stop();
                    let _ = self.decks[other].poll_events();
                    return Ok(());
                }
                return Err(why);
            }
            if seen.loaded {
                cue.loaded_at = Some(now);
                crate::timing::mark(&cue.track.id, "loaded");
            } else if now - cue.asked >= REQUEST_TIMEOUT {
                return Err("it took too long to load".to_owned());
            }
        } else if cue.load_sent
            && let Some(why) = seen.failed
        {
            return Err(why);
        }
        if !cue.load_sent
            && !tail_busy
            && let Some(uri) = cue.uri.clone()
        {
            cue.load_sent = true;
            cue.asked = now;
            crate::timing::mark(&cue.track.id, "load");
            self.decks[other].stop();
            let _ = self.decks[other].poll_events();
            self.decks[other].set_rate(1.0);
            self.decks[other].set_gain(0.0);
            self.gains[other] = 0.0;
            self.decks[other].load(&uri, 0.0);
        }

        // Its beats: the first track of a session has no fade to go by them.
        let want_entry = want_entry && !cue.first;
        if want_beats
            && !cue.first
            && cue.beats_ask.is_none()
            && (!cue.beats_asked || (want_entry && !cue.beats_for_entry))
            && let Some(uri) = &cue.uri
        {
            let answer =
                self.services
                    .track_beats(&cue.track.id, uri, want_entry, length_of(&cue.track));
            cue.beats_ask = Some(Ask { generation, answer });
            cue.beats_asked = true;
            cue.beats_for_entry = want_entry;
        }
        if let Some(ask) = &cue.beats_ask {
            match ask.poll(generation) {
                Answer::Waiting => {}
                Answer::Ready(known) => {
                    cue.known = known.or(cue.known);
                    cue.beats_ask = None;
                }
                Answer::Lost => cue.beats_ask = None,
            }
        }

        // "Start on the Beat": the loaded deck waits at the track's entry.
        if cue.loaded_at.is_some() {
            let wanted = if !want_entry {
                Some(0.0)
            } else if let Some(known) = &cue.known {
                Some(known.entry_start())
            } else if cue.beats_ask.is_some() {
                None
            } else {
                Some(0.0)
            };
            // On a bar start, when its bars are known, and over its intro,
            // never on its drop (see `Shape::mix_in`): a matched mix lets it
            // go on the outgoing track's bar.
            let mut cap = None;
            let (wanted, looped, lead) = match cue.shape.filter(Shape::is_steady) {
                // (A drop swap plays it from its drop.)
                _ if swap_on.is_some() => (swap_on, None, None),
                Some(shape) if snap_bars && !cue.first => match wanted {
                    Some(entry) => {
                        // (Over less of its intro, when that keeps its voice
                        // and the outgoing one apart.)
                        let (bars, shorter) = voices.filter(|_| !cue.now).map_or((want_bars, None), |room| room.bars(&shape, entry, want_bars, cue.cap));
                        cap = shorter;
                        let (at, looped, lead) = shape.mix_in(entry, bars);
                        match entry_cap {
                            // A drop that late: from its intro (where its
                            // drums come in), or the last four-bar line
                            // within the share; its drop is not reached on
                            // the fade.
                            Some(most) if at > most => {
                                let from = shape.bar_from(entry);
                                let from = if from <= most { from } else { shape.bars_before(most, 4).max(shape.bar_from(0.0)) };
                                (Some(from), None, None)
                            }
                            _ => (Some(at), looped, lead),
                        }
                    }
                    None => (None, None, None),
                },
                _ => (wanted.map(|at| entry_cap.map_or(at, |most| at.min(most))), None, None),
            };
            cue.lead = lead;
            if cap != cue.cap {
                if let Some(bars) = cap {
                    crate::timing::note(&cue.track.id, "mix", &format!("both tracks sing: a blend of {bars:.0} bars keeps them apart"));
                }
                cue.cap = cap;
            }
            // A matched mix starts it a bar early, unheard (as much of one
            // as the track has before its cue; a loop starts on the cue).
            // So does a swap, for the same reason.
            let preroll = match (wanted, cue.shape.filter(Shape::is_steady), cue.shape) {
                (Some(drop), _, Some(shape)) if swap_on.is_some() => swap_preroll(&shape, drop),
                (Some(at), Some(shape), _) if snap_bars && !cue.first && looped.is_none() => {
                    ((at - 0.02) / shape.beat()).floor().clamp(0.0, PREROLL_BEATS) * shape.beat()
                }
                _ => 0.0,
            };
            cue.waiting_entry = wanted.is_none();
            if let Some(at) = wanted
                && ((at - cue.start).abs() > 0.05 || (preroll - cue.preroll).abs() > 0.05 || looped != cue.looped)
            {
                self.decks[other].set_loop(looped);
                if let Some(shape) = cue.shape.filter(|shape| shape.bpm > 1.0) {
                    self.decks[other].set_echo_beat(shape.beat());
                }
                self.decks[other].seek(at - preroll);
                cue.start = at;
                cue.preroll = preroll;
                cue.looped = looped;
                cue.seeking = Some(now);
            }
            if let Some(since) = cue.seeking {
                let deck = &self.decks[other];
                let there = deck.state() == DeckState::Paused
                    && (deck.position() - (cue.start - cue.preroll)).abs() < ENTRY_THERE;
                if there || now - since >= ENTRY_SEEK_TIMEOUT {
                    cue.seeking = None;
                }
            }
        }
        Ok(())
    }

    /// The cue cannot be played: it is dropped, and the music goes on.
    fn cue_failed(&mut self, why: String, now: f64) {
        let Some(cue) = self.cue.take() else {
            return;
        };
        if cue.load_sent {
            self.clear(self.other());
        }
        self.failures += 1;
        let give_up = self.failures >= MAX_FAILURES;
        let message = format!("Could not play {} tracks in a row: {why}", self.failures);
        let heard = self.heard.as_ref().map(|heard| heard.track.id.clone());
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if !cue.now {
            session.remove(&cue.track.id);
        } else if session.back().is_some() {
            // (The session was on it: back on what came before, without it.)
            session.remove(&cue.track.id);
        }
        if give_up {
            if heard.is_some() {
                self.gave_up = Some(message);
            } else {
                self.fail(message);
            }
            return;
        }
        // Asked for by hand: on to the one after it, as the user wanted to
        // move on. (With nothing heard, the loop looks for the next track.)
        if cue.now
            && let Some(heard) = heard
            && session.peek_next().is_some()
        {
            let next = session.skip().cloned();
            if let Some(next) = next.filter(|next| next.id != heard) {
                self.cue_now(next, false, now);
            }
        }
    }

    // ---- Transitions ----

    /// The cue is next in the session: the session moves on to it.
    fn commit_cue(&mut self) -> bool {
        let (Some(cue), Some(session)) = (self.cue.as_mut(), self.session.as_mut()) else {
            return false;
        };
        if cue.now {
            return true;
        }
        if session
            .peek_next()
            .is_none_or(|next| next.id != cue.track.id)
        {
            return false;
        }
        session.advance();
        cue.now = true;
        true
    }

    /// The cue takes over at once, without a fade.
    fn take_cue(&mut self, now: f64) {
        let Some(cue) = self.cue.take() else {
            return;
        };
        let Some(uri) = cue.uri else {
            return;
        };
        crate::timing::mark(&cue.track.id, "audible");
        self.clear(self.live);
        self.live = self.other();
        self.recover = None;
        self.ease = None;
        self.ramp = None;
        self.heard = Some(Heard {
            track: cue.track,
            uri,
            start: cue.start,
            since: now,
            proven: false,
            known: cue.known,
            rate: 1.0,
            grid: None,
            shape: cue.shape,
            shape_seen: f64::NEG_INFINITY,
        });
        self.set_gain(self.live, self.master);
        if !self.paused {
            self.decks[self.live].play();
        }
    }

    /// What it takes to beat-match the cue with what is heard, or why this
    /// is a plain crossfade.
    fn beat_sync(&mut self, cue: &mut Cue, now: f64) -> Result<BeatSync, SyncView> {
        if !self.match_beats {
            return Err(SyncView::Off);
        }
        // Both whole tracks known and steady: their beats over the whole
        // track (to a few ms), and their bars.
        if let Some((out, inn, _)) = self.steady_pair(cue.shape) {
            return Ok(BeatSync {
                incoming: Some(inn.beats()),
                arriving_in: None,
                known_in: None,
                outgoing: Some(out.beats()),
                arriving_out: None,
                matched: None,
                matched_from: 0.0,
                let_go: None,
                last_read: now,
                readings: Vec::new(),
                nudge: None,
                error: None,
                bars: Some((out.bars(), inn.bars())),
            });
        }
        let (incoming, arriving_in) = match (&cue.known, cue.beats_ask.take()) {
            (Some(known), _) => (
                Some(
                    known
                        .grid_at(cue.start)
                        .filter(BeatGrid::is_usable)
                        .ok_or(SyncView::NoBeatIn)?,
                ),
                None,
            ),
            (None, Some(ask)) => (None, Some(ask)),
            (None, None) => return Err(SyncView::NoBeatIn),
        };
        let generation = self.generation;
        let deck = &self.decks[self.live];
        let position = deck.position();
        let length = deck.duration();
        let heard = self.heard.as_mut().ok_or(SyncView::OutGone)?;
        let fresh = heard
            .grid
            .take()
            .filter(|tail| (tail.until - position).abs() <= GRID_FRESH);
        let (outgoing, arriving_out) = match fresh {
            Some(TailGrid {
                grid: Some(grid), ..
            }) => (Some(grid), None),
            Some(TailGrid { ask: Some(ask), .. }) => (None, Some(ask)),
            // (Asked, and the track has no clear beat there.)
            Some(_) => return Err(SyncView::NoBeatOut),
            None => {
                if length.or(length_of(&heard.track)).unwrap_or(0.0) < SHORTEST_TAIL {
                    return Err(SyncView::NoBeatOut);
                }
                let near = heard
                    .known
                    .and_then(|known| known.intro)
                    .filter(BeatGrid::is_usable)
                    .map(|grid| grid.bpm);
                let from = (position - GRID_WINDOW).max(0.0);
                let answer = self.services.grid_of(&heard.uri, from, GRID_WINDOW, near);
                (None, Some(Ask { generation, answer }))
            }
        };
        Ok(BeatSync {
            incoming,
            arriving_in,
            known_in: None,
            outgoing,
            arriving_out,
            matched: None,
            matched_from: 0.0,
            let_go: None,
            last_read: now,
            readings: Vec::new(),
            nudge: None,
            error: None,
            bars: None,
        })
    }

    /// Ask for the beats of the stretch before a planned fade ahead of time,
    /// so that they are there when it starts.
    fn read_tail_ahead(&mut self, start: f64, position: f64) {
        if !self.match_beats || position < start - GRID_AHEAD {
            return;
        }
        let generation = self.generation;
        let Some(heard) = self.heard.as_mut() else {
            return;
        };
        if let Some(tail) = heard.grid.as_mut() {
            if let Some(ask) = &tail.ask {
                match ask.poll(generation) {
                    Answer::Waiting => {}
                    Answer::Ready(grid) => {
                        tail.grid = grid.filter(BeatGrid::is_usable);
                        tail.ask = None;
                    }
                    Answer::Lost => tail.ask = None,
                }
            }
            if (tail.until - start).abs() <= 1.0 {
                return;
            }
        }
        let near = heard
            .known
            .and_then(|known| known.intro)
            .filter(BeatGrid::is_usable)
            .map(|grid| grid.bpm);
        let from = (start - GRID_WINDOW).max(0.0);
        let answer = self.services.grid_of(&heard.uri, from, GRID_WINDOW, near);
        heard.grid = Some(TailGrid {
            until: start,
            ask: Some(Ask { generation, answer }),
            grid: None,
        });
    }

    /// The cue fades in over `fade` seconds; the session has moved on to it.
    /// `at`: where in the outgoing track its blend starts, when that was
    /// planned (else it starts where the track is).
    fn begin_mix(&mut self, fade: f64, filter_out: bool, at: Option<f64>, now: f64) {
        // (Keys that clash: their harmonies kept apart the same way.)
        let keys = keys_clash(
            self.heard.as_ref().and_then(|heard| heard.shape).and_then(|shape| shape.key),
            self.cue.as_ref().and_then(|cue| cue.shape).and_then(|shape| shape.key),
        );
        let mids_early = keys || self.voices_meet(fade, at);
        self.begin(fade, filter_out, None, now);
        if let Some(mix) = self.mix.as_mut().filter(|_| mids_early) {
            mix.mids_early = true;
            crate::timing::note(&mix.track.id, "mix", "both tracks sing in the blend: the outgoing track's mids go early");
        }
    }

    /// Whether the cue's voice and the outgoing track's are heard together
    /// in a blend of `fade` seconds (heard) from `at` of the outgoing track.
    fn voices_meet(&self, fade: f64, at: Option<f64>) -> bool {
        let (Some(heard), Some(cue)) = (self.heard.as_ref(), self.cue.as_ref()) else {
            return false;
        };
        let (Some(out), Some(inn)) = (heard.shape.filter(Shape::is_steady), cue.shape.filter(Shape::is_steady)) else {
            return false;
        };
        let at = at.unwrap_or_else(|| self.decks[self.live].position());
        both_sing(&out, at, &inn, cue.start, cue.looped, fade * heard.rate / out.bar())
    }

    /// The cue, waiting a bar before its drop, plays that bar unheard and
    /// takes over as the outgoing track reaches `at`: a drop swap. The two
    /// places are lined up by what lines up the bars of a matched mix (the
    /// hold, then the follower while nothing is heard), as two "beats" of
    /// [`SWAP_SPAN`]: the cut in the one track and the drop in the other.
    fn begin_swap(&mut self, at: f64, now: f64) {
        self.begin(0.0, false, Some(at), now);
    }

    fn swap_sync(&self, at: f64, drop: f64, now: f64) -> BeatSync {
        let rate_out = self.heard.as_ref().map_or(1.0, |heard| heard.rate);
        let (period_in, period_out) = (SWAP_SPAN, SWAP_SPAN * rate_out);
        BeatSync {
            incoming: Some(BeatGrid { bpm: 60.0 / period_in, anchor: drop, confidence: 1.0 }),
            arriving_in: None,
            known_in: None,
            outgoing: Some(BeatGrid { bpm: 60.0 / period_out, anchor: at, confidence: 1.0 }),
            arriving_out: None,
            matched: Some(BeatMatch { rate: 1.0, multiple: 1.0, period_in, period_out, rate_out }),
            matched_from: 0.0,
            let_go: None,
            last_read: now,
            readings: Vec::new(),
            nudge: None,
            error: None,
            bars: None,
        }
    }

    fn begin(&mut self, fade: f64, filter_out: bool, swap_at: Option<f64>, now: f64) {
        let Some(mut cue) = self.cue.take() else {
            return;
        };
        let Some(uri) = cue.uri.clone() else {
            return;
        };
        self.ease = None;
        self.ramp = None;
        self.recover = None;
        self.beat = BeatView::default();
        let (sync, why) = match swap_at {
            Some(at) => (Some(self.swap_sync(at, cue.start, now)), SyncView::Cut),
            None => match self.beat_sync(&mut cue, now) {
                Ok(sync) => (Some(sync), SyncView::Pending),
                Err(why) => (None, why),
            },
        };
        let plain = sync.is_none();
        let filter_out = match self.transition {
            Transition::Auto => filter_out,
            Transition::Blend | Transition::Echo => false,
            Transition::Filter => swap_at.is_none(),
        };
        self.mix = Some(Mix {
            track: cue.track,
            uri,
            start: cue.start,
            preroll: cue.preroll,
            looped: cue.looped,
            filter_out,
            echo_out: None,
            known: cue.known,
            fade,
            cut: swap_at.is_some(),
            stage: Stage::Waiting { since: now },
            sync,
            why,
            rate: 1.0,
            out_gone: false,
            shape: cue.shape,
            swap: None,
            mids_early: false,
            gains: (1.0, 0.0),
            out_x: 0.0,
            in_most: 1.0,
            waiting: false,
            by_hand: cue.by_hand,
        });
        if plain {
            self.run_incoming(now);
        }
    }

    /// The incoming track plays and the curve starts. The fade never
    /// outlasts the outgoing track.
    fn run_incoming(&mut self, now: f64) {
        if self.echo_timing(now) {
            return;
        }
        let other = self.other();
        let (match_beats, transition) = (self.match_beats, self.transition);
        // (The outgoing beat, for an echo out: its own, else a guess.)
        let (beat_out, rate_out) = self.heard.as_ref().map_or((0.5, 1.0), |heard| {
            (heard.shape.filter(|shape| shape.bpm > 1.0).map_or(0.5, |shape| shape.beat()), heard.rate.max(0.01))
        });
        let outgoing = &self.decks[self.live];
        let left = match (outgoing.state(), outgoing.duration()) {
            (DeckState::Playing, Some(length)) => Some((length - outgoing.position()).max(0.0)),
            _ => None,
        };
        let Some(mix) = self.mix.as_mut() else {
            return;
        };
        // The pre-roll plays unheard first: the fade begins on the cue. A
        // matched track with less than a bar before its cue plays its first
        // bar unheard instead (still bar one on bar one: the fade begins a
        // bar later).
        let unheard = match (mix.shape.filter(Shape::is_steady), mix.sync.as_ref().and_then(|sync| sync.matched)) {
            (Some(shape), Some(_)) if !mix.cut => mix.preroll.max(PREROLL_BEATS * shape.beat()),
            _ => mix.preroll,
        };
        let preroll = unheard / mix.rate.max(0.01);
        let mut began = now + preroll;
        // A swap: over as its drop comes (see [`SWAP_FADE`]).
        if mix.cut {
            mix.fade = SWAP_FADE.min(preroll);
            began = (began - SWAP_EARLY).max(now);
        }
        // (A bar of the cue itself unheard: the fade still ends where it was
        // planned to, on the incoming drop.)
        let in_cue = (unheard - mix.preroll).max(0.0) / mix.rate.max(0.01);
        mix.fade = (mix.fade - in_cue).max(0.0);
        // Beats that cannot be matched are not blended: the outgoing track
        // is echoed out on its own beat while the incoming one comes in.
        let echo = match transition {
            Transition::Auto => match_beats && mix.sync.is_none(),
            Transition::Echo => true,
            Transition::Blend | Transition::Filter => false,
        };
        if echo && !mix.cut && !mix.out_gone && mix.fade > 0.0 {
            // (On the incoming beat, see [`Self::echo_timing`].)
            let beat = mix.echo_out.unwrap_or(beat_out / rate_out);
            mix.echo_out = Some(beat);
            mix.fade = ECHO_BEATS * beat;
            mix.filter_out = false;
        }
        if mix.out_gone {
            mix.fade = 0.0;
        } else if let Some(left) = left {
            mix.fade = mix.fade.min((left - preroll).max(0.0));
        }
        mix.stage = Stage::Running { began };
        // The bass lines swap halfway (on a bar, for a fade by bars), over
        // a beat at most.
        // (An echo out has no bass swap: the incoming bass is in from its bar
        // one, the echo has none.)
        mix.swap = (mix.fade >= BASS_SWAP_SHORTEST && mix.echo_out.is_none()).then(|| {
            let beat = mix.sync.as_ref().and_then(|sync| sync.matched).map_or(BASS_RAMP, |matched| matched.beat());
            (began + mix.fade / 2.0, beat.min(BASS_RAMP))
        });
        let cut = mix.swap.is_some();
        crate::timing::note(
            &mix.track.id,
            "audible",
            &format!(
                "outgoing at {:.3}, incoming at {:.3}, {:.2} s unheard first, {}",
                self.decks[self.live].position(),
                self.decks[other].position(),
                preroll,
                if mix.cut { "a drop swap" } else if mix.sync.as_ref().is_some_and(|sync| sync.bars.is_some()) { "bars" } else if mix.sync.is_some() { "beats" } else { "plain" }
            ),
        );
        if cut {
            self.set_bass(other, BASS_CUT);
        }
        self.decks[other].play();
    }

    /// An echo out, timed (`true`: the incoming track waits for it, see
    /// [`Stage::Due`]). The outgoing track's last beat of a bar goes into
    /// its echo, which repeats on the incoming track's beat; the incoming
    /// track's bar one comes one of its beats later, as the outgoing track
    /// is cut, so that every repeat lands on an incoming beat. (A track
    /// whose beats are not known: on the beats as they come.)
    fn echo_timing(&mut self, now: f64) -> bool {
        let echo = match self.transition {
            Transition::Auto => self.match_beats,
            Transition::Echo => true,
            Transition::Blend | Transition::Filter => false,
        };
        let live = self.live;
        let position = self.decks[live].position();
        let playing = self.decks[live].state() == DeckState::Playing;
        let heard = self.heard.as_ref().map(|heard| (heard.shape.filter(|shape| shape.bpm > 1.0), heard.rate.max(0.01)));
        let Some(mix) = self.mix.as_mut() else {
            return false;
        };
        if !echo || mix.sync.is_some() || mix.cut || mix.out_gone || mix.fade <= 0.0 || !playing {
            return false;
        }
        if matches!(mix.stage, Stage::Due { .. }) {
            return false;
        }
        let (shape_out, rate_out) = heard.unwrap_or((None, 1.0));
        let beat_out = shape_out.map_or(0.5, |shape| shape.beat()) / rate_out;
        let beat = mix
            .shape
            .filter(|shape| shape.bpm > 1.0 && shape.is_steady())
            .map_or(beat_out, |shape| shape.beat() / mix.rate.max(0.01));
        mix.echo_out = Some(beat);
        let preroll = mix.preroll / mix.rate.max(0.01);
        // The send opens on an outgoing beat (the last of a bar when its
        // bars are known), no sooner than the incoming track can be there.
        let earliest = now + (preroll - beat).max(ECHO_SOONEST);
        let send = match shape_out {
            Some(shape) => {
                let beat_track = shape.beat();
                let first = ((position + (earliest - now) * rate_out - shape.downbeat) / beat_track).ceil();
                // (The fourth beat of a bar, index 3 from a bar start: at most
                // three beats off. By hand, the next beat.)
                let fourth = first + (3.0 - first).rem_euclid(4.0);
                let index = if shape.bars_sure && !mix.by_hand { fourth } else { first };
                now + (shape.downbeat + index * beat_track - position) / rate_out
            }
            None => earliest,
        };
        let due = send + beat - preroll;
        crate::timing::note(&mix.track.id, "mix", &format!("echo out: on a beat of {:.3} s, the incoming track due in {:.2} s", beat, due - now));
        self.decks[live].set_echo_beat(beat);
        if due - now > LET_GO_EARLY {
            if let Some(mix) = self.mix.as_mut() {
                mix.stage = Stage::Due { due };
            }
            return true;
        }
        false
    }

    /// Hold the incoming track until its beats will land on the outgoing ones.
    fn hold_for_the_beat(&mut self, now: f64, reheld: u8) {
        let position_out = self.decks[self.live].position();
        let position_in = self.decks[self.other()].position();
        let Some(mix) = self.mix.as_mut() else {
            return;
        };
        let Some(sync) = mix.sync.as_mut() else {
            return;
        };
        let (Some(matched), Some(outgoing), Some(incoming)) =
            (sync.matched, sync.outgoing, sync.incoming)
        else {
            return;
        };
        let wait = match sync.bars {
            // Bar one on bar one: the same sum, a bar for a beat.
            Some((bars_out, bars_in)) if matched.multiple == 1.0 => {
                let by_bars = BeatMatch { period_in: matched.period_in * 4.0, period_out: matched.period_out * 4.0, ..matched };
                by_bars.start_delay(&bars_out, position_out, &bars_in, position_in, position_in, SHORTEST_HOLD)
            }
            _ => matched.start_delay(&outgoing, position_out, &incoming, position_in, position_in, SHORTEST_HOLD),
        };
        sync.matched_from = position_in;
        mix.stage = Stage::Held {
            due: now + wait.max(0.0),
            reheld,
        };
    }

    /// Give up matching: the incoming track plays at its own tempo, now.
    fn go_plain(&mut self, why: SyncView, now: f64) {
        let other = self.other();
        if let Some(mix) = self.mix.as_mut() {
            if mix.sync.take().is_some() {
                mix.why = why;
            }
            if mix.rate != 1.0 {
                mix.rate = 1.0;
                self.decks[other].set_rate(1.0);
            }
        }
        self.beat.matched = false;
        self.beat.stretch_percent = None;
        self.beat.error_ms = None;
        self.run_incoming(now);
    }

    fn show_beats(&mut self) {
        if let Some(mix) = self.mix.take() {
            self.show_beats_of(&mix);
            self.mix = Some(mix);
        }
    }

    fn step_mix(&mut self, outgoing: Seen, incoming: Seen, now: f64) {
        if let Some(why) = incoming.failed {
            return self.incoming_failed(why, now);
        }
        if let Some(mix) = self.mix.as_mut()
            && (outgoing.ended || outgoing.failed.is_some())
        {
            mix.out_gone = true;
        }
        if incoming.ended {
            return self.finish_mix(now);
        }
        if self.paused {
            return;
        }
        let rate_out = self.heard.as_ref().map_or(1.0, |heard| heard.rate);
        let generation = self.generation;
        let (match_on, other) = (self.match_beats, self.other());
        let Some(mix) = self.mix.as_mut() else {
            return;
        };
        match mix.stage {
            Stage::Waiting { since } => {
                let from = mix.start;
                let gone = mix.out_gone;
                let Some(sync) = mix.sync.as_mut() else {
                    let why = mix.why;
                    return self.go_plain(why, now);
                };
                if gone || !match_on {
                    let why = if gone { SyncView::OutGone } else { SyncView::Off };
                    return self.go_plain(why, now);
                }
                // (A swap has no beats to wait for.)
                if mix.cut {
                    self.hold_for_the_beat(now, 0);
                    return;
                }
                match sync.decide(generation, from, rate_out, now - since) {
                    Decision::Wait => {}
                    Decision::Plain(why) => {
                        self.show_beats();
                        self.go_plain(why, now);
                    }
                    Decision::Match(matched) => {
                        sync.matched = Some(matched);
                        mix.rate = matched.rate;
                        self.decks[other].set_rate(matched.rate);
                        self.hold_for_the_beat(now, 0);
                    }
                }
            }
            Stage::Held { due, reheld } => {
                if mix.out_gone || !match_on {
                    let why = if mix.out_gone { SyncView::OutGone } else { SyncView::Off };
                    return self.go_plain(why, now);
                }
                if now < due - LET_GO_EARLY {
                    return;
                }
                // A late tick would start the track off the beat by as much.
                // The next beat is better. (A swap has no next one: it is
                // let go late, and put right while it is not heard.)
                if now - due > LET_GO_LATE && reheld < MOST_REHELD && !mix.cut {
                    return self.hold_for_the_beat(now, reheld + 1);
                }
                if let Some(sync) = mix.sync.as_mut() {
                    sync.let_go = Some(now);
                    sync.last_read = now - READ_EVERY;
                }
                self.run_incoming(now);
            }
            Stage::Due { due } => {
                if now >= due - LET_GO_EARLY {
                    self.run_incoming(now);
                } else {
                    self.step_echo(now);
                }
            }
            Stage::Running { began } => {
                if progress(now, began, mix.fade) >= 1.0 {
                    return self.finish_mix(now);
                }
                self.step_level(now);
                self.step_bass(now);
                self.step_filter(now);
                self.step_echo(now);
                self.step_eq(now);
                self.follow(now);
            }
        }
        self.show_beats();
    }

    /// Both tracks play: read how far their beats are apart, and nudge the
    /// incoming one when it is too far. A tempo set now is heard later, so a
    /// nudge is one measured dose, and the beats are compared again only
    /// once it has been heard.
    fn follow(&mut self, now: f64) {
        let (live, other) = (self.live, self.other());
        let Some(Stage::Running { began }) = self.mix.as_ref().map(|mix| mix.stage) else {
            return;
        };
        // Before the fade, nothing of the incoming track is heard: its start
        // is put right at once. Heard, only gently.
        let unheard = now < began;
        let Some(sync) = self.mix.as_mut().and_then(|mix| mix.sync.as_mut()) else {
            return;
        };
        let (Some(matched), Some(outgoing), Some(incoming), Some(let_go)) =
            (sync.matched, sync.outgoing, sync.incoming, sync.let_go)
        else {
            return;
        };
        if let Some(nudge) = sync.nudge.as_mut()
            && nudge.until.is_some_and(|until| now >= until)
        {
            nudge.until = None;
            self.decks[other].set_rate(matched.rate);
        }
        let position_in = self.decks[other].position();
        if self.decks[live].state() != DeckState::Playing
            || self.decks[other].state() != DeckState::Playing
            || position_in < sync.matched_from + 0.1
            || now - sync.last_read < READ_EVERY
        {
            return;
        }
        sync.last_read = now;
        let error = matched.error(
            &outgoing,
            self.decks[live].position(),
            &incoming,
            position_in,
        );
        // (Shown also while a nudge is under way; acted on once it is heard.)
        sync.error = Some(error);
        if let Some(nudge) = sync.nudge {
            if now < nudge.heard {
                return;
            }
            sync.nudge = None;
            sync.readings.clear();
        }
        // A deck's clock wanders in its first seconds: what it says then is
        // shown, but nothing is done about it.
        if now - let_go < CLOCK_SETTLES {
            return;
        }
        sync.readings.push(error);
        if sync.readings.len() < 3 {
            return;
        }
        sync.readings.sort_by(f64::total_cmp);
        let middle = sync.readings[1];
        sync.readings.clear();
        let (from, over, most) = if unheard {
            // Quickly, so that it is heard, and checked again, before the
            // fade begins.
            (PREROLL_FROM, (began - now - NUDGE_HEARD - 0.1).clamp(0.2, 0.4), PREROLL_MOST)
        } else {
            (NUDGE_FROM, NUDGE_OVER, NUDGE_MOST)
        };
        if middle.abs() >= from {
            // Early beats: slower for a moment. `by` of the tempo for `lasts`
            // seconds takes `by * lasts` seconds off the lead.
            let by = (middle / over).clamp(-most, most);
            let lasts = middle / by;
            let rate = matched.rate * (1.0 - by);
            self.decks[other].set_rate(rate);
            sync.nudge = Some(Nudge {
                until: Some(now + lasts),
                heard: now + lasts + NUDGE_HEARD + 0.1,
                rate,
            });
        }
    }

    /// The fade is over: the old deck is let go, and the other one is live.
    /// One line in the developer log for a transition that is over (`how`:
    /// done, cut short, called off, failed): which, how it was mixed, why.
    fn log_mix(&self, mix: &Mix, how: &str) {
        if crate::devlog::level() == crate::devlog::Level::Off {
            return;
        }
        let from = self.heard.as_ref().map_or_else(|| "-".to_owned(), |heard| format!("{} \"{}\"", heard.track.id, heard.track.title));
        let kind = if mix.cut {
            "drop swap".to_owned()
        } else if let Some(beat) = mix.echo_out {
            format!("echo out on {:.0} ms beats", beat * 1000.0)
        } else if let Some(sync) = mix.sync.as_ref() {
            if sync.bars.is_some() { "blend by bars".to_owned() } else { "blend on beats".to_owned() }
        } else {
            format!("plain crossfade ({:?})", mix.why)
        };
        let out = &self.decks[self.live];
        crate::devlog::line(
            "mix",
            &format!(
                "{how}: {from} -> {} \"{}\" | {kind} | fade {:.2} s, incoming from {:.2} s at {:.4}x, outgoing at {:.2} s | filter out {}, mids early {}, held back {} (incoming at most {:.2}) | {} {} {}",
                mix.track.id,
                mix.track.title,
                mix.fade,
                mix.start,
                mix.rate,
                out.position(),
                mix.filter_out,
                mix.mids_early,
                mix.waiting,
                mix.in_most,
                self.energy.name(),
                self.transition.name(),
                self.fade_bars.map_or_else(|| format!("{:.0} s", self.crossfade), |bars| format!("{bars} bars")),
            ),
        );
    }

    /// The user flagged this moment (see [`Command::Flag`]).
    fn flag(&self, note: &str, now: f64) {
        let deck = |index: usize| {
            let deck = &self.decks[index];
            format!("{:?} at {:.2} s", deck.state(), deck.position())
        };
        let heard = self.heard.as_ref().map_or_else(|| "-".to_owned(), |heard| format!("{} \"{}\" ({}, rate {:.4})", heard.track.id, heard.track.title, deck(self.live), heard.rate));
        let mix = self.mix.as_ref().map_or_else(
            || "no mix".to_owned(),
            |mix| {
                let stage = match mix.stage {
                    Stage::Running { began } => format!("running, {:.0} %", 100.0 * progress(self.paused_at.unwrap_or(now), began, mix.fade)),
                    Stage::Waiting { .. } => "waiting for beats".to_owned(),
                    Stage::Held { .. } => "held for the beat".to_owned(),
                    Stage::Due { .. } => "echo due".to_owned(),
                };
                format!("mixing into {} \"{}\" ({}), {stage}, echo {:?}, synced {}", mix.track.id, mix.track.title, deck(self.other()), mix.echo_out, mix.sync.is_some())
            },
        );
        let next = self.cue.as_ref().map_or_else(|| "-".to_owned(), |cue| format!("{} from {:.2} s", cue.track.id, cue.start));
        crate::devlog::line("flag", &format!("{} | playing {heard} | {mix} | next {next}", if note.is_empty() { "flagged" } else { note }));
    }

    fn finish_mix(&mut self, now: f64) {
        let Some(mix) = self.mix.take() else {
            return;
        };
        self.log_mix(&mix, "done");
        self.show_beats_of(&mix);
        let old = self.live;
        // The outgoing track waited for the incoming one to build (see
        // [`Self::step_level`]): it leaves on the incoming drop, its bass
        // out at once, the rest over a bar.
        let waited = mix.waiting && mix.gains.0 > 0.01 && !mix.out_gone && !self.paused;
        if waited {
            let bar = self.heard.as_ref().and_then(|heard| Some(heard.shape?.bar() / heard.rate.max(0.1))).filter(|bar| bar.is_finite() && *bar > 0.0);
            self.set_bass(old, BASS_CUT);
            self.tail = Some(Tail { deck: old, from: mix.gains.0, at: now, over: bar.unwrap_or(HOME_BAR) });
        } else {
            self.clear(old);
        }
        self.live = self.other();
        self.set_bass(self.live, 0.0);
        self.install_mixed(mix, now);
        self.recover = None;
        self.set_gain(self.live, self.master);
    }

    fn show_beats_of(&mut self, mix: &Mix) {
        if mix.cut {
            // (A swap matches no beats: how far it is off its downbeat.)
            self.beat.error_ms = mix.sync.as_ref().and_then(|sync| sync.error).map(|error| error * 1000.0);
            return;
        }
        if let Some(sync) = &mix.sync {
            let rate_out = self.heard.as_ref().map_or(1.0, |heard| heard.rate);
            self.beat = BeatView {
                bpm_out: sync.outgoing.map(|grid| grid.bpm * rate_out),
                bpm_in: sync.incoming.map(|grid| grid.bpm),
                stretch_percent: sync.matched.map(|m| (m.rate - 1.0) * 100.0),
                matched: sync.matched.is_some(),
                error_ms: sync.error.map(|error| error * 1000.0),
            };
        }
    }

    /// The incoming track of `mix` is the one that is heard now.
    fn install_mixed(&mut self, mix: Mix, now: f64) {
        let rate = match &mix.sync {
            // (A nudge under way ends here.)
            Some(sync) => sync.matched.map_or(mix.rate, |matched| matched.rate),
            None => mix.rate,
        };
        if rate != mix.rate || mix.sync.as_ref().is_some_and(|sync| sync.nudge.is_some()) {
            self.decks[self.live].set_rate(rate);
        }
        let known = mix
            .known
            .or(mix.sync.as_ref().and_then(|sync| sync.known_in));
        self.heard = Some(Heard {
            track: mix.track,
            uri: mix.uri,
            start: mix.start,
            // (It has been on for a whole fade: the next one is warmed now.)
            since: now - WARM_AFTER,
            proven: false,
            known,
            rate,
            grid: None,
            shape: mix.shape,
            shape_seen: f64::NEG_INFINITY,
        });
        self.ease_home(now);
    }

    /// One crossfade at a time: a running one ends quickly, on the incoming
    /// track.
    fn cut_mix_short(&mut self, now: f64) {
        let Some(mut mix) = self.mix.take() else {
            return;
        };
        self.log_mix(&mix, "cut short");
        self.show_beats_of(&mix);
        let (old, new) = (self.live, self.other());
        let (from_out, from_in) = match mix.stage {
            Stage::Running { .. } => mix.gains,
            // Cut short before the beat came: it just plays.
            _ => {
                self.decks[new].set_rate(1.0);
                mix.rate = 1.0;
                mix.sync = None;
                mix.why = SyncView::Late;
                self.beat.matched = false;
                self.beat.stretch_percent = None;
                self.beat.error_ms = None;
                if !self.paused {
                    self.decks[new].play();
                }
                (1.0, 0.0)
            }
        };
        if self.paused || mix.out_gone {
            self.clear(old);
        } else {
            self.tail = Some(Tail {
                deck: old,
                from: from_out,
                at: now,
                over: CUT_SHORT,
            });
        }
        self.live = new;
        self.set_bass(new, 0.0);
        // (Its mids and highs too: a blend cut short left them down.)
        self.decks[new].set_eq(0.0, 0.0);
        self.decks[new].set_filter(None);
        self.decks[new].set_echo(0.0, 1.0);
        self.install_mixed(mix, now);
        self.recover = Some((from_in, now));
    }

    /// Put the session back on the track that is heard, after a transition
    /// that was called off. `dropped` does not come back in the queue.
    fn unwind(&mut self, dropped: Option<&str>) {
        let (Some(heard), Some(session)) = (&self.heard, self.session.as_mut()) else {
            return;
        };
        if session.peek_next().is_some_and(|t| t.id == heard.track.id) {
            // It came by Previous: what is heard waits first in the queue.
            session.advance();
        } else {
            while session.current().is_some_and(|t| t.id != heard.track.id) {
                if session.back().is_none() {
                    break;
                }
            }
            // What was on its way is next again, whatever order would be best.
            if let Some(next) = session.peek_next() {
                self.arranger.place(&next.id);
            }
        }
        if let Some(id) = dropped {
            session.remove(id);
        }
    }

    /// A seek on the track that fades out calls the fade off: it comes back to
    /// full volume, and the other one is warm again.
    fn cancel_mix(&mut self, now: f64) {
        let Some(mix) = self.mix.take() else {
            return;
        };
        self.log_mix(&mix, "called off");
        let other = self.other();
        let from = match mix.stage {
            Stage::Running { .. } => mix.gains.0,
            _ => 1.0,
        };
        self.decks[other].pause();
        self.decks[other].set_rate(1.0);
        self.set_gain(other, 0.0);
        self.decks[other].set_loop(mix.looped);
        self.decks[other].seek(mix.start - mix.preroll);
        self.bass_home();
        self.unwind(None);
        self.cue = Some(Cue {
            track: mix.track,
            now: false,
            by_hand: false,
            first: false,
            asked: now,
            prepare: None,
            uri: Some(mix.uri),
            load_sent: true,
            loaded_at: Some(now),
            start: mix.start,
            preroll: mix.preroll,
            looped: mix.looped,
            lead: None,
            cap: None,
            seeking: Some(now),
            waiting_entry: false,
            beats_ask: None,
            beats_asked: mix.known.is_some(),
            beats_for_entry: mix.known.is_some_and(|known| known.entry.is_some()),
            known: mix.known,
            retried: false,
            shape: mix.shape,
            shape_seen: f64::NEG_INFINITY,
            on_line: None,
        });
        self.recover = Some((from, now));
        self.ease_home(now);
        self.beat.matched = false;
        self.beat.error_ms = None;
    }

    /// The incoming track broke during its fade: the outgoing one carries on,
    /// if it still can.
    fn incoming_failed(&mut self, why: String, now: f64) {
        let Some(mix) = self.mix.take() else {
            return;
        };
        self.log_mix(&mix, &format!("failed ({why})"));
        let from = match mix.stage {
            Stage::Running { .. } => mix.gains.0,
            _ => 1.0,
        };
        self.clear(self.other());
        self.bass_home();
        self.failures += 1;
        let give_up = self.failures >= MAX_FAILURES;
        let message = format!("Could not play {} tracks in a row: {why}", self.failures);
        self.beat.matched = false;
        self.beat.error_ms = None;
        if mix.out_gone {
            // Nothing left to hear; the loop moves on to the next track.
            self.clear(self.live);
            self.heard = None;
            if let Some(session) = self.session.as_mut()
                && session.back().is_some()
            {
                session.remove(&mix.track.id);
            }
            if give_up {
                self.fail(message);
            }
            return;
        }
        self.unwind(Some(&mix.track.id));
        self.recover = Some((from, now));
        self.ease_home(now);
        if give_up {
            self.gave_up = Some(message);
        }
    }

    /// The track that was heard ended or broke, with no fade running.
    fn heard_gone(&mut self, failed: Option<String>) {
        let Some(heard) = self.heard.take() else {
            return;
        };
        // (A track that ends as soon as it starts did not play either.)
        if failed.is_some() || !heard.proven {
            self.failures += 1;
        }
        let reason = failed.unwrap_or_else(|| "it ended at once".to_owned());
        self.clear(self.live);
        self.ease = None;
        self.ramp = None;
        self.recover = None;
        if let Some(message) = self.gave_up.take() {
            return self.fail(message);
        }
        if self.failures >= MAX_FAILURES {
            return self.fail(format!(
                "Could not play {} tracks in a row: {reason}",
                self.failures
            ));
        }
        if self.cue.as_ref().is_some_and(|cue| !cue.now) && !self.commit_cue() {
            self.drop_cue();
        }
    }

    /// One tick with no fade running.
    fn step_steady(&mut self, live: Seen, other: Seen, now: f64) {
        if let Some(heard) = self.heard.as_mut()
            && !heard.proven
            && self.decks[self.live].state() == DeckState::Playing
            && self.decks[self.live].position() - heard.start >= PROVEN_AFTER
        {
            heard.proven = true;
            self.failures = 0;
        }
        if live.failed.is_some() || live.ended {
            self.heard_gone(live.failed);
            if self.error.is_some() {
                return;
            }
        }
        self.ensure_warm(now);
        if let Err(why) = self.advance_cue(other, now) {
            self.cue_failed(why, now);
            if self.error.is_some() {
                return;
            }
        }

        if self.heard.is_none() {
            if self.cue.is_none() {
                let Some(session) = self.session.as_mut() else {
                    return;
                };
                match session.advance().cloned() {
                    Some(track) => self.cue_now(track, false, now),
                    None if self.refill.is_none() && session.refill_request().is_none() => {
                        self.fail("The DJ has run out of music".to_owned());
                    }
                    None => {}
                }
            } else if self.cue.as_ref().is_some_and(|cue| cue.ready(now)) {
                self.take_cue(now);
            }
            return;
        }

        if self.cue.as_ref().is_some_and(|c| c.now && c.ready(now)) {
            if self.paused {
                self.take_cue(now);
                return;
            }
            // By bars: on the outgoing track's next four-bar line.
            let planned = self.cue.as_ref().and_then(|cue| cue.on_line).or_else(|| self.line_plan());
            if let Some(cue) = self.cue.as_mut() {
                cue.on_line = planned;
            }
            match planned {
                Some(Plan { at, fade, filter_out, .. }) => {
                    let rate = self.heard.as_ref().map_or(1.0, |heard| heard.rate);
                    if self.decks[self.live].position() >= at - PHRASE_LEAD * rate - self.preroll_out() {
                        if let Some(mix_id) = self.cue.as_ref().map(|cue| cue.track.id.clone()) {
                            crate::timing::note(&mix_id, "mix", &format!("asked, by bars: from {at:.3} of the outgoing, a fade of {fade:.2} s"));
                        }
                        self.begin_mix(fade, filter_out, Some(at), now);
                    }
                }
                None => self.begin_mix(self.crossfade, false, None, now),
            }
            return;
        }
        if self.paused || self.decks[self.live].state() != DeckState::Playing {
            return;
        }

        let Some(heard) = &self.heard else {
            return;
        };
        let Some(cue) = self.cue.as_ref().filter(|cue| !cue.now) else {
            return;
        };
        let deck = &self.decks[self.live];
        let position = deck.position();
        let length = deck.duration().or_else(|| length_of(&heard.track));
        let next_length = cue
            .loaded_at
            .and_then(|_| self.decks[1 - self.live].duration())
            .or_else(|| length_of(&cue.track));
        let usable = cue.usable();
        let plan = plan_transition(
            length.map(seconds),
            seconds(position),
            next_length.map(seconds),
            seconds(self.crossfade),
        );
        let Some(start) = plan.start_at.filter(|_| !plan.is_cut()) else {
            return;
        };
        // By bars and phrases, when both tracks' beats can be trusted.
        let planned = length.filter(|_| self.match_beats).and_then(|length| self.phrase_plan(position, length));
        self.keep_ramp(planned.and_then(|plan| plan.ramp), position, now);
        if let Some(Plan { at, fade, filter_out, .. }) = planned {
            let rate = self.heard.as_ref().map_or(1.0, |heard| heard.rate);
            if usable && position >= at - PHRASE_LEAD * rate - self.preroll_out() && self.commit_cue() {
                if let Some(mix_id) = self.cue.as_ref().map(|cue| cue.track.id.clone()) {
                    crate::timing::note(&mix_id, "mix", &format!("by bars: from {at:.3} of the outgoing, a fade of {fade:.2} s"));
                }
                self.begin_mix(fade, filter_out, Some(at), now);
            }
            return;
        }
        // Tempos that cannot meet: a drop swap, where the outgoing track has
        // the build for one.
        if let Some((at, drop)) = self.swap_plan() {
            let rate = self.heard.as_ref().map_or(1.0, |heard| heard.rate);
            let waits = self.cue.as_ref().filter(|cue| (cue.start - drop).abs() < 0.05).map(|cue| cue.preroll);
            if let Some(preroll) = waits
                && usable
                && position >= at - (PHRASE_LEAD + preroll) * rate
                && self.commit_cue()
            {
                if let Some(mix_id) = self.cue.as_ref().map(|cue| cue.track.id.clone()) {
                    crate::timing::note(&mix_id, "mix", &format!("a drop swap: the outgoing track is cut at {at:.3}, into the drop at {drop:.3}"));
                }
                self.begin_swap(at, now);
            }
            return;
        }
        // Tempos that cannot meet, echoed out: at the outgoing track's exit
        // (or its last loud four-bar line), not at its end, where it may be
        // fading or gone already (an echo of that is a hole).
        if let Some((at, lead)) = length.and_then(|length| self.echo_place(position, length)) {
            let rate = self.heard.as_ref().map_or(1.0, |heard| heard.rate);
            let preroll = self.cue.as_ref().map_or(0.0, |cue| cue.preroll);
            if usable && position >= at - lead - preroll * rate - self.preroll_out() && self.commit_cue() {
                if let Some((mix_id, start)) = self.cue.as_ref().map(|cue| (cue.track.id.clone(), cue.start)) {
                    let drop = self.cue.as_ref().and_then(|cue| cue.shape?.drop).is_some_and(|drop| (drop - start).abs() < 0.05);
                    let into = if drop { "its drop" } else { "its intro" };
                    crate::timing::note(&mix_id, "mix", &format!("echo out at {at:.3} of the outgoing, the incoming in from {start:.3} ({into})"));
                }
                self.begin_mix(plan.fade.as_secs_f64(), false, None, now);
            }
            return;
        }
        self.read_tail_ahead(start.as_secs_f64(), position);
        if usable && plan.should_start(seconds(position)) && self.commit_cue() {
            self.begin_mix(plan.fade.as_secs_f64(), false, None, now);
        }
    }

    // ---- Commands ----

    fn set_paused(&mut self, paused: bool, now: f64) {
        if self.error.is_some() {
            if !paused {
                self.retry();
            }
            return;
        }
        if (self.session.is_none() && self.starting.is_none()) || paused == self.paused {
            return;
        }
        self.paused = paused;
        let (live, other) = (self.live, self.other());
        let heard = self.heard.is_some();
        if paused {
            self.paused_at = Some(now);
            if heard {
                self.decks[live].pause();
            }
            if let Some(mix) = self.mix.as_mut() {
                match mix.stage {
                    Stage::Running { .. } => self.decks[other].pause(),
                    // The beat it waited for is gone: worked out again.
                    _ => mix.stage = Stage::Waiting { since: now },
                }
            }
            return;
        }
        let away = now - self.paused_at.take().unwrap_or(now);
        let out_gone = self.mix.as_ref().is_some_and(|mix| mix.out_gone);
        if heard && !out_gone {
            self.decks[live].play();
        }
        if let Some(mix) = self.mix.as_mut() {
            match &mut mix.stage {
                Stage::Running { began } => {
                    *began += away;
                    self.decks[other].play();
                }
                Stage::Waiting { since } => *since = now,
                Stage::Held { .. } | Stage::Due { .. } => mix.stage = Stage::Waiting { since: now },
            }
            if let Some(sync) = mix.sync.as_mut() {
                if let Some(let_go) = sync.let_go.as_mut() {
                    *let_go += away;
                }
                sync.last_read += away;
                if let Some(nudge) = sync.nudge.as_mut() {
                    nudge.heard += away;
                    if let Some(until) = nudge.until.as_mut() {
                        *until += away;
                    }
                }
            }
        }
        if let Some((_, began, _)) = self.ease.as_mut() {
            *began += away;
        }
    }

    /// `target` is what the session moved to.
    fn go_to(&mut self, target: Option<Track>, now: f64) {
        let Some(track) = target else {
            return;
        };
        if self.heard.as_ref().is_some_and(|h| h.track.id == track.id) {
            // Back where it was (Next, then Previous, before anything moved).
            if let Some(cue) = self.cue.as_mut() {
                cue.now = false;
            }
            return;
        }
        self.cue_now(track, false, now);
    }

    fn next(&mut self, now: f64) {
        if self.error.is_some() {
            return self.retry();
        }
        if self.session.is_none() {
            return;
        }
        if self.gave_up.take().is_some() {
            self.failures = MAX_FAILURES - 1;
        }
        if self
            .session
            .as_ref()
            .is_none_or(|session| session.peek_next().is_none())
        {
            return;
        }
        self.cut_mix_short(now);
        let target = self
            .session
            .as_mut()
            .and_then(|session| session.skip().cloned());
        self.go_to(target, now);
    }

    fn previous(&mut self, now: f64) {
        if self.error.is_some() {
            return self.retry();
        }
        if self.session.is_none() {
            return;
        }
        self.cut_mix_short(now);
        let pending = self.cue.as_ref().is_some_and(|cue| cue.now);
        let can_go_back = self.session.as_ref().is_some_and(DjSession::can_go_back);
        if !pending && let Some(heard) = &self.heard {
            let played = self.decks[self.live].position() - heard.start;
            if played > RESTART_AFTER || !can_go_back {
                self.decks[self.live].seek(0.0);
                return;
            }
        }
        // "Next" returns to the track that is left: it keeps its place.
        if can_go_back && let Some(current) = self.session.as_ref().and_then(DjSession::current) {
            self.arranger.place(&current.id);
        }
        let target = self
            .session
            .as_mut()
            .and_then(|session| session.back().cloned());
        self.go_to(target, now);
    }

    fn seek(&mut self, to: f64, now: f64) {
        if self.heard.is_none() || !to.is_finite() {
            return;
        }
        if self.mix.as_ref().is_some_and(|mix| mix.out_gone) {
            return;
        }
        self.cancel_mix(now);
        let deck = &mut self.decks[self.live];
        let end = deck
            .duration()
            .or_else(|| self.heard.as_ref().and_then(|h| length_of(&h.track)));
        let to = end.map_or(to.max(0.0), |end| to.clamp(0.0, end.max(0.0)));
        deck.seek(to);
    }

    // ---- The decks, for whoever watches them ----

    /// The transition into the warm track as it is planned now.
    fn planned(&self) -> Option<TransitionPlan> {
        let heard = self.heard.as_ref()?;
        let cue = self.cue.as_ref().filter(|cue| !cue.now)?;
        let deck = &self.decks[self.live];
        let length = deck.duration().or_else(|| length_of(&heard.track));
        let next_length = cue
            .loaded_at
            .and_then(|_| self.decks[self.other()].duration())
            .or_else(|| length_of(&cue.track));
        Some(plan_transition(
            length.map(seconds),
            seconds(deck.position()),
            next_length.map(seconds),
            seconds(self.crossfade),
        ))
    }

    /// How the fade into `cue` would be matched, by what is known now. The
    /// fade decides for itself when it begins, by the same rules.
    fn forecast(&self, cue: &Cue, plan: Option<&TransitionPlan>) -> SyncView {
        let Some(heard) = &self.heard else {
            return SyncView::None;
        };
        if self.crossfade <= 0.0 || plan.is_some_and(TransitionPlan::is_cut) {
            return SyncView::Cut;
        }
        if !self.match_beats {
            return SyncView::Off;
        }
        if self.swap_plan().is_some() {
            return SyncView::Cut;
        }
        // (After a ramp: the tempo both meet at.)
        let deck = &self.decks[self.live];
        if let (Some(length), Some(out), Some(inn)) = (deck.duration(), heard.shape, cue.shape)
            && let Some(ramp) = self.phrase_plan(deck.position(), length).and_then(|plan| plan.ramp)
        {
            return SyncView::Matched { rate: out.bpm * ramp.to / inn.bpm, multiple: 1.0, forecast: true };
        }
        let incoming = match &cue.known {
            Some(known) => match known.grid_at(cue.start).filter(BeatGrid::is_usable) {
                Some(grid) => grid,
                None => return SyncView::NoBeatIn,
            },
            None if cue.beats_ask.is_some() || !cue.beats_asked => return SyncView::Pending,
            None => return SyncView::NoBeatIn,
        };
        let outgoing = match &heard.grid {
            Some(TailGrid {
                grid: Some(grid), ..
            }) => *grid,
            Some(TailGrid { ask: None, .. }) => return SyncView::NoBeatOut,
            // (Its last seconds are read shortly before the fade; until
            // then, its start says what tempo to expect.)
            _ => match heard
                .known
                .and_then(|known| known.grid_at(heard.start))
                .filter(BeatGrid::is_usable)
            {
                Some(grid) => grid,
                None => return SyncView::Pending,
            },
        };
        match beats::match_tempo(outgoing.bpm, heard.rate, incoming.bpm, beats::MAX_STRETCH) {
            Ok(matched) => SyncView::Matched {
                rate: matched.rate,
                multiple: matched.multiple,
                forecast: true,
            },
            Err(why) => no_match(why),
        }
    }

    /// Both decks as they are: [`Snapshot::decks`].
    fn deck_views(&self, now: f64) -> Vec<DeckView> {
        let mut views: Vec<DeckView> = (0..2)
            .map(|index| {
                let deck = &self.decks[index];
                DeckView {
                    state: deck.state(),
                    position: deck.position(),
                    duration: deck.duration(),
                    rate: 1.0,
                    gain: Some(self.gains[index])
                        .filter(|gain| gain.is_finite())
                        .unwrap_or(0.0),
                    ..DeckView::default()
                }
            })
            .collect();
        let (live, other) = (self.live, self.other());
        let plan = self.planned();
        let fading = plan
            .as_ref()
            .filter(|plan| !plan.is_cut())
            .and_then(|plan| Some((plan.start_at?.as_secs_f64(), plan.fade.as_secs_f64())));
        // The fade that runs: how long it has, and how much of that is done.
        let at = self.paused_at.unwrap_or(now);
        let running = self.mix.as_ref().and_then(|mix| match mix.stage {
            Stage::Running { began } => Some((mix.fade, (at - began).clamp(0.0, mix.fade))),
            _ => None,
        });
        let around = |view: &DeckView, (fade, done): (f64, f64)| {
            (
                view.position - done * view.rate,
                view.position + (fade - done) * view.rate,
            )
        };

        if let Some(heard) = &self.heard {
            let view = &mut views[live];
            let sync = self.mix.as_ref().filter(|mix| !mix.cut).and_then(|mix| mix.sync.as_ref());
            let tail = heard.grid.as_ref();
            view.track = Some(TrackView::from(&heard.track));
            view.role = if running.is_some() {
                DeckRole::Outgoing
            } else {
                DeckRole::Live
            };
            view.duration = view.duration.or_else(|| length_of(&heard.track));
            view.rate = heard.rate;
            view.start = heard.start;
            view.entry = heard.known.and_then(|known| known.entry);
            let read_late = sync
                .and_then(|sync| sync.outgoing)
                .or(tail.and_then(|tail| tail.grid));
            (view.grid, view.grid_from) = match read_late {
                Some(grid) => (Some(grid), GridFrom::Tail),
                None => heard
                    .known
                    .and_then(|known| grid_from(&known, heard.start))
                    .map_or((None, GridFrom::None), |(grid, from)| (Some(grid), from)),
            };
            view.beats_pending = tail.is_some_and(|tail| tail.ask.is_some())
                || sync.is_some_and(|sync| sync.arriving_out.is_some());
            view.fade = match (running, &self.mix, fading) {
                (Some(fade), ..) => Some(around(view, fade)),
                (None, Some(mix), _) => Some(around(view, (mix.fade, 0.0))),
                (None, None, Some((start, fade))) => Some((start, start + fade * view.rate)),
                (None, None, None) => None,
            };
        }

        if let Some(mix) = &self.mix {
            let view = &mut views[other];
            let sync = mix.sync.as_ref().filter(|_| !mix.cut);
            let known = mix.known.or(sync.and_then(|sync| sync.known_in));
            let own = known.and_then(|known| grid_from(&known, mix.start));
            view.track = Some(TrackView::from(&mix.track));
            view.role = DeckRole::Incoming;
            view.ready = true;
            view.duration = view.duration.or_else(|| length_of(&mix.track));
            view.rate = sync
                .and_then(|sync| sync.nudge)
                .filter(|nudge| nudge.until.is_some())
                .map_or(mix.rate, |nudge| nudge.rate);
            view.start = mix.start;
            view.entry = known.and_then(|known| known.entry);
            view.grid = sync
                .and_then(|sync| sync.incoming)
                .or(own.map(|(grid, _)| grid));
            view.grid_from = match (view.grid, own) {
                (None, _) => GridFrom::None,
                (Some(_), Some((_, from))) => from,
                (Some(_), None) => GridFrom::Intro,
            };
            view.beats_pending = sync.is_some_and(|sync| sync.arriving_in.is_some());
            view.sync = match sync {
                Some(sync) => sync.matched.map_or(SyncView::Pending, |matched| {
                    SyncView::Matched {
                        rate: matched.rate,
                        multiple: matched.multiple,
                        forecast: false,
                    }
                }),
                None => mix.why,
            };
            view.fade = Some(match running {
                Some(fade) => around(view, fade),
                None => (mix.start, mix.start + mix.fade * view.rate),
            });
        } else if let Some(cue) = &self.cue {
            let view = &mut views[other];
            let own = cue.known.and_then(|known| grid_from(&known, cue.start));
            view.track = Some(TrackView::from(&cue.track));
            view.role = DeckRole::Next;
            view.ready = cue.usable();
            view.duration = view.duration.or_else(|| length_of(&cue.track));
            view.start = cue.start;
            view.entry = cue.known.and_then(|known| known.entry);
            (view.grid, view.grid_from) =
                own.map_or((None, GridFrom::None), |(grid, from)| (Some(grid), from));
            view.beats_pending = cue.beats_ask.is_some();
            view.sync = self.forecast(cue, plan.as_ref());
            view.fade = fading.map(|(_, fade)| (cue.start, cue.start + fade));
        }
        views
    }

    fn phase(&self) -> Phase {
        if self.error.is_some() {
            Phase::Error
        } else if self.session.is_none() {
            if self.starting.is_some() {
                Phase::Starting
            } else {
                Phase::Idle
            }
        } else if self.heard.is_none() {
            Phase::Starting
        } else if self.paused {
            Phase::Paused
        } else if self
            .mix
            .as_ref()
            .is_some_and(|mix| matches!(mix.stage, Stage::Running { .. } | Stage::Due { .. }))
        {
            Phase::Mixing
        } else {
            Phase::Playing
        }
    }
}

impl<D: Deck> DjDriver for DjEngine<D> {
    fn command(&mut self, command: Command) {
        let now = (self.clock)();
        match command {
            Command::Start(seed) => self.start(seed, now),
            Command::Play => self.set_paused(false, now),
            Command::Pause => self.set_paused(true, now),
            Command::TogglePlay => {
                // While the first track is still on its way, the button reads
                // "play": pressing it asks for what is already happening, so
                // it must not pause the start.
                if !self.paused && self.heard.is_none() && (self.starting.is_some() || self.cue.is_some()) {
                    return;
                }
                let paused = !self.paused;
                self.set_paused(paused, now);
            }
            Command::Next => self.next(now),
            Command::Previous => self.previous(now),
            Command::Seek(to) => self.seek(to, now),
            Command::SetMaster(master) => {
                if master.is_finite() {
                    self.master = master.clamp(0.0, 1.0);
                    self.push_gains(now);
                }
            }
            Command::SetCrossfade(crossfade) => {
                if crossfade.is_finite() {
                    self.crossfade = crossfade.clamp(0.0, MAX_CROSSFADE.as_secs_f64());
                    self.fade_bars = None;
                }
            }
            Command::SetFadeBars(bars) => {
                let bars = FADE_BAR_CHOICES.into_iter().min_by_key(|choice| choice.abs_diff(bars)).unwrap_or(0);
                self.fade_bars = Some(bars);
                self.crossfade = plain_fade_for(bars);
            }
            Command::SetMatchBeats(on) => self.match_beats = on,
            Command::SetStartOnBeat(on) => self.start_on_beat = on,
            Command::SetTransition(transition) => self.transition = transition,
            Command::SetEnergy(energy) => {
                self.energy = energy;
                crate::devlog::line("settings", &format!("energy: {}", energy.name()));
            }
            Command::SetDevLog(level) => {
                self.dev_log = level;
                crate::devlog::set_level(level);
            }
            Command::Flag(note) => self.flag(&note, now),
            Command::PlayNext(id) => {
                if let Some(session) = self.session.as_mut() {
                    session.move_to(&id, 0);
                    self.arranger.place(&id);
                }
            }
            Command::Remove(id) => {
                if let Some(session) = self.session.as_mut() {
                    session.remove(&id);
                }
            }
            Command::Reshape(id) => {
                // Read now, not at the next look: a mark made while
                // listening counts from this tick on.
                let shape = self.services.shape_of(&id);
                if let Some(heard) = self.heard.as_mut().filter(|heard| heard.track.id == id) {
                    heard.shape = shape;
                }
                if let Some(cue) = self.cue.as_mut().filter(|cue| cue.track.id == id) {
                    cue.shape = shape;
                }
                if let Some(mix) = self.mix.as_mut().filter(|mix| mix.track.id == id) {
                    mix.shape = shape;
                }
            }
            Command::MoveTo(id, index) => {
                if let Some(session) = self.session.as_mut() {
                    session.move_to(&id, index);
                    self.arranger.place(&id);
                }
            }
            Command::Enqueue(track) => {
                if let Some(session) = self.session.as_mut()
                    && session.current().is_none_or(|current| current.id != track.id)
                    && session.upcoming().iter().all(|queued| queued.id != track.id)
                {
                    session.enqueue(track);
                }
            }
            Command::PlayNextTrack(track) => {
                if let Some(session) = self.session.as_mut()
                    && session.current().is_none_or(|current| current.id != track.id)
                {
                    self.arranger.place(&track.id);
                    session.play_next(track);
                }
            }
            Command::Wake => {}
        }
    }

    fn tick(&mut self) {
        let now = (self.clock)();
        let mut seen = [read(&mut self.decks[0]), read(&mut self.decks[1])];
        self.step_tail(now);
        self.poll_start(now);
        if self.session.is_none() || self.error.is_some() {
            if self.session.is_none() {
                self.tell_services();
            }
            return;
        }
        self.poll_refill(now);
        self.arrange(now);
        self.tell_services();
        self.refresh_shapes(now);
        let live = std::mem::take(&mut seen[self.live]);
        let other = std::mem::take(&mut seen[1 - self.live]);
        if self.mix.is_some() {
            self.step_mix(live, other, now);
        } else {
            self.step_steady(live, other, now);
        }
        if self.error.is_some() {
            return;
        }
        self.step_ramp(now);
        self.step_ease(now);
        self.push_gains(now);
    }

    fn snapshot(&self) -> Snapshot {
        let now = (self.clock)();
        let target = self
            .cue
            .as_ref()
            .filter(|cue| cue.now)
            .map(|cue| &cue.track);
        let session = self.session.as_ref();
        let (current, incoming) = match (&self.heard, &self.mix) {
            (Some(heard), Some(mix)) => (Some(&heard.track), Some(&mix.track)),
            (Some(heard), None) => (Some(&heard.track), target),
            (None, _) => (target.or(session.and_then(DjSession::current)), None),
        };
        let deck = &self.decks[self.live];
        let (position, duration) = match &self.heard {
            Some(heard) => (
                deck.position(),
                deck.duration().or_else(|| length_of(&heard.track)),
            ),
            None => (0.0, current.and_then(length_of)),
        };
        let mix = self.mix.as_ref().map_or(0.0, |mix| match mix.stage {
            Stage::Running { began } => progress(self.paused_at.unwrap_or(now), began, mix.fade),
            _ => 0.0,
        });
        Snapshot {
            phase: self.phase(),
            current: current.map(TrackView::from),
            incoming: incoming.map(TrackView::from),
            queue: session.map_or_else(Vec::new, |session| {
                session.upcoming().iter().map(TrackView::from).collect()
            }),
            position,
            duration,
            mix,
            master: self.master,
            crossfade: self.crossfade,
            fade_bars: self.fade_bars.unwrap_or_else(|| bars_for_plain(self.crossfade)),
            match_beats: self.match_beats,
            start_on_beat: self.start_on_beat,
            transition: self.transition,
            energy: self.energy,
            dev_log: self.dev_log,
            beat: self.beat,
            can_go_back: session.is_some_and(DjSession::can_go_back),
            error: self.error.clone(),
            decks: if api::decks_watched() {
                self.deck_views(now)
            } else {
                Vec::new()
            },
            remote: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;
    use std::sync::mpsc::{Sender, channel};

    use kinora_core::beats::{Entry, EntryFound};
    use kinora_core::dj::{Artist, DjOptions, RadioSource, TrackKind};

    use super::*;
    use crate::engine::api::Levels;

    // ---- A deck on virtual time ----

    #[derive(Default)]
    struct World {
        lengths: HashMap<String, f64>,
        bad: HashSet<String>,
        load_time: f64,
    }

    struct DeckInner {
        state: DeckState,
        uri: Option<String>,
        start: f64,
        position: f64,
        duration: Option<f64>,
        gain: f64,
        rate: f64,
        events: Vec<DeckEvent>,
        loading: Option<f64>,
        rates: Vec<f64>,
        loads: Vec<String>,
        stops: u32,
        bass: f64,
        /// A loop asked for, where it starts, and whether it has been played.
        looped: Option<f64>,
        loop_from: Option<f64>,
        loop_done: bool,
        filter: Option<f64>,
        echo: (f64, f64),
        echo_beat: Option<f64>,
        eq: (f64, f64),
    }

    #[derive(Clone)]
    struct FakeDeck {
        inner: Arc<Mutex<DeckInner>>,
        world: Arc<Mutex<World>>,
    }

    impl FakeDeck {
        fn new(world: Arc<Mutex<World>>) -> Self {
            Self {
                inner: Arc::new(Mutex::new(DeckInner {
                    state: DeckState::Idle,
                    uri: None,
                    start: 0.0,
                    position: 0.0,
                    duration: None,
                    gain: 1.0,
                    rate: 1.0,
                    events: Vec::new(),
                    loading: None,
                    rates: Vec::new(),
                    loads: Vec::new(),
                    stops: 0,
                    bass: 0.0,
                    looped: None,
                    loop_from: None,
                    loop_done: false,
                    filter: None,
                    echo: (0.0, 1.0),
                    echo_beat: None,
                    eq: (0.0, 0.0),
                })),
                world,
            }
        }

        fn step(&self, dt: f64) {
            let mut d = self.inner.lock().unwrap();
            if let Some(left) = d.loading {
                if left - dt > 0.0 {
                    d.loading = Some(left - dt);
                } else {
                    d.loading = None;
                    let uri = d.uri.clone().unwrap_or_default();
                    let world = self.world.lock().unwrap();
                    if world.bad.contains(&uri) {
                        d.state = DeckState::Failed;
                        d.events.push(DeckEvent::Failed("cannot open".into()));
                    } else {
                        d.state = DeckState::Paused;
                        d.position = d.start;
                        d.duration = Some(world.lengths.get(&uri).copied().unwrap_or(200.0));
                        d.events.push(DeckEvent::Loaded);
                    }
                }
            } else if d.state == DeckState::Playing {
                d.position += dt * d.rate;
                // (Twice through the loop: the place goes back once.)
                if let (Some(from), Some(length), false) = (d.loop_from, d.looped, d.loop_done)
                    && d.position >= from + length
                {
                    d.position -= length;
                    d.loop_done = true;
                }
                if let Some(length) = d.duration
                    && d.position >= length
                {
                    d.position = length;
                    d.state = DeckState::Ended;
                    d.events.push(DeckEvent::Ended);
                }
            }
        }
    }

    impl Deck for FakeDeck {
        fn load(&mut self, uri: &str, start: f64) {
            let load_time = self.world.lock().unwrap().load_time;
            let mut d = self.inner.lock().unwrap();
            d.state = DeckState::Loading;
            d.uri = Some(uri.to_owned());
            d.start = start;
            d.position = start;
            d.duration = None;
            d.loading = Some(load_time);
            d.loads.push(uri.to_owned());
            d.bass = 0.0;
            (d.looped, d.loop_from, d.loop_done) = (None, None, false);
            d.filter = None;
            d.echo = (0.0, 1.0);
            d.eq = (0.0, 0.0);
        }
        fn play(&mut self) {
            let mut d = self.inner.lock().unwrap();
            if d.state == DeckState::Paused {
                d.state = DeckState::Playing;
            }
        }
        fn pause(&mut self) {
            let mut d = self.inner.lock().unwrap();
            if d.state == DeckState::Playing {
                d.state = DeckState::Paused;
            }
        }
        fn stop(&mut self) {
            let mut d = self.inner.lock().unwrap();
            d.state = DeckState::Idle;
            d.uri = None;
            d.position = 0.0;
            d.duration = None;
            d.loading = None;
            d.stops += 1;
        }
        fn seek(&mut self, seconds: f64) {
            let mut d = self.inner.lock().unwrap();
            if d.loop_done || d.loop_from.is_some_and(|from| d.position > from) {
                d.looped = None;
            }
            d.loop_from = d.looped.map(|_| seconds);
            d.loop_done = false;
            d.position = seconds;
        }
        fn set_filter(&mut self, hz: Option<f64>) {
            self.inner.lock().unwrap().filter = hz;
        }
        fn set_echo(&mut self, send: f64, dry: f64) {
            self.inner.lock().unwrap().echo = (send, dry);
        }
        fn set_echo_beat(&mut self, seconds: f64) {
            self.inner.lock().unwrap().echo_beat = Some(seconds);
        }
        fn set_eq(&mut self, mid_db: f64, high_db: f64) {
            self.inner.lock().unwrap().eq = (mid_db, high_db);
        }
        fn set_loop(&mut self, seconds: Option<f64>) {
            let mut d = self.inner.lock().unwrap();
            d.looped = seconds;
            d.loop_done = false;
        }
        fn set_gain(&mut self, gain: f64) {
            self.inner.lock().unwrap().gain = gain;
        }
        fn set_rate(&mut self, rate: f64) {
            let mut d = self.inner.lock().unwrap();
            d.rate = rate;
            d.rates.push(rate);
        }
        fn set_bass(&mut self, db: f64) {
            self.inner.lock().unwrap().bass = db;
        }
        fn state(&self) -> DeckState {
            self.inner.lock().unwrap().state
        }
        fn position(&self) -> f64 {
            self.inner.lock().unwrap().position
        }
        fn duration(&self) -> Option<f64> {
            self.inner.lock().unwrap().duration
        }
        fn poll_events(&mut self) -> Vec<DeckEvent> {
            std::mem::take(&mut self.inner.lock().unwrap().events)
        }
    }

    // ---- Services that answer as a test says ----

    #[derive(Default)]
    struct Script {
        fail_prepare: HashSet<String>,
        hold_prepare: HashSet<String>,
        drop_prepare: HashSet<String>,
        held_prepares: Vec<(String, Sender<Result<String, String>>)>,
        prepared: Vec<String>,
        starts: Vec<Sender<Result<DjSession, String>>>,
        refills: Vec<(RadioRequest, Sender<Result<RadioPage, String>>)>,
        beats: HashMap<String, TrackBeats>,
        hold_beats: bool,
        held_beats: Vec<(String, Sender<Option<TrackBeats>>)>,
        beat_asks: Vec<(String, bool)>,
        grid: Option<BeatGrid>,
        hold_grid: bool,
        held_grids: Vec<Sender<Option<BeatGrid>>>,
        grid_asks: Vec<(String, f64, f64, Option<f64>)>,
        /// What `coming` was told: (heard or on its way, the next ones).
        coming: Vec<(Vec<String>, Vec<String>)>,
        /// Tracks whose first stream is a link that the deck refuses.
        remote: HashSet<String>,
        refused: Vec<String>,
        shapes: HashMap<String, Shape>,
    }

    #[derive(Default)]
    struct FakeServices(Mutex<Script>);

    impl Services for FakeServices {
        fn start(&self, _seed: DjSeed) -> Receiver<Result<DjSession, String>> {
            let (send, answer) = channel();
            self.0.lock().unwrap().starts.push(send);
            answer
        }
        fn refill(&self, request: RadioRequest) -> Receiver<Result<RadioPage, String>> {
            let (send, answer) = channel();
            self.0.lock().unwrap().refills.push((request, send));
            answer
        }
        fn prepare(&self, video_id: &str) -> Receiver<Result<String, String>> {
            let (send, answer) = channel();
            let mut s = self.0.lock().unwrap();
            s.prepared.push(video_id.to_owned());
            if s.remote.contains(video_id) && !s.refused.iter().any(|id| id == video_id) {
                let _ = send.send(Ok(format!("http://link.invalid/{video_id}")));
            } else if s.drop_prepare.contains(video_id) {
                drop(send);
            } else if s.fail_prepare.contains(video_id) {
                let _ = send.send(Err("no stream".to_owned()));
            } else if s.hold_prepare.contains(video_id) {
                s.held_prepares.push((video_id.to_owned(), send));
            } else {
                let _ = send.send(Ok(uri(video_id)));
            }
            answer
        }
        fn coming(&self, now: &[String], next: &[String]) {
            self.0.lock().unwrap().coming.push((now.to_vec(), next.to_vec()));
        }
        fn refused(&self, video_id: &str) {
            self.0.lock().unwrap().refused.push(video_id.to_owned());
        }
        fn track_beats(
            &self,
            video_id: &str,
            _uri: &str,
            entry: bool,
            _length: Option<f64>,
        ) -> Receiver<Option<TrackBeats>> {
            let (send, answer) = channel();
            let mut s = self.0.lock().unwrap();
            s.beat_asks.push((video_id.to_owned(), entry));
            if s.hold_beats {
                s.held_beats.push((video_id.to_owned(), send));
            } else {
                let _ = send.send(s.beats.get(video_id).copied());
            }
            answer
        }
        fn shape_of(&self, video_id: &str) -> Option<Shape> {
            self.0.lock().unwrap().shapes.get(video_id).copied()
        }
        fn grid_of(
            &self,
            uri: &str,
            start: f64,
            seconds: f64,
            near: Option<f64>,
        ) -> Receiver<Option<BeatGrid>> {
            let (send, answer) = channel();
            let mut s = self.0.lock().unwrap();
            s.grid_asks.push((uri.to_owned(), start, seconds, near));
            if s.hold_grid {
                s.held_grids.push(send);
            } else {
                let _ = send.send(s.grid);
            }
            answer
        }
    }

    // ---- The rig ----

    const TICK: f64 = 0.02;

    fn uri(id: &str) -> String {
        format!("uri:{id}")
    }

    fn track(id: &str, length: u64) -> Track {
        Track {
            id: id.to_owned(),
            title: format!("Song {id}"),
            artists: vec![Artist {
                name: format!("Artist {id}"),
                channel_id: None,
            }],
            album: None,
            duration: Some(Duration::from_secs(length)),
            thumbnail: None,
            year: None,
            kind: TrackKind::Song,
        }
    }

    fn tracks(ids: &[&str]) -> Vec<Track> {
        ids.iter().map(|id| track(id, 200)).collect()
    }

    fn seed() -> DjSeed {
        DjSeed::Playlist {
            id: "PLtest".to_owned(),
            title: None,
            shuffle: false,
        }
    }

    fn page(tracks: Vec<Track>) -> RadioPage {
        RadioPage {
            tracks,
            continuation: None,
            source: RadioSource::Music,
            personal: false,
        }
    }

    fn session(tracks: Vec<Track>, refill_below: usize) -> DjSession {
        let options = DjOptions {
            avoid_repeats: true,
            refill_below,
        };
        DjSession::start(seed(), options, page(tracks))
    }

    fn grid(bpm: f64, anchor: f64) -> BeatGrid {
        BeatGrid {
            bpm,
            anchor,
            confidence: 0.8,
        }
    }

    struct Rig {
        engine: DjEngine<FakeDeck>,
        decks: [FakeDeck; 2],
        services: Arc<FakeServices>,
        world: Arc<Mutex<World>>,
        clock: Arc<Mutex<f64>>,
    }

    impl Rig {
        fn new() -> Self {
            let world = Arc::new(Mutex::new(World {
                load_time: 0.1,
                ..World::default()
            }));
            let decks = [FakeDeck::new(world.clone()), FakeDeck::new(world.clone())];
            let services = Arc::new(FakeServices::default());
            let clock = Arc::new(Mutex::new(1000.0));
            let time = clock.clone();
            let engine = DjEngine::with_clock(
                decks[0].clone(),
                decks[1].clone(),
                services.clone(),
                move || *time.lock().unwrap(),
            );
            Self {
                engine,
                decks,
                services,
                world,
                clock,
            }
        }

        /// A session of these tracks, its first one playing.
        fn begin(tracks: Vec<Track>) -> Self {
            let mut rig = Self::new();
            rig.play_session(tracks, 0);
            rig
        }

        fn play_session(&mut self, tracks: Vec<Track>, refill_below: usize) {
            for track in &tracks {
                if let Some(length) = track.duration {
                    self.world
                        .lock()
                        .unwrap()
                        .lengths
                        .insert(uri(&track.id), length.as_secs_f64());
                }
            }
            self.cmd(Command::Start(seed()));
            self.answer_start(Ok(session(tracks, refill_below)));
            self.run(0.3);
        }

        fn answer_start(&self, answer: Result<DjSession, String>) {
            let send = self.services.0.lock().unwrap().starts.pop().unwrap();
            send.send(answer).unwrap();
        }

        fn cmd(&mut self, command: Command) {
            self.engine.command(command);
        }

        /// Makes a track that is not in the session playable, 200 s long.
        fn know(&mut self, id: &str) {
            self.world.lock().unwrap().lengths.insert(uri(id), 200.0);
        }

        fn step(&mut self, dt: f64) {
            *self.clock.lock().unwrap() += dt;
            for deck in &self.decks {
                deck.step(dt);
            }
            self.engine.tick();
        }

        fn run(&mut self, seconds: f64) {
            for _ in 0..(seconds / TICK).round() as usize {
                self.step(TICK);
            }
        }

        /// Run until `done`, for at most `seconds`.
        fn run_until(&mut self, seconds: f64, done: impl Fn(&Snapshot) -> bool) -> bool {
            for _ in 0..(seconds / TICK).round() as usize {
                if done(&self.snap()) {
                    return true;
                }
                self.step(TICK);
            }
            done(&self.snap())
        }

        fn snap(&self) -> Snapshot {
            self.engine.snapshot()
        }

        fn current(&self) -> Option<String> {
            self.snap().current.map(|t| t.id)
        }

        fn incoming(&self) -> Option<String> {
            self.snap().incoming.map(|t| t.id)
        }

        fn queue(&self) -> Vec<String> {
            self.snap().queue.into_iter().map(|t| t.id).collect()
        }

        fn deck_of(&self, id: &str) -> Option<&FakeDeck> {
            let uri = uri(id);
            self.decks
                .iter()
                .find(|deck| deck.inner.lock().unwrap().uri.as_deref() == Some(&uri))
        }

        fn state_of(&self, id: &str) -> Option<DeckState> {
            self.deck_of(id).map(|deck| deck.state())
        }

        fn gain_of(&self, id: &str) -> f64 {
            self.deck_of(id).unwrap().inner.lock().unwrap().gain
        }

        fn rate_of(&self, id: &str) -> f64 {
            self.deck_of(id).unwrap().inner.lock().unwrap().rate
        }

        fn bass_of(&self, id: &str) -> f64 {
            self.deck_of(id).map_or(f64::NAN, |deck| deck.inner.lock().unwrap().bass)
        }

        fn position_of(&self, id: &str) -> f64 {
            self.deck_of(id).unwrap().position()
        }

        fn script(&self) -> std::sync::MutexGuard<'_, Script> {
            self.services.0.lock().unwrap()
        }

        fn history_len(&self) -> usize {
            self.engine.session.as_ref().unwrap().history().len()
        }

        /// Warm, then jump to `at` seconds of the current track.
        fn warm_and_seek(&mut self, at: f64) {
            self.run(3.5);
            self.cmd(Command::Seek(at));
            self.step(TICK);
        }

        /// Into the planned crossfade of a 200 s track (6 s from 194 s).
        fn run_into_fade(&mut self) {
            self.warm_and_seek(193.5);
            assert!(self.run_until(1.0, |s| s.phase == Phase::Mixing), "no fade");
        }
    }

    fn close(a: f64, b: f64, within: f64) -> bool {
        (a - b).abs() <= within
    }

    // ---- Playing ----

    #[test]
    fn starts_from_a_seed_and_plays_the_first_track() {
        let mut rig = Rig::new();
        assert_eq!(rig.snap().phase, Phase::Idle);
        rig.cmd(Command::Start(seed()));
        assert_eq!(rig.snap().phase, Phase::Starting);
        rig.step(TICK);
        assert_eq!(rig.snap().phase, Phase::Starting);
        rig.answer_start(Ok(session(tracks(&["a", "b", "c"]), 0)));
        rig.step(TICK);
        assert_eq!(rig.current().as_deref(), Some("a"));
        assert_eq!(rig.snap().phase, Phase::Starting);
        rig.run(0.3);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Playing);
        assert_eq!(snap.current.unwrap().title, "Song a");
        assert_eq!(snap.duration, Some(200.0));
        assert!(snap.position > 0.0);
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
        assert_eq!(rig.gain_of("a"), 1.0);
        assert_eq!(rig.queue(), ["b", "c"]);
        assert!(!snap.can_go_back);
    }

    #[test]
    fn play_pressed_while_starting_does_not_pause_the_start() {
        let mut rig = Rig::new();
        rig.cmd(Command::Start(seed()));
        rig.cmd(Command::TogglePlay);
        rig.step(TICK);
        rig.answer_start(Ok(session(tracks(&["a", "b"]), 0)));
        rig.step(TICK);
        rig.cmd(Command::TogglePlay);
        rig.run(0.3);
        assert_eq!(rig.snap().phase, Phase::Playing);
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
        // Once it is heard, the button pauses as before.
        rig.cmd(Command::TogglePlay);
        rig.step(TICK);
        assert_eq!(rig.state_of("a"), Some(DeckState::Paused));
    }

    #[test]
    fn a_video_seed_plays_the_video_itself() {
        let mut rig = Rig::new();
        rig.cmd(Command::Start(DjSeed::Video("a".to_owned())));
        let answer = DjSession::start(
            DjSeed::Video("a".to_owned()),
            DjOptions {
                avoid_repeats: true,
                refill_below: 0,
            },
            page(tracks(&["a", "b"])),
        );
        rig.answer_start(Ok(answer));
        rig.run(0.3);
        assert_eq!(rig.current().as_deref(), Some("a"));
        assert_eq!(rig.queue(), ["b"]);
    }

    #[test]
    fn the_next_track_is_warmed_paused_on_the_other_deck() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        assert!(rig.deck_of("b").is_none(), "warms only once under way");
        rig.run(3.5);
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        assert_eq!(rig.gain_of("b"), 0.0);
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
        assert_eq!(rig.script().prepared, ["a", "b"]);
    }

    #[test]
    fn the_services_hear_which_tracks_come_next_and_only_when_that_changes() {
        let ids = |list: &[&str]| list.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d", "e"]));
        rig.run(0.5);
        // As soon as the session is known: the first is heard, two more are ahead.
        assert_eq!(rig.script().coming, [(ids(&["a"]), ids(&["b", "c"]))]);
        rig.run(5.0);
        assert_eq!(rig.script().coming.len(), 1, "nothing changed, nothing said");

        // The queue is edited: the plan follows it.
        rig.cmd(Command::PlayNext("d".to_owned()));
        rig.run(0.2);
        assert_eq!(rig.script().coming.last().unwrap(), &(ids(&["a"]), ids(&["d", "b"])));
        rig.cmd(Command::Remove("d".to_owned()));
        rig.run(0.2);
        assert_eq!(rig.script().coming.last().unwrap(), &(ids(&["a"]), ids(&["b", "c"])));

        // Next: the incoming track is heard, and what follows it is ahead.
        rig.cmd(Command::Next);
        assert!(rig.run_until(2.0, |s| s.phase == Phase::Mixing));
        let (now, next) = rig.script().coming.last().unwrap().clone();
        assert!(now.contains(&"b".to_owned()) && !next.contains(&"b".to_owned()), "{now:?} {next:?}");
        assert_eq!(next, ids(&["c", "e"]));
    }

    #[test]
    fn the_crossfade_follows_the_equal_power_curve_times_the_master() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.cmd(Command::SetMaster(0.5));
        rig.run(3.5);
        rig.cmd(Command::Seek(193.5));
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Mixing));
        let snap = rig.snap();
        assert_eq!(snap.current.unwrap().id, "a");
        assert_eq!(snap.incoming.unwrap().id, "b");
        assert_eq!(rig.queue(), ["c"], "the incoming track left the queue");
        rig.run(3.0);
        let snap = rig.snap();
        assert!(close(snap.mix, 0.5, 0.01), "mix {}", snap.mix);
        let curve = equal_power(snap.mix);
        assert!(close(rig.gain_of("a"), curve.outgoing * 0.5, 1e-3));
        assert!(close(rig.gain_of("b"), curve.incoming * 0.5, 1e-3));
        for _ in 0..50 {
            rig.step(TICK);
            let power = (rig.gain_of("a") / 0.5).powi(2) + (rig.gain_of("b") / 0.5).powi(2);
            assert!(close(power, 1.0, 1e-3), "power {power}");
        }
    }

    #[test]
    fn a_late_tick_causes_no_jump() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run_into_fade();
        let before = rig.snap().mix;
        // The thread was held up for 1.5 s: the curve is where the clock says.
        rig.step(1.5);
        let snap = rig.snap();
        assert!(close(snap.mix, before + 0.25, 0.01), "mix {}", snap.mix);
        assert!(close(
            rig.gain_of("b"),
            equal_power(snap.mix).incoming,
            1e-3
        ));
    }

    #[test]
    fn after_the_fade_the_decks_swap_and_the_next_is_warmed() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d"]));
        rig.run_into_fade();
        assert!(rig.run_until(7.0, |s| s.phase == Phase::Playing));
        rig.run(0.3);
        let snap = rig.snap();
        assert_eq!(snap.current.as_ref().unwrap().id, "b");
        assert_eq!(snap.incoming, None);
        assert_eq!(snap.mix, 0.0);
        assert!(snap.can_go_back);
        assert!(snap.position > 5.0, "the position is the new track's");
        assert!(rig.deck_of("a").is_none(), "the old deck is stopped");
        assert_eq!(rig.gain_of("b"), 1.0);
        assert_eq!(rig.state_of("c"), Some(DeckState::Paused));
        assert_eq!(rig.queue(), ["c", "d"]);
        assert_eq!(rig.history_len(), 1);
        let history = rig.engine.session.as_ref().unwrap().history();
        assert!(!history[0].skipped);
    }

    #[test]
    fn plays_on_through_several_transitions() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d"]));
        for (now, next) in [("a", "b"), ("b", "c"), ("c", "d")] {
            assert_eq!(rig.current().as_deref(), Some(now));
            rig.warm_and_seek(193.5);
            assert!(
                rig.run_until(8.0, |s| s.current.as_ref().is_some_and(|t| t.id == next)
                    && s.phase == Phase::Playing),
                "{now} into {next}"
            );
        }
    }

    #[test]
    fn a_seek_replans_the_transition() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.warm_and_seek(100.0);
        rig.run(1.0);
        assert_eq!(rig.snap().phase, Phase::Playing, "nowhere near the fade");
        // Into the last seconds: the fade starts now, over what is left.
        rig.cmd(Command::Seek(197.0));
        assert!(rig.run_until(0.2, |s| s.phase == Phase::Mixing));
        rig.run(1.5);
        let mix = rig.snap().mix;
        assert!(close(mix, 0.5, 0.03), "a 3 s fade: {mix}");
    }

    #[test]
    fn a_seek_during_the_fade_calls_it_off_and_replans() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run_into_fade();
        rig.run(2.0);
        rig.cmd(Command::Seek(50.0));
        rig.run(0.3);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Playing);
        assert_eq!(snap.current.unwrap().id, "a");
        assert_eq!(snap.incoming, None);
        assert_eq!(snap.mix, 0.0);
        assert!(close(snap.position, 50.3, 0.05));
        assert_eq!(rig.gain_of("a"), 1.0);
        assert_eq!(rig.queue(), ["b", "c"], "the session is back on a");
        assert_eq!(rig.history_len(), 0);
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused), "still warm");
        assert_eq!(rig.gain_of("b"), 0.0);
        assert!(close(rig.position_of("b"), 0.0, 1e-6), "back at its start");
        // And it fades again when the time comes.
        rig.cmd(Command::Seek(193.5));
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Mixing));
    }

    #[test]
    fn a_short_track_cuts_on_its_end() {
        let mut rig = Rig::begin(vec![track("a", 20), track("b", 200), track("c", 200)]);
        rig.run(3.5);
        rig.cmd(Command::Seek(19.0));
        rig.run(0.5);
        assert_eq!(rig.snap().phase, Phase::Playing, "no fade on a short track");
        assert_eq!(rig.gain_of("a"), 1.0);
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        assert!(rig.run_until(1.0, |s| s.current.as_ref().unwrap().id == "b"));
        rig.run(0.1);
        assert_eq!(rig.state_of("b"), Some(DeckState::Playing));
        assert_eq!(rig.gain_of("b"), 1.0);
        assert!(rig.deck_of("a").is_none());
        assert_eq!(rig.queue(), ["c"]);
    }

    #[test]
    fn a_live_track_of_no_known_length_cuts() {
        let mut live = track("a", 200);
        live.duration = None;
        let mut rig = Rig::begin(vec![live, track("b", 200)]);
        // (The deck only knows when it ends.)
        let deck = rig.deck_of("a").unwrap().clone();
        deck.inner.lock().unwrap().duration = None;
        rig.run(3.5);
        deck.inner.lock().unwrap().position = 500.0;
        rig.run(0.5);
        assert_eq!(rig.snap().phase, Phase::Playing);
        {
            let mut deck = deck.inner.lock().unwrap();
            deck.state = DeckState::Ended;
            deck.events.push(DeckEvent::Ended);
        }
        rig.run(0.1);
        assert_eq!(rig.current().as_deref(), Some("b"));
    }

    #[test]
    fn a_crossfade_of_zero_cuts() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.cmd(Command::SetCrossfade(0.0));
        rig.run(3.5);
        rig.cmd(Command::Seek(199.5));
        rig.run(0.3);
        assert_eq!(rig.snap().phase, Phase::Playing);
        assert_eq!(rig.gain_of("a"), 1.0);
        assert!(rig.run_until(0.6, |s| s.current.as_ref().unwrap().id == "b"));
    }

    #[test]
    fn a_cut_with_nothing_ready_waits_for_the_next_track() {
        let mut rig = Rig::begin(vec![track("a", 20), track("b", 200)]);
        rig.script().hold_prepare.insert("b".to_owned());
        rig.run(3.5);
        rig.cmd(Command::Seek(19.5));
        rig.run(1.0);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Starting, "between tracks");
        assert_eq!(snap.current.unwrap().id, "b");
        let (_, send) = rig.script().held_prepares.pop().unwrap();
        send.send(Ok(uri("b"))).unwrap();
        assert!(rig.run_until(0.5, |s| s.phase == Phase::Playing));
        assert_eq!(rig.state_of("b"), Some(DeckState::Playing));
    }

    // ---- Next and Previous ----

    #[test]
    fn next_crossfades_at_once_over_the_setting() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.cmd(Command::SetCrossfade(4.0));
        rig.run(5.0);
        rig.cmd(Command::Next);
        rig.step(TICK);
        assert_eq!(rig.snap().phase, Phase::Mixing);
        assert_eq!(rig.incoming().as_deref(), Some("b"));
        rig.run(2.0);
        assert!(close(rig.snap().mix, 0.5, 0.02));
        assert!(rig.run_until(2.2, |s| s.phase == Phase::Playing));
        assert_eq!(rig.current().as_deref(), Some("b"));
        let history = rig.engine.session.as_ref().unwrap().history();
        assert!(history[0].skipped, "the history says it was skipped");
    }

    #[test]
    fn next_before_the_next_track_is_ready_mixes_when_it_is() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.script().hold_prepare.insert("b".to_owned());
        rig.cmd(Command::Next);
        rig.run(1.0);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Playing, "a plays on meanwhile");
        assert_eq!(snap.current.unwrap().id, "a");
        assert_eq!(snap.incoming.unwrap().id, "b");
        assert_eq!(rig.gain_of("a"), 1.0);
        let (_, send) = rig.script().held_prepares.pop().unwrap();
        send.send(Ok(uri("b"))).unwrap();
        assert!(rig.run_until(0.5, |s| s.phase == Phase::Mixing));
    }

    #[test]
    fn next_with_an_empty_queue_keeps_playing() {
        let mut rig = Rig::begin(tracks(&["a"]));
        rig.run(1.0);
        rig.cmd(Command::Next);
        rig.run(0.5);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Playing);
        assert_eq!(snap.current.unwrap().id, "a");
        assert_eq!(rig.history_len(), 0);
    }

    #[test]
    fn next_during_a_fade_ends_it_quickly_and_moves_on() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d"]));
        rig.run_into_fade();
        rig.run(1.0);
        rig.cmd(Command::Next);
        assert_eq!(rig.current().as_deref(), Some("b"));
        assert_eq!(rig.incoming().as_deref(), Some("c"));
        // The old deck fades out quickly, then c loads on it and mixes in.
        rig.step(TICK);
        assert!(rig.gain_of("a") > 0.0, "not cut dead");
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Mixing));
        assert!(rig.deck_of("a").is_none());
        assert_eq!(rig.current().as_deref(), Some("b"));
        assert_eq!(rig.incoming().as_deref(), Some("c"));
        assert!(rig.run_until(7.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.current().as_deref(), Some("c"));
        assert_eq!(rig.queue(), ["d"]);
    }

    #[test]
    fn rapid_next_presses_land_on_the_last_track() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d", "e"]));
        for id in ["b", "c", "d"] {
            rig.script().hold_prepare.insert(id.to_owned());
        }
        rig.cmd(Command::Next);
        rig.step(TICK);
        rig.cmd(Command::Next);
        rig.step(TICK);
        rig.cmd(Command::Next);
        rig.step(TICK);
        assert_eq!(rig.incoming().as_deref(), Some("d"));
        // Late answers for b and c go nowhere.
        let held = std::mem::take(&mut rig.script().held_prepares);
        for (id, send) in held {
            let _ = send.send(Ok(uri(&id)));
        }
        assert!(rig.run_until(0.5, |s| s.phase == Phase::Mixing));
        assert_eq!(rig.incoming().as_deref(), Some("d"));
        assert!(rig.deck_of("b").is_none() && rig.deck_of("c").is_none());
    }

    #[test]
    fn next_then_previous_before_it_mixes_stays_on_the_track() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.script().hold_prepare.insert("b".to_owned());
        rig.run(0.5);
        rig.cmd(Command::Next);
        rig.step(TICK);
        assert_eq!(rig.incoming().as_deref(), Some("b"));
        rig.cmd(Command::Previous);
        rig.step(TICK);
        let snap = rig.snap();
        assert_eq!(snap.current.unwrap().id, "a");
        assert_eq!(snap.incoming, None);
        assert_eq!(rig.queue(), ["b", "c"]);
        assert_eq!(rig.history_len(), 0);
    }

    #[test]
    fn previous_early_goes_back_and_late_restarts() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run(5.0);
        rig.cmd(Command::Next);
        assert!(rig.run_until(8.0, |s| s.phase == Phase::Playing
            && s.current.as_ref().is_some_and(|t| t.id == "b")));

        // Far into b: it starts over.
        rig.cmd(Command::Seek(50.0));
        rig.step(TICK);
        rig.cmd(Command::Previous);
        rig.step(TICK);
        assert_eq!(rig.current().as_deref(), Some("b"));
        assert!(rig.snap().position < 1.0, "restarted");

        // Within its first seconds: a crossfade back to a.
        rig.cmd(Command::Previous);
        assert_eq!(rig.incoming().as_deref(), Some("a"));
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Mixing));
        assert!(rig.run_until(7.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.current().as_deref(), Some("a"));
        assert_eq!(rig.queue(), ["b", "c"], "b waits first in the queue");
    }

    #[test]
    fn previous_on_the_first_track_restarts_it() {
        let mut rig = Rig::begin(tracks(&["a", "b"]));
        rig.run(1.0);
        rig.cmd(Command::Previous);
        rig.step(TICK);
        assert_eq!(rig.current().as_deref(), Some("a"));
        assert!(rig.snap().position < 0.1);
    }

    // ---- Failures ----

    #[test]
    fn a_next_track_that_cannot_be_prepared_is_skipped() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.script().fail_prepare.insert("b".to_owned());
        rig.run(3.6);
        assert_eq!(rig.snap().phase, Phase::Playing);
        assert_eq!(rig.queue(), ["c"]);
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
        assert_eq!(rig.state_of("c"), Some(DeckState::Paused));
        assert_eq!(rig.snap().error, None);
    }

    #[test]
    fn a_next_track_that_cannot_be_loaded_is_skipped() {
        let mut rig = Rig::new();
        rig.world.lock().unwrap().bad.insert(uri("b"));
        rig.play_session(tracks(&["a", "b", "c"]), 0);
        rig.run(3.6);
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
        assert_eq!(rig.queue(), ["c"]);
        assert_eq!(rig.state_of("c"), Some(DeckState::Paused));
    }

    #[test]
    fn a_link_the_deck_refuses_is_asked_for_again_once_and_the_track_plays() {
        let mut rig = Rig::new();
        rig.world.lock().unwrap().bad.insert("http://link.invalid/b".to_owned());
        rig.script().remote.insert("b".to_owned());
        rig.play_session(tracks(&["a", "b", "c"]), 0);
        rig.run(3.6);
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused), "b was loaded from what the services gave the second time");
        assert_eq!(rig.script().refused, ["b"]);
        assert_eq!(rig.script().prepared.iter().filter(|id| *id == "b").count(), 2);
        assert_eq!(rig.queue(), ["b", "c"], "not dropped");
        // A link that is refused again is a track that cannot be played.
        let mut rig = Rig::new();
        rig.world.lock().unwrap().bad.insert("http://link.invalid/b".to_owned());
        rig.world.lock().unwrap().bad.insert(uri("b"));
        rig.script().remote.insert("b".to_owned());
        rig.play_session(tracks(&["a", "b", "c"]), 0);
        rig.run(3.6);
        assert_eq!(rig.queue(), ["c"]);
        assert_eq!(rig.script().refused, ["b"], "asked for again once, not forever");
    }

    #[test]
    fn a_failed_first_track_moves_on_to_the_second() {
        let mut rig = Rig::new();
        rig.script().fail_prepare.insert("a".to_owned());
        rig.play_session(tracks(&["a", "b", "c"]), 0);
        rig.run(0.5);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Playing);
        assert_eq!(snap.current.unwrap().id, "b");
        assert_eq!(rig.queue(), ["c"]);
    }

    #[test]
    fn a_track_asked_for_by_hand_that_fails_goes_on_to_the_one_after() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d"]));
        rig.script().fail_prepare.insert("b".to_owned());
        rig.cmd(Command::Next);
        rig.run(0.2);
        assert_eq!(rig.incoming().as_deref(), Some("c"));
        assert!(rig.run_until(0.5, |s| s.phase == Phase::Mixing));
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
        assert!(rig.run_until(7.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.current().as_deref(), Some("c"));
        assert_eq!(rig.queue(), ["d"]);
    }

    #[test]
    fn next_when_the_only_other_track_fails_keeps_the_music() {
        let mut rig = Rig::begin(tracks(&["a", "b"]));
        rig.script().fail_prepare.insert("b".to_owned());
        rig.cmd(Command::Next);
        rig.run(0.5);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Playing);
        assert_eq!(snap.current.unwrap().id, "a");
        assert_eq!(snap.incoming, None);
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
        assert!(rig.queue().is_empty());
    }

    #[test]
    fn a_stream_that_never_comes_is_given_up_on() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.script().hold_prepare.insert("b".to_owned());
        rig.run(3.5);
        assert_eq!(rig.queue(), ["b", "c"]);
        rig.run(REQUEST_TIMEOUT + 0.5);
        assert_eq!(rig.queue(), ["c"]);
        assert_eq!(rig.state_of("c"), Some(DeckState::Paused));
    }

    #[test]
    fn a_service_that_drops_its_answer_counts_as_a_failure() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.script().drop_prepare.insert("b".to_owned());
        rig.run(3.6);
        assert_eq!(rig.queue(), ["c"]);
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
    }

    #[test]
    fn a_load_that_never_finishes_is_given_up_on() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.world.lock().unwrap().load_time = 1e9;
        rig.run(3.5);
        assert_eq!(rig.state_of("b"), Some(DeckState::Loading));
        rig.world.lock().unwrap().load_time = 0.1;
        rig.run(REQUEST_TIMEOUT + 0.5);
        assert_eq!(rig.queue(), ["c"]);
        assert_eq!(rig.state_of("c"), Some(DeckState::Paused));
    }

    #[test]
    fn several_failures_with_nothing_playing_end_in_an_error() {
        let mut rig = Rig::new();
        for id in ["a", "b", "c", "d"] {
            rig.script().fail_prepare.insert(id.to_owned());
        }
        rig.play_session(tracks(&["a", "b", "c", "d", "e", "f"]), 0);
        rig.run(0.5);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Error);
        let error = snap.error.unwrap();
        assert!(error.contains("4 tracks in a row"), "{error}");
        assert!(error.contains("no stream"), "{error}");
        assert!(rig.deck_of("e").is_none());
    }

    #[test]
    fn several_failures_let_the_playing_track_finish_first() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d", "e", "f"]));
        for id in ["b", "c", "d", "e"] {
            rig.script().fail_prepare.insert(id.to_owned());
        }
        rig.run(4.5);
        // Too many failed: no more attempts, but the music goes on.
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Playing);
        assert_eq!(snap.error, None);
        assert_eq!(rig.queue(), ["f"]);
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
        assert!(rig.deck_of("f").is_none());
        rig.cmd(Command::Seek(199.0));
        assert!(rig.run_until(2.0, |s| s.phase == Phase::Error));
        assert!(rig.snap().error.unwrap().contains("4 tracks in a row"));
    }

    #[test]
    fn a_track_that_works_clears_the_failures() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d", "e", "f", "g", "h"]));
        for id in ["b", "c", "d"] {
            rig.script().fail_prepare.insert(id.to_owned());
        }
        rig.run(3.7);
        assert_eq!(rig.queue()[0], "e");
        rig.cmd(Command::Next);
        assert!(rig.run_until(8.0, |s| s.phase == Phase::Playing
            && s.current.as_ref().is_some_and(|t| t.id == "e")));
        rig.run(3.5);
        assert_eq!(rig.engine.failures, 0);
    }

    #[test]
    fn next_after_giving_up_tries_once_more() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d", "e", "f"]));
        for id in ["b", "c", "d", "e"] {
            rig.script().fail_prepare.insert(id.to_owned());
        }
        rig.run(4.5);
        assert_eq!(rig.queue(), ["f"]);
        rig.cmd(Command::Next);
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Mixing));
        assert_eq!(rig.incoming().as_deref(), Some("f"));
    }

    #[test]
    fn an_incoming_track_that_breaks_mid_fade_gives_the_music_back() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run_into_fade();
        rig.run(2.0);
        // (Slow, so that c does not start fading in over the check below.)
        rig.world.lock().unwrap().load_time = 5.0;
        {
            let deck = rig.deck_of("b").unwrap();
            let mut d = deck.inner.lock().unwrap();
            d.state = DeckState::Failed;
            d.events.push(DeckEvent::Failed("stream lost".into()));
        }
        rig.step(TICK);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Playing);
        assert_eq!(snap.current.unwrap().id, "a");
        assert_eq!(snap.incoming, None);
        assert_eq!(rig.history_len(), 0, "the session is back on a");
        assert!(!rig.queue().contains(&"b".to_owned()));
        rig.run(0.3);
        assert_eq!(rig.gain_of("a"), 1.0, "back to full volume");
    }

    #[test]
    fn the_outgoing_track_ending_during_the_fade_does_not_stop_it() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run_into_fade();
        rig.run(1.0);
        {
            let deck = rig.deck_of("a").unwrap();
            let mut d = deck.inner.lock().unwrap();
            d.state = DeckState::Ended;
            d.events.push(DeckEvent::Ended);
        }
        rig.run(0.2);
        assert_eq!(rig.snap().phase, Phase::Mixing);
        assert_eq!(rig.state_of("b"), Some(DeckState::Playing));
        assert!(rig.run_until(6.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.current().as_deref(), Some("b"));
    }

    #[test]
    fn the_playing_track_breaking_moves_on_to_the_next() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run(4.0);
        {
            let deck = rig.deck_of("a").unwrap();
            let mut d = deck.inner.lock().unwrap();
            d.state = DeckState::Failed;
            d.events.push(DeckEvent::Failed("gone".into()));
        }
        rig.run(0.1);
        assert_eq!(rig.current().as_deref(), Some("b"));
        assert_eq!(rig.state_of("b"), Some(DeckState::Playing));
    }

    #[test]
    fn a_session_that_cannot_start_says_why() {
        let mut rig = Rig::new();
        rig.cmd(Command::Start(seed()));
        rig.answer_start(Err("offline".to_owned()));
        rig.step(TICK);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Error);
        assert!(snap.error.unwrap().contains("offline"));
    }

    #[test]
    fn an_empty_session_says_so() {
        let mut rig = Rig::new();
        rig.cmd(Command::Start(seed()));
        rig.answer_start(Ok(session(Vec::new(), 0)));
        rig.step(TICK);
        assert_eq!(rig.snap().phase, Phase::Error);
        assert!(rig.snap().error.unwrap().contains("find music"));
    }

    #[test]
    fn running_out_of_music_ends_in_an_error_and_a_new_start_recovers() {
        let mut rig = Rig::begin(tracks(&["a"]));
        rig.run(3.5);
        rig.cmd(Command::Seek(199.5));
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Error));
        assert!(rig.snap().error.unwrap().contains("run out"));
        rig.play_session(tracks(&["x", "y"]), 0);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Playing);
        assert_eq!(snap.error, None);
        assert_eq!(snap.current.unwrap().id, "x");
    }

    // ---- The queue ----

    #[test]
    fn the_queue_is_topped_up_in_the_background() {
        let mut rig = Rig::new();
        rig.play_session(tracks(&["a", "b", "c"]), 5);
        rig.run(0.1);
        let (request, send) = rig.script().refills.pop().expect("a refill was asked for");
        assert!(matches!(request, RadioRequest::Start(_)));
        assert_eq!(rig.snap().phase, Phase::Playing, "the music does not wait");
        send.send(Ok(page(tracks(&["d", "e", "f", "g", "h"]))))
            .unwrap();
        rig.step(TICK);
        assert_eq!(rig.queue(), ["b", "c", "d", "e", "f", "g", "h"]);
    }

    #[test]
    fn a_failed_refill_is_reported_and_retried_later() {
        let mut rig = Rig::new();
        rig.play_session(tracks(&["a", "b", "c"]), 5);
        rig.run(0.1);
        let (_, send) = rig.script().refills.pop().unwrap();
        send.send(Err("offline".to_owned())).unwrap();
        rig.run(1.0);
        assert!(
            rig.script().refills.is_empty(),
            "it waits before asking again"
        );
        assert_eq!(rig.snap().phase, Phase::Playing);
        rig.run(REFILL_PAUSE);
        assert_eq!(rig.script().refills.len(), 1, "asked again");
    }

    #[test]
    fn music_that_ran_dry_resumes_when_a_refill_arrives() {
        let mut rig = Rig::new();
        rig.play_session(vec![track("a", 200)], 5);
        rig.run(0.1);
        let (request, send) = rig.script().refills.pop().unwrap();
        rig.run(3.5);
        rig.cmd(Command::Seek(199.5));
        rig.run(1.0);
        assert_eq!(rig.snap().phase, Phase::Starting, "waiting for more tracks");
        assert!(matches!(request, RadioRequest::Start(_)));
        send.send(Ok(page(tracks(&["b", "c"])))).unwrap();
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.current().as_deref(), Some("b"));
    }

    #[test]
    fn play_next_rewarms_the_next_track() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d"]));
        rig.run(3.5);
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        rig.cmd(Command::PlayNext("d".to_owned()));
        assert_eq!(rig.queue(), ["d", "b", "c"]);
        rig.run(0.3);
        assert!(rig.deck_of("b").is_none());
        assert_eq!(rig.state_of("d"), Some(DeckState::Paused));
    }

    #[test]
    fn a_track_from_outside_plays_next_and_is_warmed() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run(3.5);
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        rig.know("x");
        rig.cmd(Command::PlayNextTrack(track("x", 200)));
        assert_eq!(rig.queue(), ["x", "b", "c"]);
        rig.run(0.3);
        assert!(rig.deck_of("b").is_none());
        assert_eq!(rig.state_of("x"), Some(DeckState::Paused));
        // One that is queued already moves up instead of being listed twice.
        rig.cmd(Command::PlayNextTrack(track("c", 200)));
        assert_eq!(rig.queue(), ["c", "x", "b"]);
    }

    #[test]
    fn a_track_from_outside_followed_by_next_is_mixed_into_now() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run(3.5);
        rig.know("x");
        rig.cmd(Command::SetCrossfade(4.0));
        rig.cmd(Command::PlayNextTrack(track("x", 200)));
        rig.cmd(Command::Next);
        assert!(rig.run_until(8.0, |s| s.current.as_ref().is_some_and(|t| t.id == "x")
            && s.phase == Phase::Playing));
        assert_eq!(rig.queue(), ["b", "c"]);
        assert_eq!(rig.state_of("x"), Some(DeckState::Playing));
    }

    #[test]
    fn a_track_from_outside_joins_the_end_of_the_queue() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run(3.5);
        let prepared = rig.script().prepared.len();
        rig.know("x");
        rig.cmd(Command::Enqueue(track("x", 200)));
        assert_eq!(rig.queue(), ["b", "c", "x"]);
        rig.run(0.3);
        assert_eq!(rig.script().prepared.len(), prepared, "b is still next");
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        // One that waits already keeps its place, and the track that plays
        // is not queued behind itself.
        rig.cmd(Command::Enqueue(track("b", 200)));
        rig.cmd(Command::Enqueue(track("a", 200)));
        rig.cmd(Command::PlayNextTrack(track("a", 200)));
        assert_eq!(rig.queue(), ["b", "c", "x"]);
    }

    #[test]
    fn tracks_from_outside_need_a_session() {
        let mut rig = Rig::new();
        rig.cmd(Command::Enqueue(track("x", 200)));
        rig.cmd(Command::PlayNextTrack(track("y", 200)));
        rig.step(TICK);
        assert_eq!(rig.snap().phase, Phase::Idle);
        assert!(rig.queue().is_empty());
    }

    #[test]
    fn removing_the_warm_track_rewarms() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run(3.5);
        rig.cmd(Command::Remove("b".to_owned()));
        rig.run(0.3);
        assert_eq!(rig.queue(), ["c"]);
        assert!(rig.deck_of("b").is_none());
        assert_eq!(rig.state_of("c"), Some(DeckState::Paused));
    }

    #[test]
    fn moving_a_track_away_from_next_rewarms_and_others_do_not() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d"]));
        rig.run(3.5);
        let prepared = rig.script().prepared.len();
        rig.cmd(Command::MoveTo("d".to_owned(), 1));
        assert_eq!(rig.queue(), ["b", "d", "c"]);
        rig.run(0.3);
        assert_eq!(rig.script().prepared.len(), prepared, "b is still next");
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        rig.cmd(Command::MoveTo("b".to_owned(), 2));
        rig.run(0.3);
        assert!(rig.deck_of("b").is_none());
        assert_eq!(rig.state_of("d"), Some(DeckState::Paused));
    }

    #[test]
    fn queue_edits_during_a_fade_leave_it_alone() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d"]));
        rig.run_into_fade();
        rig.cmd(Command::Remove("b".to_owned()));
        rig.cmd(Command::PlayNext("d".to_owned()));
        assert_eq!(rig.queue(), ["d", "c"]);
        rig.run(1.0);
        assert_eq!(rig.snap().phase, Phase::Mixing);
        assert_eq!(rig.incoming().as_deref(), Some("b"));
        assert!(rig.run_until(6.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.current().as_deref(), Some("b"));
        rig.run(0.3);
        assert_eq!(rig.state_of("d"), Some(DeckState::Paused));
    }

    // ---- Pause, volume ----

    #[test]
    fn pause_and_play_work_while_playing() {
        let mut rig = Rig::begin(tracks(&["a", "b"]));
        rig.cmd(Command::Pause);
        assert_eq!(rig.snap().phase, Phase::Paused);
        let position = rig.snap().position;
        rig.run(1.0);
        assert_eq!(rig.state_of("a"), Some(DeckState::Paused));
        assert_eq!(rig.snap().position, position);
        rig.cmd(Command::Play);
        assert_eq!(rig.snap().phase, Phase::Playing);
        rig.run(0.5);
        assert!(rig.snap().position > position);
        rig.cmd(Command::TogglePlay);
        assert_eq!(rig.snap().phase, Phase::Paused);
        rig.cmd(Command::TogglePlay);
        assert_eq!(rig.snap().phase, Phase::Playing);
    }

    #[test]
    fn pausing_while_starting_starts_paused() {
        let mut rig = Rig::new();
        rig.cmd(Command::Start(seed()));
        rig.cmd(Command::Pause);
        rig.answer_start(Ok(session(tracks(&["a", "b"]), 0)));
        rig.run(0.5);
        assert_eq!(rig.snap().phase, Phase::Paused);
        assert_eq!(rig.state_of("a"), Some(DeckState::Paused));
        rig.cmd(Command::Play);
        rig.run(0.1);
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
    }

    #[test]
    fn pause_during_a_mix_freezes_it_and_play_continues_it() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run_into_fade();
        rig.run(2.0);
        rig.cmd(Command::Pause);
        let frozen = rig.snap();
        assert_eq!(frozen.phase, Phase::Paused);
        let (gain_a, gain_b) = (rig.gain_of("a"), rig.gain_of("b"));
        let (at_a, at_b) = (rig.position_of("a"), rig.position_of("b"));
        rig.run(30.0);
        let held = rig.snap();
        assert_eq!(held.phase, Phase::Paused);
        assert_eq!(held.mix, frozen.mix, "the fade is frozen");
        assert_eq!(rig.state_of("a"), Some(DeckState::Paused));
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        assert_eq!(rig.gain_of("a"), gain_a);
        assert_eq!(rig.gain_of("b"), gain_b);
        assert_eq!(rig.position_of("a"), at_a);
        assert_eq!(rig.position_of("b"), at_b);

        rig.cmd(Command::Play);
        assert_eq!(rig.snap().phase, Phase::Mixing);
        assert!(close(rig.snap().mix, frozen.mix, 1e-6), "no jump on resume");
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
        assert_eq!(rig.state_of("b"), Some(DeckState::Playing));
        rig.run(1.2);
        assert!(close(rig.snap().mix, frozen.mix + 0.2, 0.01));
        assert!(rig.run_until(4.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.current().as_deref(), Some("b"));
    }

    #[test]
    fn the_master_changes_during_a_paused_mix() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run_into_fade();
        rig.run(3.0);
        rig.cmd(Command::Pause);
        let mix = rig.snap().mix;
        rig.cmd(Command::SetMaster(0.25));
        let curve = equal_power(mix);
        assert!(close(rig.gain_of("a"), curve.outgoing * 0.25, 1e-3));
        assert!(close(rig.gain_of("b"), curve.incoming * 0.25, 1e-3));
        assert_eq!(rig.snap().master, 0.25);
    }

    #[test]
    fn next_while_paused_changes_track_and_stays_paused() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run(4.0);
        rig.cmd(Command::Pause);
        rig.cmd(Command::Next);
        rig.run(0.5);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Paused);
        assert_eq!(snap.current.unwrap().id, "b");
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        assert!(rig.deck_of("a").is_none());
        rig.cmd(Command::Play);
        rig.run(0.1);
        assert_eq!(rig.state_of("b"), Some(DeckState::Playing));
    }

    #[test]
    fn next_during_a_paused_mix_stays_paused() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d"]));
        rig.run_into_fade();
        rig.run(1.0);
        rig.cmd(Command::Pause);
        rig.cmd(Command::Next);
        rig.run(0.5);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Paused);
        assert_eq!(snap.current.unwrap().id, "c");
        assert_eq!(rig.state_of("c"), Some(DeckState::Paused));
        assert!(rig.deck_of("a").is_none() && rig.deck_of("b").is_none());
    }

    #[test]
    fn settings_are_clamped_and_shown() {
        let mut rig = Rig::new();
        rig.cmd(Command::SetMaster(3.0));
        rig.cmd(Command::SetCrossfade(100.0));
        rig.cmd(Command::SetMatchBeats(true));
        rig.cmd(Command::SetStartOnBeat(true));
        let snap = rig.snap();
        assert_eq!(snap.master, 1.0);
        assert_eq!(snap.crossfade, 12.0);
        assert!(snap.match_beats && snap.start_on_beat);
        rig.cmd(Command::SetMaster(f64::NAN));
        rig.cmd(Command::SetMaster(-1.0));
        assert_eq!(rig.snap().master, 0.0);
    }

    #[test]
    fn commands_with_nothing_playing_do_nothing() {
        let mut rig = Rig::new();
        for command in [
            Command::Play,
            Command::Pause,
            Command::TogglePlay,
            Command::Next,
            Command::Previous,
            Command::Seek(10.0),
            Command::PlayNext("x".to_owned()),
            Command::Remove("x".to_owned()),
            Command::MoveTo("x".to_owned(), 3),
        ] {
            rig.cmd(command);
            rig.step(TICK);
        }
        assert_eq!(rig.snap().phase, Phase::Idle);
    }

    // ---- Races ----

    #[test]
    fn a_new_session_ignores_late_answers_from_the_old_one() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.script().hold_prepare.insert("b".to_owned());
        rig.run(3.5);
        let (_, late_prepare) = rig.script().held_prepares.pop().unwrap();
        // A start that is overtaken by another one.
        rig.cmd(Command::Start(seed()));
        let late_start = rig.script().starts.pop().unwrap();
        rig.script().hold_prepare.clear();
        rig.play_session(tracks(&["x", "y"]), 0);

        let _ = late_start.send(Ok(session(tracks(&["old"]), 0)));
        let _ = late_prepare.send(Ok(uri("b")));
        rig.run(4.0);
        let snap = rig.snap();
        assert_eq!(snap.current.unwrap().id, "x");
        assert_eq!(rig.queue(), ["y"]);
        assert!(rig.deck_of("a").is_none() && rig.deck_of("b").is_none());
        assert_eq!(rig.state_of("y"), Some(DeckState::Paused));
    }

    #[test]
    fn a_late_refill_of_an_old_session_is_ignored() {
        let mut rig = Rig::new();
        rig.play_session(tracks(&["a", "b"]), 5);
        rig.run(0.1);
        let (_, late) = rig.script().refills.pop().unwrap();
        rig.play_session(tracks(&["x", "y", "z"]), 0);
        let _ = late.send(Ok(page(tracks(&["old1", "old2"]))));
        rig.run(0.5);
        assert_eq!(rig.queue(), ["y", "z"]);
    }

    #[test]
    fn a_stale_answer_of_another_generation_is_not_read() {
        let (send, answer) = channel();
        send.send(1).unwrap();
        let ask = Ask {
            generation: 1,
            answer,
        };
        assert!(matches!(ask.poll(2), Answer::Lost));
        assert!(matches!(ask.poll(1), Answer::Ready(1)));
    }

    #[test]
    fn starting_during_a_mix_is_clean() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run_into_fade();
        rig.run(1.0);
        rig.play_session(tracks(&["x", "y"]), 0);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Playing);
        assert_eq!(snap.current.unwrap().id, "x");
        assert_eq!(snap.incoming, None);
        assert_eq!(snap.mix, 0.0);
        assert_eq!(rig.gain_of("x"), 1.0);
        assert_eq!(rig.rate_of("x"), 1.0);
        assert!(rig.deck_of("a").is_none() && rig.deck_of("b").is_none());
    }

    #[test]
    fn a_stale_event_from_what_a_deck_held_before_is_ignored() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.world.lock().unwrap().load_time = 5.0;
        rig.run(3.3);
        let deck = rig.deck_of("b").unwrap().clone();
        assert_eq!(deck.state(), DeckState::Loading);
        {
            let mut d = deck.inner.lock().unwrap();
            d.events
                .push(DeckEvent::Failed("from the old track".into()));
            d.events.push(DeckEvent::Ended);
            d.events.push(DeckEvent::Loaded);
        }
        rig.run(0.2);
        assert_eq!(rig.queue(), ["b", "c"], "b was not skipped");
        assert_eq!(deck.state(), DeckState::Loading);
        assert!(rig.engine.cue.as_ref().unwrap().loaded_at.is_none());
    }

    #[test]
    fn a_previous_track_that_fails_leaves_the_music_where_it_was() {
        let mut rig = Rig::begin(tracks(&["z", "a", "b", "c"]));
        for next in ["a", "b"] {
            rig.run(4.0);
            rig.cmd(Command::Next);
            assert!(rig.run_until(8.0, |s| s.phase == Phase::Playing
                && s.current.as_ref().is_some_and(|t| t.id == next)));
        }
        rig.cmd(Command::Seek(1.0));
        rig.step(TICK);
        rig.script().fail_prepare.insert("a".to_owned());
        rig.cmd(Command::Previous);
        rig.run(0.5);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Playing);
        assert_eq!(snap.current.unwrap().id, "b");
        assert_eq!(snap.incoming, None);
        assert_eq!(rig.state_of("b"), Some(DeckState::Playing));
        assert_eq!(rig.queue(), ["c"]);
        let session = rig.engine.session.as_ref().unwrap();
        assert_eq!(session.current().unwrap().id, "b");
    }

    #[test]
    fn a_seek_after_quick_nexts_puts_the_queue_back() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c", "d"]));
        rig.script().hold_prepare.insert("b".to_owned());
        rig.run(1.0);
        rig.cmd(Command::Next);
        rig.step(TICK);
        rig.cmd(Command::Next);
        assert!(rig.run_until(0.5, |s| s.phase == Phase::Mixing));
        assert_eq!(rig.incoming().as_deref(), Some("c"));
        rig.cmd(Command::Seek(30.0));
        rig.step(TICK);
        let session = rig.engine.session.as_ref().unwrap();
        assert_eq!(session.current().unwrap().id, "a");
        assert_eq!(rig.queue(), ["b", "c", "d"]);
        assert_eq!(rig.snap().incoming, None);
    }

    #[test]
    fn both_tracks_breaking_in_a_fade_moves_on_to_the_next() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run_into_fade();
        rig.run(1.0);
        for (id, state, event) in [
            ("a", DeckState::Ended, DeckEvent::Ended),
            ("b", DeckState::Failed, DeckEvent::Failed("lost".into())),
        ] {
            let deck = rig.deck_of(id).unwrap();
            let mut d = deck.inner.lock().unwrap();
            d.state = state;
            d.events.push(event);
        }
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Playing
            && s.current.as_ref().is_some_and(|t| t.id == "c")));
        assert_eq!(rig.state_of("c"), Some(DeckState::Playing));
        assert_eq!(rig.gain_of("c"), 1.0);
    }

    #[test]
    fn a_stale_end_or_failure_of_a_playing_deck_is_ignored() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run(1.0);
        {
            let deck = rig.deck_of("a").unwrap();
            let mut d = deck.inner.lock().unwrap();
            d.events.push(DeckEvent::Ended);
            d.events
                .push(DeckEvent::Failed("about the last file".into()));
        }
        rig.run(0.2);
        assert_eq!(rig.current().as_deref(), Some("a"));
        assert_eq!(rig.state_of("a"), Some(DeckState::Playing));
        assert_eq!(rig.engine.failures, 0);
    }

    // ---- Match Beats ----

    /// Two tracks whose tempos can be matched: a at 120 BPM, b at 124.
    fn matched_rig(names: &[&str]) -> Rig {
        let mut rig = Rig::new();
        rig.cmd(Command::SetMatchBeats(true));
        {
            let mut script = rig.script();
            script.grid = Some(grid(120.0, 0.0));
            script.beats.insert(
                "b".to_owned(),
                TrackBeats::new(Some(grid(124.0, 0.1)), 45.0),
            );
        }
        rig.play_session(tracks(names), 0);
        rig
    }

    // ---- Mixes by bars and phrases ----

    fn shape(bpm: f64, downbeat: f64, steady: f64) -> Shape {
        Shape { bpm, downbeat, bars_sure: true, phrase_bars: 16, phrase_from: downbeat, steady, outro: None, drop: None, exit: None, build_end: None, loudness: None, key: None, sung: Default::default(), levels: Default::default() }
    }

    /// `matched_rig`, with whole analyses of a (120 BPM, bars from 0.5 s) and
    /// b (124 BPM, bars from 0.3 s).
    fn phrase_rig(steady: f64) -> Rig {
        let rig = matched_rig(&["a", "b", "c"]);
        {
            let mut script = rig.script();
            script.shapes.insert("a".to_owned(), shape(120.0, 0.5, steady));
            script.shapes.insert("b".to_owned(), shape(124.0, 0.3, steady));
        }
        rig
    }

    #[test]
    fn a_track_marked_while_it_plays_is_mixed_out_of_by_its_marks() {
        let mut rig = phrase_rig(0.3);
        rig.cmd(Command::SetEnergy(Energy::Punchy));
        rig.cmd(Command::SetStartOnBeat(true));
        let drop = 0.3 + 12.0 * 4.0 * 60.0 / 124.0;
        rig.script().shapes.insert("b".to_owned(), Shape { drop: Some(drop), ..shape(124.0, 0.3, 0.3) });
        // a plays with the analysis as it was found: no outro in it.
        rig.warm_and_seek(130.0);
        // The user marks a's outro at 160.5 s: the engine reads its shape again.
        rig.script().shapes.insert("a".to_owned(), Shape { exit: Some(160.5), ..shape(120.0, 0.5, 0.3) });
        rig.cmd(Command::Reshape("a".to_owned()));
        let at = until_b_plays(&mut rig, 60.0);
        // As when the analysis finds that outro: eight bars before it, and a bar unheard.
        assert!(close(at, 142.5, 0.03), "started at {at}");
    }

    /// Runs until b plays; a's position then.
    /// Steps until `done` says so, for at most `seconds`.
    fn step_until(rig: &mut Rig, seconds: f64, done: impl Fn(&Rig) -> bool) -> bool {
        for _ in 0..(seconds / TICK) as usize {
            if done(rig) {
                return true;
            }
            rig.step(TICK);
        }
        done(rig)
    }

    fn until_b_plays(rig: &mut Rig, seconds: f64) -> f64 {
        for _ in 0..(seconds / TICK) as usize {
            if rig.state_of("b") == Some(DeckState::Playing) {
                return rig.position_of("a");
            }
            rig.step(TICK);
        }
        panic!("b never played");
    }

    #[test]
    fn a_mix_by_bars_starts_on_a_four_bar_line_and_lands_bar_one_on_bar_one() {
        let mut rig = phrase_rig(0.3);
        rig.warm_and_seek(150.0);
        // b waits on its first bar.
        rig.run(2.0);
        assert!(close(rig.position_of("b"), 0.3, 1e-6), "b held at {}", rig.position_of("b"));
        let at = until_b_plays(&mut rig, 60.0);
        // A 6 s setting at 2 s a bar: a fade of 4 bars (8 s) that ends 0.5 s
        // before 200 s may start at 191.5 at the latest; the phrase before
        // (160.5) is too far back, so the last four-bar line: 184.5.
        assert!(close(at, 184.5, 0.03), "started at {at}");
        let started = *rig.clock.lock().unwrap();
        rig.run(0.5);
        let matched = beats::match_tempo(120.0, 1.0, 124.0, beats::MAX_STRETCH).unwrap();
        let by_bars = BeatMatch { period_in: matched.period_in * 4.0, period_out: matched.period_out * 4.0, ..matched };
        let (a, b) = (shape(120.0, 0.5, 0.3), shape(124.0, 0.3, 0.3));
        let bar_error = by_bars.error(&a.bars(), rig.position_of("a"), &b.bars(), rig.position_of("b"));
        assert!(bar_error.abs() < 0.03, "bars {:.1} ms apart", bar_error * 1000.0);
        let beat_error = matched.error(&a.beats(), rig.position_of("a"), &b.beats(), rig.position_of("b"));
        assert!(beat_error.abs() < 0.03, "beats {:.1} ms apart", beat_error * 1000.0);
        assert!(rig.snap().beat.matched);
        assert!(rig.run_until(10.0, |s| s.phase == Phase::Playing));
        // (b has nothing before its first bar: that bar plays unheard, and
        // the fade is a bar shorter, to end where it was planned to.)
        let took = *rig.clock.lock().unwrap() - started;
        assert!(close(took, 8.0, 0.1), "the fade took {took} s");
    }

    #[test]
    fn next_waits_for_the_next_four_bar_line() {
        let mut rig = phrase_rig(0.3);
        rig.warm_and_seek(50.3);
        rig.run(2.0);
        // At 52.3: the next four-bar line at least a second ahead is 56.5.
        rig.cmd(Command::Next);
        let at = until_b_plays(&mut rig, 10.0);
        assert!(close(at, 56.5, 0.03), "started at {at}");
        let matched = beats::match_tempo(120.0, 1.0, 124.0, beats::MAX_STRETCH).unwrap();
        let by_bars = BeatMatch { period_in: matched.period_in * 4.0, period_out: matched.period_out * 4.0, ..matched };
        rig.run(0.5);
        let (a, b) = (shape(120.0, 0.5, 0.3), shape(124.0, 0.3, 0.3));
        let error = by_bars.error(&a.bars(), rig.position_of("a"), &b.bars(), rig.position_of("b"));
        assert!(error.abs() < 0.03, "bars {:.1} ms apart", error * 1000.0);
        let started = *rig.clock.lock().unwrap();
        assert!(rig.run_until(10.0, |s| s.phase == Phase::Playing));
        assert!(close(*rig.clock.lock().unwrap() - started, 7.5, 0.1), "4 bars in all, the first unheard");
    }

    #[test]
    fn the_mix_lasts_as_many_bars_as_set() {
        let mut rig = phrase_rig(0.3);
        rig.cmd(Command::SetFadeBars(8));
        let snap = rig.snap();
        assert_eq!((snap.fade_bars, snap.crossfade), (8, 12.0), "plain fades: 8 bars at 120 BPM, at most 12 s");
        rig.warm_and_seek(50.3);
        rig.run(2.0);
        rig.cmd(Command::Next);
        until_b_plays(&mut rig, 10.0);
        let started = *rig.clock.lock().unwrap();
        assert!(rig.run_until(20.0, |s| s.phase == Phase::Playing));
        assert!(close(*rig.clock.lock().unwrap() - started, 16.0, 0.1), "8 bars of 2 s in all, the first unheard");
        rig.cmd(Command::SetFadeBars(5));
        assert_eq!(rig.snap().fade_bars, 4, "the nearest length there is");
        rig.cmd(Command::SetFadeBars(0));
        assert_eq!((rig.snap().fade_bars, rig.snap().crossfade), (0, 0.0), "cuts");
        rig.cmd(Command::SetCrossfade(12.0));
        assert_eq!(rig.snap().fade_bars, 8, "seconds set by hand: the bars nearest them");
    }

    #[test]
    fn the_incoming_track_starts_a_bar_early_unheard_and_late_starts_are_put_right_then() {
        let mut rig = phrase_rig(0.3);
        rig.cmd(Command::SetStartOnBeat(true));
        {
            let mut script = rig.script();
            let mut beats = TrackBeats::new(Some(grid(124.0, 0.1)), 45.0);
            beats.entry = Some(Entry { start: 20.0, grid: None, found: EntryFound::Later { beats_in: None } });
            script.beats.insert("b".to_owned(), beats);
        }
        rig.warm_and_seek(150.0);
        until_b_plays(&mut rig, 60.0);
        let bar_in: f64 = 4.0 * 60.0 / 124.0;
        // (Its drums come in at 20 s: it comes in eight bars before.)
        let cue = 0.3 + (((20.0 - 0.3) / bar_in).ceil() - 8.0) * bar_in;
        assert!(close(rig.position_of("b"), cue - bar_in, 0.03), "a bar before its cue: {}", rig.position_of("b"));
        // The deck lands 20 ms late, as a sound server's block makes it.
        rig.deck_of("b").unwrap().inner.lock().unwrap().position -= 0.02;
        let mut heard_before_cue = 0.0f64;
        while rig.position_of("b") < cue - 0.01 {
            heard_before_cue = heard_before_cue.max(rig.gain_of("b"));
            rig.step(TICK);
        }
        assert_eq!(heard_before_cue, 0.0, "nothing heard before the cue");
        let error = rig.snap().beat.error_ms.unwrap();
        assert!(error.abs() < 1.5, "put right before the fade: {error} ms apart");
        rig.run(0.5);
        assert!(rig.gain_of("b") > 0.0, "then the fade");
        assert!(close(rig.rate_of("b"), 120.0 / 124.0, 1e-9), "at its matched rate again");
    }

    #[test]
    fn a_track_comes_in_over_its_intro_never_on_its_drop() {
        // 120 BPM: a bar is 2 s, bars from 0.5 s.
        let with_drop = |drop: f64| Shape { drop: Some(drop), ..shape(120.0, 0.5, 0.3) };
        // A long intro: eight bars before the drop (sixteen for a long fade),
        // which lands eight (sixteen) bars later.
        assert_eq!(with_drop(64.5).mix_in(0.0, 8.0), (64.5 - 16.0, None, Some(8.0)));
        assert_eq!(with_drop(64.5).mix_in(0.0, 16.0), (64.5 - 32.0, None, Some(16.0)));
        // Its drums come in on the drop (or after it): eight bars before it all the same.
        assert_eq!(with_drop(40.5).mix_in(40.5, 8.0), (40.5 - 16.0, None, Some(8.0)));
        assert_eq!(with_drop(40.5).mix_in(46.0, 8.0), (40.5 - 16.0, None, Some(8.0)));
        // Six bars of intro: four bars before the drop, twice.
        assert_eq!(with_drop(12.5).mix_in(0.0, 8.0), (12.5 - 8.0, Some(8.0), Some(8.0)));
        // From the first bar in full: its first four bars, twice.
        assert_eq!(with_drop(0.5).mix_in(0.0, 8.0), (0.5, Some(8.0), Some(8.0)));
        // No drop found: from its start when its drums are in there...
        assert_eq!(shape(120.0, 0.5, 0.3).mix_in(0.0, 8.0), (0.5, None, None));
        // ...and where they come in later, that is kept clear of like a drop.
        assert_eq!(shape(120.0, 0.5, 0.3).mix_in(20.0, 8.0), (20.5 - 16.0, None, Some(8.0)));
        assert_eq!(shape(120.0, 0.5, 0.3).mix_in(7.0, 8.0), (0.5, Some(8.0), Some(8.0)));
    }

    #[test]
    fn a_short_intro_is_played_twice_and_the_drop_lands_eight_bars_in() {
        let mut rig = phrase_rig(0.3);
        rig.cmd(Command::SetStartOnBeat(true));
        // b (124 BPM, bars from 0.3 s): its drop five bars in.
        let bar_in: f64 = 4.0 * 60.0 / 124.0;
        let drop = 0.3 + 5.0 * bar_in;
        rig.script().shapes.insert("b".to_owned(), Shape { drop: Some(drop), ..shape(124.0, 0.3, 0.3) });
        rig.warm_and_seek(150.0);
        until_b_plays(&mut rig, 60.0);
        let cue = drop - 4.0 * bar_in;
        assert!(close(rig.position_of("b"), cue, 0.03), "on its cue: {}", rig.position_of("b"));
        // Eight bars at a's tempo (2 s a bar), then b is at its drop.
        rig.run(16.0);
        assert!(close(rig.position_of("b"), drop, 0.1), "at its drop (not four bars past it): {}", rig.position_of("b"));
    }

    #[test]
    fn punchy_the_incoming_drop_lands_where_the_outgoing_track_falls_into_its_outro() {
        let mut rig = phrase_rig(0.3);
        rig.cmd(Command::SetEnergy(Energy::Punchy));
        rig.cmd(Command::SetStartOnBeat(true));
        // a falls into its outro at 160.5 (of 200 s); b drops at 0.3 + 12 bars.
        let bar_in: f64 = 4.0 * 60.0 / 124.0;
        let drop = 0.3 + 12.0 * bar_in;
        {
            let mut script = rig.script();
            script.shapes.insert("a".to_owned(), Shape { exit: Some(160.5), ..shape(120.0, 0.5, 0.3) });
            script.shapes.insert("b".to_owned(), Shape { drop: Some(drop), ..shape(124.0, 0.3, 0.3) });
        }
        rig.warm_and_seek(130.0);
        let at = until_b_plays(&mut rig, 60.0);
        // Eight bars before the fall (144.5), and a bar before that unheard.
        assert!(close(at, 142.5, 0.03), "started at {at}");
        let mut filtered = false;
        while rig.position_of("a") < 160.4 {
            filtered |= rig.deck_of("a").unwrap().inner.lock().unwrap().filter.is_some();
            rig.step(TICK);
        }
        assert!(!filtered, "into its outro: no filter");
        // (b plays at 120/124 of its speed: where it is when a is at 160.5.)
        let b_then = rig.position_of("b") + (160.5 - rig.position_of("a")) * 120.0 / 124.0;
        assert!(close(b_then, drop, 0.03), "b at its drop as a falls: {b_then}");
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Playing), "the fade over there");
    }

    /// a (bars of 2 s from 0.5, phrases of 16 bars) falls into its outro at
    /// `exit`; b drops twelve bars in. Mixed smooth (as set by default), a
    /// sought to `from`. Also gives b's drop.
    fn smooth_rig(exit: f64, from: f64) -> (Rig, f64) {
        let drop = 0.3 + 12.0 * 4.0 * 60.0 / 124.0;
        let rig = smooth_rig_of(
            Shape { exit: Some(exit), ..shape(120.0, 0.5, 0.3) },
            Shape { drop: Some(drop), ..shape(124.0, 0.3, 0.3) },
            from,
        );
        (rig, drop)
    }

    /// `smooth_rig` with these analyses of a and b, a played from `from`.
    fn smooth_rig_of(a: Shape, b: Shape, from: f64) -> Rig {
        let mut rig = phrase_rig(0.3);
        rig.cmd(Command::SetStartOnBeat(true));
        {
            let mut script = rig.script();
            script.shapes.insert("a".to_owned(), a);
            script.shapes.insert("b".to_owned(), b);
        }
        rig.warm_and_seek(from);
        rig
    }

    /// Whether a is filtered at some point until it is at `to`.
    fn filtered_until(rig: &mut Rig, to: f64) -> bool {
        let mut filtered = false;
        while rig.position_of("a") < to {
            filtered |= rig.deck_of("a").unwrap().inner.lock().unwrap().filter.is_some();
            rig.step(TICK);
        }
        filtered
    }

    #[test]
    fn smooth_the_incoming_intro_goes_under_the_outro_and_its_drop_lands_once_the_outgoing_track_is_gone() {
        assert_eq!(Rig::new().snap().energy, Energy::Smooth, "smooth by default");
        let (mut rig, drop) = smooth_rig(160.5, 130.0);
        let at = until_b_plays(&mut rig, 60.0);
        // The outro (160.5 to the last phrase, 192.5) is sixteen bars: the
        // eight-bar blend is its last eight, from 176.5, and a bar unheard.
        assert!(close(at, 174.5, 0.03), "started at {at}");
        assert!(!filtered_until(&mut rig, 192.4), "an outro: no filter");
        let b_then = rig.position_of("b") + (192.5 - rig.position_of("a")) * 120.0 / 124.0;
        assert!(close(b_then, drop, 0.03), "b at its drop as a is gone: {b_then}");
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Playing), "the fade over there");
    }

    #[test]
    fn smooth_an_outro_shorter_than_the_blend_keeps_the_whole_blend_and_the_drop_lands_as_it_ends() {
        // Four bars of outro: 184.5 to the last phrase, 192.5.
        let (mut rig, drop) = smooth_rig(184.5, 150.0);
        let at = until_b_plays(&mut rig, 60.0);
        // Still eight bars (four of them under a's last full bars), and a bar unheard.
        assert!(close(at, 174.5, 0.03), "started at {at}");
        assert!(!filtered_until(&mut rig, 192.4), "an outro: no filter");
        let b_then = rig.position_of("b") + (192.5 - rig.position_of("a")) * 120.0 / 124.0;
        assert!(close(b_then, drop, 0.03), "b at its drop as a is gone: {b_then}");
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Playing), "the fade over as a's outro ends");
    }

    /// Bar levels (dB) for a track with bars from `downbeat`, `bar` long:
    /// `quiet` dB before `from`, `loud` dB from it on.
    fn levels_from(downbeat: f64, bar: f64, from: f64, quiet: f32, loud: f32) -> Levels {
        let first = downbeat.rem_euclid(bar);
        Levels::of(&(0..200).map(|index| if first + f64::from(index) * bar < from - 0.01 { quiet } else { loud }).collect::<Vec<_>>())
    }

    /// How loud the two decks are together (dB from a loud bar), by their
    /// gain, EQ and bass, and the tracks' bar levels.
    fn heard_db(rig: &Rig, shapes: &[(&str, Shape)]) -> f64 {
        let power = |db: f64| 10f64.powf(db / 10.0);
        let total: f64 = shapes
            .iter()
            .filter_map(|(id, shape)| {
                let deck = rig.deck_of(id)?;
                let at = deck.position();
                let inner = deck.inner.lock().unwrap();
                if inner.state != DeckState::Playing {
                    return None;
                }
                let bands = (power(inner.bass) + power(inner.eq.0) + power(inner.eq.1)) / 3.0;
                Some(inner.gain * inner.gain * bands * power(shape.level_near(at)?))
            })
            .sum();
        10.0 * total.max(1e-12).log10()
    }

    /// Plays the mix from `a` into `b` through, the loudness heard every tick.
    fn heard_through(rig: &mut Rig, a: Shape, b: Shape) -> Vec<(f64, f64)> {
        let mut heard = Vec::new();
        let mut t = 0.0;
        until_b_plays(rig, 60.0);
        while rig.snap().phase != Phase::Playing || t < 1.0 {
            heard.push((t, heard_db(rig, &[("a", a), ("b", b)])));
            rig.step(TICK);
            t += TICK;
            assert!(t < 60.0, "the mix ends");
        }
        heard
    }

    /// The biggest rise over any two seconds, and the lowest level, of the
    /// loudness over the last second (as a meter shows it).
    fn rise_and_dip(heard: &[(f64, f64)]) -> (f64, f64) {
        let heard: Vec<(f64, f64)> = heard
            .iter()
            .map(|(t, _)| {
                let last: Vec<f64> = heard.iter().filter(|(u, _)| *u > t - 1.0 && *u <= *t).map(|(_, db)| 10f64.powf(db / 10.0)).collect();
                (*t, 10.0 * (last.iter().sum::<f64>() / last.len() as f64).log10())
            })
            .collect();
        let rise = heard
            .iter()
            .map(|(t, db)| heard.iter().filter(|(u, _)| *u >= *t && *u <= t + 2.0).map(|(_, other)| other - db).fold(0.0, f64::max))
            .fold(0.0, f64::max);
        (rise, heard.iter().map(|(_, db)| *db).fold(f64::INFINITY, f64::min))
    }

    #[test]
    fn smooth_a_quiet_intro_does_not_leave_a_hole_the_outgoing_track_waits_for_the_drop() {
        // a's outro from 160.5 at -6 dB; b whispers (-22 dB) until its drop.
        let drop = 0.3 + 12.0 * 4.0 * 60.0 / 124.0;
        let a = Shape { exit: Some(160.5), levels: levels_from(0.5, 2.0, 160.5, 0.0, -6.0), ..shape(120.0, 0.5, 0.3) };
        let b = Shape { drop: Some(drop), levels: levels_from(0.3, 240.0 / 124.0, drop, -22.0, 0.0), ..shape(124.0, 0.3, 0.3) };
        let mut rig = smooth_rig_of(a, b, 130.0);
        let heard = heard_through(&mut rig, a, b);
        let (rise, dip) = rise_and_dip(&heard);
        // From a's outro (-6) to b's drop (0): never far under, and no
        // jump but the drop itself.
        assert!(dip > -6.0 - LEVEL_DIP - 1.5, "a hole: down to {dip:.1} dB");
        assert!(rise < 6.0 + 3.0, "a jump of {rise:.1} dB in two seconds");
    }

    #[test]
    fn smooth_an_intro_that_starts_loud_is_held_down_under_a_quiet_outro() {
        // a's outro at -12 dB; b in full (0 dB) from its first bar.
        let drop = 0.3 + 12.0 * 4.0 * 60.0 / 124.0;
        let a = Shape { exit: Some(160.5), levels: levels_from(0.5, 2.0, 160.5, 0.0, -12.0), ..shape(120.0, 0.5, 0.3) };
        let b = Shape { drop: Some(drop), levels: levels_from(0.3, 240.0 / 124.0, 0.0, 0.0, 0.0), ..shape(124.0, 0.3, 0.3) };
        let mut rig = smooth_rig_of(a, b, 130.0);
        let heard = heard_through(&mut rig, a, b);
        let (rise, _) = rise_and_dip(&heard);
        assert!(rise < 7.0, "a jump of {rise:.1} dB in two seconds");
    }

    #[test]
    fn without_bar_levels_a_blend_follows_its_curves() {
        let (mut rig, _) = smooth_rig(160.5, 130.0);
        until_b_plays(&mut rig, 60.0);
        rig.run_until(4.0, |s| s.mix > 0.6);
        let x = rig.snap().mix;
        let a = rig.deck_of("a").unwrap().inner.lock().unwrap().gain;
        assert!(close(a, blend_out(x).0, 0.03), "a at {a}, the curve {}", blend_out(x).0);
    }

    #[test]
    fn no_mix_by_bars_starts_before_seventy_percent_of_the_track() {
        // An "outro" at 60 %: a breakdown with more to come. Smooth or
        // punchy, a goes on to its last phrase and leaves filtered.
        for energy in Energy::ALL {
            let (mut rig, _) = smooth_rig(120.5, 110.0);
            rig.cmd(Command::SetEnergy(energy));
            let at = until_b_plays(&mut rig, 90.0);
            assert!(close(at, 174.5, 0.03), "{energy:?}: started at {at}");
            assert!(filtered_until(&mut rig, 192.4), "{energy:?}: no outro: filtered out");
        }
        // Punchy, an exit at 72 %: eight bars before it would start at 64 %.
        let (mut rig, _) = smooth_rig(144.5, 110.0);
        rig.cmd(Command::SetEnergy(Energy::Punchy));
        let at = until_b_plays(&mut rig, 90.0);
        assert!(at >= 140.0, "started at {at}");
    }

    #[test]
    fn a_drop_late_in_the_next_track_is_not_reached_it_comes_in_from_its_intro() {
        let mut rig = phrase_rig(0.3);
        rig.cmd(Command::SetStartOnBeat(true));
        // b drops forty bars in (77.7 s of 200): eight bars before that is
        // past its first 30 %.
        let drop = 0.3 + 40.0 * 4.0 * 60.0 / 124.0;
        rig.script().shapes.insert("b".to_owned(), Shape { drop: Some(drop), ..shape(124.0, 0.3, 0.3) });
        rig.warm_and_seek(150.0);
        rig.run(2.0);
        assert!(close(rig.position_of("b"), 0.3, 1e-6), "b held at its first bar: {}", rig.position_of("b"));
    }

    #[test]
    fn smooth_tempos_that_cannot_meet_echo_out_and_never_swap_drops() {
        // (The build and the drop a punchy mix swaps on.)
        let (mut rig, drop) = swap_rig();
        rig.cmd(Command::SetEnergy(Energy::Smooth));
        rig.warm_and_seek(130.0);
        let started = until_b_plays(&mut rig, 80.0);
        assert!(started > 190.0, "at the end: {started}");
        assert!(rig.position_of("b") < drop - 5.0, "over its intro, not on its drop");
        assert!(echoed_out(&mut rig));
    }

    // ---- Two voices ----

    /// a (bars of 2 s from 0.5) falls into its outro at 160.5 and is sung in
    /// `a_sung` (seconds); b drops `drop_bars` bars in and is sung in
    /// `b_sung` (bars of its own). Fades as set to `fade_bars`; a is then
    /// sought to `from`. Also gives b's drop.
    fn voices_rig(a_sung: &[(f64, f64)], b_sung: &[(f64, f64)], fade_bars: Option<u32>, drop_bars: f64, from: f64) -> (Rig, f64) {
        use super::super::api::Sung;
        let mut rig = phrase_rig(0.3);
        rig.cmd(Command::SetEnergy(Energy::Punchy));
        rig.cmd(Command::SetStartOnBeat(true));
        if let Some(bars) = fade_bars {
            rig.cmd(Command::SetFadeBars(bars));
        }
        let bar_in: f64 = 4.0 * 60.0 / 124.0;
        let drop = 0.3 + drop_bars * bar_in;
        let b_sung: Vec<(f64, f64)> = b_sung.iter().map(|(from, to)| (0.3 + from * bar_in, 0.3 + to * bar_in)).collect();
        {
            let mut script = rig.script();
            script.shapes.insert("a".to_owned(), Shape { exit: Some(160.5), sung: Sung::of(a_sung, 0.5, 2.0), ..shape(120.0, 0.5, 0.3) });
            script.shapes.insert("b".to_owned(), Shape { drop: Some(drop), sung: Sung::of(&b_sung, 0.3, bar_in), ..shape(124.0, 0.3, 0.3) });
        }
        rig.warm_and_seek(from);
        (rig, drop)
    }

    /// Runs until a is at `at`; the mids of a and of b then (dB).
    fn mids_at(rig: &mut Rig, at: f64) -> (f64, f64) {
        while rig.position_of("a") < at {
            rig.step(TICK);
        }
        let mid = |id: &str| rig.deck_of(id).unwrap().inner.lock().unwrap().eq.0;
        (mid("a"), mid("b"))
    }

    #[test]
    fn one_voice_over_the_other_tracks_instrumental_is_blended_as_ever() {
        // a sings into its outro, b not at all; then b sings and a does not.
        for (a_sung, b_sung) in [(vec![(100.5, 170.5)], vec![]), (vec![], vec![(0.0, 40.0)])] {
            let (mut rig, drop) = voices_rig(&a_sung, &b_sung, None, 12.0, 130.0);
            let at = until_b_plays(&mut rig, 60.0);
            assert!(close(at, 142.5, 0.03), "eight bars before the fall, and a bar unheard: {at}");
            // A quarter into the fade, a's mids are all there.
            let (a_mid, b_mid) = mids_at(&mut rig, 148.5);
            assert_eq!(a_mid, 0.0);
            assert!(close(b_mid, -10.0, 0.5), "{b_mid}");
            while rig.position_of("a") < 160.4 {
                rig.step(TICK);
            }
            let b_then = rig.position_of("b") + (160.5 - rig.position_of("a")) * 120.0 / 124.0;
            assert!(close(b_then, drop, 0.03), "b at its drop as a falls: {b_then}");
        }
    }

    #[test]
    fn a_blend_is_halved_when_that_keeps_two_voices_apart() {
        // a sings until 152.5, b in the first four of the eight bars before
        // its drop: over eight bars both would sing from 144.5.
        let (mut rig, drop) = voices_rig(&[(100.5, 152.5)], &[(4.0, 8.0)], None, 12.0, 130.0);
        let at = until_b_plays(&mut rig, 60.0);
        assert!(close(at, 150.5, 0.03), "four bars before the fall, and a bar unheard: {at}");
        // b came in past its own sung bars, four bars before its drop.
        let b_from = rig.position_of("b") + (152.5 - rig.position_of("a")) * 120.0 / 124.0;
        assert!(close(b_from, drop - 4.0 * 240.0 / 124.0, 0.03), "{b_from}");
        // No voice is in the way: a's mids stay until the half of the fade.
        assert_eq!(mids_at(&mut rig, 154.5).0, 0.0);
        while rig.position_of("a") < 160.4 {
            rig.step(TICK);
        }
        let b_then = rig.position_of("b") + (160.5 - rig.position_of("a")) * 120.0 / 124.0;
        assert!(close(b_then, drop, 0.03), "b's drop still lands as a falls: {b_then}");
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Playing), "the fade over there");

        // Sixteen bars set, b dropping twenty bars in: a sings until 144.5,
        // b in the first four bars of its sixteen. Sixteen bars ending on the
        // fall would start at 128.5, before 70 % of a: never mind the voices,
        // the blend goes on to a's last phrase (192.5), where no one sings,
        // filtered out.
        let (mut rig, _) = voices_rig(&[(100.5, 144.5)], &[(4.0, 8.0)], Some(16), 20.0, 100.0);
        let at = until_b_plays(&mut rig, 90.0);
        assert!(close(at, 158.5, 0.03), "sixteen bars before the last phrase, and a bar unheard: {at}");
    }

    #[test]
    fn two_voices_no_length_keeps_apart_cost_the_outgoing_track_its_mids_early() {
        // Both sing all the way: the blend is the one planned.
        let (mut rig, drop) = voices_rig(&[(100.5, 170.5)], &[(0.0, 40.0)], None, 12.0, 130.0);
        let at = until_b_plays(&mut rig, 60.0);
        assert!(close(at, 142.5, 0.03), "eight bars before the fall, and a bar unheard: {at}");
        // Halfway to a quarter of the fade a's mids are on their way down;
        // at the quarter they are out, as b's start to come up.
        let (a_mid, _) = mids_at(&mut rig, 146.5);
        assert!(close(a_mid, VOCAL_MIDS / 2.0, 1.0), "{a_mid}");
        let (a_mid, b_mid) = mids_at(&mut rig, 148.6);
        assert!(close(a_mid, VOCAL_MIDS, 0.5), "{a_mid}");
        assert!(close(b_mid, -10.0, 0.5), "{b_mid}");
        assert!(close(mids_at(&mut rig, 158.0).0, VOCAL_MIDS, 0.5), "and stay out");
        while rig.position_of("a") < 160.4 {
            rig.step(TICK);
        }
        let b_then = rig.position_of("b") + (160.5 - rig.position_of("a")) * 120.0 / 124.0;
        assert!(close(b_then, drop, 0.03), "b at its drop as a falls: {b_then}");
        // The next mix starts with its mids where they belong.
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.deck_of("b").unwrap().inner.lock().unwrap().eq, (0.0, 0.0));
    }

    #[test]
    fn two_voices_meet_only_in_a_bar_both_sing_in() {
        use super::super::api::Sung;
        let out = Shape { sung: Sung::of(&[(100.5, 108.5)], 0.5, 2.0), ..shape(120.0, 0.5, 0.3) };
        let inn = Shape { sung: Sung::of(&[(8.5, 12.5)], 0.5, 2.0), ..shape(120.0, 0.5, 0.3) };
        assert!(out.sung_at(100.6) && out.sung_at(108.4) && !out.sung_at(108.6) && !out.sung_at(99.0) && !out.sung_at(0.0));
        // Bar for bar: the outgoing track from 100.5, the incoming from 0.5.
        assert!(!both_sing(&out, 100.5, &inn, 0.5, None, 4.0), "the incoming voice starts as the outgoing one ends");
        assert!(both_sing(&out, 100.5, &inn, 2.5, None, 4.0));
        assert!(!both_sing(&out, 100.5, &inn, 0.5, None, 8.0) && both_sing(&out, 94.5, &inn, 0.5, None, 8.0));
        // Four bars played twice from 8.5: its sung bars come twice.
        assert!(both_sing(&out, 96.5, &inn, 8.5, Some(8.0), 8.0));
        assert!(!both_sing(&out, 108.5, &inn, 8.5, Some(8.0), 8.0));
        assert!(!both_sing(&shape(120.0, 0.5, 0.3), 100.5, &inn, 8.5, None, 8.0), "a track that was not listened to");
    }

    #[test]
    fn a_track_full_to_its_end_is_filtered_out() {
        let mut rig = phrase_rig(0.3);
        rig.warm_and_seek(150.0);
        until_b_plays(&mut rig, 60.0);
        rig.run(3.0);
        assert_eq!(rig.deck_of("a").unwrap().inner.lock().unwrap().filter, None, "not in the first half");
        rig.run(4.0);
        let hz = rig.deck_of("a").unwrap().inner.lock().unwrap().filter.expect("filtered in the second half");
        assert!(hz > FILTER_FROM && hz < FILTER_TO, "{hz} Hz");
        assert!(rig.run_until(3.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.deck_of("b").unwrap().inner.lock().unwrap().filter, None, "the new track is never filtered");
    }

    #[test]
    fn the_bass_lines_swap_halfway_through_the_fade() {
        let mut rig = phrase_rig(0.3);
        rig.warm_and_seek(150.0);
        until_b_plays(&mut rig, 60.0);
        rig.step(TICK);
        assert_eq!(rig.bass_of("b"), BASS_CUT, "b comes in without its bass");
        assert_eq!(rig.bass_of("a"), 0.0);
        rig.run(6.2);
        assert_eq!(rig.bass_of("b"), 0.0, "swapped halfway, after a bar unheard and 2 of the 4 bars");
        assert_eq!(rig.bass_of("a"), BASS_CUT);
        assert!(rig.run_until(10.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.bass_of("b"), 0.0);
    }

    #[test]
    fn an_unsteady_track_is_mixed_as_before() {
        let mut rig = phrase_rig(0.05);
        rig.warm_and_seek(150.0);
        let at = until_b_plays(&mut rig, 60.0);
        // The 6 s setting, at the end: not on a bar plan.
        assert!(at > 193.0, "started at {at}");
        assert_eq!(rig.position_of("b"), rig.position_of("b"));
    }

    #[test]
    fn a_called_off_mix_gives_the_bass_back() {
        let mut rig = phrase_rig(0.3);
        rig.warm_and_seek(150.0);
        until_b_plays(&mut rig, 60.0);
        rig.run(6.5);
        assert_eq!(rig.bass_of("a"), BASS_CUT);
        rig.cmd(Command::Seek(100.0));
        rig.run(1.0);
        assert_eq!(rig.bass_of("a"), 0.0, "a plays on with its bass");
    }

    #[test]
    fn a_matched_fade_starts_on_the_beat_at_the_outgoing_tempo() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.warm_and_seek(170.0);
        assert!(rig.run_until(26.0, |s| s.phase == Phase::Mixing), "no fade");
        let (outgoing, incoming) = (grid(120.0, 0.0), grid(124.0, 0.1));
        let matched = beats::match_tempo(120.0, 1.0, 124.0, beats::MAX_STRETCH).unwrap();
        assert!(close(rig.rate_of("b"), 120.0 / 124.0, 1e-6));
        // The beats land together, to within a tick.
        let error = matched.error(
            &outgoing,
            rig.position_of("a"),
            &incoming,
            rig.position_of("b"),
        );
        assert!(error.abs() < 0.03, "{:.1} ms apart", error * 1000.0);
        let beat = rig.snap().beat;
        assert!(beat.matched);
        assert_eq!(beat.bpm_out, Some(120.0));
        assert_eq!(beat.bpm_in, Some(124.0));
        assert!(close(beat.stretch_percent.unwrap(), -3.2258, 0.01));
        rig.run(1.0);
        assert!(rig.snap().beat.error_ms.unwrap().abs() < 30.0);
        // It asked ahead of the fade, for the stretch before it.
        let asks = rig.script().grid_asks.clone();
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].0, uri("a"));
        assert!(close(asks[0].1, 182.0, 0.01), "from {}", asks[0].1);
        assert_eq!(asks[0].2, GRID_WINDOW);
    }

    #[test]
    fn the_incoming_track_is_held_less_than_a_beat() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.warm_and_seek(170.0);
        assert!(
            rig.run_until(26.0, |s| s.incoming.is_some()),
            "no transition"
        );
        let asked = *rig.clock.lock().unwrap();
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused), "held");
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Mixing));
        let held = *rig.clock.lock().unwrap() - asked;
        assert!(held <= 0.5 + 2.0 * TICK, "held {held} s");
    }

    #[test]
    fn the_rate_eases_back_to_one_after_the_fade() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.warm_and_seek(170.0);
        assert!(rig.run_until(26.0, |s| s.phase == Phase::Mixing));
        assert!(rig.run_until(7.0, |s| s.phase == Phase::Playing));
        let start = rig.rate_of("b");
        assert!(start < 0.98);
        // (3.2 % slow: over eight of its bars, 15.6 s.)
        rig.run(8.0);
        let middle = rig.rate_of("b");
        assert!(middle > start && middle < 1.0, "{start} then {middle}");
        rig.run(8.0);
        assert_eq!(rig.rate_of("b"), 1.0);
        assert!(rig.snap().beat.matched, "still shows how it was matched");
    }

    #[test]
    fn the_fade_stays_matched_through_a_pause() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.warm_and_seek(170.0);
        assert!(rig.run_until(26.0, |s| s.incoming.is_some()));
        rig.cmd(Command::Pause);
        rig.run(2.0);
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        assert_eq!(rig.snap().mix, 0.0);
        rig.cmd(Command::Play);
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Mixing));
        assert!(rig.snap().beat.matched);
        let matched = beats::match_tempo(120.0, 1.0, 124.0, beats::MAX_STRETCH).unwrap();
        let error = matched.error(
            &grid(120.0, 0.0),
            rig.position_of("a"),
            &grid(124.0, 0.1),
            rig.position_of("b"),
        );
        assert!(error.abs() < 0.03, "{:.1} ms apart", error * 1000.0);
    }

    #[test]
    fn a_late_tick_while_held_waits_for_the_next_beat() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.warm_and_seek(170.0);
        assert!(rig.run_until(26.0, |s| s.incoming.is_some()));
        rig.step(TICK);
        let Some(Stage::Held { due, .. }) = rig.engine.mix.as_ref().map(|mix| mix.stage) else {
            panic!("not held");
        };
        // The thread wakes up 100 ms after the beat.
        let late = due + 0.1 - *rig.clock.lock().unwrap();
        rig.step(late);
        assert!(
            matches!(
                rig.engine.mix.as_ref().unwrap().stage,
                Stage::Held { reheld: 1, .. }
            ),
            "held for the next beat"
        );
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Mixing));
        let matched = beats::match_tempo(120.0, 1.0, 124.0, beats::MAX_STRETCH).unwrap();
        let error = matched.error(
            &grid(120.0, 0.0),
            rig.position_of("a"),
            &grid(124.0, 0.1),
            rig.position_of("b"),
        );
        assert!(error.abs() < 0.03, "{:.1} ms apart", error * 1000.0);
    }

    #[test]
    fn the_snapshot_is_complete_during_a_matched_mix() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.cmd(Command::SetMaster(0.8));
        rig.warm_and_seek(170.0);
        assert!(rig.run_until(26.0, |s| s.phase == Phase::Mixing));
        rig.run(3.0);
        let snap = rig.snap();
        assert_eq!(snap.phase, Phase::Mixing);
        assert_eq!(snap.current.as_ref().unwrap().id, "a");
        assert_eq!(snap.current.as_ref().unwrap().artist, "Artist a");
        assert_eq!(snap.current.as_ref().unwrap().duration, Some(200.0));
        assert_eq!(snap.incoming.as_ref().unwrap().id, "b");
        assert_eq!(rig.queue(), ["c"]);
        assert!(snap.position > 194.0);
        assert_eq!(snap.duration, Some(200.0));
        assert!(snap.mix > 0.4 && snap.mix < 0.6);
        assert_eq!(snap.master, 0.8);
        assert_eq!(snap.crossfade, 6.0);
        assert!(snap.match_beats);
        assert!(!snap.start_on_beat);
        assert!(snap.beat.matched);
        assert!(snap.beat.bpm_out.is_some() && snap.beat.bpm_in.is_some());
        assert!(snap.beat.stretch_percent.is_some() && snap.beat.error_ms.is_some());
        assert!(snap.can_go_back, "the session moved on when the fade began");
        assert_eq!(snap.error, None);
    }

    #[test]
    fn beats_that_drift_are_nudged_with_a_measured_dose() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.cmd(Command::SetCrossfade(12.0));
        rig.warm_and_seek(165.0);
        assert!(rig.run_until(26.0, |s| s.phase == Phase::Mixing));
        let matched_rate = rig.rate_of("b");
        until_b_plays(&mut rig, 5.0);
        rig.run(1.0);
        // Heard: put right gently, after three readings.
        rig.deck_of("b").unwrap().inner.lock().unwrap().position += 0.03;
        rig.run(0.06);
        assert_eq!(rig.rate_of("b"), matched_rate);
        assert!(rig.snap().beat.error_ms.unwrap().abs() > 20.0, "but shown");
        rig.run(0.2);
        // 30 ms early: 1 % slower (the most) for 3 s.
        assert!(
            close(rig.rate_of("b"), matched_rate * 0.99, 1e-6),
            "rate {}",
            rig.rate_of("b")
        );
        rig.run(3.1);
        assert!(close(rig.rate_of("b"), matched_rate, 1e-6), "back");
        let error = rig.snap().beat.error_ms.unwrap();
        assert!(error.abs() > 0.0);
        rig.run(1.5);
        let error = rig.snap().beat.error_ms.unwrap();
        assert!(error.abs() < NUDGE_FROM * 1000.0 + 2.0, "{error} ms apart");
    }

    #[test]
    fn no_incoming_beats_is_a_plain_crossfade() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.script().beats.clear();
        rig.run_into_fade();
        assert_eq!(rig.rate_of("b"), 1.0);
        assert!(!rig.snap().beat.matched);
    }

    #[test]
    fn a_vague_incoming_grid_is_a_plain_crossfade() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        let vague = BeatGrid {
            confidence: 0.05,
            ..grid(124.0, 0.1)
        };
        rig.script()
            .beats
            .insert("b".to_owned(), TrackBeats::new(Some(vague), 45.0));
        rig.run_into_fade();
        assert_eq!(rig.rate_of("b"), 1.0);
        assert!(!rig.snap().beat.matched);
    }

    #[test]
    fn no_outgoing_grid_is_a_plain_crossfade() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.script().grid = None;
        rig.run_into_fade();
        assert_eq!(rig.rate_of("b"), 1.0);
        assert!(!rig.snap().beat.matched);
    }

    #[test]
    fn keys_set_how_long_two_tracks_overlap() {
        let (a_minor, e_minor, f_sharp_major) = (Key::new(9, true), Key::new(4, true), Key::new(6, false));
        assert_eq!(a_minor.camelot(), (8, 'A'));
        assert_eq!(e_minor.camelot(), (9, 'A'));
        assert_eq!(Key::new(0, false).camelot(), (8, 'B'));
        let sure = |key: Key| Some((key, 0.1));
        assert_eq!(key_bars(16.0, sure(a_minor), sure(e_minor)), 16.0, "a step round the wheel");
        assert_eq!(key_bars(16.0, sure(a_minor), sure(Key::new(0, false))), 16.0, "relative");
        assert_eq!(key_bars(16.0, sure(a_minor), sure(f_sharp_major)), 8.0, "a clash: eight, the mids kept apart");
        assert!(keys_clash(sure(a_minor), sure(f_sharp_major)) && !keys_clash(sure(a_minor), sure(e_minor)));
        assert_eq!(key_bars(16.0, sure(a_minor), Some((f_sharp_major, 0.005))), 16.0, "unsure: as set");
        assert_eq!(key_bars(16.0, sure(a_minor), sure(Key::new(11, true))), 8.0, "two steps up (an energy lift)");
    }

    #[test]
    fn tracks_are_played_at_one_loudness() {
        let mut rig = phrase_rig(0.3);
        {
            let mut script = rig.script();
            // a is 6 LU over the norm, b 2 under (left as it is).
            script.shapes.insert("a".to_owned(), Shape { loudness: Some(-3.0), ..shape(120.0, 0.5, 0.3) });
            script.shapes.insert("b".to_owned(), Shape { loudness: Some(-11.0), ..shape(124.0, 0.3, 0.3) });
        }
        rig.run(3.5);
        let master = rig.snap().master;
        // (Found while a plays: it glides down, 3 dB a second.)
        rig.run(3.0);
        assert!(close(rig.gain_of("a"), master * 10f64.powf(-6.0 / 20.0), 1e-3), "a down 6 dB: {}", rig.gain_of("a"));
        rig.warm_and_seek(150.0);
        assert!(rig.run_until(60.0, |s| s.phase == Phase::Playing && s.current.as_ref().is_some_and(|t| t.id == "b")));
        rig.run(1.0);
        assert!(close(rig.gain_of("b"), master, 1e-3), "b as it is: {}", rig.gain_of("b"));
    }

    #[test]
    fn a_loudness_is_measured_as_ebu_r128_has_it() {
        // A 997 Hz tone at -23 dBFS (peak) in both channels is -23 LUFS.
        let rate = 11_025u32;
        let peak = 10f64.powf(-23.0 / 20.0);
        let tone: Vec<f32> = (0..rate as usize * 20).map(|i| (peak * (std::f64::consts::TAU * 997.0 * i as f64 / f64::from(rate)).sin()) as f32).collect();
        let found = crate::structure::loudness(&tone, rate).unwrap();
        assert!((found + 23.0).abs() < 0.3, "{found} LUFS");
        // Quieter by 10 dB, 10 LU less; silence has none.
        let quiet: Vec<f32> = tone.iter().map(|x| x * 10f32.powf(-0.5)).collect();
        assert!((crate::structure::loudness(&quiet, rate).unwrap() - found + 10.0).abs() < 0.05);
        assert_eq!(crate::structure::loudness(&vec![0.0; rate as usize * 5], rate), None);
    }

    #[test]
    fn tempos_too_far_apart_echo_the_outgoing_track_out() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.script().shapes.insert("a".to_owned(), shape(120.0, 0.5, 0.3));
        rig.script().beats.insert("b".to_owned(), TrackBeats::new(Some(grid(150.0, 0.1)), 45.0));
        rig.run_into_fade();
        let echo = |rig: &Rig| rig.deck_of("a").unwrap().inner.lock().unwrap().echo;
        assert!(step_until(&mut rig, 2.0, |rig| echo(rig) == (1.0, 1.0)), "a beat into the echo");
        // (b's grid is known but not its analysis: the echo is on a's beat.)
        assert_eq!(rig.deck_of("a").unwrap().inner.lock().unwrap().echo_beat, Some(0.5));
        let master = rig.snap().master;
        assert!(step_until(&mut rig, 0.6, |rig| echo(rig) == (0.0, 0.0)), "then only the echo");
        assert!(close(rig.gain_of("a"), master, 1e-9), "whose level stays");
        assert!(rig.gain_of("b") >= ECHO_IN_FROM * master - 1e-9, "b in at once");
        // Eight beats of echo (4 s), and b plays on its own.
        assert!(rig.run_until(4.2, |s| s.phase == Phase::Playing));
        assert_eq!(rig.deck_of("b").unwrap().inner.lock().unwrap().echo, (0.0, 1.0));
    }

    #[test]
    fn tempos_too_far_apart_are_a_plain_crossfade() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.script().beats.insert(
            "b".to_owned(),
            TrackBeats::new(Some(grid(150.0, 0.1)), 45.0),
        );
        rig.run_into_fade();
        assert_eq!(rig.rate_of("b"), 1.0);
        let beat = rig.snap().beat;
        assert!(!beat.matched);
        assert_eq!(beat.stretch_percent, None);
    }

    #[test]
    fn half_time_tracks_are_matched_at_the_double() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.script()
            .beats
            .insert("b".to_owned(), TrackBeats::new(Some(grid(62.0, 0.1)), 45.0));
        rig.warm_and_seek(170.0);
        assert!(rig.run_until(26.0, |s| s.phase == Phase::Mixing));
        assert!(rig.snap().beat.matched);
        assert!(close(rig.rate_of("b"), 120.0 / 124.0, 1e-6));
    }

    #[test]
    fn beats_that_do_not_arrive_never_delay_the_music_for_long() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.script().hold_grid = true;
        rig.warm_and_seek(193.0);
        assert!(
            rig.run_until(2.0, |s| s.incoming.is_some()),
            "no transition"
        );
        let asked = *rig.clock.lock().unwrap();
        assert!(rig.run_until(2.0, |s| s.phase == Phase::Mixing));
        let waited = *rig.clock.lock().unwrap() - asked;
        assert!(waited <= BEATS_WAIT + 2.0 * TICK, "waited {waited} s");
        assert_eq!(rig.rate_of("b"), 1.0);
        assert!(!rig.snap().beat.matched);
    }

    #[test]
    fn an_analysis_that_is_not_done_never_delays_the_music_for_long() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.script().hold_beats = true;
        rig.warm_and_seek(193.0);
        assert!(rig.run_until(2.0, |s| s.incoming.is_some()));
        let asked = *rig.clock.lock().unwrap();
        assert!(rig.run_until(2.0, |s| s.phase == Phase::Mixing));
        assert!(*rig.clock.lock().unwrap() - asked <= BEATS_WAIT + 2.0 * TICK);
        assert!(!rig.snap().beat.matched);
    }

    #[test]
    fn next_by_hand_is_matched_when_the_beats_arrive_in_time() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.run(10.0);
        rig.cmd(Command::Next);
        assert!(rig.run_until(1.5, |s| s.phase == Phase::Mixing));
        assert!(rig.snap().beat.matched);
        let asks = rig.script().grid_asks.clone();
        assert_eq!(asks.len(), 1);
        assert!(close(asks[0].1, 0.0, 0.5), "from what it just played");
    }

    #[test]
    fn switching_match_beats_off_while_held_plays_at_once() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.warm_and_seek(170.0);
        assert!(rig.run_until(26.0, |s| s.incoming.is_some()));
        rig.cmd(Command::SetMatchBeats(false));
        rig.step(TICK);
        assert_eq!(rig.snap().phase, Phase::Mixing);
        assert_eq!(rig.rate_of("b"), 1.0);
        assert!(!rig.snap().beat.matched);
    }

    #[test]
    fn next_during_a_held_mix_plays_the_held_track_at_its_tempo() {
        let mut rig = matched_rig(&["a", "b", "c", "d"]);
        rig.warm_and_seek(170.0);
        assert!(rig.run_until(26.0, |s| s.incoming.is_some()));
        rig.cmd(Command::Next);
        assert_eq!(rig.current().as_deref(), Some("b"));
        assert_eq!(rig.state_of("b"), Some(DeckState::Playing));
        assert_eq!(rig.rate_of("b"), 1.0);
    }

    #[test]
    fn a_seek_during_a_matched_fade_takes_the_rate_off_the_warm_track() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.warm_and_seek(170.0);
        assert!(rig.run_until(26.0, |s| s.phase == Phase::Mixing));
        rig.run(1.0);
        rig.cmd(Command::Seek(20.0));
        rig.run(0.3);
        assert_eq!(rig.snap().phase, Phase::Playing);
        assert_eq!(rig.rate_of("b"), 1.0);
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
    }

    #[test]
    fn beats_off_asks_for_nothing() {
        let mut rig = Rig::begin(tracks(&["a", "b", "c"]));
        rig.run_into_fade();
        assert!(rig.script().beat_asks.is_empty());
        assert!(rig.script().grid_asks.is_empty());
        assert_eq!(rig.snap().beat, BeatView::default());
    }

    // ---- Start on the Beat ----

    fn with_entry(at: f64) -> TrackBeats {
        TrackBeats::new(Some(grid(124.0, 0.1)), 45.0).with_entry(Entry {
            start: at,
            grid: Some(grid(124.0, at)),
            found: EntryFound::Later { beats_in: Some(32) },
        })
    }

    #[test]
    fn a_warm_track_waits_at_its_entry_and_starts_there() {
        let mut rig = Rig::new();
        rig.cmd(Command::SetStartOnBeat(true));
        rig.script().beats.insert("b".to_owned(), with_entry(24.5));
        rig.play_session(tracks(&["a", "b", "c"]), 0);
        assert!(rig.position_of("a") < 0.3, "the first starts at 0");
        rig.run(3.7);
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        assert_eq!(rig.position_of("b"), 24.5);
        assert_eq!(rig.script().beat_asks, [("b".to_owned(), true)]);
        rig.cmd(Command::Seek(193.5));
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Mixing));
        assert!(close(rig.position_of("b"), 24.5, 0.1));
        assert!(rig.run_until(7.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.current().as_deref(), Some("b"));
        assert!(rig.snap().position > 29.0);
    }

    #[test]
    fn a_cut_starts_at_the_entry_too() {
        let mut rig = Rig::new();
        rig.cmd(Command::SetStartOnBeat(true));
        rig.cmd(Command::SetCrossfade(0.0));
        rig.script().beats.insert("b".to_owned(), with_entry(10.0));
        rig.play_session(tracks(&["a", "b"]), 0);
        rig.run(3.7);
        rig.cmd(Command::Seek(199.8));
        assert!(rig.run_until(0.5, |s| s.current.as_ref().unwrap().id == "b"));
        rig.run(0.1);
        assert!(close(rig.position_of("b"), 10.0, 0.2));
    }

    #[test]
    fn a_track_without_a_known_entry_starts_at_its_start() {
        let mut rig = Rig::new();
        rig.cmd(Command::SetStartOnBeat(true));
        rig.script().hold_beats = true;
        rig.play_session(tracks(&["a", "b", "c"]), 0);
        rig.run(3.7);
        // The fade does not wait for the analysis.
        rig.cmd(Command::Seek(193.5));
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Mixing));
        assert!(rig.position_of("b") < 1.0);
    }

    #[test]
    fn next_by_hand_waits_only_briefly_for_the_entry() {
        let mut rig = Rig::new();
        rig.cmd(Command::SetStartOnBeat(true));
        rig.script().hold_beats = true;
        rig.play_session(tracks(&["a", "b", "c"]), 0);
        rig.cmd(Command::Next);
        rig.run(0.2);
        assert_ne!(rig.snap().phase, Phase::Mixing);
        assert!(rig.run_until(0.6, |s| s.phase == Phase::Mixing));
        assert!(rig.position_of("b") < 1.0);
    }

    #[test]
    fn switching_start_on_the_beat_moves_the_warm_track() {
        let mut rig = Rig::new();
        rig.script().beats.insert("b".to_owned(), with_entry(24.5));
        rig.play_session(tracks(&["a", "b", "c"]), 0);
        rig.run(3.7);
        assert_eq!(rig.position_of("b"), 0.0);
        rig.cmd(Command::SetStartOnBeat(true));
        rig.run(0.1);
        assert_eq!(rig.position_of("b"), 24.5);
        rig.cmd(Command::SetStartOnBeat(false));
        rig.run(0.1);
        assert_eq!(rig.position_of("b"), 0.0);
    }

    #[test]
    fn a_matched_fade_goes_by_the_beats_of_the_entry() {
        let mut rig = Rig::new();
        rig.cmd(Command::SetMatchBeats(true));
        rig.cmd(Command::SetStartOnBeat(true));
        {
            let mut script = rig.script();
            script.grid = Some(grid(120.0, 0.0));
            script.beats.insert("b".to_owned(), with_entry(24.5));
        }
        rig.play_session(tracks(&["a", "b", "c"]), 0);
        rig.warm_and_seek(170.0);
        assert!(rig.run_until(26.0, |s| s.phase == Phase::Mixing));
        let matched = beats::match_tempo(120.0, 1.0, 124.0, beats::MAX_STRETCH).unwrap();
        let error = matched.error(
            &grid(120.0, 0.0),
            rig.position_of("a"),
            &grid(124.0, 24.5),
            rig.position_of("b"),
        );
        assert!(error.abs() < 0.03, "{:.1} ms apart", error * 1000.0);
    }

    #[test]
    fn previous_counts_its_seconds_from_the_entry() {
        let mut rig = Rig::new();
        rig.cmd(Command::SetStartOnBeat(true));
        rig.script().beats.insert("b".to_owned(), with_entry(30.0));
        rig.play_session(tracks(&["a", "b", "c"]), 0);
        rig.run(3.7);
        rig.cmd(Command::SetCrossfade(1.0));
        rig.cmd(Command::Next);
        assert!(rig.run_until(2.0, |s| s.phase == Phase::Playing
            && s.current.as_ref().is_some_and(|t| t.id == "b")));
        assert!(rig.snap().position > 30.0);
        rig.cmd(Command::Previous);
        assert_eq!(rig.incoming().as_deref(), Some("a"), "not a restart");
    }

    #[test]
    fn the_engine_can_move_to_another_thread() {
        fn is_send<T: Send>(_: &T) {}
        let rig = Rig::new();
        is_send(&rig.engine);
    }

    // ---- The decks view ----

    /// Both decks as the engine has them, and which holds what.
    fn decks(rig: &Rig) -> (DeckView, DeckView) {
        let views = rig.engine.deck_views(*rig.clock.lock().unwrap());
        assert_eq!(views.len(), 2);
        let live = rig.engine.live;
        (views[live].clone(), views[1 - live].clone())
    }

    #[test]
    fn the_decks_show_what_plays_and_what_is_warm() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.cmd(Command::SetMaster(0.5));
        rig.run(1.0);
        let (playing, idle) = decks(&rig);
        assert_eq!(playing.track.as_ref().unwrap().id, "a");
        assert_eq!(playing.role, DeckRole::Live);
        assert_eq!(playing.state, DeckState::Playing);
        assert!(close(playing.position, rig.position_of("a"), 1e-9));
        assert_eq!((playing.rate, playing.gain), (1.0, 0.5));
        assert_eq!(playing.duration, Some(200.0));
        // The first track of a session was never analysed: no grid is made up.
        assert_eq!((playing.grid, playing.grid_from), (None, GridFrom::None));
        assert_eq!(playing.fade, None, "nothing to fade into yet");
        assert_eq!((idle.role, idle.track, idle.sync), (DeckRole::Idle, None, SyncView::None));

        rig.run(3.0);
        let (playing, next) = decks(&rig);
        assert_eq!(next.track.as_ref().unwrap().id, "b");
        assert_eq!(next.role, DeckRole::Next);
        assert!(next.ready);
        assert_eq!(next.state, DeckState::Paused);
        assert_eq!((next.position, next.gain, next.rate), (0.0, 0.0, 1.0));
        assert_eq!((next.grid, next.grid_from), (Some(grid(124.0, 0.1)), GridFrom::Intro));
        // Planned: six seconds from 194 s, onto the first six of the next.
        assert_eq!(playing.fade, Some((194.0, 200.0)));
        assert_eq!(next.fade, Some((0.0, 6.0)));
        // The playing track's beats are read 20 s before the fade.
        assert_eq!(next.sync, SyncView::Pending);
        assert!(!playing.beats_pending);
    }

    #[test]
    fn the_warm_deck_says_ahead_whether_it_will_match() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.warm_and_seek(180.0);
        rig.run(0.2);
        let (playing, next) = decks(&rig);
        assert_eq!((playing.grid, playing.grid_from), (Some(grid(120.0, 0.0)), GridFrom::Tail));
        assert_eq!(
            next.sync,
            SyncView::Matched { rate: 120.0 / 124.0, multiple: 1.0, forecast: true }
        );
        assert_eq!(next.rate, 1.0, "not stretched before the fade");

        // 120 to 96 BPM is 25 % apart, at half or double time more still.
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.script().beats.insert("b".to_owned(), TrackBeats::new(Some(grid(96.0, 0.1)), 45.0));
        rig.warm_and_seek(180.0);
        rig.run(0.2);
        let (_, next) = decks(&rig);
        assert_eq!(next.sync, SyncView::TooFar { stretch: 120.0 / 96.0 - 1.0 });
        // The fade then says the same.
        assert!(rig.run_until(16.0, |s| s.phase == Phase::Mixing));
        let (outgoing, incoming) = decks(&rig);
        assert_eq!(incoming.sync, SyncView::TooFar { stretch: 120.0 / 96.0 - 1.0 });
        assert_eq!((outgoing.rate, incoming.rate), (1.0, 1.0));
        assert_eq!(rig.snap().beat.error_ms, None);
    }

    #[test]
    fn the_decks_of_a_matched_fade_are_what_the_engine_goes_by() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.cmd(Command::SetMaster(0.8));
        rig.warm_and_seek(170.0);
        assert!(rig.run_until(26.0, |s| s.incoming.is_some()));
        // Held for its beat: there, at the matched rate, not yet heard.
        rig.step(TICK);
        let (live, held) = decks(&rig);
        assert_eq!((live.role, held.role), (DeckRole::Live, DeckRole::Incoming));
        assert_eq!(held.state, DeckState::Paused);
        assert!(close(held.rate, 120.0 / 124.0, 1e-9));
        assert_eq!(held.sync, SyncView::Matched { rate: 120.0 / 124.0, multiple: 1.0, forecast: false });

        assert!(rig.run_until(1.0, |s| s.phase == Phase::Mixing));
        rig.run(3.0);
        let (outgoing, incoming) = decks(&rig);
        let snap = rig.snap();
        assert_eq!((outgoing.role, incoming.role), (DeckRole::Outgoing, DeckRole::Incoming));
        assert_eq!(outgoing.track.as_ref().unwrap().id, "a");
        assert_eq!(incoming.track.as_ref().unwrap().id, "b");
        assert_eq!(outgoing.grid, Some(grid(120.0, 0.0)));
        assert_eq!(incoming.grid, Some(grid(124.0, 0.1)));
        assert!(close(outgoing.position, rig.position_of("a"), 1e-9));
        assert!(close(incoming.position, rig.position_of("b"), 1e-9));
        assert!(close(incoming.rate, rig.rate_of("b"), 1e-9));
        // The gains are the ones on the decks: the blend's curves times the master.
        assert!(close(outgoing.gain, blend_out(snap.mix).0 * 0.8, 1e-6));
        assert!(close(incoming.gain, blend_in(snap.mix).0 * 0.8, 1e-6));
        assert!(close(outgoing.gain, rig.gain_of("a"), 1e-9));
        // The fade's ends, in each track's own seconds.
        // (Up to its end: the wait for the beat came off its six seconds.)
        let (from, to) = outgoing.fade.unwrap();
        let fade = to - from;
        assert!((5.4..=6.0).contains(&fade) && close(to, 200.0, 0.05), "{from}..{to}");
        let (from, to) = incoming.fade.unwrap();
        assert!(close(to - from, fade * incoming.rate, 1e-6) && close(from, 0.0, 0.05), "{from}..{to}");
        // The distance shown is the one these positions and grids give.
        let matched = beats::match_tempo(120.0, outgoing.rate, 124.0, beats::MAX_STRETCH).unwrap();
        let error = matched.error(
            &outgoing.grid.unwrap(),
            outgoing.position,
            &incoming.grid.unwrap(),
            incoming.position,
        );
        assert!(close(snap.beat.error_ms.unwrap(), error * 1000.0, 1e-6));

        // Afterwards the decks have swapped, and the next one is warmed.
        assert!(rig.run_until(4.0, |s| s.phase == Phase::Playing));
        rig.run(0.5);
        let (live, next) = decks(&rig);
        assert_eq!(live.track.as_ref().unwrap().id, "b");
        assert_eq!(live.role, DeckRole::Live);
        assert!(live.rate < 1.0, "still stretched, on its way home");
        assert_eq!((live.grid, live.grid_from), (Some(grid(124.0, 0.1)), GridFrom::Intro));
        assert_eq!(next.track.as_ref().unwrap().id, "c");
        assert_eq!(next.role, DeckRole::Next);
    }

    #[test]
    fn a_nudge_shows_in_the_rate_of_its_deck() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.cmd(Command::SetCrossfade(12.0));
        rig.warm_and_seek(165.0);
        assert!(rig.run_until(26.0, |s| s.phase == Phase::Mixing));
        until_b_plays(&mut rig, 5.0);
        rig.run(1.0);
        rig.deck_of("b").unwrap().inner.lock().unwrap().position += 0.03;
        rig.run(0.3);
        let (_, incoming) = decks(&rig);
        assert!(close(incoming.rate, 120.0 / 124.0 * 0.99, 1e-6), "{}", incoming.rate);
        assert!(close(incoming.rate, rig.rate_of("b"), 1e-9));
        rig.run(3.0);
        let (_, incoming) = decks(&rig);
        assert!(close(incoming.rate, 120.0 / 124.0, 1e-9));
    }

    #[test]
    fn a_plain_crossfade_says_why() {
        let why = |change: &dyn Fn(&mut Rig)| {
            let mut rig = matched_rig(&["a", "b", "c"]);
            change(&mut rig);
            rig.run_into_fade();
            decks(&rig).1.sync
        };
        assert_eq!(why(&|rig| rig.script().beats.clear()), SyncView::NoBeatIn);
        assert_eq!(why(&|rig| rig.script().grid = None), SyncView::NoBeatOut);
        assert_eq!(why(&|rig| rig.cmd(Command::SetMatchBeats(false))), SyncView::Off);
        assert_eq!(
            why(&|rig| {
                let vague = BeatGrid { confidence: 0.05, ..grid(124.0, 0.1) };
                rig.script().beats.insert("b".to_owned(), TrackBeats::new(Some(vague), 45.0));
            }),
            SyncView::NoBeatIn
        );
        assert_eq!(
            why(&|rig| {
                rig.script().beats.insert("b".to_owned(), TrackBeats::new(Some(grid(150.0, 0.1)), 45.0));
            }),
            SyncView::TooFar { stretch: 120.0 / 150.0 - 1.0 }
        );

        // Beats that do not come in time.
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.script().hold_grid = true;
        rig.warm_and_seek(193.0);
        assert!(rig.run_until(2.0, |s| s.incoming.is_some()));
        assert_eq!(decks(&rig).1.sync, SyncView::Pending);
        assert!(decks(&rig).0.beats_pending);
        assert!(rig.run_until(2.0, |s| s.phase == Phase::Mixing));
        assert_eq!(decks(&rig).1.sync, SyncView::Late);

        // No overlap at all.
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.cmd(Command::SetCrossfade(0.0));
        rig.run(4.0);
        let (playing, next) = decks(&rig);
        assert_eq!(next.sync, SyncView::Cut);
        assert_eq!((playing.fade, next.fade), (None, None));
    }

    #[test]
    fn the_decks_show_the_entry_a_track_comes_in_at() {
        let mut rig = Rig::new();
        rig.cmd(Command::SetMatchBeats(true));
        rig.cmd(Command::SetStartOnBeat(true));
        rig.script().beats.insert("b".to_owned(), with_entry(24.5));
        rig.play_session(tracks(&["a", "b", "c"]), 0);
        rig.run(4.0);
        let (_, next) = decks(&rig);
        assert_eq!(next.entry.map(|entry| entry.start), Some(24.5));
        assert_eq!((next.start, next.position), (24.5, 24.5));
        assert_eq!(next.grid_from, GridFrom::Entry);
        assert_eq!(next.grid.map(|grid| grid.anchor), Some(24.5));
        assert_eq!(next.fade, Some((24.5, 30.5)));
    }

    #[test]
    fn the_snapshot_holds_the_decks_only_while_they_are_watched() {
        let mut rig = matched_rig(&["a", "b", "c"]);
        rig.run(4.0);
        // (Other tests do not look at this field, so the switch can move
        // under them.)
        api::watch_decks(false);
        assert!(rig.snap().decks.is_empty());
        api::watch_decks(true);
        let snap = rig.snap();
        api::watch_decks(false);
        assert_eq!(snap.decks.len(), 2);
        // In the decks' own order, whichever is heard.
        let live = rig.engine.live;
        assert_eq!(snap.decks[live].track.as_ref().unwrap().id, "a");
        assert_eq!(snap.decks[1 - live].track.as_ref().unwrap().id, "b");
    }

    // ---- The queue put in order ----

    /// A radio of these tracks at these tempos (0: not analysed yet), the
    /// first one playing. (A radio: a playlist that is not shuffled keeps
    /// its own order.)
    fn radio(match_beats: bool, tempos: &[(&str, f64)]) -> Rig {
        let mut rig = Rig::new();
        rig.cmd(Command::SetMatchBeats(match_beats));
        let ids: Vec<&str> = tempos.iter().map(|(id, _)| *id).collect();
        for (id, bpm) in tempos {
            rig.know(id);
            if *bpm > 0.0 {
                rig.script().shapes.insert((*id).to_owned(), shape(*bpm, 0.0, 0.3));
            }
        }
        rig.cmd(Command::Start(seed()));
        let shuffled = DjSeed::Playlist { id: "PLtest".to_owned(), title: None, shuffle: true };
        let options = DjOptions { avoid_repeats: true, refill_below: 0 };
        rig.answer_start(Ok(DjSession::start(shuffled, options, page(tracks(&ids)))));
        rig.run(0.3);
        rig
    }

    #[test]
    fn the_queue_is_put_in_the_order_that_avoids_a_tempo_jump() {
        // As the radio has them, x (140 BPM) comes between tracks at 125.
        let mut rig = radio(true, &[("a", 125.0), ("b", 125.0), ("x", 140.0), ("c", 125.0), ("d", 126.0)]);
        assert_eq!(rig.current().as_deref(), Some("a"));
        assert_eq!(rig.queue(), ["b", "c", "d", "x"]);
        rig.run(3.5);
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused), "the next track is warmed as ever");
        // The order holds when the music moves on.
        rig.cmd(Command::Next);
        assert!(rig.run_until(90.0, |s| s.phase == Phase::Playing && s.current.as_ref().is_some_and(|t| t.id == "b")));
        rig.run(4.0);
        assert_eq!(rig.queue(), ["c", "d", "x"]);
        assert_eq!(rig.state_of("c"), Some(DeckState::Paused));
    }

    #[test]
    fn without_match_beats_the_queue_is_left_as_the_radio_had_it() {
        let mut rig = radio(false, &[("a", 125.0), ("b", 125.0), ("x", 140.0), ("c", 125.0), ("d", 126.0)]);
        rig.run(2.0);
        assert_eq!(rig.queue(), ["b", "x", "c", "d"]);
        // Turned on while it plays: from then on.
        rig.cmd(Command::SetMatchBeats(true));
        rig.run(0.1);
        assert_eq!(rig.queue(), ["b", "c", "d", "x"]);
    }

    #[test]
    fn a_queue_whose_tracks_go_together_or_are_not_known_keeps_its_order() {
        let mut rig = radio(true, &[("a", 125.0), ("b", 125.0), ("c", 125.0), ("d", 125.0), ("e", 125.0)]);
        rig.run(2.0);
        assert_eq!(rig.queue(), ["b", "c", "d", "e"]);
        let mut rig = radio(true, &[("a", 0.0), ("b", 0.0), ("c", 0.0), ("d", 0.0)]);
        rig.run(2.0);
        assert_eq!(rig.queue(), ["b", "c", "d"]);
    }

    #[test]
    fn an_analysis_that_arrives_puts_the_queue_in_order_again() {
        let mut rig = radio(true, &[("a", 125.0), ("b", 125.0), ("x", 0.0), ("c", 125.0), ("d", 125.0)]);
        rig.run(4.0);
        assert_eq!(rig.queue(), ["b", "x", "c", "d"], "nothing moves on a guess");
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        rig.script().shapes.insert("x".to_owned(), shape(140.0, 0.0, 0.3));
        rig.run(1.5);
        assert_eq!(rig.queue(), ["b", "c", "d", "x"]);
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused), "b is still the one that is warm");
        assert_eq!(rig.script().prepared.iter().filter(|id| *id == "b").count(), 1);
    }

    #[test]
    fn the_track_that_is_being_got_ready_stays_next() {
        // x is next, and nothing is known about it until it is on the other deck.
        let mut rig = radio(true, &[("a", 125.0), ("x", 0.0), ("b", 125.0), ("c", 125.0)]);
        rig.run(3.5);
        assert_eq!(rig.state_of("x"), Some(DeckState::Paused));
        rig.script().shapes.insert("x".to_owned(), shape(140.0, 0.0, 0.3));
        rig.run(2.0);
        assert_eq!(rig.queue(), ["x", "b", "c"], "it would be last if it were not loaded");
        assert_eq!(rig.state_of("x"), Some(DeckState::Paused));
        assert_eq!(rig.script().prepared.iter().filter(|id| *id == "x").count(), 1, "never got ready twice");
        // Nor is the track of a mix that runs put back in the queue.
        rig.cmd(Command::Next);
        assert!(rig.run_until(2.0, |s| s.phase == Phase::Mixing));
        assert_eq!(rig.incoming().as_deref(), Some("x"));
        assert_eq!(rig.queue(), ["b", "c"]);
    }

    #[test]
    fn tracks_the_user_placed_stay_there_and_removed_ones_stay_out() {
        let mut rig = radio(true, &[("a", 125.0), ("b", 125.0), ("c", 125.0), ("x", 140.0), ("d", 125.0), ("e", 125.0)]);
        assert_eq!(rig.queue(), ["b", "c", "d", "e", "x"]);
        rig.cmd(Command::PlayNext("x".to_owned()));
        rig.run(2.0);
        assert_eq!(rig.queue(), ["x", "b", "c", "d", "e"], "Play Next is next");
        rig.cmd(Command::Remove("c".to_owned()));
        rig.run(2.0);
        assert_eq!(rig.queue(), ["x", "b", "d", "e"]);
        // A track dragged to a place keeps it.
        rig.cmd(Command::MoveTo("x".to_owned(), 2));
        rig.run(2.0);
        assert_eq!(rig.queue(), ["b", "d", "x", "e"]);
        // And one from outside, asked for next.
        rig.know("y");
        rig.script().shapes.insert("y".to_owned(), shape(100.0, 0.0, 0.3));
        rig.cmd(Command::PlayNextTrack(track("y", 200)));
        rig.run(2.0);
        assert_eq!(rig.queue(), ["y", "b", "d", "x", "e"]);
    }

    #[test]
    fn a_playlist_that_is_not_shuffled_keeps_its_own_order() {
        let mut rig = Rig::new();
        rig.cmd(Command::SetMatchBeats(true));
        for (id, bpm) in [("a", 125.0), ("b", 125.0), ("x", 140.0), ("c", 125.0), ("d", 126.0)] {
            rig.script().shapes.insert(id.to_owned(), shape(bpm, 0.0, 0.3));
        }
        rig.play_session(tracks(&["a", "b", "x", "c", "d"]), 0);
        rig.run(2.0);
        assert_eq!(rig.queue(), ["b", "x", "c", "d"]);
    }

    #[test]
    fn more_tracks_are_got_ready_ahead_while_the_queue_is_put_in_order() {
        let ids = |list: &[&str]| list.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
        let unknown: Vec<(&str, f64)> = names.iter().map(|id| (*id, 0.0)).collect();
        // Their analyses are what the order goes by: six ahead, the next one first.
        let mut rig = radio(true, &unknown);
        assert_eq!(rig.script().coming.last().unwrap(), &(ids(&["a"]), ids(&["b", "c", "d", "e", "f", "g"])));
        // Without "Match Beats" nothing is put in order: two, as ever.
        rig.cmd(Command::SetMatchBeats(false));
        rig.run(0.1);
        assert_eq!(rig.script().coming.last().unwrap(), &(ids(&["a"]), ids(&["b", "c"])));
    }

    // ---- Tempos too far apart for a stretch: the ramp and the drop swap ----

    /// `phrase_rig`, with b at `bpm`.
    fn far_rig(bpm: f64) -> Rig {
        let rig = phrase_rig(0.3);
        {
            let mut script = rig.script();
            script.shapes.insert("b".to_owned(), shape(bpm, 0.3, 0.3));
            script.beats.insert("b".to_owned(), TrackBeats::new(Some(grid(bpm, 0.3)), 45.0));
        }
        rig
    }

    /// Runs until a's first beat goes into its echo, for at most 3 s.
    fn echoed_out(rig: &mut Rig) -> bool {
        for _ in 0..150 {
            if rig.deck_of("a").is_some_and(|deck| deck.inner.lock().unwrap().echo == (1.0, 1.0)) {
                return true;
            }
            rig.step(TICK);
        }
        false
    }

    #[test]
    fn an_echo_out_sends_the_last_beat_of_a_bar_and_repeats_it_on_the_incoming_beats_from_its_bar_one() {
        // a at 120 BPM (bars from 0.5 s), b at 150 (beats of 0.4 s, bars of
        // 1.6 s from 0.3 s): too far apart to blend, so a is echoed out.
        let (mut rig, _) = swap_rig();
        rig.cmd(Command::SetEnergy(Energy::Smooth));
        rig.warm_and_seek(130.0);
        let echo = |rig: &Rig| rig.deck_of("a").map(|deck| deck.inner.lock().unwrap().echo);
        let mut t = 0.0;
        while echo(&rig) != Some((1.0, 1.0)) {
            rig.step(TICK);
            t += TICK;
            assert!(t < 80.0, "never echoed out");
        }
        let (sent_at, sent_from) = (t, rig.position_of("a"));
        let beats = (sent_from - 0.5) / 0.5;
        assert!((beats - beats.round()).abs() < 0.05, "sent from {sent_from}: off a's beats");
        assert_eq!(beats.round().rem_euclid(4.0), 3.0, "sent from {sent_from}: not the last beat of a bar");
        let beat = rig.deck_of("a").unwrap().inner.lock().unwrap().echo_beat;
        assert!(beat.is_some_and(|beat| close(beat, 0.4, 1e-6)), "the echo on b's beat: {beat:?}");
        while echo(&rig) != Some((0.0, 0.0)) {
            rig.step(TICK);
            t += TICK;
        }
        assert!(close(t - sent_at, 0.4, TICK + 0.005), "a beat of b later, a is cut: {}", t - sent_at);
        let b = rig.position_of("b");
        let bars = (b - 0.3) / 1.6;
        assert!((bars - bars.round()).abs() < 0.03, "b on its bar one as a is cut: at {b}");
        let gain = rig.deck_of("b").unwrap().inner.lock().unwrap().gain;
        assert!(gain > 0.5, "b in at once: {gain}");
        assert!(rig.run_until(10.0, |s| s.phase == Phase::Playing), "over after the echo's tail");
    }

    #[test]
    fn an_echo_out_goes_at_the_outgoing_exit_not_where_it_has_faded() {
        // a's exit at 160.5, quiet after it (its outro): the echo goes at the
        // exit, not at the end of the track 40 s on.
        let (mut rig, _) = swap_rig();
        rig.cmd(Command::SetEnergy(Energy::Smooth));
        {
            let mut script = rig.script();
            let a = Shape { exit: Some(160.5), levels: levels_from(0.5, 2.0, 160.5, 0.0, -20.0), ..shape(120.0, 0.5, 0.3) };
            script.shapes.insert("a".to_owned(), a);
        }
        rig.warm_and_seek(150.0);
        let echo = |rig: &Rig| rig.deck_of("a").map(|deck| deck.inner.lock().unwrap().echo);
        assert!(step_until(&mut rig, 20.0, |rig| echo(rig) == Some((1.0, 1.0))), "never echoed out");
        let sent_from = rig.position_of("a");
        assert!(close(sent_from, 160.0, TICK + 0.01), "the beat before the exit: {sent_from}");
    }

    #[test]
    fn an_echo_out_drops_the_incoming_track_when_its_intro_is_much_quieter() {
        // b quiet (-10 dB) until its drop at 25.9, a loud to its exit: b comes
        // in on its drop, on the echo, not 10 dB down for its intro.
        let (mut rig, drop) = swap_rig();
        rig.cmd(Command::SetEnergy(Energy::Smooth));
        {
            let mut script = rig.script();
            let a = Shape { exit: Some(160.5), levels: levels_from(0.5, 2.0, 160.5, 0.0, -20.0), ..shape(120.0, 0.5, 0.3) };
            let b = Shape { drop: Some(drop), levels: levels_from(0.3, 1.6, drop, -10.0, 0.0), ..shape(150.0, 0.3, 0.3) };
            script.shapes.insert("a".to_owned(), a);
            script.shapes.insert("b".to_owned(), b);
        }
        rig.warm_and_seek(150.0);
        let echo = |rig: &Rig| rig.deck_of("a").map(|deck| deck.inner.lock().unwrap().echo);
        assert!(step_until(&mut rig, 20.0, |rig| echo(rig) == Some((0.0, 0.0))), "never echoed out");
        let b = rig.position_of("b");
        assert!(close(b, drop, TICK + 0.03), "b on its drop as a is cut: at {b}");
    }

    #[test]
    fn an_echo_out_keeps_the_incoming_intro_when_it_is_as_loud() {
        let (mut rig, drop) = swap_rig();
        rig.cmd(Command::SetEnergy(Energy::Smooth));
        {
            let mut script = rig.script();
            let a = Shape { exit: Some(160.5), levels: levels_from(0.5, 2.0, 160.5, -3.0, -20.0), ..shape(120.0, 0.5, 0.3) };
            let b = Shape { drop: Some(drop), levels: levels_from(0.3, 1.6, drop, -5.0, 0.0), ..shape(150.0, 0.3, 0.3) };
            script.shapes.insert("a".to_owned(), a);
            script.shapes.insert("b".to_owned(), b);
        }
        rig.warm_and_seek(150.0);
        let echo = |rig: &Rig| rig.deck_of("a").map(|deck| deck.inner.lock().unwrap().echo);
        assert!(step_until(&mut rig, 20.0, |rig| echo(rig) == Some((0.0, 0.0))), "never echoed out");
        let b = rig.position_of("b");
        assert!(b < drop - 1.0, "b over its intro: at {b}");
    }

    #[test]
    fn an_echo_out_backs_off_bars_that_have_faded() {
        // No exit, and quiet from 170.5: the last four-bar line before the
        // end is 192.5, but the music has gone by then; the last one before
        // it fades is 168.5.
        let (mut rig, _) = swap_rig();
        rig.cmd(Command::SetEnergy(Energy::Smooth));
        {
            let mut script = rig.script();
            let a = Shape { levels: levels_from(0.5, 2.0, 170.5, 0.0, -30.0), ..shape(120.0, 0.5, 0.3) };
            script.shapes.insert("a".to_owned(), a);
        }
        rig.warm_and_seek(160.0);
        let echo = |rig: &Rig| rig.deck_of("a").map(|deck| deck.inner.lock().unwrap().echo);
        assert!(step_until(&mut rig, 30.0, |rig| echo(rig) == Some((1.0, 1.0))), "never echoed out");
        let sent_from = rig.position_of("a");
        assert!(close(sent_from, 168.0, TICK + 0.01), "the beat before that line: {sent_from}");
    }

    #[test]
    fn tempos_ten_percent_apart_meet_in_the_middle_after_a_ramp() {
        // a at 120 BPM, b at 132: both at 125.9 for the blend.
        let mut rig = far_rig(132.0);
        let to = (132.0f64 / 120.0).sqrt();
        rig.warm_and_seek(140.0);
        rig.run(2.0);
        assert_eq!(rig.rate_of("a"), 1.0, "not before its ramp");
        // The blend is from 184.5 (see `a_mix_by_bars_starts_on_a_four_bar_line...`):
        // half of 10 % at half a percent a bar is ten bars, so the ramp
        // starts sixteen bars before it, at 152.5, and is over at 180.5.
        let (mut steepest, mut last, mut at_bar) = (0.0f64, 1.0f64, 152.5);
        let mut rates = Vec::new();
        while rig.position_of("a") < 180.5 {
            rig.step(TICK);
            let (at, rate) = (rig.position_of("a"), rig.rate_of("a"));
            if at < 152.5 {
                assert_eq!(rate, 1.0, "at {at}");
            }
            assert!(rate >= last && rate <= to + 1e-9, "only ever toward the middle: {last} then {rate}");
            if at >= at_bar + 2.0 {
                steepest = steepest.max(rate - rates.last().copied().unwrap_or(1.0));
                rates.push(rate);
                at_bar += 2.0;
            }
            last = rate;
            assert_eq!(rig.state_of("b"), Some(DeckState::Paused), "alone: b waits");
        }
        assert!(close(rates[6], 1.0 + (to - 1.0) / 2.0, 0.002), "halfway after seven of its fourteen bars: {}", rates[6]);
        assert!(steepest < 0.006, "about half a percent a bar on average, a little more halfway: {steepest}");
        rig.run(0.1);
        assert!(close(rig.rate_of("a"), to, 1e-9), "at the middle tempo two bars before the blend: {}", rig.rate_of("a"));
        let sent = rig.deck_of("a").unwrap().inner.lock().unwrap().rates.len();
        let at = until_b_plays(&mut rig, 10.0);
        assert!(close(at, 184.5, 0.03), "started at {at}");
        assert!(close(rig.rate_of("b"), 120.0 * to / 132.0, 1e-9), "b comes in stretched by the other half: {}", rig.rate_of("b"));
        rig.run(0.5);
        let matched = beats::match_tempo(120.0, to, 132.0, beats::MAX_STRETCH).unwrap();
        let by_bars = BeatMatch { period_in: matched.period_in * 4.0, period_out: matched.period_out * 4.0, ..matched };
        let (a, b) = (shape(120.0, 0.5, 0.3), shape(132.0, 0.3, 0.3));
        let bar_error = by_bars.error(&a.bars(), rig.position_of("a"), &b.bars(), rig.position_of("b"));
        assert!(bar_error.abs() < 0.03, "bars {:.1} ms apart", bar_error * 1000.0);
        let snap = rig.snap();
        assert!(snap.beat.matched);
        assert!(close(snap.beat.bpm_out.unwrap(), 120.0 * to, 1e-6), "{:?}", snap.beat);
        assert_eq!(rig.deck_of("a").unwrap().inner.lock().unwrap().echo, (0.0, 1.0), "no echo out");
        rig.run(3.0);
        let error = by_bars.error(&a.bars(), rig.position_of("a"), &b.bars(), rig.position_of("b"));
        assert!(error.abs() < 0.03, "still bar on bar: {:.1} ms apart", error * 1000.0);
        assert!(rig.gain_of("a") > 0.0 && rig.gain_of("b") > 0.0, "both heard");
        assert_eq!(rig.deck_of("a").unwrap().inner.lock().unwrap().rates.len(), sent, "the outgoing tempo holds still from there");
        assert!(rig.run_until(10.0, |s| s.phase == Phase::Playing));
        assert_eq!(rig.current().as_deref(), Some("b"));
    }

    #[test]
    fn after_a_big_stretch_the_new_track_goes_home_slowly() {
        let mut rig = far_rig(132.0);
        rig.warm_and_seek(140.0);
        until_b_plays(&mut rig, 60.0);
        assert!(rig.run_until(10.0, |s| s.phase == Phase::Playing));
        // b is 4.65 % slow: at 0.4 % a bar, 11.6 of its bars (1.82 s each).
        let from = rig.rate_of("b");
        let home = (1.0 - from) / HOME_PER_BAR * 4.0 * 60.0 / 132.0;
        assert!(close(home, 21.1, 0.1), "{home}");
        let (mut last, mut steepest) = (from, 0.0f64);
        for _ in 0..5 {
            // (Two of its bars at a time.)
            rig.run(2.0 * 4.0 * 60.0 / 132.0);
            let rate = rig.rate_of("b");
            assert!(rate >= last && rate < 1.0, "{last} then {rate}");
            steepest = steepest.max((rate - last) / 2.0);
            last = rate;
        }
        assert!(steepest < 1.7 * HOME_PER_BAR, "gently: {steepest} a bar");
        assert!(last < 0.999, "not home after 8 s, nor after 18: {last}");
        rig.run(home - 18.0);
        assert_eq!(rig.rate_of("b"), 1.0);
    }

    #[test]
    fn the_incoming_drop_still_lands_on_the_exit_after_a_ramp() {
        let mut rig = far_rig(132.0);
        rig.cmd(Command::SetEnergy(Energy::Punchy));
        rig.cmd(Command::SetStartOnBeat(true));
        let to = (132.0f64 / 120.0).sqrt();
        let bar_in: f64 = 4.0 * 60.0 / 132.0;
        let drop = 0.3 + 12.0 * bar_in;
        {
            let mut script = rig.script();
            script.shapes.insert("a".to_owned(), Shape { exit: Some(160.5), ..shape(120.0, 0.5, 0.3) });
            script.shapes.insert("b".to_owned(), Shape { drop: Some(drop), ..shape(132.0, 0.3, 0.3) });
        }
        rig.warm_and_seek(100.0);
        // The blend is the eight bars before the fall, from 144.5: the ramp
        // from 112.5 to 140.5, and b's unheard bar from 142.5.
        rig.run(10.0);
        assert_eq!(rig.rate_of("a"), 1.0, "at {}", rig.position_of("a"));
        let at = until_b_plays(&mut rig, 60.0);
        assert!(close(at, 142.5, 0.03), "started at {at}");
        assert!(close(rig.rate_of("a"), to, 1e-9));
        while rig.position_of("a") < 160.4 {
            rig.step(TICK);
        }
        let b_then = rig.position_of("b") + (160.5 - rig.position_of("a")) * 120.0 / 132.0;
        assert!(close(b_then, drop, 0.03), "b at its drop as a falls: {b_then}");
        assert!(rig.run_until(1.0, |s| s.phase == Phase::Playing), "the fade over there");
    }

    #[test]
    fn a_ramp_that_is_called_off_goes_home_without_a_jump() {
        let mut rig = far_rig(132.0);
        rig.warm_and_seek(140.0);
        while rig.position_of("a") < 170.0 {
            rig.step(TICK);
        }
        let ramped = rig.rate_of("a");
        assert!(ramped > 1.02, "{ramped}");
        // Back to before the ramp: home from where it is, then the ramp again.
        rig.cmd(Command::Seek(120.0));
        let mut last = ramped;
        let mut lowest = ramped;
        while rig.position_of("a") < 180.6 {
            rig.step(TICK);
            let rate = rig.rate_of("a");
            assert!((rate - last).abs() < 0.002, "a jump from {last} to {rate} at {}", rig.position_of("a"));
            lowest = lowest.min(rate);
            last = rate;
        }
        assert!(lowest < ramped - 0.01, "it went home for a while: {lowest}");
        assert!(close(last, (132.0f64 / 120.0).sqrt(), 1e-9), "and is at the middle tempo in time all the same: {last}");
        let at = until_b_plays(&mut rig, 10.0);
        assert!(close(at, 184.5, 0.03), "started at {at}");
    }

    #[test]
    fn too_late_for_a_ramp_the_outgoing_track_is_echoed_out() {
        let mut rig = far_rig(132.0);
        // Ten bars to ramp over, and only four left before the blend.
        rig.warm_and_seek(172.0);
        until_b_plays(&mut rig, 60.0);
        assert_eq!(rig.deck_of("a").unwrap().inner.lock().unwrap().rates.iter().filter(|rate| **rate != 1.0).count(), 0, "no ramp");
        assert_eq!(rig.rate_of("b"), 1.0);
        assert!(echoed_out(&mut rig));
    }

    #[test]
    fn next_by_hand_does_not_wait_for_a_ramp() {
        let mut rig = far_rig(132.0);
        rig.warm_and_seek(50.3);
        rig.run(2.0);
        rig.cmd(Command::Next);
        let at = until_b_plays(&mut rig, 3.0);
        assert!(at < 53.0, "at once: {at}");
        assert_eq!((rig.rate_of("a"), rig.rate_of("b")), (1.0, 1.0));
    }

    /// a (120 BPM) with a build that ends at 160.5, b at 150 BPM with its
    /// drop sixteen bars in.
    fn swap_rig() -> (Rig, f64) {
        let mut rig = far_rig(150.0);
        rig.cmd(Command::SetEnergy(Energy::Punchy));
        let drop = 0.3 + 16.0 * 1.6;
        {
            let mut script = rig.script();
            script.shapes.insert("a".to_owned(), Shape { build_end: Some(160.5), ..shape(120.0, 0.5, 0.3) });
            script.shapes.insert("b".to_owned(), Shape { drop: Some(drop), ..shape(150.0, 0.3, 0.3) });
        }
        (rig, drop)
    }

    #[test]
    fn tempos_that_cannot_meet_swap_drops_on_the_downbeat_where_the_build_ends() {
        let (mut rig, drop) = swap_rig();
        rig.warm_and_seek(130.0);
        rig.run(2.0);
        // b waits a bar (1.6 s) before its drop.
        assert!(close(rig.position_of("b"), drop - 1.6, 1e-6), "b held at {}", rig.position_of("b"));
        let at = until_b_plays(&mut rig, 60.0);
        assert!(close(at, 160.5 - 1.6, 0.03), "its unheard bar from {at}");
        // The deck lands 20 ms late, as a sound server's block makes it.
        rig.deck_of("b").unwrap().inner.lock().unwrap().position -= 0.02;
        let (mut both, mut early, mut cut_at) = (0.0, 0.0f64, 0.0);
        while rig.current().as_deref() == Some("a") {
            let (a, b) = (rig.gain_of("a"), rig.gain_of("b"));
            cut_at = rig.position_of("a");
            if a > 0.0 && b > 0.0 {
                both += TICK;
            }
            if rig.position_of("a") < 160.5 - 0.08 {
                early = early.max(b);
            }
            assert_eq!(rig.deck_of("a").unwrap().inner.lock().unwrap().echo, (0.0, 1.0), "no echo");
            assert_eq!(rig.rate_of("a"), 1.0);
            rig.step(TICK);
        }
        assert_eq!(early, 0.0, "nothing of b before the cut");
        assert!(both <= 0.08, "no overlap to speak of: {both} s");
        // a was cut just before its downbeat, where b's drop comes.
        assert!(cut_at < 160.5 + 0.02 && cut_at > 160.5 - 0.06, "a cut at {cut_at}");
        let b = rig.position_of("b");
        assert!(close(b, drop + cut_at + TICK - 160.5, 0.005), "b at {b}, its drop at {drop}, as a was at {}", cut_at + TICK);
        assert_eq!(rig.state_of("a"), None, "a is gone");
        assert_eq!(rig.rate_of("b"), 1.0, "at its own tempo");
        assert!(close(rig.gain_of("b"), rig.snap().master, 1e-9));
        assert_eq!(rig.snap().phase, Phase::Playing);
        assert!(!rig.snap().beat.matched);
        // (When a would have been at 160.5: 1.6 s after b started, less the 20 ms.)
        let error = rig.snap().beat.error_ms.unwrap();
        assert!(error.abs() < 3.0, "the late start was put right unheard: {error} ms");
    }

    #[test]
    fn without_a_build_or_a_drop_tempos_that_cannot_meet_are_echoed_out() {
        for (build, drop) in [(false, true), (true, false)] {
            let (mut rig, at) = swap_rig();
            if !build {
                rig.script().shapes.insert("a".to_owned(), shape(120.0, 0.5, 0.3));
            }
            if !drop {
                rig.script().shapes.insert("b".to_owned(), shape(150.0, 0.3, 0.3));
            }
            rig.warm_and_seek(130.0);
            let started = until_b_plays(&mut rig, 80.0);
            assert!(started > 190.0, "at the end: {started}");
            assert!(rig.position_of("b") < at - 5.0, "over its intro, not on its drop");
            assert!(echoed_out(&mut rig));
        }
    }

    #[test]
    fn a_build_early_in_the_track_or_already_past_is_no_swap() {
        // Early: the track has most of its music after it.
        let (mut rig, _) = swap_rig();
        rig.script().shapes.insert("a".to_owned(), Shape { build_end: Some(80.5), ..shape(120.0, 0.5, 0.3) });
        rig.warm_and_seek(60.0);
        rig.run(30.0);
        assert_eq!(rig.current().as_deref(), Some("a"));
        assert_eq!(rig.state_of("b"), Some(DeckState::Paused));
        // Past: b goes back to its start, for the echo out at the end.
        let (mut rig, drop) = swap_rig();
        rig.warm_and_seek(130.0);
        rig.run(2.0);
        assert!(close(rig.position_of("b"), drop - 1.6, 1e-6));
        rig.cmd(Command::Seek(170.0));
        rig.run(2.0);
        assert!(close(rig.position_of("b"), drop - 9.0 * 1.6, 1e-6), "a bar before the eight to its drop: {}", rig.position_of("b"));
        until_b_plays(&mut rig, 30.0);
        assert!(echoed_out(&mut rig));
    }

    #[test]
    fn tempos_a_stretch_or_a_ramp_brings_together_are_not_swapped() {
        for bpm in [124.0, 132.0] {
            let mut rig = far_rig(bpm);
            {
                let mut script = rig.script();
                script.shapes.insert("a".to_owned(), Shape { build_end: Some(160.5), ..shape(120.0, 0.5, 0.3) });
                script.shapes.insert("b".to_owned(), Shape { drop: Some(30.0), ..shape(bpm, 0.3, 0.3) });
            }
            rig.warm_and_seek(130.0);
            let at = until_b_plays(&mut rig, 60.0);
            assert!(at > 170.0, "{bpm} BPM: blended at the end, from {at}");
            rig.run(4.0);
            assert!(rig.snap().beat.matched, "{bpm} BPM");
        }
    }

    #[test]
    fn a_swap_is_shown_as_a_cut_and_a_ramp_as_a_match() {
        let (mut rig, _) = swap_rig();
        rig.warm_and_seek(130.0);
        rig.run(2.0);
        assert_eq!(decks(&rig).1.sync, SyncView::Cut);
        until_b_plays(&mut rig, 60.0);
        rig.run(0.5);
        let (a, b) = decks(&rig);
        assert_eq!(b.sync, SyncView::Cut);
        assert!(a.grid.is_none_or(|grid| grid.bpm > 60.0) && b.grid.is_none_or(|grid| grid.bpm > 60.0), "no beats made up for it");
        let mut rig = far_rig(132.0);
        rig.warm_and_seek(140.0);
        rig.run(2.0);
        let to = (132.0f64 / 120.0).sqrt();
        match decks(&rig).1.sync {
            SyncView::Matched { rate, forecast: true, .. } => assert!(close(rate, 120.0 * to / 132.0, 1e-9), "{rate}"),
            other => panic!("{other:?}"),
        }
    }
}
