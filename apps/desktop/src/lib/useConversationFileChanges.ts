import { useMemo, useState } from 'react';
import { getConversationFileChanges, type TurnFileChangeSummary } from './api';
import type { ToolCallEvent } from './streaming/protocol';
import { useForegroundRead } from './useForegroundRead';

/** Unknown tools can write files. Explicit read-only observations do not
 * invalidate Git or the file ledger. Delegated work can outlive its tool. */
export function useWorkspaceToolActivity(calls: ToolCallEvent[]) {
  return useMemo(() => {
    let active = false;
    const completed: string[] = [];
    for (const call of calls) {
      const worker = (call.renderKind ?? call.capabilities?.renderKind) === 'subagent';
      if (!worker && call.capabilities?.readOnly) continue;
      if (worker || call.status === 'running' || call.status === 'starting') active = true;
      if (call.status === 'done' || call.status === 'error' || call.status === 'cancelled' || call.status === 'timedOut') {
        completed.push(call.callId, call.status);
      }
    }
    return { active, revision: JSON.stringify(completed) };
  }, [calls]);
}

const EMPTY_SUMMARIES = new Map<string, TurnFileChangeSummary>();

export function useConversationFileChanges(conversationId: string | null | undefined, active: boolean, completedTools: string, turnIds: string[]) {
  const turnKey = JSON.stringify([...new Set(turnIds)].sort());
  const [state, setState] = useState<{ conversationId: string; summaries: Map<string, TurnFileChangeSummary> } | null>(null);
  const read = useMemo(() => {
    if (!conversationId || turnKey === '[]') return null;
    const ids: string[] = JSON.parse(turnKey);
    return () => getConversationFileChanges(conversationId, ids);
  }, [conversationId, turnKey]);
  useForegroundRead(read, values => {
    if (!conversationId || !Array.isArray(values)) return;
    setState(previous => {
      const old = previous?.conversationId === conversationId ? previous.summaries : null;
      if (old?.size === values.length && values.every(value => {
        const prior = old.get(value.turnId);
        return prior && prior.revision === value.revision && prior.pending === value.pending && prior.partial === value.partial;
      })) return previous;
      return { conversationId, summaries: new Map(values.map(value => [value.turnId, value])) };
    });
  }, {
    revision: JSON.stringify([active, completedTools]),
    event: 'nexa:workspace-changed',
    pollMs: values => active || values?.some(summary => summary.pending) ? 2000 : null,
    onError: error => console.warn('Could not refresh recorded file changes', error),
  });
  return turnIds.length && state && state.conversationId === conversationId ? state.summaries : EMPTY_SUMMARIES;
}
