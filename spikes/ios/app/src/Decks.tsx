import {
  Canvas,
  Group,
  Line,
  PaintStyle,
  Picture,
  Rect,
  Skia,
  matchFont,
  vec,
  type SkCanvas,
  type SkFont,
  type SkPicture,
} from "@shopify/react-native-skia";
import { Image } from "expo-image";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import {
  Pressable,
  StyleSheet,
  Text,
  View,
  useWindowDimensions,
} from "react-native";
import {
  useDerivedValue,
  useFrameCallback,
  useSharedValue,
  type SharedValue,
} from "react-native-reanimated";
import * as Kinora from "../modules/kinora";
import type { Deck, Decks as DecksNow, Waveform } from "../modules/kinora";
import { Icon } from "./Icon";
import { clock, color } from "./theme";

// The desktop Decks view's inks.
const ink = {
  kick: "#ff5a36",
  body: "#ffb454",
  air: "#eef5ff",
  drop: "#ff5a36",
  outro: "#b9c4d2",
  entry: "#5cccff",
  matched: "#57db9f",
  section: {
    intro: "#5cccff",
    build: "#ffd166",
    drop: "#ff5a36",
    break: "#b388ff",
    outro: "#8b98a8",
  } as Record<string, string>,
};

const LANE = 100;
/** The whole track, under each lane. */
const WHOLE = 22;
const GAP = 4;
/** Where the playhead stands, as a share of the lane's width. */
const PLAYHEAD = 0.34;
const ZOOMS = [10, 16, 24, 36, 54];
/** Seconds of waveform in one recorded piece. Pieces off screen cost nothing to draw. */
const CHUNK = 8;
const POLL_MS = 150;

/** Where a deck's track is, for the lane to glide between readings on the UI thread. */
type Clock = {
  base: SharedValue<number>;
  at: SharedValue<number>;
  rate: SharedValue<number>;
  playing: SharedValue<boolean>;
};

function useClock(): Clock {
  return {
    base: useSharedValue(0),
    at: useSharedValue(0),
    rate: useSharedValue(1),
    playing: useSharedValue(false),
  };
}

/**
 * Both decks as they play: scrolling waveforms on their beat grids, sections, the fade, entry, drop
 * and outro, the whole track under each, and the mix between them.
 *
 * Fast by design: the positions go straight to the UI thread (no React render for them), each
 * lane is a recorded Skia picture that is only re-recorded when the waveform or the grid change,
 * and React renders at most when what is shown in words changes (about once a second).
 */
export const Decks = memo(function Decks() {
  const [now, setNow] = useState<DecksNow | null>(null);
  const [zoom, setZoom] = useState(2);
  const clocks = [useClock(), useClock()];
  const waves = useWaveforms(now);
  const { width: screen } = useWindowDimensions();
  const width = screen - 24;

  useEffect(() => {
    Kinora.watchDecks(true);
    let last = "";
    const tick = () => {
      const next = Kinora.decks();
      if (!next) return;
      const stamp = Date.now();
      next.decks.forEach((d, i) => {
        const c = clocks[i];
        if (!c) return;
        c.base.value = d.position;
        c.at.value = stamp;
        c.rate.value = d.rate;
        c.playing.value = d.state === "playing";
      });
      // Render only when the words or the pictures change: positions to the second, gains coarsely.
      const key = JSON.stringify({
        ...next,
        mix: Math.round(next.mix * 50),
        fader: next.fader == null ? null : Math.round(next.fader * 50),
        decks: next.decks.map((d) => ({
          ...d,
          position: Math.floor(d.position),
          gain: Math.round(d.gain * 20),
        })),
      });
      if (key !== last) {
        last = key;
        setNow(next);
      }
    };
    tick();
    const timer = setInterval(tick, POLL_MS);
    return () => {
      clearInterval(timer);
      Kinora.watchDecks(false);
    };
  }, []);

  const pps = ZOOMS[zoom];
  const decks = now?.decks ?? [];
  if (decks.length !== 2) {
    return <Text style={styles.waiting}>Waiting for the decks…</Text>;
  }
  return (
    <View style={styles.root}>
      <DeckHead deck={decks[0]} name="A" />
      <Lane
        deck={decks[0]}
        wave={waves[decks[0].track?.id ?? ""]}
        pps={pps}
        clock={clocks[0]}
        width={width}
        second={false}
      />
      <Mix now={now!} />
      <Lane
        deck={decks[1]}
        wave={waves[decks[1].track?.id ?? ""]}
        pps={pps}
        clock={clocks[1]}
        width={width}
        second
      />
      <DeckHead deck={decks[1]} name="B" />
      <View style={styles.zoomRow}>
        <Pressable
          hitSlop={10}
          onPress={() => setZoom((z) => Math.max(0, z - 1))}
          style={styles.zoom}
        >
          <Icon name="minus.magnifyingglass" size={16} tint={color.dim} />
        </Pressable>
        <Text style={styles.legend}>
          <Text style={{ color: ink.kick }}>■</Text> kick{" "}
          <Text style={{ color: ink.body }}>■</Text> body{" "}
          <Text style={{ color: ink.air }}>■</Text> air{"\n"}
          {Object.entries(ink.section).map(([kind, tint]) => (
            <Text key={kind}>
              <Text style={{ color: tint }}>▬</Text> {kind}
              {"  "}
            </Text>
          ))}
        </Text>
        <Pressable
          hitSlop={10}
          onPress={() => setZoom((z) => Math.min(ZOOMS.length - 1, z + 1))}
          style={styles.zoom}
        >
          <Icon name="plus.magnifyingglass" size={16} tint={color.dim} />
        </Pressable>
      </View>
    </View>
  );
});

/** Fetches each deck's waveform: once it grew by a few seconds, and when it is whole. */
function useWaveforms(now: DecksNow | null): Record<string, Waveform> {
  const [waves, setWaves] = useState<Record<string, Waveform>>({});
  const busy = useRef<Record<string, boolean>>({});
  const got = useRef<
    Record<string, { at: number; seconds: number; whole: boolean }>
  >({});
  const decks = now?.decks ?? [];
  useEffect(() => {
    const ids = decks
      .map((d) => d.track?.id)
      .filter((id): id is string => !!id);
    for (const deck of decks) {
      const id = deck.track?.id;
      if (!id || busy.current[id] || deck.wave_seconds <= 0) continue;
      const had = got.current[id];
      const whole = deck.wave === "whole";
      const due =
        !had ||
        (whole && !had.whole) ||
        (deck.wave_seconds - had.seconds >= 10 && Date.now() - had.at >= 4000);
      if (!due) continue;
      busy.current[id] = true;
      got.current[id] = { at: Date.now(), seconds: deck.wave_seconds, whole };
      Kinora.waveform(id).then((wave) => {
        busy.current[id] = false;
        if (wave && wave.count > 0) setWaves((w) => ({ ...w, [id]: wave }));
      });
    }
    // Keep the two on the decks only.
    setWaves((w) => {
      const keys = Object.keys(w);
      if (keys.every((k) => ids.includes(k))) return w;
      for (const k of Object.keys(got.current))
        if (!ids.includes(k)) delete got.current[k];
      return Object.fromEntries(
        keys.filter((k) => ids.includes(k)).map((k) => [k, w[k]]),
      );
    });
  }, [now]);
  return waves;
}

const DeckHead = memo(function DeckHead({
  deck,
  name,
}: {
  deck: Deck;
  name: string;
}) {
  const t = deck.track;
  const bpm = deck.grid?.bpm ? deck.grid.bpm * deck.rate : deck.analysis?.bpm;
  const stretch = (deck.rate - 1) * 100;
  const heard = deck.role === "live" || deck.role === "outgoing";
  return (
    <View style={styles.head}>
      <View style={[styles.badge, heard && styles.badgeOn]}>
        <Text style={[styles.badgeText, heard && { color: color.bg }]}>
          {name}
        </Text>
      </View>
      {t?.cover ? (
        <Image source={t.cover} style={styles.headCover} contentFit="cover" />
      ) : (
        <View style={styles.headCover} />
      )}
      <View style={{ flex: 1 }}>
        <Text style={styles.headTitle} numberOfLines={1}>
          {t ? t.title : "Empty"}
        </Text>
        <Text style={styles.headSub} numberOfLines={1}>
          {t
            ? `${roleName(deck.role)} · ${clock(deck.position)} / ${clock(deck.duration)}${waveNote(deck)}`
            : " "}
        </Text>
      </View>
      <View style={styles.headRight}>
        <Text style={styles.bpm}>
          {bpm ? bpm.toFixed(1) : deck.beats_pending ? "…" : "–"}
        </Text>
        <Text style={styles.headSub}>
          {Math.abs(stretch) >= 0.05
            ? `${stretch > 0 ? "+" : ""}${stretch.toFixed(1)}%`
            : "BPM"}
        </Text>
      </View>
    </View>
  );
});

function roleName(role: string): string {
  return (
    (
      {
        live: "Playing",
        outgoing: "Going out",
        incoming: "Coming in",
        next: "Next",
        idle: "Idle",
      } as Record<string, string>
    )[role] ?? role
  );
}

function waveNote(deck: Deck): string {
  switch (deck.wave) {
    case "decoding":
      return ` · reading ${Math.round(deck.wave_seconds)} s`;
    case "failed":
      return " · no waveform";
    case "no-stream":
      return " · no stream yet";
    case "too-long":
      return " · too long to draw";
    case "metered":
      return " · no waveform on a metered network";
    default:
      return "";
  }
}

const bpmText = (v: number | null | undefined) => (v ? v.toFixed(1) : "–");
const percent = (v: number) =>
  `${v >= 0 ? "+" : "−"}${Math.abs(v * 100).toFixed(1)} %`;

/** Between the lanes, as on the desktop: when the next mix comes, what the DJ makes of the two tempos, the crossfader. */
const Mix = memo(function Mix({ now }: { now: DecksNow }) {
  const [a, b] = now.decks;
  const out =
    [a, b].find((d) => d.role === "live" || d.role === "outgoing") ?? a;
  const inc = [a, b].find((d) => d !== out && d.track) ?? null;
  const outName = out.track?.title ?? "A";
  const inName = inc?.track?.title ?? "the next one";
  const sync = (inc?.sync ?? { kind: "none" }) as Kinora.SyncView;
  const fading = now.phase === "mixing";
  const until =
    out.role === "live" && inc?.role === "next" && out.fade
      ? Math.max(0, (out.fade[0] - out.position) / Math.max(0.05, out.rate))
      : -1;
  const { beat } = now;

  const status = fading
    ? `MIXING INTO ${inName.toUpperCase()}`
    : until >= 0
      ? `NEXT MIX IN ${clock(until)}`
      : now.phase === "paused"
        ? "PAUSED"
        : "NO MIX PLANNED";

  let verdict = inc ? "No next track yet" : "Nothing is playing";
  let detail = "";
  switch (sync.kind) {
    case "matched": {
      verdict = sync.forecast ? "Will match" : "Beats matched";
      const times =
        sync.multiple === 2
          ? ", counted double"
          : sync.multiple === 0.5
            ? ", counted at half"
            : "";
      detail = `${sync.forecast ? "Will play" : "Plays"} ${percent(sync.rate - 1)}: ${bpmText(beat.bpm_in)} to ${bpmText(beat.bpm_out)} BPM${times}`;
      break;
    }
    case "too-far":
      verdict = "Too far apart";
      detail = `${bpmText(beat.bpm_out)} and ${bpmText(beat.bpm_in)} BPM are ${Math.abs(sync.stretch * 100).toFixed(0)} % apart. Plain crossfade.`;
      break;
    case "out-of-range":
      verdict = "Tempo out of range";
      detail = `${bpmText(sync.bpm)} BPM cannot be matched. Plain crossfade.`;
      break;
    case "no-beat-in":
      verdict = "No clear beat in the next one";
      detail = "Nothing steady to line up. Plain crossfade.";
      break;
    case "no-beat-out":
      verdict = "No clear beat in this one";
      detail = "Nothing steady to line up. Plain crossfade.";
      break;
    case "off":
      verdict = "Match Beats is off";
      detail = "Plain crossfade, each track at its own tempo.";
      break;
    case "cut":
      verdict = "Cut, no crossfade";
      break;
    case "pending":
      verdict = fading ? "Waiting for the beats" : "Reading the beats";
      break;
    case "late":
      verdict = "The beats came too late";
      detail = "Plain crossfade.";
      break;
    case "out-gone":
      verdict = `${outName} ended first`;
      detail = "Plain crossfade.";
      break;
  }
  const matched = sync.kind === "matched";
  const tone = matched
    ? ink.matched
    : sync.kind === "pending" || sync.kind === "none"
      ? color.dim
      : color.amber;
  const fader = now.fader ?? (b.role === "live" ? 1 : 0);
  return (
    <View style={styles.mix}>
      <View style={styles.mixTop}>
        <Text
          style={[styles.mixStatus, fading && { color: color.amber }]}
          numberOfLines={1}
        >
          {status}
        </Text>
        {fading && beat.matched && beat.error_ms != null ? (
          <Text
            style={[
              styles.mixStatus,
              {
                color:
                  Math.abs(beat.error_ms) <= 12 ? ink.matched : color.amber,
              },
            ]}
          >
            {beat.error_ms >= 0 ? "+" : ""}
            {beat.error_ms.toFixed(0)} ms
          </Text>
        ) : null}
      </View>
      <View style={styles.mixTop}>
        <Text style={styles.mixSide}>A</Text>
        <View style={styles.fader}>
          <View style={[styles.faderFill, { width: `${fader * 100}%` }]} />
          <View style={[styles.faderKnob, { left: `${fader * 100}%` }]} />
        </View>
        <Text style={styles.mixSide}>B</Text>
        <Text style={[styles.verdict, { color: tone }]} numberOfLines={1}>
          {verdict}
        </Text>
      </View>
      {detail ? (
        <Text style={styles.detail} numberOfLines={2}>
          {detail}
        </Text>
      ) : null}
    </View>
  );
});

// ------------------------------------------------------------------ drawing

let fonts: { tag: SkFont; section: SkFont } | null = null;
function font() {
  fonts ??= {
    tag: matchFont({
      fontFamily: "Helvetica",
      fontSize: 9,
      fontWeight: "bold",
    }),
    section: matchFont({
      fontFamily: "Helvetica",
      fontSize: 10,
      fontWeight: "bold",
    }),
  };
  return fonts;
}

function paint(hex: string, alpha = 1, stroke = 0) {
  const p = Skia.Paint();
  p.setAntiAlias(true);
  p.setColor(Skia.Color(hex));
  p.setAlphaf(alpha);
  if (stroke > 0) {
    p.setStyle(PaintStyle.Stroke);
    p.setStrokeWidth(stroke);
  }
  return p;
}

/** One column per `1 / pps` seconds: the three bands' half-heights, or null where not known yet. */
function columnsOf(wave: Waveform, pps: number, from: number, to: number) {
  const perColumn = wave.perSecond / pps;
  const b = wave.bins;
  const half = LANE / 2 - 2;
  const out: { c: number; air: number; body: number; kick: number }[] = [];
  let known = true;
  for (let c = from; c < to; c++) {
    const i0 = Math.floor(c * perColumn);
    const i1 = Math.max(i0 + 1, Math.floor((c + 1) * perColumn));
    if (i0 >= wave.count) {
      known = false;
      break;
    }
    let amp = 0,
      low = 0,
      mid = 0,
      n = 0;
    for (let i = i0; i < Math.min(i1, wave.count); i++) {
      const a = b[i * 4];
      if (a === 0) {
        known = false;
        continue;
      }
      if (a > amp) amp = a;
      low += b[i * 4 + 1];
      mid += b[i * 4 + 2];
      n++;
    }
    if (n === 0) continue;
    const peak = (amp / 255) * half;
    // (Bands are curved so loud bass reads as the kick, not as the whole song.)
    out.push({
      c,
      air: peak,
      body: peak * Math.pow(Math.max(mid, low * 0.6) / n / 255, 1.6),
      kick: peak * Math.pow(low / n / 255, 2.4),
    });
  }
  return { out, known };
}

type Grid = {
  period: number;
  first: number;
  downbeat: number;
  phrase: number;
} | null;

function gridOf(deck: Deck): Grid {
  const g = deck.grid;
  if (!g || !(g.bpm > 30)) return null;
  const period = 60 / g.bpm;
  const downbeat = deck.analysis?.bars_sure ? deck.analysis.downbeat : g.anchor;
  return {
    period,
    first: g.anchor - Math.floor(g.anchor / period) * period,
    downbeat,
    phrase: deck.analysis?.phrase_bars || 8,
  };
}

/** One piece of CHUNK seconds: its beat and bar lines, then the waveform's three bands. */
function recordChunk(
  k: number,
  wave: Waveform | undefined,
  pps: number,
  grid: Grid,
  duration: number,
): { picture: SkPicture; known: boolean } {
  const x0 = k * CHUNK * pps;
  const w = CHUNK * pps;
  const recorder = Skia.PictureRecorder();
  const canvas = recorder.beginRecording(Skia.XYWHRect(x0, 0, w, LANE));
  let known = true;
  if (grid) {
    const beats = Skia.PathBuilder.Make();
    const bars = Skia.PathBuilder.Make();
    const phrases = Skia.PathBuilder.Make();
    const t0 = k * CHUNK;
    const t1 = Math.min(duration, t0 + CHUNK);
    let t =
      grid.first + Math.ceil((t0 - grid.first) / grid.period) * grid.period;
    for (; t < t1; t += grid.period) {
      const n = Math.round((t - grid.downbeat) / grid.period);
      const bar = ((n % 4) + 4) % 4 === 0;
      const phrase =
        bar && (((n / 4) % grid.phrase) + grid.phrase) % grid.phrase === 0;
      const into = phrase ? phrases : bar ? bars : beats;
      const x = Math.round(t * pps) + 0.5;
      into.moveTo(x, 0);
      into.lineTo(x, LANE);
    }
    canvas.drawPath(beats.build(), paint("#ffffff", 0.07, 1));
    canvas.drawPath(bars.build(), paint("#ffffff", 0.2, 1));
    canvas.drawPath(phrases.build(), paint("#ffffff", 0.4, 1));
  }
  if (wave) {
    const from = Math.floor(k * CHUNK * pps);
    const { out, known: whole } = columnsOf(
      wave,
      pps,
      from,
      from + Math.round(w),
    );
    known = whole || wave.whole;
    const mid = LANE / 2;
    let air = "",
      body = "",
      kick = "";
    const rect = (x: number, h: number) =>
      `M${x} ${(mid - h).toFixed(1)}h1v${(h * 2).toFixed(1)}h-1Z`;
    for (const col of out) {
      air += rect(col.c, col.air);
      if (col.body > 0.5) body += rect(col.c, col.body);
      if (col.kick > 0.5) kick += rect(col.c, col.kick);
    }
    const draw = (d: string, hex: string, alpha: number) => {
      const path = d ? Skia.Path.MakeFromSVGString(d) : null;
      if (path) canvas.drawPath(path, paint(hex, alpha));
    };
    draw(air, ink.air, 0.5);
    draw(body, ink.body, 0.9);
    draw(kick, ink.kick, 1);
  } else {
    known = false;
  }
  return { picture: recorder.finishRecordingAsPicture(), known };
}

/** A small label on the lane: filled when sure, hollow with a "?" when the analysis guessed. */
function tag(
  canvas: SkCanvas,
  x: number,
  y: number,
  label: string,
  hex: string,
  sure: boolean,
) {
  const f = font().tag;
  const text = sure ? label : `${label}?`;
  const w = f.measureText(text).width + 9;
  const r = Skia.RRectXY(Skia.XYWHRect(x, y, w, 14), 3, 3);
  if (sure) canvas.drawRRect(r, paint(hex));
  else {
    canvas.drawRRect(r, paint("#0b0c0f", 0.82));
    canvas.drawRRect(r, paint(hex, 0.7, 1));
  }
  canvas.drawText(text, x + 4.5, y + 10.5, paint(sure ? color.bg : hex), f);
}

/** What stands on the lane besides the waveform: the fade, sections, entry, mix, drop and outro. */
function recordMarks(
  deck: Deck,
  pps: number,
  second: boolean,
  duration: number,
): SkPicture {
  const recorder = Skia.PictureRecorder();
  const canvas = recorder.beginRecording(
    Skia.XYWHRect(-100, 0, duration * pps + 200, LANE),
  );
  const top = second ? LANE - 14 : 0;
  const inner = second ? 0 : LANE - 14;
  const fade = deck.fade;
  const heard = deck.role === "live" || deck.role === "outgoing";
  const tint = color.amber;
  if (fade)
    canvas.drawRect(
      Skia.XYWHRect(fade[0] * pps, 0, (fade[1] - fade[0]) * pps, LANE),
      paint(tint, 0.1),
    );
  for (const s of deck.analysis?.sections ?? []) {
    const hex = ink.section[s.kind];
    if (!hex) continue;
    const x = s.start * pps;
    const w = Math.max(1, (s.end - s.start) * pps);
    canvas.drawRect(
      Skia.XYWHRect(x, second ? LANE - 3 : 0, w, 3),
      paint(hex, 0.8),
    );
    canvas.drawRect(Skia.XYWHRect(x, 0, 1, LANE), paint(hex, 0.5));
    const name = s.kind.toUpperCase();
    const f = font().section;
    if (f.measureText(name).width + 10 < w)
      canvas.drawText(name, x + 5, second ? LANE - 26 : 28, paint(hex), f);
  }
  const line = (seconds: number, hex: string, sure: boolean) =>
    canvas.drawRect(
      Skia.XYWHRect(seconds * pps - (sure ? 1 : 0), 0, sure ? 2 : 1, LANE),
      paint(hex, sure ? 0.95 : 0.4),
    );
  if (deck.entry && deck.entry.start > 0) {
    line(deck.entry.start, ink.entry, true);
    tag(canvas, deck.entry.start * pps, top, "ENTRY", ink.entry, true);
  }
  if (fade && Math.abs(fade[0] - (deck.entry?.start ?? -1)) > 0.01) {
    line(fade[0], tint, true);
    tag(canvas, fade[0] * pps, top, heard ? "MIX OUT" : "MIX IN", tint, true);
  }
  const drop = deck.analysis?.drop;
  const outro = deck.analysis?.outro;
  if (drop != null && drop > 0) {
    line(drop, ink.drop, false);
    tag(canvas, drop * pps + 2, inner, "DROP", ink.drop, false);
  }
  if (outro != null && outro > 0) {
    line(outro, ink.outro, false);
    tag(canvas, outro * pps + 2, inner, "OUTRO", ink.outro, false);
  }
  return recorder.finishRecordingAsPicture();
}

/** The whole track fitted to the width: its loudness, sections, the fade, entry, drop and outro. */
function recordWhole(
  deck: Deck,
  wave: Waveform | undefined,
  width: number,
  duration: number,
): SkPicture {
  const recorder = Skia.PictureRecorder();
  const canvas = recorder.beginRecording(Skia.XYWHRect(0, 0, width, WHOLE));
  canvas.drawRect(Skia.XYWHRect(0, 0, width, WHOLE), paint(color.raised));
  const per = width / duration;
  if (wave) {
    const binsPer = (wave.perSecond * duration) / width;
    let air = "",
      body = "";
    const mid = WHOLE / 2;
    for (let x = 0; x < width; x++) {
      const i0 = Math.floor(x * binsPer);
      const i1 = Math.min(
        wave.count,
        Math.max(i0 + 1, Math.floor((x + 1) * binsPer)),
      );
      let amp = 0,
        low = 0,
        n = 0;
      for (let i = i0; i < i1; i++) {
        const a = wave.bins[i * 4];
        if (a === 0) continue;
        if (a > amp) amp = a;
        low += wave.bins[i * 4 + 1];
        n++;
      }
      if (n === 0) continue;
      const h = (amp / 255) * (mid - 1);
      const k = h * Math.pow(low / n / 255, 1.8);
      air += `M${x} ${(mid - h).toFixed(1)}h1v${(h * 2).toFixed(1)}h-1Z`;
      if (k > 0.4)
        body += `M${x} ${(mid - k).toFixed(1)}h1v${(k * 2).toFixed(1)}h-1Z`;
    }
    const a = air ? Skia.Path.MakeFromSVGString(air) : null;
    const b = body ? Skia.Path.MakeFromSVGString(body) : null;
    if (a) canvas.drawPath(a, paint(ink.air, 0.35));
    if (b) canvas.drawPath(b, paint(ink.body, 0.7));
  }
  for (const s of deck.analysis?.sections ?? []) {
    const hex = ink.section[s.kind];
    if (hex)
      canvas.drawRect(
        Skia.XYWHRect(
          s.start * per,
          WHOLE - 2,
          Math.max(1, (s.end - s.start) * per),
          2,
        ),
        paint(hex, 0.9),
      );
  }
  if (deck.fade)
    canvas.drawRect(
      Skia.XYWHRect(
        deck.fade[0] * per,
        0,
        Math.max(1, (deck.fade[1] - deck.fade[0]) * per),
        WHOLE,
      ),
      paint(color.amber, 0.3),
    );
  if (deck.entry && deck.entry.start > 0)
    canvas.drawRect(
      Skia.XYWHRect(deck.entry.start * per, 0, 1.5, WHOLE),
      paint(ink.entry),
    );
  const guess = (s: number | null | undefined, hex: string) => {
    if (s != null && s > 0)
      canvas.drawRect(Skia.XYWHRect(s * per, 0, 1, WHOLE), paint(hex, 0.6));
  };
  guess(deck.analysis?.drop, ink.drop);
  guess(deck.analysis?.outro, ink.outro);
  return recorder.finishRecordingAsPicture();
}

type Cache = {
  key: string;
  chunks: Map<number, { picture: SkPicture; known: boolean }>;
  wave?: Waveform;
};

const Lane = memo(function Lane({
  deck,
  wave,
  pps,
  clock: c,
  width,
  second,
}: {
  deck: Deck;
  wave: Waveform | undefined;
  pps: number;
  clock: Clock;
  width: number;
  second: boolean;
}) {
  const playhead = Math.round(width * PLAYHEAD);
  const duration = deck.duration ?? 0;
  const id = deck.track?.id ?? "";
  const grid = useMemo(
    () => gridOf(deck),
    [
      deck.grid?.bpm,
      deck.grid?.anchor,
      deck.analysis?.downbeat,
      deck.analysis?.bars_sure,
      deck.analysis?.phrase_bars,
    ],
  );
  const cache = useRef<Cache>({ key: "", chunks: new Map() });

  // The waveform and grid, a piece at a time; a piece already whole is never recorded again.
  const lane = useMemo(() => {
    if (!id || duration <= 0) return null;
    const key = `${id}|${pps}|${grid?.period}|${grid?.first}|${grid?.downbeat}|${grid?.phrase}`;
    if (cache.current.key !== key) cache.current = { key, chunks: new Map() };
    const chunks = cache.current.chunks;
    const count = Math.ceil(duration / CHUNK);
    const recorder = Skia.PictureRecorder();
    const canvas = recorder.beginRecording(
      Skia.XYWHRect(0, 0, duration * pps, LANE),
    );
    for (let k = 0; k < count; k++) {
      let piece = chunks.get(k);
      if (!piece || (!piece.known && wave !== cache.current.wave)) {
        piece = recordChunk(k, wave, pps, grid, duration);
        chunks.set(k, piece);
      }
      canvas.drawPicture(piece.picture);
    }
    cache.current.wave = wave;
    return recorder.finishRecordingAsPicture();
  }, [id, wave, pps, grid, duration]);

  const marks = useMemo(
    () =>
      id && duration > 0 ? recordMarks(deck, pps, second, duration) : null,
    [
      id,
      pps,
      second,
      duration,
      deck.fade?.[0],
      deck.fade?.[1],
      deck.entry?.start,
      deck.role,
      deck.analysis,
    ],
  );
  const whole = useMemo(
    () =>
      id && duration > 0 ? recordWhole(deck, wave, width, duration) : null,
    [
      id,
      wave,
      width,
      duration,
      deck.fade?.[0],
      deck.fade?.[1],
      deck.entry?.start,
      deck.analysis,
    ],
  );

  // The playhead glides between readings, at the deck's rate while it plays: all on the UI thread.
  const shown = useSharedValue(0);
  useFrameCallback(() => {
    "worklet";
    const ahead = c.playing.value
      ? ((Date.now() - c.at.value) / 1000) * c.rate.value
      : 0;
    shown.value = c.base.value + Math.min(ahead, 0.5);
  });
  const transform = useDerivedValue(() => [
    { translateX: playhead - shown.value * pps },
  ]);
  const wholeAt = useDerivedValue(() =>
    duration > 0 ? (shown.value / duration) * width : 0,
  );
  const windowX = useDerivedValue(() =>
    duration > 0 ? ((shown.value - playhead / pps) / duration) * width : 0,
  );
  const windowW = duration > 0 ? (width / pps / duration) * width : 0;
  const p1 = useDerivedValue(() => vec(wholeAt.value, WHOLE_Y));
  const p2 = useDerivedValue(() => vec(wholeAt.value, WHOLE_Y + WHOLE));
  const heard = deck.role === "live" || deck.role === "outgoing";

  return (
    <Canvas
      style={{
        width,
        height: LANE + GAP + WHOLE,
        alignSelf: "center",
        opacity: deck.track ? 1 : 0.4,
      }}
    >
      <Rect x={0} y={0} width={width} height={LANE} color={color.raised} />
      <Group clip={Skia.XYWHRect(0, 0, width, LANE)}>
        <Group transform={transform}>
          <Group opacity={heard ? 1 : 0.6}>
            {lane ? <Picture picture={lane} /> : null}
          </Group>
          {marks ? <Picture picture={marks} /> : null}
        </Group>
      </Group>
      <Line
        p1={vec(playhead, 0)}
        p2={vec(playhead, LANE)}
        color={color.text}
        strokeWidth={2}
      />
      <Group transform={[{ translateY: WHOLE_Y }]}>
        {whole ? <Picture picture={whole} /> : null}
        <Rect
          x={windowX}
          y={0}
          width={windowW}
          height={WHOLE}
          color="rgba(255,255,255,0.10)"
        />
      </Group>
      <Line p1={p1} p2={p2} color={color.text} strokeWidth={1.5} />
    </Canvas>
  );
});

const WHOLE_Y = LANE + GAP;

const styles = StyleSheet.create({
  root: { paddingTop: 8, gap: 6 },
  waiting: { color: color.faint, textAlign: "center", paddingTop: 60 },
  head: {
    flexDirection: "row",
    alignItems: "center",
    gap: 10,
    paddingHorizontal: 14,
    paddingVertical: 4,
  },
  badge: {
    width: 22,
    height: 22,
    borderRadius: 6,
    borderWidth: 1,
    borderColor: color.line,
    alignItems: "center",
    justifyContent: "center",
  },
  badgeOn: { backgroundColor: color.amber, borderColor: color.amber },
  badgeText: { color: color.dim, fontSize: 12, fontWeight: "800" },
  headCover: {
    width: 36,
    height: 36,
    borderRadius: 6,
    backgroundColor: color.raised,
  },
  headTitle: { color: color.text, fontSize: 14, fontWeight: "600" },
  headSub: { color: color.dim, fontSize: 11, fontVariant: ["tabular-nums"] },
  headRight: { alignItems: "flex-end" },
  bpm: {
    color: color.text,
    fontSize: 18,
    fontWeight: "700",
    fontVariant: ["tabular-nums"],
  },
  mix: { paddingHorizontal: 14, paddingVertical: 4, gap: 5 },
  mixTop: { flexDirection: "row", alignItems: "center", gap: 8 },
  mixStatus: {
    flex: 1,
    color: color.faint,
    fontSize: 10,
    fontWeight: "800",
    letterSpacing: 0.9,
    fontVariant: ["tabular-nums"],
  },
  mixSide: { color: color.faint, fontSize: 11, fontWeight: "800" },
  fader: { width: 90, height: 4, borderRadius: 2, backgroundColor: color.line },
  faderFill: {
    height: 4,
    borderRadius: 2,
    backgroundColor: "rgba(245,165,36,0.35)",
  },
  faderKnob: {
    position: "absolute",
    top: -5,
    width: 6,
    height: 14,
    marginLeft: -3,
    borderRadius: 2,
    backgroundColor: color.amber,
  },
  verdict: { flex: 1, fontSize: 14, fontWeight: "700", textAlign: "right" },
  detail: { color: color.dim, fontSize: 12, textAlign: "right" },
  zoomRow: {
    flexDirection: "row",
    alignItems: "center",
    paddingHorizontal: 14,
    paddingTop: 8,
    gap: 8,
  },
  zoom: {
    width: 32,
    height: 32,
    borderRadius: 16,
    backgroundColor: color.raised,
    alignItems: "center",
    justifyContent: "center",
  },
  legend: {
    flex: 1,
    color: color.faint,
    fontSize: 11,
    textAlign: "center",
    lineHeight: 16,
  },
});
