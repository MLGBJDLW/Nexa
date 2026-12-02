import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useRef, useState } from 'react';
import { listAgentTaskRunSummaries, type StructuredPreview } from '../../lib/api';
import type { AgentTaskRunListItem, AgentTaskRunPageCursor } from '../../types/conversation';

export interface WorkerCandidate {
  id: string;
  conversationId: string;
  conversationTitle?: string | null;
  label: string;
  mode: 'git_worktree' | 'artifact_staging';
  status: 'ready' | 'applying' | 'accepted' | 'discarded';
  summary: string;
  prerequisiteIds?: string[];
  canPreview?: boolean;
  hasBackup?: boolean;
  privacyRevision?: string;
  review?: {
    durationMs: number;
    totalTokens?: number | null;
    estimatedCostMicros?: number | null;
    currency?: string | null;
    checks: { tool: string; gates?: string[]; status: string; durationMs?: number | null; detail?: string | null }[];
    requiredChecks?: string[];
    verdict?: string | null;
    winner?: boolean | null;
    rationale?: string | null;
  } | null;
}

export interface CandidateClient {
  list: (conversationId?: string, projectId?: string | null) => Promise<WorkerCandidate[]>;
  diff: (candidate: WorkerCandidate) => Promise<{ text: string; truncated: boolean; documents?: { items: CandidateDocument[]; partial: boolean } }>;
  decide?: (candidate: WorkerCandidate, accept: boolean) => Promise<unknown>;
}

export interface CandidateDocument {
  path: string;
  before: StructuredPreview | null;
  after: StructuredPreview | null;
  removed: string[];
  added: string[];
  partial: boolean;
  thumbnails?: Partial<Record<'before' | 'after', string | null>>;
  citations?: { id: string; available: boolean }[];
}

export const desktopCandidates: CandidateClient = {
  list: (conversationId, projectId) => invoke('list_worker_candidates_cmd', { conversationId: conversationId ?? null, projectId: projectId ?? null }),
  diff: ({ conversationId, id }) => invoke('read_worker_candidate_diff_cmd', { conversationId, id }),
  decide: ({ conversationId, id }, accept) => invoke('decide_worker_candidate_cmd', { conversationId, id, accept }),
};

export const undecided = (candidate: WorkerCandidate) => ['ready', 'applying'].includes(candidate.status);
export const candidateKey = ({ conversationId, id }: Pick<WorkerCandidate, 'conversationId' | 'id'>) => JSON.stringify([conversationId, id]);

export async function loadFleetRuns(status: 'active' | 'attention', projectId?: string | null) {
  const runs: AgentTaskRunListItem[] = [];
  let cursor: AgentTaskRunPageCursor | null = null;
  const pages = new Set<string>();
  do {
    const page = await listAgentTaskRunSummaries(100, cursor, status, projectId);
    runs.push(...page.items);
    cursor = page.nextCursor ?? null;
    if (cursor && pages.has(cursor.id)) throw new Error('Task pagination cursor repeated');
    if (cursor) pages.add(cursor.id);
  } while (cursor);
  return runs;
}

// The host owns the records. Refresh after workspace mutations, completed tools and
// refocusing the window, with a foreground poll for changes made by a paired client.
export function useFleetRead<T>(read: () => Promise<T>, revision?: string, retainOnError = true) {
  const [snapshot, setSnapshot] = useState<{ read: typeof read; value?: T; error?: string }>();
  const pendingRefresh = useRef<() => void>(() => {});
  const refresh = useCallback(() => { pendingRefresh.current(); }, []);
  useEffect(() => {
    let active = true;
    let busy = false;
    let dirty = false;
    const run = async () => {
      if (!active || document.hidden) return;
      if (busy) { dirty = true; return; }
      busy = true;
      try {
        const value = await read();
        if (active) setSnapshot({ read, value });
      } catch (cause) {
        if (active) setSnapshot(previous => ({ read, value: retainOnError && previous?.read === read ? previous.value : undefined, error: String(cause) }));
      } finally {
        busy = false;
        if (active && dirty) { dirty = false; void run(); }
      }
    };
    pendingRefresh.current = run;
    const interval = window.setInterval(run, 10000);
    window.addEventListener('focus', run);
    window.addEventListener('nexa:workspace-changed', run);
    document.addEventListener('visibilitychange', run);
    return () => {
      active = false;
      window.clearInterval(interval);
      window.removeEventListener('focus', run);
      window.removeEventListener('nexa:workspace-changed', run);
      document.removeEventListener('visibilitychange', run);
    };
  }, [read, retainOnError]);
  useEffect(refresh, [read, refresh, revision]);
  return { value: snapshot?.read === read ? snapshot.value : undefined, error: snapshot?.read === read ? snapshot.error : undefined, refresh };
}
