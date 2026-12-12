import { isSteeringMessage } from '../../lib/chatMessageGuards.ts';
import { buildCitationMap, type CitationCardData } from '../../lib/citationParser.ts';
import type { ToolCallEvent } from '../../lib/streaming/protocol';
import type { ArtifactPayload, ConversationMessage } from '../../types/conversation';
import type { CitationLookup } from '../../components/chat/markdownComponents';

type Revision = { index: number; card: CitationCardData };
type TurnCards = Map<string, Revision[]>;

// Retain changes to each chunk, not a full copy of the turn at every reply.
// A later tool can correct a card without changing previously rendered text.
function lookupAt(cards: TurnCards, index: number): CitationLookup {
  return {
    getCard(id) {
      const revisions = cards.get(id);
      if (!revisions) return undefined;
      let low = 0;
      let high = revisions.length;
      while (low < high) {
        const mid = Math.floor((low + high) / 2);
        if (revisions[mid].index <= index) low = mid + 1;
        else high = mid;
      }
      return revisions[low - 1]?.card;
    },
  };
}

export function indexMessageTools(messages: ConversationMessage[]) {
  const messageToolCalls = new Map<number, Map<string, ConversationMessage>>();
  const messageCitationLookups = new Map<number, CitationLookup>();
  const all = new Map<string, CitationCardData>();
  let cards: TurnCards = new Map();
  let owner: number | undefined;

  messages.forEach((message, index) => {
    // Only contiguous tool results belong to an assistant's calls. Unattached
    // results still contribute to the conversation-wide trace lookup.
    if (message.role !== 'tool') {
      owner = message.role === 'assistant' && message.toolCalls.length ? index : undefined;
      if (message.role === 'user' && !isSteeringMessage(message)) cards = new Map();
      if (message.role === 'assistant' && (cards.size || owner !== undefined)) {
        messageCitationLookups.set(index, lookupAt(cards, index));
      }
      return;
    }

    if (owner !== undefined && message.toolCallId != null) {
      const results = messageToolCalls.get(owner) ?? new Map<string, ConversationMessage>();
      if (!results.has(message.toolCallId)) results.set(message.toolCallId, message);
      messageToolCalls.set(owner, results);
    }
    if (!message.artifacts) return;
    for (const [id, card] of buildCitationMap([message])) {
      // Match buildCitationMap's preference for cards with verifiable locations
      // separately in the conversation and in the current user turn.
      if (card.evidenceRef || !all.get(id)?.evidenceRef) all.set(id, card);
      if (owner === undefined) continue;
      const revisions = cards.get(id) ?? [];
      const latest = revisions[revisions.length - 1];
      if (!card.evidenceRef && latest?.card.evidenceRef) continue;
      if (latest?.index === owner) latest.card = card;
      else revisions.push({ index: owner, card });
      cards.set(id, revisions);
    }
  });
  const allToolCitationLookup: CitationLookup = { getCard: id => all.get(id) };
  return { messageToolCalls, messageCitationLookups, allToolCitationLookup };
}

// Progress ticks replace tool events while retaining their immutable artifacts.
// Keep only the current stream's evidence inputs, in order, for both lookups
// and feedback. A completion transition must refresh feedback even with the
// same artifacts.
export function createStreamArtifactSelector() {
  let previous: { artifacts: ArtifactPayload; done: boolean }[] = [];
  return (tools: Pick<ToolCallEvent, 'status' | 'artifacts'>[]) => {
    let index = 0;
    for (const { artifacts, status } of tools) {
      if (!artifacts) continue;
      const prior = previous[index++];
      if (prior?.artifacts !== artifacts || prior.done !== (status === 'done')) {
        previous = tools.flatMap(tool => tool.artifacts
          ? [{ artifacts: tool.artifacts, done: tool.status === 'done' }]
          : []);
        return previous;
      }
    }
    if (index !== previous.length) previous = previous.slice(0, index);
    return previous;
  };
}
