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
  const workspace = new URLSearchParams(location.search).has('workspace');
  let sequence = 1;
  const serverId = paired ? 'desktop' : 'local-phone';
  const chat = {id:'chat', title:'Field notes', agentConfigId:'account', model:'text'};
  const model = 'gpt-realtime-2.1';
  const account = {id:'account', name:'My OpenAI', model:'text', isDefault:true, provider:'open_ai'};
  const live = {id:'call', mode:'openAiRealtime', model, phase:'listening', sampleRate:24000, sequence:1,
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
  Object.assign(window, {phoneDuplex:{
    actions, audio:() => audio, tracks:() => tracks.map(track => track.readyState),
    requestTask: () => emit('mobile:live',{sessionId:live.id,sequence:++sequence,type:'delegations',pending:[{id:'d:fixture',prompt:'Prepare the field notes'}]}),
    setRun: async (status:string, checkpoint:boolean) => {runStatus=status;verified=checkpoint;await resync();},
  }});
  function rpc(method:string, input:Record<string,unknown>) {
    const run = runStatus ? {id:'run',status:runStatus,retryable:runStatus === 'paused',retryRevision:'turn:8:paused::'} : null;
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
        : [{...account,nativeProtocols:['openAiRealtime'],duplexModels:{openAiRealtime:[model]},toolModels:[model],voiceConversation:true}];
      case 'live.duplexPreference': return null;
      case 'live.start': actions.push({method,input});phase='listening';return {...live,phase,sequence:++sequence};
      case 'live.snapshot': return {...live,phase,sequence};
      case 'live.stop': actions.push({method,input});phase='stopped';return {...live,phase,sequence:++sequence};
      case 'live.resolveDelegation': actions.push({method,input});return null;
      case 'chat.start': case 'chat.continue': case 'chat.retry': case 'chat.stop': actions.push({method,input});return {runId:'run'};
      default: return [];
    }
  }
  const localMethods:Record<string,string> = { connections:'connections.list',list:'chat.list',messages:'chat.read',events:'chat.resume',currentRun:'currentRun',start:'chat.start',retry:'chat.retry',stop:'chat.stop',
    interactions:'interactions.list',respondInteraction:'interactions.respond' };
  mockIPC(async (command, raw) => {
    if (command === 'mobile_live_audio') {
      const packet = JSON.parse(JSON.stringify(raw)) as {sessionId?:string;pcm?:string};
      if (!packet.sessionId || typeof packet.pcm !== 'string' || !atob(packet.pcm).length) {
        throw new Error('Android postMessage requires a JSON PCM packet');
      }
      audio++;return null;
    }
    const {action,input,method,params} = raw as {action:string;input:Record<string,unknown>;method:string;params:Record<string,unknown>};
    if (command === 'mobile_remote') {
      if (action === 'audio') {audio++;return null;}
      if (action === 'rpc') return rpc(method, (method === 'live.start' ? params.request : params) as Record<string,unknown>);
    }
    if (command === 'mobile_live') return rpc('live.' + action, input);
    if (command === 'mobile_local') return rpc(localMethods[action] ?? action,input);
    return null;
  }, {shouldMockEvents:true});
  const host = document.body.appendChild(document.createElement('div'));
  host.className = 'mobile-app';
  const presentation = {heading:'Nexa',caption:'',drawerFooter:null,onConfigure:()=>{},onFiles:()=>{},
    onComputerUse:()=>actions.push({method:'settings.computerUse',input:{}})};
  if (paired) {
    const client = new NativeClient({id:'fixture',endpoint:'https://fixture.test',token:'fixture',device:{id:'phone',name:'Phone'},
      manifest:{serverId,endpoints:[],reconnectGraceSeconds:0,capabilities:['chat-duplex-v1','chat-duplex-default-v1','chat-steering-v1','chat-stop-run-v1','chat-continue-v1','interaction-retry-v1']}});
    await client.start();
    await emit('mobile:remote',{hostId:'fixture',event:'connection:state',payload:{phase:'connected',endpoint:'https://fixture.test'}});
    createRoot(host).render(<I18nProvider><ComputerChat client={client} presentation={presentation}/></I18nProvider>);
  } else {
    createRoot(host).render(<I18nProvider><LocalChat settings={{providerType:'open_ai',baseUrl:null,model:'text'}} presentation={presentation}/></I18nProvider>);
  }
}
