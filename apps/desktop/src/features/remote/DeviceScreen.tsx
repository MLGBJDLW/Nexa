import { useEffect, useRef, useState, type MouseEvent, type ReactNode } from 'react';
import { useScreenDrawing } from './ScreenDrawing';
import { NativeError, nativeErrorDetail } from './nativeError';
import { ArrowLeft, ArrowDown, ArrowUp, Home, Monitor, PanelsTopLeft, Pause, Play, Send, X } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { remoteButton, remoteField } from './remoteUi';

export interface ScreenFrame {
  active?: boolean; sessionId?: string; frameId?: string; unchanged?: boolean;
  observationId?: string; windowId?: number; packageName?: string; title?: string; controlAvailable?: boolean;
  phoneControlVersion?: number;
  image?: { base64: string; mimeType: string; width: number; height: number };
  /** Local-only decoded OS picker frame. Never an observation for input. */
  videoCanvas?: HTMLCanvasElement;
  nodes?: { nodeId: number; focused: boolean; editable: boolean; scrollable: boolean }[];
  code?: string; message?: string;
}
export interface ScreenTransport {
  phone?: boolean;
  frame(knownFrameId?: string): Promise<ScreenFrame>;
  input(value: Record<string, unknown>, sessionId?: string): Promise<unknown>;
  stop?(sessionId?: string): Promise<unknown>;
  resetVideo?(): void;
}

/** One frame in flight, no background backlog and no automatic input replay. */
export function DeviceScreen({ transport, onClose }: { transport: ScreenTransport; onClose?: () => void }) {
  const { t } = useTranslation();
  const [frame, setFrame] = useState<ScreenFrame | null>(null);
  const [active, setActive] = useState(true);
  const [control, setControl] = useState(false);
  const [doubleTap, setDoubleTap] = useState(false);
  const [text, setText] = useState('');
  const [error, setError] = useState<ReactNode>(null);
  const [captureError, setCaptureError] = useState('');
  const [fresh, setFresh] = useState(false);
  const [acting, setActing] = useState(false);
  const [receipt, setReceipt] = useState('');
  const [zoom, setZoom] = useState(1);
  const working = useRef(false);
  const capturing = useRef<Promise<ScreenFrame> | null>(null);
  const inputPending = useRef(false);
  const captureValid = useRef(false);
  const pointer = useRef<{id:number;at:number;x:number;y:number;epoch:number;frame:ScreenFrame} | null>(null);
  const scrollTarget = useRef({x:0.5,y:0.5});
  const current = useRef(frame);
  const inputEpoch = useRef(0);
  const generation = useRef(0);
  const refresh = useRef<() => Promise<void>>(async () => {});
  useEffect(() => {
    setFrame(null); setControl(false); setText(''); setError(''); setCaptureError(''); setFresh(false); setActing(false); setActive(true); setZoom(1);
    current.current = null; pointer.current = null; captureValid.current = false; setReceipt('');
    setDoubleTap(false);
    scrollTarget.current = {x:0.5,y:0.5};
  }, [transport]);
  useEffect(() => {
    const mine = ++generation.current;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let delay = 1000;
    let visibilityEpoch = 0;
    const schedule = () => {
      clearTimeout(timer);
      if (mine === generation.current && active && document.visibilityState === 'visible') timer = setTimeout(capture, delay);
    };
    const capture = async () => {
      clearTimeout(timer);
      if (mine !== generation.current || !active || document.visibilityState !== 'visible') return;
      if (working.current || inputPending.current) { schedule(); return; }
      working.current = true;
      const before = current.current;
      const visibility = visibilityEpoch;
      try {
        const next = await (capturing.current = transport.frame(before?.frameId));
        if (mine !== generation.current || visibility !== visibilityEpoch) return;
        const replaced = before?.sessionId !== next.sessionId;
        if (replaced || next.active === false || next.controlAvailable === false) {
          inputEpoch.current++;
          setControl(false);
          setDoubleTap(false);
          if (replaced || next.active === false) { setText(''); setError(''); setReceipt(''); }
        }
        if (next.active === false) {
          current.current = null; setFrame(null); captureValid.current = false; setFresh(false); setCaptureError('');
          delay = 5000;
          return;
        }
        const image = next.unchanged && !replaced && next.frameId && next.frameId === before?.frameId ? before.image : next.image;
        const videoCanvas = !transport.phone && next.controlAvailable === false &&
          !next.observationId && next.videoCanvas instanceof HTMLCanvasElement ? next.videoCanvas : undefined;
        if (!image && !videoCanvas) {
          current.current = null; setFrame(null);
          const detail = (next.message || next.code) ? nativeErrorDetail(next) : t('remote.screenUnavailable');
          throw new Error(detail);
        }
        const received = {...next, image, videoCanvas};
        current.current = received; setFrame(received); setCaptureError(''); setFresh(true); captureValid.current = true;
        delay = videoCanvas ? 500 : next.unchanged ? Math.min(delay + 500, 3000) : 1000;
      } catch (error) {
        if (mine === generation.current && visibility === visibilityEpoch) {
          setCaptureError(nativeErrorDetail(error)); setFresh(false); captureValid.current = false;
          delay = Math.min(delay * 2, 8000);
        }
      } finally {
        working.current = false; capturing.current = null; schedule();
      }
    };
    refresh.current = capture;
    const visible = () => {
      transport.resetVideo?.();
      visibilityEpoch++; inputEpoch.current++; captureValid.current = false; setFresh(false); clearTimeout(timer);
      if (document.visibilityState === 'visible') { delay = 1000; void capture(); }
    };
    document.addEventListener('visibilitychange', visible);
    void capture();
    return () => { generation.current++; transport.resetVideo?.(); clearTimeout(timer); document.removeEventListener('visibilitychange', visible); };
  }, [transport, active, t]);
  const send = async (action: string, values: Record<string, unknown> = {}) => {
    const observed = frame;
    if (!control || !active || !observed?.observationId || observed.controlAvailable === false || !fresh || !captureValid.current || document.visibilityState !== 'visible') return;
    if (inputPending.current) { setError(t('remote.screenBusy')); return; }
    if (action !== 'tap') setDoubleTap(false);
    inputPending.current = true; setActing(true); setError(''); setReceipt('');
    const mine = generation.current;
    const epoch = inputEpoch.current;
    try {
      // Give a human action priority over the next capture, preserving the
      // observation the user clicked. Never drop clicks during a slow frame.
      await capturing.current?.catch(() => {});
      if (mine !== generation.current || epoch !== inputEpoch.current || !captureValid.current || document.visibilityState !== 'visible') return;
      working.current = true;
      const result = await transport.input(transport.phone
        ? action === 'home' || action === 'recents'
          ? { action }
          : { action, observationId: observed.observationId, packageName: observed.packageName, ...values }
        : { action, observation_id: observed.observationId, window_id: observed.windowId, ...values }, observed.sessionId);
      if (result && typeof result === 'object' && 'code' in result) throw new Error(nativeErrorDetail(result));
      if (mine !== generation.current || epoch !== inputEpoch.current) return;
      if (result && typeof result === 'object' && 'accepted' in result) {
        if (!result.accepted) {
          setError(t('deliveryStatus' in result && result.deliveryStatus === 'not_committed' ? 'remote.screenInputNotSent' : 'remote.screenInputUncertain'));
          return;
        }
        setReceipt(t('verified' in result && result.verified ? 'remote.screenInputVerified' : 'remote.screenInputDelivered'));
      }
      if (action === 'type_text' || action === 'set_text') setText(draft => draft === values.text ? '' : draft);
    } catch (error) { if (mine === generation.current && epoch === inputEpoch.current) setError(<NativeError detail={nativeErrorDetail(error)}/>); }
    finally {
      // Only one input owns this lock. A pause invalidates its result but
      // still needs to release the buttons when the pending frame returns.
      working.current = false; inputPending.current = false; setActing(false);
      if (mine === generation.current) { captureValid.current = false; setFresh(false); void refresh.current(); }
    }
  };
  const commitPoint=(event: MouseEvent<HTMLImageElement>)=>{
    const start = pointer.current;
    pointer.current = null;
    if (!start || !frame?.image || start.epoch !== inputEpoch.current ||
        Math.hypot(event.clientX-start.x,event.clientY-start.y)>10) return;
    // A refresh between touchstart and click must never silently target
    // a different screen. Stable Android observations survive polling.
    if (start.frame.observationId !== frame.observationId || start.frame.packageName !== frame.packageName ||
        start.frame.windowId !== frame.windowId || start.frame.sessionId !== frame.sessionId) {
      setDoubleTap(false); setReceipt(''); setError(t('remote.screenInputNotSent')); return;
    }
    const bounds = event.currentTarget.getBoundingClientRect();
    if (event.clientX < bounds.left || event.clientX >= bounds.right ||
        event.clientY < bounds.top || event.clientY >= bounds.bottom) return;
    const image = frame.image;
    const x = Math.min(image.width - 1, Math.max(0, (event.clientX-bounds.left)*image.width/bounds.width));
    const y = Math.min(image.height - 1, Math.max(0, (event.clientY-bounds.top)*image.height/bounds.height));
    scrollTarget.current = {x:x/image.width,y:y/image.height};
    if (transport.phone && doubleTap) {
      // Send one explicit native gesture. Never emulate it by
      // replaying a second tap against a newly loaded screen.
      if (!gestures) { setError(t('remote.screenInputNotSent')); setDoubleTap(false); return; }
      if (!fresh || !control || acting) return;
      setDoubleTap(false);
      void send('tap', {x,y,tapCount:2});
    } else if (!gestures || event.detail < 2) {
      void send(transport.phone ? 'tap' : 'click', {x,y});
    }
  };
  const scrollDesktop = (direction: number) => {
    const image = current.current?.image;
    if (!image) return;
    void send('scroll', {scroll_y: direction * 3, x: Math.min(image.width - 1, scrollTarget.current.x * image.width), y: Math.min(image.height - 1, scrollTarget.current.y * image.height)});
  };
  const stop = async () => {
    generation.current++; inputEpoch.current++; captureValid.current = false;
    setActive(false); setFresh(false); setControl(false);
    try { await transport.stop?.(frame?.sessionId); setFrame(null); onClose?.(); }
    catch (error) { setError(<NativeError detail={nativeErrorDetail(error)}/>); }
  };
  const scrollNode = frame?.nodes?.find(node => node.scrollable)?.nodeId;
  const gestures = transport.phone && (frame?.phoneControlVersion ?? 1) >= 2;
  const scrollPhone = (direction: number) => {
    const image = frame?.image;
    if (!image || (scrollNode == null && !gestures)) return;
    const point = scrollTarget.current;
    void send(direction < 0 ? 'scroll_backward' : 'scroll_forward', scrollNode != null
      ? {nodeId:scrollNode}
      : {x:Math.min(image.width - 1, point.x * image.width), y:Math.min(image.height - 1, point.y * image.height)});
  };
  const editor = frame?.nodes?.find(node => node.focused && node.editable)?.nodeId;
  const button = `${remoteButton} min-h-11 min-w-11`;
  const drawing = useScreenDrawing(transport, frame, button, !acting && !captureError, ()=>{
    inputEpoch.current++;
    pointer.current=null;
    setDoubleTap(false);
    setControl(false);
    setReceipt('');
  });
  return <section className="space-y-3 rounded-xl border border-border bg-surface-1 p-3" data-testid="device-screen">
    <div className="flex flex-wrap items-center gap-2">
      <Monitor size={17}/><h3 className="mr-auto min-w-0 truncate text-sm font-medium">{frame?.title || t('remote.screenTitle')}</h3>
      {drawing.toggle}
      <button className={button} onClick={() => { inputEpoch.current++; captureValid.current = false; setFresh(false); setActive(value => !value); }} aria-label={t(active ? 'remote.screenPause' : 'remote.screenResume')}>{active ? <Pause size={16}/> : <Play size={16}/>}</button>
      <button className={button} onClick={() => setZoom(value => value === 1 ? 2 : 1)} aria-label={t('remote.screenZoom')}>{zoom}×</button>
      <button className={button} onClick={stop} aria-label={t('remote.screenStop')}><X size={16}/></button>
    </div>
    {drawing.toolbar}
    <label className="flex items-center gap-2 text-xs"><input type="checkbox" checked={control} onChange={event => { inputEpoch.current++; setDoubleTap(false); setControl(event.target.checked); }} disabled={drawing.editing || !active || !fresh || !frame?.observationId || frame.controlAvailable === false}/>{t('remote.screenControl')}</label>
    {(error || captureError) && <div role="alert" className="break-words text-xs text-danger">{error || <NativeError detail={captureError} fallback="remote.screenUnavailable"/>}</div>}
    {receipt && !error && <p role="status" className="text-xs text-text-secondary">{receipt}</p>}
    <div className={`relative min-h-40 max-h-[65dvh] overflow-auto rounded-lg bg-black ${acting ? 'ring-2 ring-accent' : ''}`}>
      <div className={`grid min-h-40 min-w-full place-items-center ${zoom === 1 ? 'w-full' : 'w-max'}`}>
      <div className="relative max-w-full">
      {frame?.videoCanvas ? <canvas data-testid="paired-video" role="img" aria-label={t('remote.screenTitle')}
        width={frame.videoCanvas.width} height={frame.videoCanvas.height}
        ref={target => { if (target && frame.videoCanvas) target.getContext('2d')?.drawImage(frame.videoCanvas,0,0); }}
        className={`block select-none object-contain ${zoom === 1 ? 'max-h-[65dvh] max-w-full' : 'max-w-none'}`}/>
      : frame?.image ? <img alt={t('remote.screenTitle')} draggable={false} src={`data:${frame.image.mimeType};base64,${frame.image.base64}`}
        className={`block select-none object-contain ${zoom === 1 ? 'max-h-[65dvh] max-w-full' : 'max-w-none'} ${control && fresh ? 'cursor-crosshair' : ''}`}
        style={zoom > 1 ? {width:frame.image.width} : undefined}
        onPointerDown={event => {
          pointer.current = event.isPrimary && event.button === 0 && control && fresh && !acting
            ? {id:event.pointerId,at:event.timeStamp,x:event.clientX,y:event.clientY,epoch:inputEpoch.current,frame} : null;
        }}
        onPointerCancel={() => {pointer.current = null;}}
        onPointerUp={event=>{
          // A WebView may drop click after a swipe. Consume the physical
          // release exactly once, including when a synthetic click follows.
          if(event.pointerType!=='touch') return;
          const start=pointer.current;
          if(!start || start.id!==event.pointerId || event.timeStamp-start.at>650) {
            pointer.current=null;
            return;
          }
          commitPoint(event);
        }}
        onClick={commitPoint}/>
        : <p className="p-5 text-center text-sm text-white/70">{t('remote.screenWaiting')}</p>}
        {drawing.layer}
      </div>
      </div>
    </div>
    {control && <><div className="flex flex-wrap gap-2">
      {transport.phone && <><button className={button} disabled={acting} onClick={() => void send('back')} aria-label={t('remote.screenBack')}><ArrowLeft size={16}/></button><button className={button} disabled={acting} onClick={() => void send('home')} aria-label={t('remote.screenHome')}><Home size={16}/></button></>}
      {gestures && <button className={button} disabled={acting} onClick={() => void send('recents')} aria-label={t('remote.screenRecents')} title={t('remote.screenRecents')}><PanelsTopLeft size={16}/></button>}
      {(gestures || doubleTap) && <button className={button} aria-pressed={doubleTap} disabled={acting} onClick={() => setDoubleTap(value => !value)}>{t(doubleTap ? 'remote.screenCancelDoubleTap' : 'remote.screenDoubleTap')}</button>}
      {!transport.phone && <button className={button} disabled={acting} onClick={() => void send('focus_window')}>{t('remote.screenFocus')}</button>}
      {!transport.phone && ['ENTER','TAB','ESC'].map(key => <button key={key} className={button} disabled={acting} onClick={() => void send('key',{key_sequence:key})}>{key}</button>)}
      {[-1, 1].map(direction => <button key={direction} className={button} disabled={acting || (transport.phone && scrollNode == null && !gestures)} aria-label={t(direction < 0 ? 'remote.screenUp' : 'remote.screenDown')} onClick={() => { if (transport.phone) scrollPhone(direction); else scrollDesktop(direction); }}>{direction < 0 ? <ArrowUp size={16}/> : <ArrowDown size={16}/>}</button>)}
    </div><form className="flex gap-2" onSubmit={event => { event.preventDefault(); void send(transport.phone ? 'set_text' : 'type_text', {text, ...(transport.phone && editor != null ? {nodeId:editor} : {})}); }}>
      <input className={remoteField} value={text} onChange={event => setText(event.target.value)} placeholder={t('remote.screenType')} aria-label={t('remote.screenType')}/>
      <button className={button} disabled={acting || !text} aria-label={t('chat.send')}><Send size={16}/></button>
    </form></>}
    <p className="text-xs leading-5 text-text-tertiary">{t('remote.screenHint')}</p>
  </section>;
}
