import { useCallback, useEffect, useRef } from 'react';

interface ForegroundReadOptions<T> {
  revision?: string;
  event?: string;
  settleMs?: number;
  pollMs: number | ((last: T | undefined) => number | null);
  onError?: (cause: unknown) => void;
}

/** A stable read function owns one projection. Coalesce viewport and focus
 * changes, and finish an uncancellable IPC read before starting its successor.
 * Native work may continue while hidden. Refresh once on return. */
export function useForegroundRead<T>(
  read: (() => Promise<T>) | null,
  onValue: (value: T) => void,
  { revision, event, settleMs = 80, pollMs, onError }: ForegroundReadOptions<T>,
) {
  const busy = useRef(false);
  const request = useRef<() => void>(() => {});
  const refresh = useCallback(() => request.current(), []);
  const callbacks = useRef({ onValue, onError, pollMs });
  useEffect(() => { callbacks.current = { onValue, onError, pollMs }; });
  const fixedInterval = typeof pollMs === 'number' ? pollMs : null;

  useEffect(() => {
    if (!read) return;
    let disposed = false;
    let dirty = false;
    let last: T | undefined;
    let timer: number | undefined;
    const schedule = (delay: number | null) => {
      window.clearTimeout(timer);
      if (!disposed && !document.hidden && delay !== null) timer = window.setTimeout(run, delay);
    };
    const run = async () => {
      if (disposed || document.hidden || busy.current) return;
      busy.current = true;
      dirty = false;
      try {
        const value = await read();
        if (!disposed && !dirty) {
          last = value;
          callbacks.current.onValue(value);
        }
      } catch (cause) {
        if (!disposed && !dirty) callbacks.current.onError?.(cause);
      } finally {
        busy.current = false;
        // A new conversation, newer revision or explicit refresh can arrive
        // during the read. Only the latest mounted owner may follow up.
        const interval = callbacks.current.pollMs;
        if (disposed || dirty) refresh();
        else schedule(typeof interval === 'function' ? interval(last) : interval);
      }
    };
    request.current = () => {
      dirty = true;
      if (!busy.current) schedule(settleMs);
    };
    window.addEventListener('focus', refresh);
    document.addEventListener('visibilitychange', refresh);
    if (event) window.addEventListener(event, refresh);
    refresh();
    return () => {
      disposed = true;
      request.current = () => {};
      window.clearTimeout(timer);
      window.removeEventListener('focus', refresh);
      document.removeEventListener('visibilitychange', refresh);
      if (event) window.removeEventListener(event, refresh);
    };
  }, [read, revision, event, settleMs, fixedInterval, refresh]);

  return refresh;
}
