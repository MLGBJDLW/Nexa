import { Pause, Play, Trash2 } from 'lucide-react';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { NexaSelect } from '../../components/ui/overlay';
import { useTranslation } from '../../i18n';
import {
  deleteMeetingAudio, listMeetingAudio, meetingAudioChanged, meetingAudioSample, readMeetingChunk,
  type MeetingRecording, type RecoveryPlan,
} from './meetingAudio';

type Seek = { atMs: number; token: number };
interface RecoveryTarget {
  settings: Pick<import('./liveTransport').MeetingSettings,'skill'|'language'>;
  open(id: string): void;
}
interface LibraryProps { recovery?: RecoveryTarget; native?: MeetingRecording['native']; scope: string; sessionId?: string; active: boolean; muted?: boolean; seek?: Seek }

const iconButton = 'inline-flex shrink-0 items-center justify-center rounded-lg p-2.5 hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-accent';
function duration(seconds: number) {
  return Math.floor(seconds / 60) + ':' + String(Math.floor(seconds % 60)).padStart(2, '0');
}

/** Queue one buffer ahead, so memory stays bounded regardless of recording length. */
async function playChunks(
  context: AudioContext, recording: MeetingRecording, from: number, update: (sample: number) => void,
) {
  const rate = recording.sampleRate;
  let sample = from;
  let next = context.currentTime;
  let previous = Promise.resolve();
  let clock = next;
  // Racing each chunk against one pending close promise would retain a
  // callback per chunk until playback stops. Only track the queued sources.
  const pending = new Set<() => void>();
  const progress = setInterval(() => {
    update(Math.min(sample, from + Math.floor(Math.max(0, context.currentTime - clock) * rate)));
  }, 200);
  const release = () => {
    clearInterval(progress);
    context.onstatechange = null;
    for (const finish of pending) finish();
  };
  context.onstatechange = () => { if (context.state === 'closed') release(); };
  try {
    while (sample < recording.samples && context.state !== 'closed') {
      const { offset, pcm } = await readMeetingChunk(recording, sample);
      if (String(context.state) === 'closed') return;
      const input = new Int16Array(pcm.buffer, pcm.byteOffset, pcm.byteLength / 2);
      const skip = sample - offset;
      const buffer = context.createBuffer(1, Math.min(input.length - skip, recording.samples - sample), rate);
      const output = buffer.getChannelData(0);
      for (let i = 0; i < output.length; i++) output[i] = input[i + skip] / 32768;
      const source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(context.destination);
      const ended = new Promise<void>(resolve => {
        const finish = () => {
          source.onended = null;
          source.disconnect();
          pending.delete(finish);
          resolve();
        };
        pending.add(finish);
        source.onended = finish;
      });
      const start = Math.max(next, context.currentTime);
      clock += start - next;
      source.start(start);
      next = start + buffer.duration;
      sample += output.length;
      await previous;
      previous = ended;
    }
    await previous;
  } finally {
    release();
  }
}

function RecordingPlayer({ record, seek, preview = false }: { record: MeetingRecording; seek?: Seek; preview?: boolean }) {
  const { t } = useTranslation();
  const [sample, setSample] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [error, setError] = useState<'live.audioDeleteFailed' | 'live.audioReadFailed' | null>(null);
  const player = useRef<AudioContext | null>(null);
  const clipRequest = useRef<AbortController | null>(null);
  const stop = useCallback(() => {
    clipRequest.current?.abort();
    clipRequest.current = null;
    const context = player.current;
    player.current = null;
    if (context) void context.close().catch(() => {});
    setPlaying(false);
  }, []);
  const play = useCallback(async (position: number, atMs?: number) => {
    stop();
    setError(null);
    if (preview && record.native && atMs !== undefined) {
      // Only native playback can arbitrate against an unmute from Android's
      // notification while the WebView is suspended.
      const request = clipRequest.current = new AbortController();
      setPlaying(true);
      try { await record.native.preview(record.sessionId, atMs, request.signal); }
      catch { if (!request.signal.aborted) setError('live.audioReadFailed'); }
      finally { if (clipRequest.current === request) stop(); }
      return;
    }
    let context: AudioContext | null = null;
    try {
      context = player.current = new AudioContext();
      setPlaying(true);
      await context.resume();
      if (context !== player.current) return;
      if (atMs !== undefined) position = await meetingAudioSample(record, atMs);
      if (context !== player.current) return;
      if (position >= record.samples) position = atMs === undefined ? 0 : Math.max(0, record.samples - record.sampleRate * 2);
      setSample(position);
      const clip = preview ? { ...record, samples: Math.min(record.samples, position + record.sampleRate * 5) } : record;
      await playChunks(context, clip, position, value => { if (context === player.current) setSample(value); });
      if (context === player.current) setSample(0);
    } catch {
      if (context === player.current) setError('live.audioReadFailed');
    } finally { if (context === player.current) stop(); }
  }, [record, stop, preview]);
  useLayoutEffect(() => stop, [stop]);
  useEffect(() => {
    if (seek) void play(0, seek.atMs);
  }, [seek?.token]);
  if (preview) return error ? <p role="alert" className="text-xs text-danger">{t(error)}</p> : playing ?
    <button type="button" className={iconButton + ' min-h-11 gap-2 text-sm'} onClick={stop}>
      <Pause size={16}/> {t('live.audioPause')}
    </button> : null;
  return <>
    <div className="flex items-center gap-2">
      <button type="button" className={iconButton} aria-label={t(playing ? 'live.audioPause' : 'live.audioPlay')}
        onClick={() => playing ? stop() : void play(sample)}>{playing ? <Pause size={16}/> : <Play size={16}/>}</button>
      <input type="range" min={0} max={record.samples} value={sample} className="min-w-0 flex-1 accent-accent"
        aria-label={t('live.audioSeek')} aria-valuetext={duration(sample / record.sampleRate)}
        onChange={event => {
          const value = Number(event.target.value);
          setSample(value);
          if (playing) void play(value);
        }} />
      <span className="text-xs tabular-nums text-text-secondary">{duration(sample / record.sampleRate)} / {duration(record.samples / record.sampleRate)}</span>
      <button type="button" className={iconButton} aria-label={t('live.audioDelete')}
        onClick={() => { stop(); setConfirm(true); }}><Trash2 size={15}/></button>
    </div>
    {(!record.finished || record.gaps > 0 || record.captionGaps > 0) && <p className="text-xs text-text-secondary">
      {[!record.finished && t('live.audioInterrupted'), record.gaps > 0 && t('live.audioGaps') + ' ' + record.gaps,
        record.captionGaps > 0 && t('live.audioCaptionGaps') + ' ' + record.captionGaps].filter(Boolean).join(' · ')}
    </p>}
    {!!record.captionIntervals?.length && <div role="group" aria-label={t('live.audioCaptionGaps')}
      className="flex max-h-32 flex-wrap gap-2 overflow-y-auto" data-testid="meeting-caption-gaps">
      {record.captionIntervals.map(([start, end]) => {
        const range = duration(start / record.sampleRate) + ' – ' + duration(Math.ceil(end / record.sampleRate));
        return <button key={start} type="button" className={iconButton + ' min-h-10 gap-2 border border-border text-xs tabular-nums'}
          aria-label={t('live.audioPlay') + ' · ' + range} onClick={() => void play(start)}>
          <Play size={13} />{range}
        </button>;
      })}
    </div>}
    {confirm && <div className="flex flex-wrap items-center gap-3 text-xs">
      <span>{t('live.audioDeleteConfirm')}</span>
      <button type="button" className="rounded border border-border px-3 py-2" onClick={() => setConfirm(false)}>{t('common.cancel')}</button>
      <button type="button" className="rounded border border-border px-3 py-2 text-danger" onClick={() => {
        stop();
        void deleteMeetingAudio(record.scope, record.sessionId, record.native).catch(() => setError('live.audioDeleteFailed'));
      }}>{t('common.delete')}</button>
    </div>}
    {error && <p role="alert" className="text-xs text-danger">{t(error)}</p>}
  </>;
}

function RecoverRecording({record, target}: {record:MeetingRecording; target:RecoveryTarget}) {
  const { t } = useTranslation();
  const [plan, setPlan] = useState<RecoveryPlan>();
  const [busy, setBusy] = useState(false);
  const [issue, setIssue] = useState<'live.phoneCloudSetup' | 'remote.speechNoMatch' | 'live.phoneRecoverFailed'>();
  const pause = useRef(false);
  const mounted = useRef(false);
  const running = useRef(false);
  useEffect(() => {
    mounted.current = true;
    const hide = () => { if (document.hidden) pause.current = true; };
    document.addEventListener('visibilitychange', hide);
    return () => { mounted.current = false; pause.current = true; document.removeEventListener('visibilitychange', hide); };
  }, []);
  const process = async (consent: boolean) => {
    if (!record.native || running.current) return;
    pause.current = false;
    running.current = true;
    setBusy(true); setIssue(undefined);
    let next = consent ? plan : undefined;
    try {
      // Only a second, explicit action can send audio. Preserve the reviewed
      // account across batches. A changed route needs a fresh confirmation.
      do {
        const response = await record.native.recover(record.sessionId, target.settings, next);
        if (!mounted.current) return;
        if (response.done) { setPlan(undefined); target.open(record.sessionId); return; }
        next = {...next, ...response};
        setPlan(next);
      } while (consent && !pause.current && !document.hidden);
    } catch (reason) {
      if (mounted.current) {
        setPlan(undefined);
        const message = String(reason);
        setIssue(message.includes('speech_configuration') ? 'live.phoneCloudSetup'
          : message.includes('speech_no_match') ? 'remote.speechNoMatch' : 'live.phoneRecoverFailed');
      }
    } finally { running.current = false; if (mounted.current) setBusy(false); }
  };
  return <div className="space-y-2 border-t border-border pt-2 text-xs leading-relaxed">
    {!plan && <button type="button" className={iconButton + ' min-h-11 border border-border font-medium'} disabled={busy}
      onClick={() => void process(false)}>{t('live.phoneRecover')}</button>}
    {plan && <>
      <p className="break-words">{t('live.phoneConsent')} <strong>{plan.destination}</strong></p>
      <div className="flex items-center gap-2">
        <progress className="min-w-0 flex-1 accent-accent" aria-label={t('live.phoneRecover')} value={plan.cursor} max={plan.total}/>
        <span className="tabular-nums">{duration(plan.cursor / record.sampleRate)} / {duration(plan.total / record.sampleRate)}</span>
      </div>
      {busy ? <button type="button" className={iconButton + ' min-h-11 border border-border'} onClick={() => {pause.current=true;}}>{t('live.phonePause')}</button> :
        <div className="flex flex-wrap gap-2">
          <button type="button" className={iconButton + ' min-h-11 border border-border'} onClick={() => setPlan(undefined)}>{t('common.cancel')}</button>
          <button type="button" className={iconButton + ' min-h-11 bg-accent text-white'} onClick={() => void process(true)}>{t('live.phoneApprove')}</button>
        </div>}
    </>}
    {issue && <p role="alert" className="text-danger">{t(issue)}</p>}
  </div>;
}

function Recordings({ scope, sessionId, seek, active, native, recovery }: LibraryProps) {
  const { t, locale } = useTranslation();
  const [records, setRecords] = useState<MeetingRecording[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [selection, select] = useState<string>();
  useEffect(() => {
    let revision = 0;
    const refresh = () => {
      const request = ++revision;
      void listMeetingAudio(scope, native).then(items => {
        if (request === revision) { setFailed(false); setRecords(items); }
      }).catch(() => { if (request === revision) setFailed(true); });
    };
    if (!active) meetingAudioChanged.addEventListener('change', refresh);
    refresh();
    return () => { revision++; meetingAudioChanged.removeEventListener('change', refresh); };
  }, [scope, active, native]);
  if (failed) return <p role="alert" className="text-xs text-danger">{t('live.audioReadFailed')}</p>;
  if (!records) return null;
  // Only the standalone library may fall back to the newest recording. An
  // open transcript must never expose playback or deletion for another one.
  const current = records.find(item => item.sessionId === (sessionId ?? selection)) ?? (sessionId ? undefined : records[0]);
  if (!current) return sessionId && (records.length || seek)
    ? <p role="status" className="text-xs text-text-secondary">{t('live.audioMissing')}</p> : null;
  if (active) return <RecordingPlayer record={current} seek={seek} preview/>;
  return <section className="min-w-0 space-y-2 rounded-xl border border-border bg-surface-1/60 px-4 py-3" data-testid="meeting-audio-library">
    {sessionId ? <h3 className="text-sm font-medium">{t('live.audioLibrary')}</h3> :
      <label className="flex flex-wrap items-center gap-2 text-sm font-medium">
        <span>{t('live.audioLibrary')}</span>
        <NexaSelect className="min-w-0 flex-1 rounded-lg border border-border bg-surface-1 px-2 py-1.5 text-xs"
          value={current.sessionId} onChange={event => select(event.target.value)}>
          {records.map(item => <option key={item.sessionId} value={item.sessionId}>{new Date(item.startedAt).toLocaleString(locale)}</option>)}
        </NexaSelect>
      </label>}
    <RecordingPlayer key={current.sessionId} record={current} seek={sessionId ? seek : undefined} />
    {!sessionId && recovery && current.native && current.sessionId.startsWith('local:') &&
      <RecoverRecording key={current.sessionId} record={current} target={recovery}/>}
  </section>;
}

export function MeetingAudioLibrary(props: LibraryProps) {
  const { scope, sessionId, active, muted, seek } = props;
  // A seek is a one-shot gesture. A later mute, stop, or host change must
  // never turn a stale preview into another playback request.
  const [request, setRequest] = useState<LibraryProps>();
  useEffect(() => {
    setRequest(sessionId && seek && (!active || muted) ? {scope, sessionId, active, seek} : undefined);
  }, [seek?.token]);
  useEffect(() => {
    if (!muted) setRequest(last => last?.active ? undefined : last);
  }, [muted]);
  const jump = request?.scope === scope && request.sessionId === sessionId && request.active === active &&
    request.seek?.token === seek?.token ? request.seek : undefined;
  if (active && (!muted || !sessionId || !jump)) return null;
  return <Recordings key={JSON.stringify([scope, sessionId, active, active && jump?.token])} {...props} seek={jump}/>;
}
