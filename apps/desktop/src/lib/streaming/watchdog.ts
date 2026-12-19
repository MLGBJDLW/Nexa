export type StreamTimeoutHandle = ReturnType<typeof setTimeout>;

export interface StreamWatchdogState {
  _timeoutId: StreamTimeoutHandle | null;
  _watchdog?: { wakeAt: number; deadline: number; onTimeout: () => void };
}

export function resolveStreamTimeoutMs(): number {
  if (typeof window === 'undefined') return 120_000;
  const override = (window as Window & { __ASK_STREAM_TIMEOUT_MS__?: unknown }).__ASK_STREAM_TIMEOUT_MS__;
  return typeof override === 'number' && Number.isFinite(override) && override > 0
    ? override
    : 120_000;
}

export const STREAM_TIMEOUT_MS = resolveStreamTimeoutMs();

export function clearStreamWatchdog(state: StreamWatchdogState): void {
  if (state._timeoutId !== null) clearTimeout(state._timeoutId);
  state._timeoutId = null;
  state._watchdog = undefined;
}

export function armStreamWatchdog(
  state: StreamWatchdogState,
  onTimeout: () => void,
  timeoutMs = STREAM_TIMEOUT_MS,
): void {
  // Token deltas move the inactivity deadline forward. Keep the original
  // timer and check the latest deadline when it wakes instead of cancelling
  // and creating a native timer for each delta.
  const deadline = performance.now() + timeoutMs;
  const pending = state._watchdog;
  if (pending && pending.wakeAt <= deadline) {
    pending.deadline = deadline;
    pending.onTimeout = onTimeout;
    return;
  }
  clearStreamWatchdog(state);
  const watchdog = { wakeAt: deadline, deadline, onTimeout };
  state._watchdog = watchdog;
  const wake = () => {
    if (state._watchdog !== watchdog) return;
    const remaining = watchdog.deadline - performance.now();
    if (remaining > 0) {
      watchdog.wakeAt = watchdog.deadline;
      state._timeoutId = setTimeout(wake, Math.ceil(remaining));
      return;
    }
    state._timeoutId = null;
    state._watchdog = undefined;
    watchdog.onTimeout();
  };
  state._timeoutId = setTimeout(wake, timeoutMs);
}
