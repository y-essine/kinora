import type { SymbolViewProps } from 'expo-symbols';
import { ScrollView, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { Icon } from '../Icon';
import { ink, radius, space, type } from '../ui/tokens';

const MODES: { icon: SymbolViewProps['name']; title: string; body: string }[] = [
  { icon: 'appletvremote.gen4', title: 'Remote', body: 'Your phone runs the Kinora on your computer: queue, skip, mix.' },
  { icon: 'person.3', title: 'Party', body: 'Friends add songs to one queue and vote; one phone plays the mix.' },
  { icon: 'headphones', title: 'Listen together', body: 'Everyone hears the same mix at the same time, each on their own phone.' },
];

/** Sessions come with Kinora's own accounts (the backend): what they will be, for now. */
export function SessionScreen() {
  const insets = useSafeAreaInsets();
  return (
    <ScrollView style={{ backgroundColor: ink.bg }} contentContainerStyle={{ paddingTop: insets.top + space.s, paddingHorizontal: space.l, paddingBottom: 160 }}>
      <Text style={[type.display, { color: ink.text, marginTop: space.s }]}>Session</Text>
      <Text style={[type.bodyMedium, { color: ink.dim, marginTop: space.s }]}>
        Mix with other people. Coming with Kinora accounts.
      </Text>
      <View style={{ gap: space.m, marginTop: space.xl }}>
        {MODES.map((m) => (
          <View key={m.title} style={styles.card}>
            <View style={styles.icon}>
              <Icon name={m.icon} size={22} />
            </View>
            <View style={{ flex: 1 }}>
              <Text style={[type.heading, { color: ink.text, fontSize: 18 }]}>{m.title}</Text>
              <Text style={[type.bodyMedium, { color: ink.dim, marginTop: 4 }]}>{m.body}</Text>
            </View>
          </View>
        ))}
      </View>
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  card: { flexDirection: 'row', gap: space.l, padding: space.l, borderRadius: radius.sheet, backgroundColor: ink.raised },
  icon: { width: 44, height: 44, borderRadius: 22, backgroundColor: ink.tile, alignItems: 'center', justifyContent: 'center' },
});
