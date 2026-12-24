import { encodeLiveAudio, type LiveEvent, type LiveTransport } from '../live/liveTransport';
import type { DuplexSelection } from '../live/duplexPreference';
import { RemoteClient, RemoteNetworkError } from './remoteClient';
export function remoteLiveTransport(client: Pick<RemoteClient, 'models' | 'paired' | 'state' | 'rpc' | 'audio' | 'recoverAudio' | 'subscribe' | 'subscribeConnection'>): LiveTransport {
  const readDuplexPreference = () => client.rpc<DuplexSelection | null>('live.duplexPreference');
  const sendText = async (sessionId: string, text: string) => {
    try {
      await client.rpc<void>('live.text', { sessionId, text });
    } catch (error) {
      // The host can accept the turn just before a route change loses its reply.
      if (error instanceof RemoteNetworkError) {
        throw new RemoteNetworkError('Message delivery is uncertain. Check the Live transcript after reconnecting before sending again.');
      }
      throw error;
    }
  };
  return {
    recentChats: async () => (await client.rpc<{ items: {id:string; title:string}[] }>('chat.list', {before: null})).items,
    preferenceKey: `remote:${client.paired.manifest.serverId}`,
    get duplexPreference() {
      return client.paired.manifest.capabilities?.includes('chat-duplex-default-v1')
        ? readDuplexPreference
        : undefined;
    },
    audioWindow: 16,
    recoverAudio: () => client.recoverAudio(),
    connections: () => client.rpc('live.connections'),
    speechChoices: client.paired.manifest.capabilities?.includes('live-meeting-asr-v1')
      ? () => client.rpc('live.meetingAsr') : undefined,
    models: client.models,
    start: (request) => client.rpc('live.start', { request }),
    snapshot: (sessionId) => client.rpc('live.snapshot', { sessionId }),
    get text() {
      return client.paired.manifest.capabilities?.includes('live-text-input-v1') ? sendText : undefined;
    },
    frame: async (sessionId, mimeType, data) => {
      if (client.state.phase === 'connected') {
        try {
          await client.rpc('live.frame', { sessionId, mimeType, data });
        } catch (error) {
          if (!(error instanceof RemoteNetworkError)) throw error;
        }
      }
    },
    audio: (sessionId, data) => client.audio(sessionId, encodeLiveAudio(data)),
    truncatePlayback: (sessionId, position) => client.rpc('live.truncatePlayback', { sessionId, ...position }),
    resolveDelegation: (sessionId, id, result) => client.rpc('live.resolveDelegation', { sessionId, id, result }),
    stop: (sessionId) => client.rpc('live.stop', { sessionId }),
    editMeeting: client.paired.manifest.capabilities?.includes('live-meeting-v1')
      ? (sessionId, meeting) => client.rpc('live.editMeeting', { sessionId, meeting }) : undefined,
    summarize: (sessionId, connectionId, modelSelection) =>
      client.rpc('live.summarize', { sessionId, connectionId, modelSelection }),
    list: () => client.rpc('live.list'),
    load: (sessionId) => client.rpc('live.load', { sessionId }),
    olderRecords: client.paired.manifest.capabilities?.includes('live-record-management-v1')
      ? before => client.rpc('live.older', { before }) : undefined,
    deleteRecord: client.paired.manifest.capabilities?.includes('live-record-management-v1')
      ? sessionId => client.rpc('live.delete', { sessionId }) : undefined,
    subscribe: async (listener) =>
      client.subscribe((event) => {
        if (event.event === 'live:event') listener(event.payload as LiveEvent);
      }),
    connection: (listener) =>
      client.subscribeConnection((state) =>
        listener(
          state.phase === 'connected'
            ? 'connected'
            : state.phase === 'revoked' || state.phase === 'closed'
              ? 'closed'
              : 'reconnecting',
        ),
      ),
    isTransientError: (error) => error instanceof RemoteNetworkError,
  };
}
