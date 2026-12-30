import { MeetingSkills, meetingSkillInstructions } from './MeetingSkills';
import { createPortal } from 'react-dom';
import { meetingLines, stamp, type MeetingEditor } from './MeetingTranscript';
import { deleteMeetingAudio, listMeetingAudio, meetingAudioChanged } from './meetingAudio';
import { MeetingAudioLibrary } from './meetingAudioLibrary';
import type { MeetingSettings, MeetingSkill, MeetingAsrSelection, MeetingAsrChoice } from './liveTransport';
import { MeetingSpeechPicker } from './MeetingSpeechPicker';
import { locales, type Locale } from '../../i18n/types';
import { NexaSelect } from '../../components/ui/overlay';
import { TabButton, TabStrip } from '../../components/ui/TabStrip';
import { useCallback, useEffect, useId, useImperativeHandle, useMemo, useRef, useState, type Ref } from 'react';
import { Activity, CircleStop, FileText, MicOff, Users, Loader2, MessageCircle, Mic, Radio, Trash2, X } from 'lucide-react';
import { useTranslation, type TranslationKey } from '../../i18n';
import type { LiveConnection, LiveProtocol, LiveRecordRef, LiveTransport } from './liveTransport';
import type { LiveVideoSource } from './useLiveSession';
import { useMeetingWorkspace } from './useMeetingWorkspace';
import { LiveRecordPanels } from './LiveRecordPanels';
import { DuplexVoicePicker } from './DuplexVoicePicker';
import { duplexModels, duplexProviders, liveModelInfo, isLiveProtocol, readDuplexPreference, routerAcceptsText, sessionDelegationHandler, supportsDuplex, supportsLiveFrames, supportsLiveText, supportsLiveTools, type DuplexSelection } from './duplexPreference';
import { ConnectionModelPicker } from '../models/ConnectionModelPicker';
import type { TurnModelSelection } from '../models/modelChoices';
import { LiveVideoSourcePicker } from './LiveVideoSourcePicker';
import { LiveTextInput } from './LiveTextInput';
import { VoiceToolsSwitch } from './VoiceToolsSwitch';

const field = 'w-full rounded-lg border border-border bg-surface-1 px-3 py-2 text-sm text-text-primary outline-none focus:ring-2 focus:ring-accent/50 disabled:opacity-50';
const button = 'inline-flex items-center justify-center gap-2 rounded-lg border border-border px-3 py-2 text-sm font-medium transition-colors hover:bg-surface-2 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent disabled:opacity-40 disabled:pointer-events-none';

interface LiveSetup { asr?: MeetingAsrSelection; skill?: MeetingSkill; language?: Locale; voice?: string; connectionId?: string; summaryId?: string; purpose?: string; microphone?: boolean; interval?: number; protocol?: LiveProtocol | ''; model?: string; observerModel?: TurnModelSelection | null; summaryModel?: TurnModelSelection | null }
type HistoryCursor = [startedAt: string, id: string];
function workspaceProtocols(connection: LiveConnection, clientTasks: boolean) {
  return connection.nativeProtocols.filter(value => isLiveProtocol(value) && workspaceModel(connection, value, clientTasks) !== '');
}
function workspaceModel(connection: LiveConnection, protocol: LiveProtocol, clientTasks: boolean) {
  const models = duplexModels(connection, protocol);
  if (protocol === 'openRouterRealtime') return supportsDuplex(connection,protocol) ? models[0] ?? '' : '';
  return models.find(model => duplexProviders[protocol].standaloneVoice || !connection.audioOnlyModels?.includes(model)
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
      const effort = typeof record.reasoningEffort === 'string' ? record.reasoningEffort : null;
      return {
        model: input.model,
        reasoningEnabled: typeof record.reasoningEnabled === 'boolean' ? record.reasoningEnabled : null,
        reasoningEffort: input.model === 'gpt-6.3-astra' && effort === 'persistent' ? null : effort,
        thinkingBudget: typeof record.thinkingBudget === 'number' && Number.isFinite(record.thinkingBudget) && record.thinkingBudget >= 0 ? Math.floor(record.thinkingBudget) : null,
      };
    };
    return {asr:value.asr,skill:['minutes','translate','actions','questions'].includes(value.skill) ? value.skill : undefined,
      language:locales.includes(value.language) ? value.language : undefined, voice:text('voice'),connectionId:text('connectionId'),summaryId:text('summaryId'),purpose:text('purpose'),model:value.voiceConversation ? '' : text('model'),protocol:!value.voiceConversation && isLiveProtocol(value.protocol) ? value.protocol : '',observerModel:selection(value.observerModel),summaryModel:selection(value.summaryModel),microphone: typeof value.microphone === 'boolean' ? value.microphone : true, interval: Number.isFinite(value.interval) ? Math.min(30,Math.max(1,value.interval)) : 2};
  } catch { return {}; }
}

export function LiveWorkspace({ transport, onSendToChat, background = false, onReturn, captureRef, initialObservation }: {
  initialObservation?: boolean;
  captureRef?: Ref<{active: boolean; canLeave?: boolean; native?: boolean; stop: () => Promise<void>}>;
  transport: LiveTransport; onSendToChat: (text: string) => void; background?: boolean; onReturn?: () => void;
}) {
  const { t, locale } = useTranslation();
  const live = useMeetingWorkspace(transport);
  const phone = transport.phoneMeetings;
  const [saved] = useState(() => savedSetup(transport.preferenceKey));
  const [skill, setSkill] = useState<MeetingSkill | undefined>(transport.editMeeting && !initialObservation ? saved.skill ?? (phone ? 'minutes' : undefined) : undefined);
  const [language, setLanguage] = useState<Locale>(saved.language ?? locale);
  const [keepAudio, setKeepAudio] = useState(false);
  const [expandCapture, setExpandCapture] = useState(false);
  const [editing, setEditing] = useState(false);
  const [previous, setPrevious] = useState<{id:string; settings:MeetingSettings}>();
  const [seek, setSeek] = useState<{id:string; atMs:number; token:number; preview:boolean}>();
  const [hasAudio, setHasAudio] = useState(false);
  const [inspectingHistory, setInspectingHistory] = useState(false);
  const scope = transport.preferenceKey ?? 'preview';
  const viewedId = live.snapshot?.id;
  const meeting = live.snapshot?.meeting;
  useEffect(() => {
    if (!live.capture) return;
    if (meeting) { setSkill(meeting.skill); setLanguage(meeting.language); }
    else if (live.localOnly) setSkill(current => current ?? 'minutes');
  }, [live.capture?.id, meeting?.skill, meeting?.language, live.localOnly]);
  useEffect(() => {
    setHasAudio(false);
    if (!viewedId || live.active || !meeting) return;
    let cancelled = false;
    const load = () => { void listMeetingAudio(scope, phone?.recordings).then(rows => {
      if (!cancelled) setHasAudio(rows.some(r => r.sessionId === viewedId));
    }).catch(() => {}); };
    load();
    meetingAudioChanged.addEventListener('change', load);
    return () => { cancelled = true; meetingAudioChanged.removeEventListener('change', load); };
  }, [scope, viewedId, live.active, !!meeting, phone]);
  const [connections, setConnections] = useState<LiveConnection[]>([]);
  const [choices, setChoices] = useState<MeetingAsrChoice[]>();
  const [asr, setAsr] = useState<MeetingAsrSelection | undefined>(saved.asr);
  const speech = choices?.find(c => asr ? c.selection.connectionId === asr.connectionId &&
    c.selection.presetId === asr.presetId && c.selection.model === asr.model : c.isDefault);
  const [connectionId, setConnectionId] = useState(saved.connectionId || '');
  const [summaryId, setSummaryId] = useState(saved.summaryId || '');
  const [observerModel, setObserverModel] = useState<TurnModelSelection | null>(saved.observerModel ?? null);
  const [summaryModel, setSummaryModel] = useState<TurnModelSelection | null>(saved.summaryModel ?? null);
  const [protocol, setProtocol] = useState<LiveProtocol | ''>(saved.protocol || '');
  const [model, setModel] = useState(saved.model || '');
  const liveModelList = useId();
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
  const [screenInterval, setScreenInterval] = useState<number>();
  const [boundChat, setBoundChat] = useState('');
  const [routerTools, setRouterTools] = useState<{ account:LiveConnection; model:string; chat:string }>();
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
  const routedVoice = protocol === 'openRouterRealtime';
  const modelSuggestions = routedVoice && selected ? duplexModels(selected,protocol) : protocol ? selected?.duplexModels?.[protocol] : undefined;
  const missingRoutedModel = routedVoice && !modelSuggestions?.includes(model);
  const modelPlaceholder = protocol && selected ? workspaceModel(selected, protocol, clientTasks) : '';
  const workspaceOnly = protocol ? duplexProviders[protocol].workspaceDefaultModel : undefined;
  const needsWorkspace = !!workspaceOnly && model.trim() === workspaceOnly && !modelSuggestions?.includes(workspaceOnly);
  const translator = protocol ? duplexProviders[protocol].translator ?? '' : '';
  const translating = !!translator && (protocol === 'geminiLive' ? model.trim().replace(/^models\//, '') : model.trim()) === translator;
  const voiceService = !!protocol && (routedVoice || duplexProviders[protocol].standaloneVoice ||
    liveModelInfo(protocol,model)?.capabilities.wire==='geminiInteractions');
  const audioOnly = translating || Boolean(protocol && (duplexProviders[protocol].standaloneVoice ||
    (selected && !supportsLiveFrames(selected,protocol,model.trim()))));
  const incremental = transport.incrementalMicrophone !== false || Boolean(skill && (live.speech || choices?.length));
  const audioAvailable = !!protocol || incremental;
  const taskHandler = protocol && selected ? sessionDelegationHandler(selected, protocol, model.trim()) : undefined;
  const clientHandlesTasks = clientTasks && taskHandler === 'client';
  const canBind = Boolean(protocol && selected && transport.recentChats && (supportsLiveTools(selected,protocol,model.trim())
    || taskHandler === 'host' || clientHandlesTasks));
  const routerEnabled = routedVoice && canBind && routerTools?.account === selected && routerTools?.model === model;
  const chosenChat = routedVoice ? (routerEnabled ? routerTools?.chat : '') : boundChat;
  const voiceChat = !skill && canBind && chosenChat && chatChoices.some(chat => chat.id === chosenChat) ? chosenChat : undefined;
  useEffect(() => { setRouterTools(undefined); }, [protocol, selected, model, skill, background, canBind]);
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
  const phoneScreen = !!transport.startPhoneScreen && !skill && !audioOnly && !voiceChat && !voiceService && protocol !== 'qwenRealtime';
  const videoSource = audioOnly || (phone && skill && !protocol) || (source === 'phone-screen' && !phoneScreen) ? 'none' : source;
  const projection = videoSource === 'phone-screen';
  const captureAudio = !projection && audioAvailable && (!!skill || microphone || voiceService || !!voiceChat);
  const fastScreen = !skill && selected?.computerUseMode === 'fast' && videoSource !== 'none' && videoSource !== 'camera';
  const sampleSeconds = fastScreen ? screenInterval ?? 1 : interval;
  // A previously visited meeting workspace stays mounted. Opening the screen
  // entry should show the observer without replacing any active recording.
  useEffect(() => {
    if (initialObservation && !background && !live.active) setSkill(undefined);
  }, [initialObservation, background]);
  useEffect(() => {
    const refresh = () => setLoadRevision(value => value + 1);
    window.addEventListener('nexa:computer-use-changed', refresh);
    return () => window.removeEventListener('nexa:computer-use-changed', refresh);
  }, []);
  const wasActive = useRef(false);
  const needsSpeech = !!skill && !background && !live.active && !meeting;
  useEffect(() => {
    if (!needsSpeech || !transport.speechChoices) return;
    let current = true;
    void transport.speechChoices().then(items => {
      if (current && Array.isArray(items)) setChoices(items);
    }).catch(error => { if (current) live.setError(String(error)); });
    return () => { current = false; };
  }, [needsSpeech, loadRevision, transport, live.setError]);
  useEffect(() => {
    if (audioOnly || (source === 'phone-screen' && !phoneScreen) || ((skill || projection) && wasActive.current && !live.active)) setSource('none');
    wasActive.current = live.active;
  }, [live.active, audioOnly, skill, source, phoneScreen, projection]);
  useEffect(() => {
    if (!transport.preferenceKey) return;
    const timer = window.setTimeout(() => {
      try { localStorage.setItem(`nexa.live.setup:${transport.preferenceKey}`, JSON.stringify({skill,language,asr,connectionId,summaryId,observerModel,summaryModel,protocol,model,voice,purpose,microphone,interval})); } catch { /* Storage may be disabled. */ }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [skill, language, asr, connectionId, summaryId, observerModel, summaryModel, protocol, model, voice, purpose, microphone, interval, transport.preferenceKey]);
  useEffect(() => {
    if (!selected || live.active || (phone && live.speech === undefined)) return;
    if (!protocol && (selected.duplexOnly || (skill && !incremental))) {
      const native = skill ? modes.find(mode => !duplexProviders[mode].standaloneVoice) : modes[0];
      if (native) { setProtocol(native); setModel(workspaceModel(selected, native, clientTasks)); }
    } else if (protocol && !modes.includes(protocol)) { setProtocol(''); setModel(''); }
  }, [selected, protocol, live.active, skill, phone, live.speech, incremental]);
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
  function chooseSkill(next: MeetingSkill | undefined, lang: Locale) {
    if (Boolean(skill) !== Boolean(next)) setSource('none');
    setSkill(next); setLanguage(lang);
    if (translating && protocol && next !== 'translate') setModel(selected ? workspaceModel(selected, protocol, clientTasks) : '');
    if (next) {
      setBoundChat('');
      if (transport.incrementalMicrophone === false && !live.speech && !protocol) {
        const native = modes.find(m => !duplexProviders[m].standaloneVoice);
        if (native && selected) { setProtocol(native); setModel(workspaceModel(selected, native, clientTasks)); }
      }
    } else setKeepAudio(false);
  }
  const { setError, setSnapshot, active } = live;
  const saveMeeting = useCallback(async (next: MeetingSettings, undo = false) => {
    if (!viewedId || !meeting || !transport.editMeeting || editing || summarizing) return false;
    const id = viewedId;
    const request = ++recordRequest.current;
    setEditing(true); setError('');
    try {
      const updated = await transport.editMeeting(id, next);
      if (recordRequest.current !== request) return false;
      setPrevious(undo ? undefined : {id,settings:meeting});
      setSnapshot(current => current?.id === id && (current.meeting?.notes.revision ?? 0) <= updated.notes.revision
        ? {...current, meeting:updated} : current);
      setSummary('');
      return true;
    } catch (reason) {
      if (recordRequest.current === request) setError(String(reason));
      return false;
    } finally { if (mounted.current) setEditing(false); }
  }, [viewedId, meeting, transport, editing, summarizing, setError, setSnapshot]);
  const canSeek = active ? live.muted && live.audioState.enabled : hasAudio;
  const editor = useMemo<MeetingEditor | undefined>(() => meeting && transport.editMeeting ? {
    notes: meeting.notes, busy: editing || summarizing || deleting,
    update: notes => saveMeeting({...meeting, notes}),
    undo: previous && previous.id === viewedId && previous.settings.notes.revision + 1 === meeting.notes.revision
      ? () => { void saveMeeting({...previous.settings, notes:{...previous.settings.notes, revision:meeting.notes.revision}}, true); } : undefined,
    seek: viewedId && canSeek
      ? atMs => setSeek(old => ({id:viewedId, atMs, token:(old?.token ?? 0) + 1, preview:active})) : undefined,
  } : undefined, [meeting, transport.editMeeting, editing, summarizing, deleting, previous, viewedId, saveMeeting, canSeek, active]);
  async function stop() {
    setExpandCapture(false);
    const offline = live.localOnly;
    await live.stop();
    if (!offline && !live.capture && mounted.current) await loadHistoryPage([]);
  }
  useImperativeHandle(captureRef, () => ({active: live.active, stop,
    native:!!live.capture || (projection && live.active), canLeave: !!live.capture && !live.capture.foregroundOnly && !live.busy}));
  const lastCapture = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (lastCapture.current && !live.capture && !live.localOnly) setLoadRevision(rev => rev + 1);
    lastCapture.current = live.capture?.id;
  }, [live.capture?.id, live.localOnly]);
  function closeRecord() {
    recordRequest.current++;
    setPrevious(undefined); setSeek(undefined);
    setKeepAudio(false);
    setInspectingHistory(false);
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
      setPrevious(undefined); setSeek(undefined);
      setSource('none');
      setKeepAudio(false);
      setInspectingHistory(true);
      live.setSnapshot(record.snapshot);
      live.setError(record.snapshot.error || '');
      setSummary(record.summary || '');
    } catch (reason) { if (recordRequest.current === request) live.setError(String(reason)); }
  }
  async function deleteRecord(id: string) {
    if (!transport.deleteRecord || deleting) return;
    recordRequest.current++;
    setDeleting(true);
    try {
      await transport.deleteRecord(id);
      let cleanupFailed = false;
      try { await deleteMeetingAudio(scope,id,phone?.recordings); } catch { cleanupFailed = true; }
      if (!mounted.current) return;
      historyRequest.current++;
      setHistory(current => current.filter(item => item.id !== id));
      if (live.snapshot?.id === id) closeRecord();
      if (cleanupFailed) live.setError(t('live.audioDeleteFailed'));
      setConfirmDelete(null);
    } catch (reason) { if (mounted.current) live.setError(String(reason)); }
    finally { if (mounted.current) setDeleting(false); }
  }
  async function summarize() {
    if (!live.snapshot) return;
    const id = live.snapshot.id;
    const request = ++recordRequest.current;
    setSummarizing(true); live.setError('');
    try {
      const record = await transport.summarize(id, summaryId, summaryModel);
      if (recordRequest.current !== request || record.snapshot.id !== id) return;
      if (record.snapshot.meeting) live.setSnapshot(record.snapshot);
      setSummary(record.summary || '');
    }
    catch (error) { if (recordRequest.current === request) live.setError(String(error)); }
    finally { if (recordRequest.current === request) setSummarizing(false); }
  }
  const status = live.closing ? 'finalizing' : live.muted ? 'micMuted' : live.localOnly ? 'offlineRecording' : (live.busy && !live.snapshot) || (live.reconnecting && live.active) ? 'connecting' : live.speaking ? 'speaking' : live.snapshot?.phase ?? 'stopped';
  const hasEvidence = !!live.snapshot?.entries.length || !!live.snapshot?.meetingResult?.text;
  function sendToChat() {
    const lines: string[] = [];
    if (!summary && live.snapshot) {
      const result = live.snapshot.meetingResult;
      if (result) lines.push(`[${stamp(result.atMs)} · ${t('live.liveResults')}] ${result.text}`);
      const speech: typeof live.snapshot.entries = [];
      const flush = () => {
        if (meeting && speech.length) lines.push(...meetingLines(speech, meeting.notes, t('live.speaker'), t('live.partial')));
        speech.length = 0;
      };
      for (const entry of live.snapshot.entries) {
        if (!entry.text.trim() && !meeting?.notes.edits[entry.id]?.text) continue;
        if (meeting && entry.role === 'user') { speech.push(entry); continue; }
        flush();
        lines.push('[' + stamp(entry.atMs) + ' · ' + entry.role + (entry.complete ? '' : ' · ' + t('live.partial')) + '] ' + entry.text);
      }
      flush();
    }
    const evidence = summary || lines.join('\n');
    const handoff = meeting ? meetingSkillInstructions(t,meeting.skill,meeting.language) : t('live.handoff');
    if (evidence) onSendToChat(`${handoff}\n\n${evidence}`);
  }
  const meetingUnavailable = !!skill && (!captureAudio || (!protocol && choices !== undefined && !speech) || voiceService || (audioOnly && !translating) || (translating && skill !== 'translate'));
  const offlineSetup = skill && !live.active && !loading && !connections.length;
  if (background) {
    if (!live.active) return null;
    // Keep the recorder mounted in its original host. Only the controls move
    // into the layout above the chat header, task capsule and input.
    const slot = document.getElementById('workspace-capture-controls');
    const controls = <div role="status" className="flex min-w-0 items-center gap-1 py-1 text-xs">
      <Radio size={15} className="shrink-0 text-accent motion-safe:animate-pulse"/>
      <span className="truncate">{t(live.localOnly ? 'live.offlineRecording' : skill ? 'live.meetingBackground' : 'remote.liveBackground')}</span>
      <button className="min-h-9 rounded-lg px-2 font-medium text-accent hover:bg-accent/10" onClick={onReturn}>{t('remote.liveReturn')}</button>
      <button className="grid size-9 shrink-0 place-items-center rounded-lg text-danger hover:bg-danger/10" aria-label={t('live.stop')} title={t('live.stop')}
        disabled={live.closing} onClick={() => void stop()}><CircleStop size={18}/></button>
    </div>;
    return slot ? createPortal(controls, slot) : controls;
  }
  return <div className="mx-auto flex min-w-0 w-full max-w-[1440px] flex-col gap-4 px-3 py-4 text-text-primary sm:gap-6 sm:p-6" data-testid="live-workspace">
    <header className="flex flex-wrap items-center justify-between gap-2" data-capturing={live.active}>
      <div>
        <h1 className="text-lg font-semibold sm:text-2xl">{t(meeting || skill ? 'live.meeting' : 'live.title')}</h1>
        {!meeting && !skill && <p className="mt-2 hidden max-w-2xl text-sm leading-relaxed text-text-secondary sm:block">{t('live.subtitle')}</p>}
      </div>
      <span role="status" className="flex items-center gap-2 rounded-lg border border-border bg-surface-1 px-3 py-2 text-sm"><span className={`h-2 w-2 rounded-full ${live.active ? 'bg-success motion-safe:animate-pulse' : 'bg-text-tertiary'}`} />{t(`live.${status}` as TranslationKey)}</span>
    </header>
    {transport.editMeeting && !live.active && !meeting && <TabStrip indicator="inset-0 rounded-lg bg-accent/10" className="flex w-fit max-w-full gap-1 self-start rounded-xl border border-border bg-surface-1 p-1" role="group" aria-label={t('live.title')}>
      {([false,true] as const).map(enabled => <TabButton key={String(enabled)} selected={!!skill === enabled}
        className={'flex min-h-10 items-center justify-center gap-2 rounded-lg px-3 text-sm font-medium ' + (!!skill === enabled ? 'text-accent' : 'text-text-secondary hover:bg-surface-2')}
        onClick={() => chooseSkill(enabled ? skill ?? 'minutes' : undefined, language)}>
        {enabled ? <Users size={16}/> : <Activity size={16}/>}{t(enabled ? 'live.meeting' : 'live.observation')}
      </TabButton>)}
    </TabStrip>}
    {live.active && skill && <div className="sticky top-0 z-10 flex flex-wrap items-center gap-2 rounded-xl border border-border bg-surface-0 p-2 shadow-sm">
      <span className="mr-auto inline-flex items-center gap-2 px-2 text-sm font-medium tabular-nums">
        {live.closing ? <Loader2 size={16} className="motion-safe:animate-spin"/> : <Radio size={16} className={live.muted ? 'text-text-tertiary' : 'text-accent'}/>}
        {stamp(Math.max(live.snapshot?.metrics.audioMs ?? 0, live.audioState.seconds * 1000))}
      </span>
      <button type="button" aria-label={t(live.muted ? 'live.unmuteMic' : 'live.muteMic')} className={button + ' min-h-11'} disabled={live.starting || live.closing || (live.busy && !live.audioState.enabled)} onClick={() => live.setMicrophoneMuted(!live.muted)}>
        {live.muted ? <Mic size={16}/> : <MicOff size={16}/>}<span className="hidden sm:inline">{t(live.muted ? 'live.unmuteMic' : 'live.muteMic')}</span>
      </button>
      <button type="button" className={button + ' min-h-11 border-danger/40 text-danger'} disabled={live.closing} onClick={() => void stop()}><CircleStop size={16}/>{t(live.closing ? 'live.finalizing' : 'live.stop')}</button>
    </div>}
    {phone && skill && (!live.snapshot || live.active) && <aside data-testid="phone-capture" className="space-y-1.5 rounded-xl border border-border bg-surface-1 px-3 py-2.5 text-xs leading-relaxed text-text-secondary">
      <div className="flex items-start gap-2"><Radio size={16} className="mt-0.5 shrink-0 text-accent"/>
        <div>{t(live.capture?.foregroundOnly || videoSource !== 'none' ? 'live.phoneForeground' : 'live.phoneBackground')}</div>
      </div>
      {!live.active && !live.speech && !choices?.length && <p>{t('live.phoneSetup')}</p>}
      {live.capture && live.snapshot?.mode === 'incremental' && !live.error && (live.capture.disconnected || live.capture.bufferedMs >= 1500) && <p role="status">{t('live.phoneQueue')} · {stamp(live.capture.bufferedMs)}</p>}
      {!!live.capture?.droppedMs && <p role="alert" className="text-danger">{t('live.audioCaptionGaps')} · {stamp(live.capture.droppedMs)}</p>}
    </aside>}
    <LiveTextInput key={live.snapshot?.id} active={live.active && !meeting && supportsLiveText(live.snapshot)}
      enabled={live.acceptsText} submit={live.submitText}/>
    {live.active && live.playbackOverrun && <p role="status" className="rounded-lg border border-border bg-surface-1 p-3 text-sm text-text-secondary">{t('live.playbackOverrun')}</p>}
    {live.error && <div role="alert" className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-danger/30 bg-danger/5 p-3 text-sm text-danger"><span>{live.error}</span>{!live.active && <button className={button} onClick={() => { live.setError(''); setLoadRevision(value => value + 1); }}>{t('common.retry')}</button>}</div>}
    {!skill && !live.active && !loading && !connections.length && <p role="status" className="rounded-xl border border-border bg-surface-1 p-4 text-sm text-text-secondary">{t('live.noConnections')}</p>}
    <div className="grid min-w-0 grid-cols-1 items-start gap-4 lg:grid-cols-[300px_minmax(0,1fr)] xl:gap-6">
      {!live.localOnly && (!meeting || live.active) && <section className="min-w-0 space-y-4 rounded-xl border border-border bg-surface-1/70 p-3 sm:p-4" aria-label={t('live.setup')}>
        {meeting && live.active && <button type="button" className="flex min-h-10 w-full items-center gap-2 text-sm lg:hidden" aria-expanded={expandCapture} onClick={() => setExpandCapture(!expandCapture)}>
          <Activity size={16} className="shrink-0 text-accent"/><span>{t(('live.' + meeting.skill) as TranslationKey)} · <span className="whitespace-nowrap">{meeting.language}</span></span>
          <span className="ml-auto text-xs text-text-secondary">{t('live.setup')} {expandCapture ? '−' : '+'}</span>
        </button>}
        {!offlineSetup && <>
        <div className={meeting && live.active && !expandCapture ? 'hidden space-y-4 lg:block' : 'space-y-4'}>
        <h2 className="flex items-center gap-2 font-medium"><Activity size={17} className="text-accent" />{t('live.setup')}</h2>
        {skill && !meeting && !live.active && <MeetingSkills skill={skill} language={language} onChange={chooseSkill}/>}
        {skill && !protocol && !live.active && !!choices?.length && <MeetingSpeechPicker choices={choices} current={speech} onChange={setAsr}/>}
        {meeting && live.active && <MeetingSkills skill={meeting.skill} language={meeting.language} disabled={live.snapshot?.mode !== 'incremental' || editing}
          onChange={(next,lang) => void saveMeeting({...meeting,skill:next,language:lang})}/>}
        <details open={!live.active && !meeting && (!skill || meetingUnavailable)} className="space-y-4">
          <summary className="cursor-pointer text-sm text-text-secondary">{protocol ? duplexProviders[protocol].name : t(phone && skill ? 'live.phoneSpeech' : 'live.incremental')} · {(live.active && live.snapshot?.model) || (protocol ? model || modelPlaceholder : observerModel?.model || selected?.model) || '…'}</summary>
        <fieldset disabled={live.active || loading} className="space-y-4">
          <label className="block space-y-1.5 text-xs font-medium text-text-secondary"><span>{t('live.observer')}</span><NexaSelect className={field} value={connectionId} onChange={event => { setConnectionId(event.target.value); setObserverModel(null); setProtocol(''); setModel(''); }}><option value="" disabled>{loading ? t('live.connecting') : t('live.selectConnection')}</option>{connections.map(item => <option key={item.id} value={item.id}>{item.name} · {item.model}</option>)}</NexaSelect></label>
          {!protocol && transport.models && <ConnectionModelPicker forLive connectionId={connectionId} externalAgent={selected?.externalAgent} defaultModel={selected?.model || ''} value={observerModel} onChange={setObserverModel} load={transport.models} label={t('live.observationModel')} disabled={live.active || loading} />}
          <label className="block space-y-1.5 text-xs font-medium text-text-secondary"><span>{t('live.mode')}</span><NexaSelect className={field} value={protocol} onChange={event => { const value = event.target.value as LiveProtocol | ''; setProtocol(value); setModel(selected && value ? workspaceModel(selected, value, clientTasks) : ''); }}>{!selected?.duplexOnly && !(skill && !incremental) && <option value="">{t(phone && skill ? 'live.phoneSpeech' : 'live.incremental')}</option>}{modes.map(value => <option key={value} value={value}>{duplexProviders[value].name}</option>)}</NexaSelect></label>
          <p className="text-xs leading-relaxed text-text-tertiary">{protocol ? t(routedVoice ? 'live.voiceConversationHint' : 'live.nativeHint') : t(phone && skill ? 'live.phoneSpeechHint' : 'live.incrementalHint')}</p>
          {protocol && <label className="block space-y-1.5 text-xs font-medium text-text-secondary"><span>{t('live.model')}</span>{(routedVoice || duplexProviders[protocol].standaloneVoice) && selected
            ? <NexaSelect className={field} value={model} onChange={e => setModel(e.target.value)}>{duplexModels(selected, protocol).map(id => <option key={id} value={id}>{id}</option>)}</NexaSelect>
            : <input className={field} value={model} placeholder={modelPlaceholder} maxLength={160}
                list={modelSuggestions?.length ? liveModelList : undefined} aria-invalid={needsWorkspace}
                onChange={event => setModel(event.target.value)} />}</label>}
          {protocol && !routedVoice && !duplexProviders[protocol].standaloneVoice && !!modelSuggestions?.length &&
            <datalist id={liveModelList}>{modelSuggestions.map(id => <option key={id} value={id}/>)}</datalist>}
          {missingRoutedModel && <p role="alert" className="text-xs text-warning">{t('live.duplexUnavailable')}</p>}
          {routedVoice && !missingRoutedModel && !routerAcceptsText(model) &&
            <p className="text-xs text-text-secondary">{t('live.noTypedTurns')}</p>}
          {needsWorkspace && <p role="alert" className="text-xs text-warning">
            {t('live.duplexModels')} · {t('live.workspaceModelHint', {model:workspaceOnly})}
          </p>}
          {voiceService && protocol === 'geminiLive' && <p className="text-xs text-text-secondary">{t('live.geminiDuplexHint')}</p>}
          {(voiceService || voiceChat) && voiceChoices && protocol && <DuplexVoicePicker key={JSON.stringify([connectionId, protocol, model])} className={field}
            choices={voiceChoices} value={voice} onChange={value => setVoiceSelection({ connectionId, protocol, model: model.trim(), voice: value })}/>}
          {skill === 'translate' && translator && protocol && selected && <label className="flex items-center gap-2 text-sm">
            <input type="checkbox" checked={translating} onChange={e => setModel(e.target.checked ? translator : workspaceModel(selected,protocol,clientTasks))}/>
            {protocol === 'geminiLive' ? 'Gemini 4 Live Translate' : 'GPT Realtime Translate'}
          </label>}
          {!skill && canBind && routedVoice && selected && !live.active &&
            <VoiceToolsSwitch checked={routerEnabled} disabled={!chatChoices.length}
              onChange={enabled => setRouterTools(enabled ? {account:selected,model,chat:''} : undefined)}/>}
          {!skill && canBind && !!chatChoices.length && (!routedVoice || routerEnabled) && <label className="block space-y-1.5 text-xs font-medium text-text-secondary">
            <span>{t('live.voiceConversation')}</span><NexaSelect className={field} value={chosenChat ?? ''} onChange={e => {
              if (routedVoice && routerEnabled && selected) setRouterTools({account:selected,model,chat:e.target.value});
              else if (!routedVoice) setBoundChat(e.target.value);
            }}>
              <option value="" disabled={routedVoice}>{t(routedVoice ? 'live.chooseToolsChat' : voiceService ? 'live.standaloneVoice' : 'live.observation')}</option>{chatChoices.map(chat => <option key={chat.id} value={chat.id}>{chat.title || t('chat.newChat')}</option>)}
            </NexaSelect></label>}
          {!skill && <div className="grid grid-cols-2 gap-3">
            <label className="flex items-center gap-2 rounded-lg border border-border px-3 py-2.5 text-sm"><input type="checkbox" disabled={projection || !audioAvailable || voiceService || !!voiceChat} checked={captureAudio} onChange={event => setMicrophone(event.target.checked)} /><Mic size={15} />{t('live.microphone')}</label>
            <LiveVideoSourcePicker disabled={audioOnly} nativeScreenCapture={transport.nativeScreenCapture} phoneScreen={phoneScreen} value={videoSource} onChange={v => { if (v === 'phone-screen') setMicrophone(false); setSource(v); }}/>
          </div>}
          {!translating && <label className="block space-y-1.5 text-xs font-medium text-text-secondary"><span>{t('live.purpose')}</span><textarea className={`${field} resize-y`} rows={3} maxLength={4000} value={purpose} placeholder={t('live.purposeHint')} onChange={event => setPurpose(event.target.value)} /></label>}
          {(!skill || videoSource !== 'none') && <label className="flex items-center justify-between gap-3 text-xs font-medium text-text-secondary"><span>{t('live.interval')}</span><input aria-label={t('live.interval')} className={`${field} !w-20`} type="number" min={1} max={30} value={sampleSeconds} onChange={event => {
            const value = Math.min(30, Math.max(1, Number(event.target.value) || 1));
            if (fastScreen) setScreenInterval(value); else setInterval(value);
          }} /></label>}
          {fastScreen && <p className="text-xs leading-5 text-warning" role="status">{t('settings.computerUseCost')}</p>}
        </fieldset>
        </details>
        {projection && <p className="text-xs leading-5 text-warning" role="status">{t('live.phoneProjection')}</p>}
        </div>
        {skill && !audioOnly && (!phone || !!protocol) && !live.active && <div className="space-y-1.5">
          <span className="text-xs font-medium text-text-secondary">{t('live.visualInput')}</span>
          <LiveVideoSourcePicker disabled={loading} nativeScreenCapture={transport.nativeScreenCapture} value={videoSource} onChange={setSource}/>
        </div>}
        {skill && !meeting && !live.active && <label className="flex items-start gap-2 rounded-xl border border-border p-3 text-xs leading-relaxed">
          <input type="checkbox" className="mt-1 accent-accent" checked={keepAudio} onChange={event => setKeepAudio(event.target.checked)}/>{t('live.keepAudio')}
        </label>}
        {meetingUnavailable && !live.active && <p role="status" className="text-xs text-text-secondary">{t(phone ? 'live.phoneSetup' : 'live.needSpeech')}</p>}
        {live.active ? !skill && <button className={button + ' w-full border-danger/40 text-danger'} onClick={() => void stop()}><CircleStop size={17} />{t('live.stop')}</button> :
          <button type="button" className={button + ' min-h-11 w-full !border-accent !bg-accent text-white'} disabled={live.checking || editing || deleting || summarizing || !connectionId || loading || needsWorkspace || missingRoutedModel || (routerEnabled && !voiceChat) || meetingUnavailable || (translating && skill !== 'translate') || (!captureAudio && videoSource === 'none') || (audioOnly && !voiceChat && !voiceService && !translating) || (protocol === 'qwenRealtime' && !captureAudio)}
            onClick={() => {
              setRouterTools(undefined);
              closeRecord();
              void live.start({
                connectionId, modelSelection: protocol ? null : observerModel, protocol: protocol || null, nativeModel: protocol ? model || null : null, nativeEndpoint: null,
                ...((voiceService || voiceChat) && voiceChoices && voice.trim() && {voice:voice.trim()}),
                ...(voiceService ? { voiceConversation:true, chatTools:false } : {}),
                ...(voiceChat ? { conversationId:voiceChat, voiceConversation:true, chatTools:true } : {}),
                ...(skill ? {meeting:{skill,language}} : {}),
                ...(skill && !protocol && speech ? {asr:speech.selection} : {}),
                microphone:captureAudio, images:videoSource !== 'none', purpose:translating ? '' : purpose, intervalSeconds:sampleSeconds,
              }, videoSource, Boolean(voiceChat && clientHandlesTasks), !!skill && keepAudio);
              setKeepAudio(false);
            }}><Radio size={17}/>{t(skill ? 'live.startMeeting' : 'live.start')}</button>}
        {!live.active && <p className="text-xs leading-relaxed text-text-tertiary">{t('live.privacy')}</p>}
        </>}
        {skill && !meeting && !live.active && <div className={offlineSetup ? 'space-y-3' : 'space-y-2 border-t border-border pt-3'}>
          <button type="button" className={button + ' min-h-11 w-full' + (offlineSetup ? ' !bg-accent text-white' : '')} disabled={live.checking || editing || deleting || summarizing}
            onClick={() => { closeRecord(); setKeepAudio(false); void live.startLocalRecording(); }}>
            <Mic size={16}/>{t('live.recordOffline')}
          </button>
          <p className="text-xs leading-relaxed text-text-secondary">{t('live.offlineHint')}</p>
        </div>}
      </section>}
      {live.localOnly && <p className="rounded-xl border border-border bg-surface-1 p-4 text-sm leading-relaxed text-text-secondary">{t('live.offlineHint')}</p>}
      <div className={meeting && !live.active ? "min-w-0 space-y-5 lg:col-span-2" : "min-w-0 space-y-5"}>
        {live.active && live.audioState.enabled && <div role="status" className="space-y-1 text-xs tabular-nums text-text-secondary">
          <p>{t('live.audioLibrary')} · {stamp(live.audioState.seconds * 1000)}</p>
          {meeting && <p>{t('live.checkSpeaker')}</p>}
          {!!live.audioState.gaps && <p>{t('live.audioGaps')} · {live.audioState.gaps}</p>}
          {!!live.audioState.captionGaps && <p>{t('live.audioCaptionGaps')} · {live.audioState.captionGaps}</p>}
        </div>}
        {live.audioState.error && !inspectingHistory && <p role="alert" className="text-xs text-danger">{live.audioState.error}</p>}
        {live.previewImage && <div className="overflow-hidden rounded-xl border border-border bg-black"><img src={live.previewImage} alt={t('live.preview')} className="max-h-72 w-full object-contain" /></div>}
        {live.preview && <div className="overflow-hidden rounded-xl border border-border bg-black"><video ref={preview} autoPlay muted playsInline aria-label={t('live.preview')} className="max-h-72 w-full object-contain" /></div>}
        {live.snapshot && !live.active && <header className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="min-w-0 break-words text-sm font-medium">{live.snapshot.model} · {new Date(live.snapshot.startedAt).toLocaleString()}</h2>
          <button type="button" className={button} onClick={closeRecord}><X size={16}/>{t('common.close')}</button>
        </header>}
        <MeetingAudioLibrary native={phone?.recordings}
          recovery={phone && !live.active && !viewedId ? {settings:{skill:skill ?? 'minutes', language},
            open:id => {void loadHistoryPage([]); void openRecord(id);}} : undefined} scope={scope} sessionId={viewedId} active={live.active} muted={live.muted}
          seek={seek?.id === viewedId && seek?.preview === live.active ? seek : undefined}/>
        {skill && !live.snapshot && !live.active ? <section className="space-y-3 rounded-xl border border-border bg-surface-1/60 p-5">
          <div className="flex items-center gap-2 font-medium"><Users className="text-accent" size={18}/>{t('live.meeting')}</div>
          <p className="text-sm leading-relaxed text-text-secondary">{t(offlineSetup ? 'live.configureMeetings' : 'live.meetingHint')}</p>
          {!offlineSetup && protocol && <p className="text-xs leading-relaxed text-text-tertiary">{t('live.localDiarization')}</p>}
        </section> : !live.localOnly && <LiveRecordPanels active={live.active} editor={editor} snapshot={live.snapshot} summary={summary} summarizing={summarizing} controls={<>
          {meeting && <MeetingSkills skill={meeting.skill} language={meeting.language} disabled={editing || summarizing || !transport.editMeeting} onChange={(next,lang) => void saveMeeting({...meeting,skill:next,language:lang})}/>}
<div className="flex flex-wrap items-end gap-3"><label className="min-w-40 flex-1 space-y-1.5 text-xs font-medium text-text-secondary"><span>{t('live.summaryModel')}</span><NexaSelect className={field} value={summaryId} disabled={summarizing} onChange={event => { setSummaryId(event.target.value); setSummaryModel(null); }}>{connections.filter(item => !item.duplexOnly).map(item => <option key={item.id} value={item.id}>{item.name} · {item.model}</option>)}</NexaSelect></label><button className={button} disabled={editing || live.active || !hasEvidence || !summaryId || summarizing} onClick={() => void summarize()}>{summarizing && <Loader2 size={15} className="animate-spin" />}{t(meeting ? 'live.generateResult' : 'live.summarize')}</button><button className={button} disabled={live.active || (!summary && !hasEvidence) || summarizing} onClick={sendToChat}><MessageCircle size={15} />{t('live.sendToChat')}</button></div>
          {transport.models && <ConnectionModelPicker forLive connectionId={summaryId} externalAgent={summaryConnection?.externalAgent} defaultModel={summaryConnection?.model || ''} value={summaryModel} onChange={setSummaryModel} load={transport.models} label={t('live.summaryModelChoice')} disabled={summarizing} />}
        </>} />}
        {!(live.active && skill) && <section className="space-y-2" aria-label={t('live.history')}>
          <h2 className="text-sm font-medium text-text-secondary">{t('live.history')}</h2>
          {history.length ? <div className="grid gap-2 sm:grid-cols-2">{history.map(record => {
            const label = `${record.model} · ${new Date(record.startedAt).toLocaleString()}`;
            return <div key={record.id} className="flex flex-wrap items-center gap-1 rounded-lg border border-border p-1">
              <button type="button" className={`${button} min-w-0 flex-1 !justify-start !border-0 text-left`} disabled={editing || live.active || summarizing || deleting}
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
        </section>}
      </div>
    </div>
  </div>;
}
