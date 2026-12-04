import { getAgentTaskRunSummary, getConversationTimelinePage } from '../../lib/api';
import { streamStore } from '../../lib/streamStore';

function suspensionMessage(status?: string | null, phase?: string | null) {
  if (status === 'awaitingUserInput' || status === 'awaiting_user_input' || phase === 'awaiting_user_input') return 'The task needs a response in this chat.';
  if (status === 'paused' || phase === 'paused') return 'The task is paused. Resume it in this chat.';
  return null;
}

// Follow only the run that accepted this request. A stopped voice session
// releases its listener while the ordinary chat task can keep working.
export async function chatVoiceResult(conversationId: string, runId: string, signal: AbortSignal): Promise<string> {
  signal.throwIfAborted();
  const result = await new Promise<string | null>((resolve, reject) => {
    const finish = (value: string | null) => { cleanup(); resolve(value); };
    const abort = () => { cleanup(); reject(new DOMException('Voice session stopped', 'AbortError')); };
    const check = (id: string) => {
      if (id !== conversationId) return;
      const state = streamStore.getStream(id);
      if (!state || (state.turnHandle?.runId ?? state.taskRun?.id) !== runId) return finish(null);
      const handle = state.turnHandle?.state;
      const suspended = suspensionMessage(state.taskRun?.status, state.taskRun?.phase)
        ?? suspensionMessage(typeof handle === 'object' ? handle.terminal : handle);
      if (suspended) return finish(suspended);
      if (state.isStreaming) return;
      if (state.error) { cleanup(); reject(new Error(state.error)); return; }
      // A pause event can settle the stream before its task snapshot arrives.
      // Only the durable turn can identify the final answer at that boundary.
      finish(null);
    };
    const unsubscribe = streamStore.subscribe(check);
    function cleanup() { unsubscribe(); signal.removeEventListener('abort', abort); }
    signal.addEventListener('abort', abort, { once: true });
    check(conversationId);
  });
  signal.throwIfAborted();
  if (result) return result;
  const run = (await getAgentTaskRunSummary(runId))?.run;
  signal.throwIfAborted();
  if (!run || run.conversationId !== conversationId) throw new Error('Chat task result unavailable');
  const suspended = suspensionMessage(run.status, run.phase);
  if (suspended) return suspended;
  if (run.errorMessage) throw new Error(run.errorMessage);
  if (run.status !== 'completed') return `Chat task status: ${run.status}`;
  // The page projection reads each turn's assistant message by its canonical
  // ID, including when newer voice transcripts intervene before that answer.
  const page = await getConversationTimelinePage(conversationId, { anchorMessageId: run.userMessageId, limit: 2 });
  const turn = page.turns.find(item => item.id === run.turnId);
  const answer = page.messages.find(item => item.id === turn?.assistantMessageId);
  signal.throwIfAborted();
  return answer?.content.trim() || run.summary?.trim() || `Chat task status: ${run.status}`;
}
