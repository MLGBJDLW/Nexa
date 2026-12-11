import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { encodeLiveAudio, type LiveEvent, type LiveTransport } from '../../desktop/src/features/live/liveTransport';
import type { LocalClient } from './localClient';

const live = <T,>(action: string, input: unknown = {}) => invoke<T>('mobile_live', {action, input});
export const phoneDuplexScope = 'local-phone';

// Native chat.start persists UUID idempotency keys. Keep retries of the same
// provider call on its original session and conversation, including after reload.
async function taskRequestId(conversation: string, session: string, call: string) {
  const data = new TextEncoder().encode(JSON.stringify([conversation, session, call]));
  const bytes = new Uint8Array(await crypto.subtle.digest('SHA-256', data)).slice(0, 16);
  bytes[6] = (bytes[6] & 0x0f) | 0x80;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, value => value.toString(16).padStart(2, '0')).join('');
  return [hex.slice(0, 8), hex.slice(8, 12), hex.slice(12, 16), hex.slice(16, 20), hex.slice(20)].join('-');
}

export function localLiveTransport(client: LocalClient): LiveTransport {
  return {
    preferenceKey: phoneDuplexScope,
    incrementalMicrophone: false,
    models: client.models,
    recentChats: async () => (await client.rpc<{items: {id: string; title: string}[]}>('chat.list', {before: null})).items,
    startBoundTask: async (conversationId, sessionId, callId, prompt, signal) => {
      const idempotencyKey = await taskRequestId(conversationId, sessionId, callId);
      signal.throwIfAborted();
      const saved = localStorage.getItem(`nexa.approval.${phoneDuplexScope}`);
      const {runId} = await client.rpc<{runId: string}>('chat.start', {
        conversationId, idempotencyKey, message: prompt, executionMode:'plan',
        toolApprovalMode: saved === 'deny_all' || saved === 'allow_all' ? saved : 'ask',
      });
      return `Background task ${runId} was accepted. Follow its progress in the selected chat.`;
    },
    connections: () => live('connections'),
    start: request => live('start', request),
    snapshot: sessionId => live('snapshot', {sessionId}),
    frame: (sessionId, mimeType, data) => live('frame', {sessionId, mimeType, data}),
    audio: (sessionId, data) => invoke('mobile_live_audio', {sessionId, pcm: encodeLiveAudio(data)}),
    truncatePlayback: (sessionId, position) => live('truncate', {sessionId, ...position}),
    resolveDelegation: (sessionId, id, result) => live('resolveDelegation', {sessionId, id, result}),
    stop: sessionId => live('stop', {sessionId}),
    list: () => live('list'),
    olderRecords: before => live('list', { before }),
    load: sessionId => live('load', {sessionId}),
    deleteRecord: sessionId => live('delete', {sessionId}),
    editMeeting: (sessionId, meeting) => live('editMeeting', {sessionId, meeting}),
    summarize: (sessionId, connectionId, modelSelection) => live('summarize', {sessionId, connectionId, modelSelection}),
    subscribe: listener => listen<LiveEvent>('mobile:live', event => listener(event.payload)),
  };
}
