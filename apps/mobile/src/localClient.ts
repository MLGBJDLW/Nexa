import { invoke } from '@tauri-apps/api/core';
import { createNativeHtmlPreview } from '../../desktop/src/lib/nativeHtmlPreview';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { AgentRunEvent } from '../../desktop/src/types/conversation';
import type { RemoteChatClient, PairedRemote, RemoteConnection, RemoteEnvelope } from '../../desktop/src/features/remote/remoteClient';
import { local, phoneSpeech } from './nativeClient';
import { cachedModelChoices, type ModelChoices } from '../../desktop/src/features/models/modelChoices';

export interface PhoneSettings { connectionId?: string | null; providerType: string; baseUrl: string | null; model: string }
interface Run { id: string; status: string; phase: string; errorMessage?: string }

function releaseListener(off: UnlistenFn) {
  // The native plugin may already be gone as the webview shuts down.
  void Promise.resolve().then(off).catch(() => {});
}
export class LocalClient implements RemoteChatClient {
  readonly conversationManagementAvailable = true;
  readonly archivedDeletionAvailable = true;
  readonly nativeSpeech = phoneSpeech;
  readonly voiceAvailable = false;
  readonly extendedModesAvailable = false;
  readonly imagesOnly = false;
  readonly createHtmlPreview = createNativeHtmlPreview;
  readonly exportFile = (path: string) => invoke('mobile_files', { action: 'share', relativePath: path });
  readonly approvalModeAvailable = true;
  readonly resumeAvailable = true;
  readonly paired: PairedRemote = { token: '', device: { id: 'phone', name: 'Phone' }, manifest: { serverId: 'local-phone', endpoints: [], reconnectGraceSeconds: 0, capabilities: ['chat-fast-v1', 'chat-search-v1', 'chat-archive-search-v1', 'chat-steering-v1', 'chat-goal-v1', 'chat-stop-run-v1', 'interaction-retry-v1', 'chat-retry-v1', 'chat-schedules-v1', 'chat-tasks-v1', 'chat-fleet-v1', 'chat-refine-v1', 'chat-duplex-v1'] } };
  state: RemoteConnection = { phase: 'connected', endpoint: null };
  private listeners = new Set<(event: RemoteEnvelope) => void>();
  private subscription: { pending: Promise<void>; off: UnlistenFn[] } | null = null;
  private closed = false;
  readonly approvalsFor = <T,>(conversationId: string) => local<T>('approvals', {conversationId});
  private continuation: { checkpointId: string; requestId: string } | null = null;
  readonly models = cachedModelChoices((connectionId, probe) => local<ModelChoices>('models', { connectionId, model: probe?.model }));
  subscribe(listener: (event: RemoteEnvelope) => void) { this.listeners.add(listener); return () => { this.listeners.delete(listener); }; }
  subscribeConnection(listener: (state: RemoteConnection) => void) { listener(this.state); return () => {}; }
  start() {
    if (this.subscription) return this.subscription.pending;
    this.closed = false;
    const off: UnlistenFn[] = [];
    const subscriptions = [
      listen<{ conversationId: string; event: AgentRunEvent }>('mobile:run', ({ payload }) => this.emit({ event:'agent://run-event',payload:{ conversationId:payload.conversationId,runEvent:payload.event } })),
      listen('mobile:conversations', ({ payload }) => this.emit({ event:'conversations:changed',payload })),
      listen('mobile:refresh', () => this.emit({ event:'connection:resync',payload:{} })),
      listen('privacy:revoked', () => this.emit({event:'privacy:revoked',payload:{}})),
      listen('mobile:pocket-changed', () => this.emit({event:'mobile:pocket-changed',payload:{}})),
      listen('mobile:connections', ({payload}) => { this.models.invalidate(); this.emit({event:'connections:changed',payload}); }),
    ];
    // Each listener can finish after a sibling failed or the user left the
    // phone workspace. Never let a stale attempt replace the current group.
    const pending = Promise.all(subscriptions.map(async subscription => {
      const release = await subscription;
      if (this.subscription?.off === off) off.push(release);
      else releaseListener(release);
    })).then(() => {
      if (this.subscription?.off === off) this.emit({ event:'connection:resync',payload:{} });
    }).catch(error => {
      if (this.subscription?.off !== off) return;
      this.disconnect();
      throw error;
    });
    this.subscription = { pending, off };
    return pending;
  }
  private disconnect() {
    const group = this.subscription;
    this.subscription = null;
    group?.off.forEach(releaseListener);
  }
  private emit(event: RemoteEnvelope) { if (!this.closed) this.listeners.forEach(listener => listener(event)); }
  async rpc<T>(method: string, raw?: unknown): Promise<T> { return await this.dispatch(method, raw as Record<string, any> ?? {}) as T; }
  private async dispatch(method: string, params: Record<string, any>): Promise<unknown> {
    if (this.closed) throw new Error('This phone session is closed.');
    switch (method) {
      case 'connections.list': return local('connections');
      case 'models.list': return this.models(params.connectionId, false, { model: params.model });
      case 'chat.refineDraft': return local('refineDraft', params);
      case 'chat.tasks': return local('tasks', params);
      case 'chat.fleet': return local('fleet', params);
      case 'chat.list': return local('list',{before:params.before});
      case 'chat.search': return local('search', params);
      case 'chat.archive': return local('archive', { conversationId: params.conversationId });
      case 'chat.scheduleDecision': return local('scheduleDecision', params);
      case 'chat.schedules': return local('schedules', params);
      case 'chat.archived': return local('archived', { before: params.before });
      case 'chat.restore': return local('restore', { conversationId: params.conversationId });
      case 'chat.deleteArchived': return local('deleteArchived', { conversationId: params.conversationId });
      case 'chat.delete': return local('delete', { conversationId: params.conversationId });
      case 'chat.create': return local('create', { connectionId:params.connectionId, modelSelection:params.modelSelection, forDuplex:params.forDuplex });
      case 'chat.discardEmpty': return local('discardEmpty', {conversationId:params.conversationId});
      case 'chat.read':
        return local('messages',{conversationId:params.conversationId,beforeOrder:params.beforeOrder});
      case 'files.preview': return invoke('mobile_files', {action:'preview',relativePath:params.path,verifyContentHash:params.verifyContentHash,startLine:params.startLine,focusSlide:params.focusSlide,sheetWindow:params.sheetWindow});
      case 'files.data': return invoke('mobile_files', {action:'data',relativePath:params.path,expectedHash:params.expectedHash});
      case 'chat.attachment': return local('attachment', params);
      case 'chat.message': return local(params.channel === 'thinking' ? 'thinking' : 'message',{conversationId:params.conversationId,messageId:params.messageId,offset:params.offset});
      case 'chat.goal': return local('goal', params);
      case 'chat.fastStart':
        return local('start',{conversationId:params.conversationId,message:params.message,requestId:params.idempotencyKey,
          options:{fastMode:true,spoken:!!params.spoken,connectionId:params.connectionId,modelSelection:params.modelSelection,
            executionMode:'normal',controlReasoning:!!params.reasoning,adaptive:!!params.adaptive,
            toolApprovalMode:params.toolApprovalMode??'ask'}});
      case 'chat.start':
        return local('start',{conversationId:params.conversationId,message:params.message,requestId:params.idempotencyKey,options:params});
      case 'chat.stop': return local('stop', {conversationId:params.conversationId,runId:params.runId});
      case 'chat.retry': return local('retry', {conversationId:params.conversationId,runId:params.runId,retryRevision:params.retryRevision,options:params.options});
      case 'chat.steer': return local('steer', params);
      case 'chat.canContinue': {
        const state = await local<{checkpoint?: {id: string}; run: Run | null}>('currentRun', {conversationId: params.conversationId});
        return !!state.checkpoint && state.run?.id === params.runId;
      }
      case 'chat.continue': {
        const state = await local<{ checkpoint?: { id:string }; run:Run | null }>('currentRun',{conversationId:params.conversationId});
        if (!state.checkpoint || state.run?.id !== params.runId) throw new Error('There is no paused task to resume.');
        if (this.continuation?.checkpointId !== state.checkpoint.id) this.continuation = {checkpointId:state.checkpoint.id,requestId:crypto.randomUUID()};
        const result = await local('start',{conversationId:params.conversationId,message:'',...this.continuation,options:params.options});
        this.continuation = null; return result;
      }
      case 'chat.resume':
        return local('events',{conversationId:params.conversationId,runId:params.runId,afterSequence:params.afterSequence,durableHighWater:params.durableHighWater});
      case 'approvals.respond': return local('approve',{requestId:params.requestId,decision:params.decision});
      case 'interactions.list': return local('interactions', params);
      case 'interactions.respond': return local('respondInteraction', {...params.input, options:params.options});
      default: throw new Error(`This operation is unavailable on the phone: ${method}`);
    }
  }
  audio(): Promise<void> { return Promise.reject(new Error('Voice capture is unavailable for phone tasks.')); }
  recoverAudio() {}
  close() { this.closed = true; this.disconnect(); this.listeners.clear(); this.models.invalidate(); }
}
