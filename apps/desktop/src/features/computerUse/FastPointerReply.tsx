import { Channel, invoke, isTauri } from '@tauri-apps/api/core';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { adjustLook, replyLookStyle, type ReplyLook, type OverlayEdit } from './replyAppearance';
import './fastPointerReply.css';

// Windows supplies orientation changes from the compositor-paced native worker.
type Caption = {revision:number; text:string; look?:ReplyLook; reverse?:boolean; paint?:string};
const lifetime = (text:string)=>Math.min(18000,Math.max(5500,1600+Array.from(text).length*110));

// Never render markdown, tool payloads or follow-up controls on the desktop.
export function shortReply(raw:string) {
  const text=raw.split('%%%')[0].split('~~~')[0].split('\x60\x60\x60')[0]
    .replace(/!\[[^\]]*]\([^)]*\)/g,'').replace(/\[([^\]]+)]\([^)]*\)/g,'$1')
    .replace(/(^|\n)\s*#{1,6}\s+/g,' ').replace(/\*\*|__|\x60/g,'')
    .replace(/[\u0000-\u001f\u202a-\u202e\u2066-\u2069]+/g,' ').trim();
  if (/^[{[]/.test(text) || /^<(?:thinking|tool|analysis)/i.test(text))return '';
  const chars=Array.from(text);
  return chars.length>220 ? chars.slice(0,219).join('')+'…' : text;
}

type GraphemeSegmenter = new (locale?:string,options?:{granularity:'grapheme'})=>{
  segment(text:string): Iterable<{segment:string}>;
};
const Segmenter = (Intl as typeof Intl & {Segmenter?:GraphemeSegmenter}).Segmenter;
const segmenter = Segmenter ? new Segmenter(undefined,{granularity:'grapheme'}) : null;

// Retain the visible prefix as tokens arrive. A corrected or interrupted
// answer drops its superseded suffix before the browser can paint it.
function TypedReply({text,look}:{text:string;look?:ReplyLook}) {
  const units = useMemo(()=>segmenter ? Array.from(segmenter.segment(text),s=>s.segment) : Array.from(text),[text]);
  const current = useRef<string[]>([]);
  const lastAdvance = useRef(0);
  const [length,setLength] = useState(0);
  useLayoutEffect(()=>{
    const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    let count=0;
    while(count<current.current.length && units[count]===current.current[count]) count++;
    // A token can arrive every frame. Restarting the delay on each React
    // commit would freeze the text until the provider stopped streaming.
    if(!count || count!==current.current.length)lastAdvance.current=performance.now();
    count=reduced || units.length<=6 ? units.length : Math.min(units.length,Math.max(3,count));
    const paint=()=>{
      current.current=units.slice(0,count);
      setLength(count);
    };
    let frame=0;
    function tick(now:number){
      const interval=Math.min(16,540/Math.max(1,units.length-count));
      const step=Math.floor((now-lastAdvance.current)/interval);
      if(step>0){
        lastAdvance.current+=step*interval;
        count=Math.min(units.length,count+step);
        paint();
      }
      if(count<units.length) frame=requestAnimationFrame(tick);
      else lastAdvance.current=now;
    }
    paint();
    tick(performance.now());
    return ()=>cancelAnimationFrame(frame);
  },[units]);
  return <span dir="auto" style={replyLookStyle(look)} data-remainder={units.slice(length).join('')} aria-label={text}>
    {units.slice(0,length).map((part,i)=><b key={i+part}>{part}</b>)}
  </span>;
}

function Bubble({text,reverse,look}:{text:string;reverse:boolean;look?:ReplyLook}) {
  return <div className="fast-reply-line" data-reverse={reverse} role="status" data-testid="fast-pointer-reply">
    <i aria-hidden="true" style={{backgroundColor:replyLookStyle(look)?.background}}/><TypedReply text={text} look={look}/>
  </div>;
}

export function FastPointerReplyPage() {
  const [caption,setCaption]=useState<Caption|null>(null);
  const [reverse,setReverse]=useState(false);
  const root=useRef<HTMLDivElement>(null);
  useLayoutEffect(()=>{
    document.documentElement.classList.add('fast-reply-surface');
    const updates=new Channel<Caption|null>();
    let live=true;
    let received=false;
    updates.onmessage=next=>{received=true;if(live)setCaption(next);};
    void invoke<Caption|null>('fast_pointer_subscribe_cmd',{updates}).then(value=>{
      if(live && !received)setCaption(value);
    }).catch(()=>{});
    return ()=>{live=false;updates.onmessage=()=>{};document.documentElement.classList.remove('fast-reply-surface');};
  },[]);
  const revision=caption?.revision;
  const text=caption?.text;
  const nativeFollow=caption?.reverse!==undefined;
  useEffect(()=>{
    if(!caption?.paint||typeof BroadcastChannel==='undefined')return;
    const id=caption.paint;
    const frame=requestAnimationFrame(()=>{
      const channel=new BroadcastChannel('nexa:bar-paint');
      channel.postMessage(id);channel.close();
    });
    return ()=>cancelAnimationFrame(frame);
  },[caption?.paint]);
  useLayoutEffect(()=>{
    const element=root.current;
    if(!element||!text||revision===undefined)return;
    let stopped=false;
    let frame=0;
    const place=async()=>{
      const {width,height}=element.getBoundingClientRect();
      try{
        const flipped=await invoke<boolean|null>('fast_pointer_place_cmd',{revision,width,height,dismiss:false});
        if(stopped || nativeFollow || flipped===null)return;
        setReverse(flipped);
        frame=window.requestAnimationFrame(place);
      }catch{/* The host may have retired this caption. */}
    };
    // Measure once per text update. A native turn of the bubble never restarts
    // its lifetime. Other platforms use the webview animation clock.
    void place();
    const dismiss=window.setTimeout(()=>{
      stopped=true;
      window.cancelAnimationFrame(frame);
      void invoke('fast_pointer_place_cmd',{revision,width:0,height:0,dismiss:true}).catch(()=>{});
    },lifetime(text));
    return ()=>{stopped=true;window.clearTimeout(dismiss);window.cancelAnimationFrame(frame);};
  },[revision,text,nativeFollow]);
  return caption ? <div className="fast-reply-measure" ref={root}>
    <Bubble text={caption.text} look={caption.look} reverse={caption.reverse??reverse}/>
  </div> : null;
}

// Inline fallback for a non-native host. Match the placement contract of
// the click-through desktop window, including edges and pointer movement.
function InlineReply({caption}:{caption:Caption}) {
  const ref=useRef<HTMLDivElement>(null);
  const [reverse,setReverse]=useState(false);
  useLayoutEffect(()=>{
    function place(x:number,y:number){
      const node=ref.current;
      if(!node)return;
      const w=node.offsetWidth,h=node.offsetHeight;
      const obstacles=Array.from(document.querySelectorAll('.cu-panel, [role="dialog"], [role="menu"], [role="tooltip"]'),
        el=>el.getBoundingClientRect()).filter(r=>r.width && r.height);
      const candidates=[[x+13,y-h/2],[x-13-w,y-h/2],[x-w/2,y-h-13],[x-w/2,y+13]];
      let best=Infinity;
      for(const [cx,cy] of candidates){
        const left=Math.max(0,Math.min(window.innerWidth-w,cx));
        const top=Math.max(0,Math.min(window.innerHeight-h,cy));
        const overlap=obstacles.reduce((sum,r)=>sum+Math.max(0,Math.min(left+w,r.right)-Math.max(left,r.left))*
          Math.max(0,Math.min(top+h,r.bottom)-Math.max(top,r.top)),0);
        const covered=x>=left && x<=left+w && y>=top && y<=top+h;
        const score=(covered?1e9:0)+overlap;
        if(score>=best)continue;
        best=score;
        node.style.left=left+'px';
        node.style.top=top+'px';
      }
      setReverse(parseFloat(node.style.left)+w/2<x);
    }
    let raf=0;
    const update=()=>{raf=0;place(lastPoint?.x??window.innerWidth/2,lastPoint?.y??window.innerHeight/2);};
    const move=(e:PointerEvent)=>{lastPoint={x:e.clientX,y:e.clientY};if(!raf)raf=window.requestAnimationFrame(update);};
    update();
    window.addEventListener('pointermove',move);
    window.addEventListener('resize',update);
    return ()=>{window.cancelAnimationFrame(raf);window.removeEventListener('pointermove',move);window.removeEventListener('resize',update);};
  },[caption]);
  return <div ref={ref} className="fast-reply-measure fast-reply-inline"><Bubble text={caption.text} look={caption.look} reverse={reverse}/></div>;
}
let lastPoint:{x:number;y:number}|undefined;

// Only discard standalone acknowledgements after an action. Never match a
// prefix: "Opened. Which item?" and "已打开，但需要登录" are useful replies.
function receiptOnly(answer:string) {
  const text=shortReply(answer).replace(/[.!。！]$/u,'').trim();
  return /^(?:done|completed|clicked|opened|closed|restored|action completed|open request sent|returned to the existing window)$/iu.test(text)
    || /^(?:i(?:'ve)? )?(?:opened|closed|restored|switched to) (?:the )?(?:current |previous |new )?(?:browser|window|tab)$/iu.test(text)
    || /^已经?(?:完成|执行|点击|打开|关闭|恢复|切换|切回)了?(?:(?:当前|上一个|新建的)?(?:窗口|标签页|浏览器))?$/u.test(text);
}

export function usePointerReply(owner:string,epoch:string,collapsed:boolean,answer:string,completedInput:boolean,measurement?:import('./fastTiming').CommandTiming,preview?:string) {
  const [inline,setInline]=useState<Caption|null>(null);
  const serial=useRef(0);
  const last=useRef('');
  const visible=useRef<{text:string;until:number}|undefined>(undefined);
  const look=useRef<ReplyLook>({});
  const show=useCallback((raw:string,measure?:import('./fastTiming').CommandTiming,refresh=false)=>{
    const text=shortReply(raw);
    if(!refresh && last.current===text)return;
    last.current=text;
    if(text)visible.current={text,until:performance.now()+lifetime(text)};
    const revision=++serial.current;
    if(isTauri()){
      void invoke('fast_pointer_reply_cmd',{owner,text,look:look.current,paint:text?measure?.painting():undefined}).catch(()=>{});
    }else {setInline(text?{revision,text,look:look.current}:null);if(text&&measure)requestAnimationFrame(()=>requestAnimationFrame(()=>measure.mark('replyPaint')));}
  },[owner]);
  const tracking=useRef(false);
  const provisional=useRef(false);
  const hide=useCallback(()=>{tracking.current=false;provisional.current=false;show('');},[show]);
  const clear=useCallback(()=>{visible.current=undefined;hide();},[hide]);
  const begin=()=>{clear();tracking.current=true;};
  const customize=(edit:OverlayEdit)=>{
    if(edit.type==='clear'){clear();return;}
    const current=visible.current;
    tracking.current=false;
    look.current=adjustLook(look.current,edit);
    // Never resurrect an expired or explicitly dismissed reply. A fresh
    // neutral sample previews the chosen style for future replies instead.
    show(current && current.until>performance.now()?current.text:'Nexa',undefined,true);
  };
  useLayoutEffect(()=>{
    look.current={};
    if(collapsed)clear();
    return clear;
  },[clear,epoch,collapsed]);
  useEffect(()=>{
    if(!inline)return;
    const timer=window.setTimeout(()=>setInline(null),lifetime(inline.text));
    return ()=>window.clearTimeout(timer);
  },[inline]);
  useEffect(()=>{
    if(isTauri())return;
    const track=(event:PointerEvent)=>{lastPoint={x:event.clientX,y:event.clientY};};
    window.addEventListener('pointermove',track);
    return ()=>window.removeEventListener('pointermove',track);
  },[]);
  useLayoutEffect(()=>{
    if(!tracking.current || collapsed)return;
    if(!answer.trim()){
      if(preview && !receiptOnly(preview)){
        provisional.current=true;show(preview,measurement);
      }else if(!preview && provisional.current){provisional.current=false;visible.current=undefined;show('');}
      return;
    }
    provisional.current=false;
    tracking.current=false;
    if(!completedInput || !receiptOnly(answer))show(answer,measurement);
    else clear();
  },[answer,collapsed,completedInput,show,measurement,preview,clear]);
  return {show,begin,clear,hide,customize,element:inline&&createPortal(<InlineReply caption={inline}/>,document.body)};
}
