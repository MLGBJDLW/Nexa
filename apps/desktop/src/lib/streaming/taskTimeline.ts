import type { AgentTaskRunEvent, TaskTimelineEvent } from '../../types/conversation';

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

type AdvisorStatus = 'completed' | 'failed' | 'skipped' | 'timedOut';
export interface AdvisorReceipt { slot: string; status: AdvisorStatus; tokens: number }

// Snapshots are self-contained. Never combine stale receipts across runs or
// count a review as an execution worker or an independent verification.
export function latestAdvisorReview(runId: string | undefined, events: readonly AgentTaskRunEvent[]) {
  if (!runId) return [];
  for (let i = events.length - 1; i >= 0; i--) {
    const row = events[i];
    if (row.runId !== runId) continue;
    const review = taskTimelinePayloadFromTaskEvent(row);
    if (review?.kind !== 'advisorReview' || review.version !== 1 || review.visibility !== 'user') continue;
    const data = asRecord(review.payload)?.receipts;
    if (!Array.isArray(data) || data.length > 8) return [];
    const receipts: AdvisorReceipt[] = [];
    for (const item of data) {
      const slot = item?.slot;
      if (typeof slot !== 'string' || !/^(architect|analyst|reviewer|(?:custom|advisor)-[1-8])$/.test(slot)
        || receipts.some(r=>r.slot===slot) || !['completed','failed','skipped','timedOut'].includes(item.status)
        || !Number.isSafeInteger(item.tokens) || item.tokens < 0) return [];
      receipts.push({slot,status:item.status,tokens:item.tokens});
    }
    return receipts;
  }
  return [];
}
