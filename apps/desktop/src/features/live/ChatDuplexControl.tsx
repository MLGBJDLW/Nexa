import { createContext, useContext, type ReactElement, type ReactNode, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { AudioLines, LoaderCircle, Mic, MicOff, PhoneOff, Radio, Video, Wrench } from 'lucide-react';
import { MicrophoneWaveform } from '../../components/voice/MicrophoneWaveform';
import { useTranslation } from '../../i18n';
import { observeScrollFollow } from '../../lib/scrollFollow';
import { resolveDuplexPreference, sessionDelegationHandler, type DuplexSelection } from './duplexPreference';
import type { LiveConnection, LiveSnapshot, LiveTransport, StartLiveRequest } from './liveTransport';
import { LiveVideoSourcePicker } from './LiveVideoSourcePicker';
import { useLiveSession, type LiveVideoSource } from './useLiveSession';

export type ChatVoiceDelegate = (prompt: string, signal: AbortSignal, bindConversation: (id: string) => void) => Promise<string>;

interface ChatDuplexProps {
  children: ReactNode;
  onObserve?: () => void;
  transport: LiveTransport;
  conversationId: string | null;
  onDelegate: ChatVoiceDelegate;
  ensureConversation: (signal: AbortSignal, bindConversation: (id: string) => void) => Promise<string>;
  onFinish?: (conversationId: string) => void;
  requestedDuplex?: DuplexSelection;
  /** A mobile chat can reuse its selected provider account for a voice call. */
  chatConnectionId?: string | null;
  onConfigure?: () => void;
  setupHint?: string;
  disabled?: boolean;
  onActiveChange?: (active: boolean) => void;
}

function CallDuration({startedAt}: {startedAt: string}) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(tick);
  }, []);
  const seconds = Math.max(0, Math.floor((now - Date.parse(startedAt)) / 1000));
  if (!Number.isFinite(seconds)) return null;
  return <time className="tabular-nums">{Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, '0')}</time>;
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
  accountName?: string;
  video: boolean;
  tools?: boolean;
  sessionDelegation?: LiveConnection['sessionDelegationHandler'];
  error?: string;
}

const DuplexControls = createContext<{
  call: (className: string, disabled?: boolean, mode?: StartLiveRequest['agentMode']) => ReactNode;
  mute: ReactElement | null;
  shelf: ReactNode;
} | null>(null);

export function DuplexCallButton({className, disabled = false, mode}: {className: string; disabled?: boolean; mode?: StartLiveRequest['agentMode']}) {
  return useContext(DuplexControls)?.call(className, disabled, mode) ?? null;
}

export function DuplexMicrophone({children}: {children: ReactNode}) {
  return useContext(DuplexControls)?.mute ?? children;
}

export function DuplexShelf({secondaryCall, disabled = false, mode}: {secondaryCall: boolean; disabled?: boolean; mode?: StartLiveRequest['agentMode']}) {
  const controls = useContext(DuplexControls);
  if (!controls) return null;
  return <section data-testid="composer-live-shelf" className="flex min-w-0 flex-wrap items-center gap-x-2 px-2 text-xs text-text-secondary">
    {secondaryCall && controls.call('inline-flex size-8 items-center justify-center rounded-full text-accent hover:bg-surface-2', disabled, mode)}
    {controls.shelf}
  </section>;
}

export function ComposerDuplexProvider({options, children}: {options?: Omit<ChatDuplexProps, 'children'>; children: ReactNode}) {
  return options ? <ChatDuplexControl {...options}>{children}</ChatDuplexControl> : <>{children}</>;
}

export function ChatDuplexControl({ transport, children, onObserve, onDelegate, conversationId, requestedDuplex, chatConnectionId, onConfigure, setupHint, disabled, onActiveChange, ensureConversation, onFinish }: ChatDuplexProps) {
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
  const [callRoute, setCallRoute] = useState<VoiceRoute | null>(null);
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
  useLayoutEffect(() => {
    let current = true;
    setRoute(null);
    void (async () => {
      const connections = await transport.connections();
      const choice = await resolveDuplexPreference(transport, connections, requestedDuplex, chatConnectionId);
      const connection = connections.find(item => item.id === choice?.connectionId);
      const sessionDelegation = choice && connection ? sessionDelegationHandler(connection, choice.protocol, choice.model) : undefined;
      if (current) setRoute({
        choice, accountName: connection?.name,
        video: !!choice && !!connection && !(connection.audioOnlyModels?.includes(choice.model) ?? !!sessionDelegation),
        tools: choice ? connection?.toolModels?.includes(choice.model) : undefined,
        sessionDelegation,
      });
    })().catch(error => { if (current) setRoute({ choice: null, video: false, error: String(error) }); });
    return () => { current = false; };
  }, [transport, requestedDuplex, chatConnectionId, revision]);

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

  function start(mode?: StartLiveRequest['agentMode']) {
    if (!route?.choice) { setShowSetup(true); return; }
    const { connectionId, protocol, model } = route.choice;
    setCallRoute(route);
    const video = route.video && visualMenu ? source : 'none';
    setSource('none'); setVisualMenu(false); setShowSetup(false); setEndRequested(false); setStarted(true);
    void live.start({ connectionId, protocol, nativeModel: model, nativeEndpoint: null, microphone: true,
      images: video !== 'none', chatTools: !!route.sessionDelegation || route.tools,
      agentMode: route.tools || route.sessionDelegation === 'host' ? mode : undefined,
      voiceConversation: true, purpose: '', intervalSeconds: 2 }, video, route.sessionDelegation === 'client');
  }

  const inCall = live.active || ending;
  const displayedRoute = inCall ? callRoute : route;
  const ended = started && !inCall && !live.error;
  const status = endRequested ? (ending ? 'stopping' : 'voiceOff') : live.reconnecting || live.busy ? 'connecting'
    : live.speaking ? 'speaking' : live.muted ? 'micMuted' : live.snapshot?.phase ?? 'connecting';
  const disabledStart = !route || (!!route.choice && disabled) || live.active;
  const showRouteIssue = showSetup && route && !route.choice && !inCall;
  const button = 'inline-flex min-h-7 items-center justify-center gap-1.5 rounded-md px-1.5 font-medium hover:bg-surface-2 focus-visible:ring-2 focus-visible:ring-accent disabled:opacity-50';
  const voiceLabel = t(inCall ? 'live.stopVoice' : started ? 'live.restartVoice' : 'live.startVoice');
  const call = (className: string, blocked = false, mode?: StartLiveRequest['agentMode']) => <button type="button" className={className}
    data-testid="composer-voice-action" aria-label={voiceLabel} title={voiceLabel} aria-busy={!route && !inCall}
    onClick={inCall ? () => void end() : () => start(mode)} disabled={inCall ? ending : !!disabledStart || blocked}>
    {inCall ? <PhoneOff size={17} className={live.speaking ? 'motion-safe:animate-pulse' : ''} aria-hidden/> : <AudioLines size={17} aria-hidden/>}
  </button>;
  const mute = inCall ? <button type="button" disabled={live.busy || ending} aria-pressed={live.muted}
    aria-label={t(live.muted ? 'live.unmuteMic' : 'live.muteMic')} title={t(live.muted ? 'live.unmuteMic' : 'live.muteMic')}
    className="inline-flex size-9 shrink-0 items-center justify-center rounded-full text-accent hover:bg-surface-2"
    onClick={() => live.setMicrophoneMuted(!live.muted)}>
    {live.muted ? <MicOff size={17} aria-hidden/> : <Mic size={17} aria-hidden/>}
  </button> : null;
  const receipt = live.snapshot?.entries.slice().reverse().find(entry => entry.id.startsWith('tool:'));
  const shelf = <>
      {onObserve && <button type="button" onClick={onObserve} disabled={inCall} className={button}>
        <Radio size={14} aria-hidden/>{t('live.title')}
      </button>}
      <span role="status" aria-live="polite" className="inline-flex min-w-0 items-center gap-1.5 text-xs text-text-secondary">
        {inCall && (status === 'connecting' || status === 'stopping' ? <LoaderCircle className="motion-safe:animate-spin" size={14} aria-hidden/>
          : <span aria-hidden className={'h-2 w-2 rounded-full ' + (endRequested || live.muted ? 'bg-text-tertiary' : 'bg-accent')}/>)}
        {!inCall && started && <MicOff size={15} aria-hidden/>}
        {inCall ? t(`live.${status}`) : ended ? <><span>{t('live.voiceEnded')}</span><span aria-hidden>·</span><span>{t('live.voiceOff')}</span></> : started && live.error ? t('live.voiceOff') : ''}
      </span>
      {inCall && live.snapshot && <CallDuration startedAt={live.snapshot.startedAt}/>}
      {inCall && !live.muted && live.analyser && <MicrophoneWaveform analyser={live.analyser} barCount={7} className="h-4 text-accent"/>}
      {inCall && receipt && <span className="inline-flex min-w-0 max-w-48 items-center gap-1 truncate rounded bg-surface-2 px-1.5 py-0.5" title={receipt.text}>
        <Wrench size={12} aria-hidden/><span className="truncate">{receipt.text}</span>
      </span>}
      {!inCall && route?.video && <button type="button" aria-label={t('live.visualInput')} title={t('live.visualInput')}
        aria-expanded={visualMenu} className={button + ' text-text-secondary hover:bg-surface-2'}
        onClick={() => { setVisualMenu(!visualMenu); setSource('none'); }}><Video size={16} aria-hidden/></button>}
      {displayedRoute?.choice && <span title={[displayedRoute.accountName, displayedRoute.choice.model].filter(Boolean).join(' · ')} className="inline-flex min-w-0 max-w-48 items-center gap-1 truncate text-text-tertiary">
        {displayedRoute.tools && <Wrench size={12} aria-label={t('chat.contextBreakdownTools')}/>}{onConfigure && !inCall ? <button type="button" onClick={onConfigure} className="truncate hover:underline" title={t('live.voiceSettings')}>{displayedRoute.choice.model}</button> : <span className="truncate">{displayedRoute.choice.model}</span>}
      </span>}
    {showRouteIssue && <div className="flex flex-wrap items-center gap-2 text-sm text-text-secondary">
      <p role={route.error ? 'alert' : 'status'}>{route.error || setupHint || t('live.duplexUnavailable')}</p>
      {onConfigure && <button type="button" className={button + ' text-accent'} onClick={onConfigure}>{t('live.voiceSettings')}</button>}
      {(route.error || !onConfigure) && <button type="button" className={button + ' text-accent'} onClick={() => setRevision(value => value + 1)}>{t('common.retry')}</button>}
    </div>}
    {!inCall && visualMenu && route?.video && <LiveVideoSourcePicker nativeScreenCapture={transport.nativeScreenCapture} value={source} onChange={setSource}/>}
    {(started || inCall) && live.error && <p role="alert" className="text-sm text-danger">{live.error}</p>}
    {inCall && live.previewImage && <img src={live.previewImage} alt={t('live.preview')} className="h-10 max-w-20 rounded object-contain"/>}
    {inCall && live.preview && <video ref={preview} muted autoPlay playsInline aria-label={t('live.preview')} className="h-10 max-w-20 rounded object-contain"/>}
    {inCall && live.playbackOverrun && <p role="status" className="text-xs text-text-secondary">{t('live.playbackOverrun')}</p>}
    {inCall && !!live.snapshot?.entries.length && <details className="w-full min-w-0 text-xs">
      <summary className="cursor-pointer truncate py-1" title={t('live.transcriptTitle')}>{live.snapshot.entries[live.snapshot.entries.length - 1]?.text}</summary>
      <VoiceTranscript snapshot={live.snapshot}/>
    </details>}
  </>;
  return <DuplexControls.Provider value={{call, mute, shelf}}>
    <div className="contents" data-testid="chat-duplex-control">{children}</div>
  </DuplexControls.Provider>;
}
