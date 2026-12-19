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
  voice?: string;
}

export function isLiveProtocol(value: unknown): value is LiveProtocol {
  return typeof value === 'string' && Object.prototype.hasOwnProperty.call(duplexProviders, value);
}

export function supportsDuplex(connection: LiveConnection, protocol: LiveProtocol) {
  return connection.voiceConversation && connection.nativeProtocols.includes(protocol);
}

export function sessionDelegationHandler(connection: LiveConnection, protocol: LiveProtocol | '', model: string) {
  if (protocol !== 'openAiRealtime' && protocol !== 'qwenAudioLive') return undefined;
  // Older desktops expose the GPT-Live models without the separate capability list.
  const supported = connection.sessionDelegationModels?.includes(model)
    ?? (protocol === 'openAiRealtime' && ['gpt-live-1', 'gpt-live-1.1', 'gpt-live-1.2'].includes(model));
  return supported ? connection.sessionDelegationHandler ?? 'client' : undefined;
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
        const voice = typeof value.voice === 'string' && value.voice.trim() ? value.voice.trim() : undefined;
        return { connectionId: value.connectionId, protocol: value.protocol, model, ...(voice && { voice }) };
      }
    } catch { /* An older entry may be absent, unreadable or malformed. */ }
  }
  return null;
}

export async function readDuplexPreference(transport: LiveTransport, requested?: DuplexSelection) {
  if (transport.duplexPreference) return await transport.duplexPreference() ?? requested ?? null;
  return requested ?? legacyDuplexPreference(transport.preferenceKey);
}

export function defaultDuplexSelection(connections: LiveConnection[], chatConnectionId?: string | null): DuplexSelection | null {
  const eligible = connections.flatMap(connection => {
    if (!connection.voiceConversation) return [];
    const protocols = connection.nativeProtocols.filter(isLiveProtocol);
    const protocol = protocols.find(value => duplexModels(connection, value).includes(connection.model))
      ?? protocols.find(value => duplexModels(connection, value).length > 0);
    if (!protocol) return [];
    const models = duplexModels(connection, protocol);
    const model = models.includes(connection.model) ? connection.model : models[0];
    return [{ connection, selection: { connectionId: connection.id, protocol, model } }];
  });
  const preferred = eligible.find(item => item.connection.id === chatConnectionId)
    ?? eligible.find(item => item.connection.isDefault);
  if (preferred) return preferred.selection;
  if (chatConnectionId === undefined && eligible.length !== 1) return null;
  return (eligible.find(item => item.connection.duplexOnly) ?? eligible[0])?.selection ?? null;
}

export async function resolveDuplexPreference(transport: LiveTransport, connections: LiveConnection[], requested?: DuplexSelection, chatConnectionId?: string | null): Promise<DuplexSelection | null> {
  const saved = await readDuplexPreference(transport, requested);
  if (saved) {
    if (acceptsDuplexSelection(connections, saved)) {
      const voices = connections.find(account => account.id === saved.connectionId)?.duplexVoices?.[saved.protocol]?.[saved.model];
      if (!saved.voice || (voices && (voices.custom || voices.presets.includes(saved.voice)))) return saved;
      return { connectionId: saved.connectionId, protocol: saved.protocol, model: saved.model };
    }
    if (chatConnectionId === undefined) return null;
    const account = connections.find(connection => connection.id === saved.connectionId);
    if (account && isLiveProtocol(saved.protocol) && supportsDuplex(account, saved.protocol)) {
      const model = duplexModels(account, saved.protocol)[0];
      if (model) return { connectionId: saved.connectionId, protocol: saved.protocol, model };
    }
  }
  return defaultDuplexSelection(connections, chatConnectionId);
}
