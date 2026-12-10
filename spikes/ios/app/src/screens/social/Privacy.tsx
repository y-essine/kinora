import * as Haptics from 'expo-haptics';
import { Switch } from 'react-native';
import { updateProfile } from '../../social/store';
import type { MyProfile } from '../../social/types';
import { Row } from '../../ui/InsetList';

/** Who can see my music, and whether friends see what I play now. Each flips at once (and back if refused). */
export function PublicRow({ me }: { me: MyProfile | null }) {
  return (
    <Row
      icon={me?.public ? 'globe' : 'lock.fill'}
      title="Public profile"
      sub={me?.public ? 'Anyone can follow you and see your likes and playlists.' : 'Only people you approve see your likes and playlists.'}
      disabled={!me}
      trailing={
        <Switch
          value={!!me?.public}
          disabled={!me}
          onValueChange={(v) => {
            Haptics.selectionAsync();
            void updateProfile({ public: v });
          }}
          accessibilityLabel="Public profile"
        />
      }
    />
  );
}

export function ShareRow({ me }: { me: MyProfile | null }) {
  return (
    <Row
      icon="waveform"
      title="Share what I listen to"
      sub={me?.share_listening === false ? 'Nobody sees what you play.' : 'People who can see your profile see what you play now.'}
      disabled={!me}
      trailing={
        <Switch
          value={me?.share_listening ?? true}
          disabled={!me}
          onValueChange={(v) => {
            Haptics.selectionAsync();
            void updateProfile({ share_listening: v });
          }}
          accessibilityLabel="Share what I listen to"
        />
      }
    />
  );
}
