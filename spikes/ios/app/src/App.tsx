import { StatusBar } from 'expo-status-bar';
import { useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context';
import * as Kinora from '../modules/kinora';
import { MiniPlayer } from './MiniPlayer';
import { Player } from './Player';
import { Search } from './Search';
import { color } from './theme';
import { useDj } from './useDj';

export default function App() {
  const snap = useDj();
  const [open, setOpen] = useState(false);
  const failed = Kinora.startError();

  return (
    <SafeAreaProvider>
      <StatusBar style="light" />
      <SafeAreaView style={styles.root} edges={['top']}>
        <Text style={styles.brand}>Kinora</Text>
        {failed ? <Text style={styles.error}>The DJ engine did not start: {failed}</Text> : null}
        <View style={styles.body}>
          <Search snap={snap} />
        </View>
        <MiniPlayer snap={snap} onOpen={() => setOpen(true)} />
      </SafeAreaView>
      <Player snap={snap} visible={open} onClose={() => setOpen(false)} />
    </SafeAreaProvider>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: color.bg },
  brand: {
    color: color.text,
    fontSize: 30,
    fontWeight: '800',
    letterSpacing: -0.8,
    paddingHorizontal: 20,
    paddingTop: 8,
    paddingBottom: 12,
  },
  error: { color: color.red, paddingHorizontal: 20, paddingBottom: 8 },
  body: { flex: 1 },
});
