import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { encodeLiveAudio, type LiveEvent, type LiveTransport } from '../../desktop/src/features/live/liveTransport';
import type { LocalClient } from './localClient';

const live = <T,>(action: string, input: unknown = {}) => invoke<T>('mobile_live', {action, input});
export const phoneDuplexScope = 'local-phone';
export function localLiveTransport(client: LocalClient): LiveTransport {
  return {
    preferenceKey: phoneDuplexScope,
    incrementalMicrophone: false,
    models: client.models,
    recentChats: async () => (await client.rpc<{items: {id: string; title: string}[]}>('chat.list', {before: null})).items,
    connections: () => live('connections'),
    start: request => live('start', request),
    snapshot: sessionId => live('snapshot', {sessionId}),
    frame: (sessionId, mimeType, data) => live('frame', {sessionId, mimeType, data}),
    audio: (sessionId, data) => invoke('mobile_live_audio', {sessionId, pcm: encodeLiveAudio(data)}),
    truncatePlayback: (sessionId, position) => live('truncate', {sessionId, ...position}),
    resolveDelegation: (sessionId, id, result) => live('resolveDelegation', {sessionId, id, result}),
    stop: sessionId => live('stop', {sessionId}),
    list: () => live('list'),
    load: sessionId => live('load', {sessionId}),
    summarize: (sessionId, connectionId, modelSelection) => live('summarize', {sessionId, connectionId, modelSelection}),
    subscribe: listener => listen<LiveEvent>('mobile:live', event => listener(event.payload)),
  };
}
