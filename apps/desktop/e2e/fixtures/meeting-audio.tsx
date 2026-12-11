import { createRoot } from 'react-dom/client';
import { useState } from 'react';
import { I18nProvider } from '../../src/i18n';
import { MeetingAudioLibrary } from '../../src/features/live/meetingAudioLibrary';
import { useLiveSession } from '../../src/features/live/useLiveSession';
import type { LiveSnapshot, LiveTransport } from '../../src/features/live/liveTransport';
import '../../src/index.css';

const scope = 'remote:test';
let setConnection: (state: 'connected' | 'reconnecting') => void;
let session: LiveSnapshot;
let sends = 0;
const transport: LiveTransport = {
  preferenceKey: scope,
  connection: listen => { setConnection = listen; return () => {}; },
  connections: async () => [],
  start: async () => {
    sends = 0;
    session = {
      id: crypto.randomUUID(), mode: 'incremental', sampleRate: 16000, model: 'test',
      startedAt: new Date().toISOString(), entries: [], phase: 'listening', sequence: 0, error: null,
      metrics: { framesReceived: 0, framesSubmitted: 0, framesReplaced: 0, audioMs: 0, lastResponseMs: null, omittedEntries: 0 },
    };
    return session;
  },
  snapshot: async () => session,
  stop: async () => ({ ...session, phase: 'stopped' }),
  audio: async () => { document.body.dataset.sends = String(++sends); },
  frame: async () => {},
  list: async () => [],
  summarize: async () => ({ snapshot: session, summary: null }),
  load: async () => ({ snapshot: session, summary: null }),
  subscribe: async () => () => {},
};

function Fixture() {
  const live = useLiveSession(transport);
  const [seek, setSeek] = useState<{ atMs: number; token: number }>();
  const start = (save: boolean) => live.start({
    connectionId: 'test', microphone: true, images: false, purpose: '', intervalSeconds: 2,
    protocol: null, nativeEndpoint: null, nativeModel: null,
  }, 'none', false, save);
  return <>
    <button onClick={() => void start(false)}>No archive</button>
    <button onClick={() => void start(true)}>Archive</button>
    <button onClick={() => void live.stop()}>Stop</button>
    <button onClick={() => live.setMicrophoneMuted(!live.muted)}>{live.muted ? 'Unmute' : 'Mute'}</button>
    <button onClick={() => setConnection('reconnecting')}>Offline</button>
    <button onClick={() => setConnection('connected')}>Online</button>
    <button onClick={() => setSeek({ atMs: 100, token: Date.now() })}>Seek</button>
    <output data-testid="audio-progress">{JSON.stringify(live.audioState)}</output>
    <output data-testid="phase">{live.snapshot?.phase}</output>
    <MeetingAudioLibrary scope={scope} active={live.active} sessionId={live.snapshot?.id} seek={seek} />
  </>;
}

createRoot(document.getElementById('root')!).render(<I18nProvider><Fixture/></I18nProvider>);
