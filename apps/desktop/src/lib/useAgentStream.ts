import { useState, useCallback, useMemo, useRef, useEffect, useLayoutEffect } from 'react';
import * as api from './api';
import { streamStore } from './streamStore';
import { useStreamSelector } from './useStreamSelector';
import type { ApprovalRequest, UsageTotal } from '../types/conversation';
import type { StreamState } from './streamStore';
import type { StreamRoundEvent, ToolCallEvent, TraceEvent } from './streaming/protocol';
import type { AgentChatRequestInput } from './agentChatRequest';
import { agentTurnStateSuspendsStream } from './streaming/runEventLifecycle';
import { advisorPending } from './streaming/taskTimeline';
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
  stopRequested?: boolean;
  stopTimer?: number;
  stopByKey?: Promise<boolean>;
}
const pendingLaunches = new WeakMap<StreamState, PendingLaunch>();
const stopping = new WeakSet<StreamState>();
const streamOwner = (id: string) => streamStore.selectStream(id, state => state);

async function stopRun(conversationId: string, owner: StreamState, target: api.AgentStopTarget, deferErrorToReceipt = false) {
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
    if (!deferErrorToReceipt && stillCurrent()) toast.error(String(error));
    return false;
  } finally {
    stopping.delete(owner);
  }
}

function stopPendingLaunch(conversationId: string, owner: StreamState, launch: PendingLaunch, immediate = false) {
  launch.stopRequested = true;
  if (launch.stopByKey) return;
  const byKey = () => {
    launch.stopTimer = undefined;
    if (!launch.key) return;
    launch.stopByKey = stopRun(conversationId, owner, { idempotencyKey: launch.key }, immediate);
    // A pre-commit lookup may miss. Allow another attempt while retaining
    // the stop intent for the authoritative run ID in a later reply.
    void launch.stopByKey.then(stopped => { if (!stopped) launch.stopByKey = undefined; });
  };
  if (immediate) {
    window.clearTimeout(launch.stopTimer);
    byKey();
  } else {
    launch.stopTimer ??= window.setTimeout(byKey, 1_000);
  }
}

function transcript(state: StreamState | undefined) {
  return {
    fastAnswerOnly:state?.fastAnswerOnly===true,
    waitingForSubagents: state?.waitingForSubagents === true,
    streamText: state?.streamText ?? '',
    streamRounds: state?.streamRounds ?? EMPTY_ROUNDS,
    traceEvents: state?.traceEvents ?? EMPTY_TRACE_EVENTS,
    thinkingText: state?.thinkingText ?? '',
    isThinking: state?.isThinking ?? false,
  };
}

function session(state: StreamState | undefined) {
  const lastUsage: UsageTotal | null = state?.lastUsage ?? null;
  const latest = state?.traceEvents[state.traceEvents.length - 1];
  const review = latest?.kind === 'status' ? latest.advisorReview : undefined;
  return {
    owner: state,
    hasTraceOrRounds: Boolean(state?.traceEvents.length || state?.streamRounds.length),
    hasAnswer: Boolean(state?.streamText),
    advisorPhase: review ? review.receipts.some(advisorPending) ? 'reviewing' : 'awaiting_model' : null,
    waitingForSubagents: state?.waitingForSubagents === true,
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
    options: { propagateErrors?: boolean; signal?: AbortSignal } = {},
  ) => {
    const { signal } = options;
    signal?.throwIfAborted();
    const { conversationId } = input;
    activeConversationRef.current = conversationId;
    setSentId(conversationId);
    streamStore.startStream(conversationId);
    const launched = streamOwner(conversationId)!;
    const launch: PendingLaunch = { key: '' };
    pendingLaunches.set(launched, launch);
    // A new conversation has no displayed owner until its first request
    // returns. Keep Stop scoped to this exact launch across navigation.
    const abort = () => stopPendingLaunch(conversationId, launched, launch, true);

    try {
      const request = api.agentChat(input, key => { launch.key = key; });
      if (signal?.aborted) abort();
      else signal?.addEventListener('abort', abort, { once: true });
      const handle = await request;
      const ownsView = streamOwner(conversationId) === launched;
      if (ownsView) streamStore.bindTurnHandle(conversationId, handle);
      if (launch.stopRequested && handle?.runId) {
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
      if (signal && ownsView && handle?.runId && !signal.aborted) {
        // A second renderer can still display the launch until it receives
        // the run snapshot. A late abort is valid only for this exact owner.
        const confirmed = streamOwner(conversationId);
        const runId = handle.runId;
        signal.addEventListener('abort', () => {
          if (confirmed?.isStreaming && streamOwner(conversationId) === confirmed &&
              streamStore.getRunId(conversationId) === runId) {
            void stopRun(conversationId, confirmed, {runId});
          }
        }, {once:true});
      }
      return handle;
    } catch (err) {
      // An interrupted voice offer can be revoked before the host creates
      // a turn. There is then no durable key to stop and no terminal event
      // to clear this projection. Never settle a replacement or a bound run.
      const data = input.userArtifacts;
      if (signal?.aborted && data && !Array.isArray(data) &&
          data.kind === 'fastComputerUse' && typeof data.computerUseTicket === 'string' &&
          streamOwner(conversationId) === launched && !streamStore.getRunId(conversationId)) {
        streamStore.markResumableSuspension(conversationId);
        return;
      }
      if (signal?.aborted && launch.key) {
        // A missing receipt can follow a successful commit. Retry a missed
        // lookup only with this same key. A newer run is never a substitute.
        const stopped = await launch.stopByKey
          || await stopRun(conversationId, launched, { idempotencyKey: launch.key });
        // The host only accepts an exact key after its transaction commits.
        // Preserve that paused conversation even if the start reply was lost.
        if (stopped) return;
      } else if (streamOwner(conversationId) === launched) {
        streamStore.sendError(conversationId, String(err));
      }
      if (options.propagateErrors) throw err;
    } finally {
      signal?.removeEventListener('abort', abort);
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
      stopPendingLaunch(conversationId, owner, launch);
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
