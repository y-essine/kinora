import { SymbolView, type SymbolViewProps } from 'expo-symbols';
import { color } from './theme';

export function Icon({ name, size = 20, tint = color.text, weight = 'semibold' }: {
  name: SymbolViewProps['name'];
  size?: number;
  tint?: string;
  weight?: SymbolViewProps['weight'];
}) {
  return <SymbolView name={name} size={size} tintColor={tint} weight={weight} />;
}
