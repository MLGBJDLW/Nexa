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

// Streams survive navigation and can be observed by several mounted views.
// A late task snapshot alone does not identify a pending local launch.
interface PendingLaunch {
  key: string;
  stopTimer?: number;
  stopByKey?: Promise<boolean>;
}
const pendingLaunches = new WeakMap<StreamState, PendingLaunch>();
const stopping = new WeakSet<StreamState>();
const streamOwner = (id: string) => streamStore.selectStream(id, state => state);

async function stopRun(conversationId: string, owner: StreamState, target: api.AgentStopTarget) {
  if (stopping.has(owner)) return false;
  stopping.add(owner);
  const stillCurrent = () => streamOwner(conversationId) === owner
    && (!('runId' in target) || streamStore.getRunId(conversationId) === target.runId);
  try {
    await api.agentStop(conversationId, target);
    if (stillCurrent() && owner.isStreaming) streamStore.markResumableSuspension(conversationId);
    return true;
  } catch (error) {
    // Persistence failure can already have terminalized the backend run.
    if ('runId' in target && stillCurrent()) {
      try {
        const runs = await api.getAgentTaskRuns(conversationId);
        const run = runs.find(candidate => candidate.id === target.runId);
        if (run && stillCurrent()) {
          streamStore.applyTaskSnapshot({ conversationId, type: 'taskRunUpdated', taskRun: run });
        }
      } catch { /* Retain live state if the backend cannot be reached. */ }
    }
    if (stillCurrent()) toast.error(String(error));
    return false;
  } finally {
    stopping.delete(owner);
  }
}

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
    owner: state,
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
  const { owner, ...state } = useProjection(activeConversation, session);
  const displayedRunId = activeConversation ? streamStore.getRunId(activeConversation) : undefined;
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
    const launched = streamOwner(conversationId)!;
    const launch: PendingLaunch = { key: '' };
    pendingLaunches.set(launched, launch);

    try {
      const handle = await api.agentChat(input, key => { launch.key = key; });
      const ownsView = streamOwner(conversationId) === launched;
      if (ownsView) streamStore.bindTurnHandle(conversationId, handle);
      if ((launch.stopTimer !== undefined || launch.stopByKey) && handle?.runId) {
        // Binding may replace a projection claimed by a stale early event.
        // A superseded launch can still honor its own Stop without rebinding.
        const bound = ownsView ? streamOwner(conversationId)! : launched;
        void Promise.resolve(launch.stopByKey).then(stopped => {
          if (!stopped) void stopRun(conversationId, bound, { runId: handle.runId });
          else if (bound !== launched && streamOwner(conversationId) === bound && bound.isStreaming) {
            streamStore.markResumableSuspension(conversationId);
          }
        });
      }
      if (ownsView && handle && agentTurnStateSuspendsStream(handle.state)) {
        streamStore.markResumableSuspension(conversationId);
      }
      return handle;
    } catch (err) {
      if (streamOwner(conversationId) === launched) streamStore.sendError(conversationId, String(err));
      if (options.propagateErrors) throw err;
    } finally {
      window.clearTimeout(launch.stopTimer);
      pendingLaunches.delete(launched);
    }
  }, []);

  const stop = useCallback((conversationId: string) => {
    if (!owner?.isStreaming || conversationId !== activeConversation || streamOwner(conversationId) !== owner) return;
    const launch = pendingLaunches.get(owner);
    if (launch) {
      // Prefer the acknowledgement. A slow or lost reply can still be
      // stopped via the exact key committed by this launch transaction.
      launch.stopTimer ??= window.setTimeout(() => {
        launch.stopByKey = stopRun(conversationId, owner, { idempotencyKey: launch.key });
        // A failed lookup leaves Stop available even if the acknowledgement
        // never arrives. The original intent also survives a late reply.
        void launch.stopByKey.then(stopped => { if (!stopped) launch.stopTimer = undefined; });
      }, 1_000);
      return;
    }
    const runId = owner.turnHandle?.runId ?? displayedRunId;
    if (runId) void stopRun(conversationId, owner, { runId });
  }, [activeConversation, displayedRunId, owner]);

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
