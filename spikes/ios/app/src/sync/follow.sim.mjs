#!/usr/bin/env node
// A guest's follower against a pretend engine and a pretend host, on a pretend clock (no phone, no
// network, no YouTube): `node --experimental-strip-types src/sync/follow.sim.mjs [-v]`.
// The engine takes its time to load and to seek and reports ten times a second with some jitter;
// the host plays, seeks, pauses, resumes and changes song. Fails when the guest is not in sync
// soon after each of those, or needed too many seeks to get there.
import assert from 'node:assert/strict';
import { Follower } from './follow.ts';

const verbose = process.argv.includes('-v');
let seed = 7;
const rand = () => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff);

function run({ loadTime, seekTime, jitter, name }) {
  const T0 = 1_800_000_000_000;
  let now = T0;
  const track = (id) => ({ id, title: id, artist: '', cover: null, duration: 240 });

  // The host: a position that runs with the clock.
  const host = { track: track('aaa'), base: 30, since: now, playing: true };
  const hostPos = () => (host.playing ? host.base + (now - host.since) / 1000 : host.base);
  const publish = () => ({ track: host.track, position: hostPos(), playing: host.playing, rate: 1, mixing: false, at: now });
  let state = null;
  let stateAt = 0;

  // The guest's engine.
  const eng = { trackId: null, phase: 'idle', base: 0, since: now, busyUntil: 0, pending: null };
  const engPos = () => (eng.phase === 'playing' && now >= eng.busyUntil ? eng.base + (now - Math.max(eng.since, eng.busyUntil)) / 1000 : eng.base);
  const settle = () => {
    if (eng.pending && now >= eng.busyUntil) {
      eng.pending();
      eng.pending = null;
    }
  };
  let seeks = 0;
  let loads = 0;
  const act = (a) => {
    if (verbose) console.log(((now - T0) / 1000).toFixed(2), a.do, a.seconds?.toFixed(2) ?? a.track?.id ?? '');
    if (a.do === 'load') {
      loads++;
      eng.trackId = a.track.id;
      eng.phase = 'starting';
      eng.base = 0;
      eng.busyUntil = now + loadTime;
      eng.pending = () => {
        eng.phase = 'playing';
        eng.since = now;
      };
    } else if (a.do === 'seek') {
      seeks++;
      // Silent while it seeks, then it plays on from the target.
      eng.base = a.seconds;
      eng.since = now;
      eng.busyUntil = now + seekTime;
    } else if (a.do === 'pause') {
      eng.base = engPos();
      eng.phase = 'paused';
    } else if (a.do === 'play') {
      eng.phase = 'playing';
      eng.since = now;
    }
  };

  const follower = new Follower();
  let last = { status: 'waiting', driftMs: null };
  const tick = (ms) => {
    for (let t = 0; t < ms; t += 100) {
      now += 100;
      settle();
      if ((now - T0) % 2000 === 0) {
        state = publish();
        stateAt = now;
      }
      const own = { trackId: eng.trackId, position: engPos() + (rand() - 0.5) * 2 * jitter, phase: eng.phase, at: now };
      last = follower.step(state, now - stateAt, own, now);
      last.actions.forEach(act);
    }
  };
  const change = (f) => {
    f();
    state = publish();
    stateAt = now;
  };
  const truth = () => (engPos() - hostPos()) * 1000;
  const check = (what, budget) => {
    assert.equal(last.status, host.playing ? 'synced' : 'paused', `${name}: ${what}: ${last.status}`);
    assert.ok(Math.abs(truth()) < 150, `${name}: ${what}: off by ${truth().toFixed(0)} ms`);
    assert.ok(seeks <= budget, `${name}: ${what}: ${seeks} seeks`);
    if (verbose) console.log(`  ${what}: ${truth().toFixed(0)} ms off, ${seeks} seeks, lead ${follower.lead.toFixed(2)}`);
    seeks = 0;
  };

  tick(16_000);
  check('joined mid-song', 3);
  tick(60_000);
  check('a minute later', 0);
  change(() => {
    host.base = 120;
    host.since = now;
  });
  tick(12_000);
  check('host seeked', 2);
  change(() => {
    host.base = hostPos();
    host.playing = false;
  });
  tick(4_000);
  check('host paused', 1);
  assert.equal(eng.phase, 'paused');
  change(() => {
    host.playing = true;
    host.since = now;
  });
  tick(12_000);
  check('host resumed', 2);
  change(() => {
    host.track = track('bbb');
    host.base = 0;
    host.since = now;
  });
  tick(16_000);
  check('next song', 3);
  assert.equal(loads, 2);
  // The host goes away: the guest keeps playing, and nothing is corrected.
  state = { ...state };
  for (let t = 0; t < 20_000; t += 100) {
    now += 100;
    const own = { trackId: eng.trackId, position: engPos(), phase: eng.phase, at: now };
    last = follower.step(state, now - stateAt, own, now);
    assert.equal(last.actions.length, 0);
  }
  assert.equal(last.status, 'away');
  console.log(`ok  ${name}`);
}

run({ name: 'quick phone', loadTime: 800, seekTime: 100, jitter: 0.01 });
run({ name: 'slow phone', loadTime: 4000, seekTime: 700, jitter: 0.03 });
run({ name: 'instant seeks', loadTime: 300, seekTime: 0, jitter: 0.02 });
