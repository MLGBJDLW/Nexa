import { Channel, invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from '../../i18n';
import { LiveAudioQueue } from '../live/liveAudioQueue';
import { useVoiceRecorder } from '../voice/useVoiceRecorder';
import type { FastVoiceChoice, SpeechStatus } from './panel';
import { panelErrorKey } from './panel';
import { useMicrophoneDevices } from '../voice/useMicrophoneDevices';
import { captureMeter } from './voiceMeter';
import { previewLabel, type VoicePreview } from './voicePreview';
import { compactControlReply } from './fastReply';

type InputStatus = 'listening' | 'unconfirmed';
const recoveryWindow = 800;
interface Capture {
  id: string;
  abort: AbortController;
  session?: string;
  queue?: LiveAudioQueue;
  updates?:Channel<Feedback>;
  meter:ReturnType<typeof captureMeter>;
  textInput?:boolean;
  sharedAgent?:boolean;
  sharing?:boolean;
  hasAnswer?:boolean;
  warned?:boolean;
  warningTimer?:number;
  warning?:SpeechStatus;
  delayTimer?:number;
}
export interface VoiceCommand {kind:'command'; ticket:string; text:string; timing?:import('./fastTiming').SpeechTiming}
type Feedback = VoiceCommand | {kind:'preview';hint:VoicePreview} | {kind:'recognizing';connecting?:boolean} | {kind:'voiceReady'} | {kind:'discarded'} | {kind:'interrupt'} | {kind:'speech';state:SpeechStatus} | {kind:'answer';text:string} | {kind:'action';ok:boolean}
  | {kind:'frameReady'|'screenDelayed'} | {kind:'refined'};
interface Ready { id:string; sampleRate:number; appName:string; textInput?:boolean; sharedAgent?:boolean; sharing?:boolean }

function close(sessionId:string) {
  void invoke('stop_fast_voice_cmd',{sessionId}).catch(() => {});
}

export function useFastVoice(options:{
  instructions: string;
  owner:string; scope:string; enabled:boolean; choice?:FastVoiceChoice;
  ensureConversation:(signal:AbortSignal)=>Promise<string>;
  onError:(error:string)=>void;
  onInput:(command?:VoiceCommand)=>void;
  onRefined:()=>void;
  reply:(text:string)=>void;
}) {
  const { t } = useTranslation();
  const devices=useMicrophoneDevices();
  const {startRecording,cancelRecording,analyser} = useVoiceRecorder(devices.selectedDeviceId);
  const active = useRef<Capture | null>(null);
  const input=useRef(options.onInput);
  input.current=options.onInput;
  const refined=useRef(options.onRefined);
  refined.current=options.onRefined;
  const [view,setView] = useState<{id:string;app?:string;textInput?:boolean;sharing?:boolean}>();
  const [status,setStatus] = useState<InputStatus>('listening');
  const [speech,setSpeech] = useState<SpeechStatus>();
  const [hint,setHint] = useState<string>();
  useEffect(()=>{
    if(!hint) return;
    const timer=window.setTimeout(()=>setHint(undefined),5000);
    return ()=>window.clearTimeout(timer);
  },[hint]);
  const [inputStage,setInputStage]=useState<'connecting'|'recognizing'|'discarded'>();
  useEffect(()=>{
    if(!inputStage)return;
    const timeout=window.setTimeout(()=>setInputStage(undefined),inputStage==='discarded'?2000:15500);
    return ()=>window.clearTimeout(timeout);
  },[inputStage]);
  const [delayed,setDelayed] = useState(false);
  useEffect(()=>{
    if (!speech) return;
    const timer=window.setTimeout(()=>setSpeech(undefined),4200);
    return ()=>window.clearTimeout(timer);
  },[speech]);
  const [levels,setLevels] = useState<number[]>([]);
  const stop = useCallback((id?:string) => {
    const capture=active.current;
    if (!capture || (id && id !== capture.id)) return false;
    active.current=null;
    capture.abort.abort();
    window.clearTimeout(capture.warningTimer);
    window.clearTimeout(capture.delayTimer);
    if(capture.updates) capture.updates.onmessage=()=>{};
    // Closing revokes the host relay too. A speech candidate alone never
    // takes this path, even while the previous launch is awaiting its ID.
    if(capture.sharedAgent)input.current();
    setSpeech(undefined);
    setHint(undefined);
    setInputStage(undefined);
    setDelayed(false);
    options.reply("");
    capture.queue?.close();
    cancelRecording();
    if (capture.session) close(capture.session);
    setView(undefined);
    return true;
  },[cancelRecording,options.reply]);
  useLayoutEffect(() => () => { stop(); },[options.scope,stop]);
  useLayoutEffect(() => { if (!options.enabled) stop(); },[options.enabled,stop]);
  useEffect(() => {
    if (!view?.app || !analyser) return;
    return active.current?.meter.fallback(analyser);
  },[analyser,view?.app]);

  async function start(id:string,liveView=false) {
    const {choice,owner,enabled,ensureConversation,onError}=options;
    if (!enabled || !choice || active.current) return;
    const capture:Capture={id,abort:new AbortController(),meter:captureMeter(setLevels)};
    // Receipts may be delivered late after another command. Hold only
    // opaque tickets for this capture, never the words or microphone data.
    const tickets = new Set<string>();
    const updates=new Channel<Feedback>();
    capture.updates=updates;
    const clearWarning=()=>{
      window.clearTimeout(capture.warningTimer);
      capture.warning=undefined;
      setSpeech(undefined);
    };
    // A transient stale target and an automatic replan are one interaction.
    // Only surface a remaining blocker once, in the bar, never at the pointer.
    const warn=(state:SpeechStatus)=>{
      if(capture.hasAnswer || capture.warned || capture.warning===state) return;
      if(capture.warning && state==='noAction') return;
      window.clearTimeout(capture.warningTimer);
      capture.warning=state;
      capture.warningTimer=window.setTimeout(()=>{
        if(active.current!==capture) return;
        capture.warned=true;
        setSpeech(state);
      },recoveryWindow);
    };
    updates.onmessage=event=>{
      if (active.current!==capture) return;
      if(event.kind==='preview'){
        // This event cannot call onInput, display arbitrary ASR text, or
        // submit to the executor. Always drop it with this capture.
        if((!capture.sharedAgent && !capture.sharing) || !event.hint) return;
        setHint(previewLabel(t,event.hint));
        return;
      }
      if(event.kind==='voiceReady'){
        setInputStage(previous=>previous==='connecting'?'recognizing':previous);
        return;
      }
      if(event.kind==='recognizing'||event.kind==='discarded'){
        if(event.kind==='discarded')setHint(undefined);
        if(capture.sharedAgent)setInputStage(event.kind==='recognizing'&&event.connecting?'connecting':event.kind);
        return;
      }
      if(event.kind==='interrupt'||event.kind==='command'||event.kind==='refined'){
        if(!capture.sharedAgent)return;
        if(event.kind==='command'){
          if(!event.ticket || tickets.has(event.ticket))return;
          tickets.add(event.ticket);
        }
        setHint(undefined);
        setInputStage(undefined);
        clearWarning();
        capture.hasAnswer=false;
        capture.warned=false;
        setStatus('listening');
        if(event.kind==='refined')refined.current();
        else input.current(event.kind==='command'?event:undefined);
        return;
      }
      if(event.kind==='frameReady'){
        window.clearTimeout(capture.delayTimer);
        capture.delayTimer=undefined;
        setDelayed(false);
        if(capture.warning==='targetChanged') clearWarning();
        return;
      }
      if(event.kind==='screenDelayed' || (event.kind==='speech' && event.state==='screenDelayed')){
        // Independent of speech. A single slow frame must not resize the
        // window or move Stop out from under a click.
        capture.delayTimer??=window.setTimeout(()=>{
          if(active.current===capture) setDelayed(true);
        },recoveryWindow);
        return;
      }
      if(event.kind==='speech'){
        if(event.state!=='understanding') warn(event.state);
        return;
      }
      if(event.kind==='answer') {
        const answer = compactControlReply(event.text);
        if (event.text.trim() && !answer) return;
        if(answer) setInputStage(undefined);
        setHint(undefined);
        clearWarning();
        capture.hasAnswer=!!answer;
        if(!capture.hasAnswer) {
          // The native speech edge also marks a new typed correction.
          capture.warned=false;
          setStatus('listening');
        }
        options.reply(answer);
      } else if(event.kind==='action' && event.ok){ setHint(undefined);clearWarning(); }
    };
    active.current=capture;
    setStatus('listening');
    setView({id});
    setLevels(Array(35).fill(0));
    onError('');
    const fail=(cause:unknown)=>{
      if (active.current===capture && stop(id)) onError(t(panelErrorKey(cause,true)));
    };
    try {
      const conversationId=await ensureConversation(capture.abort.signal);
      if (active.current!==capture) return;
      const instructions=options.instructions.trim();
      const ready=await invoke<Ready>('start_fast_voice_cmd',{request:{
        ...choice,owner,conversationId,captureId:id,...(liveView ? {liveView:true} : {}),...(instructions ? {instructions} : {}),
      },updates});
      if (active.current!==capture) { close(ready.id); return; }
      if(liveView && !ready.sharing){
        close(ready.id);
        throw new Error('The direct session was not approved');
      }
      capture.session=ready.id;
      capture.textInput=ready.textInput;
      capture.sharedAgent=ready.sharedAgent;
      capture.sharing=ready.sharing;
      // 40 ms packets. Discard the remaining queue on stop, never flush old speech.
      const frames=ready.sampleRate*40/1000;
      const queue=new LiveAudioQueue(frames*2,async pcm=>{
        const state=await invoke<InputStatus>('fast_voice_audio_cmd',pcm,{headers:{'x-nexa-live-session':ready.id}});
        if (active.current!==capture) return;
        // Audio acknowledgements carry delivery uncertainty for several
        // seconds. Keep a single panel warning, without per-action captions.
        if(state==='unconfirmed') {
          if(capture.warning) clearWarning();
          capture.warned=true;
        }
        setStatus(state);
      },fail);
      capture.queue=queue;
      await startRecording({
        echoCancellation:true,targetSampleRate:ready.sampleRate,maxBatchFrames:frames,
        onPcmChunk:chunk=>{
          if(active.current!==capture)return false;
          capture.meter.pcm(chunk);
          return queue.append(chunk);
        },
        onCaptureIssue:()=>fail(t('settings.computerUseSpeechSetup')),
        onCaptureStateChange:state=>{if (state==='interrupted') fail(t('settings.computerUseSpeechSetup'));},
      });
      if (active.current===capture) setView({id,app:ready.appName,textInput:ready.textInput,sharing:ready.sharing});
    } catch(error) { fail(error); }
  }
  function dismissOffer(ticket:string){
    const capture=active.current;
    if(capture?.sharedAgent && capture.session)
      void invoke('dismiss_fast_voice_offer_cmd',{sessionId:capture.session,ticket}).catch(()=>{});
  }
  async function sendText(id:string,text:string) {
    const capture=active.current;
    if(capture?.id!==id || !capture.session || !capture.textInput || !text.trim()) return false;
    await invoke('fast_voice_text_cmd',{sessionId:capture.session,text});
    return active.current===capture;
  }
  const warning: SpeechStatus | undefined = delayed ? 'screenDelayed' : speech;
  return {start,stop,sendText,dismissOffer,inputStage,active:!!view, running:()=>!!active.current, shared:!!active.current?.sharedAgent,
    status:options.choice ? {model:options.choice.model,protocol:options.choice.protocol,hint,sharing:view?.sharing,speech:warning,app:view?.app,textInput:view?.textInput,unconfirmed:!!view && status==='unconfirmed'} : undefined,
    meter:view ? {id:view.id,recording:!!view.app,processing:!view.app,levels} : undefined};
}
