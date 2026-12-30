import { selectControl } from './select-control';
import { roseWaterTheme, waterColor } from './duplex-water';
import { expect, test } from '@playwright/test';

test.use({ launchOptions: { args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'] } });
test.beforeEach(async ({ page, context }) => {
  await context.grantPermissions(['microphone', 'camera']);
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');
    localStorage.setItem('last-health-check-at', String(Date.now()));
    localStorage.setItem('last-insights-at', String(Date.now()));
    const callbacks = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, {event: string; handler: number}>();
    const screen = { shares: [] as {deviceId:string;active:boolean;control:boolean;source:string}[], reads:0, stops:0, hold:false, releases:[] as (()=>void)[] };
    const screenChanged = () => { for (const [id, listener] of listeners) if (listener.event === 'remote:screen-changed') callbacks.get(listener.handler)?.({event:listener.event,id,payload:null}); };
    let seq=1; let lid=1; let delayed=false; let holdReady=false; let failStop=false; let release:(()=>void)|undefined;
    const state={ audio:0, frames:0, stopped:0, starts:0, snapshots:0, earlyAudio:0, tracks:[] as MediaStreamTrack[], snapshot:{id:'live-1',mode:'qwenRealtime',model:'qwen3.5-omni-flash-realtime',phase:'connecting',sampleRate:16000,startedAt:new Date().toISOString(),sequence:0,entries:[] as {id:string;role:string;text:string;atMs:number;complete:boolean}[],metrics:{framesReceived:0,framesSubmitted:0,framesReplaced:0,audioMs:0,lastResponseMs:null as number|null,omittedEntries:0},error:null as string|null} };
    const getUserMedia=navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia=async constraints=>{const stream=await getUserMedia(constraints);state.tracks.push(...stream.getTracks());return stream;};
    const emit=(event:Record<string,unknown>)=>{
      const payload={...event,sessionId:state.snapshot.id,sequence:++state.snapshot.sequence};
      for(const [id,listener] of listeners) if(listener.event==='live:event')callbacks.get(listener.handler)?.({event:'live:event',id,payload});
    };
    const now = new Date().toISOString();
    const config = {id:'openai',name:'OpenAI',provider:'open_ai',model:'gpt-4.1',temperature:0.3,maxTokens:4096,contextWindow:100000,isDefault:true,createdAt:now,updatedAt:now};
    const chat = {id:'voice-chat',title:'Voice chat',provider:config.provider,model:config.model,agentConfigId:config.id,initialAutoTitlePending:false,archivedAt:null,createdAt:now,updatedAt:now};
    let created = false;
    const invoke=async (cmd:string,args:Record<string,unknown>={},options?:{ headers?: HeadersInit })=>{
      switch(cmd){
        case 'plugin:event|listen':{const id=lid++;listeners.set(id,{event:String(args.event),handler:Number(args.handler)});return id;}
        case 'plugin:event|unlisten':listeners.delete(Number(args.eventId));return null;
        case 'remote_screen_status_cmd': { screen.reads++; const snapshot=structuredClone(screen.shares); if(screen.hold)await new Promise<void>(resolve=>screen.releases.push(resolve)); return snapshot; }
        case 'remote_screen_share_cmd': screen.stops++;screen.shares=screen.shares.filter(share=>share.deviceId!==args.deviceId);screenChanged();return {active:false};
        case 'list_desktop_monitors_cmd':return [{ id:'test-monitor', width:1280, height:720, primary:true }];
        case 'capture_desktop_monitor_cmd':{
          if (args.monitorId !== 'test-monitor') throw new Error('Wrong monitor');
          (window as any).__monitorReads = ((window as any).__monitorReads ?? 0) + 1;
          const canvas=document.createElement('canvas');canvas.width=(window as any).__monitorWidth ?? 32;canvas.height=32;
          const jpeg=canvas.toDataURL('image/jpeg').split(',')[1];
          Object.assign(window,{__capturedMonitor:jpeg});return jpeg;
        }
        case 'test_live_handshake_cmd': Object.assign(window, { __testedDuplex:args.selection }); return null;
        case 'meeting_asr_choices_cmd': return [
          {selection:{connectionId:null,presetId:'deepgram-realtime',model:'nova-3'}, nativeDiarization:true, isDefault:true},
          ...['gpt-live-transcribe','gpt-transcribe'].map(model => ({selection:{connectionId:'openai',presetId:'openai-live',model}, account:'Work',nativeDiarization:false,isDefault:false})),
        ];
        case 'live_connections_cmd':{
          if ((window as any).__voiceLookup) await (window as any).__voiceLookup;
          const voice = sessionStorage.getItem('test.workspaceVoice');
          if (voice) return [JSON.parse(voice)];
          return [{id:'qwen',name:'Qwen',model:'qwen-vl',isDefault:true,nativeProtocols:['qwenRealtime'],vision:'supported'},{id:'openai',name:'OpenAI',model:'chat',isDefault:false,nativeProtocols:['openAiRealtime'],duplexVoices:{openAiRealtime:{'gpt-realtime-2.1':{presets:['marin','cedar'],custom:true}}},voiceConversation:true,vision:'supported'},{id:'summary',name:'Summary',model:'deepseek',isDefault:false,nativeProtocols:[],vision:'unsupported'}];
        }
        case 'live_duplex_preference_cmd':return JSON.parse(localStorage.getItem('test.hostVoiceRoute') ?? 'null');
        case 'save_live_duplex_preference_cmd':localStorage.setItem('test.hostVoiceRoute', JSON.stringify(args.selection));return null;
        case 'edit_live_meeting_cmd': {
          const meeting = structuredClone(args.meeting) as any;
          if (meeting.notes.revision !== (state.snapshot as any).meeting.notes.revision) throw new Error('conflicting edit');
          meeting.notes.revision++;
          Object.assign(state.snapshot, {meeting});
          return structuredClone(meeting);
        }
        case 'start_live_cmd':
          if ((args.request as any).meeting) Object.assign(state.snapshot, {
            mode:'incremental', meeting:{...(args.request as any).meeting,notes:{people:{},edits:{},revision:0}},
          });
          Object.assign(window, { __liveRequest: args.request });state.starts++;if(state.snapshot.phase==='stopped'){state.snapshot.phase='connecting';state.snapshot.id='live-'+state.starts;}if(delayed)await new Promise<void>(resolve=>{release=resolve;});return structuredClone(state.snapshot);
        case 'truncate_live_playback_cmd':Object.assign(window, { __truncatedPlayback: args });return null;
        case 'live_snapshot_cmd':state.snapshots++;if(!holdReady)state.snapshot.phase='listening';return structuredClone(state.snapshot);
        case 'live_text_cmd': {
          const fixture = (window as any).__typedLive;
          if (!fixture || args.sessionId !== state.snapshot.id) throw Error('Wrong Live session');
          fixture.sent.push(args);
          if (fixture.fail) throw Error('Receipt unavailable');
          return null;
        }
        case 'live_audio_cmd':if (!(args instanceof Uint8Array) || !args.byteLength || args.byteLength % 2 || new Headers(options?.headers).get('x-nexa-live-session') !== state.snapshot.id) throw new Error('Expected session-scoped raw PCM16 bytes');(window as any).__measureMic?.(args);state.audio++;if(state.snapshot.phase==='connecting')state.earlyAudio++;return null;
        case 'live_frame_cmd':Object.assign(window,{__submittedFrame:args.data});state.frames++;state.snapshot.metrics.framesSubmitted=state.frames;state.snapshot.metrics.lastResponseMs=85;state.snapshot.entries=[{id:'observation',role:'assistant',text:'A diagram is visible. The speaker proposes a Friday deadline.',atMs:1400,complete:false}];emit({type:'entry',entry:state.snapshot.entries[0]});emit({type:'metrics',metrics:state.snapshot.metrics});return null;
        case 'stop_live_cmd':
          state.stopped++;
          if ((window as any).__slowAsr) await new Promise(resolve => { (window as any).__drained = resolve; });
          if(failStop){failStop=false;throw new Error('Stop response lost');}
          state.snapshot.phase='stopped';
          return structuredClone(state.snapshot);
        case 'summarize_live_cmd':return {snapshot:structuredClone(state.snapshot),summary:'Decision: review the diagram by Friday. Owner remains unconfirmed.'};
        case 'list_live_records_cmd':return state.stopped?[{id:state.snapshot.id,startedAt:state.snapshot.startedAt,model:state.snapshot.model}]:[];
        case 'load_live_record_cmd':return {snapshot:structuredClone(state.snapshot),summary:'Archived summary'};
        case 'delete_live_record_cmd': state.stopped=0; return null;
        case 'list_agent_configs_cmd':return [config];
        case 'get_wizard_state_cmd':return {completed:true,language:'en'};
        case 'list_conversations_cmd':return created || sessionStorage.getItem('test.workspaceChat') ? [chat] : [];
        case 'create_conversation_cmd':created=true;return chat;
        case 'update_conversation_model_cmd':return chat;
        case 'agent_chat_cmd':{
          Object.assign(window,{__voiceAgentRequest:args.request});
          if ((window as any).__holdAgent) await new Promise<void>(resolve => Object.assign(window,{__releaseAgent:resolve}));
          return {sessionId:chat.id,turnId:'turn1',runId:'run1',state:(window as any).__holdAgent ? 'running' : {terminal:'completed'}};
        }
        case 'agent_steer_cmd':Object.assign(window,{__voiceSteer:args});return null;
        case 'get_agent_task_run_summary_cmd': return args.runId === 'run1' ? {run:{id:'run1',conversationId:chat.id,turnId:'turn1',status:(window as any).__runPaused ? 'paused' : 'completed',userMessageId:'prompt1'}} : null;
        case 'get_agent_task_runs_cmd':return [{id:'run1',turnId:'turn1',status:(window as any).__runPaused ? 'paused' : 'completed',userMessageId:'prompt1'}];
        case 'live_resolve_delegation_cmd':Object.assign(window,{__voiceToolResult:args});return null;
        case 'get_conversation_timeline_page_cmd':{
          const anchored = args.anchorMessageId === 'prompt1';
          const messages = anchored ? [{id:'transcript2',role:'user',content:'Thanks.'},{id:'result1',role:'assistant',content:'The background check found two records.'}] : [];
          const turns = anchored ? [{id:'turn1',userMessageId:'prompt1',assistantMessageId:'result1'}] : [];
          return {conversation:chat,messages,turns,entries:[],taskRuns:[],range:null,oldestCursor:null,newestCursor:null,hasMoreBefore:false,hasMoreAfter:false};
        }
        case 'list_pending_tool_approvals_cmd':case 'list_interaction_requests_cmd':case 'get_conversation_sources_cmd':case 'list_checkpoints_cmd':case 'list_sources':case 'list_personas_cmd':case 'list_projects_cmd':case 'list_skills_cmd':return [];
        default:return null;
      }
    };
    Object.assign(window,{__live:state,__delayLive:()=>{delayed=true;},__releaseLive:()=>release?.(),__disconnectLive:()=>emit({type:'state',phase:'error',error:'Fixture provider disconnected'})});
    Object.assign(window,{
      __emitLive:emit,
      __emitVoiceRun:(event:Record<string,unknown>)=>{
        const payload = {conversationId:chat.id,runEvent:{version:2,runId:'run1',turnId:'turn1',createdAt:now,visibility:'user',persistence:'durable',importance:'normal',label:'Voice task',...event}};
        for (const [id,listener] of listeners) if (listener.event === 'agent://run-event') callbacks.get(listener.handler)?.({event:listener.event,id,payload});
      },
      __screenStatus:screen,
      __setScreenShare:(active:boolean)=>{screen.shares=active?[{deviceId:'phone-1',active:true,control:true,source:'chosen-window'}]:[];screenChanged();},
      __releaseScreenStatus:()=>{screen.hold=false;screen.releases.splice(0).forEach(resolve=>resolve());},
      __holdReadyLive:()=>{holdReady=true;},
      __failLiveSetup:()=>{state.snapshot.phase='error';state.snapshot.error='Setup failed';emit({type:'state',phase:'error',error:'Setup failed'});},
      __resumeReadyLive:()=>{holdReady=false;state.snapshot.phase='connecting';state.snapshot.error=null;},
      __failNextStop:()=>{failStop=true;},
    });
    Object.assign(window,{__TAURI_INTERNALS__:{invoke,metadata:{currentWindow:{label:'main'}},transformCallback:(cb:(event:unknown)=>void)=>{const id=seq++;callbacks.set(id,cb);return id;},unregisterCallback:(id:number)=>callbacks.delete(id),convertFileSrc:(path:string)=>path},__TAURI_EVENT_PLUGIN_INTERNALS__:{unregisterListener:(_:string,id:number)=>listeners.delete(id)}});
  });
});

async function chooseQwen(page: import('@playwright/test').Page) {
  await page.goto('/live');
  await selectControl(page.getByLabel('Analysis mode'), 'qwenRealtime');
  await selectControl(page.getByLabel('Visual input'), 'camera');
  await page.getByLabel('Observation interval (seconds)',{exact:true}).fill('1');
}
const state = (page:import('@playwright/test').Page)=>page.evaluate(()=>{const s=(window as unknown as {__live:{audio:number;frames:number;stopped:number;starts:number;snapshots:number;earlyAudio:number;tracks:MediaStreamTrack[]}}).__live;return {...s,tracks:s.tracks.map(track=>track.readyState)};});

test('saves a voice default in Settings without starting capture; one click starts after reload', async ({page}) => {
  await page.goto('/settings?tab=providers');
  await page.getByTestId('duplex-settings-panel').getByRole('button', {name:/Duplex voice models/}).click();
  const setup = page.getByTestId('duplex-model-setup');
  await setup.getByRole('button', {name:'Test Connection',exact:true}).click();
  await expect(setup.getByRole('status')).toHaveText('Connection successful');
  expect(await page.evaluate(() => (window as unknown as {__testedDuplex:unknown}).__testedDuplex)).toEqual({
    connectionId:'openai',protocol:'openAiRealtime',model:'gpt-realtime-2.1',
  });
  await setup.getByRole('button', {name:'Save',exact:true}).click();
  await expect(page.getByText('Voice settings saved')).toBeVisible();
  await expect(page).toHaveURL(/\/settings/);
  expect((await state(page)).starts).toBe(0);
  await page.goto('/chat');
  await page.reload();
  const shelf = page.getByTestId('composer-live-shelf');
  const toolbar = page.getByTestId('chat-input-toolbar');
  await expect(toolbar.getByRole('button', {name:'Start voice chat'})).toBeVisible();
  await expect(shelf).toHaveCount(0);
  await expect(page.getByLabel('Visual input')).toHaveCount(0);
  await page.getByTestId('computer-use-toggle').click();
  await page.getByRole('button', {name:'Screen and voice', exact:true}).click();
  const capture = page.getByRole('dialog', {name:'Take screenshot'});
  await expect(page.getByRole('dialog', {name:'Computer Use'})).toBeHidden();
  await capture.getByRole('button', {name:'Live observation',exact:true}).click();
  await expect(page.getByTestId('live-workspace')).toBeVisible();
  await expect(page).toHaveURL(/\/chat$/);
  await page.getByRole('region', {name:'Live observation'}).getByRole('button', {name:'Close', exact:true}).click();
  await expect(page.getByTestId('live-workspace')).toHaveCount(0);
  await expect(page.getByTestId('duplex-model-setup')).toHaveCount(0);
  await page.getByRole('button', {name:'Start voice chat', exact:true}).click();
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(0);
  expect((await state(page)).starts).toBe(1);
});

test('a removed saved connection leads back to voice settings and the same chat after saving', async ({page}) => {
  await page.addInitScript(() => {
    localStorage.setItem('test.hostVoiceRoute', JSON.stringify({connectionId:'removed',protocol:'geminiLive',model:'old'}));
    (window as any).__voiceLookup = new Promise<void>(resolve => { (window as any).__releaseLookup = resolve; });
  });
  await page.goto('/chat/voice-chat');
  await page.evaluate(() => (window as any).__releaseLookup());
  await page.getByTestId('composer-voice-action').click();
  await expect(page).toHaveURL(/duplex=setup/);
  const setup = page.getByTestId('duplex-model-setup');
  await selectControl(setup.getByLabel('Voice provider'), 'openAiRealtime');
  await setup.getByRole('button', {name:'Save',exact:true}).click();
  await expect(page).toHaveURL(/\/chat\/voice-chat$/);
  await expect(page.getByRole('button',{name:'Start voice chat', exact:true})).toBeVisible();
  expect((await state(page)).starts).toBe(0);
});

test('desktop voice conversation plays PCM and truncates only the heard part on interruption', async ({page}) => {
  await page.goto('/live');
  await expect(page.getByTestId('live-workspace')).toBeVisible();
  await expect(page.getByTestId('duplex-model-setup')).toHaveCount(0);
  await expect(page.getByRole('checkbox', {name:/Voice conversation/})).toHaveCount(0);
  await page.evaluate(() => localStorage.setItem('test.hostVoiceRoute', JSON.stringify({connectionId:'openai',protocol:'openAiRealtime',model:'gpt-realtime-2.1',voice:'cedar'})));
  await page.goto('/chat');
  await page.getByRole('button', {name:'Start voice chat',exact:true}).click();
  await expect(page).toHaveURL(/\/chat\/voice-chat$/);
  await expect(page.getByTestId('chat-auto-tts-toggle')).toHaveAttribute('aria-pressed','true');
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(1);
  const request = await page.evaluate(() => (window as any).__liveRequest);
  expect(request).toMatchObject({ connectionId:'openai', protocol:'openAiRealtime', nativeModel:'gpt-realtime-2.1', voice:'cedar', microphone:true, voiceConversation:true, conversationId:'voice-chat' });
  expect(request.chatTools).toBe(true);
  expect(request).not.toHaveProperty('apiKey');
  await page.evaluate(() => {
    const emit = (window as any).__emitLive;
    emit({type:'entry',entry:{id:'spoken',role:'user',text:'Check the records.',complete:true,atMs:500}});
    emit({type:'delegations',pending:[{id:'call1',prompt:'Check the records.'}]});
  });
  await page.getByRole('dialog', {name:'Voice conversation'}).locator('summary').click();
  await expect(page.getByRole('log', {name:'Transcript'})).toContainText('Check the records.');
  expect(await page.getByRole('log', {name:'Transcript'}).evaluate(log => parseFloat(getComputedStyle(log).maxHeight))).toBeGreaterThan(240);
  await expect.poll(() => page.evaluate(() => (window as any).__voiceAgentRequest)).toMatchObject({conversationId:'voice-chat',message:'Check the records.',agentConfigId:'openai'});
  await expect.poll(() => page.evaluate(() => (window as any).__voiceToolResult)).toMatchObject({id:'call1',result:'The background check found two records.'});
  const emitOutput = () => page.evaluate(() => (window as any).__emitLive({
    type:'outputAudio', itemId:'answer', contentIndex:1, data:btoa('\0'.repeat(96_000)),
  }));
  await emitOutput();
  await expect(page.getByText('Speaking', {exact:true})).toBeVisible();
  await page.evaluate(() => (window as any).__emitLive({type:'playbackInterrupted'}));
  await expect(page.getByText('Speaking', {exact:true})).toHaveCount(0);
  const position = await page.evaluate(() => (window as any).__truncatedPlayback);
  expect(position).toMatchObject({sessionId:'live-1', itemId:'answer', contentIndex:1});
  expect(position.audioEndMs).toBeGreaterThanOrEqual(0);
  expect(position.audioEndMs).toBeLessThan(2000);
  await emitOutput();
  await expect(page.getByText('Speaking', {exact:true})).toHaveCount(0);
  // A fast model can generate more than the device can play. Drain the burst
  // until the caller actually interrupts the reply.
  const audioBefore = (await state(page)).audio;
  await page.evaluate(() => {
    const emit = (window as any).__emitLive;
    const data = btoa('\0'.repeat(96_000));
    for (let i = 0; i < 25; i++) emit({type:'outputAudio', itemId:'long-answer', contentIndex:0, data});
  });
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(audioBefore);
  await expect(page.getByText('Speaking', {exact:true})).toBeVisible();
  await expect(page.getByText(/Playback stopped partway/)).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__truncatedPlayback)).toEqual(position);
  await page.evaluate(() => (window as any).__emitLive({type:'playbackInterrupted'}));
  await expect(page.getByText('Speaking', {exact:true})).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__truncatedPlayback)).toMatchObject({sessionId:'live-1', itemId:'long-answer', contentIndex:0});
  expect((await state(page)).stopped).toBe(0);
  await page.evaluate(() => (window as any).__emitLive({type:'outputAudio', itemId:'next-answer', contentIndex:0, data:btoa('\0'.repeat(96_000))}));
  await expect(page.getByText('Speaking', {exact:true})).toBeVisible();
  await page.getByRole('button', {name:'End voice chat'}).click();
  await expect(page.getByTestId('chat-auto-tts-toggle')).toHaveAttribute('aria-pressed','false');
});

test('a delayed speaker loopback stays silent on the wire and the user can talk over it', async ({ page }) => {
  await page.goto('/chat');
  await page.evaluate(() => {
    // A virtual cable carries the real Web Audio output back to the captured
    // MediaStream. An independent oscillator stands in for the person speaking.
    const w = window as any;
    const connect = AudioNode.prototype.connect;
    let sink: MediaStreamAudioDestinationNode;
    AudioNode.prototype.connect = function (this: AudioNode, ...args: any[]) {
      const dest = args[0];
      if (!sink && this instanceof AnalyserNode && dest instanceof AudioDestinationNode) {
        const ctx = this.context as AudioContext;
        sink = ctx.createMediaStreamDestination();
        const delay = ctx.createDelay();
        delay.delayTime.value = 0.085;
        const meter = ctx.createAnalyser();
        meter.fftSize = 256;
        Reflect.apply(connect, this, [delay]);
        delay.connect(meter).connect(sink);
        w.__speakerLevel = () => {
          const waveform = new Float32Array(meter.fftSize);
          meter.getFloatTimeDomainData(waveform);
          return Math.max(...waveform);
        };
        w.__talk = () => {
          const voice = ctx.createOscillator();
          voice.frequency.value = 877;
          const volume = ctx.createGain();
          volume.gain.value = 0.25;
          voice.connect(volume).connect(sink);
          voice.start();
          voice.stop(ctx.currentTime + 2);
        };
      }
      return Reflect.apply(connect, this, args);
    } as typeof connect;
    navigator.mediaDevices.getUserMedia = async () => sink.stream;
    w.__peaks = [];
    w.__measureMic = (bytes: Uint8Array) => {
      const samples = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
      let peak = 0;
      for (let i = 0; i < samples.byteLength; i += 2) peak = Math.max(peak, Math.abs(samples.getInt16(i, true)));
      w.__peaks.push(peak);
    };
  });
  await page.getByRole('button', { name: 'Start voice chat', exact: true }).click();
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(2);
  await page.evaluate(() => {
    const pcm = new Int16Array(24_000 * 4);
    for (let i = 0; i < pcm.length; i++) {
      const t = i / 24_000;
      pcm[i] = Math.round(6000 * Math.sin(2 * Math.PI * (155 * t + 25 * t * t)) + 3500 * Math.sin(2 * Math.PI * 470 * t));
    }
    const data = Array.from(new Uint8Array(pcm.buffer), b => String.fromCharCode(b)).join('');
    (window as any).__emitLive({ type: 'outputAudio', itemId: 'speaker', contentIndex: 0, data: btoa(data) });
  });
  await expect.poll(() => page.evaluate(() => (window as any).__speakerLevel())).toBeGreaterThan(0.08);
  await page.evaluate(() => { (window as any).__peaks.length = 0; });
  await expect.poll(() => page.evaluate(() => (window as any).__peaks.filter((p: number) => p === 0).length)).toBeGreaterThanOrEqual(6);
  expect(await page.evaluate(() => (window as any).__speakerLevel())).toBeGreaterThan(0.08);
  await page.evaluate(() => { (window as any).__peaks.length = 0; (window as any).__talk(); });
  await expect.poll(() => page.evaluate(() => (window as any).__peaks.filter((p: number) => p > 4000).length)).toBeGreaterThanOrEqual(3);
  await page.getByRole('button', { name: 'End voice chat' }).click();
});

test('typed Live corrections use the muted session, keep rejected drafts and respect IME composition', async ({ page }) => {
  await page.goto('/chat');
  const voice = page.getByTestId('chat-duplex-control');
  await expect(voice.getByRole('button', {name:'Start voice chat', exact:true})).toBeEnabled();
  await page.evaluate(() => {
    (window as any).__live.snapshot.textInput = true;
    (window as any).__typedLive = {sent:[], fail:true};
  });
  await voice.getByRole('button', {name:'Start voice chat', exact:true}).click();
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(0);
  await voice.getByRole('button', {name:'Mute microphone', exact:true}).click();
  const editor = voice.getByTestId('live-text-input');
  const input = editor.getByRole('textbox');
  await input.fill('先别点击，标出这个按钮');
  await input.dispatchEvent('keydown', {key:'Enter', code:'Enter', isComposing:true});
  await input.press('Shift+Enter');
  await input.pressSequentially('Please');
  const sent = () => page.evaluate(() => (window as any).__typedLive.sent);
  expect(await sent()).toEqual([]);
  await input.press('Enter');
  await expect(editor.getByRole('alert')).toContainText('Receipt unavailable');
  await expect(input).toHaveValue('先别点击，标出这个按钮\nPlease');
  await page.evaluate(() => { (window as any).__typedLive.fail = false; });
  await input.fill('只标记，不点击');
  await editor.getByRole('button', {name:'Send'}).click();
  await expect(input).toHaveValue('');
  expect(await sent()).toEqual([
    {sessionId:'live-1', text:'先别点击，标出这个按钮\nPlease'},
    {sessionId:'live-1', text:'只标记，不点击'},
  ]);
  expect(await state(page)).toMatchObject({starts:1,stopped:0});
  await expect(voice.getByRole('button', {name:'Unmute microphone'})).toHaveAttribute('aria-pressed','true');
  // After a lost receipt the session ID is retained only to retry Stop.
  const hangUp = voice.getByRole('button', {name:'End voice chat', exact:true});
  await input.fill('Do not send after hang-up');
  await page.evaluate(() => { (window as any).__slowAsr = true; (window as any).__failNextStop(); });
  await hangUp.click();
  await expect.poll(async () => (await state(page)).stopped).toBe(1);
  await expect(editor.getByRole('button', {name:'Send'})).toBeDisabled();
  await input.press('Enter');
  await page.evaluate(() => { (window as any).__slowAsr = false; (window as any).__drained(); });
  await expect(voice.getByRole('alert')).toContainText('Stop response lost');
  await expect(editor.getByRole('button', {name:'Send'})).toBeDisabled();
  await input.press('Enter');
  expect(await sent()).toHaveLength(2);
  await hangUp.click();
  await expect(editor).toHaveCount(0);
});

test('mute keeps the call open, hang up closes the mic, and restart needs one click', async ({ page }, info) => {
  await page.goto('/chat');
  const voice = page.getByTestId('chat-duplex-control');
  const dictation = voice.getByTitle(/Hold the message box to dictate/);
  await expect(dictation).toBeVisible();
  await voice.getByRole('button', { name: 'Start voice chat', exact: true }).click();
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(0);
  await expect(dictation).toHaveCount(0);
  const dialog = voice.getByRole('dialog',{name:'Voice conversation'});
  await page.evaluate(async () => (await import('/src/lib/theme.ts')).applyTheme('light'));
  await expect.poll(async () => Math.min(...await waterColor(dialog))).toBeGreaterThan(175);
  await dialog.screenshot({path:info.outputPath('desktop-water-light.png')});
  await dialog.getByRole('combobox',{name:'Water scene'}).selectOption('stream');
  await page.evaluate(async () => (await import('/src/lib/theme.ts')).applyTheme('midnight'));
  await expect.poll(async () => Math.max(...await waterColor(dialog))).toBeLessThan(100);
  await dialog.screenshot({path:info.outputPath('desktop-water-midnight.png')});
  await dialog.getByRole('combobox',{name:'Water scene'}).selectOption('moonpool');
  await page.evaluate(async theme => {
    const { applyCustomTheme } = await import('/src/lib/themeProfile.ts');
    applyCustomTheme(theme);
  }, roseWaterTheme);
  await expect.poll(async () => { const [r,g] = await waterColor(dialog); return r-g; }).toBeGreaterThan(30);
  await expect(dialog.getByRole('heading')).toHaveCSS('color','rgb(255, 233, 227)');
  await dialog.screenshot({path:info.outputPath('desktop-water-rose.png')});
  expect((await state(page)).starts).toBe(1);
  await voice.getByRole('button', { name: 'Mute microphone', exact: true }).click();
  await expect(voice.getByText('Microphone muted', { exact: true })).toBeVisible();
  const micEnabled = () => page.evaluate(() => (window as any).__live.tracks.find((track: MediaStreamTrack) => track.kind === 'audio')?.enabled);
  await expect.poll(micEnabled).toBe(false);
  expect((await state(page)).stopped).toBe(0);
  await page.evaluate(() => (window as any).__emitLive({type:'outputAudio', itemId:'muted-answer', contentIndex:0, data:btoa('\0'.repeat(96000))}));
  await expect(voice.getByText('Speaking', { exact: true })).toBeVisible();
  await expect(voice.getByRole('button', { name: 'Unmute microphone' })).toHaveAttribute('aria-pressed', 'true');
  await voice.getByRole('button', { name: 'Unmute microphone' }).click();
  await expect.poll(micEnabled).toBe(true);
  const prior = (await state(page)).audio;
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(prior);
  await voice.getByRole('button', { name: 'End voice chat', exact: true }).click();
  await expect(voice.getByText('Voice chat ended', { exact: true })).toBeVisible();
  await expect(dictation).toBeVisible();
  expect((await state(page)).tracks.every(track => track === 'ended')).toBe(true);
  await voice.getByRole('button', { name: 'Start voice chat again', exact: true }).click();
  await expect(voice.getByText('Listening', { exact: true })).toBeVisible();
  expect((await state(page)).starts).toBe(2);
  await expect(voice.getByTestId('duplex-model-setup')).toHaveCount(0);
  // A normal server close can race audio still playing on the device.
  await page.evaluate(() => {
    const emit = (window as any).__emitLive;
    emit({type:'outputAudio', itemId:'goodbye', contentIndex:0, data:btoa('\0'.repeat(72000))});
    emit({type:'state', phase:'stopped', error:null});
  });
  await expect.poll(async () => (await state(page)).tracks.every(track => track === 'ended')).toBe(true);
  await expect(voice.getByText('Speaking', { exact:true })).toBeVisible();
  await expect(voice.getByText('Voice chat ended', { exact:true })).toBeVisible();
});

test('hanging up during connection closes the late session without opening the microphone', async ({ page }) => {
  await page.goto('/chat');
  await page.evaluate(() => (window as any).__delayLive());
  const voice = page.getByTestId('chat-duplex-control');
  await voice.getByRole('button', { name: 'Start voice chat', exact: true }).click();
  await expect.poll(async () => (await state(page)).starts).toBe(1);
  await voice.getByRole('button', { name: 'End voice chat' }).click();
  await page.evaluate(() => (window as any).__releaseLive());
  await expect(voice.getByText('Voice chat ended', { exact: true })).toBeVisible();
  expect((await state(page)).stopped).toBe(1);
  expect((await state(page)).tracks).toHaveLength(0);
});

test('denied microphone permission can be retried with the same voice settings', async ({ page }) => {
  await page.goto('/chat');
  await page.evaluate(() => {
    const capture = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async constraints => {
      navigator.mediaDevices.getUserMedia = capture;
      throw new DOMException(String(constraints?.audio), 'NotAllowedError');
    };
  });
  const voice = page.getByTestId('chat-duplex-control');
  await voice.getByRole('button', { name: 'Start voice chat', exact: true }).click();
  await expect(voice.getByRole('alert')).toContainText('Allow Nexa to use the microphone');
  await expect(voice.getByRole('alert').filter({hasText:'Microphone off'})).toBeVisible();
  expect((await state(page)).tracks).toHaveLength(0);
  await voice.getByRole('button', { name: 'Start voice chat again', exact: true }).click();
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(0);
  expect((await state(page)).starts).toBe(2);
});

test('a lost hang-up response during connection keeps the session available to close again', async ({ page }) => {
  await page.goto('/chat');
  await page.evaluate(() => { (window as any).__delayLive(); (window as any).__failNextStop(); });
  const voice = page.getByTestId('chat-duplex-control');
  await voice.getByRole('button', { name: 'Start voice chat', exact: true }).click();
  await expect.poll(async () => (await state(page)).starts).toBe(1);
  const hangUp = voice.getByRole('button', { name: 'End voice chat' });
  await hangUp.click();
  await page.evaluate(() => (window as any).__releaseLive());
  await expect(voice.getByRole('alert')).toContainText('Stop response lost');
  await expect(voice.getByText('Voice chat ended', { exact: true })).toHaveCount(0);
  await hangUp.click();
  await expect(voice.getByText('Voice chat ended', { exact: true })).toBeVisible();
  expect((await state(page)).tracks).toHaveLength(0);
  expect((await state(page)).stopped).toBe(2);
});

test('voice corrections steer the running task after launch and keep the unsent draft', async ({ page }) => {
  await page.goto('/chat');
  const editor = page.getByRole('textbox', {name:'Type a message...',exact:true});
  await editor.fill('Keep this unsent draft.');
  await page.getByTestId('chat-plan-mode').click();
  await page.getByTestId('screen-capture-toggle').click();
  await selectControl(page.getByRole('combobox', {name:'Visual input'}), 'camera');
  await page.getByRole('button', {name:'Start voice chat',exact:true}).click();
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(0);
  await expect(page.getByLabel('Capture preview')).toBeVisible();
  await page.evaluate(() => {
    (window as any).__holdAgent = true;
    (window as any).__emitLive({type:'delegations',pending:[{id:'first',prompt:'Check the records.'},{id:'second',prompt:'Only check this month.'}]});
  });
  await expect.poll(() => page.evaluate(() => !!(window as any).__releaseAgent)).toBe(true);
  expect(await page.evaluate(() => (window as any).__voiceAgentRequest.executionMode)).toBe('plan');
  expect(await page.evaluate(() => (window as any).__voiceSteer)).toBeUndefined();
  await page.evaluate(() => (window as any).__releaseAgent());
  await expect.poll(() => page.evaluate(() => (window as any).__voiceSteer)).toMatchObject({conversationId:'voice-chat',message:'Only check this month.'});
  await expect.poll(() => page.evaluate(() => (window as any).__voiceToolResult)).toMatchObject({id:'second',result:'The running chat task received this update.'});
  await page.evaluate(() => {
    (window as any).__runPaused = true;
    const emit = (window as any).__emitVoiceRun;
    emit({eventSeq:1,kind:'outputDelta',phase:'responding',displayKind:'output',payload:{channel:'answer',blockId:'answer',offset:0,delta:'I have started reading the records.'}});
    emit({eventSeq:2,kind:'status',phase:'paused',status:'paused',displayKind:'status',payload:{content:'Paused'}});
  });
  await expect.poll(() => page.evaluate(() => (window as any).__voiceToolResult)).toMatchObject({id:'first',result:'The task is paused. Resume it in this chat.'});
  await expect.poll(() => editor.evaluate(el => el instanceof HTMLTextAreaElement ? el.value : el.textContent)).toBe('Keep this unsent draft.');
  await page.evaluate(() => window.dispatchEvent(new Event('nexa:activityStopped')));
  await expect(page.getByRole('status').filter({hasText:'Voice chat ended'})).toBeVisible();
  await expect.poll(async () => (await state(page)).tracks.every(track=>track==='ended')).toBe(true);
  await page.getByTestId('screen-capture-toggle').click();
  await expect(page.getByRole('button',{name:'Start voice chat again',exact:true})).toBeEnabled();
  await expect(page.getByRole('combobox',{name:'Visual input'})).toContainText('No video');
});

test('can restart after a terminal event during the initial ready wait',async({page})=>{
  await chooseQwen(page);
  await page.evaluate(()=>(window as unknown as {__holdReadyLive:()=>void}).__holdReadyLive());
  await page.getByRole('button',{name:'Start Live',exact:true}).click();
  await expect.poll(async()=>(await state(page)).snapshots).toBeGreaterThan(0);
  await page.evaluate(()=>(window as unknown as {__failLiveSetup:()=>void}).__failLiveSetup());
  await expect(page.getByRole('alert')).toContainText('Setup failed');
  await expect.poll(async()=>(await state(page)).tracks.every(track=>track==='ended')).toBe(true);
  expect((await state(page)).audio).toBe(0);
  await page.evaluate(()=>(window as unknown as {__resumeReadyLive:()=>void}).__resumeReadyLive());
  await page.getByRole('button',{name:'Start Live',exact:true}).click();
  await expect.poll(async()=>(await state(page)).starts).toBe(2);
  await expect.poll(async()=>(await state(page)).audio).toBeGreaterThan(1);
  await page.getByRole('button',{name:'Stop capture'}).click();
});

for (const recovery of ['retry', 'terminal event'] as const) {
  test(`retains a failed stop for ${recovery} recovery`,async({page})=>{
    await chooseQwen(page);
    await page.getByRole('button',{name:'Start Live',exact:true}).click();
    await expect.poll(async()=>(await state(page)).audio).toBeGreaterThan(1);
    await page.evaluate(()=>(window as unknown as {__failNextStop:()=>void}).__failNextStop());
    await page.getByRole('button',{name:'Stop capture'}).click();
    await expect(page.getByRole('alert')).toContainText('Stop response lost');
    await expect.poll(async()=>(await state(page)).tracks.every(track=>track==='ended')).toBe(true);
    if (recovery === 'retry') {
      await page.getByRole('button',{name:'Stop capture'}).click();
      await expect.poll(async()=>(await state(page)).stopped).toBe(2);
    } else {
      await page.evaluate(()=>(window as unknown as {__disconnectLive:()=>void}).__disconnectLive());
      await expect(page.getByRole('alert')).toContainText('Fixture provider disconnected');
    }
    await expect(page.getByRole('button',{name:'Start Live',exact:true})).toBeVisible();
    await expect(page.getByRole('button',{name:'Stop capture'})).toHaveCount(0);
  });
}

for (const workspace of [false, true]) {
  test(`Qwen Omni Live suggests only available models on a ${workspace ? 'workspace' : 'regional'} endpoint`, async ({page}) => {
    const newer = 'qwen3.8-omni-flash-realtime', older = 'qwen3.5-omni-flash-realtime';
    const models = workspace ? [newer, older] : [older];
    await page.addInitScript(models => {
      sessionStorage.setItem('test.workspaceVoice', JSON.stringify({id:'voice', name:'Qwen', model:models[0],
        isDefault:true, duplexOnly:true, voiceConversation:true, vision:'supported', nativeProtocols:['qwenRealtime'],
        duplexModels:{qwenRealtime:models}, audioOnlyModels:[], toolModels:models}));
    }, models);
    await page.goto('/live');
    const input = page.getByLabel('Live model');
    const start = page.getByRole('button', {name:'Start Live', exact:true});
    await expect(input).toHaveValue(models[0]);
    expect(await input.evaluate((field: HTMLInputElement) => Array.from(field.list?.options ?? [], item => item.value))).toEqual(models);
    if (!workspace) {
      await input.fill(newer);
      await expect(page.getByRole('alert')).toContainText('Model Studio workspace ID');
      await expect(start).toBeDisabled();
      await input.fill(older);
    }
    await start.click();
    await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(0);
    expect(await page.evaluate(() => (window as any).__liveRequest)).toMatchObject({
      protocol:'qwenRealtime', nativeModel:models[0], microphone:true,
    });
    await page.getByRole('button',{name:'Stop capture'}).click();
  });
}

const routerVoice = {
  id:'router', name:'OpenRouter', model:'text',isDefault:true,voiceConversation:true,
  vision:'supported',nativeProtocols:['openRouterRealtime'],
  duplexModels:{openRouterRealtime:['openai/gpt-realtime-2.1-mini','openai/gpt-realtime-2.1','meta/muse-realtime-voice-1.0']},
  toolModels:['openai/gpt-realtime-2.1-mini','openai/gpt-realtime-2.1'],audioOnlyModels:[],
};

test('OpenRouter chat starts without tools and consumes the opt-in even on rejection', async ({ page }) => {
  await page.addInitScript(account=>sessionStorage.setItem('test.workspaceVoice',JSON.stringify(account)),routerVoice);
  await page.goto('/chat');
  const toggle=page.getByTestId('chat-input-toolbar').getByRole('button',{name:'Voice tools',exact:true});
  const call=page.getByTestId('composer-voice-action');
  const enable=async()=>{
    await toggle.click();
    await page.getByRole('switch',{name:'Voice tools'}).check();
    await page.keyboard.press('Escape');
    await expect(toggle).toHaveAttribute('aria-pressed','true');
  };
  await expect(toggle).toHaveAttribute('aria-pressed','false');
  await call.click();
  await expect.poll(async()=>(await state(page)).audio).toBeGreaterThan(0);
  const request=()=>page.evaluate(()=>(window as any).__liveRequest);
  expect(await request()).toMatchObject({protocol:'openRouterRealtime',chatTools:false,microphone:true,images:false});
  expect((await request()).agentMode).toBeUndefined();
  await page.getByRole('dialog',{name:'Voice conversation'}).getByRole('button',{name:'End voice chat'}).click();
  await enable();
  await page.evaluate(()=>{
    const bridge=(window as any).__TAURI_INTERNALS__;
    const invoke=bridge.invoke;
    (window as any).__toolRequests=[];
    bridge.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='start_live_cmd'){
        (window as any).__toolRequests.push(args.request.chatTools);
        throw new Error('Transcription not allowed (403)');
      }
      return invoke(cmd,args,options);
    };
  });
  await call.click();
  await expect(page.getByRole('alert')).toContainText('403');
  await expect(toggle).toHaveAttribute('aria-pressed','false');
  expect(await page.evaluate(()=>(window as any).__toolRequests)).toEqual([true]);
  await enable();
  await page.evaluate(model=>{
    localStorage.setItem('test.hostVoiceRoute',JSON.stringify({connectionId:'router',protocol:'openRouterRealtime',model}));
    window.dispatchEvent(new Event('nexa:duplex-preference-changed'));
  }, routerVoice.duplexModels.openRouterRealtime[1]);
  await expect(toggle).toHaveAttribute('aria-pressed','false');
  await enable();
  await page.evaluate(account=>{
    sessionStorage.setItem('test.workspaceVoice',JSON.stringify({...account,id:'another'}));
    localStorage.setItem('test.hostVoiceRoute',JSON.stringify({connectionId:'another',protocol:'openRouterRealtime',model:account.toolModels[1]}));
    window.dispatchEvent(new Event('nexa:duplex-preference-changed'));
  },routerVoice);
  await expect(toggle).toHaveAttribute('aria-pressed','false');
  expect(await page.evaluate(()=>(window as any).__toolRequests)).toEqual([true]);
});

test('OpenRouter Live requires an explicit tool switch and a chosen chat for each call', async ({page})=>{
  await page.addInitScript(account=>{
    sessionStorage.setItem('test.workspaceChat','voice-chat');
    sessionStorage.setItem('test.workspaceVoice',JSON.stringify({...account,duplexOnly:true}));
  },routerVoice);
  await page.goto('/live');
  const start=page.getByRole('button',{name:'Start Live',exact:true});
  const tools=page.getByRole('switch',{name:'Voice tools'});
  const chat=page.getByRole('combobox',{name:'Voice conversation',exact:true});
  await expect(tools).not.toBeChecked();
  await tools.check();
  await expect(start).toBeDisabled();
  await selectControl(chat,'voice-chat');
  await selectControl(page.getByLabel('Live model'),routerVoice.toolModels[1]);
  await expect(tools).not.toBeChecked();
  await expect(chat).toHaveCount(0);
  await tools.check();
  await selectControl(chat,'voice-chat');
  await start.click();
  await expect.poll(()=>page.evaluate(()=>(window as any).__liveRequest)).toMatchObject({
    protocol:'openRouterRealtime',chatTools:true,conversationId:'voice-chat',
  });
  await page.getByRole('button',{name:'Stop capture'}).click();
  await expect(tools).not.toBeChecked();
  await selectControl(page.getByLabel('Live model'),routerVoice.duplexModels.openRouterRealtime[2]);
  await expect(tools).toHaveCount(0);
  await start.click();
  await expect.poll(()=>page.evaluate(()=>(window as any).__liveRequest)).toMatchObject({chatTools:false});
  expect(await page.evaluate(()=>(window as any).__liveRequest.conversationId)).toBeUndefined();
  await page.getByRole('button',{name:'Stop capture'}).click();
});

test('OpenRouter reuses a saved API account and preserves the chosen duplex model', async ({page}) => {
  const protocol='openRouterRealtime';
  const models=['openai/gpt-realtime-2.1-mini','google/gemini-live-duplex-1','meta/muse-realtime-voice-1.0'];
  await page.addInitScript(({protocol,models}) => {
    sessionStorage.setItem('test.workspaceVoice',JSON.stringify({
      id:'router', name:'Existing OpenRouter account', model:'text',isDefault:true,
      voiceConversation:true,vision:'unsupported',nativeProtocols:[protocol],
      duplexModels:{[protocol]:models},toolModels:[],audioOnlyModels:[],
    }));
  },{protocol,models});
  await page.goto('/settings?tab=providers');
  await page.getByTestId('duplex-settings-panel').getByRole('button',{name:/Duplex voice models/}).click();
  const setup=page.getByTestId('duplex-model-setup');
  await expect(setup.getByLabel('Voice provider')).toHaveAttribute('data-value',protocol);
  await expect(setup.getByLabel('Saved API connection')).toHaveAttribute('data-value','router');
  await selectControl(setup.getByLabel('Live model'),models[1]);
  await expect(setup).toContainText('Visual input');
  await expect(setup).toContainText('does not accept typed messages');
  await selectControl(setup.getByLabel('Live model'),models[2]);
  await expect(setup).toContainText('Audio only');
  await setup.getByRole('button',{name:'Save',exact:true}).click();
  await expect(page.getByText('Voice settings saved')).toBeVisible();
  expect(await page.evaluate(()=>JSON.parse(localStorage.getItem('test.hostVoiceRoute')!)))
    .toEqual({protocol,model:models[2],connectionId:'router'});
  expect((await state(page)).starts).toBe(0);

  await page.goto('/live');
  await selectControl(page.getByLabel('Analysis mode'),protocol);
  await selectControl(page.getByLabel('Live model'),models[2]);
  await expect(page.getByLabel('Visual input')).toBeDisabled();
  await page.evaluate(({protocol,model})=>Object.assign((window as any).__live.snapshot,
    {mode:protocol,model,textInput:true,sampleRate:24000}),{protocol,model:models[2]});
  await page.getByRole('button',{name:'Start Live',exact:true}).click();
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(0);
  expect(await page.evaluate(()=>(window as any).__liveRequest)).toMatchObject({
    connectionId:'router',protocol,nativeModel:models[2],voiceConversation:true,
    images:false,chatTools:false,microphone:true,
  });
  await expect(page.getByTestId('live-text-input')).toHaveCount(0);
  await page.getByRole('button',{name:'Stop capture'}).click();
  await selectControl(page.getByLabel('Live model'),models[0]);
  await selectControl(page.getByLabel('Visual input'),'camera');
  await page.evaluate(model=>Object.assign((window as any).__live.snapshot,{model}),models[0]);
  await page.getByRole('button',{name:'Start Live',exact:true}).click();
  await expect.poll(async () => (await state(page)).frames).toBeGreaterThan(0);
  await expect(page.getByTestId('live-text-input')).toBeVisible();
  await page.getByRole('button',{name:'Stop capture'}).click();
});

test('Qwen Audio Live starts a standalone voice session with audio and no chat tools', async ({page}) => {
  await page.addInitScript(() => {
    const models = ['qwen-audio-4.0-realtime-preview','qwen-audio-3.1-realtime-flash'];
    sessionStorage.setItem('test.workspaceVoice', JSON.stringify({id:'audio-workspace',name:'Workspace voice',model:models[0],
      isDefault:true,duplexOnly:true,voiceConversation:true,vision:'unsupported',nativeProtocols:['qwenAudioLive'],
      duplexModels:{qwenAudioLive:models},audioOnlyModels:models,toolModels:models}));
  });
  await page.goto('/live');
  await expect(page.getByLabel('Live model')).toHaveAttribute('data-value','qwen-audio-4.0-realtime-preview');
  await selectControl(page.getByLabel('Live model'), 'qwen-audio-3.1-realtime-flash');
  await expect(page.getByLabel('Visual input')).toBeDisabled();
  await page.getByRole('button', {name:'Start Live',exact:true}).click();
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(0);
  const request = await page.evaluate(() => (window as any).__liveRequest);
  expect(request).toMatchObject({protocol:'qwenAudioLive',nativeModel:'qwen-audio-3.1-realtime-flash',microphone:true,images:false,voiceConversation:true,chatTools:false});
  expect(request).not.toHaveProperty('conversationId');
});

test('the Live workspace binds GPT-Live session delegation to the chosen chat', async ({page}) => {
  await page.addInitScript(() => {
    sessionStorage.setItem('test.workspaceChat', 'voice-chat');
    const models = ['gpt-live-1.1', 'gpt-live-1'];
    sessionStorage.setItem('test.workspaceVoice', JSON.stringify({id:'voice',name:'OpenAI voice',model:models[0],
      isDefault:true,duplexOnly:true,voiceConversation:true,vision:'unsupported',nativeProtocols:['openAiRealtime'],
      duplexModels:{openAiRealtime:models},audioOnlyModels:models,toolModels:[],
      sessionDelegationModels:models,sessionDelegationHandler:'host'}));
  });
  await page.goto('/live');
  await expect(page.getByLabel('Live model')).toHaveValue('gpt-live-1.1');
  const start = page.getByRole('button', {name:'Start Live',exact:true});
  await expect(start).toBeDisabled();
  await selectControl(page.getByRole('combobox', {name:'Voice conversation',exact:true}), 'voice-chat');
  await start.click();
  await expect.poll(() => page.evaluate(() => (window as any).__liveRequest)).toMatchObject({
    conversationId:'voice-chat',protocol:'openAiRealtime',nativeModel:'gpt-live-1.1',chatTools:true,images:false,microphone:true,
  });
  await page.getByRole('button', {name:'Stop capture'}).click();
});

test('captures real browser PCM and frames only after ready, then stops and summarizes',async({page,context})=>{
  await context.grantPermissions(['microphone', 'camera', 'clipboard-read', 'clipboard-write']);
  await chooseQwen(page);
  expect((await state(page)).tracks).toEqual([]);
  await page.getByRole('button',{name:'Start Live',exact:true}).click();
  await expect.poll(async()=>(await state(page)).audio).toBeGreaterThan(2);
  await expect(page.getByText('A diagram is visible. The speaker proposes a Friday deadline.')).toBeVisible();
  expect((await state(page)).earlyAudio).toBe(0);
  await page.screenshot({path:'.artifacts/live-observation-desktop.png',fullPage:true});
  await page.getByRole('button',{name:'Stop capture'}).click();
  await expect.poll(async()=>(await state(page)).tracks.every(track=>track==='ended')).toBe(true);
  const stoppedAudio=(await state(page)).audio;
  await page.waitForTimeout(350);
  expect((await state(page)).audio).toBe(stoppedAudio);
  await selectControl(page.getByLabel('Summary connection'), 'summary');
  await page.getByRole('button',{name:'Create summary'}).click();
  await expect(page.getByTestId('live-summary')).toContainText('Owner remains unconfirmed');
  await page.getByTestId('live-summary-panel').getByRole('button', {name:'Copy · Summary',exact:true}).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('Decision: review the diagram by Friday. Owner remains unconfirmed.');
  await page.getByTestId('live-observation-panel').getByRole('button', {name:'Copy · Observation',exact:true}).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toContain('A diagram is visible.');
  await expect(page.getByTestId('live-speech-panel')).not.toContainText('A diagram is visible');
  await expect(page.getByTestId('live-observation-panel')).toContainText('A diagram is visible');
  await page.getByRole('button', { name: 'Expand summary' }).click();
  const summaryWindow = page.getByTestId('live-summary-dialog');
  await expect(summaryWindow).toBeVisible();
  await expect(summaryWindow).toContainText('Owner remains unconfirmed');
  await summaryWindow.getByRole('button', {name:'Copy · Summary',exact:true}).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toContain('Owner remains unconfirmed.');
  await page.screenshot({ path: '.artifacts/live-summary-window.png', fullPage: true });
  await page.keyboard.press('Escape');
  await expect(summaryWindow).not.toBeVisible();
  await expect(page.getByRole('button', { name: 'Expand summary' })).toBeFocused();
  const history = page.getByRole('region', { name: 'Recent records' });
  await history.getByRole('button', { name: /^qwen/ }).click();
  await expect(page.getByTestId('live-summary')).toContainText('Archived summary');
  await page.getByTestId('live-workspace').getByRole('button', {name:'Close',exact:true}).click();
  await expect(page.getByTestId('live-summary')).not.toContainText('Archived summary');
  await history.getByRole('button', { name: /^Delete/ }).click();
  await history.getByRole('button', { name: 'Cancel' }).click();
  await history.getByRole('button', { name: /^Delete/ }).click();
  await history.getByRole('button', { name: 'Delete', exact:true }).click();
  await expect(history.getByText('Stopped sessions are saved here as text.')).toBeVisible();
});

test('sends the selected native monitor JPEG unchanged and previews the same capture', async ({ page }) => {
  await page.addInitScript(() => {
    Object.assign(window, { isTauri: true });
    sessionStorage.setItem('test.workspaceVoice', JSON.stringify({id:'qwen',name:'Qwen',model:'qwen-vl',
      isDefault:true,nativeProtocols:['qwenRealtime'],vision:'supported',computerUseMode:'fast'}));
  });
  await chooseQwen(page);
  await selectControl(page.getByLabel('Visual input'), 'monitor:test-monitor');
  await expect(page.getByLabel('Observation interval (seconds)',{exact:true})).toHaveValue('1');
  await expect(page.getByRole('status').filter({hasText:'Nexa Mode can use tokens and plan quota'})).toBeVisible();
  await page.getByRole('button', { name: 'Start Live', exact: true }).click();
  await expect.poll(async () => (await state(page)).frames).toBeGreaterThan(0);
  await expect.poll(() => page.evaluate(() => (window as any).__monitorReads)).toBeGreaterThanOrEqual(4);
  expect((await state(page)).frames).toBe(1);
  const bytes = await page.evaluate(() => [(window as any).__capturedMonitor, (window as any).__submittedFrame]);
  expect(bytes[1]).toBe(bytes[0]);
  await expect(page.locator('img[src^="data:image/jpeg;base64,"]').first()).toHaveAttribute('src', 'data:image/jpeg;base64,' + bytes[0]);
  await page.evaluate(() => { (window as any).__monitorWidth = 1568; });
  await expect.poll(() => page.evaluate(async () => {
    const frame = new Image();
    frame.src = 'data:image/jpeg;base64,' + (window as any).__submittedFrame;
    await frame.decode();
    return frame.naturalWidth;
  })).toBe(960);
  await page.getByRole('button', { name: 'Stop capture' }).click();
});

test('Fast visual calls require an explicit source start and yield to double Escape', async ({ page }) => {
  await page.addInitScript(() => {
    Object.assign(window, { isTauri: true });
    sessionStorage.setItem('test.workspaceVoice', JSON.stringify({
      id:'openai', name:'Fixture', model:'chat', isDefault:true, voiceConversation:true,
      nativeProtocols:['openAiRealtime'], vision:'supported', computerUseMode:'fast',
      duplexModels:{openAiRealtime:['gpt-realtime-2.1']}, toolModels:['gpt-realtime-2.1'],
    }));
  });
  await page.goto('/chat');
  const picker = page.getByRole('dialog',{name:'Take screenshot'});
  await page.getByTestId('screen-capture-toggle').click();
  await selectControl(picker.getByLabel('Visual input'), 'monitor:test-monitor');
  await expect(picker.getByRole('status')).toContainText('Nexa Mode can use tokens and plan quota');
  await page.keyboard.press('Escape');
  await expect(picker).toBeHidden();
  await page.getByTestId('composer-voice-action').click();
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(0);
  expect(await page.evaluate(() => (window as any).__liveRequest.images)).toBe(false);
  expect(await page.evaluate(() => (window as any).__monitorReads)).toBeUndefined();
  await page.getByRole('dialog').getByRole('button', {name:'End voice chat'}).click();
  await expect.poll(async () => (await state(page)).stopped).toBe(1);
  await page.getByTestId('screen-capture-toggle').click();
  await selectControl(picker.getByLabel('Visual input'), 'monitor:test-monitor');
  await picker.getByRole('button', {name:/Start voice chat/}).click();
  await expect(page.getByTestId('duplex-call-chip').getByRole('button',{name:'Stop capture'})).toBeVisible();
  await expect.poll(async () => (await state(page)).frames).toBeGreaterThan(0);
  expect(await page.evaluate(() => (window as any).__liveRequest)).toMatchObject({images:true,intervalSeconds:1});
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect.poll(async () => (await state(page)).stopped).toBe(2);
  await expect.poll(async () => (await state(page)).tracks.every(track => track === 'ended')).toBe(true);
});

test('cancels a pending start and closes media when the late session arrives',async({page})=>{
  await chooseQwen(page);
  await page.evaluate(()=>(window as unknown as {__delayLive:()=>void}).__delayLive());
  await page.getByRole('button',{name:'Start Live',exact:true}).click();
  await expect.poll(async()=>(await state(page)).tracks.length).toBeGreaterThan(0);
  await page.getByRole('button',{name:'Stop capture'}).click();
  await page.evaluate(()=>(window as unknown as {__releaseLive:()=>void}).__releaseLive());
  await expect.poll(async()=>(await state(page)).stopped).toBe(1);
  expect((await state(page)).tracks.every(track=>track==='ended')).toBe(true);
  expect((await state(page)).audio).toBe(0);
});

test('releases media on provider failure and preserves capture across navigation until explicitly stopped',async({page})=>{
  await chooseQwen(page);
  await page.getByRole('button',{name:'Start Live',exact:true}).click();
  await expect.poll(async()=>(await state(page)).audio).toBeGreaterThan(1);
  await page.evaluate(()=>(window as unknown as {__disconnectLive:()=>void}).__disconnectLive());
  await expect(page.getByRole('alert')).toContainText('Fixture provider disconnected');
  await expect.poll(async()=>(await state(page)).tracks.every(track=>track==='ended')).toBe(true);
  await page.getByRole('button',{name:'Start Live',exact:true}).click();
  await expect.poll(async()=>(await state(page)).tracks.some(track=>track==='live')).toBe(true);
  await page.getByRole('link',{name:'Knowledge',exact:true}).click();
  const audioBefore=(await state(page)).audio;
  const background = page.getByRole('button',{name:'Return to Live',exact:true});
  await expect(background).toBeVisible();
  expect((await background.boundingBox())!.y).toBeLessThan(150);
  await expect.poll(async()=>(await state(page)).audio).toBeGreaterThan(audioBefore);
  expect((await state(page)).tracks.some(track=>track==='live')).toBe(true);
  await page.getByRole('button',{name:'Return to Live',exact:true}).click();
  await expect(page.getByTestId('live-workspace')).toBeVisible();
  await expect.poll(()=>page.locator('video').evaluate((video:HTMLVideoElement)=>Boolean(video.srcObject)&&video.readyState>=2)).toBe(true);
  await page.getByRole('link',{name:'Knowledge',exact:true}).click();
  await page.getByRole('button',{name:'Stop capture',exact:true}).click();
  await expect.poll(async()=>(await state(page)).tracks.every(track=>track==='ended')).toBe(true);
  const stoppedAudio=(await state(page)).audio;
  await page.waitForTimeout(350);
  expect((await state(page)).audio).toBe(stoppedAudio);
  await expect(page.getByRole('button',{name:'Return to Live',exact:true})).toHaveCount(0);
});

test('keeps Live controls readable at phone width',async({page})=>{
  await page.setViewportSize({width:430,height:932});
  await chooseQwen(page);
  await expect(page.getByRole('button',{name:'Start Live',exact:true})).toBeVisible();
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth)).toBe(true);
  await page.screenshot({path:'.artifacts/live-observation-phone.png',fullPage:true});
});

test('shared-window status follows changes during refresh and remains stoppable after navigation',async({page})=>{
  await chooseQwen(page);
  await expect.poll(()=>page.evaluate(()=>(window as any).__screenStatus.reads)).toBeGreaterThan(0);
  const initialReads=await page.evaluate(()=>(window as any).__screenStatus.reads);
  await page.evaluate(()=>{(window as any).__screenStatus.hold=true;(window as any).__setScreenShare(true);});
  await expect.poll(()=>page.evaluate(()=>(window as any).__screenStatus.releases.length)).toBe(1);
  await page.evaluate(()=>{(window as any).__setScreenShare(false);(window as any).__releaseScreenStatus();});
  await expect.poll(()=>page.evaluate(()=>(window as any).__screenStatus.reads)).toBe(initialReads+2);
  await expect(page.getByRole('button',{name:'Stop sharing',exact:true})).toHaveCount(0);
  await page.evaluate(()=>(window as any).__setScreenShare(true));
  await expect(page.getByRole('button',{name:'Stop sharing',exact:true})).toBeVisible();
  await page.getByRole('link',{name:'Knowledge',exact:true}).click();
  await page.getByRole('button',{name:'Stop sharing',exact:true}).click();
  await expect(page.getByRole('button',{name:'Stop sharing',exact:true})).toHaveCount(0);
  expect(await page.evaluate(()=>(window as any).__screenStatus.stops)).toBe(1);
});

test('meeting skills retain speaker corrections, recordings and highlights across revisions', async ({page}) => {
  await page.addInitScript(() => Object.assign(window, { isTauri: true }));
  await page.goto('/live');
  const workspace = page.getByTestId('live-workspace');
  await selectControl(workspace.getByLabel('Visual input'), 'monitor:test-monitor');
  await workspace.getByRole('button',{name:'Meeting assistant',exact:true}).click();
  await expect(workspace.getByLabel('Visual input')).toContainText('No video');
  await expect(workspace.getByText('Built-in speaker labels', {exact:true})).toBeVisible();
  await selectControl(workspace.getByLabel('Transcription service (ASR)'), JSON.stringify(['openai','openai-live']));
  await selectControl(workspace.getByLabel('Speech recognition model'), 'gpt-transcribe');
  await expect(workspace.getByText('Speaker labels estimated on this device')).toBeVisible();
  await workspace.getByRole('button',{name:'Live translation'}).click();
  await selectControl(workspace.getByLabel('Output language'), 'zh-CN');
  await workspace.getByRole('checkbox',{name:/Save microphone audio/}).check();
  await workspace.getByRole('button',{name:'Start meeting'}).click();
  await expect.poll(async () => (await state(page)).audio).toBeGreaterThan(0);
  expect(await page.evaluate(() => (window as any).__liveRequest)).toMatchObject({
    meeting:{skill:'translate',language:'zh-CN'}, images:false,
    asr:{connectionId:'openai',presetId:'openai-live',model:'gpt-transcribe'},
  });
  expect(await page.evaluate(() => (window as any).__capturedMonitor)).toBeUndefined();
  await page.evaluate(() => {
    const w = window as any;
    for (const [id, speakerId, text, atMs] of [['u1','1·1','Ship the release.',100],['u2','1·1','On Friday.',320],['u3','2·1','Which build?',520]]) {
      const entry = {id, role:'user',text,speakerId,complete:true,atMs};
      w.__live.snapshot.entries.push(entry); w.__emitLive({type:'entry',entry});
    }
  });
  const lines = workspace.getByTestId('meeting-line');
  await expect(lines).toHaveCount(3);
  const turns = workspace.getByTestId('meeting-turn');
  await expect(turns).toHaveCount(2);
  await expect(turns.first()).toContainText('Ship the release. On Friday.');
  await turns.first().getByRole('button',{name:/Edit/}).click();
  const edit = workspace.getByTestId('meeting-edit');
  await expect(edit.getByRole('checkbox',{name:/Rename throughout/})).toBeChecked();
  await page.evaluate(() => {
    const w = window as any;
    const entry = w.__live.snapshot.entries[0];
    entry.text = 'Ship version 1.';
    w.__emitLive({type:'entry',entry});
  });
  await expect(edit.getByLabel('Transcript')).toHaveValue('Ship version 1.');
  await edit.getByLabel('Speaker name').fill('Mei');
  await edit.getByRole('button',{name:'Save',exact:true}).click();
  await expect(turns.first()).toContainText('Mei');
  await expect(turns.last()).not.toContainText('Mei');
  await page.evaluate(() => {
    const w = window as any;
    const entry = {id:'u4',role:'user',text:'Agree',complete:false,atMs:720};
    w.__live.snapshot.entries.push(entry); w.__emitLive({type:'entry',entry});
  });
  await expect(lines.last()).toContainText('In progress');
  await page.evaluate(() => {
    const w = window as any;
    const entry = Object.assign(w.__live.snapshot.entries[3], {text:'Agreed.', speakerId:'1·1', complete:true});
    w.__emitLive({type:'entry',entry});
  });
  await expect(turns).toHaveCount(3);
  await expect(turns.last()).toContainText('Mei');
  await expect(lines.last()).toHaveText('Agreed.');
  const revise = async (words: string) => {
    await lines.nth(1).click();
    await turns.first().getByRole('button', {name:/Edit/}).click();
    await edit.getByLabel('Transcript').fill(words);
    await edit.getByRole('button', {name:'Save',exact:true}).click();
    await expect(lines.nth(1)).toContainText(words);
  };
  await revise('On Monday.');
  await revise('On Friday.');
  await lines.first().click();
  await turns.first().getByRole('button',{name:/Highlights/}).click();
  await page.evaluate(() => {
    const w = window as any;
    const entry = w.__live.snapshot.entries[0];
    entry.text = 'Ship version 2.';
    w.__emitLive({type:'entry',entry});
  });
  await expect(lines.first()).toContainText('Ship version 2.');
  await expect(turns.first()).toContainText('Mei');
  await workspace.getByRole('button',{name:'Action items',exact:true}).click();
  await expect(workspace.getByRole('button',{name:'Action items',exact:true})).toHaveAttribute('aria-pressed','true');
  await page.evaluate(() => {
    const w = window as any;
    for (const [atMs, text] of [[1000, 'Original deadline'], [2000, 'Revised deadline']]) {
      const result = {skill:'actions',language:'zh-CN',atMs,text};
      w.__live.snapshot.meetingResult = result;
      w.__emitLive({type:'meetingResult',result});
    }
  });
  await expect(workspace.getByTestId('live-observation-panel')).toContainText('Revised deadline');
  await expect(workspace.getByTestId('live-observation-panel')).not.toContainText('Original deadline');
  await expect(workspace.getByText(/Recordings on this device · 0:0[2-9]/)).toBeVisible();
  await workspace.getByRole('button',{name:'Mute microphone',exact:true}).click();
  await turns.first().getByTitle('Play recording').click();
  await expect(workspace.getByRole('button',{name:'Pause playback'})).toBeVisible();
  await expect(workspace.getByRole('button',{name:'Delete recording'})).toHaveCount(0);
  await workspace.getByRole('button',{name:'Unmute microphone',exact:true}).click();
  await expect(workspace.getByRole('button',{name:'Pause playback'})).toHaveCount(0);
  await page.screenshot({path:'.artifacts/meeting-desktop.png',fullPage:true});
  await page.setViewportSize({width:375,height:812});
  await expect.poll(() => workspace.evaluate(node => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({path:'.artifacts/meeting-phone.png',fullPage:true});
  await page.evaluate(() => { (window as any).__slowAsr = true; });
  await workspace.getByRole('button',{name:'Stop capture',exact:true}).click();
  await expect(workspace.getByRole('button', {name:/Mic off/})).toBeDisabled();
  await expect.poll(async () => (await state(page)).tracks.every(s => s === 'ended')).toBe(true);
  await page.waitForFunction(() => !!(window as any).__drained);
  await page.evaluate(() => (window as any).__drained());
  await expect(workspace.getByTestId('meeting-audio-library')).toBeVisible();
  await workspace.getByRole('button',{name:'Highlights',exact:true}).click();
  await expect(lines).toHaveCount(1);
  await expect(turns.first()).toContainText('Mei');
  await workspace.getByRole('button',{name:'Summary',exact:true}).click();
  await workspace.getByRole('button',{name:'Generate from record'}).click();
  await expect(workspace.getByTestId('live-summary')).toContainText('Owner remains unconfirmed');
  await expect.poll(async () => (await state(page)).tracks.every(s => s === 'ended')).toBe(true);
});

test('local meeting capture works offline without opening a Live route', async ({page, context}) => {
  await page.setViewportSize({width:360,height:740});
  await page.goto('/live');
  const workspace = page.getByTestId('live-workspace');
  await workspace.getByRole('button',{name:'Meeting assistant',exact:true}).click();
  await context.setOffline(true);
  await workspace.getByRole('button',{name:'Record on this device only'}).click();
  await expect(workspace.getByText('Local recording',{exact:true})).toBeVisible();
  await expect(workspace.getByText(/Recordings on this device · 0:0[1-9]/)).toBeVisible();
  await workspace.getByRole('button',{name:'Stop capture'}).click();
  await expect(workspace.getByTestId('meeting-audio-library')).toBeVisible();
  expect(await state(page)).toMatchObject({audio:0,starts:0,stopped:0,tracks:['ended']});
});

for (const [protocol,model] of [['grokVoice','grok-voice-3.0'],['stepRealtime','stepaudio-3-realtime']]) {
  test('standalone shared voice catalog launches '+protocol+' in audio mode', async ({page})=>{
    await page.addInitScript(({protocol,model})=>{
      sessionStorage.setItem('test.workspaceVoice',JSON.stringify({
        id:'voice-only',name:'Dedicated voice',model,isDefault:true,duplexOnly:true,voiceConversation:true,
        vision:'unsupported',nativeProtocols:[protocol],duplexModels:{[protocol]:[model]},
        audioOnlyModels:[model],toolModels:[model],
      }));
    },{protocol,model});
    await page.goto('/live');
    await expect(page.getByLabel('Live model')).toHaveAttribute('data-value',model);
    await expect(page.getByLabel('Visual input')).toBeDisabled();
    await page.getByRole('button',{name:'Start Live',exact:true}).click();
    await expect.poll(async()=>(await state(page)).audio).toBeGreaterThan(0);
    const request=await page.evaluate(()=>(window as any).__liveRequest);
    expect(request).toMatchObject({protocol,nativeModel:model,microphone:true,images:false,voiceConversation:true,chatTools:false});
    await page.getByRole('button',{name:'Stop capture'}).click();
  });
}
