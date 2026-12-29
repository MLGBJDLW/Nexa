// Measurements use local monotonic clocks. No transcript, target, account,
// ticket, tool arguments or stable request identifiers leave the controller.
type Stage = 'queue' | 'launch' | 'firstTool' | 'delivery' | 'verification' | 'terminal' | 'replyPaint' | 'playbackStart';
type Path = 'voice' | 'keyboard' | 'dictation' | 'phone' | 'paired';
export interface SpeechTiming {
  voiceConnectMs?: number;
  connectionOverlapMs?: number;
  speechMs?: number;
  recognitionMs?: number;
  revokeMs?: number;
}
export interface PointerDispatch {
  action: 'move' | 'click' | 'drag' | 'scroll';
  button: 'left' | 'right' | 'middle' | null;
  moveEvents: number;
  buttonDown: number;
  buttonUp: number;
  wheelX: number;
  wheelY: number;
  firstButtonDownUs: number | null;
  firstWheelUs: number | null;
  requestedDelivered: boolean | null;
}

function record(value: unknown): Record<string, unknown> | undefined {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
    ? value as Record<string, unknown> : undefined;
}

function count(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
}

export function uncertainInput(artifacts: unknown, isError = false) {
  const root = record(artifacts);
  const result = record(root?.result);
  if (root?.code === 'computer_action_uncertain' || root?.actionOutcomeUnknown === true ||
      record(record(root?.data)?.evidence)?.uncertain === true ||
      result?.actionOutcomeUnknown === true) return true;
  if (typeof root?.controlUncertain === 'boolean') return root.controlUncertain;
  if (root?.sideEffect !== 'may_have_occurred') return false;
  // Older Android hosts mark even confirmed mutations as side effects.
  // The transport flag alone cannot distinguish a tap from a lost receipt.
  return isError || root.kind !== 'phoneObservation' || result?.actionAccepted !== true ||
    result.actionPerformed !== true || result.actionOutcomeUnknown !== false ||
    !(result.verified === true || result.textMatched === true || result.screenChanged === true);
}

// Only the host can attest to accepted SendInput events. Never derive a
// button press from motion, an action label, a successful run or a repaint.
export function pointerDispatch(artifacts: unknown): PointerDispatch | undefined {
  const root = record(artifacts);
  const data = record(record(root?.data)?.pointerDispatch) ?? record(root?.pointerDispatch);
  if (!data) return;
  const { action, button, moveEvents, buttonDown, buttonUp, wheelX, wheelY,
    firstButtonDownUs, firstWheelUs, requestedDelivered } = data;
  if ((action !== 'move' && action !== 'click' && action !== 'drag' && action !== 'scroll')
    || !count(moveEvents) || !count(buttonDown) || !count(buttonUp)
    || typeof wheelX !== 'number' || !Number.isSafeInteger(wheelX)
    || typeof wheelY !== 'number' || !Number.isSafeInteger(wheelY)
    || (requestedDelivered !== null && typeof requestedDelivered !== 'boolean')) return;
  return {
    action, button: button === 'left' || button === 'right' || button === 'middle' ? button : null,
    moveEvents, buttonDown, buttonUp, wheelX, wheelY, requestedDelivered,
    firstButtonDownUs: count(firstButtonDownUs) ? firstButtonDownUs : null,
    firstWheelUs: count(firstWheelUs) ? firstWheelUs : null,
  };
}

type Row = SpeechTiming &
  Partial<Record<Stage, number>> & {
    source: Path;
    outcome?: 'completed' | 'interrupted' | 'failed' | 'uncertain' | 'discarded';
    tools?: number;
    errors?: number;
    pointer?: PointerDispatch[];
  };
const history: Row[] = [];
// A DOM commit can precede both the first glyph and the host window showing.
// Sample a painted text box across a frame boundary. A hidden or superseded
// reply has no sample. This cannot measure physical display scan-out.
export function afterVisibleText(node: HTMLElement, report: () => void) {
  const visible = () => {
    if (document.hidden || !node.isConnected || !node.textContent?.trim()) return false;
    const box = node.getBoundingClientRect();
    return box.width > 0 && box.height > 0 && box.bottom > 0 && box.right > 0 &&
      box.left < window.innerWidth && box.top < window.innerHeight &&
      (node.checkVisibility?.({ checkOpacity: true, checkVisibilityCSS: true }) ?? getComputedStyle(node).visibility === 'visible');
  };
  let frame = requestAnimationFrame(() => {
    if (visible()) frame = requestAnimationFrame(() => { if (visible()) report(); });
  });
  return () => cancelAnimationFrame(frame);
}
const ms = (x: number) => Math.max(0, Math.min(3600000, Math.round(x)));
export function measureCommand(source: Path, timing?: SpeechTiming) {
  const started = performance.now();
  const row: Row = { source };
  // React may replay the same tool projection. Keep the call identity local
  // to this command, out of the exported, bounded diagnostic history.
  const pointerIndex = new Map<string, number>();
  let latestRun: string | undefined;
  let priorTools = 0, priorErrors = 0;
  for (const key of ['voiceConnectMs', 'connectionOverlapMs', 'speechMs', 'recognitionMs', 'revokeMs'] as const) {
    const v = timing?.[key];
    if (typeof v === 'number' && Number.isFinite(v)) row[key] = ms(v);
  }
  history.push(row);
  if (history.length > 50) history.shift();
  // The first diagnostics row changes the height of the bottom sheet.
  // Mount it before native observation so finishing a guide cannot shift
  // the observed phone control and immediately invalidate the drawing.
  if (source === 'phone' && history.length === 1) {
    window.dispatchEvent(new Event('nexa:fast-measurements'));
  }
  function mark(stage: Stage) {
    if (row[stage] !== undefined || (row.outcome && stage !== 'replyPaint')) return;
    row[stage] = ms(performance.now() - started);
    if (stage === 'replyPaint') window.dispatchEvent(new Event('nexa:fast-measurements'));
  }
  let paintId: string | undefined;
  function painting() {
    if (row.replyPaint !== undefined || typeof BroadcastChannel === 'undefined') return;
    if (paintId) return paintId;
    const id = crypto.randomUUID();
    paintId = id;
    const signal = new BroadcastChannel('nexa:bar-paint');
    const end = window.setTimeout(() => { signal.close(); paintId = undefined; }, 22000);
    signal.onmessage = (event) => {
      if (event.data !== id) return;
      window.clearTimeout(end);
      signal.close();
      mark('replyPaint');
    };
    return id;
  }
  return {
    mark,
    painting,
    receipt(run: {isError?: boolean; providerExecuted?: boolean; artifacts?: unknown}) {
      if (run.providerExecuted || row.outcome) return;
      const root = record(run.artifacts);
      const facts = record(record(root?.data)?.evidence);
      const phone = root?.kind === 'phoneObservation' ? record(root.result) : undefined;
      const accepted = phone?.actionAccepted === true && phone.actionPerformed === true;
      if (facts?.delivery === 'delivered' || accepted) mark('delivery');
      // An observation can fail after delivery. Never count it as readback.
      if (!run.isError && !uncertainInput(run.artifacts) &&
          (facts?.effectObserved === true || (accepted &&
            phone.actionOutcomeUnknown === false && (phone.verified === true ||
              phone.screenChanged === true || phone.textMatched === true)))) mark('verification');
    },
    playback() {
      const requested = performance.now();
      return (response: unknown) => {
        const duration = record(response)?.playbackStartMs;
        if (row.playbackStart !== undefined || !count(duration) ||
            duration > Math.ceil(performance.now() - requested)) return;
        row.playbackStart = ms(requested - started + duration);
        window.dispatchEvent(new Event('nexa:fast-measurements'));
      };
    },
    pointer(run: {callId?: string; toolName?: string; providerExecuted?: boolean; artifacts?: unknown}) {
      if (row.outcome || !run.callId || run.providerExecuted ||
          !['computer_use','computer_control','nexa_desktop'].includes(run.toolName ?? '')) return;
      const receipt = pointerDispatch(run.artifacts);
      if (!receipt) return;
      const samples = row.pointer ??= [];
      const index = pointerIndex.get(run.callId);
      if (index !== undefined) {
        samples[index] = receipt;
      } else if (samples.length < 24) {
        pointerIndex.set(run.callId, samples.length);
        samples.push(receipt);
      }
    },
    count(tools: number, errors: number, runId?: string) {
      if (row.outcome) return;
      // A continuation starts a fresh stream. Calls can reuse a provider ID
      // in a later stream. Retain just the previous totals and current ID.
      if (runId && latestRun && latestRun !== runId) {
        priorTools = row.tools ?? 0;
        priorErrors = row.errors ?? 0;
        pointerIndex.clear();
      }
      latestRun = runId ?? latestRun;
      row.tools = priorTools + tools;
      row.errors = priorErrors + errors;
    },
    end(outcome: NonNullable<Row['outcome']>) {
      if (row.outcome) return;
      mark('terminal');
      row.outcome = outcome;
      window.dispatchEvent(new Event('nexa:fast-measurements'));
    },
    get finished() {
      return !!row.outcome;
    },
  };
}
export type CommandTiming = ReturnType<typeof measureCommand>;
export function fastMeasurements() {
  return history.map((row) => ({ ...row, pointer: row.pointer?.map((sample) => ({ ...sample })) }));
}
export function clearFastMeasurements() {
  history.length = 0;
  window.dispatchEvent(new Event('nexa:fast-measurements'));
}
export function fastPercentile(data: Row[], stage: Stage | keyof SpeechTiming, p: number) {
  const v = data
    .map((r) => r[stage])
    .filter((n): n is number => typeof n === 'number')
    .sort((a, b) => a - b);
  if (!v.length) return null;
  if (p === 0.5 && v.length % 2 === 0) {
    const middle = v.length / 2;
    return (v[middle - 1] + v[middle]) / 2;
  }
  return v[Math.max(0, Math.ceil(v.length * p) - 1)];
}
