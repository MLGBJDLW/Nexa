import type { LiveConnection, LiveProtocol, LiveTransport } from './liveTransport';

export const duplexProviders = {
  openAiRealtime: { name: 'OpenAI Realtime', preset: 'openai', model: 'gpt-realtime-2.1' },
  geminiLive: { name: 'Gemini Live', preset: 'google', model: 'gemini-3.8-live' },
  qwenRealtime: { name: 'Qwen Omni Realtime', preset: 'alibaba-model-studio', model: 'qwen3.5-omni-flash-realtime' },
  qwenAudioLive: { name: 'Qwen Audio 3.1 Live', preset: 'alibaba-model-studio', model: 'qwen-audio-4.0-realtime-preview' },
} satisfies Record<LiveProtocol, { name: string; preset: string; model: string }>;

export interface DuplexSelection {
  connectionId: string;
  protocol: LiveProtocol;
  model: string;
}

export function isLiveProtocol(value: unknown): value is LiveProtocol {
  return typeof value === 'string' && Object.prototype.hasOwnProperty.call(duplexProviders, value);
}

export function supportsDuplex(connection: LiveConnection, protocol: LiveProtocol) {
  return connection.voiceConversation && connection.nativeProtocols.includes(protocol);
}

export function duplexModels(connection: LiveConnection, protocol: LiveProtocol) {
  return connection.duplexModels?.[protocol] ?? [duplexProviders[protocol].model];
}

export function acceptsDuplexSelection(connections: LiveConnection[], selection: DuplexSelection) {
  const connection = connections.find(item => item.id === selection.connectionId);
  return Boolean(connection && isLiveProtocol(selection.protocol) &&
    supportsDuplex(connection, selection.protocol) && duplexModels(connection, selection.protocol).includes(selection.model));
}

export function legacyDuplexPreference(scope?: string): DuplexSelection | null {
  if (!scope) return null;
  for (const prefix of ['nexa.chat.duplex:', 'nexa.live.setup:']) {
    try {
      const value = JSON.parse(localStorage.getItem(prefix + scope) ?? 'null');
      const model = typeof value?.nativeModel === 'string' && value.nativeModel ? value.nativeModel : value?.model;
      if (value && (prefix === 'nexa.chat.duplex:' || value.voiceConversation === true) &&
          typeof value.connectionId === 'string' && value.connectionId && isLiveProtocol(value.protocol) &&
          typeof model === 'string' && model) {
        return { connectionId: value.connectionId, protocol: value.protocol, model };
      }
    } catch { /* An older entry may be absent, unreadable or malformed. */ }
  }
  return null;
}

export async function readDuplexPreference(transport: LiveTransport, requested?: DuplexSelection) {
  if (transport.duplexPreference) return await transport.duplexPreference() ?? requested ?? null;
  return requested ?? legacyDuplexPreference(transport.preferenceKey);
}

export function defaultDuplexSelection(connections: LiveConnection[]): DuplexSelection | null {
  const eligible = connections.flatMap(connection => {
    if (!connection.voiceConversation) return [];
    const protocols = connection.nativeProtocols.filter(isLiveProtocol);
    const protocol = protocols.find(value => duplexModels(connection, value).includes(connection.model))
      ?? protocols.find(value => duplexModels(connection, value).length > 0);
    if (!protocol) return [];
    const models = duplexModels(connection, protocol);
    const model = models.includes(connection.model) ? connection.model : models[0];
    return [{ isDefault: connection.isDefault, selection: { connectionId: connection.id, protocol, model } }];
  });
  const connection = eligible.find(item => item.isDefault) ?? (eligible.length === 1 ? eligible[0] : null);
  return connection?.selection ?? null;
}

export async function resolveDuplexPreference(transport: LiveTransport, connections: LiveConnection[], requested?: DuplexSelection): Promise<DuplexSelection | null> {
  const saved = await readDuplexPreference(transport, requested);
  if (saved) return acceptsDuplexSelection(connections, saved) ? saved : null;
  return defaultDuplexSelection(connections);
}
