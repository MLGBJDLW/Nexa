import { ApprovalDialog } from '../../components/chat/ApprovalDialog';
import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { ArrowUp, ChevronDown, ChevronUp, Eraser, Loader2, Mic, MicOff, Square, X } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { formatPaletteShortcut } from '../../lib/shortcuts';
import type { ComputerPanelAction, ComputerPanelCommand, ComputerPanelView, SpeechStatus } from './panel';
import { PanelAvatar } from './PanelAvatar';
import { GestureTrail } from './GestureTrail';
import './computerUsePanel.css';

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
  layout: 'idle' | 'listening' | 'expanded' | 'review', inline?: boolean) {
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
      try { await invoke('fit_computer_use_panel_cmd', {owner, collapsed, layout, height:last}); }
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
  }, [node, owner, collapsed, layout, inline]);
}

export function ComputerUsePanel({view, dispatch, nativeControl, inline}: Props) {
  const {t} = useTranslation();
  const {data, collapsed, owner} = view;
  const summaryId = useId();
  const root = useRef<HTMLElement>(null);
  const editor = useRef<HTMLTextAreaElement>(null);
  const [draft, setDraft] = useState('');
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const [editingVoice, setEditingVoice] = useState(false);
  const [startingMic, setStartingMic] = useState<string>();
  const submission = useRef<{id:string; text:string; epoch:string; recordingId?:string} | null>(null);
  const recording = useRef<{id:string; epoch:string; empty:boolean; continuous:boolean} | null>(null);
  const drag = useRef<{x:number; y:number; pointer:number} | null>(null);
  const parked = useRef<{x:number; y:number} | null>(null);
  const {dictation} = data;
  const active = !!(data.busy || dictation || startingMic || pending || data.handsFree);
  const liveCapture = data.realtime?.textInput && dictation?.recording ? dictation.id : undefined;
  const ready = data.canSend && !pending && (!dictation || !!liveCapture) && !startingMic;
  const warning = data.realtime?.unconfirmed || (data.realtime?.speech && data.realtime.speech !== 'understanding');
  const listening = !collapsed && !!data.realtime && !!dictation?.recording && !editingVoice && !draft &&
    !nativeControl && !warning && !data.review && !data.approval && !data.notice && !error;
  const layout = data.review ? 'review' : listening ? 'listening'
    : nativeControl || warning || data.notice || error || draft.length > 24 || draft.includes('\n') ? 'expanded' : 'idle';
  useFitPanel(root, owner, collapsed, layout, inline);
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
      setError(String(cause));
    });
  }, [data.epoch, dispatch]);
  const startMic = useCallback((empty:boolean, after?:string) => {
    const id = crypto.randomUUID();
    const continuous = !!data.continuous && empty;
    recording.current = {id,epoch:data.epoch,empty,continuous};
    setStartingMic(id);
    act({kind:'startDictation',id,continuous,after});
  }, [act,data.continuous,data.epoch]);
  useLayoutEffect(() => {
    if (startingMic && (dictation?.id === startingMic || data.transcript?.id === startingMic ||
        data.micBlocked || data.notice || recording.current?.epoch !== data.epoch)) {
      setStartingMic(undefined);
    }
  }, [startingMic,dictation?.id,data.transcript?.id,data.micBlocked,data.notice,data.epoch]);
  const send = useCallback(async (text: string, recordingId?:string) => {
    if (!text.trim() || !ready || submission.current) return;
    const id = crypto.randomUUID();
    submission.current = {id,text,epoch:data.epoch,recordingId};
    setPending(true); setError('');
    try {
      await dispatch(liveCapture ? {kind:'liveText',id,text,captureId:liveCapture,epoch:data.epoch}
        : {kind:'submit',id,text,recordingId,epoch:data.epoch});
    }
    catch (cause) {
      if (submission.current?.id !== id) return;
      if (recordingId) act({kind:'cancelDictation',id:recordingId});
      setError(String(cause)); setPending(false); submission.current = null;
    }
  }, [ready, liveCapture, data.epoch, dispatch, act]);
  useEffect(() => {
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
    if (submission.current) submission.current.recordingId = undefined;
    act({kind:'stop', runId:data.runId, launchId:submission.current?.id, dictationId});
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
  const escape = useRef(-Infinity);
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (event.repeat || event.isComposing || event.keyCode === 229 || event.defaultPrevented ||
          event.altKey || event.shiftKey || (inline && (!(event.target instanceof Node) || !root.current?.contains(event.target)))) return;
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'd') {
        event.preventDefault(); toggleMic(); return;
      }
      if (event.key !== 'Escape') return;
      const now = performance.now();
      if (active && (data.realtime && (dictation || startingMic) || now - escape.current <= 1000)) {
        event.preventDefault(); stop(); escape.current = -Infinity;
      } else if (!active && !collapsed) act({kind:'collapse'});
      escape.current = now;
    };
    window.addEventListener('keydown',key);
    return () => window.removeEventListener('keydown',key);
  }, [act, collapsed, active, stop, toggleMic, inline, data.realtime, dictation, startingMic]);
  useLayoutEffect(() => {
    if (collapsed) { recording.current = null; setStartingMic(undefined); }
    else editor.current?.focus({preventScroll:true});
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
  const status = dictation?.recording ? t(data.handsFree ? 'settings.computerUseContinuous' : 'live.listening')
    : dictation?.processing ? t('live.analyzing')
    : data.approval ? t('settings.toolApproval')
    : data.path?.length && data.path[data.path.length-1] === 'highlight' ? t('chat.computerUseGuiding')
    : data.busy || pending ? t('chat.computerUseOperating') : 'Nexa';
  const pose = data.approval ? 'waitingForApproval' : data.notice || error ? 'failed'
    : nativeControl || data.path?.length ? 'runningTool' : data.busy || pending ? 'thinking' : dictation ? 'waitingForUser' : 'idle';
  const button = (name:string, icon:ReactNode, onClick:()=>void, disabled=false, tone='', help=name) => (
    <button type="button" title={help} aria-label={name} className={`cu-button ${tone}`} onClick={onClick} disabled={disabled}>{icon}</button>
  );
  const mic = button(micLabel, startingMic || dictation?.processing ? <Loader2 size={17} className="animate-spin"/> :
    <><Mic size={17}/>{dictation?.recording && <MicOff size={17} className="cu-mic-off"/>}</>,
    toggleMic, !!startingMic || !!dictation?.processing || data.micBlocked || pending,
    dictation?.recording ? 'cu-record' : 'cu-mic', [micLabel,data.realtime?.model,formatPaletteShortcut('Mod+D')].filter(Boolean).join(' · '));
  const stopButton = active && button(t('settings.computerUseStopPanel'),<Square size={12} fill="currentColor"/>,stop,false,'cu-stop');
  const clear = button(t('settings.computerUseClear'),<Eraser size={15}/>,()=>{setError('');act({kind:'clear'});});
  const grip = <span className="cu-avatar" title={t('settings.computerUseMotion')}
    onPointerDown={event => {
      if (event.button !== 0 || !event.isPrimary) return;
      event.preventDefault();
      if (!inline) { act({kind:'drag'}); return; }
      const rect = root.current!.getBoundingClientRect();
      drag.current = {x:event.clientX - rect.x, y:event.clientY - rect.y, pointer:event.pointerId};
      event.currentTarget.setPointerCapture(event.pointerId);
    }}
    onPointerMove={event => {
      if (drag.current?.pointer !== event.pointerId || !root.current) return;
      parked.current = {x:event.clientX - drag.current.x + root.current.offsetWidth / 2, y:event.clientY - drag.current.y};
      position();
    }} onLostPointerCapture={() => { drag.current = null; }}>
    <PanelAvatar pet={data.pet} state={pose}/>
  </span>;

  return <section ref={root} data-testid="computer-use-panel" aria-label={t('settings.computerUse')}
    data-collapsed={collapsed} data-inline={inline || undefined} data-busy={active} data-layout={layout}
    className="cu-panel" onPointerDown={() => { escape.current = -Infinity; }}>
    <div className="cu-shell">
      <div className="cu-bar">
        {grip}
        {collapsed ? <button type="button" className="cu-summary" onClick={() => act({kind:'expand'})} aria-label={t('settings.computerUseOpen')} aria-describedby={summaryId}>
          <strong id={summaryId}>{status}</strong>
        </button> : <>
          <div className="cu-input" data-recording={!!dictation?.recording && !draft && !editingVoice}>
            {dictation?.recording && <div className="cu-meter" data-compact={listening || !!draft || editingVoice} data-testid="computer-use-meter" aria-hidden="true">
              {dictation.levels.map((height, index) => <i key={index} style={{height: 3 + height * 29}}/>)}
            </div>}
            <textarea ref={editor} aria-label={t('live.typeMessage')} rows={1} value={draft} dir="auto"
              title={listening ? [t('live.typeMessage'),liveStatus,data.realtime?.model].join(' · ') : undefined}
              placeholder={listening ? t('live.listening') : dictation?.recording ? '' : t('settings.computerUseTap')}
              onFocus={() => { if (data.realtime && dictation) setEditingVoice(true); }}
              onBlur={event => {
                // Keep the mic and stop targets still during a click inside the bar.
                if (!root.current?.contains(event.relatedTarget)) setEditingVoice(false);
              }}
              onChange={event => {
                if (submission.current) submission.current.recordingId = undefined;
                const recordingId = recording.current?.id ?? dictation?.id;
                if (recordingId && ((data.realtime && !liveCapture) || data.handsFree || recording.current?.continuous)) {
                  recording.current = null;
                  setStartingMic(undefined);
                  act({kind:'cancelDictation',id:recordingId});
                }
                setDraft(event.target.value);
              }}
              onKeyDown={event => {
                if (event.key !== 'Enter' || event.shiftKey || event.nativeEvent.isComposing || event.keyCode === 229 || event.repeat) return;
                event.preventDefault(); void send(draft);
              }}/>
          </div>
          {data.plan && <span className="cu-plan">{t('chat.planLabel')}</span>}
          {mic}
          {draft.trim() && button(t('chat.send'), pending ? <Loader2 size={17} className="animate-spin"/> : <ArrowUp size={18} strokeWidth={2.4}/>,
            () => void send(draft), !ready, 'cu-send')}
        </>}
        {stopButton}
        {button(t(collapsed ? 'nav.expand' : 'app.minimizeWindow'), collapsed ? <ChevronDown size={16}/> : <ChevronUp size={16}/>,
          () => act({kind:collapsed ? 'expand' : 'collapse'}),false,'cu-minimize')}
        {collapsed && !active && button(t('common.close'),<X size={15}/>,()=>act({kind:'close'}))}
      </div>
      {!collapsed && data.realtime && dictation && !nativeControl && !data.review && !data.notice && !error && <div className={warning || !dictation.recording ? 'cu-state' : 'sr-only'} data-testid="fast-voice-status">
        <span role="status" title={data.realtime.model}>{liveStatus}{!warning && <> · {data.realtime.model}</>}</span>
      </div>}
      {!collapsed && data.review && <div className="cu-approval"><ApprovalDialog request={data.review} embedded/></div>}
      {nativeControl}
      {!collapsed && !nativeControl && !data.review && !data.notice && !error && (data.busy || pending || data.approval) && <div className={data.approval || data.path?.includes('highlight') ? 'cu-state' : 'sr-only'}>
        {!!data.path?.length && <GestureTrail path={data.path}/>}
        <span role="status">{status}</span>
        {data.path?.includes('highlight') && clear}
      </div>}
      {!collapsed && (error || data.notice) && <div role="alert" className="cu-notice">{error || data.notice}</div>}
    </div>
  </section>;
}
