import { ServiceAccountSharing } from '../../src/features/remote/ServiceAccountSharing';
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { createRoot } from 'react-dom/client';
import { useState } from 'react';
import { I18nProvider, useTranslation } from '../../src/i18n';
import PhoneSettingsSheet from '../../../mobile/src/PhoneSettingsSheet';
import { PhoneWebSettings } from '../../../mobile/src/PhoneWebSettings';
import { PhoneSpeechSettings } from '../../../mobile/src/PhoneSpeechSettings';
import { ConversationStorageManager } from '../../src/components/settings/ConversationStorageManager';
import { inputDefaults, outputDefaults } from '../../../mobile/src/PhoneCloudSpeechFields';
import type { ModelContextPolicy, StorageService, StorageUsage } from '../../src/lib/api';
import { MobileDialog } from '../../src/features/remote/MobileChatShell';
import '../../../mobile/src/mobile.css';

function LocaleSwitch() { const {setLocale}=useTranslation();return <button onClick={()=>setLocale('zh-CN')}>Switch UI language</button>; }

export function renderMobileSettings(kind = 'web') {
  localStorage.setItem('nexa-locale', 'en');
  const calls: unknown[] = [];
  (window as any).__MOBILE_SETTINGS__ = calls;
  const connections = ['Personal Bailian', 'Work Bailian'].map((name, index) => ({
    id: 'synced-' + index, name,
    input: [{ presetId: 'alibaba-qwen-asr', baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1' }],
    output: [{ presetId: 'dashscope-cosyvoice', baseUrl: 'https://dashscope.aliyuncs.com/api-ws/v1/inference' }],
  }));
  let speech = { mode: 'system', outputMode: 'system', language: '', systemAvailable: false, onDeviceAvailable: false, microphoneGranted: true, speechToText: inputDefaults(), textToSpeech: outputDefaults(),
    speechConnections: new URLSearchParams(location.search).has('synced') ? connections : [] };
  if (new URLSearchParams(location.search).has('legacy')) {
    speech.mode = 'cloud';
    speech.outputMode = 'cloud';
    speech.speechToText = { ...speech.speechToText, apiKey: '__NEXA_SAVED_KEY__', model: 'private-stt' };
    speech.textToSpeech = { ...speech.textToSpeech, provider: 'qwen', apiStyle: 'dashscope_speech',
      baseUrl: connections[0].output[0].baseUrl, model: 'private-tts', voice: 'private-voice' };
  }
  let failLink = true;
  const dedicated = new Map<string, Record<string, unknown>>();
  let savedAccount: Record<string, unknown> = {};
  let modelPolicy: ModelContextPolicy = { contextWindow: null, autoCompactPercent: null };
  let finish: ((value: {text:string})=>void) | null = null;
  const accounts = {
    local: [{id:'search-a',kind:'web',name:'Brave',endpoint:'https://search.example/api'}, {id:'voice-a',kind:'dictation',name:'STT',endpoint:'https://voice.example/v1'}],
    incoming:[{id:'offer-b',kind:'readAloud',name:'TTS',endpoint:'https://tts.example/v1'}],
    outgoing:[] as {id:string;kind:string;name:string;endpoint:string}[],
  };
  (window as any).__TAURI_INTERNALS__ = {
    invoke: async (command: string, args: any) => {
      if (command === 'mobile_live' && args.action === 'saveVoiceAccount') {
        const { protocol, baseUrl, key } = args.input;
        if (!key || !['stepRealtime','grokVoice'].includes(protocol)) throw new Error('Invalid voice fixture');
        const model = protocol === 'stepRealtime' ? 'stepaudio-3-realtime' : 'grok-voice-3.0';
        const id = 'voice-account:' + protocol;
        const row = { id, name: protocol + ' account', model, nativeProtocols:[protocol],
          duplexModels: { [protocol]: [model] }, duplexOnly:true, voiceConversation:true };
        dedicated.set(id,row);
        calls.push({command, args:{action:args.action, input:{protocol,baseUrl}}});
        return row;
      }
      if (command === 'mobile_live' && args.action === 'removeVoiceAccount') {
        if (!dedicated.delete(args.input.id)) throw new Error('This is not a voice-only account');
        calls.push({command,args});
        return;
      }
      calls.push({ command, args });
      if (command === 'mobile_live' && args.action === 'testHandshake') {
        const account = dedicated.get(args.input.connectionId);
        if (!account || args.input.model !== account.model) throw new Error('Missing voice model');
        return;
      }
      if (command === 'mobile_local' && args.action === 'modelContextPolicy') {
        modelPolicy = args.input.policy ?? modelPolicy;
        return { model: args.input.model, policy: modelPolicy, modelLimit: 8192,
          effectiveContextWindow: modelPolicy.contextWindow ?? 8192, contextAuthority: 'catalog',
          responseReserveTarget: 4096, responseReserveIsAutomatic: true, defaultCompactPercent: 80, maxCompactPercent: 80,
          managedByProvider: false };
      }
      if (command === 'mobile_live' && args.action === 'connections') {
        return [{ id: 'google-personal', name: 'Personal Google', model: 'gemini-4-carbon', isDefault: true,
          nativeProtocols: ['geminiLive'], duplexModels: { geminiLive: ['gemini-3.8-live', 'gemini-4-live'] },
          vision: 'supported', voiceConversation: true }, ...dedicated.values()];
      }
      if (command === 'mobile_service_accounts' || command === 'remote_service_accounts_cmd') {
        if (args.action === 'offer') accounts.outgoing=accounts.local.filter(row=>args.ids.includes(row.id)).map(row=>({...row,id:'offered-'+row.id}));
        if (args.action === 'accept') accounts.incoming=accounts.incoming.filter(row=>!args.ids.includes(row.id));
        return structuredClone(accounts);
      }
      if (command === 'mobile_save_settings') {
        savedAccount = { id: 'new-account', name: args.name, provider: args.settings.providerType, baseUrl: args.settings.baseUrl, model: args.settings.model };
        return savedAccount.id;
      }
      if (command === 'mobile_connection' && args.action === 'capabilities') {
        if (args.id !== savedAccount.id) throw new Error('Incorrect saved account');
        return { ...savedAccount, mode: 'cloud', outputMode: 'system', speechToText: { ...inputDefaults(), connectionId: 'previous', model: 'prior-model' },
          textToSpeech: outputDefaults(), speech: { ...connections[1], id: savedAccount.id, input: [...connections[1].input,
            { presetId: 'alibaba-qwen-audio', baseUrl: connections[1].input[0].baseUrl }] } };
      }
      if (new URLSearchParams(location.search).has('link') && args?.action === 'configure' && failLink) {
        failLink = false; throw new Error('speech_busy');
      }
      if (command === 'mobile_storage' && args.action === 'locations') return {data:'/phone/data',cache:'/phone/cache'};
      if (command === 'mobile_storage' && args.action === 'usage') return {
        totalBytes: 1024, categories: [{ id: 'chats', bytes: 1024 }], partial: false,
        activeConversations: 1, archivedConversations: 0,
        database: { allocatedBytes: 1024, reusableBytes: 0, optimizationTempBytes: 0, mainFileBytes: 1024, walBytes: 0 },
      } satisfies StorageUsage;
      if (command === 'mobile_speech') {
        if (args.action === 'publicVoiceCatalog') {
          const { provider, apiStyle, baseUrl, model } = args.textToSpeech;
          return { provider, apiStyle, baseUrl, model, refreshedAt: new Date().toISOString(),
            liveDiscoverySucceeded: true, voices: [{ id: 'aai-new-voice', name: 'New voice', source: 'discovered', modelIds: [model] }] };
        }
        if (args.action === 'configure') { speech = { ...speech, ...args }; return speech; }
        if (args.action === 'listen') return new Promise(resolve => { finish = resolve; });
        if (args.action === 'finish') { finish?.({text:'你好，手机自配语音已转写'}); finish = null; return {}; }
        if (args.action === 'cancel') { finish?.({text:''}); finish = null; return {}; }
        return speech;
      }
      if (args.action === 'status') return [];
      if (args.action === 'use_deepseek') return { webSearch: { ...args.webSearch,
        executionMode:'nexaRouter', providerMode:'custom_first',
        customProviders:[{id:'deepseek',preset:'deepseek',connectionId:args.connectionId,enabled:true,apiKey:'',priority:1}] } };
      return { webSearch: args.webSearch ?? { executionMode: 'auto', providerNativeEngine: 'auto', providerMode: 'built_in_first', providerProfile: 'default', reranker: 'auto', customProviders: [] } };
    },
  };
  const host = document.createElement('div'); host.className = 'mobile-app';
  if (new URLSearchParams(location.search).has('account-refresh')) {
    const base=(window as any).__TAURI_INTERNALS__.invoke;
    let imported=false;
    mockIPC(async (cmd,args) => {
      const result=await base(cmd,args);
      if (imported && cmd==='mobile_web_settings' && (args as any).action==='read') {
        result.webSearch.customProviders=[{id:'brave',preset:'brave',name:'Imported Brave',apiKey:'__NEXA_SAVED_KEY__',enabled:false,baseUrl:'https://new.search.example/api',priority:10}];
      }
      if (imported && cmd==='mobile_speech' && (args as any).action==='status') {
        result.speechToText={...result.speechToText,model:'imported-transcriber',apiKey:'__NEXA_SAVED_KEY__'};
      }
      return result;
    },{shouldMockEvents:true});
    (window as any).__IMPORT_SERVICE_ACCOUNTS__=async()=>{imported=true;await emit('mobile:connections',{changed:false,serviceAccounts:['brave','dictation']});};
  }
  document.body.appendChild(host);
  if (kind === 'service-desktop' || kind === 'service-phone') {
    createRoot(host).render(<I18nProvider><ServiceAccountSharing peer="paired" phone={kind==='service-phone'}/></I18nProvider>);
    return;
  }
  const storage = { page:async()=>({entries:[{id:'chat',title:'Saved phone conversation'}],next:null}), archive:async(ids:string[])=>calls.push({action:'archive',ids}),remove:async(ids:string[])=>calls.push({action:'remove',ids}) } as unknown as StorageService;
  if (kind === 'all') {
    const params = new URLSearchParams(location.search);
    const saved = params.has('self-hosted')
      ? {id:'local', name:'Lab', provider:'ollama', model:'team/assistant', baseUrl:'https://models.example/ollama'}
      : params.has('gated')
      ? {id:'imported', name:'Imported account', provider:'anthropic', model:'claude-mythos-5-2', baseUrl:'https://api.anthropic.com/v1'}
      : {id:'imported', name:'Imported account', provider:'legacy_protocol', model:'private-model', baseUrl:'https://models.example/v1'};
    const control = params.has('control');
    const hosts = control ? ['Desk', 'Studio'].map((name, i) => ({
      id:String(i),token:'',endpoint:'https://example.org',device:{id:'phone',name:'Phone'},
      manifest:{serverId:String(i),hostName:name,endpoints:[],reconnectGraceSeconds:0,capabilities:i?['phone-control-v1']:[]},
    })) : [];
    function Settings() {
      const [granted, setGranted] = useState<string | undefined>(hosts[0]?.id);
      const [computerUseMode, setComputerUseMode] = useState<'standard'|'fast'>('standard');
      return <PhoneSettingsSheet open initialGroup={control ? 'computer' : undefined} host={hosts[0]}
        state={{version:'fixture',settings:null,computerUseMode,activeConnectionId:saved.id,connections:[saved],hosts,capabilities:{accessibility:true,notifications:true,taskNotifications:!control,remoteControlHost:granted}}}
        syncBusy={{}} syncErrors={{}} onSync={async()=>({supported:true,checkedAt:'',connections:0,received:0,sent:0,conflicts:0,deviceOnly:0})} onClose={()=>{}}
        onChanged={async()=>{
          const last = calls[calls.length-1] as {command:string;args:{hostId:string;enabled:boolean;mode:'standard'|'fast'}};
          if (last?.command === 'mobile_set_computer_use_mode') setComputerUseMode(last.args.mode);
          if (last?.command === 'mobile_phone_control') setGranted(last.args.enabled ? last.args.hostId : undefined);
        }} onForgot={()=>{}}/>;
    }
    createRoot(host).render(<I18nProvider><Settings/></I18nProvider>);
    return;
  }
  const searchAccounts = ['one', 'two'].map(id => ({id, name:'DeepSeek', model:'deepseek-flash', provider:'deep_seek',baseUrl:null,supportsDeepseekSearch:true}));
  createRoot(host).render(<I18nProvider><MobileDialog title="Settings" onClose={() => {}}>{kind === 'speech' ? <><LocaleSwitch/><PhoneSpeechSettings open/></> : kind === 'storage' ? <ConversationStorageManager mobile service={storage} onClose={()=>{}} onChanged={()=>{}}/> : <PhoneWebSettings connections={searchAccounts}/>}</MobileDialog></I18nProvider>);
}
