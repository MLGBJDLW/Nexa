import { expectDraft } from './draft-editor';
import { expect, test } from './timeline-test';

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
      pushPcmFrames: (_count: number) => {},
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
        microphoneControl.pushPcmFrames = (count) => {
          for (let frame = 0; frame < count; frame++) {
            this.port.onmessage?.({ data: { type: 'pcm', buffer: new ArrayBuffer(960) } });
          }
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

test('panel dictation ignores saved recordings and sends one fresh final transcript after a pause', async ({page}) => {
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
  await expect(panel.getByRole('textbox')).toHaveAttribute('placeholder','正在输入');
  const sent = () => page.evaluate(() => (window as any).__dictated);
  expect(await sent()).toEqual([]);
  await page.evaluate(() => {
    const control = (window as any).__VOICE_MICROPHONE_CONTROL__;
    control.pushPcmFrames(5);
    control.speechFrames = 6;
  });
  await expect.poll(sent).toEqual(['final voice transcript']);
  await expect(panel.getByRole('textbox')).toHaveValue('');
  await expectDraft(draft,'Private composer draft');
  expect(await page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.voiceSpoolStartCalls)).toBe(1);
  expect(await sent()).toEqual(['final voice transcript']);
});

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
        return {sessionId:'conv-voice-dock',runId:'dictated-run',turnId:'dictated-turn',state:'starting'};
      }
      if (cmd === 'agent_stop_cmd') w.__spokenStops.push(args.target);
      if (cmd === 'finish_realtime_transcription_cmd' && w.__stopWord) return w.__stopWord;
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel = page.getByTestId('computer-use-panel');
  const starts = () => page.evaluate(() => (window as any).__VOICE_MICROPHONE_CONTROL__.voiceSpoolStartCalls);
  await panel.getByRole('button',{name:'Hands-free dictation'}).click();
  await expect(panel.getByRole('button',{name:'Stop recording'})).toBeEnabled();
  await page.evaluate(() => {
    const control=(window as any).__VOICE_MICROPHONE_CONTROL__;
    control.pushPcmFrames(5);
    control.speechFrames=6;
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
  await panel.getByRole('button',{name:'Hands-free dictation'}).click();
  await expect(panel.getByRole('button',{name:'Stop recording'})).toBeEnabled();
  const partial = (text:string, sequence:number) => page.evaluate(({text,sequence}) => {
    (window as any).__EMIT_TAURI_EVENT__('speech-to-text:realtime',{
      sessionId:'realtime-voice-test',kind:'interim',update:'replaceSnapshot',text,sequence,
    });
  }, {text, sequence});
  await partial('stop when ready',1);
  await expect(panel.getByRole('textbox')).toHaveAttribute('placeholder','stop when ready');
  expect(await page.evaluate(() => (window as any).__spokenStops)).toEqual([]);
  await partial('Nexa，停止！',2);
  await expect.poll(() => page.evaluate(() => (window as any).__spokenStops)).toEqual([{runId:'dictated-run'}]);
  await expect.poll(() => page.evaluate(() => (window as any).__VOICE_CANCEL_CALLS__)).toContain('voice-3');
  await expect(panel.getByRole('button',{name:'Hands-free dictation'})).toBeEnabled();
  await page.evaluate(() => { (window as any).__stopWord = 'Stop.'; });
  await panel.getByRole('button',{name:'Hands-free dictation'}).click();
  await expect(panel.getByRole('button',{name:'Stop recording'})).toBeEnabled();
  await page.evaluate(() => {
    const control=(window as any).__VOICE_MICROPHONE_CONTROL__;
    control.pushPcmFrames(5); control.speechFrames=6;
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
  await bar.getByRole('button',{name:'Stop recording'}).click();
  await page.waitForFunction(()=>!!(window as any).__finishSpeech);
  await bar.getByRole('button',{name:'Stop the current chat or call'}).click();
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
