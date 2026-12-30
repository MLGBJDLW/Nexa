import { ApprovalDialog } from '../../components/chat/ApprovalDialog';
import { Channel, invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react';
import { PencilLine, Undo2, Redo2, AppWindow, FolderOpen, Globe2, Monitor, MousePointerClick, Wrench, MonitorPlay, History, ArrowUp, ChevronDown, ChevronUp, Eraser, Loader2, Mic, MicOff, Square, X } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { formatPaletteShortcut } from '../../lib/shortcuts';
import type { ComputerPanelAction, ComputerPanelCommand, ComputerPanelView, SpeechStatus } from './panel';
import { usePanelAvatar } from './PanelAvatar';
import { panelErrorKey, suggestLongTask } from './panel';
import { panelWidth, usePillMotion, type PanelLayout } from './panelGeometry';
import './computerUsePanel.css';

const operationBadges = {
  web: [Globe2, 'settings.fastSourceDirect'],
  files: [FolderOpen, 'settings.fastSourceDirect'],
  tool: [Wrench, 'settings.fastSourceDirect'],
  desktop: [Monitor, 'settings.fastSourceDesktop'],
  native: [AppWindow, 'settings.fastSourceApp'],
  controls: [MousePointerClick, 'settings.fastSourceControls'],
} as const;

const speechMessages = {
  understanding: 'settings.computerUseUnderstanding',
  noAction: 'settings.computerUseNoAction',
  targetChanged: 'settings.computerUseTargetChanged',
  screenDelayed: 'settings.computerUseScreenDelayed',
  invalidAction: 'settings.computerUseInvalidAction',
  noTranscript: 'settings.computerUseNoTranscript',
} as const satisfies Record<SpeechStatus,string>;

type Props = {
  view: ComputerPanelView;
  dispatch: (action: ComputerPanelAction) => Promise<void>;
  nativeControl?: ReactNode;
  inline?: boolean;
};

/** Only report intrinsic content height. A WebView's current height is the
 * previous result, and using it as an input would cause a resize loop. */
function useFitPanel(node: RefObject<HTMLElement | null>, owner: string, collapsed: boolean,
  layout: PanelLayout, width: number, inline?: boolean) {
  useLayoutEffect(() => {
    const element = node.current;
    if (inline || !element) return;
    let last = 0;
    let desired = 0;
    let active = true;
    let sending = false;
    const update = async () => {
      if (sending || !active || desired === last) return;
      last = desired;
      sending = true;
      try { await invoke('fit_computer_use_panel_cmd', {owner, collapsed, layout, width, height:last}); }
      catch { /* The owner may already have changed. */ }
      finally {
        sending = false;
        if (active && desired !== last) void update();
      }
    };
    const measure = () => {
      desired = Math.min(430, Math.ceil(element.offsetHeight));
      void update();
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => { active = false; observer.disconnect(); };
  }, [node, owner, collapsed, layout, width, inline]);
}

export function ComputerUsePanel({view, dispatch, nativeControl, inline}: Props) {
  const {t} = useTranslation();
  const {data, collapsed, owner} = view;
  const summaryId = useId();
  const root = useRef<HTMLElement>(null);
  const editor = useRef<HTMLTextAreaElement>(null);
  const [draft, setDraft] = useState('');
  const lastRecall=useRef('');
  const [taskPanel, setTaskPanel] = useState<'options' | 'review'>();
  const taskControls = useRef<HTMLDivElement>(null);
  const [pinned,setPinned]=useState(false);
  const [launchingPen,setLaunchingPen]=useState(false);
  const drawingRevision=useRef(0);
  useLayoutEffect(()=>{
    drawingRevision.current++;
    setPinned(false);setLaunchingPen(false);
    return ()=>{drawingRevision.current++;};
  },[owner,data.epoch]);
  async function draw() {
    const revision=++drawingRevision.current;
    setError('');setLaunchingPen(true);
    const updates=new Channel<boolean>();
    updates.onmessage=visible=>{if(drawingRevision.current===revision)setPinned(visible);};
    try {
      await invoke('fast_drawing_cmd',{owner,epoch:data.epoch,updates});
    } catch {
      if(drawingRevision.current===revision)setError(t('settings.fastDrawingFailed'));
    } finally {
      if(drawingRevision.current===revision)setLaunchingPen(false);
    }
  }
  const [consent,setConsent]=useState<{text:string;epoch:string}>();
  const [allowFollowup,setAllowFollowup]=useState(false);
  const workflow=data.workflow;
  const hasTask=workflow && !['done','cancelled','expired','blocked'].includes(workflow.state);
  const showOutcome=workflow && !hasTask && !data.busy && !draft.trim() && !data.handsFree;
  const rebindKey=data.canRecall && data.workflowAvailable && data.recovered?.text===draft
    ? data.recovered.recoveryKey : undefined;
  const taskTools = !collapsed && !data.approval && !data.review && !data.dictation &&
    !!((data.workflowAvailable && !data.busy && !data.handsFree) || (data.annotationAvailable && data.workspaceId));
  const showTask = taskTools && !!taskPanel;
  // A user may opt in before typing a goal that requires changing windows.
  // A fixed-window grant cannot represent it. Offer a normal, explicit send
  // instead of requesting an invalid grant or silently changing its scope.
  const lookup = /打开|切换|网页|浏览器|余额|余量|剩余额度|框出|标注|\b(?:open|switch|browser|dashboard|remaining|balance|quota|highlight)\b/iu.test(draft)
    && !suggestLongTask(draft);
  // A draft alone never opens the controls or requests a workflow grant.
  // A checkpoint was explicitly recalled and cannot be replayed as plain text.
  const offer = !collapsed && !hasTask && !!data.workflowAvailable && data.canSend &&
    !data.busy && !data.handsFree && !data.dictation && !data.approval && !data.review &&
    (!!rebindKey || (taskPanel === 'review' && !allowFollowup && !data.recovered && suggestLongTask(draft)));
  const displayTools=!collapsed && !data.approval && !data.review && !data.dictation && !!(offer || showTask || hasTask || showOutcome);
  const closeTask = useCallback(() => {
    setConsent(undefined);
    setAllowFollowup(false);
    setTaskPanel(undefined);
  }, []);
  useLayoutEffect(closeTask, [closeTask, data.epoch, collapsed, data.workspaceId]);
  useLayoutEffect(()=>{
    if (!taskTools || data.busy) closeTask();
  },[closeTask, taskTools, data.busy]);
  useLayoutEffect(() => {
    if (showTask) taskControls.current?.focus({preventScroll:true});
  }, [showTask]);
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const [editingVoice, setEditingVoice] = useState(false);
  const [startingMic, setStartingMic] = useState<string>();
  const submission = useRef<{id:string; text:string; epoch:string; recordingId?:string} | null>(null);
  const recording = useRef<{id:string; epoch:string; empty:boolean; continuous:boolean} | null>(null);
  const drag = useRef<{x:number; y:number; pointer:number; downX:number; downY:number; moving:boolean} | null>(null);
  const moved = useRef(false);
  const gripRef=useRef<HTMLButtonElement>(null);
  const parked = useRef<{x:number; y:number} | null>(null);
  const {dictation} = data;
  const active = !!(data.busy || dictation || startingMic || pending || data.handsFree);
  const liveCapture = data.realtime?.textInput && dictation?.recording ? dictation.id : undefined;
  const ready = data.canSend && !pending && (!dictation || !!liveCapture) && !startingMic;
  const warning = data.realtime?.unconfirmed || (data.realtime?.speech && data.realtime.speech !== 'understanding');
  const listening = !collapsed && !!data.realtime && !!dictation?.recording && !editingVoice && !draft &&
    !nativeControl && !warning && !data.review && !data.approval && !data.notice && !error;
  const layout = data.review ? 'review' : listening ? 'listening'
    : displayTools || nativeControl || warning || data.notice || error || draft.length > 24 || draft.includes('\n') ? 'expanded' : 'idle';
  const position = useCallback(() => {
    const element = root.current;
    const at = parked.current;
    if (!element || !at) return;
    const x = Math.max(0, Math.min(window.innerWidth - element.offsetWidth, at.x - element.offsetWidth / 2));
    const y = Math.max(36, Math.min(window.innerHeight - element.offsetHeight, at.y));
    Object.assign(element.style, {left:x + 'px', top:y + 'px', transform:'none'});
  }, []);
  useLayoutEffect(() => {
    if (!inline || !root.current) return;
    const observer = new ResizeObserver(position);
    observer.observe(root.current);
    window.addEventListener('resize', position);
    return () => {
      window.removeEventListener('resize',position);
      observer.disconnect();
    };
  }, [inline, position]);

  const act = useCallback((command: ComputerPanelCommand) => {
    setError('');
    void dispatch({...command, epoch:data.epoch}).catch(cause => {
      if (command.kind === 'startDictation') {
        if (recording.current?.id !== command.id) return;
        recording.current = null;
        setStartingMic(undefined);
      }
      setError(t(panelErrorKey(cause, command.kind==='startDictation')));
    });
  }, [data.epoch, dispatch, t]);
  useLayoutEffect(()=>{
    const prior=data.recovered;
    if(!prior||prior.id===lastRecall.current||collapsed)return;
    lastRecall.current=prior.id;
    // A checkpoint can finish loading after the user started another
    // command. Never overwrite that draft or send the previous request.
    if(draft.trim() || pending || dictation || startingMic) act({kind:'clear',recoveryId:prior.id});
    else setDraft(prior.text);
  },[data.recovered,collapsed,draft,pending,dictation,startingMic,act]);
  const startMic = useCallback((empty:boolean, after?:string, liveView=false) => {
    const id = crypto.randomUUID();
    const continuous = !liveView && !!data.continuous && empty;
    recording.current = {id,epoch:data.epoch,empty,continuous};
    setStartingMic(id);
    act({kind:'startDictation',id,continuous,after,...(liveView?{liveView:true}:{})});
  }, [act,data.continuous,data.epoch]);
  useLayoutEffect(() => {
    if (startingMic && (dictation?.id === startingMic || data.transcript?.id === startingMic ||
        data.micBlocked || data.notice || recording.current?.epoch !== data.epoch)) {
      setStartingMic(undefined);
    }
  }, [startingMic,dictation?.id,data.transcript?.id,data.micBlocked,data.notice,data.epoch]);
  const send = useCallback(async (text:string, recordingId?:string, approval?:'reviewed'|'direct'|'lookup') => {
    if (!text.trim() || !ready || submission.current) return;
    // Do not send recovery text as a new instruction. Only a fresh
    // authorization can transfer a verified prefix to the new panel.
    if (rebindKey && text===draft && approval!=='direct') return;
    const scoped = showTask && allowFollowup && data.workflowAvailable && !hasTask && !active && !recordingId && !liveCapture;
    if (approval==='direct' && (!offer || active || recordingId || liveCapture || draft!==text)) return;
    if ((approval==='reviewed' || approval==='lookup') &&
        (!scoped || text!==draft || consent?.text!==text || consent.epoch!==data.epoch || (approval==='lookup') !== lookup)) return;
    if (scoped && !approval) {
      setConsent({text,epoch:data.epoch});
      return;
    }
    closeTask();
    const id = crypto.randomUUID();
    submission.current = {id,text,epoch:data.epoch,recordingId};
    setPending(true); setError('');
    try {
      await dispatch(liveCapture ? {kind:'liveText',id,text,captureId:liveCapture,epoch:data.epoch}
        : {kind:'submit',id,text,recordingId,epoch:data.epoch,...((approval==='direct'||approval==='reviewed') && {workflowApproved:true}),
          ...(approval==='direct' && rebindKey && {recoveryKey:rebindKey})});
    }
    catch (cause) {
      if (submission.current?.id !== id) return;
      if (recordingId) act({kind:'cancelDictation',id:recordingId});
      setError(t(panelErrorKey(cause))); setPending(false); submission.current = null;
    }
  }, [ready, liveCapture, data.epoch, data.workflowAvailable, dispatch, act, t, showTask, closeTask, allowFollowup,active,hasTask,consent,draft,offer,rebindKey,lookup]);
  useLayoutEffect(() => {
    // Changing route or project revokes outstanding launches. A late receipt
    // from the old scope must not clear or lock the next editable draft.
    if (submission.current && submission.current.epoch !== data.epoch) {
      submission.current = null;
      setPending(false);
    }
    if (recording.current && recording.current.epoch !== data.epoch) recording.current = null;
  }, [data.epoch]);
  useLayoutEffect(() => {
    const submitted = submission.current;
    if (!submitted || data.response?.id !== submitted.id) return;
    if (data.response.accepted) {
      setDraft(current => current === submitted.text ? '' : current);
      if (liveCapture && draft === submitted.text) {
        editor.current?.blur();
        setEditingVoice(false);
      }
    }
    submission.current = null;
    setPending(false);
    if (!data.response.listenAgain) return;
    if (submitted.recordingId && submitted.epoch === data.epoch && draft === submitted.text &&
        !collapsed && !data.micBlocked && data.handsFree && data.canSend && !dictation) {
      startMic(true,submitted.id);
    } else act({kind:'cancelDictation',id:submitted.id});
  }, [data.response, data.epoch, data.micBlocked, data.handsFree, data.canSend, collapsed, draft, dictation, act, startMic, liveCapture]);
  useEffect(() => {
    const session = recording.current;
    const result = data.transcript;
    if (!session || !result || session.id !== result.id || dictation) return;
    recording.current = null;
    if (session.epoch !== data.epoch || collapsed) return;
    if (result.listenAgain && data.handsFree && !draft && !pending && !data.micBlocked) {
      startMic(true, result.id);
      return;
    }
    if (!result.text) return;
    const separator = draft && !/[\s\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]$/u.test(draft) ? ' ' : '';
    const next = draft + separator + result.text;
    setDraft(next);
    if (session.empty && !draft && result.auto) void send(next,result.id);
    else {
      if (data.handsFree) act({kind:'cancelDictation',id:result.id});
      editor.current?.focus();
    }
  }, [data.transcript, data.epoch, data.handsFree, data.micBlocked, dictation, collapsed, draft, send, act, startMic, pending]);

  const stop = useCallback(() => {
    const dictationId = recording.current?.id ?? dictation?.id;
    recording.current = null;
    setStartingMic(undefined);
    // Stop owns only the receipt visible at the click. Keep the draft
    // and allow an explicit retry even if the old IPC reply is delayed.
    const launchId=submission.current?.id;
    submission.current=null;
    setPending(false);
    act({kind:'stop',runId:data.runId,launchId,dictationId});
  }, [act, data.runId, dictation?.id]);
  const toggleMic = useCallback(() => {
    if (collapsed || data.micBlocked || dictation?.processing || startingMic || pending) return;
    if (dictation) { act({kind:'finishDictation', id:dictation.id}); return; }
    if (data.realtime && !draft) {
      editor.current?.blur();
      setEditingVoice(false);
    }
    startMic(!draft);
  }, [act, data.micBlocked, data.realtime, startMic, startingMic, collapsed, dictation, pending, draft]);
  const startLiveView = useCallback(()=>{
    if(!data.realtime || data.micBlocked || data.approval || active || collapsed || !!draft.trim())return;
    editor.current?.blur();
    setEditingVoice(false);
    startMic(true,undefined,true);
  },[data.realtime,data.micBlocked,data.approval,active,collapsed,draft,startMic]);
  const escape = useRef(-Infinity);
  const [escapeArmed, setEscapeArmed] = useState(false);
  const clearEscape = useCallback(() => {
    escape.current = -Infinity;
    setEscapeArmed(false);
  }, []);
  useLayoutEffect(clearEscape, [clearEscape, data.epoch, data.runId, active, dictation?.id]);
  useEffect(() => {
    if (!escapeArmed) return;
    const timer = window.setTimeout(clearEscape, 1000);
    return () => window.clearTimeout(timer);
  }, [clearEscape, escapeArmed]);
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (event.repeat || event.isComposing || event.keyCode === 229 || event.defaultPrevented ||
          event.altKey || (inline && (!(event.target instanceof Node) || !root.current?.contains(event.target)))) return;
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'd') {
        event.preventDefault();
        if(event.shiftKey)startLiveView();else toggleMic();
        return;
      }
      if (event.shiftKey || event.metaKey || event.ctrlKey || event.key !== 'Escape') return;
      if (!active) {
        if (!collapsed) act({kind:'collapse'});
        return;
      }
      const now = performance.now();
      if ((data.realtime && (dictation || startingMic)) || now - escape.current <= 1000) {
        event.preventDefault();
        clearEscape();
        stop();
        return;
      }
      escape.current = now;
      setEscapeArmed(true);
    };
    window.addEventListener('keydown',key);
    return () => window.removeEventListener('keydown',key);
  }, [act, collapsed, active, stop, toggleMic, startLiveView, inline, data.realtime, dictation, startingMic, clearEscape]);
  useLayoutEffect(() => {
    if (collapsed) { recording.current = null; setStartingMic(undefined); }
    // Reattaching the native surface mid-task must neither steal the
    // foreground app's keyboard nor expand the compact pill into an editor.
    else if (!data.busy && !dictation?.recording) editor.current?.focus({preventScroll:true});
  }, [collapsed]);
  useLayoutEffect(() => {
    const field = editor.current;
    if (!field) return;
    let width = 0;
    const resize = () => {
      if (field.clientWidth === width) return;
      width = field.clientWidth;
      field.style.height = '0';
      field.style.height = Math.min(field.scrollHeight,96) + 'px';
    };
    resize();
    const observer = new ResizeObserver(resize);
    observer.observe(field);
    return () => observer.disconnect();
  }, [draft, collapsed, listening]);

  const liveStatus = data.realtime?.unconfirmed ? t('settings.computerUseUnconfirmed')
    : data.realtime?.speech ? t(speechMessages[data.realtime.speech])
    : data.realtime?.app==='Windows desktop' ? t('settings.computerUseDesktop')
    : data.realtime?.app || t('live.connecting');
  const micLabel = t(dictation?.recording ? 'voice.stopRecording' : data.realtime ? 'settings.computerUseRealtime' : data.continuous && !draft ? 'settings.computerUseContinuous' : 'voice.startRecording');
  // One stable, non-verbal indicator spans planning, input and readback.
  // Keep a single live announcement instead of narrating every tool step.
  const discarded = data.progress === 'discarded';
  const working = !discarded && !!(pending || data.busy || data.progress);
  const status = data.approval ? t('settings.toolApproval')
    : discarded ? t('settings.fastDiscarded')
    : data.progress === 'connecting' ? t('settings.fastConnecting')
    : data.progress === 'recognizing' ? t('settings.fastRecognizing')
    : working ? t('settings.fastAccepted')
    : dictation?.recording ? t(data.handsFree ? 'settings.computerUseContinuous' : 'live.listening')
    : dictation?.processing ? t('live.analyzing') : 'Nexa';
  const pose = data.approval ? 'waitingForApproval' : data.notice || error ? 'failed'
    : data.progress==='checking'?'reviewing':data.progress==='viewing'?'searching'
    : nativeControl || data.path?.length ? 'runningTool' : data.busy || pending || data.progress==='recognizing' ? 'thinking' : dictation ? 'waitingForUser' : 'idle';
  const shareHelp = [t('settings.fastLiveScope'),data.realtime?.model,'Ctrl+Shift+D'].filter(Boolean).join(' · ');
  function toggleTask() {
    if (showTask) {
      closeTask();
      editor.current?.focus({preventScroll:true});
      return;
    }
    if (data.annotationAvailable && data.workspaceId) {
      act({kind:'annotation', workspace:data.workspaceId, action:'list', displayIndex:0});
    }
    setTaskPanel(suggestLongTask(draft) ? 'review' : 'options');
  }
  const pet=usePanelAvatar(data.pet,pose,!!data.answered,close=><>
    {data.realtime && !active && !collapsed && !draft.trim() && !data.approval && (
      <button type="button" className="cu-share-action" aria-description={shareHelp} disabled={data.micBlocked}
        onClick={()=>{close();startLiveView();}}>
        <MonitorPlay size={15}/>{t('settings.fastLiveView')}
      </button>
    )}
    {taskTools && <button type="button" data-testid="fast-task-tools" aria-expanded={showTask}
      onClick={()=>{close();toggleTask();}}>{t('settings.fastTaskTools')}</button>}
  </>);
  const compact = listening || !!(!collapsed && !draft && !editingVoice && !dictation && !nativeControl &&
    !data.review && !data.approval && !data.notice && !error && working);
  const voiceHint = listening && !working && !discarded && data.realtime?.hint;
  const shortStatus = voiceHint || (discarded ? status : listening ? t('live.listening') : '');
  const baseWidth = panelWidth(layout, draft, collapsed ? 'Nexa' : shortStatus, collapsed, pet.open, compact, pet.enabled, active);
  const sharing = !!data.realtime?.sharing && !!dictation && !collapsed;
  const canClear = !!(pinned || data.annotations?.displays.some(display=>display.count>0) ||
    data.guideVisible || data.path?.includes('highlight'));
  const showPen = !inline && !active && !compact && !data.approval && !data.review && !nativeControl &&
    !collapsed && data.annotationAvailable && data.annotations?.enabled!==false;
  // Reserve the same footprint before the first tool starts. Varying the
  // badge must not move the Stop button while the user is reaching for it.
  const showStopKeys = active && compact && !listening && !collapsed;
  const controlWidth = showStopKeys ? Math.max(baseWidth, pet.enabled ? 226 : 324) : baseWidth;
  const width = Math.min(530, Math.max(displayTools ? 425 : 0, controlWidth) + (canClear && compact && !collapsed ? 30 : 0) + (sharing ? 93 : 0));
  useFitPanel(root, owner, collapsed, layout, width, inline);
  usePillMotion(root, !!pet.reduced);
  const peak = dictation?.recording ? Math.max(0,...dictation.levels.slice(12,23)) : 0;
  const strength = Number.isFinite(peak) ? Math.min(1,peak) : 0;
  const detail = !!(!collapsed && (displayTools || data.review || data.notice || error || nativeControl || warning ||
    (dictation && !dictation.recording && data.realtime) || data.approval || (!compact && discarded)));
  const button = (name:string, icon:ReactNode, onClick:()=>void, disabled=false, tone='', help?:string) => (
    <button type="button" aria-description={help} aria-label={name} className={`cu-button ${tone}`} onClick={onClick} disabled={disabled}>{icon}</button>
  );
  const source = data.operationSource;
  const badge = source && Object.prototype.hasOwnProperty.call(operationBadges, source) ? operationBadges[source] : undefined;
  const SourceIcon = badge?.[0];
  const sourceName = badge ? t(badge[1]) : '';
  const displays = source === 'desktop' ? data.displays : undefined;
  const activity = <span className="cu-activity" data-testid="fast-activity" aria-hidden="true">
    {SourceIcon && <span className="cu-source" data-testid="fast-operation-source" data-source={source}>
      {displays ? <>
        <span className="cu-displays" data-testid="control-displays">
          {Array.from({length:Math.min(displays.count,4)},(_,i) =>
            <b key={i} data-pointer={displays.pointer===i} data-peek={displays.peek===i}/>)}
        </span>
        <span>{displays.peek == null ? '×'+displays.count : (displays.peek+1)+' / '+displays.count}</span>
      </> : <><SourceIcon size={13}/><span>{sourceName}</span></>}
    </span>}
    <i/><i/><i/>
  </span>;
  const meter = dictation?.recording && (
    <div className="cu-meter" data-compact={listening || !!draft || editingVoice} data-testid="computer-use-meter" aria-hidden="true">
      {dictation.levels.map((height, index) => <i key={index} style={{height: 3 + height * 29}}/>)}
    </div>
  );
  const mic = button(micLabel, startingMic || dictation?.processing ? <Loader2 size={17} className="animate-spin"/> :
    <><Mic size={17}/>{dictation?.recording && <MicOff size={17} className="cu-mic-off"/>}</>,
    toggleMic, !!startingMic || !!dictation?.processing || data.micBlocked || pending,
    dictation?.recording ? 'cu-record' : 'cu-mic', [data.realtime?.model,formatPaletteShortcut('Mod+D')].filter(Boolean).join(' · '));
  const stopButton = active && button(t('settings.computerUseStopPanel'),<Square size={12} fill="currentColor"/>,stop,false,'cu-stop',
    !data.realtime || !dictation ? t('settings.fastStopKeys') : undefined);
  const clear = button(t('settings.computerUseClear'),<Eraser size={15}/>,()=>{setError('');act({kind:'clear'});});
  const minimize = button(t(collapsed ? 'nav.expand' : 'app.minimizeWindow'),
    collapsed ? <ChevronDown size={16}/> : <ChevronUp size={16}/>,
    () => act({kind:collapsed ? 'expand' : 'collapse'}),false,'cu-minimize');
  const gripMenu = !data.approval && (pet.enabled || taskTools);
  const gripHelp = [pet.name, pet.enabled && t('settings.computerUseMotion'), pet.enabled && t('companion.playHint'),
    taskTools && t('settings.fastTaskTools'), gripMenu && 'Shift+F10'].filter(Boolean).join(' · ');
  const grip = <button ref={gripRef} className="cu-avatar" type="button"
    aria-label={t(pet.enabled?'companion.pet':'settings.computerUseMotion')} aria-expanded={gripMenu ? (pet.enabled ? pet.open : showTask) : undefined}
    aria-description={gripHelp} aria-keyshortcuts={gripMenu ? 'Shift+F10' : undefined}
    onContextMenu={event=>{
      if (!gripMenu) return;
      event.preventDefault();event.stopPropagation();
      if (pet.enabled) pet.setOpen(true); else toggleTask();
    }}
    onKeyDown={event=>{
      if(gripMenu && !event.repeat && (event.key==='ContextMenu'||(event.key==='F10'&&event.shiftKey))){
        event.preventDefault();
        if (pet.enabled) pet.setOpen(true); else toggleTask();
      }
    }}
    onClick={event=>{
      if(moved.current && event.detail!==0)return;
      pet.interact({type:'clicked',clickCount:event.detail});
      if(collapsed)act({kind:'expand'});
      else editor.current?.focus({preventScroll:true});
    }}
    onPointerEnter={()=>{if(pose==='idle')pet.interact({type:'hoverStarted'});}}
    onPointerLeave={()=>pet.interact({type:'hoverEnded'})}
    onPointerDown={event => {
      if (event.button !== 0 || !event.isPrimary) return;
      event.preventDefault();
      moved.current=false;
      const rect = root.current!.getBoundingClientRect();
      drag.current = {x:event.clientX - rect.x, y:event.clientY - rect.y, pointer:event.pointerId,
        downX:event.clientX,downY:event.clientY,moving:false};
      event.currentTarget.setPointerCapture(event.pointerId);
    }}
    onPointerMove={event => {
      if (drag.current?.pointer !== event.pointerId || !root.current) return;
      const start=drag.current;
      if(!start.moving && Math.hypot(event.clientX-start.downX,event.clientY-start.downY)<4)return;
      moved.current=true;
      pet.interact({type:'dragMoved',direction:event.clientX<start.downX?'left':'right'});
      if(!inline){
        if(!start.moving)act({kind:'drag'});
        start.moving=true;
        return;
      }
      start.moving=true;
      parked.current = {x:event.clientX - start.x + root.current.offsetWidth / 2, y:event.clientY - start.y};
      position();
    }} onLostPointerCapture={() => { if(drag.current?.moving)pet.interact({type:'dragEnded'});drag.current = null; }}>
    {pet.image}
  </button>;

  return <section ref={root} data-testid="computer-use-panel" aria-label={t('settings.computerUse')}
    data-pet={pet.enabled} data-pose={pose} data-compact={compact} data-detail={detail}
    data-hint={!!voiceHint} data-menu={pet.open} data-reduced={!!pet.reduced} data-voice={!!dictation?.recording}
    style={{'--cu-width':width+'px','--cu-voice':strength} as CSSProperties}
    data-collapsed={collapsed} data-inline={inline || undefined} data-busy={active} data-layout={layout}
    className="cu-panel" onPointerDown={clearEscape}
    onKeyDownCapture={event=>{if((pet.open || (showTask && !active)) && event.key==='Escape' &&
      !event.nativeEvent.isComposing && event.keyCode !== 229){
      event.preventDefault();event.stopPropagation();
      if (pet.open) pet.setOpen(false); else closeTask();
      gripRef.current?.focus({preventScroll:true});
    }}}>
    {pet.enabled && <div className="cu-perch">
      {listening && meter}
      {compact && !collapsed && mic}
      {grip}
      {minimize}
    </div>}
    <div className="cu-shell">
      <div className="cu-skin" aria-hidden="true"><div className="cu-glass"/></div>
      <div className="cu-bar">
        {!pet.enabled && grip}
        {sharing && <span className="cu-sharing" aria-description={shareHelp} role="status" data-testid="fast-live-sharing">
          <MonitorPlay size={14}/><span>{t('settings.fastLiveSharing')}</span>
        </span>}
        {collapsed ? <button type="button" className="cu-summary" onClick={() => act({kind:'expand'})} aria-label={t('settings.computerUseOpen')} aria-describedby={summaryId}>
          {working && !data.approval && !warning && !data.notice && !error ? activity : <strong aria-hidden>{status}</strong>}
          <span className="sr-only" id={summaryId}>{sourceName} {status}</span>
        </button> : <>
          <div className="cu-input" data-recording={!!dictation?.recording && !draft && !editingVoice}>
            {(!pet.enabled || !listening) && meter}
            <textarea ref={editor} aria-label={t('live.typeMessage')} rows={1} value={draft} dir="auto"
              aria-description={listening ? [liveStatus,data.realtime?.model].filter(Boolean).join(' · ') : undefined}
              placeholder={compact ? working ? '' : shortStatus : dictation?.recording ? '' : t('settings.computerUseTap')}
              onFocus={() => { if (compact || (data.realtime && dictation)) setEditingVoice(true); }}
              onBlur={event => {
                // Keep the mic and stop targets still during a click inside the bar.
                if (!root.current?.contains(event.relatedTarget)) setEditingVoice(false);
              }}
              onChange={event => {
                if(data.recovered && !event.target.value.trim()) {
                  act({kind:'clear',recoveryId:data.recovered.id});
                }
                if (submission.current) submission.current.recordingId = undefined;
                const recordingId = recording.current?.id ?? dictation?.id;
                if (recordingId && ((data.realtime && !liveCapture) || data.handsFree || recording.current?.continuous)) {
                  recording.current = null;
                  setStartingMic(undefined);
                  act({kind:'cancelDictation',id:recordingId});
                }
                setConsent(undefined);setDraft(event.target.value);
              }}
              onKeyDown={event => {
                if (event.key !== 'Enter' || event.shiftKey || event.nativeEvent.isComposing || event.keyCode === 229 || event.repeat) return;
                event.preventDefault(); void send(draft);
              }}/>
            {compact && working && activity}
          </div>
          {showPen && <button type="button" className="cu-button" aria-label={t('settings.fastDrawing')}
            data-testid="fast-draw" aria-pressed={pinned} disabled={launchingPen} onClick={()=>void draw()}>
            {launchingPen ? <Loader2 size={16} className="animate-spin"/> : <PencilLine size={16}/>}
          </button>}
          {data.canRecall && !draft && !active && button(t('settings.fastContinue'),<History size={16}/>,()=>act({kind:'recall'}),!ready,'cu-recall')}
          {(!pet.enabled || !compact) && mic}
          {draft.trim() && !rebindKey && button(t('chat.send'), pending ? <Loader2 size={17} className="animate-spin"/> : <ArrowUp size={18} strokeWidth={2.4}/>,
            () => void send(draft), !ready, 'cu-send')}
        </>}
        {canClear && !collapsed && clear}
        {showStopKeys && <kbd aria-hidden="true" className="cu-stop-keys" data-armed={escapeArmed}
          data-testid="fast-stop-keys">Esc ×{escapeArmed ? 1 : 2}</kbd>}
        {stopButton}
        {!pet.enabled && minimize}
        {collapsed && !active && button(t('common.close'),<X size={15}/>,()=>act({kind:'close'}))}
      </div>
      {displayTools && <div className="cu-task" data-testid="fast-task-controls"
        ref={taskControls} tabIndex={-1} role="group" aria-label={t('settings.fastTaskTools')}>
        {showTask && <div className="cu-task-row cu-task-header">
          <strong>{t('settings.fastTaskTools')}</strong>
          <button type="button" onClick={toggleTask}>{t('common.close')}</button>
        </div>}
        {offer && !active && <div className="cu-task-offer">
          <span>{t('settings.fastTaskScope')}</span>
          <button type="button" data-testid={rebindKey?'fast-task-rebind':'fast-task-direct'} disabled={!ready}
            onClick={()=>void send(draft,undefined,'direct')}>{t('settings.fastTaskStart')}</button>
        </div>}
        {showTask && !offer && !rebindKey && data.workflowAvailable && !active && !hasTask && <>
          {(!lookup || allowFollowup) && <label className="cu-task-row">
            <input type="checkbox" checked={allowFollowup} data-testid="fast-task-opt-in"
              onChange={e=>{setAllowFollowup(e.target.checked);setConsent(undefined);}}/>
            {t('settings.fastTaskFollow')}
          </label>}
          {lookup ? <p data-testid="fast-lookup-hint">{t('settings.fastLookupScope')}</p>
            : allowFollowup && <p>{t('settings.fastTaskScope')}</p>}
          {consent && <div className="cu-task-row" role="group" aria-label={t(lookup ? 'settings.fastLookupScope' : 'settings.fastTaskScope')}>
            <button type="button" onClick={()=>{setConsent(undefined);setAllowFollowup(false);}}>{t('common.cancel')}</button>
            <button type="button" data-testid={lookup ? 'fast-lookup-send' : 'fast-task-confirm'} className="cu-task-accept" disabled={!ready}
              onClick={()=>void send(draft,undefined,lookup ? 'lookup' : 'reviewed')}>{t(lookup ? 'chat.send' : 'settings.fastTaskStart')}</button>
          </div>}
        </>}
        {workflow && (hasTask || showTask || showOutcome) && <div className="cu-task-row" role="status" data-testid="fast-task-status">
          <span>{t(({
            queued:'chat.taskRunQueued',running:'chat.taskRunRunning',ready:'settings.fastTaskReady',
            paused:'settings.fastTaskPaused',blocked:'settings.fastTaskBlocked',done:'chat.taskRunCompleted',
            cancelled:'chat.taskRunCancelled',expired:'settings.fastTaskExpired',
          } as const)[workflow.state])} {workflow.totalSteps!==undefined && workflow.matchedSteps!==undefined
            ? <span className="font-mono tabular-nums">{workflow.matchedSteps}/{workflow.totalSteps}</span>
            : hasTask && t('settings.fastTaskLeft',{count:workflow.remaining})}
            {workflow.reason==='connection_interrupted' && <> {t('settings.fastConnectionLost')}</>}
            {hasTask && workflow.expiresAt && <time className="ml-2 font-mono tabular-nums" dateTime={new Date(workflow.expiresAt*1000).toISOString()}>
              {t('settings.fastTaskUntil',{time:new Date(workflow.expiresAt*1000).toLocaleTimeString([],{hour:'2-digit',minute:'2-digit'})})}
            </time>}</span>
          {hasTask && <>
            {workflow.state==='paused' && (workflow.reason==='no_progress'||workflow.reason==='connection_interrupted') ?
              <button type="button" onClick={()=>act({kind:'workflow',action:'retry',id:workflow.id})}>{t('common.retry')}</button> :
              workflow.state==='paused' ?
                <button type="button" onClick={()=>act({kind:'workflow',action:'resume',id:workflow.id})}>{t('taskCenter.resume')}</button> :
                <button type="button" onClick={()=>act({kind:'workflow',action:'pause',id:workflow.id})}>{t('taskCenter.pause')}</button>}
            <button type="button" onClick={()=>act({kind:'workflow',action:'cancel',id:workflow.id})}>{t('chat.stop')}</button>
          </>}
        </div>}
        {showTask && data.annotationAvailable && data.workspaceId && data.annotations?.enabled && <>
          <div className="cu-task-row"><strong>{t('settings.fastDrawing')}</strong>
            {!!data.annotations.displays.length && <button type="button" onClick={()=>act({kind:'annotation',workspace:data.workspaceId!,action:'dismiss',displayIndex:0})}>{t('common.clearAll')}</button>}
          </div>
          {!data.annotations.displays.length && <p>{t('settings.fastDrawingHint')}</p>}
          {data.annotations.displays.map(display=><div className="cu-task-row" key={display.index}>
            <span>{t('settings.fastDrawingCount',{display:display.index+1,count:display.count})}</span>
            {(['undo','redo','clear'] as const).map(action=><button type="button" key={action}
              onClick={()=>act({kind:'annotation',workspace:data.workspaceId!,action,displayIndex:display.index})}
              aria-label={t(action==='undo'?'common.undo':action==='redo'?'settings.fastDrawingRedo':'common.clear')}>
              {action==='undo'?<Undo2 size={14}/>:action==='redo'?<Redo2 size={14}/>:<Eraser size={14}/>}
            </button>)}
          </div>)}
        </>}
      </div>}
      {voiceHint && <span className="sr-only" role="status" data-testid="fast-voice-preview">{voiceHint}</span>}
      {!collapsed && data.realtime && dictation && !nativeControl && !data.review && !data.notice && !error && <div className={warning || !dictation.recording ? 'cu-state' : 'sr-only'} data-testid="fast-voice-status">
        <span role="status">{liveStatus}{!warning && <> · {data.realtime.model}</>}</span>
      </div>}
      {!collapsed && data.review && <div className="cu-approval"><ApprovalDialog request={data.review} embedded/></div>}
      {nativeControl}
      {!collapsed && !nativeControl && !data.review && !data.notice && !error && (working || discarded || data.approval) && <div data-testid="fast-progress" className={data.approval || (discarded && !compact) ? 'cu-state' : 'sr-only'}>
        <span role="status">{sourceName && !data.approval ? sourceName+' · ' : ''}{status}</span>
      </div>}
      {!collapsed && (error || data.notice) && <div role="alert" className="cu-notice">{error || data.notice}</div>}
    </div>
    {pet.menu}
  </section>;
}
