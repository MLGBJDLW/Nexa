import { useState } from 'react';
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { createRoot } from 'react-dom/client';
import ComputerChat from '../../../mobile/src/ComputerChat';
import { LocalChat } from '../../../mobile/src/LocalChat';
import { NativeClient } from '../../../mobile/src/nativeClient';
import { I18nProvider } from '../../src/i18n';
import '../../../mobile/src/mobile.css';

// Exercise each shipping Android component, including its transport. Only Tauri IPC is replaced.
export async function renderMobileDuplex() {
  const paired = new URLSearchParams(location.search).get('target') === 'computer';
  const fast = new URLSearchParams(location.search).has('fast');
  const workspace = new URLSearchParams(location.search).has('workspace');
  const router = new URLSearchParams(location.search).has('router');
  const destinations = new URLSearchParams(location.search).has('destinations');
  const checkedHosts = ['office','studio','older'].map((id,index) => ({
    id,endpoint:'https://fixture.test',token:'fixture',device:{id:'phone-'+id,name:'Phone'},
    manifest:{serverId:'desktop-'+id,hostName:['Office PC','Studio PC','Older PC'][index],
      endpoints:[],reconnectGraceSeconds:0,capabilities:['chat-fast-v1',...(index===2?[]:['fast-target-v1']),'chat-stop-run-v1']},
  }));
  let negotiation: 'ok' | 'disabled' | 'mismatch' | 'unreachable' = 'ok';
  const routed: Array<{host:string;method:string;params?:unknown}> = [];

  let sequence = 1;
  const serverId = paired ? 'desktop' : 'local-phone';
  const chat = {id:'chat', title:'Field notes', agentConfigId:'account', model:'text'};
  const model = router ? 'openai/gpt-realtime-2.1-mini' : 'gpt-realtime-2.1';
  const protocol = router ? 'openRouterRealtime' : 'openAiRealtime';
  const account = {id:'account', name:router?'My OpenRouter':'My OpenAI', model:'text', isDefault:true, provider:router?'openrouter':'open_ai'};
  const live = {id:'call', mode:protocol, model, phase:'listening', sampleRate:24000, sequence:1,
    startedAt:new Date().toISOString(),voiceConversation:true,entries:[],metrics:{framesSubmitted:0,framesReceived:0,framesReplaced:0,audioMs:0,omittedEntries:0,lastResponseMs:null},error:null};
  let runStatus = '';
  let verified = false;
  let audio = 0;
  let phase = 'stopped';
  const actions: {method:string;input:Record<string,unknown>}[] = [];
  const tracks: MediaStreamTrack[] = [];
  const devices = navigator.mediaDevices;
  if (devices?.getUserMedia) {
    const getMedia = devices.getUserMedia.bind(devices);
    devices.getUserMedia = async constraints => {
      const stream = await getMedia(constraints);
      tracks.push(...stream.getTracks());
      return stream;
    };
  }
  localStorage.setItem('nexa-locale','en');
  localStorage.setItem('nexa.remote.chat.' + serverId, chat.id);
  const resync = () => paired ? emit('mobile:remote',{hostId:'fixture', event:'connection:resync',payload:{}}) : emit('mobile:refresh',{});
  let pushControl:((event:any)=>void)|undefined;
  let closedControl=0;
  const voiceLog: {action:string; id:string; muted?:boolean; sessionId?:string; hostId?:string; connectionId?:string}[]=[];
  let voice: {id:string; muted:boolean; updates:(state:unknown)=>void}|undefined;
  let staleStop: (()=>void)|undefined;
  let holdStop=false;
  let releaseStop:(()=>void)|undefined;
  let resolveAccess:((answer:{granted:boolean})=>void)|undefined;
  let recognition: {
    id: string;
    resolve: (value:{text:string; confidence?:number})=>void;
    reject: (reason:string)=>void;
  } | undefined;
  let recognitionCount = 0;
  let fastRun: {id:string;status:string;finalMessageId?:string}|null=null;
  let fastCount=0;
  let blockPlayback=false;
  let lateLocal: ((result:string)=>void)|undefined;
  let releasePlayback:(()=>void)|undefined;
  const fastEvents:Record<string,unknown>[]=[];
  const spoken:string[]=[];
  Object.assign(window, {phoneDuplex:{
    voiceLog, routed,
    setNegotiation: (mode:typeof negotiation) => { negotiation=mode; },
    holdNextStop:()=>{holdStop=true;},
    stopPending:()=>!!releaseStop,
    expireAndRelease:()=>{
      // The native owner is gone, but the notification event has yet to arrive.
      voice=undefined;
      releaseStop?.();
      releaseStop=undefined;
    },
    notificationStop:()=>{
      const previous=voice;
      if (!previous) throw new Error('No active voice call');
      voice=undefined;
      staleStop=()=>previous.updates({id:previous.id,active:false});
      staleStop();
    },
    staleStop:()=>staleStop?.(),
    refreshAccounts:(unchanged:boolean)=>emit('mobile:connections',{changed:false,unchanged}),
    setHidden:(hidden:boolean)=>{
      Object.defineProperty(document,'hidden',{configurable:true,get:()=>hidden});
      Object.defineProperty(document,'visibilityState',{configurable:true,get:()=>hidden?'hidden':'visible'});
      document.dispatchEvent(new Event('visibilitychange'));
      if (hidden) window.dispatchEvent(new Event('nexa:activityStopped'));
    },
    controlVoice:(event:unknown)=>pushControl?.(event),
    holdPlayback:()=>{blockPlayback=true;},
    finishPlayback:()=>{releasePlayback?.();releasePlayback=undefined;blockPlayback=false;},
    controlEvent: async(kind:string,payload:unknown)=>{
      fastEvents.push({runId:fastRun?.id,eventSeq:fastEvents.length+1,kind,payload});
      await resync();
    },
    finishLocal:()=>lateLocal?.('84'),
    closedControl:()=>closedControl,
    permissionPending:()=>!!resolveAccess,
    answerPermission:(granted:boolean)=>{resolveAccess?.({granted});resolveAccess=undefined;},
    say: (text:string, confidence?:number)=>{recognition?.resolve({text,confidence});recognition=undefined;},
    partial: (text:string)=>emit('mobile:dictation',{requestId:recognition?.id,text,level:1}),
    noMatch: ()=>{recognition?.reject('speech_no_match');recognition=undefined;},
    speechFailure: (code:string,expired=false)=>{
      if (expired) voice=undefined;
      recognition?.reject(code);
      recognition=undefined;
    },
    recognitionCount: ()=>recognitionCount,
    listening:()=>!!recognition,spoken,
    changeFast:async(status:string,content?:string)=>{
      if(fastRun){
        fastRun.status=status;
        if (location.search.includes('missing-final-id')) delete fastRun.finalMessageId;
        else fastRun.finalMessageId='final-'+fastRun.id;
        if(status==='failed') fastEvents.push({runId:fastRun.id,eventSeq:fastEvents.length+1,kind:'error',
          visibility:'user',payload:{error:content}});
        else if(content!==undefined)fastEvents.push({runId:fastRun.id,eventSeq:fastEvents.length+1,kind:'done',
          payload:{messageTruncated:location.search.includes('paged-answer'),message:{id:fastRun.finalMessageId,content}}});
      }
      await resync();
    },
    actions, audio:() => audio, tracks:() => tracks.map(track => track.readyState),
    requestTask: () => emit('mobile:live',{sessionId:live.id,sequence:++sequence,type:'delegations',pending:[{id:'d:fixture',prompt:'Prepare the field notes'}]}),
    setRun: async (status:string, checkpoint:boolean) => {runStatus=status;verified=checkpoint;await resync();},
  }});
  function rpc(method:string, input:Record<string,unknown>) {
    const run = runStatus ? {id:'run',status:runStatus,retryable:runStatus === 'paused',retryRevision:'turn:8:paused::'} : null;
    if(fast){
      if(method==='chat.create'){actions.push({method,input});return {...chat,id:'control'};}
      if(input?.conversationId==='control'){
        if(method==='chat.resume'){
          if(location.search.includes('paged-receipt') && fastRun?.status==='completed'){
            const after=Number(input.afterSequence||0);
            const events=[
              {runId:fastRun.id,eventSeq:1,kind:'toolStarted',payload:{}},
              {runId:fastRun.id,eventSeq:2,kind:'toolCompleted',payload:{run:{toolName:'phone_control',artifacts:{result:{actionOutcomeUnknown:true}}}}},
            ];
            return {run:fastRun,events:events.slice(after,after+1),hasMore:after===0,nextSequence:after+1};
          }
          return {run:fastRun,events:fastEvents,hasMore:false,nextSequence:fastEvents.length};
        }
        if(location.search.includes('paged-answer') && (method==='chat.read' || method==='chat.message')){
          const head='Done. '+'A test. '.repeat(999)+'📌.';
          const tail=' Cannot confirm delivery.';
          const totalChars=8000+tail.length;
          if(method==='chat.read')return {messages:[{role:'assistant',id:fastRun?.finalMessageId,content:head,totalChars}]};
          actions.push({method,input});
          if(input.offset!==8000 || input.messageId!==fastRun?.finalMessageId)throw Error('Bad message page request');
          return {offset:8000,content:tail,totalChars};
        }
        if(method==='chat.read')return {messages:[{role:'assistant',id:fastRun?.finalMessageId,content:'The fixture is ready.'}]};
        if(method==='chat.fastStart'||method==='chat.start'){
          actions.push({method,input});fastEvents.length=0;fastRun={id:'control-'+(++fastCount),status:'running'};
          return {runId:fastRun.id};
        }
        if(method==='chat.stop'){
          actions.push({method,input});
          const finish=()=>{if(fastRun?.id===input.runId)fastRun.status='cancelled';};
          if(holdStop){
            holdStop=false;
            return new Promise<void>(resolve=>{releaseStop=()=>{finish();resolve();};});
          }
          finish();
          return {};
        }
      }
      if((method==='approvals'||method==='approvals.list')&&fastRun?.status==='waiting_approval' && location.search.includes('phone-launch')){
        const args={action:'open_app',deviceId:'local',packageName:'org.example.timer'};
        return [{runId:fastRun.id,request:{id:'approval-one',toolName:'phone_control',targetValue:'*',
          reason:'Phone action: open_app on local in '+args.packageName,argumentsPreview:JSON.stringify(args)}}];
      }
      if(method==='approvals'||method==='approvals.list')return fastRun?.status==='waiting_approval'?
        [{runId:fastRun.id,request:{id:'approval-one',toolName:'computer_use',reason:'Review one click',argumentsPreview:'Fixture'}}]:[];
      if(method==='approve'||method==='approvals.respond'){actions.push({method,input});if(fastRun)fastRun.status='running';return {};}
    }
    switch (method) {
      case 'connections.list': return [account];
      case 'chat.list': return {items:[chat],nextCursor:null};
      case 'chat.read': return {conversation:chat,messages:[],beforeOrder:null};
      case 'chat.resume': return {run,events:[],hasMore:false,durableHighWater:0,nextSequence:null};
      case 'chat.canContinue': return verified && input.runId === 'run';
      case 'interactions.list': return runStatus === 'awaiting_user_input' ? [{
        interactionId:'question', title:'Choose a day', status:paired ? 'submitted' : 'acknowledged',
        resumeToken:'token', questions:[{id:'day',question:'Which day?',type:'short'}],
      }] : [];
      case 'interactions.respond': actions.push({method,input}); runStatus='running'; return {};
      case 'currentRun': return {run,checkpoint:verified ? {id:'checkpoint'} : null};
      case 'live.connections': return workspace ? [{...account,id:'voice-only',model:'qwen-audio-4.0-realtime-preview',
        nativeProtocols:['qwenAudioLive'],duplexModels:{qwenAudioLive:['qwen-audio-4.0-realtime-preview']},duplexOnly:true,
        duplexVoices:{qwenAudioLive:{'qwen-audio-4.0-realtime-preview':{presets:['yunshu','xiaoman'],custom:false}}},
        sessionDelegationModels:['qwen-audio-4.0-realtime-preview'],sessionDelegationHandler:'client',toolModels:['qwen-audio-4.0-realtime-preview'],voiceConversation:true}]
        : [{...account,nativeProtocols:[protocol],duplexModels:{[protocol]:[model]},toolModels:[model],voiceConversation:true}];
      case 'live.duplexPreference': return null;
      case 'live.start': actions.push({method,input});phase='listening';return {...live,phase,sequence:++sequence};
      case 'live.snapshot': return {...live,phase,sequence};
      case 'live.stop': actions.push({method,input});phase='stopped';return {...live,phase,sequence:++sequence};
      case 'live.resolveDelegation': actions.push({method,input});return null;
      case 'chat.start': case 'chat.continue': case 'chat.retry': case 'chat.stop': actions.push({method,input});return {runId:'run'};
      default: return [];
    }
  }
  const localMethods:Record<string,string> = { connections:'connections.list',create:'chat.create',list:'chat.list',messages:'chat.read',events:'chat.resume',currentRun:'currentRun',start:'chat.start',retry:'chat.retry',stop:'chat.stop',
    message:'chat.message',interactions:'interactions.list',respondInteraction:'interactions.respond' };
  mockIPC(async (command, raw) => {
    if (command === 'mobile_voice_call') {
      const {action,id,muted,sessionId,hostId,connectionId,updates}=raw as any;
      voiceLog.push({action,id,muted,sessionId,hostId,connectionId});
      if (action==='start') {
        if (voice || document.hidden || !id || !updates) throw new Error('Invalid native voice start');
        voice={id,muted:false,updates:updates.onmessage};
      } else if (voice?.id === id) {
        if (action==='stop') voice=undefined;
        else if (action==='mute') voice!.muted=muted;
      }
      return {id,active:voice?.id===id,muted:voice?.muted};
    }
    if(command==='mobile_permission' && (raw as any).permission==='microphone'){
      if(location.search.includes('permission-sheet')){
        return new Promise<{granted:boolean}>(resolve=>{resolveAccess=resolve;});
      }
      return {granted:true};
    }
    if(command==='mobile_control_listen'){
      const {updates}=raw as any;
      pushControl=updates.onmessage;
      return {id:'control-mic',sampleRate:24000};
    }
    if(command==='mobile_live' && (raw as any).action==='exactControlAnswer'){
      const question=(raw as any).input.text;
      actions.push({method:'exactControlAnswer',input:{question}});
      if(question==='七乘十二')return new Promise<string>(done=>{lateLocal=done;});
      return question==='六乘七'?'42':null;
    }
    if(command==='mobile_live' && (raw as any).action==='previewControl'){
      return (raw as any).input.text==='七加五' ? {type:'calculation',value:'12'} : {type:'cleared'};
    }
    if(command==='mobile_live' && (raw as any).action==='stopControl'){
      closedControl++;return null;
    }
    if (command === 'mobile_live_audio') {
      const packet = JSON.parse(JSON.stringify(raw)) as {sessionId?:string;pcm?:string};
      if (!packet.sessionId || typeof packet.pcm !== 'string' || !atob(packet.pcm).length) {
        throw new Error('Android postMessage requires a JSON PCM packet');
      }
      audio++;return null;
    }
    const {action,input,method,params} = raw as {action:string;input:Record<string,unknown>;method:string;params:Record<string,unknown>};
    if (command==='mobile_speech' && fast){
      const arg=raw as {text:string;requestId:string;control?:boolean;voiceCallId?:string};
      if (['prepare','listen','speak'].includes(action)) {
        if (arg.voiceCallId!==voice?.id) throw new Error('Mismatched voice call');
        if (arg.voiceCallId) voiceLog.push({action,id:arg.voiceCallId});
      }
      if(action==='listen')return await new Promise<{text:string;confidence?:number}>((resolve,reject)=>{
        if (!arg.control) throw new Error('Nexa Mode requires final-only recognition');
        recognitionCount++;
        recognition={id:arg.requestId,resolve,reject};
      });
      if(action==='cancel' && recognition?.id===arg.requestId){recognition?.resolve({text:''});recognition=undefined;}
      if(action==='speak'){
        spoken.push(arg.text);
        if(blockPlayback)await new Promise<void>(resolve=>{releasePlayback=resolve;});
        return {playbackStartMs:0};
      }
      if(action==='stop'){releasePlayback?.();releasePlayback=undefined;}
      return null;
    }
    if (command === 'mobile_state' && destinations) return {
      version:'fixture', computerUseMode:'fast',settings:{providerType:'open_ai',model:'text'},
      hosts:checkedHosts,capabilities:{accessibility:true,notifications:true,screenCapture:true},
    };
    if (command === 'mobile_remote') {
      if (destinations) {
        const host = (raw as {hostId:string}).hostId;
        if (action==='connect') {
          await emit('mobile:remote',{hostId:host,event:'connection:state',payload:{phase:'connected',endpoint:{kind:'lan',url:'https://fixture.test'}}});
          return null;
        }
        if (action==='rpc') routed.push({host,method,params});
        if (method==='chat.fastTarget') {
          if (negotiation==='unreachable') throw new Error('offline');
          return {kind:'desktop',targetId:negotiation==='mismatch'?'another':'desktop-'+host,
            enabled:negotiation!=='disabled',view:true,input:negotiation!=='disabled',live:host==='office'};
        }
      }
      if (action === 'audio') {audio++;return null;}
      if (action === 'rpc') return rpc(method, (method === 'live.start' ? params.request : params) as Record<string,unknown>);
    }
    if (command === 'mobile_live') return rpc('live.' + action, input);
    if (command === 'mobile_local') return rpc(localMethods[action] ?? action,input);
    return null;
  }, {shouldMockEvents:true});
  const host = document.body.appendChild(document.createElement('div'));
  host.className = 'mobile-app';
  if (destinations) {
    const { MobileApp } = await import('../../../mobile/src/MobileApp');
    createRoot(host).render(<I18nProvider><MobileApp/></I18nProvider>);
    return;
  }
  const presentation = {heading:'Nexa',caption:'',drawerFooter:null,onConfigure:()=>{},onFiles:()=>{},
    onComputerUse:()=>actions.push({method:'settings.computerUse',input:{}})};
  function Chat({client}:{client?:NativeClient}){
    const [open,setOpen]=useState(false);
    const details={...presentation,...(fast?{fastControl:{enabled:true,open,local:!paired,accessible:true,
      taskNotifications:!location.search.includes('no-notifications'),
      label:paired?'Office PC':'This phone',launch:()=>setOpen(true),close:()=>setOpen(false)}}:{})};
    return client ? <ComputerChat client={client} presentation={details}/> :
      <LocalChat settings={{providerType:'open_ai',baseUrl:null,model:'text'}} presentation={details}/>;
  }
  if (paired) {
    const client = new NativeClient({id:'fixture',endpoint:'https://fixture.test',token:'fixture',device:{id:'phone',name:'Phone'},
      manifest:{serverId,endpoints:[],reconnectGraceSeconds:0,capabilities:[...(fast&&!location.search.includes('legacy')?['chat-fast-v1']:[]),'chat-duplex-v1','chat-duplex-default-v1','chat-steering-v1','chat-stop-run-v1','chat-continue-v1','interaction-retry-v1']}});
    await client.start();
    await emit('mobile:remote',{hostId:'fixture',event:'connection:state',payload:{phase:'connected',endpoint:'https://fixture.test'}});
    createRoot(host).render(<I18nProvider><Chat client={client}/></I18nProvider>);
  } else {
    createRoot(host).render(<I18nProvider><Chat/></I18nProvider>);
  }
}
