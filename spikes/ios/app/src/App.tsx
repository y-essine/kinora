import { StatusBar } from "expo-status-bar";
import { useCallback, useState } from "react";
import { StyleSheet, Text, View } from "react-native";
import { GestureHandlerRootView } from "react-native-gesture-handler";
import { SafeAreaProvider, SafeAreaView } from "react-native-safe-area-context";
import * as Kinora from "../modules/kinora";
import { useDevNav, useDevScreens } from "./dev/devNav";
import { Home } from "./Home";
import { MINI, PlayerSheet } from "./PlayerSheet";
import { Search } from "./Search";
import { color } from "./theme";
import { hasSession, useDj } from "./useDj";

export default function App() {
  const snap = useDj();
  const [searching, setSearching] = useState(false);
  const failed = Kinora.startError();
  const room = hasSession(snap) ? MINI : 0;
  const current = snap?.current?.id;
  const openSearch = useCallback(() => setSearching(true), []);
  const closeSearch = useCallback(() => setSearching(false), []);
  useDevNav();
  useDevScreens({ home: closeSearch, search: openSearch });

  return (
    <GestureHandlerRootView style={styles.root}>
      <SafeAreaProvider>
        <StatusBar style="light" />
        <SafeAreaView style={styles.root} edges={["top"]}>
          {failed ? (
            <Text style={styles.error}>
              The DJ engine did not start: {failed}
            </Text>
          ) : null}
          <View style={[styles.body, { paddingBottom: room }]}>
            {searching ? (
              <Search current={current} onBack={closeSearch} />
            ) : (
              <Home current={current} onSearch={openSearch} />
            )}
          </View>
        </SafeAreaView>
        <PlayerSheet snap={snap} />
      </SafeAreaProvider>
    </GestureHandlerRootView>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: color.bg },
  error: { color: color.red, paddingHorizontal: 20, paddingVertical: 8 },
  body: { flex: 1 },
});
