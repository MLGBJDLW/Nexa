import { useMemo, useSyncExternalStore } from 'react';
import { getDisplayPreferences, subscribeDisplayPreferences } from './displayPreferenceStore';
import type { CustomThemeDefinition } from './themeProfile';

export { getDisplayPreferences, updateDisplayPreferences } from './displayPreferenceStore';
export type { DisplayPreferences, MotionMode, StreamingMode } from './displayPreferenceStore';

export const useDisplayPreferences = () =>
  useSyncExternalStore(subscribeDisplayPreferences, getDisplayPreferences, getDisplayPreferences);

/** Full motion can resume a theme that paused animations, without modifying
 * the installed profile or overriding any nonzero timing multiplier. */
export function useMotionAdjustedTheme(theme?: CustomThemeDefinition) {
  const resume = useSyncExternalStore(subscribeDisplayPreferences,
    () => theme?.motion.durationScale === 0 && getDisplayPreferences().motionMode === 'full', () => false);
  return useMemo(() => resume && theme
    ? { ...theme, motion: { ...theme.motion, durationScale: 1 } }
    : theme, [resume, theme]);
}
