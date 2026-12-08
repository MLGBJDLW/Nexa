import { NexaSelect } from '../../components/ui/overlay';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Activity, CircleStop, FileText, Loader2, MessageCircle, Mic, Radio, Trash2, X } from 'lucide-react';
import { useTranslation, type TranslationKey } from '../../i18n';
import type { LiveConnection, LiveProtocol, LiveRecordRef, LiveTransport } from './liveTransport';
import { useLiveSession, type LiveVideoSource } from './useLiveSession';
import { LiveRecordPanels } from './LiveRecordPanels';
import { DuplexVoicePicker } from './DuplexVoicePicker';
import { duplexModels, duplexProviders, isLiveProtocol, readDuplexPreference, sessionDelegationHandler, type DuplexSelection } from './duplexPreference';
import { ConnectionModelPicker } from '../models/ConnectionModelPicker';
import type { TurnModelSelection } from '../models/modelChoices';
import { LiveVideoSourcePicker } from './LiveVideoSourcePicker';

const field = 'w-full rounded-lg border border-border bg-surface-1 px-3 py-2 text-sm text-text-primary outline-none focus:ring-2 focus:ring-accent/50 disabled:opacity-50';
const button = 'inline-flex items-center justify-center gap-2 rounded-lg border border-border px-3 py-2 text-sm font-medium transition-colors hover:bg-surface-2 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent disabled:opacity-40 disabled:pointer-events-none';

interface LiveSetup { voice?: string; connectionId?: string; summaryId?: string; purpose?: string; microphone?: boolean; interval?: number; protocol?: LiveProtocol | ''; model?: string; observerModel?: TurnModelSelection | null; summaryModel?: TurnModelSelection | null }
type HistoryCursor = [startedAt: string, id: string];
function workspaceProtocols(connection: LiveConnection, clientTasks: boolean) {
  return connection.nativeProtocols.filter(value => isLiveProtocol(value) && workspaceModel(connection, value, clientTasks) !== '');
}
function workspaceModel(connection: LiveConnection, protocol: LiveProtocol, clientTasks: boolean) {
  const models = duplexModels(connection, protocol);
  return models.find(model => protocol === 'qwenAudioLive' || !connection.audioOnlyModels?.includes(model)
    || sessionDelegationHandler(connection, protocol, model) === 'host'
    || (clientTasks && sessionDelegationHandler(connection, protocol, model) === 'client')) ?? '';
}
function savedSetup(key?: string): LiveSetup {
  try {
    const value = JSON.parse(localStorage.getItem(`nexa.live.setup:${key ?? 'preview'}`) || '{}');
    const text = (key: string) => typeof value[key] === 'string' ? value[key] : '';
    const selection = (input: unknown): TurnModelSelection | null => {
      if (!input || typeof input !== 'object' || !('model' in input) || typeof input.model !== 'string' || !input.model.trim()) return null;
      const record = input as Partial<TurnModelSelection>;
      return {model:input.model,reasoningEnabled:typeof record.reasoningEnabled === 'boolean' ? record.reasoningEnabled : null,reasoningEffort:typeof record.reasoningEffort === 'string' ? record.reasoningEffort : null,thinkingBudget:typeof record.thinkingBudget === 'number' && Number.isFinite(record.thinkingBudget) && record.thinkingBudget >= 0 ? Math.floor(record.thinkingBudget) : null};
    };
    return {voice:text('voice'),connectionId:text('connectionId'),summaryId:text('summaryId'),purpose:text('purpose'),model:value.voiceConversation ? '' : text('model'),protocol:!value.voiceConversation && isLiveProtocol(value.protocol) ? value.protocol : '',observerModel:selection(value.observerModel),summaryModel:selection(value.summaryModel),microphone: typeof value.microphone === 'boolean' ? value.microphone : true, interval: Number.isFinite(value.interval) ? Math.min(30,Math.max(1,value.interval)) : 2};
  } catch { return {}; }
}

export function LiveWorkspace({ transport, onSendToChat, background = false, onReturn }: {
  transport: LiveTransport; onSendToChat: (text: string) => void; background?: boolean; onReturn?: () => void;
}) {
  const { t } = useTranslation();
  const live = useLiveSession(transport);
  const [saved] = useState(() => savedSetup(transport.preferenceKey));
  const [connections, setConnections] = useState<LiveConnection[]>([]);
  const [connectionId, setConnectionId] = useState(saved.connectionId || '');
  const [summaryId, setSummaryId] = useState(saved.summaryId || '');
  const [observerModel, setObserverModel] = useState<TurnModelSelection | null>(saved.observerModel ?? null);
  const [summaryModel, setSummaryModel] = useState<TurnModelSelection | null>(saved.summaryModel ?? null);
  const [protocol, setProtocol] = useState<LiveProtocol | ''>(saved.protocol || '');
  const [model, setModel] = useState(saved.model || '');
  const [voiceSelection, setVoiceSelection] = useState<DuplexSelection | null>(() => saved.connectionId && saved.protocol && saved.model && saved.voice
    ? { connectionId: saved.connectionId, protocol: saved.protocol, model: saved.model, voice: saved.voice } : null);
  useEffect(() => {
    let current = true;
    void readDuplexPreference(transport).then(choice => {
      if (current) setVoiceSelection(existing => existing ?? choice);
    }).catch(() => {});
    return () => { current = false; };
  }, [transport]);
  const [microphone, setMicrophone] = useState(saved.microphone ?? true);
  const [source, setSource] = useState<LiveVideoSource>('none');
  const [purpose, setPurpose] = useState(saved.purpose || '');
  const [interval, setInterval] = useState(saved.interval || 2);
  const [boundChat, setBoundChat] = useState('');
  const [chatChoices, setChatChoices] = useState<{ id:string; title:string }[]>([]);
  const [summary, setSummary] = useState('');
  const [summarizing, setSummarizing] = useState(false);
  const [history, setHistory] = useState<LiveRecordRef[]>([]);
  const [pageStarts, setPageStarts] = useState<HistoryCursor[]>([]);
  const [nextStart, setNextStart] = useState<HistoryCursor | null>(null);
  const [paging, setPaging] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const recordRequest = useRef(0);
  const historyRequest = useRef(0);
  const showHistoryPage = useCallback((records: LiveRecordRef[], starts: HistoryCursor[]) => {
    setHistory(records);
    setPageStarts(starts);
    const last = records[records.length - 1];
    setNextStart(records.length === 50 && last ? [last.startedAt, last.id] : null);
    setConfirmDelete(null);
  }, []);
  const [loading, setLoading] = useState(true);
  const [loadRevision, setLoadRevision] = useState(0);
  const preview = useRef<HTMLVideoElement>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; recordRequest.current++; historyRequest.current++; };
  }, []);
  const selected = connections.find(item => item.id === connectionId);
  const summaryConnection = connections.find(item => item.id === summaryId);
  const clientTasks = Boolean(transport.startBoundTask);
  const modes = selected ? workspaceProtocols(selected, clientTasks) : [];
  const voiceService = protocol === 'qwenAudioLive';
  const audioOnly = voiceService || Boolean(protocol && selected?.audioOnlyModels?.includes(model.trim()));
  const audioAvailable = !!protocol || transport.incrementalMicrophone !== false;
  const taskHandler = protocol && selected ? sessionDelegationHandler(selected, protocol, model.trim()) : undefined;
  const clientHandlesTasks = clientTasks && taskHandler === 'client';
  const canBind = Boolean(protocol && selected && transport.recentChats && (selected.toolModels?.includes(model.trim())
    || taskHandler === 'host' || clientHandlesTasks));
  const voiceChat = canBind && boundChat && chatChoices.some(chat => chat.id === boundChat) ? boundChat : undefined;
  const voiceChoices = protocol && selected?.duplexVoices?.[protocol]?.[model.trim()];
  const voice = voiceSelection?.connectionId === connectionId && voiceSelection.protocol === protocol && voiceSelection.model === model.trim()
    ? voiceSelection.voice ?? '' : '';
  useEffect(() => {
    if (!canBind || !transport.recentChats || background) return;
    let current = true;
    void transport.recentChats().then(items => { if (current) setChatChoices(items); })
      .catch(err => { if (current) live.setError(String(err)); });
    return () => { current = false; };
  }, [canBind, transport, background, live.setError]);
  const captureAudio = audioAvailable && (microphone || voiceService || !!voiceChat);
  const videoSource = audioOnly ? 'none' : source;
  useEffect(() => {
    if (!transport.preferenceKey) return;
    const timer = window.setTimeout(() => {
      try { localStorage.setItem(`nexa.live.setup:${transport.preferenceKey}`, JSON.stringify({connectionId,summaryId,observerModel,summaryModel,protocol,model,voice,purpose,microphone,interval})); } catch { /* Storage may be disabled. */ }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [connectionId, summaryId, observerModel, summaryModel, protocol, model, voice, purpose, microphone, interval, transport.preferenceKey]);
  useEffect(() => {
    if (!selected || live.active) return;
    if (selected.duplexOnly && !protocol) {
      const native = modes[0];
      if (native) { setProtocol(native); setModel(workspaceModel(selected, native, clientTasks)); }
    } else if (protocol && !modes.includes(protocol)) { setProtocol(''); setModel(''); }
  }, [selected, protocol, live.active]);
  useEffect(() => {
    if (background) return;
    let cancelled = false;
    const revision = ++historyRequest.current;
    setLoading(true);
    void Promise.all([transport.connections(), transport.list()]).then(([items, records]) => {
      if (cancelled) return;
      const observers = (items ?? []).filter(item => !item.duplexOnly || workspaceProtocols(item, clientTasks).length > 0);
      setConnections(observers);
      if (revision === historyRequest.current) { showHistoryPage(records ?? [], []); setPaging(false); }
      if (!items) return;
      const initial = observers.find(item => item.isDefault) || observers[0];
      setConnectionId(current => { if (observers.some(item => item.id === current)) return current; setObserverModel(null); return initial?.id || ''; });
      const summaryConnections = items.filter(item => !item.duplexOnly);
      setSummaryId(current => { if (summaryConnections.some(item => item.id === current)) return current; setSummaryModel(null); return (summaryConnections.find(item => item.isDefault) ?? summaryConnections[0])?.id || ''; });

    }).catch(error => { if (!cancelled) live.setError(String(error)); }).finally(() => { if (!cancelled) setLoading(false); });
    return () => { cancelled = true; };
  }, [transport, loadRevision, live.setError, background, showHistoryPage]);
  useEffect(() => { if (preview.current) preview.current.srcObject = live.preview; }, [live.preview, background]);
  async function loadHistoryPage(starts: HistoryCursor[], advancing = false) {
    const revision = ++historyRequest.current;
    const before = starts[starts.length - 1];
    setPaging(true);
    try {
      const records = before && transport.olderRecords ? await transport.olderRecords(before) : await transport.list();
      if (revision !== historyRequest.current) return;
      if (advancing && !records.length) setNextStart(null);
      else showHistoryPage(records, starts);
    } catch (error) { if (revision === historyRequest.current) live.setError(String(error)); }
    finally { if (revision === historyRequest.current) setPaging(false); }
  }
  async function stop() {
    await live.stop();
    if (mounted.current) await loadHistoryPage([]);
  }
  function closeRecord() {
    recordRequest.current++;
    live.setSnapshot(null);
    live.setError('');
    setSummary('');
    setSummarizing(false);
    setConfirmDelete(null);
  }
  async function openRecord(id: string) {
    const request = ++recordRequest.current;
    setConfirmDelete(null);
    live.setError('');
    try {
      const record = await transport.load(id);
      if (recordRequest.current !== request) return;
      live.setSnapshot(record.snapshot);
      setSummary(record.summary || '');
    } catch (reason) { if (recordRequest.current === request) live.setError(String(reason)); }
  }
  async function deleteRecord(id: string) {
    if (!transport.deleteRecord || deleting) return;
    recordRequest.current++;
    setDeleting(true);
    try {
      await transport.deleteRecord(id);
      if (!mounted.current) return;
      historyRequest.current++;
      setHistory(current => current.filter(item => item.id !== id));
      if (live.snapshot?.id === id) closeRecord();
      setConfirmDelete(null);
    } catch (reason) { if (mounted.current) live.setError(String(reason)); }
    finally { if (mounted.current) setDeleting(false); }
  }
  async function summarize() {
    if (!live.snapshot) return;
    const id = live.snapshot.id;
    const request = ++recordRequest.current;
    setSummarizing(true); live.setError('');
    try { const record = await transport.summarize(id, summaryId, summaryModel); if (recordRequest.current === request) setSummary(record.summary || ''); }
    catch (error) { if (recordRequest.current === request) live.setError(String(error)); }
    finally { if (recordRequest.current === request) setSummarizing(false); }
  }
  const status = live.reconnecting && live.active ? 'connecting' : live.speaking ? 'speaking' : live.snapshot?.phase ?? 'stopped';
  const evidence = summary || live.snapshot?.entries.map(entry => `[${Math.floor(entry.atMs / 1000)}s · ${entry.role}${entry.complete ? '' : ' · partial'}] ${entry.text}`).join('\n') || '';
  if (background) return live.active ? <div role="status" className="fixed bottom-5 left-1/2 z-50 flex max-w-[calc(100vw-6rem)] -translate-x-1/2 flex-wrap items-center gap-3 rounded-xl border border-accent/30 bg-surface-1 p-3 text-xs shadow-xl"><Radio size={16} className="text-accent motion-safe:animate-pulse"/><span>{t('remote.liveBackground')}</span><button className={button} onClick={onReturn}>{t('remote.liveReturn')}</button><button className={button} onClick={() => void stop()}>{t('live.stop')}</button></div> : null;
  return <div className="mx-auto flex min-w-0 w-full max-w-[1440px] flex-col gap-6 p-4 text-text-primary sm:p-7" data-testid="live-workspace">
    <header className="flex flex-wrap items-start justify-between gap-4">
      <div>
        <h1 className="text-2xl font-semibold">{t('live.title')}</h1>
        <p className="mt-2 max-w-2xl text-sm leading-relaxed text-text-secondary">{t('live.subtitle')}</p>
      </div>
      <span role="status" className="flex items-center gap-2 rounded-lg border border-border bg-surface-1 px-3 py-2 text-sm"><span className={`h-2 w-2 rounded-full ${live.active ? 'bg-success motion-safe:animate-pulse' : 'bg-text-tertiary'}`} />{t(`live.${status}` as TranslationKey)}</span>
    </header>
    {live.active && live.playbackOverrun && <p role="status" className="rounded-lg border border-border bg-surface-1 p-3 text-sm text-text-secondary">{t('live.playbackOverrun')}</p>}
    {live.error && <div role="alert" className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-danger/30 bg-danger/5 p-3 text-sm text-danger"><span>{live.error}</span>{!live.active && <button className={button} onClick={() => { live.setError(''); setLoadRevision(value => value + 1); }}>{t('common.retry')}</button>}</div>}
    {!loading && !connections.length && <p role="status" className="rounded-xl border border-border bg-surface-1 p-4 text-sm text-text-secondary">{t('live.noConnections')}</p>}
    <div className="grid items-start gap-6 xl:grid-cols-[320px_minmax(0,1fr)]">
      <section className="space-y-4 rounded-xl border border-border bg-surface-1/70 p-5" aria-label={t('live.setup')}>
        <h2 className="flex items-center gap-2 font-medium"><Activity size={17} className="text-accent" />{t('live.setup')}</h2>
        <details open={!live.active} className="space-y-4">
          <summary className="cursor-pointer text-sm text-text-secondary">{protocol ? duplexProviders[protocol].name : t('live.incremental')} · {(live.active && live.snapshot?.model) || (protocol ? model || duplexProviders[protocol].model : observerModel?.model || selected?.model) || '…'}</summary>
        <fieldset disabled={live.active || loading} className="space-y-4">
          <label className="block space-y-1.5 text-xs font-medium text-text-secondary"><span>{t('live.observer')}</span><NexaSelect className={field} value={connectionId} onChange={event => { setConnectionId(event.target.value); setObserverModel(null); setProtocol(''); setModel(''); }}><option value="" disabled>{loading ? t('live.connecting') : t('live.selectConnection')}</option>{connections.map(item => <option key={item.id} value={item.id}>{item.name} · {item.model}</option>)}</NexaSelect></label>
          {!protocol && transport.models && <ConnectionModelPicker connectionId={connectionId} externalAgent={selected?.externalAgent} defaultModel={selected?.model || ''} value={observerModel} onChange={setObserverModel} load={transport.models} label={t('live.observationModel')} disabled={live.active || loading} />}
          <label className="block space-y-1.5 text-xs font-medium text-text-secondary"><span>{t('live.mode')}</span><NexaSelect className={field} value={protocol} onChange={event => { const value = event.target.value as LiveProtocol | ''; setProtocol(value); setModel(selected && value ? workspaceModel(selected, value, clientTasks) : ''); }}>{!selected?.duplexOnly && <option value="">{t('live.incremental')}</option>}{modes.map(value => <option key={value} value={value}>{duplexProviders[value].name}</option>)}</NexaSelect></label>
          <p className="text-xs leading-relaxed text-text-tertiary">{protocol ? t('live.nativeHint') : t('live.incrementalHint')}</p>
          {protocol && <label className="block space-y-1.5 text-xs font-medium text-text-secondary"><span>{t('live.model')}</span>{voiceService && selected
            ? <NexaSelect className={field} value={model} onChange={e => setModel(e.target.value)}>{duplexModels(selected, protocol).map(id => <option key={id} value={id}>{id}</option>)}</NexaSelect>
            : <input className={field} value={model} placeholder={duplexProviders[protocol].model} maxLength={160} onChange={event => setModel(event.target.value)} />}</label>}
          {(voiceService || voiceChat) && voiceChoices && protocol && <DuplexVoicePicker key={JSON.stringify([connectionId, protocol, model])} className={field}
            choices={voiceChoices} value={voice} onChange={value => setVoiceSelection({ connectionId, protocol, model: model.trim(), voice: value })}/>}
          {canBind && !!chatChoices.length && <label className="block space-y-1.5 text-xs font-medium text-text-secondary">
            <span>{t('live.voiceConversation')}</span><NexaSelect className={field} value={boundChat} onChange={e => setBoundChat(e.target.value)}>
              <option value="">{t(voiceService ? 'live.standaloneVoice' : 'live.observation')}</option>{chatChoices.map(chat => <option key={chat.id} value={chat.id}>{chat.title || t('chat.newChat')}</option>)}
            </NexaSelect></label>}
          <div className="grid grid-cols-2 gap-3">
            <label className="flex items-center gap-2 rounded-lg border border-border px-3 py-2.5 text-sm"><input type="checkbox" disabled={!audioAvailable || voiceService || !!voiceChat} checked={captureAudio} onChange={event => setMicrophone(event.target.checked)} /><Mic size={15} />{t('live.microphone')}</label>
            <LiveVideoSourcePicker disabled={audioOnly} nativeScreenCapture={transport.nativeScreenCapture} value={videoSource} onChange={setSource}/>
          </div>
          <label className="block space-y-1.5 text-xs font-medium text-text-secondary"><span>{t('live.purpose')}</span><textarea className={`${field} resize-y`} rows={3} maxLength={4000} value={purpose} placeholder={t('live.purposeHint')} onChange={event => setPurpose(event.target.value)} /></label>
          <label className="flex items-center justify-between gap-3 text-xs font-medium text-text-secondary"><span>{t('live.interval')}</span><input aria-label={t('live.interval')} className={`${field} !w-20`} type="number" min={1} max={30} value={interval} onChange={event => setInterval(Math.min(30, Math.max(1, Number(event.target.value) || 1)))} /></label>
        </fieldset>
        </details>
        {live.active ? <button className={`${button} w-full border-danger/40 text-danger`} onClick={() => void stop()}><CircleStop size={17} />{t('live.stop')}</button> : <button className={`${button} w-full !border-accent !bg-accent text-white`} disabled={deleting || summarizing || !connectionId || loading || (!captureAudio && videoSource === 'none') || (audioOnly && !voiceChat && !voiceService) || (protocol === 'qwenRealtime' && !captureAudio)} onClick={() => { closeRecord(); void live.start({ connectionId, modelSelection: protocol ? null : observerModel, protocol: protocol || null, nativeModel: model || null, nativeEndpoint: null, ...((voiceService || voiceChat) && voiceChoices && voice.trim() && { voice: voice.trim() }), ...(voiceService ? { voiceConversation:true, chatTools:false } : {}), ...(voiceChat ? { conversationId:voiceChat, voiceConversation:true, chatTools:true } : {}), microphone: captureAudio, images: videoSource !== 'none', purpose, intervalSeconds: interval }, videoSource, Boolean(voiceChat && clientHandlesTasks)); }}><Radio size={17} />{t('live.start')}</button>}
        <p className="text-xs leading-relaxed text-text-tertiary">{t('live.privacy')}</p>
      </section>
      <div className="min-w-0 space-y-5">
        {live.previewImage && <div className="overflow-hidden rounded-xl border border-border bg-black"><img src={live.previewImage} alt={t('live.preview')} className="max-h-72 w-full object-contain" /></div>}
        {live.preview && <div className="overflow-hidden rounded-xl border border-border bg-black"><video ref={preview} autoPlay muted playsInline aria-label={t('live.preview')} className="max-h-72 w-full object-contain" /></div>}
        {live.snapshot && !live.active && <header className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="min-w-0 break-words text-sm font-medium">{live.snapshot.model} · {new Date(live.snapshot.startedAt).toLocaleString()}</h2>
          <button type="button" className={button} onClick={closeRecord}><X size={16}/>{t('common.close')}</button>
        </header>}
        <LiveRecordPanels snapshot={live.snapshot} summary={summary} summarizing={summarizing} controls={<>
<div className="flex flex-wrap items-end gap-3"><label className="min-w-40 flex-1 space-y-1.5 text-xs font-medium text-text-secondary"><span>{t('live.summaryModel')}</span><NexaSelect className={field} value={summaryId} disabled={summarizing} onChange={event => { setSummaryId(event.target.value); setSummaryModel(null); }}>{connections.filter(item => !item.duplexOnly).map(item => <option key={item.id} value={item.id}>{item.name} · {item.model}</option>)}</NexaSelect></label><button className={button} disabled={live.active || !live.snapshot?.entries.length || !summaryId || summarizing} onClick={() => void summarize()}>{summarizing && <Loader2 size={15} className="animate-spin" />}{t('live.summarize')}</button><button className={button} disabled={live.active || !evidence || summarizing} onClick={() => onSendToChat(`${t('live.handoff')}\n\n${evidence}`)}><MessageCircle size={15} />{t('live.sendToChat')}</button></div>
          {transport.models && <ConnectionModelPicker connectionId={summaryId} externalAgent={summaryConnection?.externalAgent} defaultModel={summaryConnection?.model || ''} value={summaryModel} onChange={setSummaryModel} load={transport.models} label={t('live.summaryModelChoice')} disabled={summarizing} />}
        </>} />
        <section className="space-y-2" aria-label={t('live.history')}>
          <h2 className="text-sm font-medium text-text-secondary">{t('live.history')}</h2>
          {history.length ? <div className="grid gap-2 sm:grid-cols-2">{history.map(record => {
            const label = `${record.model} · ${new Date(record.startedAt).toLocaleString()}`;
            return <div key={record.id} className="flex flex-wrap items-center gap-1 rounded-lg border border-border p-1">
              <button type="button" className={`${button} min-w-0 flex-1 !justify-start !border-0 text-left`} disabled={live.active || summarizing || deleting}
                aria-pressed={live.snapshot?.id === record.id} onClick={() => void openRecord(record.id)}>
                <FileText size={16} className="shrink-0 text-text-tertiary"/><span className="min-w-0"><span className="block truncate">{record.model}</span><time className="block text-xs font-normal text-text-tertiary">{new Date(record.startedAt).toLocaleString()}</time></span>
              </button>
              {transport.deleteRecord && (confirmDelete === record.id ? <>
                <button type="button" className={button} disabled={deleting} onClick={() => setConfirmDelete(null)}>{t('common.cancel')}</button>
                <button type="button" className={`${button} text-danger`} disabled={deleting || live.active || summarizing || paging} onClick={() => void deleteRecord(record.id)}>{t('common.delete')}</button>
              </> : <button type="button" className={`${button} !border-0`} aria-label={`${t('common.delete')} · ${label}`}
                disabled={live.active || summarizing || deleting || paging} onClick={() => setConfirmDelete(record.id)}><Trash2 size={16}/></button>)}
            </div>;
          })}</div> : <p className="text-xs text-text-tertiary">{t('live.noHistory')}</p>}
          {transport.olderRecords && (pageStarts.length > 0 || nextStart) && <nav aria-label={t('live.history')} className="flex flex-wrap gap-2">
            <button type="button" className={button} disabled={paging || deleting || !pageStarts.length}
              onClick={() => void loadHistoryPage(pageStarts.slice(0, -1))}>{t('search.previous')}</button>
            <button type="button" className={button} disabled={paging || deleting || !nextStart}
              onClick={() => { if (nextStart) void loadHistoryPage([...pageStarts, nextStart], true); }}>{t('search.next')}</button>
          </nav>}
        </section>
      </div>
    </div>
  </div>;
}
