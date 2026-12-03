//! The order of the next few tracks, for a smooth set.
//!
//! A radio hands its tracks out by relevance, not by how they mix: a 140 BPM
//! track between two at 125 means two transitions that cannot be matched.
//! While "Match Beats" is on, the next [`WINDOW`] tracks of the queue are put
//! in the order that costs least to play through, from the track that is on:
//!
//! - each pair of neighbours costs what their tempos, keys and loudness say
//!   ([`cost`]); what is not known yet (a track is analysed once its file is
//!   there) costs a middling amount, so nothing moves on a guess;
//! - the same artist twice close together costs extra;
//! - every place a track stands away from where the radio had it costs a
//!   little ([`MOVE`]): the radio's order still means something, and it
//!   settles every tie.
//!
//! The best order is found exactly (Held-Karp's table weighs every order of
//! eight tracks in about a millisecond), and it only depends on what is
//! known, never on the order the queue is in: solving the same queue twice
//! gives the same answer.
//!
//! Some tracks never move: the one that is being got ready on the other deck,
//! the ones the user put where they are (Play Next, a drag in the queue), and
//! a playlist that is played in its own order.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use kinora_core::dj::{DjSeed, DjSession, Track};

use super::api::{Services, Shape};
use super::dj::KEY_SURE;

/// How many of the next tracks are put in order. Every one more doubles the
/// work; eight is about half an hour of music, further than a queue stays as
/// it is anyway.
pub const WINDOW: usize = 8;
/// How many of the next tracks are downloaded and analysed ahead of time
/// while tracks are put in order (instead of two): an order can only be as
/// good as what is known. Not the whole window: its far end changes before
/// it is reached.
pub const AHEAD: usize = 6;
/// More than this many tracks are never solved at once: the table grows
/// with 2^n, and ten already take longer than half a tick of the engine.
const MOST: usize = 9;

/// What tempo, key and loudness each count for in a pair's cost.
const TEMPO_WEIGHT: f64 = 1.0;
const KEY_WEIGHT: f64 = 0.7;
const ENERGY_WEIGHT: f64 = 0.5;

/// Tempos this far apart (percent) cost 1; the cost grows with the square,
/// since a stretch of 2 % is not heard and one of 6 % is.
const TEMPO_EASY: f64 = 3.0;
/// The most a tempo gap that can still be matched costs, up to
/// [`TEMPO_MATCHED`] percent apart.
const TEMPO_MATCHED_MOST: f64 = 4.0;
const TEMPO_MATCHED: f64 = 8.0;
/// Further apart, up to this many percent, the mix is a short one at best;
/// beyond, the track is echoed out. Flat costs: past what is matched, how far
/// past no longer matters.
const TEMPO_NEAR: f64 = 15.0;
const TEMPO_NEAR_COST: f64 = 6.0;
const TEMPO_FAR_COST: f64 = 10.0;
/// A pair with a tempo that is not known (or not steady): as if 3 % apart,
/// worse than a good match and much better than a bad one.
const TEMPO_UNKNOWN: f64 = 1.0;

/// What two keys cost by how they go together (see `Key::compatibility`):
/// nothing for the same, relative or neighbouring key, then a lift, a looser
/// step, and a clash.
const KEY_LIFT: f64 = 0.4;
const KEY_LOOSE: f64 = 0.7;
const KEY_CLASH: f64 = 1.0;
/// A pair with a key that is not known or not sure: as a lift.
const KEY_UNKNOWN: f64 = 0.4;

/// A track's loudness (LUFS) stands for its energy. A set builds: the next
/// track up to this much louder (dB) costs nothing...
const ENERGY_FREE_RISE: f64 = 2.0;
/// ...a bigger jump up costs this per dB, and a fall twice that (a set that
/// sags is heard more than one that pushes), up to [`ENERGY_MOST`].
const ENERGY_RISE: f64 = 0.15;
const ENERGY_FALL: f64 = 0.3;
const ENERGY_MOST: f64 = 1.0;

/// The same artist right after themselves, and within the three tracks before.
const ARTIST_AGAIN: f64 = 3.0;
const ARTIST_RECENT: f64 = 1.0;

/// Each place a track stands away from where the radio had it. Small beside
/// a tempo jump (a track moves five places to avoid one), but enough that
/// nothing moves for the sake of a decimal.
const MOVE: f64 = 0.3;
/// ...and a little more the further it goes (this, times the places
/// squared): of two orders that cost the same, the one that moves several
/// tracks by one place is taken over the one that moves one track far, so
/// the tracks that make way for another keep their own order.
const MOVE_FAR: f64 = 0.01;
/// The tracks that played are looked at this far back to count how often a
/// track was passed over.
const PASSED_BACK: usize = 16;
/// The analyses of the tracks in the window are looked for this often.
const LOOK_EVERY: f64 = 1.0;

/// How far apart two tempos are, in percent, counting one at double or half
/// the other as the same (their beats still fall together).
pub fn tempo_gap(from: f64, to: f64) -> f64 {
    let ratio = (to / from).ln();
    let octave = std::f64::consts::LN_2;
    100.0 * [0.0, octave, -octave].into_iter().map(|shift| (ratio - shift).abs()).fold(f64::INFINITY, f64::min)
}

fn tempo_cost(from: &Shape, to: &Shape) -> f64 {
    if !from.is_steady() || !to.is_steady() {
        return TEMPO_UNKNOWN;
    }
    let gap = tempo_gap(from.bpm, to.bpm);
    if gap <= TEMPO_MATCHED {
        (gap / TEMPO_EASY).powi(2).min(TEMPO_MATCHED_MOST)
    } else if gap <= TEMPO_NEAR {
        TEMPO_NEAR_COST
    } else {
        TEMPO_FAR_COST
    }
}

fn key_cost(from: &Shape, to: &Shape) -> f64 {
    let sure = |shape: &Shape| shape.key.filter(|key| key.1 >= KEY_SURE).map(|key| key.0);
    let (Some(from), Some(to)) = (sure(from), sure(to)) else {
        return KEY_UNKNOWN;
    };
    let fit = from.compatibility(to);
    if fit >= 0.9 {
        0.0
    } else if fit >= 0.5 {
        KEY_LIFT
    } else if fit >= 0.4 {
        KEY_LOOSE
    } else {
        KEY_CLASH
    }
}

fn energy_cost(from: &Shape, to: &Shape) -> f64 {
    let (Some(from), Some(to)) = (from.loudness, to.loudness) else {
        return 0.0;
    };
    let rise = to - from;
    let cost = if rise >= 0.0 { (rise - ENERGY_FREE_RISE).max(0.0) * ENERGY_RISE } else { -rise * ENERGY_FALL };
    cost.min(ENERGY_MOST)
}

/// What playing `to` right after `from` costs, by their tempos, keys and
/// loudness: 0 for a pair that mixes by itself, about 11 for the worst.
/// A track that is not analysed yet costs a middling amount.
pub fn cost(from: Option<&Shape>, to: Option<&Shape>) -> f64 {
    let (Some(from), Some(to)) = (from, to) else {
        return TEMPO_WEIGHT * TEMPO_UNKNOWN + KEY_WEIGHT * KEY_UNKNOWN;
    };
    TEMPO_WEIGHT * tempo_cost(from, to) + KEY_WEIGHT * key_cost(from, to) + ENERGY_WEIGHT * energy_cost(from, to)
}

/// Whether two tracks share a performer.
fn same_artist(a: &Track, b: &Track) -> bool {
    a.artists.iter().any(|one| b.artists.iter().any(|other| one.name.eq_ignore_ascii_case(&other.name)))
}

/// One of the tracks to put in order.
pub struct Slot<'a> {
    pub track: &'a Track,
    pub shape: Option<Shape>,
    /// Where the radio had it: the lower, the sooner.
    pub radio: u64,
    /// How many tracks the radio had after it have played before it. Each
    /// one makes it dearer to hold back again, so a track that fits nowhere
    /// is played in the end rather than pushed along for ever.
    pub passed: u32,
    /// It stays at the place it has.
    pub fixed: bool,
}

/// The table [`solve`] fills, kept from one time to the next: it is a
/// couple of megabytes, and getting them from the system anew takes longer
/// than filling them.
#[derive(Default)]
pub struct Table {
    best: Vec<f64>,
    from: Vec<u8>,
}

/// The cheapest order of `slots` (as indexes into it) after `current`, which
/// followed `earlier` (the latest first; two are looked at). Only depends on
/// what the slots say, not on the order they are given in, but for the
/// places of the fixed ones.
pub fn solve(table: &mut Table, current: (&Track, Option<Shape>), earlier: &[&Track], slots: &[Slot]) -> Vec<usize> {
    let n = slots.len().min(MOST);
    let same: Vec<usize> = (0..slots.len()).collect();
    if n < 2 {
        return same;
    }
    // The tracks are numbered in the radio's order from here on, so that a
    // tie is settled the same way whatever order they came in.
    let mut ids: Vec<usize> = (0..n).collect();
    ids.sort_by_key(|&i| (slots[i].radio, i));
    let place_fixed: Vec<bool> = (0..n).map(|place| slots[place].fixed).collect();
    let mut free_places = (0..n).filter(|&place| !place_fixed[place]);
    // Where each stands when nothing moves: a fixed one where it is, the
    // others in the radio's order over the places left.
    let home: Vec<usize> = ids.iter().map(|&i| if slots[i].fixed { i } else { free_places.next().unwrap_or(i) }).collect();
    let fixed: Vec<bool> = ids.iter().map(|&i| slots[i].fixed).collect();
    if fixed.iter().filter(|fixed| !**fixed).count() < 2 {
        return same;
    }

    // The tracks before: n is the current one, n + 1 and n + 2 the two before it.
    let width = n + 3;
    let before = |k: usize| match k - n {
        0 => Some(current.0),
        back => earlier.get(back - 1).copied(),
    };
    let track = |k: usize| if k < n { Some(slots[ids[k]].track) } else { before(k) };
    let shape = |k: usize| if k < n { slots[ids[k]].shape } else { current.1.filter(|_| k == n) };
    let pair: Vec<f64> = (0..=n).flat_map(|from| (0..n).map(move |to| (from, to))).map(|(from, to)| cost(shape(from).as_ref(), shape(to).as_ref())).collect();
    let shared: Vec<bool> = (0..width)
        .flat_map(|from| (0..n).map(move |to| (from, to)))
        .map(|(from, to)| from != to && track(from).zip(track(to)).is_some_and(|(a, b)| same_artist(a, b)))
        .collect();
    // What putting `to` at `place` costs, after `last`, `second` and `third`
    // (the three before it, the latest first).
    let step = |last: usize, second: usize, third: usize, to: usize, place: usize| {
        let artist = if shared[last * n + to] {
            ARTIST_AGAIN
        } else if shared[second * n + to] || shared[third * n + to] {
            ARTIST_RECENT
        } else {
            0.0
        };
        let places = place.abs_diff(home[to]) as f64;
        let held = if place > home[to] { f64::from(1 + slots[ids[to]].passed) } else { 1.0 };
        let moved = (places * MOVE + places * places * MOVE_FAR) * held;
        pair[last * n + to] + artist + moved
    };
    let allowed = |to: usize, place: usize| if fixed[to] { home[to] == place } else { !place_fixed[place] };

    // Held-Karp: the cheapest way to have played a set of tracks, by the last
    // three of them (the artists need three). `from` is the track that was
    // third before the last one came, to walk the best order back.
    let at = |set: usize, last: usize, second: usize, third: usize| ((set * n + last) * width + second) * width + third;
    let Table { best, from } = table;
    best.clear();
    best.resize((1 << n) * n * width * width, f64::INFINITY);
    from.resize(best.len(), 0);
    for first in (0..n).filter(|&first| allowed(first, 0)) {
        best[at(1 << first, first, n, n + 1)] = step(n, n + 1, n + 2, first, 0);
        from[at(1 << first, first, n, n + 1)] = (n + 2) as u8;
    }
    for set in 1..(1usize << n) {
        let place = set.count_ones() as usize;
        for last in (0..n).filter(|&last| set & (1 << last) != 0) {
            for second in 0..width {
                for third in 0..width {
                    let so_far = best[at(set, last, second, third)];
                    if !so_far.is_finite() {
                        continue;
                    }
                    for to in (0..n).filter(|&to| set & (1 << to) == 0 && allowed(to, place)) {
                        let total = so_far + step(last, second, third, to, place);
                        let next = at(set | (1 << to), to, last, second);
                        if total < best[next] {
                            best[next] = total;
                            from[next] = third as u8;
                        }
                    }
                }
            }
        }
    }

    // The cheapest end (the set may end on any track), walked back.
    let all = (1usize << n) - 1;
    let mut end: Option<(f64, usize, usize, usize)> = None;
    for last in 0..n {
        for second in 0..width {
            for third in 0..width {
                let total = best[at(all, last, second, third)];
                if total.is_finite() && end.is_none_or(|(least, ..)| total < least) {
                    end = Some((total, last, second, third));
                }
            }
        }
    }
    let Some((_, mut last, mut second, mut third)) = end else {
        return same;
    };
    let mut set = all;
    let mut order = Vec::with_capacity(slots.len());
    while set != 0 {
        order.push(ids[last]);
        let before = from[at(set, last, second, third)] as usize;
        set &= !(1 << last);
        (last, second, third) = (second, third, before);
    }
    order.reverse();
    order.extend(n..slots.len());
    order
}

/// What the engine keeps to put a session's queue in order.
#[derive(Default)]
pub struct Arranger {
    /// Where the radio had each track, by id: counted up as tracks come
    /// into the window (they come in at its end, in the radio's order).
    radio: HashMap<String, u64>,
    seen: u64,
    /// The tracks the user put where they are.
    placed: HashSet<String>,
    /// The analyses of the current track and the window's, as they arrive.
    shapes: HashMap<String, Shape>,
    looked: f64,
    /// What the queue was last put in order for (see [`Self::sign`]).
    solved: Option<u64>,
    table: Table,
}

impl Arranger {
    /// The user put this track where it is: it is not moved again.
    pub fn place(&mut self, id: &str) {
        self.placed.insert(id.to_owned());
    }

    fn fixed(&self, session: &DjSession, track: &Track, place: usize, cued: bool) -> bool {
        // (A playlist that is not shuffled is played as it was made.)
        let in_order = matches!(session.seed(), DjSeed::Playlist { shuffle: false, .. }) && session.is_from_playlist(track);
        (place == 0 && cued) || in_order || self.placed.contains(&track.id)
    }

    /// Everything an order depends on that can change, in one number: the
    /// tracks, which of them are analysed and which stay where they are.
    fn sign(&self, session: &DjSession, cued: bool) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        if let Some(current) = session.current() {
            (&current.id, self.shapes.contains_key(&current.id)).hash(&mut hasher);
        }
        for (place, track) in session.upcoming().iter().take(WINDOW).enumerate() {
            (&track.id, self.shapes.contains_key(&track.id), self.fixed(session, track, place, cued)).hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Puts the next tracks of `session` in their best order, when something
    /// an order depends on changed since the last time; `true`: the queue
    /// changed. `cued`: the first of them is being got ready on a deck, so
    /// it stays first. Cheap when nothing changed: called on every tick.
    pub fn arrange(&mut self, session: &mut DjSession, services: &dyn Services, cued: bool, now: f64) -> bool {
        let Some(current) = session.current() else {
            return false;
        };
        let window = &session.upcoming()[..session.upcoming().len().min(WINDOW)];
        for track in std::iter::once(current).chain(window) {
            if !self.radio.contains_key(&track.id) {
                self.radio.insert(track.id.clone(), self.seen);
                self.seen += 1;
            }
        }
        if now - self.looked >= LOOK_EVERY {
            self.looked = now;
            let wanted = |id: &String| current.id == *id || window.iter().any(|track| track.id == *id);
            self.shapes.retain(|id, _| wanted(id));
            for track in std::iter::once(current).chain(window) {
                if !self.shapes.contains_key(&track.id)
                    && let Some(shape) = services.shape_of(&track.id)
                {
                    self.shapes.insert(track.id.clone(), shape);
                }
            }
        }
        let sign = self.sign(session, cued);
        if self.solved == Some(sign) {
            return false;
        }
        self.solved = Some(sign);

        let played: Vec<&Track> = session.history().iter().rev().take(PASSED_BACK).map(|entry| &entry.track).collect();
        let radio = |track: &Track| self.radio.get(&track.id).copied();
        let slots: Vec<Slot> = window
            .iter()
            .enumerate()
            .map(|(place, track)| {
                let mine = radio(track).unwrap_or(u64::MAX);
                // (A track the user asked for did not pass anything over.)
                let passed = std::iter::once(current)
                    .chain(played.iter().copied())
                    .filter(|before| !self.placed.contains(&before.id) && radio(before).is_some_and(|theirs| theirs > mine))
                    .count();
                Slot {
                    track,
                    shape: self.shapes.get(&track.id).copied(),
                    radio: mine,
                    passed: passed as u32,
                    fixed: self.fixed(session, track, place, cued),
                }
            })
            .collect();
        let order = solve(&mut self.table, (current, self.shapes.get(&current.id).copied()), &played[..played.len().min(2)], &slots);
        if order.iter().enumerate().all(|(place, &index)| place == index) {
            return false;
        }
        let ids: Vec<String> = order.iter().map(|&index| window[index].id.clone()).collect();
        crate::timing::note(&current.id, "order", &ids.join(" "));
        for (place, id) in ids.iter().enumerate() {
            session.move_to(id, place);
        }
        self.solved = Some(self.sign(session, cued));
        true
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use kinora_core::dj::{Artist, TrackKind};

    use super::*;
    use crate::key::Key;

    fn track(id: &str, artist: &str) -> Track {
        Track {
            id: id.to_owned(),
            title: format!("Song {id}"),
            artists: vec![Artist { name: artist.to_owned(), channel_id: None }],
            album: None,
            duration: Some(Duration::from_secs(200)),
            thumbnail: None,
            year: None,
            kind: TrackKind::Song,
        }
    }

    fn at(bpm: f64) -> Shape {
        Shape { bpm, downbeat: 0.0, bars_sure: true, phrase_bars: 16, phrase_from: 0.0, steady: 0.3, outro: None, drop: None, exit: None, build_end: None, loudness: None, key: None, sung: Default::default(), levels: Default::default() }
    }

    fn keyed(bpm: f64, tonic: u8, minor: bool, margin: f64) -> Shape {
        Shape { key: Some((Key::new(tonic, minor), margin)), ..at(bpm) }
    }

    fn loud(bpm: f64, lufs: f64) -> Shape {
        Shape { loudness: Some(lufs), ..at(bpm) }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// The order of tracks named by one letter each, at these tempos (0: not
    /// analysed), after a current track at `from` BPM; capitals stay put.
    fn ordered(from: f64, tracks: &[(&str, f64)]) -> String {
        let made: Vec<Track> = tracks.iter().map(|(id, _)| track(id, id)).collect();
        let slots: Vec<Slot> = made
            .iter()
            .zip(tracks)
            .enumerate()
            .map(|(place, (track, (id, bpm)))| Slot {
                track,
                shape: (*bpm > 0.0).then(|| at(*bpm)),
                radio: place as u64,
                passed: 0,
                fixed: id.chars().all(char::is_uppercase),
            })
            .collect();
        let current = track("now", "now");
        solve(&mut Table::default(), (&current, Some(at(from))), &[], &slots).into_iter().map(|index| tracks[index].0).collect()
    }

    #[test]
    fn tempos_cost_by_how_far_apart_they_are() {
        assert!(close(tempo_gap(125.0, 125.0), 0.0));
        assert!(close(tempo_gap(125.0, 62.5), 0.0), "half time is the same beat");
        assert!(close(tempo_gap(70.0, 140.0), 0.0));
        assert!((tempo_gap(100.0, 103.0) - 2.956).abs() < 0.01, "in percent");
        assert!(close(tempo_gap(100.0, 103.0), tempo_gap(103.0, 100.0)), "the same both ways");

        let tempo = |from: f64, to: f64| cost(Some(&keyed(from, 0, false, 0.1)), Some(&keyed(to, 0, false, 0.1)));
        assert!(close(tempo(125.0, 125.0), 0.0));
        let three = 100.0 * (3.0f64 / 100.0).exp();
        assert!(close(tempo(100.0, three), 1.0), "3 % apart costs 1");
        assert!(tempo(100.0, 101.0) < 0.12, "a little is next to nothing");
        assert!(close(tempo(100.0, 107.0), 4.0), "no more than 4 while it can be matched");
        assert!(close(tempo(125.0, 140.0), 6.0), "8 to 15 %");
        assert!(close(tempo(100.0, 125.0), 10.0), "beyond");
        assert!(close(tempo(125.0, 100.0), 10.0));
    }

    #[test]
    fn keys_and_loudness_cost_too_and_what_is_not_known_costs_a_middling_amount() {
        let key = |tonic: u8, minor: bool, margin: f64| cost(Some(&keyed(120.0, 9, true, 0.1)), Some(&keyed(120.0, tonic, minor, margin)));
        // From A minor (8A): the same, its relative (C major), a step round the wheel.
        assert!(close(key(9, true, 0.1), 0.0));
        assert!(close(key(0, false, 0.1), 0.0));
        assert!(close(key(4, true, 0.1), 0.0));
        assert!(close(key(11, true, 0.1), 0.7 * 0.4), "two steps up: a lift");
        assert!(close(key(7, true, 0.1), 0.7 * 0.7), "two steps down");
        assert!(close(key(3, true, 0.1), 0.7), "a clash");
        assert!(close(key(3, true, 0.01), 0.7 * 0.4), "a key that is a guess counts as unknown");

        let energy = |from: f64, to: f64| cost(Some(&loud(120.0, from)), Some(&loud(120.0, to))) - 0.7 * 0.4;
        assert!(close(energy(-9.0, -7.5), 0.0), "a small rise is free");
        assert!(close(energy(-9.0, -5.0), 0.5 * 0.3), "a jump up costs a little");
        assert!(close(energy(-7.0, -9.0), 0.5 * 0.6), "a fall costs more");
        assert!(close(energy(-4.0, -14.0), 0.5), "but never more than this");

        let unknown = 1.0 + 0.7 * 0.4;
        assert!(close(cost(None, Some(&at(120.0))), unknown));
        assert!(close(cost(Some(&at(120.0)), None), unknown));
        // (A track with no steady beat: its tempo says nothing.)
        let loose = Shape { steady: 0.05, ..at(170.0) };
        assert!(close(cost(Some(&at(120.0)), Some(&loose)), unknown));
        assert!(cost(Some(&at(120.0)), Some(&at(121.0))) < unknown && unknown < cost(Some(&at(120.0)), Some(&at(130.0))));
    }

    #[test]
    fn a_track_at_another_tempo_is_played_after_the_ones_that_go_together() {
        // As the radio had them: 125, 140, 125, 126: two jumps. Put in order: one.
        assert_eq!(ordered(125.0, &[("b", 125.0), ("x", 140.0), ("c", 125.0), ("d", 126.0)]), "bcdx");
        // Two that go together are played one after the other.
        let two = ordered(125.0, &[("b", 125.0), ("x", 140.0), ("c", 125.0), ("y", 141.0), ("d", 126.0)]);
        assert!(two == "bcdxy" || two == "bcdyx", "{two}");
        // A set that climbs is played climbing.
        assert_eq!(ordered(120.0, &[("d", 129.0), ("b", 123.0), ("c", 126.0)]), "bcd");
    }

    #[test]
    fn nothing_moves_when_the_costs_tie_or_nothing_is_known() {
        assert_eq!(ordered(125.0, &[("b", 125.0), ("c", 125.0), ("d", 125.0), ("e", 125.0), ("f", 125.0)]), "bcdef");
        assert_eq!(ordered(125.0, &[("b", 0.0), ("c", 0.0), ("d", 0.0), ("e", 0.0)]), "bcde");
        // A small gain is not worth leaving the radio's order for.
        assert_eq!(ordered(125.0, &[("b", 126.0), ("c", 125.0), ("d", 126.0)]), "bcd");
    }

    #[test]
    fn fixed_tracks_keep_their_places_and_the_others_go_round_them() {
        // X stays next (it is on the other deck); the rest follows it as well as it can.
        assert_eq!(ordered(125.0, &[("X", 140.0), ("b", 125.0), ("y", 141.0), ("c", 125.0)]), "Xybc");
        // One in the middle.
        assert_eq!(ordered(125.0, &[("x", 140.0), ("b", 125.0), ("C", 125.0), ("d", 125.0)]), "bdCx");
        assert_eq!(ordered(125.0, &[("X", 140.0), ("B", 125.0), ("c", 141.0)]), "XBc");
    }

    #[test]
    fn the_order_does_not_depend_on_the_order_the_queue_is_in() {
        let tempos = [("b", 125.0), ("c", 132.0), ("d", 126.0), ("e", 140.0), ("f", 124.0), ("g", 133.0), ("h", 127.0), ("i", 0.0)];
        let made: Vec<Track> = tempos.iter().map(|(id, _)| track(id, id)).collect();
        let current = track("now", "now");
        let solved = |order: &[usize]| -> String {
            let slots: Vec<Slot> = order
                .iter()
                .map(|&index| Slot { track: &made[index], shape: (tempos[index].1 > 0.0).then(|| at(tempos[index].1)), radio: index as u64, passed: 0, fixed: false })
                .collect();
            solve(&mut Table::default(), (&current, Some(at(125.0))), &[], &slots).into_iter().map(|at| tempos[order[at]].0).collect()
        };
        let first = solved(&[0, 1, 2, 3, 4, 5, 6, 7]);
        assert_ne!(first, "bcdefghi", "this queue is worth putting in order");
        assert_eq!(solved(&[7, 3, 5, 1, 0, 6, 2, 4]), first);
        // And the order it gives is one it leaves alone.
        let again: Vec<usize> = first.chars().map(|id| tempos.iter().position(|(known, _)| known.starts_with(id)).unwrap()).collect();
        assert_eq!(solved(&again), first);
    }

    #[test]
    fn the_same_artist_is_kept_apart() {
        let order = |now: &str, names: &[(&str, &str)]| -> String {
            let made: Vec<Track> = names.iter().map(|(id, artist)| track(id, artist)).collect();
            let slots: Vec<Slot> = made.iter().enumerate().map(|(place, track)| Slot { track, shape: Some(at(125.0)), radio: place as u64, passed: 0, fixed: false }).collect();
            let current = track("now", now);
            solve(&mut Table::default(), (&current, Some(at(125.0))), &[], &slots).into_iter().map(|index| names[index].0).collect()
        };
        // Ann twice in a row: another track goes between.
        assert_eq!(order("Zed", &[("b", "Ann"), ("c", "Ann"), ("d", "Bob"), ("e", "Cy"), ("f", "Dee")]), "bdcef");
        // The track that plays counts too.
        assert_eq!(order("Bob", &[("d", "Bob"), ("e", "Cy"), ("f", "Dee")]), "edf");
        assert_eq!(order("Zed", &[("d", "Bob"), ("e", "Cy"), ("f", "Dee")]), "def");
    }

    #[test]
    fn a_track_that_was_passed_over_is_played_in_the_end() {
        let tempos = [("x", 140.0), ("b", 125.0), ("c", 125.0), ("d", 125.0), ("e", 125.0), ("f", 125.0)];
        let made: Vec<Track> = tempos.iter().map(|(id, _)| track(id, id)).collect();
        let current = track("now", "now");
        let solved = |passed: u32| -> String {
            let slots: Vec<Slot> = made
                .iter()
                .zip(tempos)
                .enumerate()
                .map(|(place, (track, (_, bpm)))| Slot { track, shape: Some(at(bpm)), radio: place as u64, passed: if place == 0 { passed } else { 0 }, fixed: false })
                .collect();
            solve(&mut Table::default(), (&current, Some(at(125.0))), &[], &slots).into_iter().map(|index| tempos[index].0).collect()
        };
        assert_eq!(solved(0), "bcdefx");
        assert_eq!(solved(1), "bcdefx", "held back once more");
        assert!(solved(6).starts_with('x'), "but not for ever: {}", solved(6));
    }

    #[test]
    fn putting_tracks_in_order_takes_no_time() {
        let made: Vec<Track> = (0..MOST).map(|index| track(&format!("t{index}"), &format!("Artist {}", index % 4))).collect();
        let slots: Vec<Slot> = made
            .iter()
            .enumerate()
            .map(|(place, track)| Slot { track, shape: Some(loud(118.0 + (place * 7 % 10) as f64 * 2.3, -9.0 + (place % 3) as f64)), radio: place as u64, passed: 0, fixed: false })
            .collect();
        let current = track("now", "now");
        let mut table = Table::default();
        // (The best of a few: other tests run beside this one, and the first
        // time gets the table from the system.)
        let mut timed = |slots: &[Slot]| {
            let mut best = (Duration::MAX, Vec::new());
            for _ in 0..5 {
                let started = Instant::now();
                let order = solve(&mut table, (&current, Some(at(125.0))), &[], slots);
                best = (best.0.min(started.elapsed()), order);
            }
            best
        };
        let (took, order) = timed(&slots);
        let (window, _) = timed(&slots[..WINDOW]);
        let mut all = order.clone();
        all.sort_unstable();
        assert_eq!(all, (0..MOST).collect::<Vec<_>>(), "every track once");
        eprintln!("put in order: {WINDOW} tracks in {:.2} ms, {MOST} in {:.2} ms", window.as_secs_f64() * 1e3, took.as_secs_f64() * 1e3);
        // The engine's tick is 20 ms. (A debug build is some twenty times
        // slower than the app.)
        assert!(window < Duration::from_millis(if cfg!(debug_assertions) { 200 } else { 10 }), "{window:?}");
    }

    /// The analyses of a folder of songs, as the engine is given them.
    struct Analysed(HashMap<String, Shape>);

    impl Services for Analysed {
        fn start(&self, _seed: DjSeed) -> std::sync::mpsc::Receiver<Result<DjSession, String>> {
            std::sync::mpsc::channel().1
        }
        fn refill(&self, _request: kinora_core::dj::RadioRequest) -> std::sync::mpsc::Receiver<Result<kinora_core::dj::RadioPage, String>> {
            std::sync::mpsc::channel().1
        }
        fn prepare(&self, _video_id: &str) -> std::sync::mpsc::Receiver<Result<String, String>> {
            std::sync::mpsc::channel().1
        }
        fn track_beats(&self, _video_id: &str, _uri: &str, _entry: bool, _length: Option<f64>) -> std::sync::mpsc::Receiver<Option<kinora_core::beats::TrackBeats>> {
            std::sync::mpsc::channel().1
        }
        fn grid_of(&self, _uri: &str, _start: f64, _seconds: f64, _near: Option<f64>) -> std::sync::mpsc::Receiver<Option<kinora_core::beats::BeatGrid>> {
            std::sync::mpsc::channel().1
        }
        fn shape_of(&self, video_id: &str) -> Option<Shape> {
            self.0.get(video_id).copied()
        }
    }

    /// `KQ_SONGS=<folder with an order.txt, as dev/mixes.sh keeps> cargo test --release -- order_real_songs --nocapture`:
    /// the songs analysed, then played through as a radio in the listed
    /// order with the queue put in order as the engine does it: what each
    /// transition costs as listed, and as played (a dev check; no sound).
    #[test]
    fn order_real_songs() {
        use crate::analysis::{Analyser, Dirs, Phase};
        let Some(folder) = std::env::var_os("KQ_SONGS").map(std::path::PathBuf::from) else {
            return;
        };
        let Ok(listed) = std::fs::read_to_string(folder.join("order.txt")) else {
            return;
        };
        let cache = std::env::temp_dir().join(format!("kq-order-{}", std::process::id()));
        let dirs = Dirs::under(&cache);
        let analyser = Analyser::new(dirs.clone(), std::sync::Arc::new(crate::engine::decode::MpvDecoder));
        let mut shapes = HashMap::new();
        let mut tracks = Vec::new();
        for file in listed.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let id: String = file.chars().take(11).collect();
            analyser.submit(&id, &folder.join(file), None, true);
            let end = Instant::now() + Duration::from_secs(120);
            while !matches!(analyser.phase(&id), Phase::Done | Phase::Failed) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
            if let Some(found) = crate::structure::load(&dirs.structure, &id) {
                let shape = Shape { bpm: found.bpm, steady: found.steady, loudness: found.loudness, key: found.key, ..at(found.bpm) };
                shapes.insert(id.clone(), shape);
            }
            tracks.push(track(&id, &id));
        }
        let _ = std::fs::remove_dir_all(&cache);
        let say = |id: &str| {
            let Some(shape) = shapes.get(id) else {
                return format!("{id} not analysed");
            };
            let key = shape.key.map_or("?".to_owned(), |(key, margin)| format!("{}{}{}", key.camelot().0, key.camelot().1, if margin >= KEY_SURE { "" } else { "?" }));
            format!("{id} {:6.1} BPM{} {key:>4} {:5.1} LUFS", shape.bpm, if shape.is_steady() { " " } else { "~" }, shape.loudness.unwrap_or(f64::NAN))
        };
        let total = |ids: &[String]| ids.windows(2).map(|pair| cost(shapes.get(&pair[0]), shapes.get(&pair[1]))).sum::<f64>();
        let ids: Vec<String> = tracks.iter().map(|track| track.id.clone()).collect();
        println!("as listed (what each costs after the one before):");
        for (index, id) in ids.iter().enumerate() {
            println!("  {} {:5.2}", say(id), if index == 0 { 0.0 } else { cost(shapes.get(&ids[index - 1]), shapes.get(id)) });
        }
        println!("  in all {:.2}", total(&ids));

        let services = Analysed(shapes.clone());
        let page = kinora_core::dj::RadioPage { tracks, continuation: None, source: kinora_core::dj::RadioSource::Music, personal: false };
        let seed = DjSeed::Playlist { id: "PLsongs".to_owned(), title: None, shuffle: true };
        let mut session = DjSession::start(seed, kinora_core::dj::DjOptions { avoid_repeats: true, refill_below: 0 }, page);
        session.advance();
        let mut arranger = Arranger::default();
        let (mut played, mut now, mut slowest) = (Vec::new(), 10.0, Duration::ZERO);
        println!("as played:");
        while let Some(current) = session.current().map(|track| track.id.clone()) {
            println!("  {} {:5.2}", say(&current), played.last().map_or(0.0, |last: &String| cost(shapes.get(last), shapes.get(&current))));
            played.push(current);
            // (A track plays, and the next one is on the other deck by its end.)
            let started = Instant::now();
            arranger.arrange(&mut session, &services, false, now);
            slowest = slowest.max(started.elapsed());
            arranger.arrange(&mut session, &services, true, now + 5.0);
            now += 200.0;
            if session.advance().is_none() {
                break;
            }
        }
        println!("  in all {:.2}; the slowest ordering took {:.2} ms", total(&played), slowest.as_secs_f64() * 1e3);
        let mut sorted = (played.clone(), ids.clone());
        sorted.0.sort();
        sorted.1.sort();
        assert_eq!(sorted.0, sorted.1, "every song played once");
    }
}
