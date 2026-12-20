import type { TurnModelSelection } from '../models/modelChoices';

export interface ChatConnection {
  id: string;
  name: string;
  model: string;
  isDefault: boolean;
  provider?: string;
  baseUrl?: string | null;
  presetId?: string | null;
  externalAgent?: boolean;
  defaultSelection?: TurnModelSelection;
}

export interface ChatConversation {
  id: string;
  title: string;
  model: string;
  provider?: string;
  agentConfigId?: string | null;
  modelSelection?: TurnModelSelection | null;
}

export interface ChatModelRoute {
  connectionId: string;
  provider?: string;
  modelSelection: TurnModelSelection | null;
}

export function modelDefaults(connection: ChatConnection): TurnModelSelection {
  return connection.defaultSelection ?? {
    model: connection.model, reasoningEnabled: null, reasoningEffort: null, thinkingBudget: null,
  };
}

export function sameModelChoice(left: TurnModelSelection, right: TurnModelSelection): boolean {
  return left.model === right.model && left.reasoningEffort === right.reasoningEffort &&
    (left.serviceTier ?? null) === (right.serviceTier ?? null) && left.thinkingBudget === right.thinkingBudget &&
    (left.reasoningEnabled ?? true) === (right.reasoningEnabled ?? true);
}

export function resolveChatModel(
  connections: ChatConnection[], conversationId: string, chat: ChatConversation | undefined,
  draft: ChatModelRoute | null,
): ChatModelRoute {
  const id = draft?.connectionId ?? chat?.agentConfigId;
  const provider = draft?.provider ?? (draft ? undefined : chat?.provider);
  let connection: ChatConnection | undefined;
  if (id) {
    connection = connections.find(item => item.id === id && (!provider || !item.provider || item.provider === provider));
  } else if (!conversationId) {
    connection = connections.find(item => item.isDefault) ?? connections[0];
  } else if (chat) {
    // Old hosts did not expose a connection ID. Select automatically only
    // when the available account is unambiguous for this saved route.
    const candidates = connections.filter(item => provider ? item.provider === provider : item.model === chat.model);
    if (candidates.length === 1) connection = candidates[0];
  }
  const legacySelection = chat?.model
    ? { model: chat.model, reasoningEnabled: null, reasoningEffort: null, thinkingBudget: null }
    : null;
  return {
    connectionId: connection?.id ?? '', provider: connection?.provider,
    // On desktop a null override reuses this conversation's previous model
    // when the connection hasn't changed. Resolve an explicit reset (including
    // old drafts with a null choice) to the same settings shown by the picker.
    modelSelection: draft ? draft.modelSelection ?? (connection ? modelDefaults(connection) : null)
      : chat?.modelSelection ?? legacySelection ?? connection?.defaultSelection ?? null,
  };
}

export function readChatModelDraft(key: string): ChatModelRoute | null {
  try {
    const route = JSON.parse(localStorage.getItem(key) ?? 'null') as ChatModelRoute | null;
    if (!route || typeof route.connectionId !== 'string') return null;
    if (route.modelSelection === null) return route;
    if (typeof route.modelSelection?.model !== 'string') return null;
    // Older custom editors persisted a blank input. Retain the chosen account.
    return route.modelSelection.model.trim() ? route : { ...route, modelSelection: null };
  } catch {
    return null;
  }
}
