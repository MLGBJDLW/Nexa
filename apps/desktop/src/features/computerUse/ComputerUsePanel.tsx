import { invoke } from '@tauri-apps/api/core';
import { memo, useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import Markdown from 'react-markdown';
import {
  ArrowUp, ArrowUpRight, AudioLines, ChevronDown, ChevronUp, Ellipsis, Eraser, Image as ImageIcon,
  Loader2, Mic, MicOff, Monitor, PhoneOff, Settings2, Square, X, Zap,
} from 'lucide-react';
import { useTranslation } from '../../i18n';
import { formatPaletteShortcut } from '../../lib/shortcuts';
import type { ComputerPanelAction, ComputerPanelCommand, ComputerPanelView } from './panel';
import { PanelAvatar } from './PanelAvatar';
import { GestureTrail } from './GestureTrail';
import './computerUsePanel.css';

type Props = {
  view: ComputerPanelView;
  dispatch: (action: ComputerPanelAction) => Promise<void>;
  nativeControl?: ReactNode;
  inline?: boolean;
};

/** Only report intrinsic content height. A WebView's current height is the
 * previous result, and using it as an input would cause a resize loop. */
function useFitPanel(node: RefObject<HTMLElement | null>, owner: string, collapsed: boolean, inline?: boolean) {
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
      try { await invoke('fit_computer_use_panel_cmd', {owner, collapsed, height:last}); }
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
  }, [node, owner, collapsed, inline]);
}

// Never load remote images or navigate the native control surface from the
// assistant's answer. Rich media and full links are available in the chat.
const Answer = memo(function Answer({text}: {text: string}) {
  return <Markdown skipHtml allowedElements={['p','strong','em','code','pre','ul','ol','li','br','blockquote','h1','h2','h3','h4']} unwrapDisallowed>
    {text}
  </Markdown>;
});

export function ComputerUsePanel({view, dispatch, nativeControl, inline}: Props) {
  const {t} = useTranslation();
  const {data, collapsed, owner} = view;
  const summaryId = useId();
  const root = useRef<HTMLElement>(null);
  const editor = useRef<HTMLTextAreaElement>(null);
  const answer = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const [draft, setDraft] = useState('');
  const [error, setError] = useState('');
  const [menu, setMenu] = useState(false);
  const [pending, setPending] = useState(false);
  const [startingMic, setStartingMic] = useState<string>();
  const submission = useRef<{id:string; text:string; epoch:string; recordingId?:string} | null>(null);
  const recording = useRef<{id:string; epoch:string; empty:boolean; continuous:boolean} | null>(null);
  const drag = useRef<{x:number; y:number; pointer:number} | null>(null);
  const parked = useRef<{x:number; y:number} | null>(null);
  const {dictation, voiceId, screenshotId} = data;
  const voiceMicBlocked = data.voiceBusy || data.voiceStatus === 'voiceOff' || data.voiceStatus === 'stopping';
  const liveMic = !!voiceId && !data.muted && !voiceMicBlocked;
  const active = !!(data.busy || voiceId || data.voiceBusy || dictation || startingMic || pending || data.handsFree);
  const ready = data.canSend && !pending && !dictation && !startingMic;
  useFitPanel(root, owner, collapsed, inline);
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
    setPending(true); setError(''); setMenu(false);
    follow.current = true;
    try { await dispatch({kind:'submit',id,text,voiceId,screenshotId,recordingId,epoch:data.epoch}); }
    catch (cause) {
      if (submission.current?.id !== id) return;
      if (recordingId) act({kind:'cancelDictation',id:recordingId});
      setError(String(cause)); setPending(false); submission.current = null;
    }
  }, [ready, voiceId, screenshotId, data.epoch, dispatch, act]);
  useEffect(() => {
    const submitted = submission.current;
    if (!submitted || data.response?.id !== submitted.id) return;
    if (data.response.accepted) setDraft(current => current === submitted.text ? '' : current);
    submission.current = null;
    setPending(false);
    if (!data.response.listenAgain) return;
    if (submitted.recordingId && submitted.epoch === data.epoch && draft === submitted.text &&
        !collapsed && !data.micBlocked && data.handsFree && data.canSend && !dictation && !voiceId && !screenshotId) {
      startMic(true,submitted.id);
    } else act({kind:'cancelDictation',id:submitted.id});
  }, [data.response, data.epoch, data.micBlocked, data.handsFree, data.canSend, collapsed, draft, dictation, voiceId, screenshotId, act, startMic]);
  useEffect(() => {
    const session = recording.current;
    const result = data.transcript;
    if (!session || !result || session.id !== result.id || dictation) return;
    recording.current = null;
    if (session.epoch !== data.epoch || collapsed || !result.text) return;
    const separator = draft && !/[\s\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]$/u.test(draft) ? ' ' : '';
    const next = draft + separator + result.text;
    setDraft(next);
    if (session.empty && !draft && !screenshotId && result.auto) void send(next,result.id);
    else {
      if (data.handsFree) act({kind:'cancelDictation',id:result.id});
      editor.current?.focus();
    }
  }, [data.transcript, data.epoch, data.handsFree, dictation, collapsed, draft, screenshotId, send, act]);

  const stop = useCallback(() => {
    const dictationId = recording.current?.id ?? dictation?.id;
    recording.current = null;
    setStartingMic(undefined);
    if (submission.current) submission.current.recordingId = undefined;
    act({kind:'stop', runId:data.runId, launchId:submission.current?.id, voiceId, dictationId});
  }, [act, data.runId, voiceId, dictation?.id]);
  const toggleMic = useCallback(() => {
    if (voiceId) {
      if (!voiceMicBlocked) act({kind:'setMute',voiceId,muted:!data.muted});
      return;
    }
    if (collapsed || data.micBlocked || dictation?.processing || startingMic || pending) return;
    if (dictation) { act({kind:'finishDictation', id:dictation.id}); return; }
    setMenu(false);
    startMic(!draft);
  }, [act, voiceId, voiceMicBlocked, data.muted, data.micBlocked, startMic, startingMic, collapsed, dictation, pending, draft]);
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
      if (menu) { setMenu(false); editor.current?.focus(); return; }
      if (active && now - escape.current <= 1000) {
        event.preventDefault(); stop(); escape.current = -Infinity;
      } else if (!active && !collapsed) act({kind:'collapse'});
      escape.current = now;
    };
    window.addEventListener('keydown',key);
    return () => window.removeEventListener('keydown',key);
  }, [act, collapsed, active, stop, toggleMic, menu, inline]);
  useLayoutEffect(() => {
    if (collapsed) { setMenu(false); recording.current = null; setStartingMic(undefined); }
    else if (!voiceId) editor.current?.focus({preventScroll:true});
  }, [collapsed,voiceId]);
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
  }, [draft, collapsed, data.dictation?.partial, data.heard]);
  useLayoutEffect(() => {
    const node = answer.current;
    if (node && follow.current) node.scrollTop = node.scrollHeight;
  }, [data.reply, collapsed]);

  const micLabel = voiceId ? t(data.muted ? 'live.unmuteMic' : 'live.muteMic')
    : t(dictation?.recording ? 'voice.stopRecording' : data.continuous && !draft ? 'settings.computerUseContinuous' : 'voice.startRecording');
  const voiceStatus = data.voiceStatus ? t(`live.${data.voiceStatus}`) : undefined;
  const replyReady = data.replyReady ?? !!data.reply;
  const setupVoice = data.voiceAvailability === 'setup';
  const loadingVoice = data.voiceAvailability === 'loading';
  const status = dictation?.recording ? t(data.handsFree ? 'settings.computerUseContinuous' : 'live.listening') : dictation?.processing ? t('live.analyzing')
    : data.approval ? t('settings.toolApproval') : data.voiceBusy ? voiceStatus ?? t('live.connecting')
    : data.path?.length ? t(data.path[data.path.length-1] === 'highlight' ? 'chat.computerUseGuiding' : 'chat.computerUseWaiting')
    : voiceStatus ? voiceStatus
    : data.busy || pending ? t('chat.thinking') : voiceId ? t(data.muted ? 'live.micMuted' : 'live.listening')
    : replyReady ? t('settings.computerUseReplyReady') : 'Nexa';
  const pose = data.approval ? 'waitingForApproval' : data.notice || error ? 'failed'
    : nativeControl || data.path?.length ? 'runningTool' : data.busy || pending ? 'thinking' : dictation || voiceId ? 'waitingForUser'
    : replyReady ? 'succeeded' : 'idle';
  const button = (name:string, icon:ReactNode, onClick:()=>void, disabled=false, tone='', help=name) => (
    <button type="button" title={help} aria-label={name} className={`cu-button ${tone}`} onClick={onClick} disabled={disabled}>{icon}</button>
  );
  const mic = button(micLabel, startingMic || dictation?.processing ? <Loader2 size={17} className="animate-spin"/> :
    voiceId && data.muted ? <MicOff size={17}/> : <Mic size={17}/>, toggleMic,
    !!startingMic || !!dictation?.processing || (voiceId ? voiceMicBlocked : data.micBlocked || pending), liveMic || dictation?.recording ? 'cu-record' : '',
    micLabel + ' · ' + formatPaletteShortcut('Mod+D'));
  const stopButton = active && button(t('settings.computerUseStopPanel'),<Square size={12} fill="currentColor"/>,stop,false,'cu-stop');
  const clear = button(t('settings.computerUseClear'),<Eraser size={15}/>,()=>{setError('');act({kind:'clear'});});
  const chat = button(t('nav.chat'),<ArrowUpRight size={16}/>,()=>act({kind:'chat'}));
  const cost = t('settings.computerUseCost');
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
    <PanelAvatar pet={data.pet} state={pose} fast={data.fast}/>
    {data.fast && <span className="cu-bolt" title={cost}><Zap size={10} fill="currentColor"/></span>}
  </span>;

  return <section ref={root} data-testid="computer-use-panel" aria-label={t('settings.computerUse')}
    data-collapsed={collapsed} data-inline={inline || undefined} data-busy={active}
    className="cu-panel" onPointerDown={() => { escape.current = -Infinity; }}>
    <div className="cu-shell">
      <div className="cu-bar">
        {grip}
        {collapsed ? <button type="button" className="cu-summary" onClick={() => act({kind:'expand'})} aria-label={t('settings.computerUseOpen')} aria-describedby={summaryId}>
          <strong id={summaryId}>{status}</strong>
          {data.sharing && <span><Monitor size={12}/> {t('live.screen')}</span>}
        </button> : <>
          <textarea ref={editor} aria-label={t('live.typeMessage')} rows={1} value={draft} dir="auto"
            placeholder={dictation?.partial || data.heard || (voiceId && !data.canSend ? t('live.textUnavailable') : t('settings.computerUseTap'))}
            onChange={event => {
              if (submission.current) submission.current.recordingId = undefined;
              const recordingId = recording.current?.id ?? dictation?.id;
              if (recordingId && (data.handsFree || recording.current?.continuous)) {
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
          {data.plan && <span className="cu-plan">{t('chat.planLabel')}</span>}
          {screenshotId
            ? button(t('live.preview'), <ImageIcon size={17}/>, () => act({kind:'source'}), pending || data.busy || !!dictation, 'cu-attached')
            : !voiceId && !active && button(t('settings.computerUseCapture'), <Monitor size={17}/>, () => act({kind:'source'}))}
          {mic}
          {draft.trim() && button(t('chat.send'), pending ? <Loader2 size={17} className="animate-spin"/> : <ArrowUp size={18} strokeWidth={2.4}/>,
            () => void send(draft), !ready, 'cu-send')}
        </>}
        {collapsed && voiceId && mic}
        {stopButton}
        {!collapsed && <button type="button" aria-label={t('common.moreOptions')} title={t('common.moreOptions')}
          className="cu-button cu-more" aria-expanded={menu} onClick={() => setMenu(!menu)}><Ellipsis size={18}/></button>}
        {button(t(collapsed ? 'nav.expand' : 'app.minimizeWindow'), collapsed ? <ChevronDown size={16}/> : <ChevronUp size={16}/>,
          () => act({kind:collapsed ? 'expand' : 'collapse'}),false,'cu-minimize')}
        {collapsed && !active && button(t('common.close'),<X size={15}/>,()=>act({kind:'close'}))}
      </div>
      {nativeControl}
      {!collapsed && <>
        {(active || data.approval || screenshotId) && <div className="cu-state">
          {screenshotId && <>
            <ImageIcon size={13}/><span>{t('chat.captureScreen')}</span>
            {button(t('chat.removeAttachment'), <X size={13}/>, () => act({kind:'detach',screenshotId}), pending || !!dictation)}
          </>}
          {(active || data.approval) && <>{!nativeControl && !!data.path?.length ? <GestureTrail path={data.path}/>
            : <span className={dictation?.recording || liveMic ? 'cu-wave' : 'cu-dots'} aria-hidden><i/><i/><i/><i/><i/></span>}
            <span role="status">{status}</span></>}
          {data.sharing && <span className="cu-sharing"><Monitor size={12}/> {t('live.screen')} · {data.frames}</span>}
          <span className="cu-filler"/>
          {voiceId && button(t('live.stopVoice'),<PhoneOff size={14}/>,()=>act({kind:'endVoice',voiceId}),data.voiceBusy)}
          {data.fast && <span className="cu-cost" title={cost}>{t('settings.computerUseCostShort')}</span>}
          {data.approval && chat}
        </div>}
        {(error || data.notice) && <div role="alert" className="cu-notice">{error || data.notice}
          {!active && data.notice === t('settings.computerUseSpeechSetup') &&
            <button type="button" onClick={() => act({kind:'settings',section:'dictation'})}>{t('settings.speechToText')}<ArrowUpRight size={12}/></button>}
        </div>}
        {menu && <div className="cu-menu" data-testid="computer-use-actions">
          <div className="cu-menu-head"><strong>{data.model || 'Nexa'}</strong>
            <span title={data.fast ? cost : undefined}>{t(data.fast ? 'settings.computerUseFast' : 'settings.computerUseStandard')}</span>
            {button(t('common.close'),<X size={16}/>,()=>act({kind:'close'}),active)}
          </div>
          {data.fast && <p className="cu-cost">{cost}</p>}
          {data.busy && !voiceId && data.runTokens != null && Number.isSafeInteger(data.runTokens) && data.runTokens > 0 &&
            <p className="cu-usage" data-testid="computer-use-usage">{t('chat.contextUsageLive')} · {data.runTokens.toLocaleString()} {t('chat.tokensLabel')}</p>}
          <div className="cu-menu-actions">
            {!voiceId && <button type="button" disabled={active || !!screenshotId || (!setupVoice && data.voiceAvailability !== 'ready')}
              aria-busy={loadingVoice}
              onClick={() => { setMenu(false);act(setupVoice ? {kind:'settings',section:'voice'} : {kind:'startVoice'}); }}>
              <AudioLines size={17}/>{t(loadingVoice ? 'common.loading' : setupVoice ? 'live.duplexModels' : 'live.startVoice')}</button>}
            <button type="button" onClick={() => act({kind:'chat'})}><ArrowUpRight size={17}/>{t('nav.chat')}</button>
            <button type="button" disabled={active} onClick={() => act({kind:'settings'})}><Settings2 size={16}/>{t('settings.title')}</button>
          </div>
          {!data.reply && !data.approval && <button className="cu-clear" onClick={() => { setMenu(false);act({kind:'clear'}); }}>
            <Eraser size={14}/>{t('settings.computerUseClear')}</button>}
        </div>}
      </>}
    </div>
    {!collapsed && !menu && data.reply && <div className="cu-response">
      <div className="cu-answer" data-testid="computer-use-reply" ref={answer}
        dir="auto" aria-live={data.busy ? 'off' : 'polite'} onScroll={event => {
          const node = event.currentTarget;
          follow.current = node.scrollHeight - node.scrollTop - node.clientHeight < 24;
        }}><Answer text={data.reply}/></div>
      <div className="cu-reply-buttons">{clear}{chat}</div>
    </div>}
  </section>;
}
