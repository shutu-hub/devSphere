export type DictationPreferences = {
  key: string;
  control: boolean;
  shift: boolean;
  alt: boolean;
  mode: 'hold' | 'toggle';
  global: boolean;
  consent: boolean;
};

export const defaultDictationPreferences: DictationPreferences = {
  key: 'Space', control: true, shift: true, alt: false, mode: 'hold', global: false, consent: false,
};

export function readDictationPreferences(value: unknown): DictationPreferences | undefined {
  if (!value || typeof value !== 'object') return;
  const { key, control, shift, alt, mode, global, consent } = value as Partial<DictationPreferences>;
  if (typeof key !== 'string' || !/^(Space|Key[A-Z]|Digit[0-9]|F(?:[1-9]|1[0-2]))$/.test(key)
    || typeof control !== 'boolean' || typeof shift !== 'boolean' || typeof alt !== 'boolean'
    || typeof global !== 'boolean' || typeof consent !== 'boolean' || (!control && !alt)
    || (mode !== 'hold' && mode !== 'toggle') || (global && !consent)) return;
  return { key, control, shift, alt, mode, global, consent };
}

export function shortcutText(preferences: DictationPreferences) {
  return [preferences.control && 'Ctrl', preferences.shift && 'Shift', preferences.alt && 'Alt',
    preferences.key.replace(/^(Key|Digit)/, '')].filter(Boolean).join('+');
}

export function matchesDictationKey(preferences: DictationPreferences, event: KeyboardEvent) {
  return event.code === preferences.key && preferences.control === event.ctrlKey
    && preferences.shift === event.shiftKey && preferences.alt === event.altKey && !event.metaKey;
}

export function releasesDictationKey(preferences: DictationPreferences, event: KeyboardEvent) {
  return event.code === preferences.key || (preferences.control && !event.ctrlKey)
    || (preferences.shift && !event.shiftKey) || (preferences.alt && !event.altKey);
}
