import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useState } from 'react';
import { useForegroundRead } from './useForegroundRead';

export interface GitWorkspaceStatus {
  sourceId: string;
  root: string;
  branch: string;
  oid: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  files: Array<{ path: string; index: string; worktree: string }>;
  truncated: boolean;
}

export interface GitWorkspaceSnapshot {
  repos: GitWorkspaceStatus[];
  issues: Array<{ sourceId: string; root: string; message: string }>;
  checkedSources: number;
}

const EMPTY_SNAPSHOT: GitWorkspaceSnapshot = { repos: [], issues: [], checkedSources: 0 };

export function useGitWorkspace(conversationId: string | null | undefined, active: boolean, revision: string) {
  const [state, setState] = useState<{ id: string; snapshot: GitWorkspaceSnapshot; error: string | null } | null>(null);
  const [diffRevision, setDiffRevision] = useState(0);
  const read = useCallback(async () => {
    const snapshot = await invoke<GitWorkspaceSnapshot | GitWorkspaceStatus[]>('conversation_git_status_cmd', { conversationId });
    return Array.isArray(snapshot) ? { ...EMPTY_SNAPSHOT, repos: snapshot, checkedSources: snapshot.length } : snapshot ?? EMPTY_SNAPSHOT;
  }, [conversationId]);
  const request = useForegroundRead(conversationId ? read : null, next => {
    if (!conversationId) return;
    setState(previous => {
      // Keep repository identities stable so an unchanged scan cannot spawn
      // another Git process for each open diff.
      if (previous?.id === conversationId && JSON.stringify(previous.snapshot.repos) === JSON.stringify(next.repos)) {
        if (!previous.error && previous.snapshot.checkedSources === next.checkedSources
          && JSON.stringify(previous.snapshot.issues) === JSON.stringify(next.issues)) return previous;
        return { id: conversationId, snapshot: { ...next, repos: previous.snapshot.repos }, error: null };
      }
      return { id: conversationId, snapshot: next, error: null };
    });
  }, {
    revision: JSON.stringify([active, revision]), settleMs: 150,
    pollMs: current => current?.checkedSources === 0 && !current.issues.length ? 60_000 : active ? 5000 : 15000,
    onError: error => {
      if (conversationId) setState(previous => ({
        id: conversationId,
        snapshot: previous?.id === conversationId ? previous.snapshot : EMPTY_SNAPSHOT,
        error: String(error),
      }));
    },
  });
  const refresh = useCallback(() => {
    setDiffRevision(value => value + 1);
    request();
  }, [request]);
  useEffect(() => {
    if (!conversationId) return;
    window.addEventListener('nexa:workspace-changed', refresh);
    return () => window.removeEventListener('nexa:workspace-changed', refresh);
  }, [conversationId, refresh]);
  useEffect(() => setDiffRevision(value => value + 1), [revision]);
  const current = state?.id === conversationId ? state : null;
  return { ...(current?.snapshot ?? EMPTY_SNAPSHOT), error: current?.error ?? null, loaded: current !== null, diffRevision, refresh };
}

export const getGitDiff = (conversationId: string, sourceId: string, path: string, staged: boolean) =>
  invoke<string>('conversation_git_diff_cmd', { conversationId, sourceId, path, staged });
