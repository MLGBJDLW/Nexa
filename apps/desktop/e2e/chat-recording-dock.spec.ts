import { expectDraft } from './draft-editor';
import { expect, test } from './timeline-test';
import { RUN_EVENT_FIXTURE_INIT_SCRIPT } from './run-event-fixture';

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');
    localStorage.setItem('nexa-mic-device-id', 'configured-microphone');

    const nowIso = new Date().toISOString();
    const conversation = {
      id: 'conv-voice-dock',
      title: 'Voice Dock',
      provider: 'open_ai',
      model: 'gpt-5-mini',
      systemPrompt: '',
      createdAt: nowIso,
      updatedAt: nowIso,
    };
    const otherConversation = {
      ...conversation,
      id: 'conv-voice-other',
      title: 'Other Voice Draft',
    };
    const config = {
      id: 'cfg-default',
      name: 'Default',
      provider: 'open_ai',
      apiKey: 'sk-test',
      baseUrl: 'https://api.openai.com/v1',
      model: 'gpt-5-mini',
      temperature: 0.3,
      maxTokens: 4096,
      contextWindow: 128000,
      isDefault: true,
      reasoningEnabled: null,
      thinkingBudget: null,
      reasoningEffort: null,
      maxIterations: null,
      summarizationModel: null,
      summarizationProvider: null,
      subagentAllowedTools: null,
      createdAt: nowIso,
      updatedAt: nowIso,
    };

    const callbackMap = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handlerId: number }>();
    let callbackSeq = 1;
    let listenerSeq = 1;
    let voiceSessionSequence = 0;
    const voiceCancelCalls: string[] = [];
    const voiceFinishCalls: string[] = [];
    const realtimeCancelCalls: string[] = [];
    const microphoneControl = {
      deferGrant: false,
      grantPending: false,
      deferExactFailure: false,
      exactFailurePending: false,
      deferWorkletModule: false,
      workletModulePending: false,
      deferAppConfig: false,
      appConfigPending: false,
      deferVoiceSpoolStart: false,
      voiceSpoolStartPending: false,
      deferRealtimeStart: false,
      realtimeStartPending: false,
      failRealtimeFinish: false,
      failSpoolTranscription: false,
      failVoiceSpoolCancel: false,
      voiceSpoolStartCalls: 0,
      realtimeStartCalls: 0,
      defaultRequestCalls: 0,
      stopCalls: 0,
      contextCloseCalls: 0,
      flushChunkSizes: [] as number[],
      spoolAudioBytes: 0,
      realtimeAudioBytes: 0,
      deferRealtimeAudio: false,
      releaseRealtimeAudio: () => {},
      pushPcmFrames: (_count: number, _gain=0) => {},
      pushSignal: (_kind: 'speech' | 'bell' | 'clinks' | 'chime' | 'noise', _frames: number) => {},
      realtimeFinishCalls: 0,
      speechFrames: 0,
      grant: () => {},
      rejectExact: () => {},
      grantWorkletModule: () => {},
      grantAppConfig: () => {},
      grantVoiceSpoolStart: () => {},
      grantRealtimeStart: () => {},
    };

    class FakeAudioNode {
      connect() { return this; }
      disconnect() {}
    }
    class FakeAnalyserNode extends FakeAudioNode {
      fftSize = 1024;
      getByteTimeDomainData(samples: Uint8Array) {
        samples.fill(microphoneControl.speechFrames > 0 ? 148 : 128);
        if (microphoneControl.speechFrames > 0) microphoneControl.speechFrames--;
      }
      getFloatTimeDomainData(samples: Float32Array) { samples.fill(0); }
    }
    class FakeTrack {
      label = 'Studio Microphone';
      onended: (() => void) | null = null;
      onmute: (() => void) | null = null;
      onunmute: (() => void) | null = null;
      stop() { microphoneControl.stopCalls += 1; }
    }
    class FakeWorkletNode extends FakeAudioNode {
      constructor() {
        super();
        microphoneControl.pushPcmFrames = (count, gain=0) => {
          for (let frame = 0; frame < count; frame++) {
            const audio=new Int16Array(480);
            if(gain) audio.fill(gain);
            this.port.onmessage?.({ data: { type: 'pcm', buffer: audio.buffer } });
          }
        };
        microphoneControl.pushSignal = (kind, frames) => {
          // Feed one coalesced PCM packet, as after a renderer stall.
          const audio = new Int16Array(480 * frames);
          let seed = 17;
          for (let i = 0; i < audio.length; i++) {
            const t = i / 24_000;
            const tau = Math.PI * 2;
            const p = tau * (176 * t + 0.35 * Math.sin(tau * 2 * t));
            const hit = t % 0.16;
            seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
            audio[i] = kind === 'speech'
              ? 2400 * (Math.sin(p) + 0.57 * Math.sin(2*p) + 0.65 * Math.sin(4*p) + 0.2 * Math.sin(9*p))
              : kind === 'bell' ? 7000 * Math.sin(tau * 523.25 * t)
              : kind === 'chime' ? 5600 * Math.exp(-6*t) * (Math.sin(tau*329*t) + Math.sin(tau*659*t))
              : kind === 'clinks' ? 11000 * Math.exp(-hit * 21) * (Math.sin(tau * 1197 * hit) + 0.65 * Math.sin(tau * 2309 * hit))
              : 3000 * (seed / 0x80000000 - 1);
          }
          this.port.onmessage?.({ data: {type:'pcm', buffer:audio.buffer} });
        };
      }
      onprocessorerror: (() => void) | null = null;
      port = {
        onmessage: null as ((event: { data: unknown }) => void) | null,
        close: () => {},
        postMessage: (message: { type?: string; requestId?: number }) => {
          if (message.type === 'flush') {
            queueMicrotask(() => {
              for (const bytes of microphoneControl.flushChunkSizes.splice(0)) {
                this.port.onmessage?.({ data: { type: 'pcm', buffer: new ArrayBuffer(bytes) } });
              }
              this.port.onmessage?.({ data: { type: 'flushed', requestId: message.requestId } });
            });
          }
        },
      };
    }
    class FakeAudioContext {
      state: AudioContextState = 'running';
      sampleRate = 48_000;
      destination = new FakeAudioNode();
      audioWorklet = {
        addModule: async () => {
          if (!microphoneControl.deferWorkletModule) return;
          microphoneControl.workletModulePending = true;
          await new Promise<void>((resolve) => {
            microphoneControl.grantWorkletModule = resolve;
          });
          microphoneControl.workletModulePending = false;
        },
      };
      createMediaStreamSource() { return new FakeAudioNode(); }
      createAnalyser() { return new FakeAnalyserNode(); }
      createGain() {
        const node = new FakeAudioNode() as FakeAudioNode & { gain: { value: number } };
        node.gain = { value: 1 };
        return node;
      }
      async suspend() { this.state = 'suspended'; }
      async resume() { this.state = 'running'; }
      async close() {
        microphoneControl.contextCloseCalls += 1;
        this.state = 'closed';
      }
    }
    const track = new FakeTrack();
    (window as unknown as { __SET_VOICE_TRACK_MUTED__: (muted: boolean) => void })
      .__SET_VOICE_TRACK_MUTED__ = (muted) => {
        if (muted) track.onmute?.();
        else track.onunmute?.();
      };
    const mediaDevices = {
      getUserMedia: async (constraints?: MediaStreamConstraints) => {
        const deviceConstraint = typeof constraints?.audio === 'object'
          ? constraints.audio.deviceId
          : undefined;
        if (
          typeof deviceConstraint === 'object'
          && 'exact' in deviceConstraint
          && deviceConstraint.exact === 'configured-microphone'
        ) {
          if (microphoneControl.deferExactFailure) {
            microphoneControl.exactFailurePending = true;
            await new Promise<void>((resolve) => {
              microphoneControl.rejectExact = resolve;
            });
            microphoneControl.exactFailurePending = false;
          }
          throw new DOMException('Configured microphone is busy', 'NotReadableError');
        }
        microphoneControl.defaultRequestCalls += 1;
        if (microphoneControl.deferGrant) {
          microphoneControl.grantPending = true;
          await new Promise<void>((resolve) => {
            microphoneControl.grant = resolve;
          });
          microphoneControl.grantPending = false;
        }
        return {
          getTracks: () => [track],
          getAudioTracks: () => [track],
        };
      },
      enumerateDevices: async () => ([
        {
          deviceId: 'default',
          groupId: 'group-default',
          kind: 'audioinput',
          label: 'Studio Microphone',
          toJSON: () => ({}),
        },
        {
          deviceId: 'configured-microphone',
          groupId: 'group-configured',
          kind: 'audioinput',
          label: 'Configured Microphone',
          toJSON: () => ({}),
        },
      ]),
      addEventListener: () => {},
      removeEventListener: () => {},
    };
    Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: mediaDevices });
    Object.defineProperty(window, 'AudioContext', { configurable: true, value: FakeAudioContext });
    Object.defineProperty(window, 'AudioWorkletNode', { configurable: true, value: FakeWorkletNode });

    const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value)) as T;
    const invoke = async (cmd: string, args: Record<string, unknown> = {}) => {
      switch (cmd) {
        case 'get_wizard_state_cmd':
          return { completed: true };
        case 'plugin:event|listen': {
          const listenerId = listenerSeq++;
          listeners.set(listenerId, {
            event: String(args.event ?? ''),
            handlerId: Number(args.handler ?? 0),
          });
          return listenerId;
        }
        case 'plugin:event|unlisten':
          listeners.delete(Number(args.eventId ?? 0));
          return null;
        case 'live_connections_cmd':
          return [{ id: config.id, name: config.name, model: config.model, isDefault: true,
            nativeProtocols: ['openAiRealtime'], voiceConversation: true, vision: 'supported' }];
        case 'live_duplex_preference_cmd': return null;
        case 'list_agent_configs_cmd':
          return [clone(config)];
        case 'list_conversations_cmd':
          return [clone(conversation), clone(otherConversation)];
        case 'list_projects_cmd':
        case 'get_conversation_turns_cmd':
        case 'list_sources':
        case 'get_conversation_sources_cmd':
        case 'list_checkpoints_cmd':
        case 'list_voice_audio_spools_cmd':
          return [];
        case 'get_conversation_cmd': {
          const requested = String(args.id ?? '');
          return [clone(requested === otherConversation.id ? otherConversation : conversation), []];
        }
        case 'get_conversation_usage_snapshot_cmd':
          return null;
        case 'agent_chat_cmd':
          setTimeout(() => {
            for (const [id, listener] of listeners) {
              if (listener.event === 'agent://run-event') callbackMap.get(listener.handlerId)?.({
                event: listener.event, id,
                payload: { conversationId: conversation.id, type: 'thinking', content: 'Working on the request.' },
              });
            }
          }, 25);
          return null;
        case 'create_fast_workspace_cmd':return 'fast-control-test';
        case 'computer_use_bar_enabled_cmd': return true;
        case 'get_app_config_cmd': {
          if (microphoneControl.deferAppConfig) {
            microphoneControl.appConfigPending = true;
            await new Promise<void>((resolve) => {
              microphoneControl.grantAppConfig = () => {
                microphoneControl.deferAppConfig = false;
                resolve();
              };
            });
            microphoneControl.appConfigPending = false;
          }
          return {
            computerUseMode:'fast',
            speechToText: {
              provider: 'open_ai',
              apiStyle: 'openai_realtime_transcription',
              apiKey: 'sk-voice-test',
              baseUrl: 'https://api.openai.com/v1',
              model: 'gpt-live-transcribe',
              language: 'en',
            },
          };
        }
        case 'start_voice_audio_spool_cmd': {
          microphoneControl.voiceSpoolStartCalls += 1;
          if (microphoneControl.deferVoiceSpoolStart) {
            microphoneControl.voiceSpoolStartPending = true;
            await new Promise<void>((resolve) => {
              microphoneControl.grantVoiceSpoolStart = () => {
                microphoneControl.deferVoiceSpoolStart = false;
                resolve();
              };
            });
            microphoneControl.voiceSpoolStartPending = false;
          }
          voiceSessionSequence += 1;
          return {
            sessionId: `voice-${voiceSessionSequence}`,
            sampleRate: Number(args.sampleRate ?? 24_000),
            maxChunkBytes: 262144,
            maxAudioBytes: 2147483648,
          };
        }
        case 'append_voice_audio_spool_cmd':
          microphoneControl.spoolAudioBytes += (args as unknown as Uint8Array).byteLength;
          return { sequence: 0, audioBytes: 0, durationMs: 0 };
        case 'finish_voice_audio_spool_cmd':
          voiceFinishCalls.push(String(args.sessionId ?? ''));
          return {
            sessionId: String(args.sessionId ?? `voice-${voiceSessionSequence}`),
            audioBytes: 0,
            durationMs: 0,
            sampleRate: 24_000,
            checksumSha256: 'test',
            createdAtMs: 1,
            expiresAtMs: 2,
            target: {
              provider: 'open_ai',
              apiStyle: 'openai_realtime_transcription',
              model: 'gpt-live-transcribe',
              configurationFingerprintSha256: 'test',
            },
          };
        case 'cancel_voice_audio_spool_cmd':
          voiceCancelCalls.push(String(args.sessionId ?? ''));
          if (microphoneControl.failVoiceSpoolCancel) {
            throw new Error('managed voice spool cleanup failed');
          }
          return null;
        case 'start_realtime_transcription_cmd':
          microphoneControl.realtimeStartCalls += 1;
          if (microphoneControl.deferRealtimeStart) {
            microphoneControl.realtimeStartPending = true;
            await new Promise<void>((resolve) => {
              microphoneControl.grantRealtimeStart = () => {
                microphoneControl.deferRealtimeStart = false;
                resolve();
              };
            });
            microphoneControl.realtimeStartPending = false;
          }
          return 'realtime-voice-test';
        case 'append_realtime_transcription_audio_cmd':
          if (microphoneControl.deferRealtimeAudio) {
            await new Promise<void>(resolve => { microphoneControl.releaseRealtimeAudio = resolve; });
          }
          microphoneControl.realtimeAudioBytes += (args as unknown as Uint8Array).byteLength;
          return null;
        case 'cancel_realtime_transcription_cmd':
          realtimeCancelCalls.push(String(args.sessionId ?? ''));
          return null;
        case 'transcribe_voice_audio_spool_cmd':
          if (microphoneControl.failSpoolTranscription) throw new Error('Realtime replay closed while uploading audio. Managed audio test is retained for retry until expiry or cancellation');
          return { transcript: 'fallback voice transcript', cleanupPending: false };
        case 'finish_realtime_transcription_cmd':
          microphoneControl.realtimeFinishCalls += 1;
          if (microphoneControl.failRealtimeFinish) {
            throw new Error('realtime finalization failed');
          }
          await new Promise((resolve) => setTimeout(resolve, 350));
          return 'final voice transcript';
        default:
          return null;
      }
    };

    (window as unknown as { __VOICE_CANCEL_CALLS__: string[] }).__VOICE_CANCEL_CALLS__ = voiceCancelCalls;
    (window as unknown as { __VOICE_FINISH_CALLS__: string[] }).__VOICE_FINISH_CALLS__ = voiceFinishCalls;
    (window as unknown as { __REALTIME_CANCEL_CALLS__: string[] })
      .__REALTIME_CANCEL_CALLS__ = realtimeCancelCalls;
    (window as unknown as { __VOICE_MICROPHONE_CONTROL__: typeof microphoneControl })
      .__VOICE_MICROPHONE_CONTROL__ = microphoneControl;
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__ = (event, payload) => {
        for (const [id, listener] of listeners) {
          if (listener.event !== event) continue;
          callbackMap.get(listener.handlerId)?.({ event, id, payload });
        }
      };
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
      invoke,
      transformCallback: (callback: (event: unknown) => void) => {
        const id = callbackSeq++;
        callbackMap.set(id, callback);
        return id;
      },
      unregisterCallback: (id: number) => callbackMap.delete(id),
      convertFileSrc: (filePath: string) => filePath,
    };
    (window as unknown as { __TAURI_EVENT_PLUGIN_INTERNALS__: unknown }).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener: (_event: string, eventId: number) => listeners.delete(eventId),
    };
  });
});

test('panel dictation ignores saved recordings and sends one fresh final transcript after a pause', async ({page},info) => {
  await page.goto('/chat/conv-voice-dock');
  const draft = page.getByTestId('chat-input-textarea');
  await draft.fill('Private composer draft');
  await page.evaluate(() => {
    localStorage.setItem('nexa.computerUse.preferences', JSON.stringify({autoSend:true}));
    const w = window as any;
    const invoke = w.__TAURI_INTERNALS__.invoke;
    w.__dictated = [];
    w.__TAURI_INTERNALS__.invoke = (cmd:string, args:any, options:any) => {
      if (cmd === 'list_voice_audio_spools_cmd') return Promise.resolve([{sessionId:'previous', state:'ready'}]);
      if (cmd === 'agent_chat_cmd') w.__dictated.push(args.request.message);
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel = page.getByTestId('computer-use-panel');
  await panel.getByRole('button', {name:'Start voice input'}).click();
  await expect(panel.getByRole('button', {name:'Stop recording'})).toBeEnabled();
  await page.evaluate(() => {
    (window as any).__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
      sessionId:'realtime-voice-test',kind:'interim',update:'replaceSnapshot',sequence:1,text:'正在输入',
    });
  });
  const meter = panel.getByTestId('computer-use-meter');
  await expect(meter.locator('i')).toHaveCount(35);
  await expect(panel.getByRole('textbox')).toHaveAttribute('placeholder','');
  await expect(panel).not.toContainText('正在输入');
  await expect(meter.locator('i').nth(17)).toHaveCSS('height','3px');
  const sent = () => page.evaluate(() => (window as any).__dictated);
  expect(await sent()).toEqual([]);
  await page.evaluate(() => {
    const w = window as any;
    w.__voicedFrames = window.setInterval(() => w.__VOICE_MICROPHONE_CONTROL__.pushSignal('speech', 3), 60);
  });
  await expect.poll(() => meter.locator('i').nth(17).evaluate(bar => bar.getBoundingClientRect().height)).toBeGreaterThan(10);
  await panel.screenshot({path:info.outputPath("fast-microphone.png"), animations:"allow"});
  const centers = await meter.locator('i').evaluateAll(nodes => nodes.map(bar => {
    const rect = bar.getBoundingClientRect(); return rect.top + rect.height / 2;
  }));
  expect(Math.max(...centers) - Math.min(...centers)).toBeLessThan(1);
  await page.evaluate(() => {
    const w = window as any;
    clearInterval(w.__voicedFrames);
    w.__VOICE_MICROPHONE_CONTROL__.pushPcmFrames(26);
  });
  await expect.poll(sent).toEqual(['final voice transcript']);
  await expect(meter).toHaveCount(0);
  await expect(panel.getByRole('textbox')).toHaveValue('');
  await expectDraft(draft,'Private composer draft');
  expect(await page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.voiceSpoolStartCalls)).toBe(1);
  expect(await sent()).toEqual(['final voice transcript']);
});

test('Fast automatically uses the saved realtime route and accepts uninterrupted voice, typing and cursor replies',async({page},info)=>{
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(()=>{
    const w=window as any;
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({autoSend:false,instructions:'  中文简短回复  '}));
    w.__fastLog=[];
    const invoke=w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke=async (cmd:string,args:any,options:any)=>{
      if(cmd==='live_connections_cmd')return [{id:'personal',name:'Voice',duplexModels:{qwenRealtime:['qwen3.5-omni-flash-realtime']},
        toolModels:['qwen3.5-omni-flash-realtime'],audioOnlyModels:[]}];
      if(cmd==='live_duplex_preference_cmd')return {connectionId:'personal',protocol:'qwenRealtime',model:'qwen3.5-omni-flash-realtime'};
      if(cmd==='start_fast_voice_cmd'){
        w.__fastLog.push(args.request.model);
        w.__barInstructions=args.request.instructions;
        w.__feedback=args.updates;
        return await new Promise(resolve=>{w.__ready=()=>resolve({id:'fast-only',sampleRate:24000,appName:'Windows desktop',textInput:true});});
      }
      if(cmd==='fast_voice_audio_cmd') {w.__fastLog.push('audio');return 'listening';}
      if(cmd==='fast_voice_text_cmd'){w.__fastLog.push([args.sessionId,args.text]);return;}
      if(cmd==='stop_fast_voice_cmd'){w.__fastLog.push('stop');return;}
      if(['agent_chat_cmd','start_voice_audio_spool_cmd','start_live_cmd','live_text_cmd'].includes(cmd))w.__fastLog.push(cmd);
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  await expect(panel).toHaveAttribute('data-layout','idle');
  await expect(panel.getByRole('textbox')).toBeFocused();
  await panel.screenshot({path:info.outputPath('control-ready.png')});
  await panel.getByRole('button',{name:'Nexa Mode realtime voice'}).click();
  await expect.poll(()=>page.evaluate(()=>typeof (window as any).__ready)).toBe('function');
  await expect(panel).not.toContainText('Switch to the app');
  expect(await page.evaluate(()=>(window as any).__barInstructions)).toBe('中文简短回复');
  await page.evaluate(()=>(window as any).__ready());
  await expect(panel).toContainText('Windows desktop');
  await expect(panel).toHaveAttribute('data-layout','listening');
  await expect(panel.getByRole('button',{name:'Stop current action'})).toBeVisible();
  await expect(panel.getByRole('textbox')).toHaveAttribute('placeholder','Listening');
  await expect(panel.locator('.cu-avatar .cu-pet')).toBeVisible();
  expect((await panel.locator('.cu-avatar .cu-pet').boundingBox())!.width).toBe(64);
  await expect(panel.getByRole('button',{name:'Stop recording'})).toBeVisible();
  // Keep the pointer off the sidebar. Its live-observation tooltip would
  // correctly force the subsequent caption away from the intended side.
  await page.mouse.move(540,300);
  const strip = (await panel.locator('.cu-shell').boundingBox())!;
  const avatar = (await panel.locator('.cu-avatar').boundingBox())!;
  expect(strip.width).toBeLessThan(130);
  expect(strip.height).toBeLessThanOrEqual(35);
  expect(Math.abs(avatar.x+avatar.width/2-strip.x-strip.width/2)).toBeLessThan(1);
  expect(avatar.y+avatar.height).toBeLessThanOrEqual(strip.y+1);
  await panel.screenshot({path:info.outputPath('control-listening.png')});
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'action',gesture:'press',ok:true}));
  await expect(page.getByTestId('fast-pointer-reply')).toHaveCount(0);
  const meter=panel.getByTestId('computer-use-meter');
  await expect(meter.locator('i')).toHaveCount(35);
  const stream=()=>page.evaluate(()=>(window as any).__fastLog);
  // Simulate quiet PCM with an entirely flat analyser, as on a background WebView.
  await page.evaluate(()=>{
    const w=window as any;
    w.__timer=setInterval(()=>w.__VOICE_MICROPHONE_CONTROL__.pushPcmFrames(2,610),42);
  });
  const peak=()=>meter.locator('i').nth(17).evaluate(bar=>bar.getBoundingClientRect().height);
  await expect.poll(peak).toBeGreaterThan(12);
  await expect.poll(()=>meter.locator('i').nth(12).evaluate(bar=>bar.getBoundingClientRect().height)).toBeGreaterThan(7);
  await page.screenshot({path:info.outputPath('continuous-meter.png')});
  await page.evaluate(()=>clearInterval((window as any).__timer));
  await panel.getByRole('textbox').fill('Where is Calendar?');
  await expect(panel.getByRole('button',{name:'Stop recording'})).toBeVisible();
  await panel.getByRole('textbox').press('Enter');
  await expect(panel.getByRole('textbox')).toHaveValue('');
  await expect(panel).toHaveAttribute('data-layout','listening');
  await expect(meter).toBeVisible();
  await page.mouse.move(118,300);
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'answer',text:'Calendar is in the top row.'}));
  const reply=page.getByTestId('fast-pointer-reply');
  await expect(reply).toHaveText('Calendar is in the top row.');
  await expect(panel).not.toContainText('Calendar is in the top row.');
  expect((await reply.boundingBox())!.x).toBeGreaterThan(118);
  await page.mouse.move(1200,310);
  await expect(reply).toHaveAttribute('data-reverse','true');
  const box=(await reply.boundingBox())!;
  expect(box.x+box.width).toBeLessThan(1200);
  await page.evaluate(()=>{
    const w=window as any;
    w.__feedback.onmessage({kind:'answer',text:'Calendar is in the top row. Click its title to open it.'});
    w.__VOICE_MICROPHONE_CONTROL__.pushPcmFrames(4,2200);
  });
  await expect(reply).toContainText('its title');
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'action',gesture:'highlight',ok:true}));
  await expect(reply).toHaveText('Calendar is in the top row. Click its title to open it.');
  await page.screenshot({path:info.outputPath('cursor-reply.png')});
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'screenDelayed'}));
  await expect(panel).toContainText('Desktop capture is delayed');
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'frameReady'}));
  await expect(panel).not.toContainText('Desktop capture is delayed',{timeout:1500});
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'answer',text:''}));
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'speech',state:'targetChanged'}));
  await expect(panel).toContainText('Target changed');
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'frameReady'}));
  await expect(panel).not.toContainText('Target changed',{timeout:1500});
  // The native speech edge clears the prior answer before a new command.
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'answer',text:''}));
  await expect(reply).toHaveCount(0);
  for (const gesture of ['opening','activated','press','click','highlight','type']) {
    await page.evaluate(gesture=>(window as any).__feedback.onmessage({
      kind:'action',gesture,ok:true,draft:gesture==='type',
    }),gesture);
    await expect(reply).toHaveCount(0);
  }
  // A recovered target should leave the bar stable, with no stale timer
  // left behind to announce an error over the next question.
  await page.evaluate(()=>{
    const send=(window as any).__feedback.onmessage;
    send({kind:'screenDelayed'});
    send({kind:'speech',state:'targetChanged'});
    send({kind:'action',gesture:'click',ok:false});
    send({kind:'frameReady'});
    send({kind:'speech',state:'invalidAction'});
    send({kind:'action',gesture:'press',ok:true});
  });
  await expect(panel).toHaveAttribute('data-layout','listening');
  await expect(reply).toHaveCount(0);
  await page.evaluate(()=>{
    const send=(window as any).__feedback.onmessage;
    send({kind:'speech',state:'noAction'});
    send({kind:'answer',text:'Which calendar should I use?'});
    send({kind:'speech',state:'noAction'});
  });
  await expect(reply).toHaveText('Which calendar should I use?');
  await expect(panel).toHaveAttribute('data-layout','listening');
  await panel.getByRole('textbox').press('Escape');
  await expect(meter).toHaveCount(0);
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'answer',text:'obsolete'}));
  await expect(reply).toHaveCount(0);
  expect((await stream()).filter((x:any)=>x!=='audio')).toEqual(['qwen3.5-omni-flash-realtime',['fast-only','Where is Calendar?'],'stop']);
});

async function openSharedControlBar(page: import('@playwright/test').Page) {
  await page.addInitScript({content:RUN_EVENT_FIXTURE_INIT_SCRIPT});
  await page.goto('/chat/conv-voice-dock');
  const fastModel={connectionId:'visual',provider:'deep_seek',providerEndpointId:'text:vision',model:'visual-fixture'};
  const realtime={connectionId:'ears',protocol:'openAiRealtime',model:'voice-fixture'};
  await page.evaluate(({fastModel,realtime}) => {
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({fastModel,realtime,observeForeground:true}));
    const w=window as any;
    const invoke=w.__TAURI_INTERNALS__.invoke;
    w.__shared={dismissed:[],workspaces:[],starts:[],audio:[],typed:[],requests:[],closed:[],stops:[],unexpected:[]};
    const log=w.__shared;
    w.__TAURI_INTERNALS__.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='create_fast_workspace_cmd')log.workspaces.push(args);
      if(cmd==='start_fast_voice_cmd'){
        log.starts.push(args.request);
        // Keep the actual callback to exercise late delivery after the channel is retired.
        w.__deliver=args.updates.onmessage;
        return {id:'shared-session',sampleRate:24000,appName:'Windows desktop',textInput:true,sharedAgent:true};
      }
      if(cmd==='fast_voice_audio_cmd'){
        log.audio.push(options.headers['x-nexa-live-session']);
        return 'listening';
      }
      if(cmd==='dismiss_fast_voice_offer_cmd'){log.dismissed.push(args.ticket);return true;}
      if(cmd==='fast_voice_text_cmd'){
        log.typed.push(args);
        w.__deliver({kind:'interrupt'});
        w.__deliver({kind:'command',ticket:'typed-ticket',text:args.text});
        return;
      }
      if(cmd==='agent_chat_cmd'){
        const n=log.requests.push(args.request);
        if(w.__holdControlLaunch)await new Promise<void>(resolve=>{w.__releaseControlLaunch=resolve;});
        return {sessionId:args.request.conversationId,runId:'work-'+n,turnId:'turn-'+n,state:'starting'};
      }
      if(cmd==='agent_stop_cmd'){log.stops.push(args.target);return;}
      if(cmd==='stop_fast_voice_cmd'){log.closed.push(args.sessionId);return;}
      if(['agent_steer_cmd','start_live_cmd','live_text_cmd','start_voice_audio_spool_cmd'].includes(cmd))log.unexpected.push(cmd);
      return invoke(cmd,args,options);
    };
  },{fastModel,realtime});
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  const meter=panel.getByTestId('computer-use-meter');
  const log=()=>page.evaluate(()=>(window as any).__shared);
  const pushAudio=()=>page.evaluate(()=>(window as any).__VOICE_MICROPHONE_CONTROL__.pushPcmFrames(2,650));
  await panel.getByRole('button',{name:'Nexa Mode realtime voice'}).click();
  await expect(meter).toBeVisible();
  await pushAudio();
  await expect.poll(async()=>(await log()).audio).toEqual(['shared-session']);
  return {panel,meter,log,pushAudio,fastModel,realtime};
}

test('Fast screen collaboration needs an independent gesture each time and never silently changes a voice-only session',async({page},info)=>{
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(()=>{
    const w=window as any;
    const realtime={connectionId:'ears',protocol:'openAiRealtime',model:'video-fixture'};
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({realtime}));
    const invoke=w.__TAURI_INTERNALS__.invoke;
    const record=w.__directLog={requests:[],closed:[],attempts:0};
    w.__TAURI_INTERNALS__.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='start_fast_voice_cmd'){
        record.requests.push(args.request);
        const live=args.request.liveView===true;
        if(live && record.attempts++===0)throw new Error('declined');
        return {id:live?'direct':'ordinary',sampleRate:24000,appName:'Windows desktop',textInput:true,
          sharedAgent:true,sharing:live};
      }
      if(cmd==='fast_voice_audio_cmd')return 'listening';
      if(cmd==='stop_fast_voice_cmd'){record.closed.push(args.sessionId);return;}
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  const marker=panel.getByTestId('fast-live-sharing');
  const log=()=>page.evaluate(()=>(window as any).__directLog);
  const open=async()=>{
    await panel.locator('.cu-avatar').click({button:'right'});
    await panel.getByRole('button',{name:'Live screen + voice'}).click();
  };
  await open();
  await expect(panel.getByRole('alert')).toBeVisible();
  await expect(marker).toHaveCount(0);
  await expect(panel.getByTestId('computer-use-meter')).toHaveCount(0);
  await open();
  await expect(marker).toHaveText('Sharing');
  await page.mouse.move(67,350);
  await panel.screenshot({path:info.outputPath('direct-sharing.png')});
  await panel.getByRole('button',{name:'Stop current action'}).click();
  await expect(marker).toHaveCount(0);
  await panel.getByRole('button',{name:'Nexa Mode realtime voice'}).click();
  await expect(panel.getByTestId('computer-use-meter')).toBeVisible();
  await expect(marker).toHaveCount(0);
  expect((await log()).requests.map((v:any)=>v.liveView===true)).toEqual([true,true,false]);
  expect((await log()).closed).toEqual(['direct']);
  await panel.getByRole('button',{name:'Stop current action'}).click();
});

test('Fast hearing a partial question previews a calculation locally and never treats a prefix as a completed request',async({page},info)=>{
  const {panel,log}=await openSharedControlBar(page);
  await page.mouse.move(40,330);
  const deliver=(value:unknown)=>page.evaluate(event=>(window as any).__deliver(event),value);
  const field=panel.getByRole('textbox');
  await deliver({kind:'interrupt'});
  await deliver({kind:'preview',hint:{type:'calculation',value:'2'}});
  await expect(field).toHaveAttribute('placeholder','Estimate · 2');
  await panel.screenshot({path:info.outputPath('partial-arithmetic.png')});
  await deliver({kind:'preview',hint:{type:'calculation',value:'private fixture'}});
  await expect(panel.getByTestId('fast-voice-preview')).toHaveCount(0);
  await deliver({kind:'preview',hint:{type:'selection'}});
  await expect(field).toHaveAttribute('placeholder','Listening');
  await expect(panel.getByTestId('fast-voice-preview')).toHaveCount(0);
  await deliver({kind:'preview',hint:{type:'cleared'}});
  await expect(field).toHaveAttribute('placeholder','Listening');
  await deliver({kind:'interrupt'});
  await deliver({kind:'command',ticket:'style-only',text:'把回复背景改成绿色'});
  await expect.poll(async()=>(await log()).dismissed).toEqual(['style-only']);
  // A style change without an answer must not create a "Nexa" sample tooltip.
  await expect(page.getByTestId('fast-pointer-reply')).toHaveCount(0);
  expect((await log()).requests).toHaveLength(0);
  await panel.getByRole('button',{name:'Stop current action'}).click();
  await deliver({kind:'preview',hint:{type:'calculation',value:'99'}});
  await expect(panel.getByTestId('fast-voice-preview')).toHaveCount(0);
  await expect(page.getByTestId('fast-pointer-reply')).toHaveCount(0);
  expect((await log()).requests).toHaveLength(0);
});

test('Fast makes the final voice handoff visible before a slow launch returns',async({page},info)=>{
  const {panel,log}=await openSharedControlBar(page);
  const count=process.env.NEXA_FAST_TIMING_SAMPLES==='30'?30:2;
  const timings=await page.evaluate(async n=>{
    const w=window as any;
    const bar=document.querySelector('[data-testid="computer-use-panel"]')!;
    const field=bar.querySelector('textarea')!;
    const nextFrame=()=>new Promise<void>(resolve=>requestAnimationFrame(()=>resolve()));
    const until=async (condition:()=>boolean)=>{
      const start=performance.now();
      while(!condition()){
        if(performance.now()-start>8000)throw Error('The control bar did not reach its expected state');
        await nextFrame();
      }
    };
    w.__holdControlLaunch=true;
    const data=[];
    for(let index=1;index<=n;index++){
      w.__deliver({kind:'interrupt'});
      w.__deliver({kind:'recognizing',connecting:index===1});
      if(index===1){
        await until(()=>bar.querySelector('[data-testid="fast-progress"]')?.textContent==='Connecting…');
        w.__deliver({kind:'voiceReady'});
      }
      await until(()=>bar.querySelector('[data-testid="fast-progress"]')?.textContent==='Recognizing speech');
      w.__releaseControlLaunch=null;
      const start=performance.now();
      w.__deliver({kind:'command',text:'Check the local fixture',ticket:'sample-'+index});
      await until(()=>bar.querySelector('[data-testid="fast-progress"]')?.textContent==='Got it. Working…'
        && !!bar.querySelector('[data-testid="fast-activity"]')?.getClientRects().length
        && !field.placeholder && !field.value && field.getClientRects().length>0);
      const shown=performance.now();
      await nextFrame();
      data.push([index,Math.round(shown-start),Math.round(performance.now()-start)]);
      // Deliberately keep the launch pending until after the visible feedback.
      await until(()=>!!w.__releaseControlLaunch);
      w.__releaseControlLaunch();
      await nextFrame();await nextFrame();
      const done=w.__toRunEventFixture('agent://run-event',{
        conversationId:'fast-control-test',runId:'work-'+index,turnId:'turn-'+index,type:'done',finishReason:'stop',
        message:{id:'receipt-'+index,conversationId:'fast-control-test',role:'assistant',content:'',toolCalls:[],
          toolCallId:null,artifacts:null,tokenCount:0,createdAt:new Date().toISOString(),sortOrder:index,thinking:null,imageAttachments:null},
      });
      w.__EMIT_TAURI_EVENT__(done.eventName,done.payload);
      await until(()=>!bar.querySelector('[data-testid="fast-activity"]'));
    }
    return data;
  },count);
  expect((await log()).requests).toHaveLength(count);
  expect((await log()).starts).toHaveLength(1);
  const csv=info.outputPath('voice-hand-off.csv');
  await (await import('node:fs/promises')).writeFile(csv,['sample,feedback_frame_ms,following_frame_ms',...timings.map(row=>row.join(','))].join('\n')+'\n');
  await info.attach('voice-hand-off.csv',{contentType:'text/csv',path:csv});
  await panel.getByRole('button',{name:'Stop current action'}).click();
});

test('Fast voice refinement keeps the original run and Stop target without another launch', async ({page}) => {
  const {panel,log}=await openSharedControlBar(page);
  const send=(event:object)=>page.evaluate(value=>(window as any).__deliver(value),event);
  await page.evaluate(()=>{(window as any).__holdControlLaunch=true;});
  await send({kind:'command',ticket:'work-ticket',text:'Click the button'});
  await page.waitForFunction(()=>!!(window as any).__releaseControlLaunch);
  await send({kind:'recognizing'});
  await send({kind:'preview',hint:{type:'selection'}});
  await send({kind:'recognizing'});
  await send({kind:'refined'});
  await page.evaluate(()=>(window as any).__releaseControlLaunch());
  await expect(panel.getByTestId('fast-progress')).toContainText('Working');
  expect((await log()).stops).toEqual([]);
  await send({kind:'recognizing'});
  await expect(panel.getByTestId('fast-progress')).toContainText('Recognizing speech');
  await expect(panel.getByRole('textbox')).toHaveAttribute('placeholder','');
  await send({kind:'refined'});
  await expect(panel.getByTestId('fast-progress')).toContainText('Working');
  await send({kind:'command',ticket:'work-ticket',text:'Click the button'});
  expect((await log()).starts).toHaveLength(1);
  await panel.getByRole('button',{name:'Stop current action'}).click();
  await expect.poll(async()=>(await log()).stops).toContainEqual({runId:'work-1'});
  expect((await log()).requests).toHaveLength(1);
  expect((await log()).unexpected).toEqual([]);
});

test('Fast shared agent keeps one microphone session through speech, typed correction and Stop', async ({page}) => {
  const {panel,meter,log,pushAudio,fastModel,realtime}=await openSharedControlBar(page);
  await page.evaluate(()=>{
    const deliver=(window as any).__deliver;
    deliver({kind:'interrupt'});
    deliver({kind:'command',ticket:'speech-ticket',text:'Write Friday in the draft'});
  });
  const request=(message:string,ticket:string)=>expect.objectContaining({
    conversationId:'fast-control-test',message,executionMode:'normal',
    userArtifacts:expect.objectContaining({kind:'fastComputerUse',computerUseModel:fastModel,computerUseTicket:ticket}),
  });
  const spoken=request('Write Friday in the draft','speech-ticket');
  await expect.poll(async()=>(await log()).requests).toEqual([spoken]);
  await page.evaluate(()=>(window as any).__deliver({kind:'command',ticket:'speech-ticket',text:'Write Friday in the draft'}));
  const field=panel.getByRole('textbox');
  await field.fill('Change Friday to Thursday');
  await field.press('Enter');
  await expect(field).toHaveValue('');
  expect((await log()).typed).toEqual([{sessionId:'shared-session',text:'Change Friday to Thursday'}]);
  // A duplicate of the first ticket can arrive after the correction was
  // queued. It must not replace that correction or re-submit the old words.
  await page.evaluate(()=>(window as any).__deliver({kind:'command',ticket:'speech-ticket',text:'Write Friday in the draft'}));
  // The host retires the interrupted run. Its completion must release only the newest handoff.
  await page.evaluate(()=>{
    const w=window as any;
    const done=w.__toRunEventFixture('agent://run-event',{
      conversationId:'fast-control-test',runId:'work-1',turnId:'turn-1',type:'done',finishReason:'stop',
      message:{id:'first-receipt',conversationId:'fast-control-test',role:'assistant',content:'',toolCalls:[],
        toolCallId:null,artifacts:null,tokenCount:0,createdAt:new Date().toISOString(),sortOrder:1,thinking:null,imageAttachments:null},
    });
    w.__EMIT_TAURI_EVENT__(done.eventName,done.payload);
  });
  const expected=[spoken,request('Change Friday to Thursday','typed-ticket')];
  await expect.poll(async()=>(await log()).requests).toEqual(expected);
  await pushAudio();
  await expect.poll(async()=>(await log()).audio).toEqual(['shared-session','shared-session']);
  await expect(meter).toBeVisible();
  await panel.getByRole('button',{name:'Stop current action'}).click();
  await expect(meter).toHaveCount(0);
  await expect.poll(async()=>(await log()).stops).toContainEqual({runId:'work-2'});
  await page.evaluate(()=>{
    const deliver=(window as any).__deliver;
    deliver({kind:'interrupt'});
    deliver({kind:'command',ticket:'late-ticket',text:'Do not run'});
    deliver({kind:'answer',text:'Stale answer'});
  });
  await expect(page.getByTestId('fast-pointer-reply')).toHaveCount(0);
  const state=await log();
  expect(state.workspaces[0].voice).not.toHaveProperty('observeForeground');
  for (const item of state.requests) expect(item.userArtifacts).not.toHaveProperty('computerUseObserveForeground');
  expect(state).toMatchObject({workspaces:[expect.objectContaining({
    owner:expect.any(String),epoch:expect.any(String),
    voice:{...realtime,fastModel,useModelReasoning:false,instructions:''},
  })],starts:[expect.objectContaining(realtime)],requests:expected,
    closed:['shared-session'],unexpected:[]});
});

test('Fast terminal failure remains visible with the mic open and clears on a correction', async ({page},info) => {
  await page.addInitScript({content:RUN_EVENT_FIXTURE_INIT_SCRIPT});
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(()=>{
    const w=window as any;
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({
      realtime:{connectionId:'ears',protocol:'openAiRealtime',model:'voice-fixture'}}));
    const invoke=w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke=async(cmd:string,args:any,opts:any)=>{
      if(cmd==='start_fast_voice_cmd'){
        w.__deliver=args.updates.onmessage;
        return {id:'shared-session',sampleRate:24000,appName:'Windows desktop',textInput:true,sharedAgent:true};
      }
      if(cmd==='fast_voice_audio_cmd')return 'listening';
      if(cmd==='agent_chat_cmd'){
        w.__voiceLaunched=true;
        return {sessionId:args.request.conversationId,runId:'work-1',turnId:'turn-1',state:'starting'};
      }
      if(cmd==='stop_fast_voice_cmd')return;
      return invoke(cmd,args,opts);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  const meter=panel.getByTestId('computer-use-meter');
  await panel.getByRole('button',{name:'Nexa Mode realtime voice'}).click();
  await expect(meter).toBeVisible();
  await page.evaluate(()=>(window as any).__deliver({kind:'recognizing'}));
  await expect(panel.getByTestId('fast-progress')).toContainText('Recognizing speech');
  await expect(panel.getByRole('textbox')).toHaveAttribute('placeholder','');
  await page.evaluate(()=>(window as any).__deliver({kind:'command',text:'Check this',ticket:'one',timing:{recognitionMs:210}}));
  await expect.poll(()=>page.evaluate(()=>(window as any).__voiceLaunched)).toBe(true);
  await expect(panel.getByTestId('fast-progress')).toContainText('Working');
  const inject=async(type:string) => page.evaluate((type)=>{
    const w=window as any;
    const event=w.__toRunEventFixture('agent://run-event',{
      conversationId:'fast-control-test',runId:'work-1',turnId:'turn-1',type,
      ...(type==='error' ? {message:'Fixture task interrupted'} : {delta:'Unverified attempt'}),
    });
    w.__EMIT_TAURI_EVENT__(event.eventName,event.payload);
  },type);
  await inject('textDelta');
  await page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
  await expect(page.getByTestId('fast-pointer-reply')).toHaveCount(0);
  await inject('error');
  await expect(panel.getByRole('alert')).toContainText('Task interrupted');
  await expect(panel.getByRole('alert')).not.toContainText('Fixture task interrupted');
  await expect(meter).toBeVisible();
  await panel.screenshot({path:info.outputPath('failed-while-listening.png')});
  await page.evaluate(()=>{(window as any).__deliver({kind:'interrupt'});});
  await expect(panel.getByRole('alert')).toHaveCount(0);
  await panel.locator('.cu-avatar').hover();
  await panel.getByRole('button',{name:'Stop recording'}).click();
});

test('Fast changing the control model retires the old workspace, microphone and late offers',async({page})=>{
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(()=>{
    const w=window as any;
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({
      realtime:{connectionId:'mic',protocol:'openAiRealtime',model:'voice-fixture'},
      fastModel:{connectionId:'eyes',provider:'deep_seek',providerEndpointId:null,model:'first'},
    }));
    const invoke=w.__TAURI_INTERNALS__.invoke;
    const sessions=w.__boundaries={allocations:[],opened:[],stops:[],tasks:0};
    w.__TAURI_INTERNALS__.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='create_fast_workspace_cmd')return 'fast-control-'+sessions.allocations.push(args);
      if(cmd==='start_fast_voice_cmd'){
        const n=sessions.opened.push(args.request.conversationId);
        if(n===1)w.__staleVoice=args.updates.onmessage;
        return {id:'voice-'+n,sampleRate:24000,appName:'Windows desktop',textInput:true,sharedAgent:true};
      }
      if(cmd==='stop_fast_voice_cmd'){sessions.stops.push(args.sessionId);return;}
      if(cmd==='fast_voice_audio_cmd')return 'listening';
      if(cmd==='agent_chat_cmd'){sessions.tasks++;return;}
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  const mic=panel.getByRole('button',{name:'Nexa Mode realtime voice'});
  const log=()=>page.evaluate(()=>(window as any).__boundaries);
  await mic.click();
  await expect(panel.getByTestId('computer-use-meter')).toBeVisible();
  await page.evaluate(()=>{
    const p=JSON.parse(localStorage.getItem('nexa.computerUse.preferences')!);
    p.fastModel.model='second';
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify(p));
    window.dispatchEvent(new Event('nexa:fast-preferences'));
  });
  await expect.poll(async()=>(await log()).stops).toEqual(['voice-1']);
  await mic.click();
  await expect.poll(async()=>(await log()).opened).toEqual(['fast-control-1','fast-control-2']);
  await page.evaluate(()=>(window as any).__staleVoice({kind:'command',ticket:'retired',text:'never run'}));
  await panel.locator('.cu-avatar').hover();
  await panel.getByRole('button',{name:'Stop recording'}).click();
  await expect.poll(async()=>(await log()).stops).toEqual(['voice-1','voice-2']);
  const state=await log();
  expect(state.tasks).toBe(0);
  expect(state.allocations[0].epoch).not.toEqual(state.allocations[1].epoch);
  expect(state.allocations.map((a:any)=>a.voice.fastModel.model)).toEqual(['first','second']);
});

test('Fast follows a changed automatic account without reusing a pending handoff',async({page})=>{
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(()=>{
    const w=window as any;
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({voiceMode:'auto'}));
    const invoke=w.__TAURI_INTERNALS__.invoke;
    const changes=w.__autoTest={current:'one',opened:[],workspaces:[],closed:[],actions:0};
    w.__TAURI_INTERNALS__.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='live_connections_cmd')return ['one','two'].map(id=>({
        id,name:id,duplexModels:{openAiRealtime:['speech']},toolModels:['speech'],audioOnlyModels:[],
      }));
      if(cmd==='live_duplex_preference_cmd')return {connectionId:changes.current,protocol:'openAiRealtime',model:'speech'};
      if(cmd==='create_fast_workspace_cmd')return 'fast-control-'+changes.workspaces.push(args.epoch);
      if(cmd==='start_fast_voice_cmd'){
        if(!changes.opened.length)w.__firstInput=args.updates.onmessage;
        changes.opened.push(args.request.connectionId);
        return {id:'listen-'+changes.opened.length,sampleRate:24000,appName:'Windows desktop',textInput:true,sharedAgent:true};
      }
      if(cmd==='stop_fast_voice_cmd'){changes.closed.push(args.sessionId);return;}
      if(cmd==='fast_voice_audio_cmd')return 'listening';
      if(cmd==='agent_chat_cmd'){changes.actions++;return;}
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  const mic=panel.getByRole('button',{name:'Nexa Mode realtime voice'});
  const log=()=>page.evaluate(()=>(window as any).__autoTest);
  await mic.click();
  await expect(panel.getByTestId('computer-use-meter')).toBeVisible();
  await page.evaluate(()=>{
    (window as any).__autoTest.current='two';
    window.dispatchEvent(new Event('nexa:duplex-preference-changed'));
  });
  await expect.poll(async()=>(await log()).closed).toEqual(['listen-1']);
  await mic.click();
  await expect.poll(async()=>(await log()).opened).toEqual(['one','two']);
  await page.evaluate(()=>(window as any).__firstInput({kind:'command',ticket:'expired',text:'must not run'}));
  await panel.locator('.cu-avatar').hover();
  await panel.getByRole('button',{name:'Stop recording'}).click();
  expect(new Set((await log()).workspaces).size).toBe(2);
  expect((await log()).actions).toBe(0);
});

test('Fast shared agent accepts a correction when speech revokes a launch before the host claims it', async ({page})=>{
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(()=>{
    const w=window as any;
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({
      realtime:{connectionId:'ears',protocol:'openAiRealtime',model:'speech-fixture'},
    }));
    const invoke=w.__TAURI_INTERNALS__.invoke;
    const log=w.__handoff={starts:0,requests:[] as any[],stops:[] as any[],closed:0,steered:0};
    w.__TAURI_INTERNALS__.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='start_fast_voice_cmd'){
        log.starts++;
        w.__deliver=args.updates.onmessage;
        return {id:'one-mic',sampleRate:24000,appName:'Windows desktop',textInput:true,sharedAgent:true};
      }
      if(cmd==='fast_voice_audio_cmd')return 'listening';
      if(cmd==='stop_fast_voice_cmd'){log.closed++;return;}
      if(cmd==='agent_steer_cmd'){log.steered++;return;}
      if(cmd==='agent_chat_cmd'){
        log.requests.push(args.request);
        if(log.requests.length===1){
          return new Promise((_,reject)=>{w.__rejectUnclaimed=()=>reject(new Error('Voice handoff expired before launch'));});
        }
        return {sessionId:args.request.conversationId,runId:'corrected-run',turnId:'corrected-turn',state:'starting'};
      }
      if(cmd==='agent_stop_cmd'){
        log.stops.push(args.target);
        if(args.target.idempotencyKey)throw new Error('The task is still starting. Stop will retry after launch.');
        return;
      }
      return invoke(cmd,args,options);
    };
  });
  const log=()=>page.evaluate(()=>(window as any).__handoff);
  const command=(text:string,ticket:string)=>page.evaluate(({text,ticket})=>{
    const deliver=(window as any).__deliver;
    deliver({kind:'interrupt'});
    deliver({kind:'command',ticket,text});
  },{text,ticket});
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  await panel.getByRole('button',{name:'Nexa Mode realtime voice'}).click();
  const meter=panel.getByTestId('computer-use-meter');
  await expect(meter).toBeVisible();
  await command('Open the first document','superseded');
  await expect.poll(async()=>(await log()).requests.length).toBe(1);
  const first=(await log()).requests[0];
  expect(first.userArtifacts.computerUseTicket).toBe('superseded');
  await command('Use the second document instead','replacement');
  await expect.poll(async()=>(await log()).stops).toContainEqual({idempotencyKey:first.idempotencyKey});
  // No run exists, so neither a handle nor a terminal event will ever arrive.
  await page.evaluate(()=>(window as any).__rejectUnclaimed());
  await expect.poll(async()=>(await log()).requests.map((r:any)=>[r.userArtifacts.computerUseTicket,r.message])).toEqual([
    ['superseded','Open the first document'],['replacement','Use the second document instead'],
  ]);
  expect(await log()).toMatchObject({starts:1,closed:0,steered:0});
  await expect(meter).toBeVisible();
  await panel.getByRole('button',{name:'Stop current action'}).click();
  await expect.poll(async()=>(await log()).stops).toContainEqual({runId:'corrected-run'});
  await expect(meter).toHaveCount(0);
});

test('Fast native voice sends ordered raw PCM only to the chosen model and stops on Escape', async ({page},info)=>{
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(()=>{
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({autoSend:true,continuous:true,requireAddress:true,
      realtime:{connectionId:'rt',protocol:'openAiRealtime',model:'gpt-realtime-2.1-mini',requireAddress:true}}));
    const w=window as any;
    const invoke=w.__TAURI_INTERNALS__.invoke;
    w.__voiceLog=[];
    w.__TAURI_INTERNALS__.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='start_fast_voice_cmd'){
        w.__voiceLog.push(args.request);
        w.__feedback=args.updates;
        return {id:'isolated-1',sampleRate:24000,appName:'Calendar'};
      }
      if(cmd==='fast_voice_audio_cmd'){
        w.__voiceLog.push({bytes:args.byteLength,session:options.headers['x-nexa-live-session']});
        return w.__miss ? 'unconfirmed' : 'listening';
      }
      if(cmd==='stop_fast_voice_cmd'){w.__voiceLog.push(args.sessionId);return;}
      if(['agent_chat_cmd','start_voice_audio_spool_cmd','start_live_cmd','live_text_cmd','live_frame_cmd'].includes(cmd)) w.__voiceLog.push(cmd);
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  await panel.getByRole('button',{name:'Nexa Mode realtime voice'}).click();
  const status=panel.getByTestId('fast-voice-status');
  await expect(status).toContainText('Calendar');
  await expect(status).toContainText('gpt-realtime-2.1-mini');
  await expect(panel.getByTestId('computer-use-meter').locator('i')).toHaveCount(35);
  const packets=()=>page.evaluate(()=>(window as any).__voiceLog);
  await page.evaluate(()=>{
    const mic=(window as any).__VOICE_MICROPHONE_CONTROL__;
    mic.speechFrames=14;
    mic.pushPcmFrames(4);
  });
  await expect.poll(packets).toHaveLength(3);
  expect(await packets()).toEqual([
    {owner:expect.any(String),captureId:expect.any(String),conversationId:'fast-control-test',connectionId:'rt',protocol:'openAiRealtime',model:'gpt-realtime-2.1-mini'},
    {bytes:1920,session:'isolated-1'},{bytes:1920,session:'isolated-1'},
  ]);
  await expect.poll(()=>panel.getByTestId('computer-use-meter').locator('i').nth(17).evaluate(n=>n.getBoundingClientRect().height)).toBeGreaterThan(8);
  await panel.screenshot({path:info.outputPath('fast-duplex.png')});
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'speech',state:'understanding'}));
  await expect(status).not.toContainText('Understanding');
  for (const [state,message] of [['noAction','No action'],['targetChanged','Target changed'],['noTranscript','No speech transcript']]) {
    await page.evaluate(state=>{
      const send=(window as any).__feedback.onmessage;
      send({kind:'answer',text:''});
      send({kind:'speech',state});
      send({kind:'speech',state});
    },state);
    await expect(status).toContainText(message);
    await expect(page.getByTestId('fast-pointer-reply')).toHaveCount(0);
  }
  await page.evaluate(()=>(window as any).__feedback.onmessage({kind:'answer',text:''}));
  await expect(status).toContainText('Calendar');
  await page.evaluate(()=>{(window as any).__blocked=true;(window as any).__VOICE_MICROPHONE_CONTROL__.pushPcmFrames(2);});
  await expect.poll(packets).toHaveLength(4);
  await expect(status).not.toContainText('paused during playback');
  await page.evaluate(()=>{
    const w=window as any;
    w.__blocked=false; w.__miss=true;
    w.__VOICE_MICROPHONE_CONTROL__.pushPcmFrames(2);
  });
  await expect(status).toContainText('Check the target');
  await expect(page.getByTestId('fast-pointer-reply')).toHaveCount(0);
  await panel.getByRole('textbox').press('Escape');
  await expect(status).toHaveCount(0);
  await expect.poll(packets).toHaveLength(6);
  expect((await packets()).at(-1)).toBe('isolated-1');
  expect(await page.evaluate(()=>(window as any).__VOICE_MICROPHONE_CONTROL__.stopCalls)).toBeGreaterThan(0);
});

test('Fast native voice cancels a late handshake without opening the microphone',async ({page})=>{
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(()=>{
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({
      realtime:{connectionId:'rt',protocol:'geminiLive',model:'gemini-4-live'}}));
    const w=window as any;
    const invoke=w.__TAURI_INTERNALS__.invoke;
    w.__voiceLog=[];
    w.__TAURI_INTERNALS__.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='start_fast_voice_cmd')return new Promise(resolve=>{w.__grantRealtime=()=>resolve({id:'late',sampleRate:16000,appName:'Calendar'});});
      if(cmd==='stop_fast_voice_cmd'){w.__voiceLog.push(args.sessionId);return;}
      if(cmd==='fast_voice_audio_cmd'||cmd==='agent_chat_cmd')w.__voiceLog.push(cmd);
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  await panel.getByRole('button',{name:'Nexa Mode realtime voice'}).click();
  await expect(panel.getByTestId('fast-voice-status')).toContainText('Connecting');
  await panel.getByRole('textbox').press('Escape');
  await expect(panel.getByTestId('fast-voice-status')).toHaveCount(0);
  await page.evaluate(()=>(window as any).__grantRealtime());
  await expect.poll(()=>page.evaluate(()=>(window as any).__voiceLog)).toEqual(['late']);
  expect(await page.evaluate(()=>(window as any).__VOICE_MICROPHONE_CONTROL__.defaultRequestCalls)).toBe(0);
});

test('panel dictation ignores stale analyser data, bells, clinks and noise captions while staying armed', async ({page}) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    localStorage.setItem('nexa.computerUse.preferences', JSON.stringify({autoSend:true, continuous:true}));
    const w = window as any;
    const invoke = w.__TAURI_INTERNALS__.invoke;
    w.__commands = [];
    w.__finishes = 0;
    w.__TAURI_INTERNALS__.invoke = async (cmd:string,args:any,options:any) => {
      if (cmd === 'finish_realtime_transcription_cmd') return ++w.__finishes === 1 ? '[noise]' : 'Play the first video';
      if (cmd === 'agent_chat_cmd') {
        w.__commands.push(args.request.message);
        return {sessionId:'fast-control-test',runId:'panel-run',turnId:'panel-turn',state:'starting'};
      }
      if (cmd === 'agent_steer_cmd' || cmd === 'agent_stop_cmd') w.__commands.push(cmd);
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel = page.getByTestId('computer-use-panel');
  await panel.locator('.cu-avatar').hover();
  await panel.getByRole('button',{name:'Hands-free dictation'}).click();
  const ready = panel.getByRole('button',{name:'Stop recording'});
  await expect(ready).toBeEnabled();
  const starts = () => page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.voiceSpoolStartCalls);
  const commands = () => page.evaluate(() => (window as any).__commands);
  await page.evaluate(() => {
    const control = (window as any).__VOICE_MICROPHONE_CONTROL__;
    control.speechFrames = 8;
  });
  await expect.poll(() => page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.speechFrames)).toBe(0);
  const noises = () => page.evaluate(() => {
    const control = (window as any).__VOICE_MICROPHONE_CONTROL__;
    control.pushPcmFrames(6, 3000);
    for (const kind of ['bell', 'clinks', 'chime', 'noise']) {
      control.pushSignal(kind, 30);
      control.pushPcmFrames(26);
    }
  });
  await noises();
  expect(await page.evaluate(() => (window as any).__finishes)).toBe(0);
  const phrase = () => page.evaluate(() => {
    const control = (window as any).__VOICE_MICROPHONE_CONTROL__;
    control.pushSignal('speech', 7);
    control.pushPcmFrames(26);
  });
  await phrase();
  await expect.poll(starts).toBe(2);
  await expect(ready).toBeEnabled();
  expect(await commands()).toEqual([]);
  await phrase();
  await expect.poll(starts).toBe(3);
  await expect(ready).toBeEnabled();
  await noises();
  expect(await page.evaluate(() => (window as any).__finishes)).toBe(2);
  expect(await commands()).toEqual(['Play the first video']);
  await expect(ready).toBeEnabled();
});

test('Fast bar keeps playing video speech out of automatic commands and resumes listening', async ({page}) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    localStorage.setItem('nexa.computerUse.preferences', JSON.stringify({autoSend:true,continuous:true}));
    const w = window as any;
    const invoke = w.__TAURI_INTERNALS__.invoke;
    w.__commands = [];
    w.__playback = false;
    w.__TAURI_INTERNALS__.invoke = async (cmd:string,args:any,options:any) => {
      if (cmd === 'agent_chat_cmd') {
        w.__commands.push(args.request.message);
        return {sessionId:'fast-control-test',runId:'panel-run',turnId:'panel-turn',state:'starting'};
      }
      if (cmd === 'computer_use_playback_active_cmd') return w.__playback;
      if (cmd === 'agent_steer_cmd' || cmd === 'agent_stop_cmd') w.__commands.push(cmd);
      if (cmd === 'finish_realtime_transcription_cmd') return w.__playback ? 'Stop.' : 'Play the first video';
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel = page.getByTestId('computer-use-panel');
  await panel.locator('.cu-avatar').hover();
  await panel.getByRole('button',{name:'Hands-free dictation'}).click();
  const speak = async (playback:boolean) => {
    await expect(panel.getByRole('button',{name:'Stop recording'})).toBeEnabled();
    await page.evaluate(value => {
      const w = window as any;
      w.isTauri = true;
      w.__playback = value;
      w.__VOICE_MICROPHONE_CONTROL__.pushSignal('speech', 10);
      w.__VOICE_MICROPHONE_CONTROL__.pushPcmFrames(26);
    }, playback);
  };
  const starts = () => page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.voiceSpoolStartCalls);
  await speak(false);
  await expect.poll(starts).toBe(2);
  await speak(true);
  await expect.poll(starts).toBe(3);
  expect(await page.evaluate(() => (window as any).__commands)).toEqual(['Play the first video']);
  await expect(panel.getByRole('textbox')).toHaveValue('');
  await panel.getByRole('textbox').fill('Next command');
});

for (const mode of ['ordinary', 'hands-free', 'manual review'] as const) {
  test('Fast explicitly opens ' + mode + ' dictation during typed work without changing workspace', async ({page}) => {
    const continuous = mode === 'hands-free';
    const autoSend = mode !== 'manual review';
    await page.goto('/chat/conv-voice-dock');
    await page.evaluate(({continuous, autoSend}) => {
      localStorage.setItem('nexa.computerUse.preferences', JSON.stringify({voiceMode:'dictate',autoSend,continuous}));
      const w = window as any;
      const invoke = w.__TAURI_INTERNALS__.invoke;
      const calls = w.__dictating = {workspaces:0,requests:[] as string[],corrections:[] as unknown[],stops:[] as unknown[],finishes:0};
      w.__TAURI_INTERNALS__.invoke = async (cmd:string,args:any,options:any) => {
        if (cmd === 'create_fast_workspace_cmd') calls.workspaces++;
        if (cmd === 'agent_chat_cmd') {
          calls.requests.push(args.request.message);
          return {sessionId:'fast-control-test',runId:'typed-work',turnId:'typed-turn',state:'running'};
        }
        if (cmd === 'agent_steer_cmd') { calls.corrections.push(args); return; }
        if (cmd === 'agent_stop_cmd') { calls.stops.push(args.target); return; }
        if (cmd === 'computer_use_playback_active_cmd' && w.__probe) {
          w.__probe=false;
          return new Promise(resolve=>{ w.__playbackResult=resolve; });
        }
        if (cmd === 'computer_use_playback_active_cmd') return false;
        if (cmd === 'finish_realtime_transcription_cmd') { calls.finishes++; return w.__words; }
        return invoke(cmd,args,options);
      };
    },{continuous,autoSend});
    await page.getByTestId('open-computer-use-panel').click();
    const panel = page.getByTestId('computer-use-panel');
    const input = panel.getByRole('textbox');
    const status = () => page.evaluate(() => (window as any).__dictating);
    const starts = () => page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.voiceSpoolStartCalls);
    const activeMic = panel.getByRole('button',{name:'Stop recording'});
    const partial = (text:string,sequence:number) => page.evaluate(({text,sequence}) => {
      (window as any).__EMIT_TAURI_EVENT__('speech-to-text:realtime',{
        sessionId:'realtime-voice-test',kind:'interim',update:'replaceSnapshot',text,sequence,
      });
    },{text,sequence});
    const speak = (text:string,frames=8) => page.evaluate(({text,frames})=>{
      const w=window as any;
      w.__words=text;
      w.__VOICE_MICROPHONE_CONTROL__.pushSignal('speech',frames);
    },{text,frames});
    const quiet = (frames=26) => page.evaluate(n=>(window as any).__VOICE_MICROPHONE_CONTROL__.pushPcmFrames(n),frames);
    await input.fill('Check the project records');
    await input.press('Enter');
    await expect(input).toHaveValue('');
    await expect(panel.getByRole('button',{name:'Stop current action'})).toBeVisible();
    expect(await starts()).toBe(0);
    expect(await page.evaluate(()=>(window as any).__VOICE_MICROPHONE_CONTROL__.defaultRequestCalls)).toBe(0);
    await panel.locator('.cu-avatar').hover();
    const mic=panel.getByRole('button',{name:continuous?'Hands-free dictation':'Start voice input'});
    await mic.click();
    await expect(activeMic).toBeEnabled();
    if(continuous) {
      // A provisional stop without matching speech must not cancel work.
      await page.evaluate(()=>{
        const w=window as any;
        w.__VOICE_MICROPHONE_CONTROL__.pushSignal('chime',30);
        w.__VOICE_MICROPHONE_CONTROL__.pushPcmFrames(28);
      });
      await partial('Nexa，停止！',1);
      await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(resolve)));
      expect(await status()).toMatchObject({finishes:0,stops:[],corrections:[]});
      await partial('[noise]',2);
      // Even an addressed stop must wait for the current playback probe.
      await page.evaluate(()=>{const w=window as any; w.isTauri=true; w.__probe=true;});
      await speak('Nexa，停止！');
      await page.waitForFunction(()=>!!(window as any).__playbackResult);
      await partial('Nexa，停止！',3);
      await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(resolve)));
      expect((await status()).stops).toEqual([]);
      await page.evaluate(()=>(window as any).__playbackResult(true));
      await quiet();
      await expect.poll(starts).toBe(2);
      await expect(activeMic).toBeEnabled();
      await speak('[keyboard typing]');
      await quiet();
      await expect.poll(starts).toBe(3);
      await expect(activeMic).toBeEnabled();
      expect(await status()).toMatchObject({finishes:2,stops:[],corrections:[],workspaces:1});
      await page.evaluate(()=>{const w=window as any; w.__probe=true; w.__playbackResult=null;});
    }
    await speak('Select the second project instead');
    if (continuous) {
      await page.waitForFunction(()=>!!(window as any).__playbackResult);
      await partial('Nexa，停止！',1);
      await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(resolve)));
    } else await partial('Select the first',1);
    await partial('Select the second project instead',2);
    await partial('Select the second project instead',2);
    if (continuous) await page.evaluate(()=>(window as any).__playbackResult(false));
    await quiet();
    const correction={conversationId:'fast-control-test',message:'Select the second project instead'};
    if (!autoSend) {
      await expect(activeMic).toBeEnabled();
      await activeMic.click();
      await expect(input).toHaveValue(correction.message);
      expect((await status()).corrections).toEqual([]);
      await input.press('Enter');
    }
    await expect.poll(async()=>(await status()).corrections).toEqual([correction]);
    expect(await status()).toMatchObject({workspaces:1,requests:['Check the project records'],stops:[]});
    if(continuous) {
      await expect.poll(starts).toBe(4);
      await expect(activeMic).toBeEnabled();
      await speak('停。',2);
      await partial('停',1);
      await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(resolve)));
      expect((await status()).stops).toEqual([]);
      await quiet(11);
      await expect.poll(async()=>(await status()).stops).toEqual([{runId:'typed-work'}]);
      await expect(mic).toBeEnabled();
      expect(await starts()).toBe(4);
    } else {
      await expect(mic).toBeEnabled();
      expect(await starts()).toBe(1);
    }
    expect(await status()).toMatchObject({workspaces:1,requests:['Check the project records'],corrections:[correction]});
  });
}

test('hands-free dictation waits for its own receipt and stops listening when the user takes over', async ({page}) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    localStorage.setItem('nexa.computerUse.preferences', JSON.stringify({autoSend:true, continuous:true}));
    const w = window as any;
    w.__spokenStops = [];
    w.__spokenRequests = [];
    const invoke = w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke = async (cmd:string, args:any, options:any) => {
      if (cmd === 'agent_chat_cmd') {
        w.__spokenRequests.push(args.request.message);
        await new Promise<void>(resolve => { w.__acceptSpeech = resolve; });
        return {sessionId:'fast-control-test',runId:'dictated-run',turnId:'dictated-turn',state:'starting'};
      }
      if (cmd === 'agent_stop_cmd') w.__spokenStops.push(args.target);
      if (cmd === 'finish_realtime_transcription_cmd' && w.__stopWord) return w.__stopWord;
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel = page.getByTestId('computer-use-panel');
  const starts = () => page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.voiceSpoolStartCalls);
  await panel.locator('.cu-avatar').hover();
  await panel.getByRole('button',{name:'Hands-free dictation'}).click();
  await expect(panel.getByRole('button',{name:'Stop recording'})).toBeEnabled();
  await page.evaluate(() => {
    const control=(window as any).__VOICE_MICROPHONE_CONTROL__;
    control.pushSignal('speech', 10);
    control.pushPcmFrames(26);
  });
  await page.waitForFunction(() => !!(window as any).__acceptSpeech);
  expect(await starts()).toBe(1);
  await page.evaluate(() => (window as any).__acceptSpeech());
  await expect.poll(starts).toBe(2);
  await expect(panel.getByRole('button',{name:'Stop recording'})).toBeEnabled();
  await panel.getByRole('textbox').fill('I will type instead');
  await expect.poll(() => page.evaluate(() => (window as any).__VOICE_CANCEL_CALLS__)).toContain('voice-2');
  await expect(panel.getByRole('button',{name:'Start voice input'})).toBeEnabled();
  await expect(panel.getByRole('textbox')).toHaveValue('I will type instead');
  expect(await starts()).toBe(2);
  await panel.getByRole('textbox').fill('');
  await panel.locator('.cu-avatar').hover();
  await panel.getByRole('button',{name:'Hands-free dictation'}).click();
  await expect(panel.getByRole('button',{name:'Stop recording'})).toBeEnabled();
  const partial = (text:string, sequence:number) => page.evaluate(({text,sequence}) => {
    (window as any).__EMIT_TAURI_EVENT__('speech-to-text:realtime',{
      sessionId:'realtime-voice-test',kind:'interim',update:'replaceSnapshot',text,sequence,
    });
  }, {text, sequence});
  await partial('stop when ready',1);
  await expect(panel.getByRole('textbox')).toHaveAttribute('placeholder','');
  expect(await page.evaluate(() => (window as any).__spokenStops)).toEqual([]);
  await page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.pushSignal('speech', 3));
  await partial('Nexa，停止！',2);
  await expect.poll(() => page.evaluate(() => (window as any).__spokenStops)).toEqual([{runId:'dictated-run'}]);
  await expect.poll(() => page.evaluate(() => (window as any).__VOICE_CANCEL_CALLS__)).toContain('voice-3');
  await expect(panel.getByRole('button',{name:'Hands-free dictation'})).toBeEnabled();
  await page.evaluate(() => { (window as any).__stopWord = 'Stop.'; });
  await panel.locator('.cu-avatar').hover();
  await panel.getByRole('button',{name:'Hands-free dictation'}).click();
  await expect(panel.getByRole('button',{name:'Stop recording'})).toBeEnabled();
  await page.evaluate(() => {
    const control=(window as any).__VOICE_MICROPHONE_CONTROL__;
    control.pushSignal('speech', 7); control.pushPcmFrames(26);
  });
  await expect(panel.getByRole('button',{name:'Hands-free dictation'})).toBeEnabled();
  expect(await page.evaluate(() => (window as any).__spokenRequests)).toEqual(['final voice transcript']);
  expect(await starts()).toBe(4);
});

test('Stop during final transcription cannot initiate a replay upload or send a late result', async ({page}) => {
  await page.goto('/chat/conv-voice-dock');
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  await page.evaluate(() => {
    const w=window as any;
    const invoke=w.__TAURI_INTERNALS__.invoke;
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({voiceMode:'dictate',autoSend:false,continuous:false}));
    w.__replayed=[];
    w.__TAURI_INTERNALS__.invoke = async (cmd:string, args:any, opts:any) => {
      if (cmd === 'finish_realtime_transcription_cmd') {
        await new Promise<void>(resolve=>{ w.__finishSpeech=resolve; });
        throw new Error('Realtime transcription was cancelled');
      }
      if (cmd === 'transcribe_voice_audio_spool_cmd' || cmd === 'agent_chat_cmd') w.__replayed.push(cmd);
      return invoke(cmd,args,opts);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const bar=page.getByTestId('computer-use-panel');
  await bar.getByRole('button',{name:'Start voice input'}).click();
  await expect(bar.getByRole('button',{name:'Stop recording'})).toBeEnabled();
  await page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.pushPcmFrames(5));
  await bar.locator('.cu-avatar').hover();
  await bar.getByRole('button',{name:'Stop recording'}).click();
  await page.waitForFunction(()=>!!(window as any).__finishSpeech);
  await bar.getByRole('button',{name:'Stop current action'}).click();
  await page.evaluate(() => (window as any).__finishSpeech());
  await expect(bar.getByRole('button',{name:'Start voice input'})).toBeEnabled();
  await expect.poll(()=>page.evaluate(()=>(window as any).__VOICE_CANCEL_CALLS__)).toEqual(['voice-1']);
  expect(await page.evaluate(()=>(window as any).__replayed)).toEqual([]);
  await expect(bar.getByRole('textbox')).toHaveValue('');
});

test('dictation and next-turn Nexus controls remain usable during an active response', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.getByTestId('chat-more-options').click();
  await page.getByTestId('chat-input-textarea').fill('Start a long task');
  await page.getByTestId('chat-send').click();
  await expect(page.getByTestId('chat-stop')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Start voice input' })).toBeEnabled();
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect(page.getByTestId('voice-recording-dock')).toBeVisible();
  await page.getByRole('button',{name:'Multi-agent orchestrator',exact:true}).click();
  await page.getByTestId('chat-nexus-mode').click();
  await page.getByTestId('chat-nexus-confirm').click();
  await expect(page.getByTestId('chat-nexus-mode')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByTestId('chat-stop')).toBeVisible();
  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test', kind: 'interim', update: 'replaceSnapshot', sequence: 1,
        text: 'Here is my next instruction',
      });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), 'Here is my next instruction');
});

for (const overloaded of [false, true]) {
  test(`stop drains retained audio into ${overloaded ? 'canonical replay' : 'realtime transcription'}`, async ({ page }) => {
    await page.goto('/chat/conv-voice-dock');
    await page.getByRole('button', { name: 'Start voice input' }).click();
    await expect(page.getByTestId('voice-recording-dock')).toBeVisible();
    await page.evaluate((large) => {
      (window as unknown as { __VOICE_MICROPHONE_CONTROL__: { flushChunkSizes: number[] } })
        .__VOICE_MICROPHONE_CONTROL__.flushChunkSizes = large ? Array(9).fill(262_144) : [960, 960];
    }, overloaded);
    await page.getByRole('button', { name: 'Stop & Transcribe' }).click();
    await expectDraft(page.getByTestId('chat-input-textarea'),
      overloaded ? 'fallback voice transcript' : 'final voice transcript',
    );
    const received = await page.evaluate(() => {
      const control = (window as unknown as {
        __VOICE_MICROPHONE_CONTROL__: { spoolAudioBytes: number; realtimeAudioBytes: number; realtimeFinishCalls: number };
      }).__VOICE_MICROPHONE_CONTROL__;
      return { spool: control.spoolAudioBytes, realtime: control.realtimeAudioBytes, finishes: control.realtimeFinishCalls };
    });
    expect(received.spool).toBe(overloaded ? 9 * 262_144 : 1_920);
    expect(received.finishes).toBe(overloaded ? 0 : 1);
    if (!overloaded) expect(received.realtime).toBe(received.spool);
  });
}

test('recording dock retracts through intermediate layout heights', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.goto('/chat/conv-voice-dock');
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect(page.getByTestId('voice-recording-dock')).toBeVisible();
  // Visibility can become true during the opening frame. Measure retraction
  // only after the dock has reached its actual open height.
  await expect.poll(() => page.getByTestId('voice-recording-dock').evaluate(dock => dock.parentElement!.style.height)).toBe('auto');
  const heights = await page.evaluate(async () => {
    const dock = document.querySelector('[data-testid="voice-recording-dock"]')!;
    const container = dock.parentElement!;
    const initial = container.getBoundingClientRect().height;
    (dock.querySelector('[aria-label="Cancel and delete recording"]') as HTMLButtonElement).click();
    const samples: number[] = [];
    const start = performance.now();
    while (performance.now() - start < 450) {
      await new Promise(requestAnimationFrame);
      const height = container.isConnected ? container.getBoundingClientRect().height : 0;
      if (height > 0 && height < initial - 1) samples.push(Math.round(height));
    }
    return [...new Set(samples)];
  });
  expect(heights.length).toBeGreaterThan(2);
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
});

test('recording dock exposes responsive live, pause, details, processing, and cancel states', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto('/chat/conv-voice-dock');

  await page.getByRole('button', { name: 'Start voice input' }).click();
  const dock = page.getByTestId('voice-recording-dock');
  await expect(dock).toBeVisible();
  await expect(dock).toHaveAttribute('data-state', 'online');
  await expect(dock).toContainText('en · gpt-live-transcribe');
  await page.getByTestId('screen-capture-toggle').click();
  const capture = page.getByRole('dialog', { name: 'Take screenshot' });
  await expect(capture.getByRole('button', { name: 'Start voice chat', exact: true })).toBeDisabled();
  await page.keyboard.press('Escape');
  await expect(dock).toHaveAttribute('data-state', 'online');
  // A 500 ms native IPC pause must batch the 20 ms microphone frames and
  // continue streaming, not silently abandon the live connection after eight.
  await page.evaluate(() => {
    const control = (window as any).__VOICE_MICROPHONE_CONTROL__;
    control.deferRealtimeAudio = true;
    control.pushPcmFrames(25);
  });
  await expect(dock).toHaveAttribute('data-state', 'online');
  expect(await page.evaluate(() => (window as any).__REALTIME_CANCEL_CALLS__)).toEqual([]);
  await page.evaluate(() => {
    const control = (window as any).__VOICE_MICROPHONE_CONTROL__;
    control.deferRealtimeAudio = false;
    control.releaseRealtimeAudio();
  });
  await expect.poll(() => page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.realtimeAudioBytes)).toBe(24_000);
  expect((await dock.boundingBox())?.width ?? 0).toBeGreaterThanOrEqual(420);
  await page.screenshot({ path: testInfo.outputPath('voice-dock-desktop.png') });

  const waveform = page.getByTestId('microphone-waveform');
  await expect(waveform).toHaveAttribute('data-animated', 'false');

  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 1,
        text: 'check the entire configuration',
      });
  });
  await expect(page.getByTestId('voice-partial-transcript')).toContainText('check the entire configuration');
  await expectDraft(page.getByTestId('chat-input-textarea'), 'check the entire configuration');

  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 2,
        text: '',
      });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), '');

  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 3,
        text: 'check the entire configuration',
      });
  });
  await expect(page.getByTestId('voice-partial-transcript')).toContainText('check the entire configuration');
  await expectDraft(page.getByTestId('chat-input-textarea'), 'check the entire configuration');

  await page.getByTestId('chat-input-textarea').fill('check the whole configuration');
  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 4,
        text: 'check the complete configuration carefully',
      });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), 'check the whole configuration carefully');

  await page.evaluate(() => {
    (window as unknown as { __SET_VOICE_TRACK_MUTED__: (muted: boolean) => void })
      .__SET_VOICE_TRACK_MUTED__(true);
  });
  await expect(dock).toHaveAttribute('data-state', 'buffering');
  await page.evaluate(() => {
    (window as unknown as { __SET_VOICE_TRACK_MUTED__: (muted: boolean) => void })
      .__SET_VOICE_TRACK_MUTED__(false);
  });
  await expect(dock).toHaveAttribute('data-state', 'online');

  await page.getByRole('button', { name: 'Pause recording' }).click();
  await expect(dock).toHaveAttribute('data-state', 'paused');
  await page.getByRole('button', { name: 'Resume recording' }).click();
  await expect(dock).toHaveAttribute('data-state', 'online');

  await page.getByRole('button', { name: 'Audio input details' }).click();
  await expect(dock).toContainText('Studio Microphone');
  await expect(dock).not.toContainText('Configured Microphone');
  await expect(dock).toContainText('Local protected spool');

  await page.setViewportSize({ width: 700, height: 800 });
  await expect.poll(() => dock.evaluate((element) => {
    const dockWidth = element.getBoundingClientRect().width;
    const toolbarWidth = element.closest('[data-testid="chat-input-toolbar"]')?.getBoundingClientRect().width ?? 0;
    return Math.abs(toolbarWidth - dockWidth - 20);
  })).toBeLessThan(8);
  await page.screenshot({ path: testInfo.outputPath('voice-dock-narrow.png') });
  await expect.poll(() => dock.evaluate((element) => {
    const bounds = element.getBoundingClientRect();
    return bounds.top >= 0 && bounds.bottom <= window.innerHeight;
  })).toBe(true);

  const stopTransition = await page.getByRole('button', { name: 'Stop & Transcribe' }).evaluate(
    async (button) => {
      const startedAt = performance.now();
      (button as HTMLButtonElement).click();
      await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
      return {
        elapsedMs: performance.now() - startedAt,
        state: document.querySelector('[data-testid="voice-recording-dock"]')
          ?.getAttribute('data-state'),
      };
    },
  );
  expect(stopTransition.state).toBe('processing');
  expect(stopTransition.elapsedMs).toBeLessThan(300);
  await expectDraft(page.getByTestId('chat-input-textarea'), 'check the whole configuration carefully');
  await expect(dock).toHaveCount(0);

  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect(dock).toBeVisible();
  await page.getByRole('button', { name: 'Cancel and delete recording' }).click();
  await expect(dock).toHaveCount(0);
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __VOICE_CANCEL_CALLS__: string[] }).__VOICE_CANCEL_CALLS__,
  )).toContain('voice-2');
});

test('failed realtime replay preserves words and retries the same draft without duplication', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await page.evaluate(() => {
    const fixture = window as unknown as { __VOICE_MICROPHONE_CONTROL__: { failRealtimeFinish: boolean; failSpoolTranscription: boolean }; __EMIT_TAURI_EVENT__: (name: string, payload: unknown) => void };
    fixture.__VOICE_MICROPHONE_CONTROL__.failRealtimeFinish = true;
    fixture.__VOICE_MICROPHONE_CONTROL__.failSpoolTranscription = true;
    fixture.__EMIT_TAURI_EVENT__('speech-to-text:realtime', { sessionId:'realtime-voice-test', kind:'interim', update:'replaceSnapshot', sequence:1, text:'已有的转写内容' });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), '已有的转写内容');
  await page.getByRole('button', { name: 'Stop & Transcribe' }).click();
  const retry = page.getByRole('button', { name: 'Retry transcription', exact: true });
  await expect(retry).toBeVisible();
  await expectDraft(page.getByTestId('chat-input-textarea'), '已有的转写内容');
  await page.evaluate(() => { (window as unknown as { __VOICE_MICROPHONE_CONTROL__: { failSpoolTranscription: boolean } }).__VOICE_MICROPHONE_CONTROL__.failSpoolTranscription = false; });
  await retry.click();
  await expectDraft(page.getByTestId('chat-input-textarea'), 'fallback voice transcript');
});

test('rapid revised Chinese snapshots remain identical in the dock and composer', async ({ page }, testInfo) => {
  await page.goto('/chat/conv-voice-dock');
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect(page.getByTestId('voice-recording-dock')).toBeVisible();
  const corrected = '所以情况就是这么个情况，所以我不认为你这么做的是最合适的，我们要做一些更加适合他的，就是只给他几留一两，比如说三四个目标让他做就行了。';
  await page.evaluate(async (text) => {
    const emit = (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void }).__EMIT_TAURI_EVENT__;
    for (let sequence = 1; sequence <= 150; sequence += 1) {
      emit('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test', kind: 'interim', update: 'replaceSnapshot', sequence,
        text: sequence === 150 ? text : `${sequence % 2 ? '我只是想让这个实习生完成这些任。' : '我只是想让这个实习生完成这些任务。'}${text.slice(0, Math.ceil(sequence / 2))}`,
      });
      await new Promise(resolve => setTimeout(resolve, 1));
    }
  }, corrected);
  await expect(page.getByTestId('voice-partial-transcript')).toContainText(corrected);
  await expectDraft(page.getByTestId('chat-input-textarea'), corrected);
  await page.getByTestId('chat-input').screenshot({ path: testInfo.outputPath('corrected-live-transcript.png') });
});

test('live dictation stays pinned to the draft where recording started', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect(page.getByTestId('voice-recording-dock')).toBeVisible();

  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 1,
        text: 'owned by the first draft',
      });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), 'owned by the first draft');

  await page.getByRole('button', { name: /Other Voice Draft/ }).click();
  await expect(page).toHaveURL(/\/chat\/conv-voice-other$/);
  await expectDraft(page.getByTestId('chat-input-textarea'), '');

  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 2,
        text: 'owned by the first draft and continued',
      });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), '');

  await page.getByRole('button', { name: /Voice Dock/ }).click();
  await expectDraft(page.getByTestId('chat-input-textarea'), 'owned by the first draft and continued');
  await page.keyboard.press('Escape');
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
});

test('CJK live dictation preserves a manual correction and appends without spaces', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect(page.getByTestId('voice-recording-dock')).toBeVisible();

  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 1,
        text: '今天天气',
      });
  });
  const composer = page.getByTestId('chat-input-textarea');
  await expectDraft(composer, '今天天气');

  await composer.fill('明天天气');
  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 2,
        text: '今天天气很好',
      });
  });
  await expectDraft(composer, '明天天气很好');

  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 3,
        text: '今天天气很好。',
      });
  });
  await expectDraft(composer, '明天天气很好。');

  await page.keyboard.press('Escape');
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
  await expectDraft(composer, '明天天气很好。');
});

test('sending an interim transcript terminates dictation without repopulating the composer', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect(page.getByTestId('voice-recording-dock')).toBeVisible();

  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 1,
        text: 'send this interim transcript',
      });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), 'send this interim transcript');

  await page.getByTestId('chat-send').click();
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
  await expectDraft(page.getByTestId('chat-input-textarea'), '');

  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 2,
        text: 'send this interim transcript with a late suffix',
      });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), '');
});

test('sending during transcription rejects the late finalized transcript', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 1,
        text: 'send while finalizing',
      });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), 'send while finalizing');

  await page.getByRole('button', { name: 'Stop & Transcribe' }).click();
  await expect(page.getByTestId('voice-recording-dock')).toHaveAttribute('data-state', 'processing');
  await page.getByTestId('chat-send').click();
  await expectDraft(page.getByTestId('chat-input-textarea'), '');
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
  await page.waitForTimeout(500);
  await expectDraft(page.getByTestId('chat-input-textarea'), '');
});

test('batch fallback clears the stale realtime hypothesis before a draft switch', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { failRealtimeFinish: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.failRealtimeFinish = true;
  });
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 1,
        text: 'stale realtime hypothesis',
      });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), 'stale realtime hypothesis');

  await page.getByRole('button', { name: 'Stop & Transcribe' }).click();
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
  await expectDraft(page.getByTestId('chat-input-textarea'), 'fallback voice transcript');

  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 2,
        text: 'late queued realtime hypothesis',
      });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), 'fallback voice transcript');

  await page.getByRole('button', { name: /Other Voice Draft/ }).click();
  await expect(page).toHaveURL(/\/chat\/conv-voice-other$/);
  await expectDraft(page.getByTestId('chat-input-textarea'), '');
  await page.getByRole('button', { name: /Voice Dock/ }).click();
  await expectDraft(page.getByTestId('chat-input-textarea'), 'fallback voice transcript');
});

test('realtime success clears its hypothesis even when private spool cleanup is deferred', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { failVoiceSpoolCancel: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.failVoiceSpoolCancel = true;
  });
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await page.evaluate(() => {
    (window as unknown as { __EMIT_TAURI_EVENT__: (event: string, payload: unknown) => void })
      .__EMIT_TAURI_EVENT__('speech-to-text:realtime', {
        sessionId: 'realtime-voice-test',
        kind: 'interim',
        update: 'replaceSnapshot',
        sequence: 1,
        text: 'stale successful hypothesis',
      });
  });
  await expectDraft(page.getByTestId('chat-input-textarea'), 'stale successful hypothesis');

  await page.getByRole('button', { name: 'Stop & Transcribe' }).click();
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
  await expectDraft(page.getByTestId('chat-input-textarea'), 'final voice transcript');

  await page.getByRole('button', { name: /Other Voice Draft/ }).click();
  await expect(page).toHaveURL(/\/chat\/conv-voice-other$/);
  await expectDraft(page.getByTestId('chat-input-textarea'), '');
  await page.getByRole('button', { name: /Voice Dock/ }).click();
  await expectDraft(page.getByTestId('chat-input-textarea'), 'final voice transcript');
});

test('cancelling during provider readiness never continues into voice resource startup', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { deferAppConfig: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.deferAppConfig = true;
  });
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { appConfigPending: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.appConfigPending,
  )).toBe(true);

  await page.getByTestId('chat-input-textarea').fill('send while provider readiness is pending');
  await page.getByTestId('chat-send').click();
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { grantAppConfig: () => void };
    }).__VOICE_MICROPHONE_CONTROL__.grantAppConfig();
  });

  await expect.poll(() => page.evaluate(() => {
    const control = (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: {
        appConfigPending: boolean;
        voiceSpoolStartCalls: number;
        defaultRequestCalls: number;
      };
    }).__VOICE_MICROPHONE_CONTROL__;
    return !control.appConfigPending
      && control.voiceSpoolStartCalls === 0
      && control.defaultRequestCalls === 0;
  })).toBe(true);
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
  await expectDraft(page.getByTestId('chat-input-textarea'), '');
});

test('cancelling a pending spool creation deletes the late spool before microphone startup', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { deferVoiceSpoolStart: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.deferVoiceSpoolStart = true;
  });
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { voiceSpoolStartPending: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.voiceSpoolStartPending,
  )).toBe(true);

  await page.getByTestId('chat-input-textarea').fill('send while spool creation is pending');
  await page.getByTestId('chat-send').click();
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { grantVoiceSpoolStart: () => void };
    }).__VOICE_MICROPHONE_CONTROL__.grantVoiceSpoolStart();
  });

  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __VOICE_CANCEL_CALLS__: string[] }).__VOICE_CANCEL_CALLS__,
  )).toContain('voice-1');
  const resourceStarts = await page.evaluate(() => {
    const control = (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: {
        realtimeStartCalls: number;
        defaultRequestCalls: number;
      };
    }).__VOICE_MICROPHONE_CONTROL__;
    return [control.realtimeStartCalls, control.defaultRequestCalls];
  });
  expect(resourceStarts).toEqual([0, 0]);
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
});

test('unmounting during spool creation preserves the late spool without starting capture', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { deferVoiceSpoolStart: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.deferVoiceSpoolStart = true;
  });
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { voiceSpoolStartPending: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.voiceSpoolStartPending,
  )).toBe(true);

  await page.getByRole('link', { name: 'Settings' }).click();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { grantVoiceSpoolStart: () => void };
    }).__VOICE_MICROPHONE_CONTROL__.grantVoiceSpoolStart();
  });

  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __VOICE_FINISH_CALLS__: string[] }).__VOICE_FINISH_CALLS__,
  )).toContain('voice-1');
  expect(await page.evaluate(() =>
    (window as unknown as { __VOICE_CANCEL_CALLS__: string[] }).__VOICE_CANCEL_CALLS__,
  )).not.toContain('voice-1');
  expect(await page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { defaultRequestCalls: number };
    }).__VOICE_MICROPHONE_CONTROL__.defaultRequestCalls,
  )).toBe(0);
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
});

test('cancelling a pending realtime session closes late resources before microphone startup', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { deferRealtimeStart: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.deferRealtimeStart = true;
  });
  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { realtimeStartPending: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.realtimeStartPending,
  )).toBe(true);

  await page.getByTestId('chat-input-textarea').fill('send while realtime startup is pending');
  await page.getByTestId('chat-send').click();
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { grantRealtimeStart: () => void };
    }).__VOICE_MICROPHONE_CONTROL__.grantRealtimeStart();
  });

  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __REALTIME_CANCEL_CALLS__: string[] }).__REALTIME_CANCEL_CALLS__,
  )).toContain('realtime-voice-test');
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __VOICE_CANCEL_CALLS__: string[] }).__VOICE_CANCEL_CALLS__,
  )).toContain('voice-1');
  expect(await page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { defaultRequestCalls: number };
    }).__VOICE_MICROPHONE_CONTROL__.defaultRequestCalls,
  )).toBe(0);
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
});

test('a delayed microphone grant is released after the chat recorder unmounts', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { deferGrant: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.deferGrant = true;
  });

  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { grantPending: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.grantPending,
  )).toBe(true);

  await page.getByRole('link', { name: 'Settings' }).click();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { grant: () => void };
    }).__VOICE_MICROPHONE_CONTROL__.grant();
  });

  await expect.poll(() => page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { stopCalls: number };
    }).__VOICE_MICROPHONE_CONTROL__.stopCalls,
  )).toBeGreaterThanOrEqual(1);
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
});

test('capture resources close while a stale worklet module is still loading', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { deferWorkletModule: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.deferWorkletModule = true;
  });

  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { workletModulePending: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.workletModulePending,
  )).toBe(true);

  await page.getByRole('link', { name: 'Settings' }).click();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
  await expect.poll(() => page.evaluate(() => {
    const control = (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { stopCalls: number; contextCloseCalls: number };
    }).__VOICE_MICROPHONE_CONTROL__;
    return control.stopCalls >= 1 && control.contextCloseCalls >= 1;
  })).toBe(true);

  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { grantWorkletModule: () => void };
    }).__VOICE_MICROPHONE_CONTROL__.grantWorkletModule();
  });
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
});

test('a stale selected-device failure never opens the default microphone', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { deferExactFailure: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.deferExactFailure = true;
  });

  await page.getByRole('button', { name: 'Start voice input' }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { exactFailurePending: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.exactFailurePending,
  )).toBe(true);

  await page.getByRole('link', { name: 'Settings' }).click();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
  await page.evaluate(() => {
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { rejectExact: () => void };
    }).__VOICE_MICROPHONE_CONTROL__.rejectExact();
  });

  await expect.poll(() => page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { exactFailurePending: boolean };
    }).__VOICE_MICROPHONE_CONTROL__.exactFailurePending,
  )).toBe(false);
  await page.evaluate(() => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())));
  expect(await page.evaluate(() =>
    (window as unknown as {
      __VOICE_MICROPHONE_CONTROL__: { defaultRequestCalls: number };
    }).__VOICE_MICROPHONE_CONTROL__.defaultRequestCalls,
  )).toBe(0);
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
});


test('holding the message box records once and releasing appends to the unsent draft', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Keep these words');
  await input.hover({ position: { x: 19, y: 24 } });
  const box = (await input.boundingBox())!;
  // Point at the text line, above the empty lower half of the textarea.
  const y = box.y + 24;
  await page.mouse.move(box.x + 19, y);
  await page.mouse.down();
  await page.mouse.move(box.x + 100, y, { steps: 3 });
  await page.waitForTimeout(550);
  await page.mouse.up();
  expect(await input.evaluate(el => !el.ownerDocument.getSelection()?.isCollapsed)).toBe(true);
  expect(await page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.voiceSpoolStartCalls)).toBe(0);
  await input.press('End');

  await page.mouse.move(box.x + box.width / 2, y);
  await page.mouse.down();
  await expect(page.locator('.voice-btn-recording')).toBeVisible();
  await page.mouse.up();
  await expectDraft(input, 'Keep these words final voice transcript');
  expect(await page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.realtimeFinishCalls)).toBe(1);
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
});

test('releasing the message box before microphone permission never captures after release', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Original');
  await page.evaluate(() => { (window as any).__VOICE_MICROPHONE_CONTROL__.deferGrant = true; });
  await input.hover();
  await page.mouse.down();
  await expect.poll(() => page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.grantPending)).toBe(true);
  await page.mouse.up();
  await page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.grant());
  await expect.poll(() => page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.stopCalls)).toBeGreaterThan(0);
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
  await expectDraft(input, 'Original');
  expect(await page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.realtimeFinishCalls)).toBe(0);
});


test('a held recording cancels on window blur without changing the draft', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Keep this draft');
  await input.hover();
  await page.mouse.down();
  await expect(page.locator('.voice-btn-recording')).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event('blur')));
  await page.mouse.up();
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
  await expectDraft(input, 'Keep this draft');
  expect(await page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.realtimeFinishCalls)).toBe(0);
});

test('a late hold transcript updates only the draft where dictation started', async ({ page }) => {
  await page.goto('/chat/conv-voice-dock');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Draft A');
  await page.evaluate(() => {
    const shell = (window as any).__TAURI_INTERNALS__;
    const invoke = shell.invoke;
    shell.invoke = async (command: string, ...args: unknown[]) => {
      if (command === 'finish_realtime_transcription_cmd') {
        await new Promise<void>(resolve => { (window as any).__FINISH_HELD_TRANSCRIPT__ = resolve; });
      }
      return invoke(command, ...args);
    };
  });
  await input.hover();
  await page.mouse.down();
  await expect(page.locator('.voice-btn-recording')).toBeVisible();
  await page.mouse.up();
  await expect.poll(() => page.evaluate(() => typeof (window as any).__FINISH_HELD_TRANSCRIPT__)).toBe('function');
  await page.getByRole('button', { name: /Other Voice Draft/ }).click();
  await expect(input).toHaveAttribute('data-draft-key', /conv-voice-other/);
  await input.fill('Draft B');
  await page.evaluate(() => (window as any).__FINISH_HELD_TRANSCRIPT__());
  await expect(page.getByTestId('voice-recording-dock')).toHaveCount(0);
  await expectDraft(input, 'Draft B');
  await page.getByRole('button', { name: /Voice Dock/ }).click();
  await expectDraft(input, 'Draft A final voice transcript');
});
