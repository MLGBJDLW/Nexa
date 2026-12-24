import { invoke } from '@tauri-apps/api/core';
import { memo, useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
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
  const root = useRef<HTMLElement>(null);
  const editor = useRef<HTMLTextAreaElement>(null);
  const answer = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const [draft, setDraft] = useState('');
  const [error, setError] = useState('');
  const [menu, setMenu] = useState(false);
  const [pending, setPending] = useState(false);
  const submission = useRef<{id:string; text:string} | null>(null);
  const recording = useRef<{id:string; epoch:string; empty:boolean} | null>(null);
  const drag = useRef<{x:number; y:number; pointer:number} | null>(null);
  const parked = useRef<{x:number; y:number} | null>(null);
  const {dictation, voiceId, screenshotId} = data;
  const active = !!(data.busy || voiceId || data.voiceBusy || dictation || pending);
  const ready = data.canSend && !pending && !dictation;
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
    void dispatch({...command, epoch:data.epoch}).catch(cause => setError(String(cause)));
  }, [data.epoch, dispatch]);
  const send = useCallback(async (text: string) => {
    if (!text.trim() || !ready || submission.current) return;
    const id = crypto.randomUUID();
    submission.current = {id,text};
    setPending(true); setError(''); setMenu(false);
    follow.current = true;
    try { await dispatch({kind:'submit',id,text,voiceId,screenshotId,epoch:data.epoch}); }
    catch (cause) {
      if (submission.current?.id !== id) return;
      setError(String(cause)); setPending(false); submission.current = null;
    }
  }, [ready, voiceId, screenshotId, data.epoch, dispatch]);
  useEffect(() => {
    const submitted = submission.current;
    if (!submitted || data.response?.id !== submitted.id) return;
    if (data.response.accepted) setDraft(current => current === submitted.text ? '' : current);
    submission.current = null;
    setPending(false);
  }, [data.response]);
  useEffect(() => {
    const session = recording.current;
    const result = data.transcript;
    if (!session || !result || session.id !== result.id || dictation) return;
    recording.current = null;
    if (session.epoch !== data.epoch || collapsed || !result.text) return;
    const separator = draft && !/[\s\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]$/u.test(draft) ? ' ' : '';
    const next = draft + separator + result.text;
    setDraft(next);
    if (session.empty && !draft && !screenshotId && result.auto) void send(next);
    else editor.current?.focus();
  }, [data.transcript, data.epoch, dictation, collapsed, draft, screenshotId, send]);

  const stop = useCallback(() => {
    recording.current = null;
    act({kind:'stop', runId:data.runId, launchId:submission.current?.id, voiceId, dictationId:dictation?.id});
  }, [act, data.runId, voiceId, dictation?.id]);
  const toggleMic = useCallback(() => {
    if (voiceId) { act({kind:'setMute',voiceId,muted:!data.muted}); return; }
    if (collapsed || data.micBlocked || dictation?.processing || pending) return;
    if (dictation) { act({kind:'finishDictation', id:dictation.id}); return; }
    const id = crypto.randomUUID();
    recording.current = {id,epoch:data.epoch,empty:!draft};
    setMenu(false);
    act({kind:'startDictation',id});
  }, [act, voiceId, data.muted, data.micBlocked, data.epoch, collapsed, dictation, pending, draft]);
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
    if (collapsed) { setMenu(false); recording.current = null; }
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
  }, [draft, collapsed, data.dictation?.partial]);
  useLayoutEffect(() => {
    const node = answer.current;
    if (node && follow.current) node.scrollTop = node.scrollHeight;
  }, [data.reply, collapsed]);

  const micLabel = voiceId ? t(data.muted ? 'live.unmuteMic' : 'live.muteMic')
    : t(dictation?.recording ? 'voice.stopRecording' : 'voice.startRecording');
  const status = dictation?.recording ? t('live.listening') : dictation?.processing ? t('live.analyzing')
    : data.approval ? t('settings.toolApproval') : data.voiceBusy ? t('live.connecting')
    : data.path?.length ? t(data.path[data.path.length-1] === 'highlight' ? 'chat.computerUseGuiding' : 'chat.computerUseWaiting')
    : data.busy || pending ? t('chat.thinking') : voiceId ? t(data.muted ? 'live.micMuted' : 'live.listening')
    : data.reply ? t('settings.computerUseReplyReady') : 'Nexa';
  const pose = data.approval ? 'waitingForApproval' : data.notice || error ? 'failed'
    : nativeControl || data.path?.length ? 'runningTool' : data.busy || pending ? 'thinking' : dictation || voiceId ? 'waitingForUser'
    : data.reply ? 'succeeded' : 'idle';
  const button = (name:string, icon:ReactNode, onClick:()=>void, disabled=false, tone='', help=name) => (
    <button type="button" title={help} aria-label={name} className={`cu-button ${tone}`} onClick={onClick} disabled={disabled}>{icon}</button>
  );
  const mic = button(micLabel, dictation?.processing ? <Loader2 size={17} className="animate-spin"/> :
    voiceId && data.muted ? <MicOff size={17}/> : <Mic size={17}/>, toggleMic,
    !!dictation?.processing || (!voiceId && (data.micBlocked || pending)), (voiceId && !data.muted) || dictation?.recording ? 'cu-record' : '',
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
        {collapsed ? <button type="button" className="cu-summary" onClick={() => act({kind:'expand'})} aria-label={t('settings.computerUseOpen')}>
          <strong>{status}</strong>
          {data.sharing && <span><Monitor size={12}/> {t('live.screen')}</span>}
        </button> : <>
          <textarea ref={editor} aria-label={t('live.typeMessage')} rows={1} value={draft} dir="auto"
            placeholder={dictation?.partial || (voiceId && !data.canSend ? t('live.textUnavailable') : t('settings.computerUseTap'))}
            onChange={event => setDraft(event.target.value)}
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
            : <span className={dictation?.recording || (voiceId && !data.muted) ? 'cu-wave' : 'cu-dots'} aria-hidden><i/><i/><i/><i/><i/></span>}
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
          <div className="cu-menu-actions">
            {!voiceId && <button type="button" disabled={active || !!screenshotId}
              onClick={() => { setMenu(false);act(data.voiceReady ? {kind:'startVoice'} : {kind:'settings',section:'voice'}); }}>
              <AudioLines size={17}/>{t(data.voiceReady ? 'live.startVoice' : 'live.duplexModels')}</button>}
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
