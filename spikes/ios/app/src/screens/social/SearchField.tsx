import { StyleSheet, View } from 'react-native';
import { Icon } from '../../Icon';
import { Field } from '../../ui/Field';
import { Press } from '../../ui/Press';
import { font, ink, radius, space } from '../../ui/tokens';

/** A search pill: a glass, the field, and a clear button once there is text. */
export function SearchField({ name, value, onChange, placeholder, autoFocus }: { name: string; value: string; onChange: (text: string) => void; placeholder: string; autoFocus?: boolean }) {
  return (
    <View style={styles.wrap}>
      <Field
        name={name}
        value={value}
        onChangeText={onChange}
        placeholder={placeholder}
        autoCapitalize="none"
        autoCorrect={false}
        autoFocus={autoFocus}
        returnKeyType="search"
        clearButtonMode="never"
        style={styles.field}
      />
      <View pointerEvents="none" style={styles.glass}>
        <Icon name="magnifyingglass" size={15} tint={ink.dim} />
      </View>
      {value ? (
        <Press onPress={() => onChange('')} accessibilityLabel="Clear" hitSlop={8} style={styles.clear}>
          <Icon name="xmark" size={10} tint={ink.bg} weight="bold" />
        </Press>
      ) : null}
    </View>
  );
}

const styles = StyleSheet.create({
  wrap: { marginHorizontal: space.l, justifyContent: 'center' },
  field: { height: 44, borderRadius: radius.pill, paddingLeft: 42, paddingRight: 42, fontFamily: font.medium, fontSize: 16 },
  glass: { position: 'absolute', left: 16 },
  clear: { position: 'absolute', right: 14, width: 18, height: 18, borderRadius: 9, backgroundColor: ink.dim, alignItems: 'center', justifyContent: 'center' },
});
