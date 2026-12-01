import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { AudioLines, LoaderCircle, Mic, MicOff, PhoneOff, Video } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { observeScrollFollow } from '../../lib/scrollFollow';
import { resolveDuplexPreference, type DuplexSelection } from './duplexPreference';
import type { LiveSnapshot, LiveTransport } from './liveTransport';
import { LiveVideoSourcePicker } from './LiveVideoSourcePicker';
import { useLiveSession, type LiveVideoSource } from './useLiveSession';

export type ChatVoiceDelegate = (prompt: string, signal: AbortSignal, bindConversation: (id: string) => void) => Promise<string>;

interface ChatDuplexProps {
  transport: LiveTransport;
  conversationId: string | null;
  onDelegate: ChatVoiceDelegate;
  ensureConversation: (signal: AbortSignal, bindConversation: (id: string) => void) => Promise<string>;
  onFinish?: (conversationId: string) => void;
  requestedDuplex?: DuplexSelection;
  onConfigure?: () => void;
  setupHint?: string;
  disabled?: boolean;
  onActiveChange?: (active: boolean) => void;
}

function VoiceTranscript({ snapshot }: { snapshot: LiveSnapshot }) {
  const { t } = useTranslation();
  const scroller = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  useEffect(() => {
    if (scroller.current && content.current) return observeScrollFollow(scroller.current, content.current, following, () => {});
  }, []);
  return <div ref={scroller} className="max-h-36 overflow-y-auto text-sm" role="log" aria-label={t('live.transcriptTitle')}>
    <div ref={content} className="space-y-1.5">{snapshot.entries.map(entry => <p key={entry.id} className="whitespace-pre-wrap break-words">
      <span className="mr-2 text-xs font-medium text-text-tertiary">{t(entry.role === 'user' ? 'live.speech' : entry.role === 'notice' ? 'live.captureStatus' : 'live.replies')}</span>{entry.text}
    </p>)}</div>
  </div>;
}

interface VoiceRoute {
  choice: DuplexSelection | null;
  video: boolean;
  error?: string;
}

export function ChatDuplexControl({ transport, onDelegate, conversationId, requestedDuplex, onConfigure, setupHint, disabled, onActiveChange, ensureConversation, onFinish }: ChatDuplexProps) {
  const { t } = useTranslation();
  const owner = useRef(conversationId);
  const bindConversation = useCallback((id: string) => { owner.current ??= id; }, []);
  const prepare = useCallback((signal: AbortSignal) => {
    if (owner.current) return Promise.resolve(owner.current);
    return ensureConversation(signal, id => { if (!signal.aborted) bindConversation(id); });
  }, [ensureConversation, bindConversation]);
  const delegate = useCallback((prompt: string, signal: AbortSignal) => onDelegate(prompt, signal, id => {
    if (!signal.aborted) bindConversation(id);
  }), [onDelegate, bindConversation]);
  const live = useLiveSession(transport, delegate, prepare, onFinish);
  const [route, setRoute] = useState<VoiceRoute | null>(null);
  const [revision, setRevision] = useState(0);
  const [showSetup, setShowSetup] = useState(false);
  const [started, setStarted] = useState(false);
  const [ending, setEnding] = useState(false);
  const [endRequested, setEndRequested] = useState(false);
  const [visualMenu, setVisualMenu] = useState(false);
  const [source, setSource] = useState<LiveVideoSource>('none');
  const preview = useRef<HTMLVideoElement>(null);
  useEffect(() => { if (preview.current) preview.current.srcObject = live.preview; }, [live.preview]);

  useEffect(() => {
    const refresh = () => setRevision(value => value + 1);
    window.addEventListener('nexa:duplex-preference-changed', refresh);
    window.addEventListener('focus', refresh);
    return () => {
      window.removeEventListener('nexa:duplex-preference-changed', refresh);
      window.removeEventListener('focus', refresh);
    };
  }, []);
  // Resolve routing before the click. Playback and screen capture need the original user gesture.
  useEffect(() => {
    let current = true;
    setRoute(null);
    void (async () => {
      const connections = await transport.connections();
      const choice = await resolveDuplexPreference(transport, connections, requestedDuplex);
      const connection = connections.find(item => item.id === choice?.connectionId);
      if (current) setRoute({ choice, video: !!choice && !!connection && !connection.audioOnlyModels?.includes(choice.model) });
    })().catch(error => { if (current) setRoute({ choice: null, video: false, error: String(error) }); });
    return () => { current = false; };
  }, [transport, requestedDuplex, revision]);

  const { stop, setError } = live;
  const end = useCallback(async () => {
    setError('');
    setEndRequested(true);
    setEnding(true);
    try { await stop(); } finally { setEnding(false); }
  }, [stop, setError]);
  useEffect(() => {
    const stopActivity = () => { if (started) void end(); };
    window.addEventListener('nexa:activityStopped', stopActivity);
    return () => window.removeEventListener('nexa:activityStopped', stopActivity);
  }, [end, started]);
  useLayoutEffect(() => {
    if (conversationId === owner.current) return;
    owner.current = conversationId;
    setEndRequested(true);
    void stop();
    setStarted(false); setShowSetup(false); setVisualMenu(false); setSource('none'); setError('');
  }, [conversationId, stop, setError]);
  useLayoutEffect(() => {
    onActiveChange?.(live.active);
    return () => onActiveChange?.(false);
  }, [onActiveChange, live.active]);

  function start() {
    if (!route?.choice) { setShowSetup(true); return; }
    const { connectionId, protocol, model } = route.choice;
    const video = route.video && visualMenu ? source : 'none';
    setSource('none'); setVisualMenu(false); setShowSetup(false); setEndRequested(false); setStarted(true);
    void live.start({ connectionId, protocol, nativeModel: model, nativeEndpoint: null, microphone: true,
      images: video !== 'none', voiceConversation: true, purpose: '', intervalSeconds: 2 }, video);
  }

  const inCall = live.active || ending;
  const ended = started && !inCall && !live.error;
  const status = endRequested ? (ending ? 'stopping' : 'voiceOff') : live.reconnecting || live.busy ? 'connecting'
    : live.speaking ? 'speaking' : live.muted ? 'micMuted' : live.snapshot?.phase ?? 'connecting';
  const disabledStart = !route || (!!route.choice && disabled) || live.active;
  const showRouteIssue = showSetup && route && !route.choice && !inCall;
  const button = 'inline-flex min-h-11 min-w-11 items-center justify-center gap-2 rounded-lg px-3 text-sm font-medium focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent disabled:opacity-50';
  return <section aria-label={t('live.voiceConversation')} data-testid="chat-duplex-control" className={inCall
    ? 'min-w-0 space-y-2 rounded-xl border border-accent/40 bg-surface-1 p-2 text-text-primary'
    : 'min-w-0 space-y-1 text-text-primary'}>
    <div className="flex flex-wrap items-center gap-2">
      <button type="button" onClick={inCall ? () => void end() : start}
        disabled={inCall ? ending : !!disabledStart}
        className={button + (inCall ? ' bg-danger text-white' : ' border border-accent/40 bg-accent/10 text-accent hover:bg-accent/20')}>
        {inCall ? <PhoneOff size={17} aria-hidden/> : !route ? <LoaderCircle size={17} className="motion-safe:animate-spin" aria-hidden/> : <AudioLines size={17} aria-hidden/>}
        {t(inCall ? 'live.stopVoice' : started ? 'live.restartVoice' : 'live.startVoice')}
      </button>
      {inCall && !endRequested && <button type="button" disabled={live.busy} aria-pressed={live.muted}
        className={button + ' border border-border bg-surface-2 text-text-primary'}
        onClick={() => live.setMicrophoneMuted(!live.muted)}>
        {live.muted ? <MicOff size={16} aria-hidden/> : <Mic size={16} aria-hidden/>}
        {t(live.muted ? 'live.unmuteMic' : 'live.muteMic')}
      </button>}
      <span role="status" aria-live="polite" className="inline-flex items-center gap-1.5 text-sm text-text-secondary">
        {inCall && (status === 'connecting' || status === 'stopping' ? <LoaderCircle className="motion-safe:animate-spin" size={14} aria-hidden/>
          : <span aria-hidden className={'h-2 w-2 rounded-full ' + (endRequested || live.muted ? 'bg-text-tertiary' : 'bg-accent')}/>)}
        {!inCall && started && <MicOff size={15} aria-hidden/>}
        {inCall ? t(`live.${status}`) : ended ? <><span>{t('live.voiceEnded')}</span><span aria-hidden>·</span><span>{t('live.voiceOff')}</span></> : started && live.error ? t('live.voiceOff') : ''}
      </span>
      {!inCall && route?.video && <button type="button" aria-label={t('live.visualInput')} title={t('live.visualInput')}
        aria-expanded={visualMenu} className={button + ' text-text-secondary hover:bg-surface-2'}
        onClick={() => { setVisualMenu(!visualMenu); setSource('none'); }}><Video size={16} aria-hidden/></button>}
    </div>
    {showRouteIssue && <div className="flex flex-wrap items-center gap-2 text-sm text-text-secondary">
      <p role={route.error ? 'alert' : 'status'}>{route.error || setupHint || t('live.duplexUnavailable')}</p>
      {onConfigure && <button type="button" className={button + ' text-accent'} onClick={onConfigure}>{t('live.voiceSettings')}</button>}
      {(route.error || !onConfigure) && <button type="button" className={button + ' text-accent'} onClick={() => setRevision(value => value + 1)}>{t('common.retry')}</button>}
    </div>}
    {!inCall && visualMenu && route?.video && <LiveVideoSourcePicker nativeScreenCapture={transport.nativeScreenCapture} value={source} onChange={setSource}/>}
    {(started || inCall) && live.error && <p role="alert" className="text-sm text-danger">{live.error}</p>}
    {inCall && live.previewImage && <img src={live.previewImage} alt={t('live.preview')} className="max-h-28 rounded object-contain"/>}
    {inCall && live.preview && <video ref={preview} muted autoPlay playsInline aria-label={t('live.preview')} className="max-h-28 rounded object-contain"/>}
    {inCall && live.playbackOverrun && <p role="status" className="text-xs text-text-secondary">{t('live.playbackOverrun')}</p>}
    {inCall && !!live.snapshot?.entries.length && <VoiceTranscript snapshot={live.snapshot}/>}
  </section>;
}
