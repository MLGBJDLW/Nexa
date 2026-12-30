import { Channel, invoke } from '@tauri-apps/api/core';
import { ArrowUpRight, Check, Highlighter, Redo2, Square, Trash2, Undo2, X } from 'lucide-react';
import { useEffect, useReducer, useRef, useState, type PointerEvent } from 'react';
import { colors, Mark, type Point, type Scene, type Stroke, type Tool } from '../../components/ui/DrawingStroke';
import { useTranslation } from '../../i18n';
import './desktopDrawing.css';

type History = { past: Scene[]; scene: Scene; future: Scene[] };
type Change = Stroke | 'undo' | 'redo' | 'clear';
function change(state: History, action: Change): History {
  const {past, scene, future} = state;
  if (action === 'undo') return past.length
    ? {past:past.slice(0,-1), scene:past[past.length-1], future:[scene,...future]} : state;
  if (action === 'redo') return future.length
    ? {past:[...past,scene], scene:future[0], future:future.slice(1)} : state;
  return {past:[...past.slice(-31),scene], scene:action === 'clear' ? [] : [...scene.slice(-63),action], future:[]};
}

// The full-monitor WebView and SVG both use CSS pixels. The host places the
// window in physical pixels, including on displays left of the main screen.
function point(e: PointerEvent<SVGSVGElement>): Point {
  const box = e.currentTarget.getBoundingClientRect();
  return [Math.max(0, Math.min(box.width, e.clientX-box.left)), Math.max(0, Math.min(box.height, e.clientY-box.top))];
}

function extend(stroke: Stroke, end: Point, straight: boolean): Stroke {
  const start=stroke.points[0];
  if (stroke.tool !== 'highlighter') return {...stroke, points:[start,end]};
  if (straight) return {...stroke, points:[start,[end[0],start[1]]]};
  const last=stroke.points[stroke.points.length-1];
  if (Math.hypot(last[0]-end[0],last[1]-end[1]) < 1) return stroke;
  const points = stroke.points.length >= 1024 ? stroke.points.filter((_,i)=>i%2===0) : stroke.points;
  return {...stroke,points:[...points,end]};
}

const tools = [
  ['arrow',ArrowUpRight,'remote.arrowTool'],
  ['highlighter',Highlighter,'settings.fastDrawingMarker'],
  ['rect',Square,'remote.rectTool'],
] as const;

export function DesktopDrawing() {
  const {t}=useTranslation();
  const [token]=useState(()=>new URLSearchParams(location.search).get('session'));
  const [tool,setTool]=useState<Tool>('arrow');
  const [color,setColor]=useState(colors[0]);
  const [editing,setEditing]=useState(true);
  const [dockTop,setDockTop]=useState(false);
  const [{past,scene,future},apply]=useReducer(change,{past:[],scene:[],future:[]});
  const [draft,setDraft]=useState<Stroke>();
  const pointer=useRef<{id:number; stroke:Stroke}|null>(null);
  const finishing=useRef(false);
  function cancelStroke() {
    pointer.current=null;
    setDraft(undefined);
  }
  function finish(pin:boolean) {
    if (finishing.current) return;
    finishing.current=true;
    cancelStroke();
    setEditing(false);
    void invoke('fast_drawing_surface_cmd',{token,action:pin && scene.length ? 'pin':'close'})
      .catch(()=>{finishing.current=false;setEditing(true);});
  }

  useEffect(()=>{
    if (!token) return;
    let live=true;
    const updates=new Channel<boolean>();
    updates.onmessage=()=>{if(live){finishing.current=false;setEditing(true);}};
    // Defer registration past the development StrictMode mount probe.
    void Promise.resolve().then(()=>{
      if(live) return invoke('fast_drawing_surface_cmd',{token,action:'ready',updates});
    }).catch(()=>{if(live)setEditing(false);});
    return ()=>{live=false;updates.onmessage=()=>{};};
  },[token]);
  useEffect(()=>{
    if (!token || !editing) return;
    const heartbeat=window.setInterval(()=>{
      void invoke('fast_drawing_surface_cmd',{token,action:'keepAlive'}).catch(()=>{});
    },2000);
    return ()=>window.clearInterval(heartbeat);
  },[token,editing]);
  useEffect(()=>{
    if (!editing) return;
    function keys(e: KeyboardEvent) {
      if (e.isComposing || e.repeat) return;
      const key=e.key.toLowerCase();
      if (key==='escape') {
        if (pointer.current) cancelStroke();
        else finish(false);
      } else if ((e.ctrlKey || e.metaKey) && (key==='z' || key==='y')) {
        cancelStroke();
        apply(key==='y' || e.shiftKey ? 'redo' : 'undo');
      } else if (key==='enter' && !(e.target instanceof HTMLButtonElement)) finish(true);
      else return;
      e.preventDefault();
    }
    window.addEventListener('keydown',keys);
    window.addEventListener('blur',cancelStroke);
    return ()=>{window.removeEventListener('keydown',keys);window.removeEventListener('blur',cancelStroke);};
  });
  if (!token) return null;

  return <main className="cu-ink" data-editing={editing} onContextMenu={e=>e.preventDefault()}>
    <svg data-testid="desktop-ink" aria-label={t('settings.fastDrawing')}
      onPointerDown={e=>{
        if (!editing || pointer.current || !e.isPrimary || e.button!==0) return;
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        pointer.current={id:e.pointerId,stroke:{tool,color,points:[point(e)]}};
        setDraft(pointer.current.stroke);
      }}
      onPointerMove={e=>{
        const live=pointer.current;
        if (live?.id!==e.pointerId) return;
        live.stroke=extend(live.stroke,point(e),e.shiftKey);
        setDraft(live.stroke);
      }}
      onPointerUp={e=>{
        const live=pointer.current;
        if (live?.id!==e.pointerId) return;
        const stroke=extend(live.stroke,point(e),e.shiftKey);
        cancelStroke();
        const [x,y]=stroke.points[0];
        const [u,v]=stroke.points[stroke.points.length-1];
        if (stroke.tool==='rect' ? Math.min(Math.abs(x-u),Math.abs(y-v))>=3 :
            stroke.points.length>2 || Math.hypot(x-u,y-v)>=3) apply(stroke);
      }}
      onPointerCancel={e=>{if(pointer.current?.id===e.pointerId)cancelStroke();}}
      onLostPointerCapture={e=>{if(pointer.current?.id===e.pointerId)cancelStroke();}}>
      {scene.map((stroke,i)=><Mark key={i} stroke={stroke} thickness={4} shade/>)}
      {draft && <Mark stroke={draft} thickness={4} shade/>}
    </svg>
    {editing && <div className="cu-ink-bar" data-top={dockTop} role="toolbar" aria-label={t('settings.fastDrawing')}>
      <button type="button" aria-label={t('settings.fastDrawingMove')} title={t('settings.fastDrawingMove')}
        className="cu-ink-grip" onClick={()=>setDockTop(v=>!v)}>Nexa</button>
      {tools.map(([key,Icon,label])=><button type="button" key={key} aria-pressed={key===tool}
        aria-label={t(label)} title={t(label)} onClick={()=>{cancelStroke();setTool(key);}}><Icon size={19}/></button>)}
      <i/>
      {colors.map(ink=><button type="button" key={ink} className="cu-ink-color" aria-label={ink}
        aria-pressed={color===ink} onClick={()=>setColor(ink)}><span style={{backgroundColor:ink}}/></button>)}
      <i/>
      {([['undo',Undo2,'common.undo',past],['redo',Redo2,'settings.fastDrawingRedo',future],
        ['clear',Trash2,'common.clearAll',scene]] as const).map(([op,Icon,label,available])=>
        <button type="button" key={op} aria-label={t(label)} title={t(label)} disabled={!available.length}
          onClick={()=>{cancelStroke();apply(op);}}><Icon size={17}/></button>)}
      <button type="button" aria-label={t('common.close')} title={t('common.close')+' · Esc'}
        onClick={()=>finish(false)}><X size={18}/></button>
      <button type="button" className="cu-ink-pin" title={t('settings.fastDrawingPinHint')}
        onClick={()=>finish(true)}><Check size={17}/>{t('settings.fastDrawingPin')}</button>
    </div>}
  </main>;
}
