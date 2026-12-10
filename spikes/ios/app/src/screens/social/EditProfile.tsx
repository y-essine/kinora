import { useRouter } from 'expo-router';
import { useEffect, useState } from 'react';
import { ActivityIndicator, ScrollView, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { useMe } from '../../social/hooks';
import { updateProfile } from '../../social/store';
import { Avatar } from '../../ui/Avatar';
import { Field } from '../../ui/Field';
import { Group } from '../../ui/InsetList';
import { Press } from '../../ui/Press';
import { toast } from '../../ui/Toast';
import { ink, space, type } from '../../ui/tokens';
import { PublicRow, ShareRow } from './Privacy';

const BIO_MAX = 150;

/** A sheet: my display name and bio (saved with Save), and the two privacy switches (which flip at once). */
export function EditProfile() {
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const me = useMe();
  const [display, setDisplay] = useState(me?.display ?? '');
  const [bio, setBio] = useState(me?.bio ?? '');
  const [busy, setBusy] = useState(false);
  // The profile may arrive after the sheet opened.
  const loaded = !!me;
  useEffect(() => {
    if (me) {
      setDisplay(me.display ?? '');
      setBio(me.bio ?? '');
    }
  }, [loaded]);

  const changed = !!me && (display.trim() !== (me.display ?? '') || bio.trim() !== (me.bio ?? ''));
  const save = async () => {
    if (!changed || busy) return router.back();
    setBusy(true);
    const ok = await updateProfile({ display: display.trim() || null, bio: bio.trim() || null });
    setBusy(false);
    if (!ok) return;
    router.back();
    setTimeout(() => toast('Profile saved'), 250);
  };

  return (
    <ScrollView style={styles.root} keyboardShouldPersistTaps="handled" keyboardDismissMode="interactive" contentContainerStyle={{ paddingBottom: insets.bottom + space.huge }}>
      <View style={styles.head}>
        <Press onPress={() => router.back()} accessibilityLabel="Cancel" hitSlop={8} style={styles.side}>
          <Text style={[type.body, { color: ink.dim }]}>Cancel</Text>
        </Press>
        <Text style={[type.body, styles.title]}>Edit profile</Text>
        <Press onPress={save} disabled={busy} accessibilityLabel="Save" hitSlop={8} style={[styles.side, { alignItems: 'flex-end' }]}>
          {busy ? <ActivityIndicator size="small" color={ink.text} /> : <Text style={[type.body, { color: changed ? ink.text : ink.faint }]}>Save</Text>}
        </Press>
      </View>

      <View style={styles.who}>
        <Avatar name={display.trim() || me?.name || '?'} seed={me?.seed} size={72} />
        <Text style={[type.caption, { color: ink.dim, marginTop: space.s }]}>{me?.name ?? ' '}</Text>
      </View>

      <View style={styles.form}>
        <Text style={[type.overline, styles.label]}>Name</Text>
        <Field name="display" value={display} onChangeText={(t) => setDisplay(t.slice(0, 40))} placeholder={me?.name ?? 'Your name'} autoCorrect={false} returnKeyType="done" />
        <View style={styles.labelRow}>
          <Text style={[type.overline, styles.label, { flex: 1 }]}>Bio</Text>
          <Text style={[type.caption, { color: bio.length >= BIO_MAX ? ink.danger : ink.faint, marginBottom: space.s }]}>
            {bio.length}/{BIO_MAX}
          </Text>
        </View>
        <Field name="bio" value={bio} onChangeText={(t) => setBio(t.slice(0, BIO_MAX))} placeholder="A line about you and your music" multiline style={styles.bio} />

        <Text style={[type.overline, styles.label, { marginTop: space.xxl }]}>Privacy</Text>
        <Group>
          <PublicRow me={me} />
          <ShareRow me={me} />
        </Group>
      </View>
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: ink.raised },
  head: { flexDirection: 'row', alignItems: 'center', height: 56, paddingHorizontal: space.l, marginTop: space.s },
  side: { width: 72, height: 44, justifyContent: 'center' },
  title: { flex: 1, textAlign: 'center', color: ink.text },
  who: { alignItems: 'center', marginTop: space.m },
  form: { paddingHorizontal: space.l, marginTop: space.s },
  label: { color: ink.dim, marginLeft: space.xs, marginBottom: space.s, marginTop: space.l },
  labelRow: { flexDirection: 'row', alignItems: 'flex-end', paddingRight: space.xs },
  bio: { height: 96, paddingTop: 14, paddingBottom: 14, textAlignVertical: 'top', fontSize: 16, lineHeight: 22 },
});
