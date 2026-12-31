import type { LiveConnection, LiveProtocol, LiveSnapshot, LiveTransport } from './liveTransport';

import catalog from '../../../../../shared/duplex-models.mjs';

interface LiveModel { id:string; profile:string; status?:string; expiresAt?:string; replacement?:string }
interface LiveRoute {
  id:string;
  name:string;
  preset:string|null;
  model:string;
  workspaceDefaultModel?:string;
  translator?:string;
  standaloneVoice?:boolean;
  accountBases?:string[];
  models:LiveModel[];
}
const profiles:Record<string,{wire:string; continuous?:boolean; delegation:boolean; frames:boolean;
  textInput?:boolean; fastControl?:boolean; functionTools:boolean; transcriber?:string}> = catalog.profiles;
export const duplexProviders = Object.fromEntries<LiveRoute>(catalog.protocols.map(route=>
  [route.id,{...route,model:route.defaultModel}])) as Record<LiveProtocol,LiveRoute>;
export function liveModelInfo(protocol:LiveProtocol, model:string) {
  const id=protocol==='geminiLive'? model.trim().replace(/^models\//,'') : model.trim();
  const entry=duplexProviders[protocol]?.models.find(row=>row.id===id);
  return entry ? {...entry, capabilities:profiles[entry.profile]} : undefined;
}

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
  return connection.voiceConversation && connection.nativeProtocols.includes(protocol)
    && (protocol !== 'qwenAudioLive' || !!duplexModels(connection,protocol).length)
    && (protocol !== 'openRouterRealtime' || (!connection.externalAgent && !!duplexModels(connection,protocol).length));
}

export function sessionDelegationHandler(connection: LiveConnection, protocol: LiveProtocol | '', model: string) {
  if (!protocol || !liveModelInfo(protocol,model)?.capabilities?.delegation) return undefined;
  // Older desktops expose the GPT-Live models without the separate capability list.
  const supported = connection.sessionDelegationModels?.includes(model)
    ?? (protocol === 'openAiRealtime');
  return supported ? connection.sessionDelegationHandler ?? 'client' : undefined;
}

export function duplexModels(connection: LiveConnection, protocol: LiveProtocol) {
  const models = connection.duplexModels?.[protocol] ?? [duplexProviders[protocol].model];
  if (protocol !== 'openRouterRealtime' && protocol !== 'qwenAudioLive') return models;
  // Voice gateways list transcription and synthesis endpoints too. Keep the
  // host's order and only offer models with a reviewed conversation profile.
  return models.filter(model => {
    const info = liveModelInfo(protocol,model);
    return !!info?.capabilities && info.status !== 'removed';
  });
}

export function supportsLiveFrames(connection: LiveConnection, protocol: LiveProtocol, model: string) {
  if (protocol === 'qwenAudioLive' || connection.audioOnlyModels?.includes(model)) return false;
  if (protocol !== 'openRouterRealtime') return true;
  return !!supportsDuplex(connection,protocol) && duplexModels(connection,protocol).includes(model)
    && liveModelInfo(protocol,model)?.capabilities?.frames === true;
}

export function supportsLiveText(snapshot?: Pick<LiveSnapshot, 'mode'|'model'|'textInput'> | null) {
  if (snapshot?.textInput !== true) return false;
  return snapshot.mode !== 'openRouterRealtime' || routerAcceptsText(snapshot.model);
}

export function routerAcceptsText(model: string) {
  const profile = liveModelInfo('openRouterRealtime',model)?.capabilities;
  return !!profile && profile.textInput !== false && profile.wire !== 'gptLive';
}

export function supportsLiveTools(connection: LiveConnection, protocol:LiveProtocol, model:string) {
  if (!connection.toolModels?.includes(model)) return false;
  return (protocol !== 'openRouterRealtime' && protocol !== 'qwenAudioLive') || (!!supportsDuplex(connection,protocol)
    && duplexModels(connection,protocol).includes(model)
    && liveModelInfo(protocol,model)?.capabilities?.functionTools === true);
}

/** A duplex audio route alone never grants the bar desktop tools. */
export function supportsOpenRouterControl(connection: LiveConnection, model: string) {
  const profile = liveModelInfo('openRouterRealtime',model)?.capabilities;
  return profile?.fastControl === true && !!profile.transcriber
    && supportsLiveTools(connection,'openRouterRealtime',model)
    && supportsLiveFrames(connection,'openRouterRealtime',model);
}

/** Accept a workspace ID or the matching Model Studio API host/base copied from the console.
 * An invalid workspace must never fall back to a regional credential. The host revalidates the URL. */
export function qwenVoiceAccountBase(protocol: 'qwenRealtime' | 'qwenAudioLive', region: string, workspace: string) {
  if (region !== 'beijing' && region !== 'singapore') return null;
  const input = workspace.trim().toLowerCase();
  if (!input) {
    if (protocol !== 'qwenRealtime') return null;
    const host = region === 'singapore' ? 'dashscope-intl' : 'dashscope';
    return `https://${host}.aliyuncs.com/compatible-mode/v1`;
  }
  const location = region === 'singapore' ? 'ap-southeast-1' : 'cn-beijing';
  const address = input.match(/^(?:https:\/\/)?([a-z0-9-]+)\.(cn-beijing|ap-southeast-1)\.maas\.aliyuncs\.com(?:\/compatible-mode\/v1)?\/?$/);
  if (address && address[2] !== location) return null;
  const id = address?.[1] ?? input;
  if (!/^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(id) || id === 'trial' || id === 'token-plan') return null;
  return `https://${id}.${location}.maas.aliyuncs.com/compatible-mode/v1`;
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
    const protocols = connection.nativeProtocols.filter(value => isLiveProtocol(value) && supportsDuplex(connection,value));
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
    // A deleted or unsupported voice-only credential must never silently
    // move a call to a different provider or the active text account.
    if (chatConnectionId === undefined || saved.connectionId.startsWith('voice-account:')
      || saved.protocol === 'openRouterRealtime' || saved.protocol === 'qwenAudioLive') return null;
    const account = connections.find(connection => connection.id === saved.connectionId);
    if (account && isLiveProtocol(saved.protocol) && supportsDuplex(account, saved.protocol)) {
      const model = duplexModels(account, saved.protocol)[0];
      if (model) return { connectionId: saved.connectionId, protocol: saved.protocol, model };
    }
  }
  return defaultDuplexSelection(connections, chatConnectionId);
}
