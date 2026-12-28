import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { encodeLiveAudio, type LiveEvent, type LiveTransport } from '../../desktop/src/features/live/liveTransport';
import type { LocalClient } from './localClient';
import { foregroundScreenSender } from './liveScreenSender';

const live = <T,>(action: string, input: unknown = {}) => invoke<T>('mobile_live', {action, input});
const meeting = <T,>(action: string, input: unknown = {}) => invoke<T>('mobile_meeting', {action, input});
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
    foregroundScreenSender,
    startPhoneScreen: request => live('startPhoneScreen', request),
    incrementalMicrophone: false,
    phoneMeetings: {
      speech: () => meeting('speech'),
      start: (request, keepAudio, requestId) => meeting('start', {request, localOnly: !request, keepAudio, requestId}),
      activate: (requestId, accept) => meeting('activate', {requestId, accept}),
      status: (sessionId, sequence, revision) => meeting('status', {sessionId, sequence, revision}),
      acknowledge: sessionId => meeting('acknowledge', {sessionId}),
      mute: (sessionId, muted) => meeting('mute', {sessionId, muted}),
      stop: sessionId => meeting('stop', {sessionId}),
      recordings: {
        list: () => meeting('list'),
        async preview(sessionId, atMs, signal) {
          const input = {sessionId, token:crypto.randomUUID()};
          await meeting('previewBegin', input);
          const stop = () => { void meeting('previewStop', input).catch(() => {}); };
          if (signal.aborted) { stop(); return; }
          signal.addEventListener('abort', stop, {once:true});
          try { await meeting('previewPlay', {...input, atMs:Math.max(0, Math.floor(atMs))}); }
          finally { signal.removeEventListener('abort', stop); }
        },
        recover: (sessionId, settings, plan) => meeting('recover', {
          sessionId, meeting:settings, cursor:plan?.cursor, route:plan?.route,
        }),
        delete: sessionId => meeting('delete', {sessionId}),
        seek: (sessionId, atMs) => meeting('seek', {sessionId, atMs}),
        async read(sessionId, sample) {
          const {pcm, ...position} = await meeting<{pcm:string;offset:number;atMs:number}>('read', {sessionId, sample});
          return {...position, pcm:Uint8Array.from(atob(pcm), c => c.charCodeAt(0))};
        },
      },
    },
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
    speechChoices: () => meeting('speechChoices'),
    start: request => live('start', request),
    snapshot: sessionId => live('snapshot', {sessionId}),
    text: (sessionId, text) => live('text', {sessionId, text}),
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
