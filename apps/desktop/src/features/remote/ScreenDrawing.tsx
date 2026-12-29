import { useLayoutEffect, useRef, useState, type PointerEvent, type ButtonHTMLAttributes } from 'react';
import { ArrowUpRight, Pencil, Redo2, Square, Trash2, Undo2 } from 'lucide-react';
import { useTranslation } from '../../i18n';
import type { ScreenFrame, ScreenTransport } from './DeviceScreen';

type Tool = 'pen' | 'arrow' | 'rect';
type Point = readonly [number, number];
type Stroke = { tool: Tool; points: Point[]; color: string };
type Scene = Stroke[];
const colors = ['#ffce47', '#21e6c1', '#ff617c', '#ffffff'];
const limit = 48;

function Mark({stroke, thickness}: {stroke: Stroke; thickness: number}) {
  const [x,y] = stroke.points[0];
  const [tx,ty] = stroke.points[stroke.points.length-1];
  const style = { stroke: stroke.color, strokeWidth: thickness, fill: 'none',
    strokeLinecap: 'round', strokeLinejoin: 'round' } as const;
  if (stroke.tool === 'rect') return <rect {...style} x={Math.min(x,tx)} y={Math.min(y,ty)}
    width={Math.abs(tx-x)} height={Math.abs(ty-y)} rx={thickness}/>;
  if (stroke.tool === 'arrow') {
    const angle = Math.atan2(ty-y,tx-x);
    const size = Math.min(5*thickness,Math.hypot(tx-x,ty-y)*0.45);
    const tip = (a:number) => [tx-size*Math.cos(a),ty-size*Math.sin(a)].join(' ');
    return <path {...style} d={`M${x} ${y} L${tx} ${ty} M${tip(angle-0.56)} L${tx} ${ty} L${tip(angle+0.56)}`}/>;
  }
  if (stroke.points.length===1) return <circle cx={x} cy={y} r={thickness} fill={stroke.color}/>;
  return <polyline {...style} points={stroke.points.map(p=>p.join(',')).join(' ')}/>;
}

// Some WebViews omit the compatibility click immediately after drawing.
// Handle a short touch release locally and consume its optional follow-up
// click. Mouse and keyboard activation stay native.
function LocalButton({onClick, ...props}: ButtonHTMLAttributes<HTMLButtonElement>) {
  const down=useRef<{id:number;x:number;y:number}|null>(null);
  const handled=useRef(false);
  return <button type="button" {...props}
    onPointerDown={e=>{
      handled.current=false;
      down.current=e.isPrimary && e.pointerType==='touch' ? {id:e.pointerId,x:e.clientX,y:e.clientY} : null;
    }}
    onPointerCancel={()=>{down.current=null;}}
    onPointerUp={e=>{
      const start=down.current;
      down.current=null;
      if (!start || e.pointerId!==start.id || e.currentTarget.disabled) return;
      const rect=e.currentTarget.getBoundingClientRect();
      handled.current=true;
      if (Math.hypot(e.clientX-start.x,e.clientY-start.y)<=10 && e.clientX>=rect.left &&
          e.clientX<=rect.right && e.clientY>=rect.top && e.clientY<=rect.bottom) onClick?.(e);
    }}
    onClick={e=>{if(!handled.current || e.detail===0)onClick?.(e);}}/>;
}

// The viewer never sends drawings or accepts them as evidence for input.
// A new device, foreground app, share session or coordinate space starts clean.
export function useScreenDrawing(transport:ScreenTransport, frame:ScreenFrame|null, button:string,
  enabled:boolean, disableControl:()=>void) {
  const {t}=useTranslation();
  const media=frame?.videoCanvas ?? frame?.image;
  const width=media?.width ?? 0, height=media?.height ?? 0;
  const [editing,setEditing]=useState(false);
  const [tool,setTool]=useState<Tool>('pen');
  const [color,setColor]=useState(colors[0]);
  const [history,setHistory]=useState<{past:Scene[]; scene:Scene; future:Scene[]}>({past:[],scene:[],future:[]});
  const [draft,setDraft]=useState<Stroke>();
  // Touch moves can be coalesced into the same render as pointer-up.
  // Keep the live stroke outside React's asynchronous render queue.
  const pointer=useRef<{id:number; stroke:Stroke} | null>(null);
  const clearDraft=()=>{pointer.current=null;setDraft(undefined);};
  useLayoutEffect(()=>{
    const reset=()=>{clearDraft();setEditing(false);setHistory({past:[],scene:[],future:[]});};
    reset();
    const hide=()=>{if(document.hidden) reset();};
    document.addEventListener('visibilitychange',hide);
    return ()=>document.removeEventListener('visibilitychange',hide);
  },[transport,frame?.sessionId,frame?.packageName,frame?.windowId,width,height]);
  const {past,scene,future}=history;
  const commit=(next:Scene)=>setHistory({past:[...past.slice(-19),scene],scene:next,future:[]});
  const locate=(event:PointerEvent<SVGSVGElement>):Point=>{
    const rect=event.currentTarget.getBoundingClientRect();
    return [Math.round(width*Math.max(0,Math.min(1,(event.clientX-rect.left)/Math.max(1,rect.width)))),
      Math.round(height*Math.max(0,Math.min(1,(event.clientY-rect.top)/Math.max(1,rect.height))))];
  };
  const thickness=Math.max(2,Math.min(width,height)/110);
  const extend=(stroke:Stroke,p:Point):Stroke=>{
    const last=stroke.points[stroke.points.length-1];
    if (last[0]===p[0] && last[1]===p[1])return stroke;
    const points=stroke.tool==='pen'? [...stroke.points.slice(0,511),p] : [stroke.points[0],p];
    return {...stroke,points};
  };
  const canDraw=!!width && !!height;
  const toggle=canDraw && <LocalButton className={button} aria-label={t('remote.localDrawing')} aria-pressed={editing}
    disabled={!enabled && !editing} data-testid="drawing-mode"
    onClick={()=>{clearDraft();if(!editing)disableControl();setEditing(v=>!v);}}><Pencil size={17}/></LocalButton>;
  const toolbar=editing && canDraw && <div data-testid="drawing-tools" className="space-y-1">
    <div className="flex flex-wrap items-center gap-1">
      {([['pen',Pencil,'remote.penTool'],['arrow',ArrowUpRight,'remote.arrowTool'],['rect',Square,'remote.rectTool']] as const)
        .map(([id,Icon,label])=><LocalButton type="button" key={id} className={button+' touch-manipulation aria-pressed:border-accent aria-pressed:text-accent'}
          aria-label={t(label)} aria-pressed={tool===id} onClick={()=>{clearDraft();setTool(id);}}><Icon size={17}/></LocalButton>)}
      <LocalButton className={button} aria-label={t('common.undo')} disabled={!past.length}
        onClick={()=>{clearDraft();setHistory({past:past.slice(0,-1),scene:past[past.length-1],future:[scene,...future]});}}><Undo2 size={16}/></LocalButton>
      <LocalButton className={button} aria-label={t('settings.fastDrawingRedo')} disabled={!future.length}
        onClick={()=>{clearDraft();setHistory({past:[...past,scene],scene:future[0],future:future.slice(1)});}}><Redo2 size={16}/></LocalButton>
      <LocalButton className={button} aria-label={t('common.clearAll')} disabled={!scene.length}
        onClick={()=>{clearDraft();commit([]);}}><Trash2 size={16}/></LocalButton>
      {colors.map(value=><LocalButton className="grid size-10 place-items-center rounded-full" key={value}
        aria-label={value} aria-pressed={value===color} onClick={()=>setColor(value)}>
        <i className={'size-5 rounded-full border border-border '+(value===color?'ring-2 ring-accent ring-offset-2':'')} style={{background:value}}/>
      </LocalButton>)}
    </div>
    <p className="text-xs text-text-secondary">{t('remote.drawingScope')}</p>
  </div>;
  const layer=editing && canDraw && <svg aria-label={t('remote.localDrawing')} data-testid="drawing-layer"
    viewBox={`0 0 ${width} ${height}`} className="absolute inset-0 h-full w-full touch-none select-none"
    onPointerDown={event=>{
      if(!event.isPrimary||pointer.current!==null||event.button!==0)return;
      event.preventDefault();event.stopPropagation();
      event.currentTarget.setPointerCapture(event.pointerId);
      pointer.current={id:event.pointerId,stroke:{tool,color,points:[locate(event)]}};
      setDraft(pointer.current.stroke);
    }}
    onPointerMove={event=>{
      const live=pointer.current;
      if(live?.id!==event.pointerId)return;
      live.stroke=extend(live.stroke,locate(event));
      setDraft(live.stroke);
    }}
    onPointerUp={event=>{
      const live=pointer.current;
      if(live?.id!==event.pointerId)return;
      const mark=extend(live.stroke,locate(event));
      clearDraft();
      if(mark.tool==='pen'||mark.points.length>1)commit([...scene.slice(1-limit),mark]);
    }}
    onLostPointerCapture={event=>{if(pointer.current?.id===event.pointerId)clearDraft();}}
    onPointerCancel={event=>{if(pointer.current?.id===event.pointerId)clearDraft();}}>
    <g style={{filter:'drop-shadow(0 1px 2px #0009)'}}>
      {scene.map((item,i)=><Mark key={i} stroke={item} thickness={thickness}/>)}
      {draft && <Mark stroke={draft} thickness={thickness}/>}
    </g>
  </svg>;
  return {editing,toggle,toolbar,layer};
}
