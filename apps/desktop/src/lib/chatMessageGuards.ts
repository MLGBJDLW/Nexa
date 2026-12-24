import type { ConversationMessage, ConversationTimelineEntry, ConversationTurn } from '../types/conversation';

function artifactKind(message: ConversationMessage): string | null {
  const artifacts = message.artifacts;
  if (!artifacts || Array.isArray(artifacts) || typeof artifacts !== 'object') {
    return null;
  }
  const kind = (artifacts as Record<string, unknown>).kind;
  return typeof kind === 'string' ? kind : null;
}

export function isSteeringMessage(message: ConversationMessage): boolean {
  return message.role === 'user'
    && (message.id.startsWith('temp-steer-') || artifactKind(message) === 'steering');
}

// Matches the durable timeline's ROOT_PREDICATE. A continuation shares its
// original turn and cannot be the start of a replacement transcript.
export function isTurnPrompt(message: ConversationMessage): boolean {
  if (message.role !== 'user' || isSteeringMessage(message)) return false;
  const kind = artifactKind(message);
  return kind !== 'questionResponse' && kind !== 'checkpointContinuation' && kind !== 'replayableRuntimeContext';
}

export function promptRequiresPlan(message: ConversationMessage): boolean {
  const data = message.artifacts;
  if (!data || Array.isArray(data)) return false;
  const marker = data.executionMode;
  return (data.kind === 'executionMode' && data.mode === 'plan')
    || (!!marker && typeof marker === 'object' && (marker as Record<string, unknown>).mode === 'plan');
}

export function replyRetryTail(messages: ConversationMessage[], turns: ConversationTurn[], entries: ConversationTimelineEntry[] = []) {
  for (let index = messages.length - 1; index >= 0; index--) {
    if (!isTurnPrompt(messages[index])) continue;
    const userMessageId = messages[index].id;
    const turn = turns.find(item => item.userMessageId === userMessageId && item.conversationId === messages[index].conversationId);
    const entry = entries.find(item => item.anchor.messageId === userMessageId);
    if (entry && entry.turnId !== (turn?.id ?? null)) return undefined;
    return { userMessageId, turnId: turn?.id ?? null, ...(entry && {detailRevision: entry.detailRevision}) };
  }
  return undefined;
}

export function isOptimisticSteeringMessage(message: ConversationMessage): boolean {
  return message.id.startsWith('temp-steer-') && isSteeringMessage(message);
}

export function isGoalMessage(message: ConversationMessage): boolean {
  return message.role === 'user'
    && (artifactKind(message) === 'goal' || artifactKind(message) === 'agentGoal');
}

export function goalObjectiveFromMessage(message: ConversationMessage): string {
  const artifacts = message.artifacts;
  if (artifacts && !Array.isArray(artifacts) && typeof artifacts === 'object') {
    const objective = (artifacts as Record<string, unknown>).objective;
    if (typeof objective === 'string' && objective.trim().length > 0) {
      return objective.trim();
    }
  }
  return message.content.trim();
}

export function isCompactionSummaryMessage(message: ConversationMessage): boolean {
  if (message.role !== 'system') return false;
  const lower = message.content.toLowerCase();
  return (
    lower.includes('earlier conversation context') ||
    lower.includes('auto-compacted') ||
    lower.includes('compacted context')
  );
}
