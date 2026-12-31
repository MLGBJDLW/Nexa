import type { StreamingMode } from './streaming/textPresentation';
export type { StreamingMode } from './streaming/textPresentation';
export type MotionMode = 'system' | 'full' | 'reduce';
export interface DisplayPreferences {
  motionMode: MotionMode;
  uiFontId: string;
  codeFontId: string;
  streamingMode: StreamingMode;
  reasoningControl: 'list' | 'slider';
}
const KEY = 'nexa-display-preferences';
const defaults: DisplayPreferences = { motionMode: 'system', uiFontId: 'theme', codeFontId: 'theme', streamingMode: 'balanced', reasoningControl: 'list' };
function decode(raw: string | null): DisplayPreferences {
  try {
    const value = JSON.parse(raw ?? '{}') as Partial<DisplayPreferences>;
    return {
      motionMode: value.motionMode === 'full' || value.motionMode === 'reduce' ? value.motionMode : 'system',
      uiFontId: typeof value.uiFontId === 'string' ? value.uiFontId : 'theme',
      codeFontId: typeof value.codeFontId === 'string' ? value.codeFontId : 'theme',
      streamingMode: ['chunked', 'balanced', 'smooth'].includes(value.streamingMode ?? '') ? value.streamingMode! : 'balanced',
      reasoningControl: value.reasoningControl === 'slider' ? 'slider' : 'list',
    };
  } catch { return defaults; }
}
let preferences = defaults;
let lastStored: string | null | undefined;
const listeners = new Set<() => void>();
export const subscribeDisplayPreferences = (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; };
export const getDisplayPreferences = () => preferences;
export function updateDisplayPreferences(patch: Partial<DisplayPreferences>) {
  preferences = { ...preferences, ...patch };
  try {
    const raw = JSON.stringify(preferences);
    localStorage.setItem(KEY, raw);
    lastStored = raw;
  } catch { /* Current session still works. */ }
  listeners.forEach(listener => listener());
}

// A suspended secondary window can miss a storage event. Reconcile on
// resume without overwriting local-only preferences when storage is blocked.
export function refreshDisplayPreferences() {
  let raw: string | null;
  try { raw = localStorage.getItem(KEY); } catch { return; }
  if (raw === lastStored) return;
  lastStored = raw;
  preferences = decode(raw);
  listeners.forEach(listener => listener());
}
function onStorage(event: StorageEvent) {
  if (event.key !== KEY && event.key !== null) return;
  refreshDisplayPreferences();
}
refreshDisplayPreferences();
if (typeof window !== 'undefined') {
  window.addEventListener('storage', onStorage);
  import.meta.hot?.dispose(() => window.removeEventListener('storage', onStorage));
}
