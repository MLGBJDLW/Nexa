import type { AgentRunEvent, AgentTaskRunEvent, TaskTimelineEvent } from '../../types/conversation';

function asRecord(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? value as Record<string, unknown>
    : null;
}

export function taskTimelinePayloadFromTaskEvent(
  event: AgentTaskRunEvent,
): TaskTimelineEvent | null {
  const payload = asRecord(event.payload);
  const timeline = asRecord(payload?.taskTimeline);
  if (!timeline) return null;

  const kind = timeline.kind;
  if (kind !== 'subtask' && kind !== 'verification' && kind !== 'advisorReview') return null;

  return timeline as unknown as TaskTimelineEvent;
}

export function isTaskTimelineEvent(event: AgentTaskRunEvent): boolean {
  return taskTimelinePayloadFromTaskEvent(event) !== null;
}

const statuses = ['queued', 'running', 'completed', 'failed', 'skipped', 'timedOut', 'cancelled'] as const;
export interface AdvisorReceipt {
  slot: string;
  status: typeof statuses[number];
  tokens: number;
  provider?: string;
  model?: string;
  summary?: string;
  truncated?: boolean;
}
export interface AdvisorReview {
  reviewId: string;
  receipts: AdvisorReceipt[];
  timeoutSecs?: number;
}

export function advisorPending(receipt: AdvisorReceipt): boolean {
  return receipt.status === 'running' || receipt.status === 'queued';
}

// Only copy display fields. In particular, never render the advisor's
// instructions, raw response, reasoning, error detail or connection settings.
function readReceipts(data: unknown, legacy = false): AdvisorReceipt[] {
  if (!Array.isArray(data) || data.length > 8) return [];
  const receipts: AdvisorReceipt[] = [];
  for (const item of data) {
    const slot = item?.slot;
    if (typeof slot !== 'string' || !/^(architect|analyst|reviewer|(?:custom|advisor)-[1-8])$/.test(slot)
      || receipts.some(r => r.slot === slot) || !statuses.includes(item.status)
      || !Number.isSafeInteger(item.tokens) || item.tokens < 0) return [];
    const receipt: AdvisorReceipt = { slot, status: item.status, tokens: item.tokens };
    if (legacy) {
      receipts.push(receipt);
      continue;
    }
    for (const key of ['model', 'provider'] as const) {
      const value = item[key];
      if (typeof value === 'string' && value.length <= (key === 'model' ? 512 : 128) && !/\p{Cc}/u.test(value)) receipt[key] = value;
    }
    if (item.status === 'completed' && typeof item.summary === 'string') {
      // The host bounds excerpts in Unicode scalar values. Avoid splitting a
      // surrogate pair or iterating an unbounded body from an older peer.
      const excerpt = item.summary.length <= 2048 ? item.summary : [...item.summary.slice(0, 4096)].slice(0, 2048).join('');
      if (excerpt.trim()) receipt.summary = excerpt.trim();
      if (item.truncated === true || excerpt.length < item.summary.length) receipt.truncated = true;
    }
    receipts.push(receipt);
  }
  return receipts;
}

export function readAdvisorReview(value: unknown): AdvisorReview | undefined {
  const data = asRecord(value);
  const id = data?.reviewId;
  if (typeof id !== 'string' || id.length > 64 || !id.trim()) return;
  const receipts = readReceipts(data?.receipts);
  if (!receipts.length) return;
  const timeout = data?.timeoutSecs;
  const review: AdvisorReview = { reviewId: id, receipts };
  if (typeof timeout === 'number' && Number.isSafeInteger(timeout) && timeout > 0) review.timeoutSecs = timeout;
  return review;
}

export function advisorReviewFromEvent(event: AgentRunEvent): AdvisorReview | undefined {
  if (event.kind !== 'status' || event.visibility !== 'user') return;
  const payload = asRecord(event.payload);
  if (typeof payload?.code !== 'string' || !['moa_review_started', 'moa_review_settled', 'moa_review_finished'].includes(payload.code)) return;
  return readAdvisorReview(payload.advisorReview);
}

// Snapshots are self-contained. Never combine stale receipts across runs or
// count a review as an execution worker or an independent verification.
export function latestAdvisorReview(runId: string | undefined, events: readonly AgentTaskRunEvent[]) {
  if (!runId) return [];
  for (let i = events.length - 1; i >= 0; i--) {
    const row = events[i];
    if (row.runId !== runId) continue;
    const review = taskTimelinePayloadFromTaskEvent(row);
    if (review?.kind !== 'advisorReview' || review.version !== 1 || review.visibility !== 'user') continue;
    const data = asRecord(review.payload);
    if (data?.reviewId == null) return readReceipts(data?.receipts, true);
    return readAdvisorReview(data)?.receipts ?? [];
  }
  return [];
}
