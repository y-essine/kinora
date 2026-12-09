import Constants from 'expo-constants';
import type { SymbolViewProps } from 'expo-symbols';
import { StyleSheet, Text, View } from 'react-native';
import { currentUser } from '../api/client';
import { Icon } from '../Icon';
import { Press } from '../ui/Press';
import { BLOBS, FLOW, RINGS, STRIPES, type Palette } from '../ui/shader/shaders';
import { font, radius, space, type } from '../ui/tokens';
import { Note, Rise, Sticker, story } from './parts';
import type { StoryControls, StorySlide } from './Story';

/**
 * What this version brought, one slide a feature. When these change, bump WHATS_NEW_ID (open.ts) so
 * every phone is shown them once.
 */
type Feature = {
  key: string;
  icon: SymbolViewProps['name'];
  title: [string, string?];
  body: string;
  points?: string[];
  shader: string;
  palette: Palette;
  /** Sticker colours: [block, text] for the first line, and for the second. */
  ink: [string, string, string, string];
  res?: number;
  speed?: number;
};

const FEATURES: Feature[] = [
  {
    key: 'sheet',
    icon: 'chevron.up',
    title: ['A player that', 'follows your finger.'],
    body: 'Drag the mini player up and the player comes with it. Drag down from any page to put it away.',
    points: ['Swipe between Playing, Lyrics and Decks', 'Closes from the cover, the record or the header'],
    shader: BLOBS,
    palette: ['#0B1030', '#4C6BFF', '#A9B8FF', '#1A1F5C'],
    ink: ['#A9B8FF', '#0B1030', '#0B1030', '#A9B8FF'],
  },
  {
    key: 'dj',
    icon: 'slider.horizontal.3',
    title: ['The DJ shows', 'its hand.'],
    body: 'A DJ card on the player says how the next mix will go. Blend over 4 bars is the new default, marked Recommended.',
    points: ['Mid-mix, the screen hands over to the incoming song', 'Its cover, colours and lyrics arrive with the bass'],
    shader: STRIPES,
    palette: ['#1B0B2E', '#C8FF2E', '#F3FFD0', '#3B1A6B'],
    ink: ['#C8FF2E', '#1B0B2E', '#1B0B2E', '#C8FF2E'],
  },
  {
    key: 'library',
    icon: 'heart.fill',
    title: ['Liked songs and', 'your own playlists.'],
    body: 'Heart a song, build playlists, reorder them. With a Kinora account they sync to your other devices.',
    points: ['Kept on the phone first: works offline', 'Sign in from Settings to sync'],
    shader: BLOBS,
    palette: ['#2A0612', '#FF3D6E', '#FF9DB5', '#5A0C2A'],
    ink: ['#FF9DB5', '#2A0612', '#2A0612', '#FF9DB5'],
  },
  {
    key: 'together',
    icon: 'person.3',
    title: ['Listen together,', 'in sync.'],
    body: 'Start a session and share its code. Guests hear what the host hears, at the same moment.',
    points: ['"In sync" line shows how close you are', 'Follow can be turned off to wander'],
    shader: RINGS,
    palette: ['#04141B', '#19C7B6', '#B8FFF4', '#050505'],
    ink: ['#B8FFF4', '#04141B', '#04141B', '#B8FFF4'],
  },
  {
    key: 'more',
    icon: 'magnifyingglass',
    title: ['And the', 'smaller things.'],
    body: 'The parts you touch every day got attention too.',
    points: [
      'Search opens on recent searches, your artists and genres',
      'Settings: accounts, app icon, mix defaults, history',
      'Cover colours tuned so text always reads',
    ],
    shader: FLOW,
    palette: ['#07060F', '#17113A', '#2E1C69', '#5A32A3'],
    ink: ['#F4F2EE', '#17113A', '#17113A', '#F4F2EE'],
    res: 0.34,
    speed: 0.6,
  },
];

/**
 * A first slide for one person, by Kinora account name (lowercase). Shown only on their phone, before
 * the features. Add a name, bump WHATS_NEW_ID (open.ts) and publish.
 */
const PERSONAL: Record<string, { line: string; sub?: string }> = {
  // 'herName': { line: 'ahla bel tantoucha' },
  bokbok: { line: 'ahla bel tantoucha' },
};

function personalSlide(): StorySlide | null {
  const name = currentUser()?.name?.toLowerCase();
  const note = name ? PERSONAL[name] : undefined;
  if (!note) return null;
  return {
    key: 'personal',
    shader: BLOBS,
    palette: ['#2A0612', '#FF3D6E', '#FF9DB5', '#5A0C2A'],
    res: 0.34,
    render: () => (
      <View style={[story.content, { justifyContent: 'center' }]}>
        <Rise>
          <Text style={[story.giant, { fontSize: 64, lineHeight: 68 }]}>{note.line}</Text>
        </Rise>
        {note.sub ? (
          <Rise i={1}>
            <Text style={[type.title, { color: '#FFE3EA', marginTop: space.l }]}>{note.sub}</Text>
          </Rise>
        ) : null}
      </View>
    ),
  };
}

export function whatsNewSlides(): StorySlide[] {
  const version = Constants.expoConfig?.version;
  const personal = personalSlide();
  return [
    ...(personal ? [personal] : []),
    {
      key: 'intro',
      shader: FLOW,
      palette: ['#150A33', '#5B2CF5', '#FF4FA3', '#FFB547'],
      res: 0.34,
      render: () => (
        <View style={story.content}>
          <Rise>
            <Text style={[story.giant, { marginBottom: space.s }]}>New</Text>
          </Rise>
          <Sticker bg="#FFFFFF" color="#150A33" size={34} i={1}>
            in Kinora.
          </Sticker>
          <View style={story.bottom}>
            <Note i={3}>
              {FEATURES.length} things since you last updated{version ? ` · version ${version}` : ''}.
            </Note>
            <Rise i={4}>
              <Text style={story.hint}>Tap to continue · hold to pause</Text>
            </Rise>
          </View>
        </View>
      ),
    },
    ...FEATURES.map(
      (f): StorySlide => ({
        key: f.key,
        shader: f.shader,
        palette: f.palette,
        res: f.res,
        speed: f.speed,
        render: () => <FeatureSlide f={f} />,
      }),
    ),
    {
      key: 'outro',
      shader: RINGS,
      palette: ['#0E1407', '#C8FF2E', '#F3FFD0', '#050505'],
      speed: 0.7,
      render: (c) => <Done controls={c} />,
    },
  ];
}

function FeatureSlide({ f }: { f: Feature }) {
  return (
    <View style={story.content}>
      <Rise i={0} style={[styles.icon, { backgroundColor: f.ink[2] }]}>
        <Icon name={f.icon} size={30} tint={f.ink[3]} weight="bold" />
      </Rise>
      <Sticker bg={f.ink[0]} color={f.ink[1]} size={32} i={1} style={{ marginTop: space.l }}>
        {f.title[0]}
      </Sticker>
      {f.title[1] ? (
        <Sticker bg={f.ink[2]} color={f.ink[3]} size={32} i={2}>
          {f.title[1]}
        </Sticker>
      ) : null}
      <View style={story.bottom}>
        <Rise i={3} style={[story.panel, { gap: space.m }]}>
          <Text style={[type.body, { color: '#FFFFFF', fontSize: 16, lineHeight: 23 }]}>{f.body}</Text>
          {f.points?.map((p) => (
            <View key={p} style={styles.point}>
              <View style={styles.dot} />
              <Text style={[type.bodyMedium, { color: 'rgba(255,255,255,0.74)', flex: 1, lineHeight: 21 }]}>{p}</Text>
            </View>
          ))}
        </Rise>
      </View>
    </View>
  );
}

function Done({ controls }: { controls: StoryControls }) {
  return (
    <View style={story.content}>
      <Sticker bg="#050505" color="#C8FF2E" size={34} i={0}>
        That's all of it.
      </Sticker>
      <Sticker bg="#C8FF2E" color="#050505" size={34} i={1}>
        Go play something.
      </Sticker>
      <View style={story.bottom}>
        <Note i={3}>You can read this again from Settings.</Note>
        <Rise i={4}>
          <Press onPress={controls.close} haptic="light" style={styles.button} accessibilityLabel="Got it">
            <Text style={[type.body, { color: '#0B0B0D', fontFamily: font.bold }]}>Got it</Text>
          </Press>
        </Rise>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  icon: { width: 64, height: 64, borderRadius: radius.sheet, alignItems: 'center', justifyContent: 'center' },
  point: { flexDirection: 'row', gap: space.m, alignItems: 'flex-start' },
  dot: { width: 6, height: 6, borderRadius: 3, backgroundColor: 'rgba(255,255,255,0.6)', marginTop: 8 },
  button: { height: 50, borderRadius: radius.button, backgroundColor: '#F4F2EE', alignItems: 'center', justifyContent: 'center' },
});
