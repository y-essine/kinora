import { Share, StyleSheet, Text, View } from 'react-native';
import { Icon } from '../Icon';
import { Cover } from '../ui/Cover';
import { Mark } from '../ui/Mark';
import { Press } from '../ui/Press';
import { BARS, BLOBS, FLOW, RINGS, STRIPES } from '../ui/shader/shaders';
import { font, radius, space, type } from '../ui/tokens';
import { CountUp, fit, Note, Rise, Sticker, story } from './parts';
import type { StoryControls, StorySlide } from './Story';
import { count, dayLabel, hourLabel, shareText, span, STYLE_NAMES, type Period, type Recap } from './stats';

type Switch = { period: Period; pick: (p: Period) => void } | null;

/**
 * Kinora Wrapped's slides for a recap. With too little listened to (`recap.enough` false) the story is
 * the intro, where things stand, and a way out; a slide whose own part is missing (no mixes, one day
 * only) says what will fill it.
 */
export function recapSlides(r: Recap, periods: Switch): StorySlide[] {
  const intro: StorySlide = {
    key: 'intro',
    shader: FLOW,
    palette: ['#150A33', '#5B2CF5', '#FF4FA3', '#FFB547'],
    res: 0.34,
    render: () => <Intro r={r} periods={periods} />,
  };
  if (!r.enough)
    return [
      intro,
      { key: 'warming', shader: RINGS, palette: ['#0B0B0D', '#1D1D20', '#3A3A40', '#050505'], speed: 0.5, render: (c) => <Warming r={r} controls={c} /> },
    ];
  return [
    intro,
    { key: 'minutes', shader: RINGS, palette: ['#0E1407', '#C8FF2E', '#F3FFD0', '#050505'], render: () => <Minutes r={r} /> },
    { key: 'artist', shader: BLOBS, palette: ['#2A0612', '#FF3D6E', '#FF9DB5', '#5A0C2A'], render: () => <Artist r={r} /> },
    { key: 'songs', shader: FLOW, palette: ['#07060F', '#17113A', '#2E1C69', '#5A32A3'], speed: 0.6, res: 0.34, render: () => <Songs r={r} /> },
    { key: 'mixes', shader: BARS, palette: ['#0A1E4D', '#FF7A1A', '#FFD27A', '#12327A'], render: () => <Mixes r={r} /> },
    { key: 'busiest', shader: STRIPES, palette: ['#04141B', '#19C7B6', '#B8FFF4', '#0A3140'], render: () => <Busiest r={r} /> },
    { key: 'persona', shader: FLOW, palette: ['#030208', '#0C0820', '#1B0E3A', '#32145C'], speed: 0.35, res: 0.34, render: () => <PersonaSlide r={r} /> },
    { key: 'outro', shader: RINGS, palette: ['#16060A', '#FF2D3B', '#FFD6D9', '#050505'], speed: 0.7, render: (c) => <Outro r={r} controls={c} /> },
  ];
}

const yours = (r: Recap) => (r.period === 'month' ? `your ${r.label}` : 'your all-time');

function Intro({ r, periods }: { r: Recap; periods: Switch }) {
  const month = r.period === 'month';
  return (
    <View style={story.content}>
      <Rise>
        <Text style={[story.giant, { marginBottom: space.s }]}>{month ? r.label.slice(0, 3) : 'Ever'}</Text>
      </Rise>
      <Sticker bg="#FFFFFF" color="#150A33" size={34} i={1}>
        {month ? `Your ${r.label}` : 'Everything you'}
      </Sticker>
      <Sticker bg="#FFFFFF" color="#150A33" size={34} i={2}>
        {month ? 'in Kinora.' : 'played in Kinora.'}
      </Sticker>
      <View style={story.bottom}>
        {periods ? (
          <Rise i={4} style={styles.periods}>
            {(['month', 'all'] as const).map((p) => (
              <Press key={p} onPress={() => periods.pick(p)} haptic="select" hitSlop={6} style={[styles.period, periods.period === p && styles.periodOn]}>
                <Text style={[type.label, { color: periods.period === p ? '#0B0B0D' : 'rgba(255,255,255,0.8)' }]}>{p === 'month' ? 'This month' : 'All time'}</Text>
              </Press>
            ))}
          </Rise>
        ) : null}
        <Rise i={5}>
          <Text style={story.hint}>Tap to continue · hold to pause</Text>
        </Rise>
      </View>
    </View>
  );
}

function Minutes({ r }: { r: Recap }) {
  return (
    <View style={story.content}>
      <Sticker bg="#050505" color="#C8FF2E" i={0}>
        {r.period === 'month' ? 'This month you listened for' : 'You have listened for'}
      </Sticker>
      <Sticker bg="#C8FF2E" color="#050505" size={fit(count(r.minutes), 104, 4, 1)} i={1} style={{ marginTop: 6 }}>
        <CountUp to={r.minutes} format={count} />
      </Sticker>
      <Sticker bg="#050505" color="#F3FFD0" i={2} style={{ marginTop: 6 }}>
        minutes of music.
      </Sticker>
      <View style={story.bottom}>
        <Note i={4}>
          That is {count(r.plays)} plays of {count(r.tracks)} songs, over {r.days} {r.days === 1 ? 'day' : 'days'}.
        </Note>
      </View>
    </View>
  );
}

function Artist({ r }: { r: Recap }) {
  const a = r.topArtists[0];
  const [main, left, right] = a.covers;
  return (
    <View style={story.content}>
      <Sticker bg="#FF9DB5" color="#2A0612" i={0}>
        Your top artist
      </Sticker>
      <Sticker bg="#2A0612" color="#FF3D6E" size={fit(a.name, 64, 9, 2)} lines={2} i={1} style={{ marginTop: 6 }}>
        {a.name}
      </Sticker>
      <Rise i={3} style={styles.fan}>
        {left ? <Cover url={left} size={132} radius={radius.card} style={[styles.fanSide, { left: 6, transform: [{ rotate: '-7deg' }] }]} /> : null}
        {right ? <Cover url={right} size={132} radius={radius.card} style={[styles.fanSide, { right: 6, transform: [{ rotate: '7deg' }] }]} /> : null}
        {main ? <Cover url={main} size={176} radius={radius.card} style={styles.fanMain} /> : null}
      </Rise>
      <View style={story.bottom}>
        <Sticker bg="#FF9DB5" color="#2A0612" size={22} i={4}>
          {span(a.seconds)} together.
        </Sticker>
        <Sticker bg="#2A0612" color="#FF9DB5" size={22} i={5} style={{ marginTop: -space.s }}>
          {Math.round(a.share * 100)}% of everything you played.
        </Sticker>
      </View>
    </View>
  );
}

function Songs({ r }: { r: Recap }) {
  return (
    <View style={story.content}>
      <Sticker bg="#F4F2EE" color="#17113A" i={0}>
        {r.topTracks.length >= 5 ? 'Your top 5 songs' : 'Your top songs'}
      </Sticker>
      <View style={{ marginTop: space.l, gap: space.s }}>
        {r.topTracks.map((t, i) => (
          <Rise key={t.id} i={1 + i} style={[story.panel, styles.song]}>
            <Text style={styles.rank}>{i + 1}</Text>
            <Cover url={t.cover} size={52} radius={radius.tile} />
            <View style={{ flex: 1, gap: 2 }}>
              <Text numberOfLines={1} style={[type.body, { color: '#FFFFFF', fontSize: 16 }]}>
                {t.title}
              </Text>
              <Text numberOfLines={1} style={[type.caption, { color: 'rgba(255,255,255,0.66)', fontSize: 13 }]}>
                {t.artist}
              </Text>
            </View>
            <Text style={styles.plays}>{t.plays}×</Text>
          </Rise>
        ))}
      </View>
      {r.topTracks.length < 5 ? (
        <View style={story.bottom}>
          <Note i={7}>The list fills up to five as you play more songs.</Note>
        </View>
      ) : null}
    </View>
  );
}

function Mixes({ r }: { r: Recap }) {
  const m = r.mixes;
  if (m.n === 0)
    return (
      <View style={story.content}>
        <Sticker bg="#FFD27A" color="#0A2A66" i={0}>
          The DJ is waiting
        </Sticker>
        <Sticker bg="#0A2A66" color="#FFD27A" size={56} i={1} style={{ marginTop: 6 }}>
          No mixes yet.
        </Sticker>
        <View style={story.bottom}>
          <Note i={3}>Let one song run into the next: every transition the DJ makes for you is counted here.</Note>
        </View>
      </View>
    );
  const onBeat = Math.round((m.matched / m.n) * 100);
  return (
    <View style={story.content}>
      <Sticker bg="#FFD27A" color="#0A2A66" i={0}>
        The DJ mixed
      </Sticker>
      <Sticker bg="#0A2A66" color="#FFD27A" size={fit(count(m.n), 104, 4, 1)} i={1} style={{ marginTop: 6 }}>
        <CountUp to={m.n} format={count} />
      </Sticker>
      <Sticker bg="#FF7A1A" color="#0A2A66" i={2} style={{ marginTop: 6 }}>
        {m.n === 1 ? 'transition for you.' : 'transitions for you.'}
      </Sticker>
      <View style={story.bottom}>
        {m.style ? (
          <Sticker bg="#0A2A66" color="#FFFFFF" size={22} i={4}>
            Favourite style: {STYLE_NAMES[m.style]}
          </Sticker>
        ) : null}
        <Note i={5}>{onBeat >= 50 ? `${onBeat}% of them landed on the beat.` : `${m.matched} of them landed right on the beat.`}</Note>
      </View>
    </View>
  );
}

const PART_LINE: Record<Recap['daypart'], string> = {
  morning: 'Mornings are yours.',
  afternoon: 'Afternoons are yours.',
  evening: 'Evenings are yours.',
  night: 'The night is yours.',
};

function Busiest({ r }: { r: Recap }) {
  const top = Math.max(1, ...r.hours);
  return (
    <View style={story.content}>
      {r.busiest ? (
        <>
          <Sticker bg="#B8FFF4" color="#04141B" i={0}>
            Your busiest day was
          </Sticker>
          <Sticker bg="#04141B" color="#B8FFF4" size={44} lines={2} i={1} style={{ marginTop: 6 }}>
            {dayLabel(r.busiest.date)}
          </Sticker>
          <Sticker bg="#19C7B6" color="#04141B" i={2} style={{ marginTop: 6 }}>
            {span(r.busiest.seconds)} of music.
          </Sticker>
        </>
      ) : (
        <>
          <Sticker bg="#B8FFF4" color="#04141B" i={0}>
            You listen most in the
          </Sticker>
          <Sticker bg="#04141B" color="#B8FFF4" size={64} i={1} style={{ marginTop: 6 }}>
            {r.daypart}.
          </Sticker>
        </>
      )}
      <View style={story.bottom}>
        <Rise i={4} style={story.panel}>
          <Text style={[type.overline, { color: 'rgba(255,255,255,0.6)' }]}>Your day in music</Text>
          <View style={styles.hours}>
            {r.hours.map((s, h) => (
              <View key={h} style={styles.hourSlot}>
                <View style={[styles.hourBar, { height: `${Math.max(4, (s / top) * 100)}%`, backgroundColor: h === r.peakHour ? '#B8FFF4' : 'rgba(184,255,244,0.34)' }]} />
              </View>
            ))}
          </View>
          <View style={styles.hourLabels}>
            {[0, 6, 12, 18].map((h) => (
              <Text key={h} style={[type.micro, { color: 'rgba(255,255,255,0.55)', flex: 1 }]}>
                {hourLabel(h)}
              </Text>
            ))}
          </View>
          <Text style={[type.body, { color: '#FFFFFF', marginTop: space.m }]}>
            You peak around {hourLabel(r.peakHour)}. {PART_LINE[r.daypart]}
          </Text>
        </Rise>
        {r.busiest ? null : <Note i={5}>One day of listening so far: your busiest day shows up after a few more.</Note>}
      </View>
    </View>
  );
}

function PersonaSlide({ r }: { r: Recap }) {
  const stats: [string, string][] = [
    ['Minutes', count(r.minutes)],
    ['Songs', count(r.tracks)],
    ['Mixes', count(r.mixes.n)],
  ];
  return (
    <View style={[story.content, { justifyContent: 'center' }]}>
      <Rise i={0} style={[story.panel, styles.persona]}>
        <View style={styles.personaTop}>
          <Text style={[type.overline, { color: 'rgba(255,255,255,0.6)' }]}>Your DJ persona</Text>
          <Text style={[type.overline, { color: 'rgba(255,255,255,0.6)' }]}>{r.label}</Text>
        </View>
        <View style={styles.personaMark}>
          <Mark size={132} left="#5B2CF5" right="#FF4FA3" lens="#FFFFFF" />
        </View>
        <Text style={[styles.personaLabel, { fontSize: fit(r.persona.label, 46, 8, 2) }]}>{r.persona.label}</Text>
        <Text style={styles.personaWhy}>{r.persona.why}</Text>
        <View style={styles.personaStats}>
          {stats.map(([k, v]) => (
            <View key={k} style={{ flex: 1 }}>
              <Text style={styles.statValue}>{v}</Text>
              <Text style={[type.caption, { color: 'rgba(255,255,255,0.55)' }]}>{k}</Text>
            </View>
          ))}
        </View>
      </Rise>
    </View>
  );
}

function Outro({ r, controls }: { r: Recap; controls: StoryControls }) {
  const lines: [string, string][] = [
    ['Listened', `${count(r.minutes)} min`],
    ['Top artist', r.topArtists[0]?.name ?? ''],
    ['Top song', r.topTracks[0]?.title ?? ''],
    ['Mixed by the DJ', count(r.mixes.n)],
    ['Persona', r.persona.label],
  ];
  return (
    <View style={story.content}>
      <Sticker bg="#FFD6D9" color="#16060A" size={34} i={0}>
        That was
      </Sticker>
      <Sticker bg="#16060A" color="#FF2D3B" size={34} i={1}>
        {yours(r)}.
      </Sticker>
      <Rise i={2} style={[story.panel, { marginTop: space.xl, gap: space.m }]}>
        {lines.map(([k, v]) => (
          <View key={k} style={styles.line}>
            <Text style={[type.bodyMedium, { color: 'rgba(255,255,255,0.6)' }]}>{k}</Text>
            <Text numberOfLines={1} style={[type.body, { color: '#FFFFFF', flex: 1, textAlign: 'right' }]}>
              {v}
            </Text>
          </View>
        ))}
      </Rise>
      <View style={story.bottom}>
        <Rise i={4} style={styles.actions}>
          <Press
            onPress={() => {
              Share.share({ message: shareText(r) }).catch(() => {});
            }}
            haptic="light"
            style={[styles.button, styles.primary]}
            accessibilityLabel="Share"
          >
            <Icon name="square.and.arrow.up" size={16} tint="#0B0B0D" weight="bold" />
            <Text style={[type.body, { color: '#0B0B0D', fontFamily: font.bold }]}>Share</Text>
          </Press>
          <Press onPress={controls.replay} haptic="select" style={[styles.button, styles.ghost]} accessibilityLabel="Replay">
            <Icon name="arrow.counterclockwise" size={16} tint="#FFFFFF" weight="bold" />
            <Text style={[type.body, { color: '#FFFFFF', fontFamily: font.bold }]}>Replay</Text>
          </Press>
        </Rise>
      </View>
    </View>
  );
}

/** Too little listened to for a recap: where things stand, and what will show up. */
function Warming({ r, controls }: { r: Recap; controls: StoryControls }) {
  const nothing = r.seconds < 30;
  const need = 10 * 60;
  return (
    <View style={story.content}>
      <Sticker bg="#F4F2EE" color="#0B0B0D" size={34} i={0}>
        {nothing ? 'Nothing to wrap' : 'Still warming'}
      </Sticker>
      <Sticker bg="#0B0B0D" color="#F4F2EE" size={34} i={1}>
        {nothing ? 'yet.' : 'up.'}
      </Sticker>
      <Rise i={2} style={[story.panel, { marginTop: space.xl, gap: space.m }]}>
        <Text style={[type.body, { color: '#FFFFFF', lineHeight: 22 }]}>
          {nothing
            ? 'Wrapped counts what you play on this phone from now on.'
            : `${span(r.seconds)} and ${r.plays} ${r.plays === 1 ? 'play' : 'plays'} so far${r.period === 'month' ? ' this month' : ''}.`}
        </Text>
        <View style={styles.meter}>
          <View style={[styles.meterFill, { width: `${Math.max(3, Math.min(100, (r.seconds / need) * 100))}%` }]} />
        </View>
        <Text style={[type.bodyMedium, { color: 'rgba(255,255,255,0.66)', lineHeight: 21 }]}>
          Keep listening: after about ten minutes and a handful of songs, your top artist, your top songs, the DJ's mixes and your DJ persona
          show up here.
        </Text>
      </Rise>
      <View style={story.bottom}>
        <Rise i={4} style={styles.actions}>
          <Press onPress={controls.close} haptic="light" style={[styles.button, styles.primary]} accessibilityLabel="Keep listening">
            <Text style={[type.body, { color: '#0B0B0D', fontFamily: font.bold }]}>Keep listening</Text>
          </Press>
        </Rise>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  periods: {
    flexDirection: 'row',
    alignSelf: 'flex-start',
    padding: 3,
    borderRadius: radius.pill,
    backgroundColor: 'rgba(0,0,0,0.4)',
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: 'rgba(255,255,255,0.18)',
  },
  period: { paddingHorizontal: space.l, height: 34, borderRadius: radius.pill, justifyContent: 'center' },
  periodOn: { backgroundColor: '#F4F2EE' },
  fan: { height: 190, marginTop: space.xxl, alignItems: 'center', justifyContent: 'center' },
  fanSide: { position: 'absolute', top: 30, boxShadow: '0 10px 24px rgba(0,0,0,0.5)' },
  fanMain: { boxShadow: '0 14px 32px rgba(0,0,0,0.6)' },
  song: { flexDirection: 'row', alignItems: 'center', gap: space.m, padding: space.s, paddingRight: space.l, borderRadius: radius.button },
  rank: { width: 26, textAlign: 'center', color: '#FFFFFF', fontFamily: font.heavy, fontSize: 22, fontVariant: ['tabular-nums'] },
  plays: { color: 'rgba(255,255,255,0.8)', fontFamily: font.bold, fontSize: 14, fontVariant: ['tabular-nums'] },
  hours: { flexDirection: 'row', alignItems: 'flex-end', height: 84, gap: 3, marginTop: space.m },
  hourSlot: { flex: 1, height: '100%', justifyContent: 'flex-end' },
  hourBar: { borderRadius: 2 },
  hourLabels: { flexDirection: 'row', marginTop: space.s },
  persona: { padding: space.xl, gap: space.s },
  personaTop: { flexDirection: 'row', justifyContent: 'space-between' },
  personaMark: { alignItems: 'center', paddingVertical: space.huge },
  personaLabel: { color: '#FFFFFF', fontFamily: font.heavy, letterSpacing: -1.4 },
  personaWhy: { color: 'rgba(255,255,255,0.82)', fontFamily: font.medium, fontSize: 15, lineHeight: 21 },
  personaStats: {
    flexDirection: 'row',
    marginTop: space.m,
    paddingTop: space.m,
    borderTopWidth: StyleSheet.hairlineWidth,
    borderTopColor: 'rgba(255,255,255,0.2)',
  },
  statValue: { color: '#FFFFFF', fontFamily: font.heavy, fontSize: 21, letterSpacing: -0.4, fontVariant: ['tabular-nums'] },
  line: { flexDirection: 'row', alignItems: 'center', gap: space.l },
  actions: { flexDirection: 'row', gap: space.m },
  button: { flex: 1, height: 50, borderRadius: radius.button, flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: space.s },
  primary: { backgroundColor: '#F4F2EE' },
  ghost: { backgroundColor: 'rgba(0,0,0,0.4)', borderWidth: StyleSheet.hairlineWidth, borderColor: 'rgba(255,255,255,0.3)' },
  meter: { height: 6, borderRadius: 3, backgroundColor: 'rgba(255,255,255,0.14)', overflow: 'hidden' },
  meterFill: { height: 6, borderRadius: 3, backgroundColor: '#F4F2EE' },
});
