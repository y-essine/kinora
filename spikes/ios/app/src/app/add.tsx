import { useLocalSearchParams } from 'expo-router';
import { AddToPlaylist } from '../screens/AddToPlaylist';

/** The "Add to playlist" sheet for the song playing (or `?id=` one in the queue). */
export default function Add() {
  const { id } = useLocalSearchParams<{ id?: string }>();
  return <AddToPlaylist trackId={id} />;
}
