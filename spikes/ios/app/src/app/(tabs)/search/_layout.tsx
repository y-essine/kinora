import { Stack } from 'expo-router';
import { ink } from '../../../ui/tokens';

export default function SearchStack() {
  return (
    <Stack
      screenOptions={{
        headerLargeTitle: true,
        headerTransparent: true,
        headerTintColor: ink.text,
        headerLargeTitleStyle: { fontFamily: 'Figtree_800ExtraBold', color: ink.text },
        headerTitleStyle: { fontFamily: 'Figtree_700Bold', color: ink.text },
        contentStyle: { backgroundColor: ink.bg },
      }}
    >
      <Stack.Screen name="index" options={{ title: 'Search' }} />
    </Stack>
  );
}
