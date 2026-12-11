import { createRoot } from 'react-dom/client';
import { useState } from 'react';
import { I18nProvider } from '../../src/i18n';
import { MeetingAudioLibrary } from '../../src/features/live/meetingAudioLibrary';
import { useLiveSession } from '../../src/features/live/useLiveSession';
import type { LiveEvent, LiveSnapshot, LiveTransport } from '../../src/features/live/liveTransport';
import '../../src/index.css';

const scope = 'remote:test';
let setConnection: (state: 'connected' | 'reconnecting') => void;
let session: LiveSnapshot;
let sends = 0;
let publish: (event: LiveEvent) => void;
const fixture = {
  operations: [] as string[],
  cloudCalls: [] as string[],
  holdReady: false,
  onStart: undefined as (() => Promise<void>) | undefined,
  onAudio: undefined as ((frame: Uint8Array) => Promise<void>) | undefined,
  onLoad: undefined as (() => Promise<void>) | undefined,
  hostEnd() {
    session = { ...session, phase: 'error', sequence: session.sequence + 1, error: 'Connection closed' };
    publish({ sessionId: session.id, type: 'state', phase: 'error', sequence: session.sequence, error: session.error });
  },
};
Object.assign(window, { meetingTest: fixture });
const transport: LiveTransport = {
  preferenceKey: scope,
  connection: listen => { setConnection = listen; return () => {}; },
  connections: async () => { fixture.cloudCalls.push('connections'); return []; },
  start: async request => {
    fixture.cloudCalls.push('start');
    await fixture.onStart?.();
    sends = 0;
    session = {
      id: crypto.randomUUID(), mode: 'incremental', sampleRate: 16000, model: 'test',
      startedAt: new Date().toISOString(), entries: [], phase: fixture.holdReady ? 'connecting' : 'listening', sequence: 0, error: null,
      meeting: request.meeting && { ...request.meeting, notes: { revision: 0, people: {}, edits: {} } },
      metrics: { framesReceived: 0, framesSubmitted: 0, framesReplaced: 0, audioMs: 0, lastResponseMs: null, omittedEntries: 0 },
    };
    return session;
  },
  snapshot: async () => {
    fixture.cloudCalls.push('snapshot');
    if (!fixture.holdReady && session.phase === 'connecting') session.phase = 'listening';
    session = { ...session, sequence: session.sequence + 1 };
    return session;
  },
  stop: async () => {
    fixture.operations.push('stop');
    return { ...session, phase: 'stopped' };
  },
  audio: async (_, data) => {
    document.body.dataset.sends = String(++sends);
    fixture.operations.push('audio ' + data.length);
    await fixture.onAudio?.(data);
  },
  frame: async () => {},
  list: async () => [],
  summarize: async () => ({ snapshot: session, summary: null }),
  load: async () => {
    const snapshot = { ...session, entries: Array.from({ length: 210 }, (_, index) =>
      ({ id: String(index), atMs: index * 1000, role: 'user', text: 'Recorded speech', complete: true })) };
    await fixture.onLoad?.();
    fixture.operations.push('load');
    return { snapshot, summary: null };
  },
  subscribe: async listener => { publish = listener; return () => {}; },
};

function Fixture() {
  const live = useLiveSession(transport);
  const [seek, setSeek] = useState<{ atMs: number; token: number }>();
  const start = (save: boolean) => live.start({
    connectionId: 'test', microphone: true, images: false, purpose: '', intervalSeconds: 2,
    meeting: { skill: 'minutes', language: 'en' },
    protocol: null, nativeEndpoint: null, nativeModel: null,
  }, 'none', false, save);
  return <>
    <button onClick={() => void live.startLocalRecording()}>Local recording</button>
    <button onClick={() => void start(false)}>No archive</button>
    <button onClick={() => void start(true)}>Archive</button>
    <button onClick={() => void live.stop()}>Stop</button>
    <button onClick={() => live.setMicrophoneMuted(!live.muted)}>{live.muted ? 'Unmute' : 'Mute'}</button>
    <button onClick={() => setConnection('reconnecting')}>Offline</button>
    <button onClick={() => setConnection('connected')}>Online</button>
    <button onClick={() => live.setSnapshot(current => current?.meeting ? { ...current, meeting: {
      ...current.meeting, notes: { ...current.meeting.notes, revision: 3 },
    } } : current)}>Edit notes</button>
    <button onClick={() => live.setSnapshot({ ...session, id: 'other', phase: 'stopped' })}>Other record</button>
    <button onClick={() => setSeek({ atMs: 100, token: Date.now() })}>Seek</button>
    <output data-testid="audio-progress">{JSON.stringify(live.audioState)}</output>
    <output data-testid="local-only">{String(live.localOnly)}</output>
    <output data-testid="phase">{live.snapshot?.phase}</output>
    <output data-testid="revision">{live.snapshot?.meeting?.notes.revision}</output>
    <output data-testid="sequence">{live.snapshot?.sequence}</output>
    <output data-testid="entries">{live.snapshot?.entries.length}</output>
    <output data-testid="id">{live.snapshot?.id}</output>
    <MeetingAudioLibrary scope={scope} active={live.active} muted={live.muted} sessionId={live.snapshot?.id} seek={seek} />
  </>;
}

const root = createRoot(document.getElementById('root')!);
if (location.search === '?phone') {
  document.body.classList.add('mobile-app');
  const [{MobileLiveSheet}] = await Promise.all([import('../../../mobile/src/MobileLiveSheet'),import('../../../mobile/src/mobile.css')]);
  root.render(<I18nProvider><MobileLiveSheet open onDraft={() => {}} onClose={() => root.unmount()}
    transport={{...transport, incrementalMicrophone:false, editMeeting:async (_id, meeting) => meeting}} /></I18nProvider>);
} else root.render(<I18nProvider><Fixture/></I18nProvider>);
