import { createContext, useContext, type ReactElement, type ReactNode, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { AudioLines, Minimize2, Mic, MicOff, PhoneOff, Radio, Waves, Wrench, X } from 'lucide-react';
import { DuplexLake } from './DuplexLake';
import { ComputerUseGlyph } from '../../components/ComputerUseGlyph';
import { lakeScenes, savedLakeScene, type LakeScene } from './lakeScenery';
import { useTranslation } from '../../i18n';
import { observeScrollFollow } from '../../lib/scrollFollow';
import { resolveDuplexPreference, sessionDelegationHandler, supportsLiveFrames, supportsLiveText, supportsLiveTools, type DuplexSelection } from './duplexPreference';
import type { LiveConnection, LiveSnapshot, LiveTransport, StartLiveRequest } from './liveTransport';
import { LiveVideoSourcePicker } from './LiveVideoSourcePicker';
import { LiveTextInput } from './LiveTextInput';
import { VoiceToolsSwitch } from './VoiceToolsSwitch';
import { useLiveSession, type LiveVideoSource } from './useLiveSession';

export type ChatVoiceDelegate = (prompt: string, signal: AbortSignal, bindConversation: (id: string) => void) => Promise<string>;
export type VoiceStatus = LiveSnapshot['phase'] | 'voiceOff' | 'speaking' | 'micMuted';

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
  fastScreen?: boolean;
  sharingScreen?: boolean;
  video: boolean;
  tools?: boolean;
  sessionDelegation?: LiveConnection['sessionDelegationHandler'];
  error?: string;
}

const DuplexControls = createContext<{
  call: (className: string, disabled?: boolean, mode?: StartLiveRequest['agentMode']) => ReactNode;
  mute: ReactElement | null;
  capture: ((onClose?: () => void, mode?: StartLiveRequest['agentMode'], dictating?: boolean) => ReactNode) | null;
} | null>(null);

export function DuplexCallButton({className, disabled = false, mode}: {className: string; disabled?: boolean; mode?: StartLiveRequest['agentMode']}) {
  return useContext(DuplexControls)?.call(className, disabled, mode) ?? null;
}

export function DuplexMicrophone({children}: {children: ReactNode}) {
  return useContext(DuplexControls)?.mute ?? children;
}

export function useDuplexCaptureOptions() {
  return useContext(DuplexControls)?.capture ?? null;
}

function WaveIcon() {
  return <span className="duplex-wave" aria-hidden="true"><i/><i/><i/><i/><i/></span>;
}

export function ComposerDuplexProvider({options, children}: {options?: Omit<ChatDuplexProps, 'children'>; children: ReactNode}) {
  return options ? <ChatDuplexControl {...options}>{children}</ChatDuplexControl> : <>{children}</>;
}

export function ChatDuplexControl({ transport, children, onObserve, onDelegate, conversationId, requestedDuplex, chatConnectionId, onConfigure, setupHint, disabled, onActiveChange, ensureConversation, onFinish }: ChatDuplexProps) {
  const { t } = useTranslation();
  const [lakeScene, setLakeScene] = useState(savedLakeScene);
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
  const [toolsFor, setToolsFor] = useState<VoiceRoute | null>(null);
  const [callRoute, setCallRoute] = useState<VoiceRoute | null>(null);
  const [revision, setRevision] = useState(0);
  const [showSetup, setShowSetup] = useState(false);
  const [started, setStarted] = useState(false);
  const [ending, setEnding] = useState(false);
  const [endRequested, setEndRequested] = useState(false);
  const [minimized, setMinimized] = useState(false);
  const [showNotice, setShowNotice] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const [source, setSource] = useState<LiveVideoSource>('none');
  const preview = useRef<HTMLVideoElement>(null);
  useEffect(() => { if (preview.current) preview.current.srcObject = live.preview; }, [live.preview, minimized]);

  useEffect(() => {
    const refresh = () => setRevision(value => value + 1);
    window.addEventListener('nexa:duplex-preference-changed', refresh);
    window.addEventListener('nexa:computer-use-changed', refresh);
    window.addEventListener('focus', refresh);
    return () => {
      window.removeEventListener('nexa:duplex-preference-changed', refresh);
      window.removeEventListener('nexa:computer-use-changed', refresh);
      window.removeEventListener('focus', refresh);
    };
  }, []);
  // Resolve routing before the click. Playback and screen capture need the original user gesture.
  useLayoutEffect(() => {
    let current = true;
    setRoute(null);
    setToolsFor(null);
    void (async () => {
      const connections = await transport.connections();
      const choice = await resolveDuplexPreference(transport, connections, requestedDuplex, chatConnectionId);
      const connection = connections.find(item => item.id === choice?.connectionId);
      const sessionDelegation = choice && connection ? sessionDelegationHandler(connection, choice.protocol, choice.model) : undefined;
      if (current) setRoute({
        choice, accountName: connection?.name,
        fastScreen: connection?.computerUseMode === 'fast',
        video: !!choice && !!connection && supportsLiveFrames(connection, choice.protocol, choice.model)
          && (!!connection.audioOnlyModels || !sessionDelegation),
        tools: choice && connection ? choice.protocol === 'openRouterRealtime'
          ? supportsLiveTools(connection, choice.protocol, choice.model)
          : connection.toolModels?.includes(choice.model) : undefined,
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
    setToolsFor(null);
    setEndRequested(true);
    void stop();
    setStarted(false); setShowSetup(false); setMinimized(false); setSource('none'); setError('');
  }, [conversationId, stop, setError]);
  useLayoutEffect(() => {
    onActiveChange?.(live.active);
    return () => onActiveChange?.(false);
  }, [onActiveChange, live.active]);

  const optionalTools = route?.choice?.protocol === 'openRouterRealtime' && !!(route.tools || route.sessionDelegation);
  const routerToolsEnabled = optionalTools && toolsFor === route;
  function start(mode?: StartLiveRequest['agentMode'], selectedSource: LiveVideoSource = 'none') {
    if (!route?.choice) {
      if (onConfigure && !route?.error) onConfigure();
      else { setShowSetup(true); setShowNotice(true); }
      return;
    }
    const { connectionId, protocol, model, voice } = route.choice;
    const allowTools = protocol !== 'openRouterRealtime' || routerToolsEnabled;
    // Consume the opt-in before opening media. A failed or interrupted call
    // cannot arm the following attempt or silently change its permissions.
    setToolsFor(null);
    // Only the explicit Start inside the visual picker can attach a source.
    // Closing that picker never arms the ordinary voice button for capture.
    const video = route.video ? selectedSource : 'none';
    const sharingScreen = video !== 'none' && video !== 'camera';
    const fast = Boolean(route.fastScreen && sharingScreen);
    setCallRoute({ ...route, sharingScreen });
    setSource('none'); setMinimized(fast); setShowSetup(false); setEndRequested(false); setShowNotice(true); setStarted(true);
    void live.start({ connectionId, protocol, nativeModel: model, ...(voice && { voice }), nativeEndpoint: null, microphone: true,
      images: video !== 'none', chatTools: allowTools && (!!route.sessionDelegation || route.tools),
      agentMode: allowTools && (route.tools || route.sessionDelegation === 'host') ? mode : undefined,
      voiceConversation: true, purpose: '', intervalSeconds: fast ? 1 : 2 }, video, allowTools && route.sessionDelegation === 'client');
  }

  const inCall = live.active || ending;
  const displayedRoute = inCall ? callRoute : route;
  const ended = started && !inCall && !live.error;
  const status: VoiceStatus = endRequested ? (ending ? 'stopping' : 'voiceOff') : live.reconnecting || live.busy ? 'connecting'
    : live.speaking ? 'speaking' : live.muted ? 'micMuted' : live.snapshot?.phase ?? 'connecting';
  const disabledStart = !route || (!!route.choice && disabled) || live.active;
  const showRouteIssue = showSetup && route && !route.choice && !inCall;
  const expanded = inCall && !minimized;
  useEffect(() => {
    if (!inCall || !callRoute?.sharingScreen || ending) return;
    let previous = -Infinity;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.repeat || event.isComposing) return;
      const now = performance.now();
      if (now - previous < 900) {
        event.preventDefault();
        void end();
      }
      previous = now;
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [callRoute?.sharingScreen, inCall, ending, end]);
  useLayoutEffect(() => {
    const node = dialog.current;
    if (!expanded || !node) return;
    node.showModal();
    return () => node.close();
  }, [expanded]);
  useEffect(() => {
    if (!ended || !showNotice) return;
    const timer = window.setTimeout(() => setShowNotice(false), 5000);
    return () => window.clearTimeout(timer);
  }, [ended, showNotice]);
  const voiceLabel = t(inCall ? 'live.stopVoice' : started ? 'live.restartVoice' : 'live.startVoice');
  const toolSwitch = (compact: boolean, blocked: boolean) => optionalTools && !inCall &&
    <VoiceToolsSwitch compact={compact} checked={routerToolsEnabled} disabled={!!disabledStart || blocked}
      onChange={value => setToolsFor(value ? route : null)}/>;
  const call = (className: string, blocked = false, mode?: StartLiveRequest['agentMode']) => <>
    {toolSwitch(true,blocked)}
    <button type="button" className={className}
    data-testid="composer-voice-action" aria-hidden={expanded || undefined} aria-label={voiceLabel} title={voiceLabel} aria-busy={!route && !inCall}
    onClick={inCall ? () => void end() : () => start(mode)} disabled={inCall ? ending : !!disabledStart || blocked}>
    {inCall ? <PhoneOff size={18} aria-hidden/> : <WaveIcon/>}
  </button></>;
  const muteLabel = t(live.muted ? 'live.unmuteMic' : 'live.muteMic');
  const muteButton = (className: string) => <button type="button" disabled={live.busy || endRequested} aria-pressed={live.muted}
    aria-label={muteLabel} title={muteLabel} className={className} onClick={() => live.setMicrophoneMuted(!live.muted)}>
    {live.muted ? <MicOff size={18} aria-hidden/> : <Mic size={18} aria-hidden/>}
  </button>;
  const capture = !inCall && (onObserve || route?.video) ? (onClose?: () => void, mode?: StartLiveRequest['agentMode'], dictating = false) => <div className="w-full space-y-2 border-t border-border px-2 pt-2">
    {toolSwitch(false,dictating)}
    {route?.video && <div><span className="text-xs text-text-secondary">{t('live.visualInput')}</span>
      <LiveVideoSourcePicker nativeScreenCapture={transport.nativeScreenCapture} value={source} onChange={setSource}/>
      {route.fastScreen && source !== 'none' && source !== 'camera' && <p role="status" className="mt-1 text-xs leading-5 text-warning">{t('settings.computerUseCost')}</p>}</div>}
    {route?.choice && <button type="button" disabled={!!disabledStart || dictating} className="inline-flex min-h-9 items-center gap-2 text-sm text-accent" onClick={() => { onClose?.(); start(mode, source); }}><AudioLines size={15}/>{voiceLabel}</button>}
    {onObserve && <button type="button" className="inline-flex min-h-9 items-center gap-2 text-sm text-accent" onClick={() => { onClose?.(); onObserve(); }}>
      <Radio size={15} aria-hidden/>{t('live.title')}</button>}
  </div> : null;
  const receipt = live.snapshot?.entries.slice().reverse().find(entry => entry.id.startsWith('tool:'));
  const notice = showRouteIssue ? route.error || setupHint || t('live.duplexUnavailable') : live.error;
  return <DuplexControls.Provider value={{call, mute: expanded ? <span hidden/> : inCall ? muteButton('inline-flex size-9 items-center justify-center rounded-full text-accent') : null, capture}}>
    <div className="contents" data-testid="chat-duplex-control">{children}
      {expanded && <dialog ref={dialog} className="duplex-lake" aria-label={t('live.voiceConversation')}
        onCancel={event => { event.preventDefault(); setMinimized(true); }}>
        <DuplexLake microphone={live.muted ? null : live.analyser} output={live.outputAnalyser} scene={lakeScene}/>
        <header className="duplex-lake-head"><div>
          <h2>{t('live.voiceConversation')}</h2>
          <p className="duplex-lake-meta">{[displayedRoute?.accountName, displayedRoute?.choice?.model].filter(Boolean).join(' · ')}</p>
        </div><div className="duplex-lake-tools"><label className="duplex-scene-picker">
          <Waves size={16} aria-hidden/><select aria-label={t('live.waterScene')} value={lakeScene} onChange={event => {
            const next = event.target.value as LakeScene;
            setLakeScene(next);
            try { localStorage.setItem('nexa.live.water', next); } catch { /* Storage may be unavailable. */ }
          }}>{lakeScenes.map(scene => <option key={scene} value={scene}>{t(`live.waterScene.${scene}`)}</option>)}</select>
        </label><button type="button" className="duplex-lake-button" aria-label={t('app.minimizeWindow')} title={t('app.minimizeWindow')} onClick={() => setMinimized(true)}><Minimize2 size={19}/></button></div></header>
        <div className="duplex-lake-footer">
          {live.previewImage && <img src={live.previewImage} alt={t('live.preview')} className="max-h-16 rounded-lg"/>}
          {live.preview && <video ref={preview} muted autoPlay playsInline aria-label={t('live.preview')} className="max-h-16 rounded-lg"/>}
          {live.playbackOverrun && <p role="status" className="text-xs">{t('live.playbackOverrun')}</p>}
          {live.error && <p role="alert">{live.error}</p>}
          {receipt && <p className="inline-flex items-center gap-2 text-sm"><Wrench size={14}/>{receipt.text}</p>}
          <LiveTextInput key={live.snapshot?.id} active={supportsLiveText(live.snapshot)}
            enabled={live.acceptsText} submit={live.submitText}/>
          {!!live.snapshot?.entries.length && <details><summary>{t('live.transcriptTitle')}</summary><VoiceTranscript snapshot={live.snapshot}/></details>}
          <p className="inline-flex items-center gap-2"><span role="status">{t(`live.${status}`)}</span>
            {live.snapshot && <CallDuration startedAt={live.snapshot.startedAt}/>}</p>
          <div className="duplex-lake-actions">{muteButton('duplex-lake-button')}
            <button type="button" data-end className="duplex-lake-button" aria-label={voiceLabel} title={voiceLabel} disabled={ending} onClick={() => void end()}><PhoneOff size={20}/></button></div>
        </div>
      </dialog>}
      {inCall && minimized && <div className="duplex-call-chip" data-testid="duplex-call-chip">
        <button type="button" className="flex min-h-8 min-w-0 items-center gap-2" aria-label={t('live.voiceConversation')} onClick={() => setMinimized(false)}>
          {callRoute?.sharingScreen ? <><ComputerUseGlyph fast={callRoute.fastScreen}/><span>{t('live.screen')}</span></> : <AudioLines size={16}/>}
          <span className="truncate">{t(`live.${status}`)}</span>
        </button>
        {callRoute?.sharingScreen && <button type="button" className="flex min-h-8 items-center gap-1 rounded-lg bg-danger/10 px-2 text-danger"
          disabled={ending} onClick={() => void end()} aria-label={t('live.stop')} title={t('live.stop')}>
          <PhoneOff size={15} aria-hidden/>{t('chat.stop')}
        </button>}
      </div>}
      {!inCall && showNotice && (notice || ended) && <div className="duplex-call-chip">
        <span role={notice ? 'alert' : 'status'}><span>{notice || t('live.voiceEnded')}</span> · <span>{t('live.voiceOff')}</span></span>
        {showRouteIssue && <button type="button" onClick={() => setRevision(value => value + 1)}>{t('common.retry')}</button>}
        <button type="button" aria-label={t('common.close')} onClick={() => setShowNotice(false)}><X size={15}/></button>
      </div>}
    </div>
  </DuplexControls.Provider>;
}
