// Presentation only. Never use a title to find, approve or control a worker.
const handle = /\b(?:subagent|subtask|worker)[-_:](?:[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12}|[a-f\d]{12,})\b/gi;
const opaque = /^(?:[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12}|[a-f\d]{24,})$/i;

export function compactTaskLabel(value: string, maxCharacters = 72): string {
  const firstLine = value.trim().split(/\r?\n/, 1)[0] ?? '';
  const normalized = firstLine.replace(/^\s*(?:#{1,6}|[-*])\s+/, '').replace(/\s+/g, ' ').trim();
  const sentence = normalized.match(/^(.{12,}?[。！？.!?])(?:\s|$)/u)?.[1] ?? normalized;
  const points = Array.from(sentence);
  return points.length <= maxCharacters ? sentence : `${points.slice(0, maxCharacters - 1).join('')}…`;
}

/** Names and roles often arrive separately across spawn, progress and history. */
export function workerText(...values: unknown[]): string | null {
  for (const value of values) {
    if (typeof value !== 'string') continue;
    const text = compactTaskLabel(value.replace(handle, '').replace(/[\u202a-\u202e\u2066-\u2069]/g, ''));
    if (text && !opaque.test(text) && /[\p{L}\p{N}\p{Extended_Pictographic}]/u.test(text)) return text;
  }
  return null;
}

/** Preserve the surrounding operation and error text on old host receipts. */
export function workerReceipt(text: string, fallback: string): string {
  return typeof text === 'string' ? text.replace(handle, () => fallback) : fallback;
}

export function distinctWorkerLabels(labels: readonly string[]): string[] {
  const reserved = new Set(labels);
  const seen = new Map<string, number>();
  return labels.map(label => {
    let number = (seen.get(label) ?? 0) + 1;
    while (number > 1 && reserved.has(`${label} · ${number}`)) number++;
    seen.set(label, number);
    return number === 1 ? label : `${label} · ${number}`;
  });
}

export function workerNames(names?: readonly string[]): string {
  return Array.isArray(names) ? distinctWorkerLabels(names.flatMap(name => workerText(name) ?? [])).join(' · ') : '';
}

export function requestedWorkerName(tool: string, args?: string): string | null {
  if (!args || !['spawn_subagent', 'spawn_subagent_batch'].includes(tool)) return null;
  try {
    const request = JSON.parse(args);
    return Array.isArray(request?.tasks)
      ? workerNames(request.tasks.map((item: { name?: string }) => item?.name))
      : workerText(request?.name);
  } catch { return null; }
}
