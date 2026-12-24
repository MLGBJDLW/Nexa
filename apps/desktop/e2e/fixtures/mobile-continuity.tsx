import { WorkspaceSheet } from '../../../mobile/src/WorkspaceSheet';
import { LocalChat } from '../../../mobile/src/LocalChat';
import { mockIPC } from '@tauri-apps/api/mocks';
import { emit as emitNative } from '@tauri-apps/api/event';
import { createRoot } from 'react-dom/client';
import { applyTheme, getInitialTheme } from '../../src/lib/theme';
import { I18nProvider } from '../../src/i18n';
import { RemoteChat } from '../../src/features/remote/RemoteChat';
import type { NativeSpeechProgress, RemoteChatClient, RemoteEnvelope } from '../../src/features/remote/remoteClient';
import { phoneChatProjects } from '../../../mobile/src/phoneChatProjects';
import '../../../mobile/src/mobile.css';
export function renderMobileContinuity() {
  const params = new URLSearchParams(location.search);
  localStorage.setItem('nexa-locale', params.get('locale') ?? 'en');
  if(params.has('working-set')){
    let stored=false;
    let access: 'available' | 'protected' | 'unavailable' = 'available';
    const media = params.get('working-set') === 'image';
    const path = 'pocket://fixture-citation/' + (media ? 'field.png' : 'field.txt');
    const calls: {action?:string;relativePath?:string;expectedHash?:string}[] = [];
    let pause = false;
    let release: (()=>void) | undefined;
    (window as any).__POCKET__ = {
      calls, hold:() => { pause = true; }, pending:() => !!release, release:() => release?.(),
      revise:async (status: typeof access) => { access=status; stored=false; await emitNative('privacy:revoked',{revision:status}); },
    };
    mockIPC(async (cmd,args)=>{
      const input=args as {action?:string;relativePath?:string;expectedHash?:string;request?:{action:string;query?:string};params?:{request?:{action:string}}};
      const action=input.request?.action??input.params?.request?.action;
      if(cmd==='mobile_workspace'&&action==='savePack'){stored=true;return null;}
      if(cmd==='mobile_workspace'&&action==='listPacks')return stored?[{host:'pc',id:'set',title:'Notebook',count:1}]:[];
      if(cmd==='mobile_workspace'&&action==='offline') {
        const content=access==='available'?'Amber sandstone':'Permitted passage';
        return stored && (!input.request?.query || content.includes(input.request.query)) ? [{
          id:1,title:'Field report',originalStatus:access,
          path:access==='available'?path:access==='unavailable'?'Inbox/legacy.txt':null,content,
          reference:{documentHash:'hash',locator:media?{kind:'unknown'}:{kind:'text',lineStart:1,lineEnd:1}},
        }]:[];
      }
      if(cmd==='mobile_files'){
        if(input.action==='list')return [];
        calls.push({...input});
        if(access!=='available' || input.relativePath!==path)throw new Error('The offline original was revoked.');
        if(input.action==='preview')return {path,displayName:media?'field.png':'field.txt',kind:media?'image':'text',
          extension:media?'.png':'.txt',content:media?null:'Private document body',hash:'hash'};
        if(input.action==='data'){
          if(input.expectedHash!=='hash')throw new Error('Expected a verified revision.');
          if(pause)await new Promise<void>(resolve=>{release=resolve;});
          return 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';
        }
      }
      if(cmd==='mobile_remote'&&action==='offers')return stored?[]:[{id:'offer',title:'Notebook'}];
      if(cmd==='mobile_remote'&&action==='projects')return {projects:[],memberships:{}};
      if(cmd==='mobile_local'||(cmd==='mobile_remote'&&!action))return {items:[],nextCursor:null};
      return [];
    },{shouldMockEvents:true});
    const grant=['portable-workspace-v1'];const node=document.createElement('main');document.body.append(node);
    createRoot(node).render(<I18nProvider><WorkspaceSheet initialHost="pc" hosts={[{id:'pc',endpoint:'https://pc.local',token:'fixture',device:{id:'phone',name:'Phone',capabilities:grant},manifest:{hostName:'Desk',serverId:'pc',endpoints:[],reconnectGraceSeconds:30,capabilities:grant}}]} onClose={()=>{}}/></I18nProvider>);
    return;
  }
  const actions: {method:string;params:any}[] = [];
  const listeners = new Set<(event:RemoteEnvelope)=>void>();
  let chats = [{id:'old',title:'Previous work',model:'model'}];
  const failedRun = params.has('failed-chat')
    ? { id: 'failed', status: 'failed', errorMessage: 'Previous question failed' } : null;
  if (failedRun) localStorage.setItem('nexa.remote.chat.mobile-fixture', 'old');
  const projectsFixture = params.has('projects');
  const hostId = params.get('host');
  if (projectsFixture) {
    let interruptNewChatMove = params.has('interrupt');
    applyTheme(getInitialTheme());
    document.documentElement.dataset.remote = 'true';
    if (params.has('paged')) {
      chats.push({id:'middle',title:'Middle chat',model:'model'}, {id:'earliest',title:'Earliest chat',model:'model'});
    }
    // Simulate only the native store: the drawer and the Tauri command adapter
    // are production code. Persist through page reload and isolate host IDs.
    (window as any).__TAURI_INTERNALS__ = { invoke: async (command: string, args: {
      hostId: string | null; action: string; projectId?: string | null; name?: string; conversationId?: string;
    }) => {
      const key = 'fixture.chatProjects.' + (args.hostId ?? 'phone');
      const state: {projects: {id:string;name:string}[];memberships: Record<string,string>} =
        JSON.parse(localStorage.getItem(key) ?? '{"projects":[],"memberships":{}}');
      if (command === 'mobile_project_chats') return chats.filter(chat => state.memberships[chat.id] === args.projectId);
      if (command !== 'mobile_chat_projects') throw new Error(command);
      if (args.action === 'create') state.projects.push({id:args.projectId!,name:args.name!});
      if (args.action === 'move' && args.conversationId) {
        if (interruptNewChatMove && args.conversationId === 'created') {
          interruptNewChatMove = false;
          throw new Error('Project move interrupted');
        }
        if (args.projectId) state.memberships[args.conversationId] = args.projectId;
        else delete state.memberships[args.conversationId];
      }
      if (args.action === 'rename') state.projects.find(item => item.id === args.projectId)!.name = args.name!;
      if (args.action === 'delete') {
        state.projects = state.projects.filter(item => item.id !== args.projectId);
        state.memberships = Object.fromEntries(Object.entries(state.memberships).filter(([, id]) => id !== args.projectId));
      }
      localStorage.setItem(key, JSON.stringify(state));
      return state;
    }};
  }
  let archived: typeof chats = [];
  let holdArchive = false;
  let releaseArchive: (()=>void) | null = null;
  let run: any = null;
  let messages: any[] = [];
  let historicalContentReads = 0;
  const fieldTarget = params.get('field-note');
  const mediaFixture = params.has('media') || !!fieldTarget;
  let media: any[] = mediaFixture ? JSON.parse(sessionStorage.getItem('fixture-media') || '[]') : [];
  if (mediaFixture && media.length) {
    localStorage.setItem('nexa.remote.chat.mobile-fixture', 'created');
    messages = [{id:'photo-user',role:'user',content:'Photo',totalChars:5,sortOrder:1,attachments:media.map(({mediaType,originalName},index)=>({index,mediaType,originalName}))}];
  }
  const events: any[] = [];
  const emit = (kind: string, payload: unknown, presentation: {displayKind?:string;label?:string} = {}) => {
    const event = {version:2,runId:'run',turnId:'turn',eventSeq:events.length+1,kind,visibility:'user',label:activityFixture?'处理中':'Working',payload,...presentation};
    events.push(event); listeners.forEach(listener=>listener({event:'agent://run-event',payload:{conversationId:'created',runEvent:event}}));
  };
  const activityFixture = new URLSearchParams(location.search).has('activity');
  let pendingApproval = false;
  if (activityFixture) {
    applyTheme(getInitialTheme());
    document.documentElement.dataset.remote = 'true';
    localStorage.setItem('nexa-locale', 'zh-CN');
    chats = [{id:'created',title:'Report review',model:'model'}];
    localStorage.setItem('nexa.remote.chat.mobile-fixture', 'created');
    messages = [
      { id:'user1', role:'user', content:'核对第一份报表。', sortOrder:1 },
      { id:'old-step', role:'assistant', content:'', thinking:'读取第一份报表。', intermediate:true, toolCalls:[{id:'old-file',name:'read_file'}], sortOrder:2 },
      { id:'steering', role:'user', content:'请重点核对合计金额。', continuesTurn:true, sortOrder:3 },
      { id:'old-check', role:'assistant', content:'', thinking:'核对表格里的金额。', intermediate:true, toolCalls:[{id:'old-search',name:'search_table'}], sortOrder:4 },
      { id:'old-final', role:'assistant', content:'第一份报表的合计金额一致。', sortOrder:5 },
      { id:'user2', role:'user', content:'第二份报表有几个部分？', sortOrder:6 },
    ].map(row => ({...row,totalChars:row.content.length}));
    const historicalAnswer = messages.find(message => message.id === 'old-final')!;
    // Track both rerendering an old answer and walking the history for its id.
    for (const key of ['id', 'content'] as const) {
      const original = historicalAnswer[key];
      Object.defineProperty(historicalAnswer, key, { enumerable: true, get: () => {
        historicalContentReads++;
        return original;
      }});
    }
    const persisted = sessionStorage.getItem('fixture-completed-turn');
    if (persisted) messages.push(...JSON.parse(persisted));
    else {
      run = {id:'run',status:'running',userMessageId:'user2'};
      pendingApproval = true;
      emit('outputSnapshot',{channel:'thinking',blockId:'think',text:'读取第二份报表的目录。'});
      emit('toolStarted',{run:{callId:'current-file',toolName:'read_section',status:'running'}});
      emit('toolCompleted',{run:{callId:'current-file',toolName:'read_section',status:'completed',content:'已找到三个部分。'}});
      emit('outputSnapshot',{channel:'answer',blockId:'answer',text:'第二份报表有三个部分。'});
    }
  }
  const pagedActivity = params.get('pagedActivity');
  if (pagedActivity) {
    chats = [{id:'created',title:'Long task',model:'model'}];
    localStorage.setItem('nexa.remote.chat.mobile-fixture', 'created');
    messages = Array.from({length:30}, (_, index) => ({
      id:'record-' + index, role:'assistant', content:'', totalChars:0, intermediate:true, sortOrder:10 + index,
      toolCalls:[{id:'call-' + index, name:'saved_step'}], ...(index === 0 ? {precedingUserId:'original'} : {}),
    }));
    run = {id:'run',status:'running',userMessageId:pagedActivity === 'same' ? 'original' : 'newer'};
    emit('toolStarted', {run:{callId:'live-file',toolName:'active_step',status:'running'}});
  }
  const composerFixture = new URLSearchParams(location.search).has('composer');
  let speechRequest: { id?: string; resolve: (value: string) => void; reject: (error: Error) => void } | undefined;
  const nativeSpeech = {
    listen: (_language: string, id?: string, update?: (event: NativeSpeechProgress) => void) => new Promise<string>((resolve, reject) => {
      actions.push({method:'speech.listen',params:{id}}); speechRequest = { id, resolve, reject };
      (window as any).__PHONE_SPEECH_SAMPLE__ = update;
    }),
    finish: async (id?: string) => { actions.push({method:'speech.finish',params:{id}}); if (speechRequest && speechRequest.id === id) { speechRequest.resolve('Hello from dictation'); speechRequest = undefined; } },
    cancel: async (id?: string) => { actions.push({method:'speech.cancel',params:{id}}); if (speechRequest && speechRequest.id === id) { speechRequest.reject(new Error('speech_cancelled')); speechRequest = undefined; } },
    speak: async () => {}, stop: async () => {},
  };
  let schedules: {id:string;definitionRevision:number;enabled:boolean;name:string}[] = [];
  const client = {
    paired:{token:'',device:{id:'fixture',name:'Phone'},manifest:{serverId:'mobile-fixture',endpoints:[],reconnectGraceSeconds:0,capabilities:['chat-search-v1','chat-archive-search-v1','chat-steering-v1','chat-schedules-v1','chat-tasks-v1','chat-refine-v1']}},
    state:{phase:'connected',endpoint:null}, conversationManagementAvailable:true, archivedDeletionAvailable:true, voiceAvailable:false, modelPickerAvailable:false, composerOptionsAvailable:composerFixture, approvalModeAvailable:composerFixture, nativeSpeech: composerFixture ? nativeSpeech : undefined,
    subscribe:(listener:(event:RemoteEnvelope)=>void)=>{listeners.add(listener);return()=>listeners.delete(listener);},
    subscribeConnection:()=>()=>{},
    async rpc(method:string,params:any={}) {
      actions.push({method,params});
      if (method==='connections.list') return [{id:'connection',name:'Provider',model:'model',isDefault:true}];
      if (method==='chat.search' && params.archived) return {items: archived.filter(item => item.id==='e' && params.query==='decision')
        .map(item => ({id:item.id,title:item.title,messageId:'archived-note',messageOrder:6,snippet:'A previous decision.'})),next:null};
      if (method==='chat.read' && params.conversationId==='e' && params.beforeOrder===7) return {messages:[{id:'archived-note',role:'user',content:'A previous decision.',sortOrder:6,totalChars:20}],beforeOrder:null};
      if (method==='chat.search') return {items:params.query==='旧记录' ? [{id:'old',title:'Previous work',messageId:'historical',messageOrder:7,snippet:'旧记录的正文'}] : [],next:null};
      if (method==='chat.read' && params.beforeOrder===8) return {messages:[{id:'historical',role:'user',content:'旧记录的正文',totalChars:6,sortOrder:7}],beforeOrder:null};
      if (method==='chat.tasks') return {items:[{id:'run-old',conversationId:'old',title:'Previous task',status:'running',updatedAt:'2026-11-28T00:00:00Z'}],nextCursor:null};
      if (method==='chat.refineDraft') return 'Compare the supplied options against the stated requirements.';
      if (method==='chat.list') {
        if (!projectsFixture || !new URLSearchParams(location.search).has('paged')) return {items:chats,nextCursor:null};
        const start = params.before ? chats.findIndex(item => item.id === params.before) + 1 : 0;
        return {items:chats.slice(start,start+1),nextCursor: start+1 < chats.length ? chats[start].id : null};
      }
      if (method==='chat.schedules') {
        const input=params.input;
        if (input.action==='preview') return {occurrences:[{scheduledFor:'2026-11-07T01:00:00Z'}]};
        if (input.action==='list') return {tasks:schedules};
        if (input.action==='create') schedules.push({...input,id:'job',enabled:true,definitionRevision:1,
          trigger:{kind:'schedule',cron:input.cron},scheduleConfig:{timezone:input.timezone},approvalPolicy:{allowedTools:input.allowedTools,requireBeforeRun:input.requireApproval}});
        if (input.action==='pause') schedules=schedules.map(job=>({...job,enabled:false,definitionRevision:2}));
        if (input.action==='delete') schedules=schedules.filter(job=>job.id!==input.id);
        return {};
      }
      if (method==='chat.archived') { const start=params.before?archived.findIndex(item=>item.id===params.before)+1:0; const items=archived.slice(start,start+2); const page={items,nextCursor:start+2<archived.length?items[items.length-1].id:null}; if(holdArchive) {holdArchive=false;return new Promise(resolve=>{releaseArchive=()=>{releaseArchive=null;resolve(page);};});} return page; }
      if (method==='chat.restore') {chats.push(...archived.filter(item=>item.id===params.conversationId));archived=archived.filter(item=>item.id!==params.conversationId);return null;}
      if (method==='chat.create') { const item={id:'created',title:'New work',model:'model'};chats=[item,...chats];return item; }
      if (method==='chat.start') {
        if (mediaFixture) {
          media = params.attachments; sessionStorage.setItem('fixture-media',JSON.stringify(media));
          messages = [{id:'photo-user',role:'user',content:params.message,totalChars:params.message.length,sortOrder:1,attachments:media.map(({mediaType,originalName}:any,index:number)=>({index,mediaType,originalName}))}];
        }
        run={id:'run',status:'running',userMessageId:mediaFixture?'photo-user':undefined};return {};
      }
      if (method==='chat.attachment') return media[params.index];
      if (method==='chat.steer') {
        if (params.runId !== run?.id || params.conversationId !== 'created') throw new Error('Wrong steering target');
        messages.push({id:'clarification',role:'user',steering:true,continuesTurn:true,content:params.message,totalChars:[...params.message].length,sortOrder:7});
        emit('status', {}, {displayKind:'steering', label:params.message});
        return {};
      }
      if (method==='chat.stop') {
        if ((window as any).__MOBILE_CONTINUITY__.holdStop) return new Promise((_,reject) => {
          (window as any).__MOBILE_CONTINUITY__.rejectStop=()=>reject(new Error('Late Stop failure'));
        });
        run.status='cancelled';emit('done',{status:'cancelled'});return {};
      }
      if (method==='chat.resume') return {run:params.conversationId==='created'?run:failedRun,events:events.filter(event=>event.eventSeq>(params.afterSequence||0)),hasMore:false,nextSequence:events.length,durableHighWater:events.length};
      if (method==='chat.read') return {messages,beforeOrder:pagedActivity ? 10 : null};
      if (method==='chat.deleteArchived') {const previous=archived.length;archived=archived.filter(item=>item.id!==params.conversationId);return previous-archived.length;}
      if (method==='chat.archive'||method==='chat.delete') {if(method==='chat.archive') archived.push(...chats.filter(item=>item.id===params.conversationId)); chats=chats.filter(item=>item.id!==params.conversationId);if(method==='chat.delete') archived=archived.filter(item=>item.id!==params.conversationId);return 1;}
      if (method==='approvals.list') return pendingApproval ? [{runId:'run',request:{id:'check',toolName:'verify_report',reason:'允许核对第二份报表吗？',targetValue:'report',argumentsPreview:'{}'}}] : [];
      if (method==='approvals.respond' && activityFixture) {
        pendingApproval = false;
        const current = [
          {id:'step2',role:'assistant',content:'',totalChars:0,sortOrder:7,intermediate:true,thinking:'读取第二份报表的目录。',toolCalls:[{id:'current-file',name:'read_section'}]},
          {id:'final2',role:'assistant',content:'第二份报表有三个部分。',totalChars:'第二份报表有三个部分。'.length,sortOrder:8},
        ];
        messages.push(...current);
        sessionStorage.setItem('fixture-completed-turn', JSON.stringify(current));
        run = {id:'run',status:'completed',userMessageId:'user2',finalMessageId:'final2'};
        emit('done',{assistantMessageId:'final2',status:'completed'});
        return {};
      }
      if (method==='interactions.list') return [];
      throw new Error(method);
    },
  } as unknown as RemoteChatClient;
  const pngHash = '62439026688e1c3693767c6bbe3763b232867f9f111f2f35e00f912b480ce149';
  const pngUrl = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';
  const field = {
    saved: [] as {name:string; content:string; photo:boolean; path:string}[],
    reads: [] as {path:string; expectedHash?:string}[],
    fail: false, hold: false, release: () => {},
  };
  if (fieldTarget) (window as any).__FIELD_NOTES__ = field;
  const captures = fieldTarget ? {
    saveCapture: async (name:string, content:string, photo:boolean) => {
      const path = 'Inbox/' + pngHash + '-' + name;
      field.saved.push({name, content, photo, path});
      return path;
    },
    readCapturePhoto: fieldTarget === 'computer' ? async (path:string, expectedHash?:string) => {
      field.reads.push({path, expectedHash});
      if (field.hold) await new Promise<void>(resolve => { field.release = resolve; });
      if (field.fail) throw new Error('Phone photo is missing');
      if (expectedHash !== pngHash) throw new Error('The file changed since its preview was opened.');
      return pngUrl;
    } : undefined,
  } : {};
  (window as any).__MOBILE_CONTINUITY__={actions,emit,historyReads:()=>historicalContentReads,resetHistoryReads:()=>{historicalContentReads=0;},removeArchived:(id:string)=>{archived=archived.filter(item=>item.id!==id);},restoreArchived:(id:string)=>{chats.push(...archived.filter(item=>item.id===id));archived=archived.filter(item=>item.id!==id);},seedArchives:()=>{archived=['a','b','c','d','e'].map(id=>({id,title:'Archived '+id,model:'model'}));},finish:(content='Final report: all three sections are consistent.')=>{messages=[{id:'intro',role:'assistant',content:'I will inspect the report.',totalChars:26,sortOrder:1,intermediate:true},{id:'final',role:'assistant',content,totalChars:[...content].length,sortOrder:2}];run={...run,status:'completed',finalMessageId:'final'};emit('done',{status:'completed'});},holdArchive:()=>{holdArchive=true;},archivePending:()=>!!releaseArchive,releaseArchive:()=>releaseArchive?.()};
  const host=document.createElement('div');host.className='mobile-app';host.style.cssText='position:fixed;inset:0;z-index:1000;background:var(--color-surface-0)';document.body.appendChild(host);
  if (fieldTarget === 'phone') {
    // Use the actual local client and its user Markdown renderer. Only the native IPC is simulated.
    let phoneModel = { model:'first', reasoningEffort:null, reasoningEnabled:null, thinkingBudget:null };
    mockIPC(async (command,args) => {
      const {action, input, relativePath, expectedHash} = args as any;
      if (params.has('models')) {
        if (command === 'mobile_connection' && action === 'select') {
          phoneModel = (args as any).preference.selection;
          actions.push({method:'mobile_connection', params:args});
          await emitNative('mobile:connections',{changed:false,defaultChanged:true});
          return null;
        }
        if (action === 'connections' && command === 'mobile_local') return [{ id:'account', provider:'open_ai', baseUrl:null,
          name:'API', model:phoneModel.model, isDefault:true, defaultSelection:phoneModel }];
        if (action === 'models') return { connectionId:'account', discoverySucceeded:true, error:null,
          models:['first','second'].map(id => ({id, name:id, vision:true, reasoning:null})) };
      }
      if (command === 'mobile_files' && action === 'data') {
        field.reads.push({path:relativePath, expectedHash});
        if (expectedHash !== pngHash) throw new Error('The file changed since its preview was opened.');
        return pngUrl;
      }
      if (command === 'mobile_local') {
        const methods: Record<string,string> = {connections:'connections.list',list:'chat.list',create:'chat.create',start:'chat.start',messages:'chat.read',events:'chat.resume',approvals:'approvals.list',interactions:'interactions.list'};
        if (methods[action]) return client.rpc(methods[action], action === 'start' ? input.options : input);
      }
      return null;
    }, {shouldMockEvents:true});
    createRoot(host).render(<I18nProvider><LocalChat settings={{providerType:'fixture',baseUrl:null,model:'model'}} presentation={{heading:'Phone',drawerFooter:null,caption:'',onConfigure:()=>{},onFiles:()=>{},...captures}}/></I18nProvider>);
    return;
  }
  createRoot(host).render(<I18nProvider><RemoteChat client={client} initialDraft="" onDraftConsumed={()=>{}} mobile={{heading:activityFixture ? 'Nexa' : 'Phone',drawerFooter:null,caption:'',onConfigure:()=>{},onFiles:()=>{},
    ...captures, projectStore: projectsFixture ? phoneChatProjects(hostId) : undefined}}/></I18nProvider>);
}
