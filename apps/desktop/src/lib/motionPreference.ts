import { getDisplayPreferences, refreshDisplayPreferences, subscribeDisplayPreferences } from './displayPreferenceStore';

// One media listener per document, shared by the startup mark, CSS, native
// bridges and React. Individual animated rows only subscribe to this store.
const listeners = new Set<() => void>();
let query: MediaQueryList | undefined;
let reduced = false;

export function getReducedMotionPreference(): boolean {
  return reduced;
}

export function subscribeReducedMotion(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

function sync() {
  const mode = getDisplayPreferences().motionMode;
  const next = mode === 'reduce' || (mode === 'system' && Boolean(query?.matches));
  const value = next ? 'reduce' : 'full';
  if (document.documentElement.dataset.nexaMotion !== value) {
    document.documentElement.dataset.nexaMotion = value;
  }
  if (reduced === next) return;
  reduced = next;
  listeners.forEach(listener => listener());
}

function detachMedia() {
  if (query?.removeEventListener) query.removeEventListener('change', sync);
  else query?.removeListener?.(sync);
}

function refresh() {
  // A suspended WebView may miss change events or retain a stale query.
  const current = window.matchMedia?.('(prefers-reduced-motion: reduce)');
  if (current !== query) {
    detachMedia();
    query = current;
    if (query?.addEventListener) query.addEventListener('change', sync);
    else query?.addListener?.(sync);
  }
  sync();
}

if (typeof window !== 'undefined' && typeof document !== 'undefined') {
  refresh();
  const unsubscribe = subscribeDisplayPreferences(sync);
  const resume = () => {
    if (document.hidden) return;
    refreshDisplayPreferences();
    refresh();
  };
  window.addEventListener('pageshow', resume);
  document.addEventListener('visibilitychange', resume);
  import.meta.hot?.dispose(() => {
    unsubscribe();
    detachMedia();
    window.removeEventListener('pageshow', resume);
    document.removeEventListener('visibilitychange', resume);
  });
}
