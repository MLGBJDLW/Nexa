import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { Headphones, Square } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { observeScrollFollow } from '../../lib/scrollFollow';
import { acceptsDuplexSelection, DuplexModelSetup, type DuplexSelection } from './DuplexModelSetup';
import type { LiveConnection, LiveProtocol, LiveSnapshot, LiveTransport } from './liveTransport';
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
  onConfigure?: (protocol: LiveProtocol) => void;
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

function ChatDuplexSession({ transport, onDelegate, conversationId, requestedDuplex, onConfigure, disabled, onActiveChange, ensureConversation, onFinish, onDismiss }: ChatDuplexProps & { onDismiss: () => void }) {
  const { t } = useTranslation();
  const owner = useRef(conversationId);
  const bindConversation = useCallback((id: string) => { owner.current ??= id; }, []);
  const prepare = useCallback((signal: AbortSignal) => {
    if (owner.current) return Promise.resolve(owner.current);
    return ensureConversation(signal, bindConversation);
  }, [ensureConversation, bindConversation]);
  const delegate = useCallback((prompt: string, signal: AbortSignal) => onDelegate(prompt, signal, bindConversation), [onDelegate, bindConversation]);
  const live = useLiveSession(transport, delegate, prepare, onFinish);
  const [connections, setConnections] = useState<LiveConnection[]>([]);
  const [loading, setLoading] = useState(true);
  const [lookupError, setLookupError] = useState('');
  const [revision, setRevision] = useState(0);
  const [video, setVideo] = useState<{ choice: string; source: LiveVideoSource } | null>(null);
  const preview = useRef<HTMLVideoElement>(null);
  useEffect(() => { if (preview.current) preview.current.srcObject = live.preview; }, [live.preview]);
  const [selection, setSelection] = useState<DuplexSelection>();
  useLayoutEffect(() => {
    if (conversationId !== owner.current) onDismiss();
  }, [conversationId, onDismiss]);
  useLayoutEffect(() => {
    onActiveChange?.(live.active);
    return () => onActiveChange?.(false);
  }, [onActiveChange, live.active]);
  useEffect(() => {
    let current = true;
    setLoading(true);
    setLookupError('');
    void transport.connections().then(items => {
      if (!current) return;
      setConnections(items);
      let saved = requestedDuplex;
      if (!saved && transport.preferenceKey) {
        try {
          saved = JSON.parse(localStorage.getItem(`nexa.chat.duplex:${transport.preferenceKey}`) || 'null');
          if (!saved) {
            const legacy = JSON.parse(localStorage.getItem(`nexa.live.setup:${transport.preferenceKey}`) || '{}');
            if (legacy.voiceConversation) saved = legacy;
          }
        } catch { /* Storage may be unavailable. */ }
      }
      if (saved && acceptsDuplexSelection(items, saved)) setSelection(saved);
    }).catch(error => { if (current) setLookupError(String(error)); })
      .finally(() => { if (current) setLoading(false); });
    return () => { current = false; };
  }, [transport, requestedDuplex, revision]);

  function start(choice: DuplexSelection) {
    setSelection(choice);
    if (transport.preferenceKey) {
      try { localStorage.setItem(`nexa.chat.duplex:${transport.preferenceKey}`, JSON.stringify(choice)); } catch { /* Optional preference. */ }
    }
    const source = video?.choice === JSON.stringify(choice) ? video.source : 'none';
    setVideo(null);
    void live.start({
      connectionId: choice.connectionId, protocol: choice.protocol, nativeModel: choice.model, nativeEndpoint: null,
      microphone: true, images: source !== 'none', voiceConversation: true, purpose: '', intervalSeconds: 2,
    }, source);
  }
  const status = live.busy || live.reconnecting ? 'connecting' : live.speaking ? 'speaking' : live.snapshot?.phase ?? 'stopped';
  return <div className="max-h-[42dvh] space-y-2 overflow-y-auto rounded-xl border border-border bg-surface-1 p-3">
    <p className="text-xs leading-relaxed text-text-secondary">{t('live.chatVoiceHint')}</p>
    {lookupError && <p role="alert" className="text-sm text-danger">{lookupError} <button type="button" onClick={() => setRevision(value => value + 1)}>{t('common.retry')}</button></p>}
    {live.error && <p role="alert" className="text-sm text-danger">{live.error}</p>}
    {live.active ? <div className="flex flex-wrap items-center gap-3">
      <span role="status" className="text-sm text-accent">{t(`live.${status}`)}</span>
      <button type="button" onClick={() => void live.stop()} className="inline-flex items-center gap-2 rounded-lg border border-danger/40 px-3 py-2 text-sm text-danger"><Square size={14}/>{t('live.stopVoice')}</button>
    </div> : <DuplexModelSetup selection={selection} connections={connections} disabled={disabled || loading} onConfigure={onConfigure} onUse={start} actionLabel={t('live.startVoice')}
      renderInputs={(choice, connection) => !connection.audioOnlyModels?.includes(choice.model) && <LiveVideoSourcePicker
        nativeScreenCapture={transport.nativeScreenCapture} value={video?.choice === JSON.stringify(choice) ? video.source : 'none'}
        onChange={source => setVideo({choice: JSON.stringify(choice), source})}/>} />}
    {live.previewImage && <img src={live.previewImage} alt={t('live.preview')} className="max-h-28 rounded object-contain"/>}
    {live.preview && <video ref={preview} muted autoPlay playsInline aria-label={t('live.preview')} className="max-h-28 rounded object-contain"/>}
    {live.active && live.playbackOverrun && <p role="status" className="text-xs text-text-secondary">{t('live.playbackOverrun')}</p>}
    {(live.active || !!live.error) && !!live.snapshot?.entries.length && <VoiceTranscript snapshot={live.snapshot}/>}
  </div>;
}

export function ChatDuplexControl(props: ChatDuplexProps) {
  const { t } = useTranslation();
  const id = useId();
  const [open, setOpen] = useState(Boolean(props.requestedDuplex));
  const dismiss = useCallback(() => setOpen(false), []);
  useEffect(() => {
    window.addEventListener('nexa:activityStopped', dismiss);
    return () => window.removeEventListener('nexa:activityStopped', dismiss);
  }, [dismiss]);
  useEffect(() => { if (props.requestedDuplex) setOpen(true); }, [props.requestedDuplex]);
  return <div className="min-w-0 space-y-1 text-text-primary" data-testid="chat-duplex-control">
    <button type="button" aria-expanded={open} aria-controls={id} disabled={!open && props.disabled} onClick={() => setOpen(!open)}
      className="inline-flex min-h-9 items-center gap-2 rounded-lg px-3 text-xs font-medium text-text-secondary hover:bg-surface-2 hover:text-text-primary disabled:opacity-50"><Headphones size={15}/>{t('live.voiceConversation')}</button>
    <div id={id}>{open && <ChatDuplexSession {...props} onDismiss={dismiss}/>}</div>
  </div>;
}
