import { useState, useCallback, useMemo, useRef, useEffect, useLayoutEffect } from 'react';
import * as api from './api';
import { streamStore } from './streamStore';
import { useStreamSelector } from './useStreamSelector';
import type { ApprovalRequest, UsageTotal } from '../types/conversation';
import type { StreamState } from './streamStore';
import type { StreamRoundEvent, ToolCallEvent, TraceEvent } from './streaming/protocol';
import type { AgentChatRequestInput } from './agentChatRequest';
import { agentTurnStateSuspendsStream } from './streaming/runEventLifecycle';
import { toast } from 'sonner';

const EMPTY_ROUNDS: StreamRoundEvent[] = [];
const EMPTY_TOOLS: ToolCallEvent[] = [];
const EMPTY_TRACE_EVENTS: TraceEvent[] = [];
const EMPTY_APPROVALS: ApprovalRequest[] = [];
const EMPTY_TASK_EVENTS: StreamState['taskEvents'] = [];

function transcript(state: StreamState | undefined) {
  return {
    streamText: state?.streamText ?? '',
    streamRounds: state?.streamRounds ?? EMPTY_ROUNDS,
    traceEvents: state?.traceEvents ?? EMPTY_TRACE_EVENTS,
    thinkingText: state?.thinkingText ?? '',
    isThinking: state?.isThinking ?? false,
  };
}

function session(state: StreamState | undefined) {
  const lastUsage: UsageTotal | null = state?.lastUsage ?? null;
  return {
    hasTraceOrRounds: Boolean(state?.traceEvents.length || state?.streamRounds.length),
    hasAnswer: Boolean(state?.streamText),
    toolCalls: state?.toolCalls ?? EMPTY_TOOLS,
    turnHandle: state?.turnHandle ?? null,
    turnTiming: state?.turnTiming ?? null,
    isStreaming: state?.isStreaming ?? false,
    error: state?.error ?? null,
    lastUsage,
    lastCached: state?.lastCached ?? false,
    finishReason: state?.finishReason ?? null,
    contextOverflow: state?.contextOverflow ?? false,
    rateLimited: state?.rateLimited ?? false,
    connectionState: state?.connectionState ?? null,
    autoCompacted: state?.autoCompacted ?? null,
    pendingApprovals: state?.pendingApprovals ?? EMPTY_APPROVALS,
    taskRun: state?.taskRun ?? null,
    taskEvents: state?.taskEvents ?? EMPTY_TASK_EVENTS,
  };
}

// The store publishes immutable field values. Keep each consumer's snapshot
// stable until one of its selected fields actually changes.
function useProjection<T extends Record<string, unknown>>(
  conversationId: string | null | undefined, project: (state: StreamState | undefined) => T,
): T {
  const selector = useMemo(() => {
    let previous: T | undefined;
    return (state: StreamState | undefined) => {
      const next = project(state);
      const cached = previous;
      if (cached && Object.keys(next).every(key => next[key] === cached[key])) return cached;
      previous = next;
      return next;
    };
  }, [project]);
  return useStreamSelector(conversationId ?? '', selector);
}

export function useStreamTranscript(conversationId?: string | null) {
  return useProjection(conversationId, transcript);
}

export function useSessionAgentStream(watchConversationId?: string | null) {
  const [sentId, setSentId] = useState<string | null>(null);
  const activeConversation = watchConversationId === undefined ? sentId : watchConversationId;
  useLayoutEffect(() => activeConversation ? streamStore.retainView(activeConversation) : undefined, [activeConversation]);
  const state = useProjection(activeConversation, session);
  const activeConversationRef = useRef(activeConversation);
  activeConversationRef.current = activeConversation;

  const send = useCallback(async (
    input: AgentChatRequestInput,
    options: { propagateErrors?: boolean } = {},
  ) => {
    const { conversationId } = input;
    activeConversationRef.current = conversationId;
    setSentId(conversationId);
    streamStore.startStream(conversationId);

    try {
      const handle = await api.agentChat(input);
      streamStore.bindTurnHandle(conversationId, handle);
      if (handle && agentTurnStateSuspendsStream(handle.state)) {
        streamStore.markResumableSuspension(conversationId);
      }
      return handle;
    } catch (err) {
      streamStore.sendError(conversationId, String(err));
      if (options.propagateErrors) throw err;
    }
  }, []);

  const stop = useCallback(async (conversationId: string) => {
    const before = streamStore.getStream(conversationId);
    const runId = before?.turnHandle?.runId ?? before?.taskRun?.id;
    const stillCurrent = () => {
      const current = streamStore.getStream(conversationId);
      return (current?.turnHandle?.runId ?? current?.taskRun?.id) === runId
        && current?.turnTiming?.startedAtEpochMs === before?.turnTiming?.startedAtEpochMs;
    };
    try {
      await api.agentStop(conversationId, runId ? { runId } : undefined);
      if (stillCurrent()) streamStore.markResumableSuspension(conversationId);
    } catch (error) {
      // Persistence failure can already have terminalized the backend run.
      // Reconcile that exact run instead of leaving the spinner until timeout.
      try {
        const runs = await api.getAgentTaskRuns(conversationId);
        const run = runs.find(candidate => candidate.id === runId);
        if (run && stillCurrent()) {
          streamStore.applyTaskSnapshot({ conversationId, type: 'taskRunUpdated', taskRun: run });
        }
      } catch { /* Retain live state if the backend cannot be reached. */ }
      if (stillCurrent()) toast.error(String(error));
    }
  }, []);

  const clearPreview = useCallback(() => {
    const convId = activeConversationRef.current;
    if (convId) streamStore.clearPreview(convId);
  }, []);

  const reset = useCallback(() => {
    const convId = activeConversationRef.current;
    if (convId) streamStore.clearStream(convId);
    activeConversationRef.current = null;
    setSentId(null);
  }, []);

  return { ...state, send, stop, clearPreview, reset, activeConversation };
}

export function useAgentStream(conversationId?: string | null) {
  const controls = useSessionAgentStream(conversationId);
  return { ...controls, ...useStreamTranscript(controls.activeConversation) };
}

/** Subscribe to the global run registry without coupling it to the open chat. */
export function useRunningConversationIds(): ReadonlySet<string> {
  const [runningIds, setRunningIds] = useState<ReadonlySet<string>>(
    () => new Set(streamStore.getRunningConversationIds()),
  );

  useEffect(() => {
    let current = new Set(streamStore.getRunningConversationIds());
    setRunningIds(current);
    const unsubscribe = streamStore.subscribe(changedId => {
      const running = streamStore.selectStream(changedId, state => Boolean(state?.isStreaming));
      if (current.has(changedId) === running) return;
      current = new Set(current);
      if (running) current.add(changedId);
      else current.delete(changedId);
      setRunningIds(current);
    });
    return unsubscribe;
  }, []);
  return runningIds;
}
