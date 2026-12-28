import { Channel, invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { cachedModelChoices, type ModelChoices, type TurnModelSelection } from '../../desktop/src/features/models/modelChoices';
import { isControlStop } from '../../desktop/src/features/computerUse/controlSpeech';
import type { ChatConnection } from '../../desktop/src/features/remote/remoteChatModel';
import type { NativeSpeech, NativeSpeechProgress, NativeVoiceCall, RemoteChatClient, PairedRemote, RemoteConnection, RemoteEnvelope } from '../../desktop/src/features/remote/remoteClient';

interface VoiceCallState { id: string; active: boolean; muted?: boolean; error?: string }

// Bind a background call to one native connection. Neither a remote host
// nor a transcript may choose or transfer this microphone lease.
function voiceCalls(target?: () => { hostId: string; connectionId: string }): NativeVoiceCall {
  const command = (action: string, id: string, fields: Record<string, unknown> = {}) =>
    invoke<VoiceCallState>('mobile_voice_call', { action, id, ...fields });
  const active = (state: VoiceCallState, id: string) => state?.id === id && state.active === true;
  const watchers = new Map<string, UnlistenFn[]>();
  return {
    async start(id, sessionId, ended) {
      // A paired target also uses this phone's transcription account.
      // The local chat subscribes to these events on its own client.
      if (target) {
        const pending: UnlistenFn[] = [];
        watchers.set(id, pending);
        for (const name of ['privacy:revoked', 'mobile:connections']) {
          const off = await listen<{unchanged?:boolean}>(name, ({payload}) => {
            if (name === 'privacy:revoked' || payload?.unchanged !== true) ended();
          });
          if (watchers.get(id) !== pending) {
            off();
            throw new Error('speech_interrupted');
          }
          pending.push(off);
        }
      }
      const updates = new Channel<VoiceCallState>();
      updates.onmessage = update => {
        if (update.id === id && update.active === false) ended(update.error);
      };
      const state = await command('start', id, { ...target?.(), ...(sessionId && { sessionId }), updates });
      if (!active(state, id)) throw new Error(state?.error || 'speech_interrupted');
    },
    active: async id => active(await command('status', id), id),
    async mute(id, muted) {
      const state = await command('mute', id, { muted });
      if (!active(state, id) || state.muted !== muted) throw new Error(state?.error || 'speech_interrupted');
    },
    async stop(id) {
      const group = watchers.get(id);
      watchers.delete(id);
      group?.forEach(off => void Promise.resolve().then(off).catch(() => {}));
      await command('stop', id);
    },
  };
}

export const phoneSpeech: NativeSpeech = {
  voiceCall: voiceCalls(),
  exactControlAnswer: text => invoke('mobile_live', { action:'exactControlAnswer',input:{text} }),
  previewControl: text => invoke('mobile_live', { action:'previewControl',input:{text} }),
  requestMicrophone: async () => (await invoke<{granted:boolean}>('mobile_permission', { permission:'microphone' })).granted,
  openMicrophoneSettings: () => invoke('mobile_permission',{permission:'app_info'}),
  prepare: (requestId, voiceCallId) => invoke('mobile_speech', { action: 'prepare', requestId, ...(voiceCallId && { voiceCallId }) }),
  finish: requestId => invoke('mobile_speech', { action: 'finish', requestId }),
  listen: async (language, requestId, onProgress, purpose, voiceCallId) => {
    const off = requestId && onProgress ? await listen<NativeSpeechProgress & { requestId: string }>('mobile:dictation', ({ payload }) => {
      if (payload.requestId === requestId) onProgress(payload);
    }).catch(() => undefined) : undefined;
    try {
      const result = await invoke<{ text: string; confidence?: number }>('mobile_speech', {
        action: 'listen', language, requestId, ...(purpose === 'control' && { control: true }),
        ...(voiceCallId && { voiceCallId }),
      });
      // Android engines may omit confidence or use -1 for unknown.
      const score = result.confidence;
      if (purpose === 'control' && score != null && score >= 0 && score < 0.3 && !isControlStop(result.text)) return '';
      return result.text;
    }
    finally { off?.(); }
  },
  cancel: requestId => invoke('mobile_speech', { action: 'cancel', requestId }),
  speak: (text, language, voiceCallId) => invoke('mobile_speech', { action: 'speak', text, language, ...(voiceCallId && { voiceCallId }) }),
  stop: () => invoke('mobile_speech', { action: 'stop' }),
};

export interface NativeHost extends PairedRemote { id: string; endpoint: string }
export const hostLabel = (host: NativeHost) => { if (host.manifest.hostName) return host.manifest.hostName; try { return new URL(host.endpoint).hostname; } catch { return host.device.name; } };
export class NativeClient implements RemoteChatClient {
  get resumeAvailable() { return this.paired.manifest.capabilities?.includes('chat-continue-v1') ?? false; }
  get archivedDeletionAvailable() { return this.paired.manifest.capabilities?.includes("chat-delete-archived-v1") ?? false; }
  get conversationManagementAvailable() { return this.paired.manifest.capabilities?.includes("chat-management-v1") ?? false; }
  readonly nativeSpeech = {
    ...phoneSpeech,
    voiceCall: voiceCalls(() => ({ hostId: this.paired.id, connectionId: this.connectionId })),
  };
  readonly voiceAvailable = false;
  readonly models = cachedModelChoices((connectionId, probe) => this.rpc<ModelChoices>('models.list', { connectionId, ...probe }));
  state: RemoteConnection = { phase: 'connecting', endpoint: null };
  private listeners = new Set<(event: RemoteEnvelope) => void>();
  private connections = new Set<(state: RemoteConnection) => void>();
  private unlisten?: UnlistenFn;
  private closed = false;
  readonly connectionId = crypto.randomUUID();
  constructor(readonly paired: NativeHost) {}
  subscribe(listener: (event: RemoteEnvelope) => void) { this.listeners.add(listener); return () => { this.listeners.delete(listener); }; }
  subscribeConnection(listener: (state: RemoteConnection) => void) { this.connections.add(listener); listener(this.state); return () => { this.connections.delete(listener); }; }
  async start() {
    const unlisten = await listen<RemoteEnvelope & { hostId: string; connectionId?: string }>('mobile:remote', ({ payload }) => {
      if (this.closed || payload.hostId !== this.paired.id ||
          (payload.connectionId && payload.connectionId !== this.connectionId)) return;
      if (payload.event === 'connection:ready' || payload.event === 'connection:manifest') {
        const manifest = payload.event === 'connection:ready' ? payload.payload?.manifest : payload.payload;
        if (manifest?.serverId === this.paired.manifest.serverId) {
          this.paired.manifest = manifest;
          this.models.invalidate();
          this.listeners.forEach(listener => listener({ event: 'connections:changed', payload: {manifestOnly:true} }));
        }
      }
      if (payload.event === 'connection:state') {
        this.state = payload.payload;
        this.connections.forEach(listener => listener(this.state));
        if (this.state.phase === 'connected') this.listeners.forEach(listener => listener({ event: 'connection:resync', payload: {} }));
      } else { if (payload.event === 'connections:changed') this.models.invalidate(); this.listeners.forEach(listener => listener(payload)); }
    });
    if (this.closed) { unlisten(); return; }
    this.unlisten = unlisten;
    await invoke('mobile_remote', { hostId: this.paired.id, connectionId: this.connectionId, action: 'connect',
      params: { deviceId: this.paired.device.id } });
    if (this.closed) await invoke('mobile_remote', { hostId: this.paired.id, connectionId: this.connectionId, action: 'close' });
  }
  rpc<T>(method: string, params?: unknown): Promise<T> {
    if (this.closed) return Promise.reject(new Error('This connection is closed.'));
    return invoke('mobile_remote', { hostId: this.paired.id, connectionId: this.connectionId, action: 'rpc', method, params });
  }
  audio(sessionId: string, data: string): Promise<void> {
    if (this.closed || this.state.phase !== 'connected') return Promise.resolve();
    return invoke('mobile_remote', {hostId: this.paired.id, connectionId: this.connectionId, action: 'audio', params: {sessionId, data}});
  }
  recoverAudio() {
    if (!this.closed) void invoke('mobile_remote', {hostId: this.paired.id, connectionId: this.connectionId, action: 'recoverAudio'}).catch(() => {});
  }
  close() { this.closed = true; this.unlisten?.(); void invoke('mobile_remote', { hostId: this.paired.id, connectionId: this.connectionId, action: 'close' }).catch(() => {}); }
}

export const local = <T>(action: string, input: unknown = {}) => invoke<T>('mobile_local', { action, input });

export function setPhoneDefault(account: Pick<ChatConnection, 'id' | 'provider' | 'baseUrl'>, selection: TurnModelSelection) {
  return invoke<void>('mobile_connection', { action: 'select', id: account.id,
    preference: { provider: account.provider, baseUrl: account.baseUrl, selection } });
}
