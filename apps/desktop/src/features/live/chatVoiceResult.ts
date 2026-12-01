import { getAgentTaskRuns, getConversationTimelineDetails } from '../../lib/api';
import { streamStore } from '../../lib/streamStore';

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
      if (state.taskRun?.phase === 'awaiting_user_input' || state.turnHandle?.state === 'awaitingUserInput') return finish('The task needs a response in this chat.');
      if (state.isStreaming) return;
      if (state.error) { cleanup(); reject(new Error(state.error)); return; }
      finish(state.streamText.trim() || null);
    };
    const unsubscribe = streamStore.subscribe(check);
    function cleanup() { unsubscribe(); signal.removeEventListener('abort', abort); }
    signal.addEventListener('abort', abort, { once: true });
    check(conversationId);
  });
  signal.throwIfAborted();
  if (result) return result;
  const runs = await getAgentTaskRuns(conversationId);
  const run = runs.find(item => item.id === runId);
  if (!run) throw new Error('Chat task result unavailable');
  if (run.errorMessage) throw new Error(run.errorMessage);
  const details = await getConversationTimelineDetails(conversationId, run.userMessageId);
  const turn = details.turns.find(item => item.id === run.turnId);
  const answer = details.messages.find(item => item.id === turn?.assistantMessageId);
  signal.throwIfAborted();
  return answer?.content.trim() || run.summary?.trim() || `Chat task status: ${run.status}`;
}
