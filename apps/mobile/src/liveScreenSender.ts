import type { LiveScreenInput, LiveScreenSender } from '../../desktop/src/features/live/liveTransport';

type Frame = { data: string; at: number; epoch: number; generation: number };
type Surface = { page: Pick<Document, 'hidden' | 'addEventListener' | 'removeEventListener'>; window: EventTarget; now: () => number };

/** The shared Live hook owns the capture interval and the display picker.
 * Overlap at most one JPEG read with one IPC send, replacing only unsent data.
 * An acknowledged send cannot revive a retired session or retry a failed frame.
 */
export function foregroundScreenSender(
  { track, intervalMs, epoch, read, send, onError }: LiveScreenInput,
  surface: Surface = { page: document, window, now: () => performance.now() },
): LiveScreenSender {
  let closed = false;
  let generation = 0;
  let reading = false;
  let sending = false;
  let pending: Frame | undefined;
  let previous: Frame | undefined;
  const available = () => !closed && !surface.page.hidden && track.readyState === 'live'
    && track.enabled && !track.muted ? epoch() : null;
  const current = (item: Pick<Frame, 'generation' | 'epoch'>) =>
    item.generation === generation && available() === item.epoch;

  function reset() {
    generation++;
    pending = previous = undefined;
  }

  function close() {
    if (closed) return;
    closed = true;
    reset();
    surface.page.removeEventListener('visibilitychange', reset);
    surface.window.removeEventListener('nexa:activityStopped', close);
    surface.window.removeEventListener('pagehide', close);
    track.removeEventListener('mute', reset);
    track.removeEventListener('ended', close);
  }

  function fail(error: unknown) {
    close();
    onError(error);
  }

  async function flush() {
    if (sending || reading || closed) return;
    sending = true;
    try {
      while (pending) {
        const item = pending;
        pending = undefined;
        if (!current(item)) continue;
        const now = surface.now();
        if (now - item.at >= intervalMs) continue;
        if (previous?.epoch === item.epoch && previous.data === item.data && now - previous.at < 10_000) continue;
        try {
          await send(item.data);
        } catch (error) {
          if (current(item)) fail(error);
          continue;
        }
        if (current(item)) previous = { ...item, at: surface.now() };
      }
    } finally {
      sending = false;
    }
  }

  async function tick() {
    const before = available();
    if (before === null || reading) return;
    const request = { epoch: before, generation, at: surface.now() };
    reading = true;
    pending = undefined;
    try {
      const data = await read();
      if (data && current(request)) pending = { ...request, data };
    } catch (error) {
      if (current(request)) fail(error);
    } finally {
      reading = false;
      void flush();
    }
  }

  surface.page.addEventListener('visibilitychange', reset);
  surface.window.addEventListener('nexa:activityStopped', close);
  surface.window.addEventListener('pagehide', close);
  track.addEventListener('mute', reset);
  track.addEventListener('ended', close);
  return { tick, reset, close };
}
