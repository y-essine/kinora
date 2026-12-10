import { useLocalSearchParams } from 'expo-router';
import { ChatScreen } from '../../screens/social/ChatScreen';

/** One conversation. Dev previews: `send=TEXT` posts a message on arrival. */
export default function Chat() {
  const { id, send } = useLocalSearchParams<{ id: string; send?: string }>();
  return <ChatScreen id={id} send={__DEV__ ? send : undefined} />;
}
