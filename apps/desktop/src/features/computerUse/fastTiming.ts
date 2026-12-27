// Measurements use local monotonic clocks. No transcript, target, account,
// ticket, tool arguments or stable request identifiers leave the controller.
type Stage = 'queue' | 'launch' | 'firstTool' | 'delivery' | 'verification' | 'terminal' | 'replyPaint';
type Path = 'voice' | 'keyboard' | 'dictation' | 'phone' | 'paired';
export interface SpeechTiming {
  voiceConnectMs?: number;
  connectionOverlapMs?: number;
  speechMs?: number;
  recognitionMs?: number;
  revokeMs?: number;
}
type Row = SpeechTiming &
  Partial<Record<Stage, number>> & {
    source: Path;
    outcome?: 'completed' | 'interrupted' | 'failed' | 'uncertain' | 'discarded';
    tools?: number;
    errors?: number;
  };
const history: Row[] = [];
const ms = (x: number) => Math.max(0, Math.min(3600000, Math.round(x)));
export function measureCommand(source: Path, timing?: SpeechTiming) {
  const started = performance.now();
  const row: Row = { source };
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
  function painting() {
    if (row.replyPaint !== undefined || typeof BroadcastChannel === 'undefined') return;
    const id = crypto.randomUUID();
    const signal = new BroadcastChannel('nexa:bar-paint');
    const end = window.setTimeout(() => signal.close(), 22000);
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
    count(tools: number, errors: number) {
      if (!row.outcome) {
        row.tools = tools;
        row.errors = errors;
      }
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
  return history.map((row) => ({ ...row }));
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
  return v.length ? v[Math.max(0, Math.ceil(v.length * p) - 1)] : null;
}
