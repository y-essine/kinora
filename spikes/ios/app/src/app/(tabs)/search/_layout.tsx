import { Stack } from 'expo-router';
import { ink } from '../../../ui/tokens';

export default function SearchStack() {
  return (
    <Stack
      screenOptions={{
        headerLargeTitle: true,
        headerTransparent: true,
        headerTintColor: ink.text,
        // The navigation theme is the default (light) one, and the native header follows it: without
        // this the search bar and its keyboard come up in light mode on a dark app.
        headerUserInterfaceStyle: 'dark',
        headerLargeTitleStyle: { fontFamily: 'Figtree_800ExtraBold', color: ink.text },
        headerTitleStyle: { fontFamily: 'Figtree_700Bold', color: ink.text },
        contentStyle: { backgroundColor: ink.bg },
      }}
    >
      <Stack.Screen name="index" options={{ title: 'Search' }} />
    </Stack>
  );
}
