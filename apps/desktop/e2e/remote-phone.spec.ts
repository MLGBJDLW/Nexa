import { expectDraft } from './draft-editor';
import { roseWaterTheme, waterColor } from './duplex-water';
import { draftFileBytes } from './draft-attachment-files';
import { selectControl } from './select-control';
import { expect, test, type Page, type WebSocketRoute } from "@playwright/test";
import { readFileSync } from 'node:fs';
const previewPolicies = readFileSync(new URL('../../../crates/remote/src/html_preview.rs', import.meta.url), 'utf8');
const previewPolicy = (name: string) => previewPolicies.match(new RegExp(`pub const ${name}: &str = "([^"]+)"`))![1];
const nativePhoneCsp = JSON.parse(readFileSync(new URL('../../mobile/src-tauri/tauri.conf.json', import.meta.url), 'utf8')).app.security.csp as string;
test.use({
  viewport: { width: 390, height: 844 },
  launchOptions: {
    args: [
      "--use-fake-ui-for-media-stream",
      "--use-fake-device-for-media-stream",
    ],
  },
});
async function fixture(page: Page, publicProbeDelayMs = 0, audioAckDelayMs = 0, deferConnections = false) {
  let lan = true;
  let away = true;
  let socket: WebSocketRoute | null = null;
  let pairCount = 0;
  let workspaceGranted = false;
  let idleWorktree = false;
  const ticketOrigins: string[] = [];
  let audio = 0;
  let frames = 0;
  let starts = 0;
  const desktopVoice: {connectionId: string; protocol: string; model: string; voice?: string} = { connectionId: 'voice-openai', protocol: 'openAiRealtime', model: 'gpt-realtime-2.1' };
  let duplexPreference: typeof desktopVoice | null = desktopVoice;
  let voiceAccountsAvailable = true;
  let sessionRoute: {model: string; handler?: 'host' | 'client'} | undefined;
  let stopped = 0;
  let sockets = 0;
  let uncertainStart = false;
  const launches: string[] = [];
  const actions: any[] = [];
  let preferences: any = null;
  const htmlPreviews = new Map<string, string>();
  await page.route(url => url.pathname.startsWith('/preview/'), route => {
    const [, , id, document] = new URL(route.request().url()).pathname.split('/');
    const html = htmlPreviews.get(`/preview/${id}`);
    return route.fulfill({ status: html == null ? 404 : 200, contentType:'text/html',
      headers:{ 'content-security-policy':previewPolicy(document ? 'DOCUMENT_CSP' : 'HOST_CSP'), 'permissions-policy':previewPolicy('PERMISSIONS_POLICY') },
      body:html == null ? '' : document ? html : `<!doctype html><style>html,body,iframe{margin:0;width:100%;height:100%;border:0}</style><iframe title="Generated content" sandbox="allow-scripts" src="/preview/${id}/document"></iframe>` });
  });
  let voiceId = '';
  let voiceText = '';
  let voiceSequence = 0;
  let historyEnabled = false;
  let modelScopedOptions = false;
  let holdLaunch = false;
  const historyReplies: Array<() => void> = [];
  const textReplies: Array<() => void> = [];
  const launchReplies: Array<() => void> = [];
  const runEvents: any[] = [];
  let eventSequence = 0;
  let runStatus = 'running';
  const connectionReplies: Array<() => void> = [];
  let finalAnswer: string | null = null;
  let interrupted: {text: string; continuation?: string} | null = null;
  let resumeCalls = 0;
  let holdResume = false;
  let releaseResume: (() => void) | undefined;
  let currentRunId = "run-1";
  let approvalItems: any[] = [];
  let interactionItems: any[] = [];
  const conversations = [
    { id: "chat-1", title: "Product review", model: "qwen-vl" },
  ];
  let searchableChat = { id: 'past', title: 'Previous review' };
  const manifest = {
    serverId: "desktop-1",
    capabilities: [] as string[],
    endpoints: [
      { url: "https://nexa-lan.test", kind: "lan" },
      { url: "https://nexa-away.test", kind: "tunnel" },
    ],
    reconnectGraceSeconds: 30,
  };
  let nextReadyRoutes: typeof manifest.endpoints | undefined;
  let screenSession: string | null = null;
  const live = {
    id: "live-1",
    mode: "qwenRealtime",
    model: "qwen3.5-omni-flash-realtime",
    phase: "listening",
    sampleRate: 16000,
    startedAt: new Date().toISOString(),
    sequence: 0,
    entries: [] as any[],
    metrics: {
      framesReceived: 0,
      framesSubmitted: 0,
      framesReplaced: 0,
      audioMs: 0,
      lastResponseMs: null,
      omittedEntries: 0,
    },
    error: null,
  };
  await page.addInitScript(() => {
    localStorage.setItem("nexa-locale", "en");
    const tracks: MediaStreamTrack[] = [];
    const capture = navigator.mediaDevices.getUserMedia.bind(
      navigator.mediaDevices,
    );
    navigator.mediaDevices.getUserMedia = async (constraints) => {
      const stream = await capture(constraints);
      tracks.push(...stream.getTracks());
      return stream;
    };
    Object.assign(window, { __remoteTracks: tracks });
  });
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (
      (url.hostname === "nexa-lan.test" && !lan) ||
      (url.hostname === "nexa-away.test" && !away)
    ) {
      await route.abort("internetdisconnected");
      return;
    }
    const headers = {
      "access-control-allow-origin": "*",
      "access-control-allow-headers": "Authorization, Content-Type",
      "access-control-allow-methods": "GET, POST, OPTIONS",
      "content-type": "application/json",
    };
    if (request.method() === "OPTIONS") {
      await route.fulfill({ status: 204, headers });
      return;
    }
    let result: unknown;
    if (url.pathname === "/api/health") {
      if (url.hostname === "nexa-away.test" && publicProbeDelayMs)
        await new Promise((resolve) => setTimeout(resolve, publicProbeDelayMs));
      result = { serverId: "desktop-1" };
    } else if (url.pathname === '/api/socket-ticket') {
      expect(request.headers().authorization).toBe(`Bearer ${'a'.repeat(64)}`);
      ticketOrigins.push(url.origin);
      result = {ticket:'b'.repeat(32)};
    } else if (url.pathname === "/api/pair") {
      pairCount++;
      result = {
        token: "a".repeat(64),
        device: { id: "phone-1", name: "Phone", capabilities: workspaceGranted ? ['portable-workspace-v1'] : [] },
        manifest,
      };
    } else {
      expect(request.headers().authorization).toBe(`Bearer ${"a".repeat(64)}`);
      const { id, method, params } = request.postDataJSON();
      let value: unknown = null;
      switch (method) {
        case 'chat.fleet':
          actions.push({ method, params });
          value = [{ id:'run-1', conversationId:'chat-1', title:'Prepare board brief', status:'running', phase:'tooling', workers:1, workerNames:['Atlas'] }];
          break;
        case 'workspace.exchange':
          actions.push({ method, params });
          if (!workspaceGranted) throw new Error('Workspace sharing required');
          if (params.request.action === 'fleetCandidates') value = idleWorktree ? [] : [{ id:'c1', conversationId:'chat-1', label:'Reviewed draft', mode:'git_worktree', summary:'brief.md | 2 ++', status:'ready', canPreview:true }];
          if (params.request.action === 'fleetRuns') value = [];
          if (params.request.action === 'fleetWorktrees') value = idleWorktree ? [{conversationId:'chat-2',title:'Idle design chat'}] : [];
          if (params.request.action === 'fleetDiff') value = { text:'@@ -1 +1 @@\n+Reviewed copy', truncated:false };
          break;
        case 'screen.pull':
          value = screenSession ? { sessionId:screenSession, frameId:screenSession, observationId:'current', windowId:12, title:screenSession,
            controlAvailable:true, ...(params?.knownFrameId === screenSession ? {unchanged:true} : {image:{width:1,height:1,mimeType:'image/png',base64:'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+j9ioAAAAASUVORK5CYII='}}) } : {active:false};
          break;
        case 'screen.input':
        case 'screen.release':
          actions.push({method,params}); value = {accepted:true}; break;
        case 'files.preview':
          actions.push({method, params});
          value = { path:params.path, displayName:'result.html', extension:'.html', kind:'text', language:'html', content:'<button id="counter">Count 0</button><script>let count=0; document.getElementById("counter").onclick=()=>document.getElementById("counter").textContent="Count "+(++count); try { parent.localStorage.getItem("nexa"); document.body.dataset.isolated="false"; } catch { document.body.dataset.isolated="true"; }</script>' };
          break;
        case 'files.data':
          actions.push({method, params});
          value = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=';
          break;
        case 'preview.html':
          actions.push({method, params}); value = '/preview/example'; htmlPreviews.set('/preview/example', params.html); break;
        case 'preview.release':
          actions.push({method, params}); htmlPreviews.delete(`/preview/${params.id}`); break;
        case 'voice.start':
          voiceId = params.requestId;
          actions.push({method, params});
          value = { sessionId:voiceId, sampleRate:16000 };
          break;
        case 'voice.snapshot':
          value = { sessionId:voiceId, sampleRate:16000, sequence:voiceSequence, text:voiceText, phase:'recording' };
          break;
        case 'voice.finish':
          actions.push({method, params});
          value = { text:voiceText };
          break;
        case 'voice.cancel': actions.push({method, params}); break;
        case 'connection.preferences': value = preferences; break;
        case "models.list":
          if (modelScopedOptions) actions.push({method, params});
          value = { connectionId: params.connectionId, discoverySucceeded: true, error: null, modelScopedOptions, models: [
            { id: 'qwen-vl', name: 'Qwen VL', vision: true, reasoning: null },
            { id: 'qwen-plus', name: 'Qwen Plus', vision: true, reasoning: { mode:'optional', effortLevels:['low', 'high'] } },
            { id: 'gpt-6.3-astra', name: 'GPT-6.3 Astra', serviceTiers: ['fast'], vision: true, reasoning: !modelScopedOptions || params.model === 'gpt-6.3-astra' ? { mode:'always', effortLevels:['low', 'medium', 'high', 'xhigh', 'max', 'persistent'] } : null },
          ] };
          break;
        case "connections.list":
          if (deferConnections) await new Promise<void>(resolve => connectionReplies.push(resolve));
          value = [
            { id: "qwen", name: "Qwen", model: "qwen-vl", isDefault: true, externalAgent: modelScopedOptions },
          ];
          break;
        case "chat.list":
          value = { items: conversations, nextCursor: null };
          break;
        case "chat.search":
          value = { items: [{ ...searchableChat,
            ...(params.query === 'handover' ? { messageId:'early', messageOrder:5, snippet:'handover finding' }
              : { messageId:null, messageOrder:null, snippet:null }) }], next: null };
          break;
        case "chat.read":
          if (interrupted && params.conversationId === 'chat-1') {
            const rows = [
              {id:'prompt', role:'user', content:'Review this report', attachments:[{index:0, mediaType:'application/pdf', originalName:'report.pdf'}]},
              ...(interrupted.continuation ? [{id:'response', role:'user', continuesTurn:true, content:interrupted.continuation}] : []),
              {id:'stored', role:'assistant', content:interrupted.text},
            ];
            value = {messages:rows.map((row, sortOrder) => ({...row, sortOrder, totalChars:[...row.content].length})), beforeOrder:null};
            break;
          }
          if (params.conversationId === 'past' || (params.conversationId === searchableChat.id && params.beforeOrder === 6)) {
            const older = params.beforeOrder === 6;
            value = { messages: [{ id: older ? 'early' : 'latest', role:'assistant', intermediate:older,
              content: older ? 'The handover finding' : 'Recent update', sortOrder: older ? 5 : 100 }], beforeOrder:null };
            break;
          }
          if (historyEnabled && params.beforeOrder != null) {
            await new Promise<void>((resolve) => historyReplies.push(resolve));
            value = {
              messages: [
                {
                  id: `older-${params.beforeOrder}`,
                  role: "assistant",
                  content: `Earlier ${params.beforeOrder}`,
                  totalChars: 10,
                  sortOrder: params.beforeOrder - 1,
                },
              ],
              beforeOrder: params.beforeOrder - 5,
            };
            break;
          }
          value = {
            messages: [
              {
                id: params.conversationId === "chat-2" ? "m2" : "m1",
                role: "assistant",
                content: historyEnabled
                  ? params.conversationId === "chat-2"
                    ? "Second conversation"
                    : "First chunk"
                  : "The agent is ready on your computer.",
                totalChars: historyEnabled
                  ? params.conversationId === "chat-2"
                    ? 19
                    : 18
                  : 36,
                sortOrder: 0,
              },
            ].concat(finalAnswer == null ? [] : [{ id: 'final-message', role: 'assistant', content: [...finalAnswer].slice(0, 8000).join(''),
              totalChars: [...finalAnswer].length, sortOrder: 1 }]),
            beforeOrder:
              historyEnabled && params.conversationId === "chat-1" ? 10 : null,
          };
          break;
        case "chat.message":
          if (params.conversationId === 'chat-1' && params.messageId === 'final-message' && finalAnswer !== null) {
            actions.push({ method, params });
            const chars = [...finalAnswer];
            value = { content: chars.slice(params.offset, params.offset + 8000).join(''), totalChars: chars.length };
            break;
          }
          await new Promise<void>((resolve) => textReplies.push(resolve));
          value = { content: " + tail", totalChars: 18 };
          break;
        case "chat.create":
          value = conversations[0];
          break;
        case "chat.resume":
          resumeCalls++;
          if (params.conversationId === 'past') {
            value = { run: { id: 'past-run', status: 'completed', finalMessageId: 'latest' },
              events: [], hasMore: false, durableHighWater: 0, nextSequence: null };
            break;
          }
          value = {
            run: runEvents.length
              ? { id: currentRunId, status: runStatus, userMessageId: interrupted ? 'prompt' : undefined, retryable: true, retryRevision:`${currentRunId}:8:${runStatus}::`,
                  errorMessage: runStatus === 'cancelled' ? 'Request cancelled by user.' : null, finalMessageId: finalAnswer == null ? null : 'final-message' }
              : null,
            events: runEvents.filter(
              (event) =>
                event.eventSeq >
                (params.runId === currentRunId ? params.afterSequence || 0 : 0),
            ),
            hasMore: false,
            durableHighWater: eventSequence,
            nextSequence: runEvents.at(-1)?.eventSeq ?? null,
          };
          if (holdResume) {
            holdResume = false;
            await new Promise<void>(resolve => { releaseResume = resolve; });
          }
          break;
        case "chat.canContinue":
          value = params.runId === currentRunId && runStatus === 'paused';
          break;
        case "chat.retry":
          actions.push({ method, params });
          if (currentRunId === 'replacement') { value = {runId: currentRunId}; break; }
          if (holdLaunch) await new Promise<void>((resolve) => launchReplies.push(resolve));
          currentRunId = 'replacement';
          runEvents.length = 0; eventSequence = 0; runStatus = 'running';
          interrupted = {text: 'Fresh answer'};
          emit('status', {}, false);
          if (uncertainStart) {
            uncertainStart = false;
            await route.abort('connectionreset');
            return;
          }
          value = {runId: currentRunId};
          break;
        case "chat.start":
          actions.push({ method, params });
          launches.push(params.idempotencyKey);
          if (holdLaunch)
            await new Promise<void>((resolve) => launchReplies.push(resolve));
          if (uncertainStart) {
            uncertainStart = false;
            lan = false;
            socket?.close({ code: 1001 });
            await route.abort("connectionreset");
            return;
          }
          value = { runId: "run-1" };
          break;
        case "approvals.list":
          value = approvalItems;
          break;
        case "interactions.list":
          value = interactionItems;
          break;
        case "approvals.respond":
          actions.push({ method, params });
          approvalItems = [];
          break;
        case "interactions.respond":
          actions.push({ method, params });
          interactionItems = [];
          break;
        case "chat.stop":
        case "chat.steer":
          actions.push({ method, params });
          break;
        case "live.duplexPreference":
          actions.push({ method, params });
          value = duplexPreference;
          break;
        case "live.connections":
          value = voiceAccountsAvailable ? [
            {
              id: "qwen",
              name: "Qwen",
              model: "qwen-vl",
              isDefault: duplexPreference?.connectionId !== 'removed-connection',
              nativeProtocols: ["qwenRealtime"],
              voiceConversation: true,
              vision: "supported",
            },
            ...(manifest.capabilities.includes('chat-duplex-default-v1') ? [{
              id: desktopVoice.connectionId,
              name: 'Computer voice account',
              model: 'text-model',
              isDefault: duplexPreference?.connectionId === 'removed-connection',
              nativeProtocols: [desktopVoice.protocol],
              duplexModels: { [desktopVoice.protocol]: [desktopVoice.model] },
              ...(desktopVoice.voice && { duplexVoices: { [desktopVoice.protocol]: { [desktopVoice.model]: { presets: [desktopVoice.voice], custom: false } } } }),
              ...(sessionRoute && { toolModels: desktopVoice.protocol === 'qwenAudioLive' ? [sessionRoute.model] : [], audioOnlyModels: [sessionRoute.model] }),
              ...(sessionRoute?.handler && { sessionDelegationModels: [sessionRoute.model], sessionDelegationHandler: sessionRoute.handler }),
              voiceConversation: true,
              vision: 'supported',
            }] : []),
          ] : [];
          break;
        case "live.list":
          value = stopped
            ? [{ id: live.id, startedAt: live.startedAt, model: live.model }]
            : [];
          break;
        case "live.start":
          actions.push({ method, params });
          starts++;
          live.phase = 'listening';
          value = live;
          break;
        case "live.snapshot":
          value = live;
          break;
        case "live.truncatePlayback":
        case "live.resolveDelegation":
          actions.push({ method, params });
          value = null;
          break;
        case "live.frame":
          frames++;
          live.metrics.framesSubmitted = frames;
          live.entries = [
            {
              id: "observation",
              role: "assistant",
              text: "The prototype is visible. Review is scheduled for Friday.",
              atMs: 1000,
              complete: true,
            },
          ];
          socket?.send(
            JSON.stringify({
              event: "live:event",
              payload: {
                type: "entry",
                entry: live.entries[0],
                sessionId: live.id,
                sequence: ++live.sequence,
              },
            }),
          );
          break;
        case "live.stop":
          stopped++;
          live.phase = "stopped";
          value = live;
          break;
        case "live.summarize":
          actions.push({ method, params });
          value = {
            snapshot: live,
            summary:
              "Review the prototype on Friday; owner is still unconfirmed.",
          };
          break;
        case "live.load":
          value = { snapshot: live, summary: null };
          break;
      }
      result = { id, result: value };
    }
    await route.fulfill({ headers, body: JSON.stringify(result) });
  });
  await page.routeWebSocket("**/api/events", (ws) => {
    sockets++;
    socket = ws;
    ws.onMessage((message) => {
      if (message === "ping") {
        ws.send(JSON.stringify({ event: "connection:heartbeat", payload: {} }));
        return;
      }
      const input = JSON.parse(String(message));
      if (input.token) {
        if (nextReadyRoutes) {
          manifest.endpoints = nextReadyRoutes;
          nextReadyRoutes = undefined;
        }
        ws.send(
          JSON.stringify({
            event: "connection:ready",
            payload: { device: { id: "phone-1" }, manifest },
          }),
        );
      } else if (input.method === "live.audio" || input.method === 'voice.audio') {
        audio++;
        const bytes = Buffer.from(input.params.data, "base64").length;
        // Dictation flushes a final partial PCM packet before voice.finish.
        expect(bytes).toBeGreaterThan(input.method === 'voice.audio' ? 0 : 1000);
        expect(bytes % 2).toBe(0);
        setTimeout(() => ws.send(
          JSON.stringify({
            event: "connection:ack",
            payload: { id: input.id },
          }),
        ), audioAckDelayMs);
      }
    });
  });
  const emit = (kind: string, payload: unknown, deliver = true) => {
    const event = {
      version: 2,
      runId: currentRunId,
      eventSeq: ++eventSequence,
      kind,
      label: kind === "approvalRequested" ? "Review this action" : "Working",
      visibility: "user",
      payload,
    };
    runEvents.push(event);
    if (deliver)
      socket?.send(
        JSON.stringify({
          event: "agent://run-event",
          payload: { conversationId: "chat-1", runEvent: event },
        }),
      );
  };
  return {
    enableFleet: (workspace: boolean, showIdleWorktree = false) => {
      manifest.capabilities.push('chat-fleet-v1', 'chat-fleet-worktrees-v1', 'portable-workspace-v1');
      workspaceGranted = workspace;
      idleWorktree = showIdleWorktree;
      if (idleWorktree) conversations.push({id:'chat-2',title:'Idle design chat',model:'qwen-vl'});
    },
    enableDuplex: (defaults: 'saved' | 'removed' | 'unset' | 'legacy' = 'saved') => {
      manifest.capabilities.push('chat-duplex-v1', 'chat-steering-v1');
      if (defaults !== 'legacy') manifest.capabilities.push('chat-duplex-default-v1');
      if (defaults === 'unset') duplexPreference = null;
      else duplexPreference = defaults === 'removed' ? { ...desktopVoice, connectionId: 'removed-connection' } : desktopVoice;
    },
    setVoiceAccountsAvailable: (available: boolean) => { voiceAccountsAvailable = available; },
    scopeModelOptions: () => { modelScopedOptions = true; },
    selectSessionDelegationModel: (model: string, handler?: 'host' | 'client', protocol = 'openAiRealtime', voice?: string) => {
      desktopVoice.voice = voice;
      desktopVoice.protocol = protocol;
      desktopVoice.model = model;
      sessionRoute = {model, handler};
    },
    restoreDuplexDefault: (notify = false) => {
      duplexPreference = desktopVoice;
      if (notify) socket?.send(JSON.stringify({ event: 'live:duplex-preference-changed', payload: {} }));
    },
    enableScreen: () => { manifest.capabilities.push('screen-view-v2'); },
    enableRunStop: () => { manifest.capabilities.push('chat-stop-run-v1', 'chat-continue-v1', 'chat-retry-v1'); },
    holdResume: () => { holdResume = true; },
    resumePending: () => Boolean(releaseResume),
    releaseResume: () => releaseResume?.(),
    enableSavedRetry: () => { manifest.capabilities.push('interaction-retry-v1'); },
    liveEvent: (event: Record<string, unknown>) => {
      socket?.send(JSON.stringify({event:'live:event',payload:{...event,sessionId:live.id,sequence:++live.sequence}}));
    },
    shareScreen: (session: string | null) => { screenSession = session; socket?.send(JSON.stringify({event:'screen:share',payload:{active:Boolean(session),sessionId:session}})); },
    pendingConnections: () => connectionReplies.length,
    releaseConnections: () => { deferConnections = false; connectionReplies.splice(0).forEach(resolve => resolve()); },
    backupRoute: () => { manifest.endpoints.push({url:'https://nexa-backup.test',kind:'tunnel'}); },
    routes: (endpoints: typeof manifest.endpoints) => {
      manifest.endpoints = endpoints;
      socket?.send(JSON.stringify({event:'connection:manifest', payload:manifest}));
    },
    rotateDuringHandshake: (endpoints: typeof manifest.endpoints) => { nextReadyRoutes = endpoints; },
    enableTickets: () => { manifest.capabilities.push('socket-ticket-v1'); return ticketOrigins; },
    audioDelay: (delay: number) => { audioAckDelayMs = delay; },
    skipEphemeral: () => { eventSequence++; },
    finishRun: (text: string | null, deliver = false) => {
      finalAnswer = text; runStatus = 'completed'; emit('done', { status: 'completed' }, deliver);
    },
    interruptRun: (status: 'cancelled' | 'paused', text: string, continuation?: string) => {
      interrupted = {text, continuation};
      runStatus = status;
      if (status === 'cancelled') emit('error', { status, message:'Request cancelled by user.' });
    },
    leaveLan: () => { lan = false; socket?.close({code:1001}); },
    connectedUrl: () => socket?.url(),
    dictation: (text: string) => {
      voiceText = text;
      socket?.send(JSON.stringify({event:'voice:event',payload:{sessionId:voiceId,sequence:++voiceSequence,kind:'interim',text}}));
    },
    preferences: (value: any) => { preferences = value; },
    enableSearch: (chat = searchableChat) => { searchableChat = chat; manifest.capabilities.push('chat-search-v1'); },
    counts: () => ({
      pairCount,
      audio,
      frames,
      starts,
      stopped,
      sockets,
      launches,
      actions,
      resumeCalls,
    }),
    emit,
    history: () => {
      historyEnabled = true;
      conversations.push({ id: "chat-2", title: "Second chat", model: "qwen-vl" });
    },
    pendingPages: () => ({
      history: historyReplies.length,
      text: textReplies.length,
      launches: launchReplies.length,
    }),
    releaseHistory: () => historyReplies.shift()?.(),
    releaseText: () => textReplies.shift()?.(),
    holdLaunch: () => {
      holdLaunch = true;
    },
    releaseLaunch: () => launchReplies.shift()?.(),
    nextRun: () => {
      currentRunId = "run-2";
      runEvents.length = 0;
      eventSequence = 0; runStatus = 'running'; finalAnswer = null; interrupted = null;
    },
    reviewClick: () => {
      approvalItems=[{runId:"run-1",request:{
        id:"review-1",toolName:"desktop_review",targetKind:"desktop_after_review",targetValue:"private-id",
        argumentsPreview: JSON.stringify({stage:"after",action:"click",reason:"follow",frame:18}),
        reason:"internal-review",choices:["Continue","Take over"],
      }}];
    },
    requests: (questionType = "single_choice", choices?: string[], status?: 'submitted' | 'acknowledged') => {
      if (status) runStatus = 'awaiting_user_input';
      approvalItems = [
        {
          runId: "run-1",
          request: {
            id: "approval-1",
            toolName: "write_file",
            reason: "Update the reviewed document",
            targetValue: "report.md",
            argumentsPreview: '{"path":"report.md"}',
            choices,
          },
        },
      ];
      interactionItems = [
        {
          interactionId: "question-1",
          status,
          title: "Choose the release day",
          resumeToken: "resume-1",
          questions: [
            {
              id: "day",
              question: "When should this ship?",
              type: questionType,
              options: [{ label: "Friday" }, { label: "Monday" }],
            },
          ],
        },
      ];
    },
    uncertain: () => {
      uncertainStart = true;
    },
    disconnect: () => {
      lan = false;
      away = false;
      socket?.close({ code: 1001 });
    },
    restoreAway: () => {
      away = true;
    },
    restoreLan: () => {
      lan = true;
    },
    revoke: () => socket?.close({ code: 1008 }),
  };
}
for (const sharing of [true, false]) {
  test('paired Fleet uses the current device workspace grant ' + sharing, async ({page}) => {
    const app = await fixture(page);
    app.enableFleet(sharing);
    await page.goto('/phone.html#pair=123456&server=desktop-1');
    await selectControl(page.getByLabel('Conversation', {exact:true}), 'chat-1');
    await page.getByTestId('mobile-fleet-pill').click();
    const sheet = page.getByRole('dialog', {name:'Live Fleet'});
    if (sharing) {
      await expect(sheet).toContainText('Reviewed draft');
      await sheet.getByRole('button', {name:'Changes'}).click();
      await expect(sheet).toContainText('+Reviewed copy');
      await expect(sheet.getByRole('button', {name:'Apply', exact:true})).toHaveCount(0);
      await expect(sheet).toContainText('owning desktop');
    } else {
      await expect(sheet).toContainText('Prepare board brief');
      await expect(sheet).toContainText('Atlas');
      expect(app.counts().actions.filter(item => item.method === 'workspace.exchange')).toHaveLength(0);
    }
    await page.keyboard.press('Escape');
    await expect(sheet).toHaveCount(0);
  });
}

test('paired Fleet opens the owner of an idle bound worktree', async ({page}) => {
  const app = await fixture(page);
  app.enableFleet(true, true);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  const chats = page.getByLabel('Conversation', {exact:true});
  await selectControl(chats, 'chat-1');
  await expect(page.getByRole('dialog', {name:'Live Fleet'})).toHaveCount(0);
  await page.getByTestId('mobile-fleet-pill').click();
  await page.getByRole('dialog', {name:'Live Fleet'}).getByRole('button', {name:'Idle design chat'}).click();
  await expect(chats).toHaveValue('chat-2');
});

test('phone screen navigation preserves the unsent message and files', async ({page}) => {
  const app = await fixture(page);
  app.enableScreen();
  await page.clock.install();
  await page.setViewportSize({width: 320, height: 720});
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation', {exact:true}), 'chat-1');
  const tabs = page.getByRole('navigation', {name:'Phone navigation'});
  const draft = page.getByLabel('Message', {exact:true});
  await draft.fill('Notes');
  await page.getByLabel('Attach files', {exact:true}).setInputFiles({name:'notes.txt', mimeType:'text/plain', buffer:Buffer.from('Draft')});
  await expect(page.getByText('notes.txt', {exact:true})).toBeVisible();
  app.emit('outputDelta', {blockId:'answer',channel:'answer',offset:0,delta:'Review in progress'});
  await expect(page.getByRole('button', {name:'Stop',exact:true})).toBeVisible();
  await expect(page.locator('.remote-transcript[aria-busy]')).toHaveAttribute('aria-busy', 'false');
  await tabs.getByRole('button', {name:'Device screen'}).click();
  await expect(page.getByTestId('device-screen')).toBeVisible();
  await expect(page.getByTestId('remote-chat')).toBeHidden();
  expect(await tabs.evaluate(node => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(1);
  const before = app.counts().resumeCalls;
  // Leave time paused so returning must reconcile the missed completion without a heartbeat.
  await page.clock.pauseAt(await page.evaluate(() => Date.now() + 6_000));
  app.requests();
  app.emit('approvalRequested', {});
  await expect(page.getByText('Update the reviewed document')).toHaveCount(1);
  expect(app.counts().resumeCalls).toBe(before);
  app.finishRun('Report finished while viewing the screen');
  await tabs.getByRole('button', {name:'Chat', exact:true}).click();
  await expect(page.getByText('Report finished while viewing the screen')).toBeVisible();
  await page.clock.resume();
  await expect(page.getByText('Update the reviewed document')).toHaveCount(0);
  await expectDraft(draft, 'Notes');
  await expect(page.getByText('notes.txt', {exact:true})).toBeVisible();
  await page.getByRole('button', {name:'Send',exact:true}).click();
  await expect.poll(() => app.counts().actions.find(item => item.method === 'chat.start')?.params.attachments)
    .toMatchObject([{originalName:'notes.txt',base64Data:Buffer.from('Draft').toString('base64')}]);
});

test('paired screen follows grant changes and drops control across reconnection', async ({page}) => {
  const app = await fixture(page);
  app.enableScreen();
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await page.getByRole('button',{name:'Device screen'}).click();
  const viewer = page.getByTestId('device-screen');
  await expect(viewer.getByRole('img')).toHaveCount(0);
  app.shareScreen('Window A');
  await expect(viewer.getByRole('heading')).toHaveText('Window A');
  await viewer.getByRole('checkbox').check();
  app.shareScreen(null);
  await expect(viewer.getByRole('img')).toHaveCount(0);
  app.shareScreen('Window B');
  await expect(viewer.getByRole('heading')).toHaveText('Window B');
  await expect(viewer.getByRole('checkbox')).not.toBeChecked();
  await viewer.getByRole('checkbox').check();
  app.disconnect();
  await expect(viewer).toHaveCount(0);
  app.restoreAway();
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await expect(viewer.getByRole('heading')).toHaveText('Window B');
  await expect(viewer.getByRole('checkbox')).not.toBeChecked();
  await viewer.getByRole('button',{name:'Stop sharing'}).click();
  expect(app.counts().actions.filter(action => action.method.startsWith('screen.'))).toEqual([{method:'screen.release',params:{sessionId:'Window B'}}]);
});

test("QR pairs once and retries an uncertain chat launch with the same ID after leaving LAN", async ({
  page,
}) => {
  const app = await fixture(page);
  await page.goto("/phone.html#pair=123456&server=desktop-1");
  await expect(
    page.getByRole("button", { name: "Local network", exact: true }),
  ).toBeVisible();
  expect(page.url()).not.toContain("#");
  expect(app.counts().pairCount).toBe(1);
  await selectControl(page.getByLabel("Conversation", { exact: true }), "chat-1");
  await page
    .getByLabel("Message", { exact: true })
    .fill("Summarize the open work.");
  app.uncertain();
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "Public connection", exact: true }),
  ).toBeVisible();
  await expectDraft(page.getByLabel("Message", { exact: true }), "");
  expect(app.counts().launches).toHaveLength(2);
  expect(new Set(app.counts().launches).size).toBe(1);
  await page.screenshot({
    path: ".artifacts/remote-phone-chat.png",
    fullPage: true,
  });
  await page.reload();
  await expect(page.getByTestId("remote-chat")).toBeVisible();
  expect(app.counts().pairCount).toBe(1);
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= window.innerWidth,
    ),
  ).toBe(true);
});

test('phone restores generation TPS after the resumed run precedes its connection catalog', async ({ page }) => {
  const app = await fixture(page, 0, 0, true);
  await page.addInitScript(() => localStorage.setItem('nexa.remote.chat.desktop-1', 'chat-1'));
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await expect.poll(() => app.pendingConnections()).toBeGreaterThan(0);
  app.emit('outputDelta', { blockId: 'early', channel: 'answer', offset: 0, delta: 'Resumed before catalog' });
  await expect(page.getByText('Resumed before catalog', { exact:true })).toBeVisible();
  app.emit('usageUpdated', { contextBreakdown: { generation: { outputTokens: 140, requestDurationMs: 2000 } } });
  app.finishRun('Finished before catalog', true);
  await expect(page.getByTestId('remote-run-status')).toContainText('Completed');
  app.releaseConnections();
  await expect(page.getByLabel('Model connection', { exact:true })).toBeVisible();
  await expect(page.getByTestId('chat-generation-tps-summary')).toHaveText('70.0 tok/s');
});

test('phone retains generation TPS through missing timing, idle and a new run', async ({ page }) => {
  const app = await fixture(page);
  await page.clock.install();
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation', { exact: true }), 'chat-1');
  const speed = page.getByTestId('chat-generation-tps-summary');
  app.emit('usageUpdated', { contextBreakdown: { generation: { outputTokens: 140, requestDurationMs: 2000 } } });
  await expect(speed).toContainText('70.0 tok/s');
  app.emit('usageUpdated', { usageTotal: { completionTokens: 140 } });
  await expect(speed).toContainText('70.0 tok/s');
  // A completed native command may legitimately have no final message.
  app.finishRun(null, true);
  await expect(page.getByTestId('remote-run-status')).toContainText('Completed');
  await expect(speed).toContainText('70.0 tok/s');
  await expect(page.locator('.remote-transcript[aria-busy]')).toHaveAttribute('aria-busy', 'false');
  const settledCalls = app.counts().resumeCalls;
  await page.clock.fastForward(9_000);
  await page.clock.runFor(150);
  expect(app.counts().resumeCalls).toBe(settledCalls);
  app.nextRun();
  app.emit('usageUpdated', { usageTotal: { completionTokens: 0 } });
  await expect(page.getByTestId('remote-run-status')).not.toContainText('Completed');
  await expect(speed).toContainText('70.0 tok/s');
  app.emit('usageUpdated', { contextBreakdown: { generation: { outputTokens: 240, requestDurationMs: 2000, externalTurn: true } } });
  await expect(speed).toContainText('120.0 tok/s');
  await expect(speed).toHaveAttribute('title', /Agent turn throughput/);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await selectControl(page.getByLabel('Model connection', { exact:true }), 'qwen-plus');
  await expect(speed).toHaveCount(0);
  app.emit('usageUpdated', { contextBreakdown: { generation: { outputTokens: 300, requestDurationMs: 2000 } } });
  app.finishRun('Old model completed', true);
  await expect(page.getByTestId('remote-run-status')).toContainText('Completed');
  await expect(speed).toHaveCount(0);
});

test("phone resumes the latest desktop run after missing its launch while offline", async ({
  page,
}) => {
  const app = await fixture(page);
  await page.goto("/phone.html#pair=123456&server=desktop-1");
  await selectControl(page.getByLabel("Conversation", { exact: true }), "chat-1");
  app.emit("outputDelta", {
    blockId: "a",
    channel: "answer",
    offset: 0,
    delta: "Old run answer",
  });
  await expect(page.getByText("Old run answer", { exact: true })).toBeVisible();
  app.disconnect();
  app.nextRun();
  app.emit(
    "outputDelta",
    { blockId: "b", channel: "answer", offset: 0, delta: "New desktop run" },
    false,
  );
  app.restoreAway();
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  await expect(
    page.getByText("New desktop run", { exact: true }),
  ).toBeVisible();
  await expect(page.getByText("Old run answer", { exact: true })).toHaveCount(
    0,
  );
});
test('automatic route selection reaches a fast backup without waiting for a stalled public route', async ({ page }) => {
  const app = await fixture(page, 6000);
  app.backupRoute();
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await expect(page.getByRole('button',{name:'Local network',exact:true})).toBeVisible();
  app.leaveLan();
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await expect.poll(() => app.connectedUrl(), {timeout:3000}).toBe('wss://nexa-backup.test/api/events');
  await expect(page.getByRole('button',{name:'Public connection',exact:true})).toBeVisible();
});

test('a paired phone refreshes its document policy once when the public route rotates', async ({ page, baseURL }) => {
  const app = await fixture(page);
  const home = new URL(baseURL!).origin;
  const tickets = app.enableTickets();
  const original = 'https://nexa-away.test';
  const initialLan = 'https://nexa-lan.test';
  const replacement = 'https://nexa-backup.test';
  const routes = (url: string) => [{url, kind:'tunnel'}, {url:home, kind:'ssh'}];
  const policy = (url: string) => `connect-src 'self' ${url} ${url.replace(/^http/, 'ws')} ${home.replace(/^http/, 'ws')}`;
  let routeOrigin = original;
  let staleDocument: string | null = null;
  let documents = 0;
  let currentHostAvailable = true;
  let healthIdentity = 'desktop-1';
  let checks = 0;
  const violations: string[] = [];
  await page.exposeFunction('recordRoutePolicyViolation', (uri: string) => violations.push(uri));
  await page.addInitScript(() => document.addEventListener('securitypolicyviolation', event => {
    if (event.effectiveDirective === 'connect-src') void (window as any).recordRoutePolicyViolation(event.blockedURI);
  }));
  await page.route('**/phone.html', async route => {
    documents++;
    const response = await route.fetch();
    const documentPolicy = policy(staleDocument ?? routeOrigin) + (documents === 1 ? ` ${initialLan} ${initialLan.replace(/^http/, 'ws')}` : '');
    await route.fulfill({response, headers: {...response.headers(), 'content-security-policy':documentPolicy}});
  });
  await page.route(`${home}/api/health`, route => {
    checks++;
    return currentHostAvailable
      ? route.fulfill({json:{serverId:healthIdentity}, headers:{'content-security-policy':policy(routeOrigin)}})
      : route.abort('internetdisconnected');
  });
  app.routes([{url:initialLan, kind:'lan'}]);
  app.rotateDuringHandshake(routes(original));
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await expect.poll(() => app.connectedUrl()).toBe(`${original.replace(/^http/, 'ws')}/api/events`);
  expect(tickets).toContain(initialLan);
  currentHostAvailable = false;
  routeOrigin = replacement;
  app.routes(routes(replacement));
  await expect.poll(() => violations.some(uri => uri.startsWith(replacement))).toBe(true);
  await expect(page.getByText(/scan the current QR code/i)).toBeVisible();
  expect(documents).toBe(1);
  currentHostAvailable = true;
  healthIdentity = 'different-desktop';
  const before = checks;
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await expect.poll(() => checks).toBeGreaterThan(before);
  expect(documents).toBe(1);
  healthIdentity = 'desktop-1';
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await expect.poll(() => app.connectedUrl()).toBe(`${replacement.replace(/^http/, 'ws')}/api/events`);
  expect(documents).toBe(2);
  expect(app.counts().pairCount).toBe(1);
  expect(tickets).toContain(replacement);
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem('nexa.remote.paired')!).device.id)).toBe('phone-1');
  await page.evaluate(url => fetch(url + '/api/health').catch(() => {}), original);
  await expect.poll(() => violations.some(uri => uri.startsWith(original))).toBe(true);
  const foreign = 'https://unregistered.test';
  await page.evaluate(url => fetch(url + '/api/health').catch(() => {}), foreign);
  await expect.poll(() => violations.some(uri => uri.startsWith(foreign))).toBe(true);

  // A stale HTML cache can keep serving its old policy after the health response updates.
  // Allow one navigation for this new manifest and keep the page usable for recovery.
  staleDocument = replacement;
  routeOrigin = 'https://nexa-next.test';
  app.routes(routes(routeOrigin));
  await expect.poll(() => documents).toBe(3);
  await expect.poll(() => violations.filter(uri => uri.startsWith(routeOrigin)).length).toBeGreaterThan(1);
  const attempts = violations.length;
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await expect.poll(() => violations.length).toBeGreaterThan(attempts);
  expect(documents).toBe(3);
  expect(app.counts().pairCount).toBe(1);
});

test('phone catches a missed completion without sending another message', async ({ page }) => {
  const app = await fixture(page);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation', { exact: true }), 'chat-1');
  app.emit('outputDelta', { blockId: 'a', channel: 'answer', offset: 0, delta: 'Working on the report' });
  await expect(page.getByRole('button', { name: 'Stop', exact: true })).toBeVisible();
  app.finishRun('The completed desktop report.');
  await expect(page.getByText('The completed desktop report.', { exact: true })).toBeVisible({ timeout: 9000 });
  await expect(page.getByRole('button', { name: 'Stop', exact: true })).toHaveCount(0);
  await expect(page.getByText('Working on the report', { exact: true })).not.toBeVisible();
  expect(app.counts().launches).toHaveLength(0);
});

test('phone presents user cancellation as stopped across live updates and reload', async ({ page }) => {
  const app = await fixture(page);
  app.enableRunStop();
  await page.clock.install();
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation', { exact: true }), 'chat-1');
  app.emit('outputDelta', {blockId:'answer',channel:'answer',offset:0,delta:'Partial work'});
  await expect(page.getByText('Partial work',{exact:true})).toBeVisible();
  app.holdResume();
  await page.getByRole('button',{name:'Stop',exact:true}).click();
  await expect.poll(() => app.counts().actions.find(action => action.method === 'chat.stop')?.params)
    .toEqual({conversationId:'chat-1',runId:'run-1'});
  await expect.poll(app.resumePending).toBe(true);
  app.interruptRun('cancelled', 'Partial work');
  await expect(page.getByText('Stopped',{exact:true})).toBeVisible();
  app.releaseResume();
  await expect(page.locator('[data-message-id="stored"]')).toContainText('Partial work');
  await expect(page.getByText('Partial work',{exact:true})).toHaveCount(1);
  await expect(page.getByText('Request cancelled by user.',{exact:true})).toHaveCount(0);
  await page.reload();
  await expect(page.getByText('Stopped',{exact:true})).toBeVisible();
  await expect(page.getByText('Request cancelled by user.',{exact:true})).toHaveCount(0);
  await page.clock.runFor(120);
  await expect(page.getByText('Partial work',{exact:true})).toHaveCount(1);

  // A restart can retain a complete reply but only the first stream fragment.
  app.nextRun();
  app.emit('outputDelta', {blockId:'reply',channel:'answer',offset:0,delta:'Saved an'}, false);
  app.interruptRun('paused', 'Saved answer received once.', 'Which scope?\nRepo');
  await page.reload();
  await expect(page.getByText('Paused',{exact:true})).toBeVisible();
  await expect(page.getByText('Saved answer received once.',{exact:true})).toBeVisible();
  await page.clock.runFor(120);
  await expect(page.getByText('Saved an',{exact:true})).toHaveCount(0);
  app.emit('outputSnapshot', {blockId:'reply',channel:'answer',text:'Different progress'});
  await expect(page.getByText('Different progress',{exact:true})).toBeVisible();
  const resume = page.getByRole('button', {name:'Resume task'});
  await expect(resume).toBeEnabled();
  await selectControl(page.getByLabel('Execution mode', {exact:true}), 'plan');
  app.holdLaunch();
  app.uncertain();
  await page.getByTestId('remote-run-status').getByRole('button', {name:'Retry'}).click();
  await expect.poll(() => app.counts().actions.filter(action => action.method === 'chat.retry'))
    .toEqual([{method:'chat.retry', params:{conversationId:'chat-1', runId:'run-2',retryRevision:'run-2:8:paused::',planOnly:true}}]);
  await expect(resume).toBeDisabled();
  await expect(page.getByText('Saved answer received once.',{exact:true})).toBeVisible();
  app.releaseLaunch();
  await expect.poll(() => app.counts().actions.filter(action => action.method === 'chat.retry').map(action => action.params))
    .toEqual(Array(2).fill({conversationId:'chat-1', runId:'run-2',retryRevision:'run-2:8:paused::',planOnly:true}));
  await expect(page.getByText('Fresh answer',{exact:true})).toBeVisible();
  await expect(page.getByText('Review this report',{exact:true})).toHaveCount(1);
  await expect(page.getByText('report.pdf',{exact:true})).toHaveCount(1);
  await expect(page.getByText('Saved answer received once.',{exact:true})).toHaveCount(0);
  await expect(page.getByText('Different progress',{exact:true})).toHaveCount(0);
  expect(app.counts().launches).toHaveLength(0);
});

test('phone replays durable events across missing ephemeral sequence numbers', async ({ page }) => {
  const app = await fixture(page);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation', { exact: true }), 'chat-1');
  app.emit('outputDelta', { blockId: 'a', channel: 'answer', offset: 0, delta: 'Hello' });
  await expect(page.getByText('Hello', { exact: true })).toBeVisible();
  app.skipEphemeral();
  app.emit('outputDelta', { blockId: 'a', channel: 'answer', offset: 5, delta: ' recovered' });
  await expect(page.getByText('Hello recovered', { exact: true })).toBeVisible();
  expect(app.counts().resumeCalls).toBeLessThan(8);
});

test('phone applies repeated compacted replay overlaps without losing UTF-8 suffixes', async ({ page }) => {
  const app = await fixture(page);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation', { exact: true }), 'chat-1');
  app.emit('outputDelta', { blockId: 'a', channel: 'answer', offset: 0, delta: '你' });
  app.emit('outputDelta', { blockId: 'a', channel: 'answer', offset: 0, delta: '你🙂' });
  await expect(page.getByText('你🙂', { exact: true })).toBeVisible();
  app.emit('outputDelta', { blockId: 'a', channel: 'answer', offset: 7, delta: '好' });
  app.emit('outputDelta', { blockId: 'a', channel: 'answer', offset: 7, delta: '好！' });
  app.emit('outputDelta', { blockId: 'a', channel: 'answer', offset: 13, delta: '完成' });
  await expect(page.getByText('你🙂好！完成', { exact: true })).toBeVisible();
});

test('phone dictation pauses and recovers the same session after a stalled audio route', async ({ page, context }) => {
  await context.grantPermissions(['microphone']);
  const app = await fixture(page, 0, 6000);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  const draft = page.getByLabel('Message', { exact: true });
  await page.getByRole('button', { name: 'Voice input', exact: true }).click();
  await expect.poll(() => app.counts().audio).toBeGreaterThan(3);
  app.dictation('保留的文字');
  await expectDraft(draft, '保留的文字');
  await expect.poll(() => app.counts().sockets, { timeout: 8000 }).toBeGreaterThan(1);
  app.audioDelay(0);
  const audio = app.counts().audio;
  await expect.poll(() => app.counts().audio).toBeGreaterThan(audio + 5);
  expect(app.counts().actions.filter(item => item.method === 'voice.start')).toHaveLength(1);
  await expect(page.getByRole('alert')).toHaveCount(0);
  await expectDraft(draft, '保留的文字');
  await page.getByRole('button', { name: 'Finish dictation', exact: true }).click();
});

test('phone dictation edits the composer live and retains manual corrections through finalization', async ({ page, context }) => {
  await context.grantPermissions(['microphone']);
  const app = await fixture(page, 0, 350);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  const draft = page.getByLabel('Message', {exact:true});
  await draft.fill('写下：');
  await draft.hover(); await page.mouse.down();
  await expect.poll(() => app.counts().audio).toBeGreaterThan(3);
  app.dictation('今天天气很好');
  await expectDraft(draft, '写下： 今天天气很好');
  await draft.fill('写下： 明天天气很好');
  app.dictation('今天天气很好啊');
  await expectDraft(draft, '写下： 明天天气很好啊');
  await page.mouse.up();
  await expect.poll(() => app.counts().actions.some(item => item.method === 'voice.finish')).toBe(true);
  await expect(page.getByRole('button', {name:'Voice input',exact:true})).toBeEnabled();
  await expectDraft(draft, '写下： 明天天气很好啊');
  await expect.poll(() => page.evaluate(() => (window as any).__remoteTracks.every((track: MediaStreamTrack) => track.readyState === 'ended'))).toBe(true);
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('phone renders Markdown, code, formulas and diagrams from the desktop run', async ({ page }, testInfo) => {
  const app = await fixture(page);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation',{exact:true}), 'chat-1');
  const content = '# Remote result\n\n| Item | Count |\n|---|---|\n| Done | 3 |\n\n```typescript\nconst answer = 42;\n```\n\n$E = mc^2$\n\n```mermaid\ngraph LR\n A[Phone] --> B[Desktop]\n```';
  app.emit('outputSnapshot', {blockId:'answer',channel:'answer',text:content});
  await expect(page.getByRole('heading',{name:'Remote result'})).toBeVisible();
  await expect(page.getByRole('table')).toHaveCount(1);
  await expect(page.locator('.katex').first()).toBeVisible();
  // Streaming diagrams intentionally defer execution until the model finishes.
  await expect(page.locator('[data-testid="mermaid-surface"]')).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.screenshot({ path:testInfo.outputPath('phone-chat.png'), fullPage:true });
});

test('inline HTML stays runnable when the phone folds a later tool and restores a paged final', async ({ page }) => {
  const app = await fixture(page);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation', {exact:true}), 'chat-1');
  const html = '~~~nexa-html\n<button onclick="this.textContent=\'Clicked\'">Try it</button>\n~~~';
  app.emit('outputSnapshot', {blockId:'preview', channel:'answer', text:html});
  const card = page.getByTestId('html-preview').first();
  await expect(card.getByRole('button', {name:'Run scripts'})).toBeDisabled();
  app.emit('toolStarted', {run:{callId:'check',toolName:'verify_chart',status:'running',progressNote:'Checking the totals'}});
  const group = page.getByTestId('remote-turn-activity');
  await expect(group.locator(':scope > summary')).toContainText('Checking the totals');
  await expect(group).toHaveJSProperty('open', false);
  await card.getByRole('button', {name:'Run scripts'}).click();
  const frame = card.locator('iframe').contentFrame().locator('iframe').contentFrame();
  await frame.getByRole('button', {name:'Try it'}).click();
  await group.locator(':scope > summary').click();
  await group.locator(':scope > summary').click();
  await expect(frame.getByRole('button', {name:'Clicked'})).toBeVisible();

  const final = '~~~nexa-html\n<!-- ' + '🙂'.repeat(8000) + ' -->\n<h1>Finished chart</h1>\n~~~';
  app.emit('outputSnapshot', {blockId:'final', channel:'answer', text:final});
  app.finishRun(final, true);
  const canonical = page.locator('article[data-message-id="final-message"]');
  await expect(canonical.locator('iframe').contentFrame().getByRole('heading', {name:'Finished chart'})).toBeVisible();
  await expect(canonical.getByRole('button', {name:'Read more'})).toHaveCount(0);
});

test('phone keeps replies and tools in order and the composer opaque with a custom theme', async ({ page }, testInfo) => {
  const app = await fixture(page);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation', { exact:true }), 'chat-1');
  const review = page.getByTestId('advisor-review');
  const receipt = {slot:'analyst',model:'long-model-'.repeat(9),provider:'example',tokens:0};
  app.emit('status', {code:'moa_review_started', advisorReview:{reviewId:'review',receipts:[{...receipt,status:'running'}]}});
  await expect(review).toContainText('Running');
  app.emit('status', {code:'moa_review_finished', advisorReview:{reviewId:'review',
    receipts:[{...receipt,status:'completed',summary:'Inspect the totals.'}]}});
  await expect(review).toContainText('Inspect the totals.');
  await expect(review).toHaveCount(1);
  await expect.poll(() => review.evaluate(element => element.getBoundingClientRect().bottom <=
    document.querySelector('[data-testid="remote-composer"]')!.getBoundingClientRect().top)).toBe(true);
  await review.locator('[data-advisor="analyst"] summary').click();
  await expect(review.locator('p[dir="auto"]')).toBeVisible();
  app.emit('outputSnapshot', { blockId:'before', channel:'answer', text:'I will inspect the report.' });
  app.emit('toolCompleted', { run: { callId:'note-1', toolName:'update_scratchpad', status:'completed', content:'Saved handoff notes' } });
  app.emit('toolStarted', { run: { callId:'read-1', toolName:'read_file', status:'running', arguments:'{"path":"report.md"}' } });
  app.emit('toolCompleted', { run: { callId:'read-1', toolName:'read_file', status:'completed', content:'The report contains 3 sections.' } });
  app.emit('toolCompleted', { run: { callId:'plan-1', toolName:'update_plan', status:'completed', content:'Review pending' } });
  app.emit('toolCompleted', { run: { callId:'plan-2', toolName:'update_plan', status:'completed', content:'Review completed' } });
  app.emit('outputSnapshot', { blockId:'after', channel:'answer', text:'## Review result\n\nThe three sections are consistent.\n\n'+ 'Details for the completed review.\n\n'.repeat(12) });
  const timeline = page.getByTestId('remote-run-timeline');
  await timeline.getByTestId('remote-turn-activity').locator(':scope > summary').click();
  await expect(timeline.locator('[data-timeline-kind]')).toHaveCount(4);
  expect(await timeline.locator('[data-timeline-kind]').evaluateAll(items => items.map(item => item.getAttribute('data-timeline-kind')))).toEqual(['answer','tool','tool','answer']);
  await expect(timeline).not.toContainText('update_scratchpad');
  const progress = timeline.locator(':scope > details.remote-tool');
  await expect(progress).toContainText('Review completed');
  await progress.locator('summary').click();
  await expect(progress.getByText('Review completed')).toBeVisible();
  await expect(timeline).not.toContainText('Review pending');
  await page.evaluate(async () => {
    const { applyCustomTheme } = await import('/src/lib/themeProfile.ts');
    applyCustomTheme({ version:2,id:'remote-paper',name:'Remote Paper',baseTheme:'dark',mode:'light',
      colors:{ surface0:'rgba(250, 244, 235, 0.4)',surface1:'#fffaf2',surface2:'#ece0cf',textPrimary:'#2a2118',textSecondary:'#554a3c',textTertiary:'#736453',accent:'#895a36',border:'#c8bba6' },
      effects:{surfaceOpacity:0.35},typography:{},motion:{},brand:{},content:{},components:{},
      background:{kind:'gradient',value:'linear-gradient(30deg, #391c1c, #faf4eb)'},
    });
  });
  const opaque = await page.getByTestId('remote-composer').evaluate(element => {
    const canvas = document.createElement('canvas'); canvas.width = canvas.height = 1;
    const ctx = canvas.getContext('2d')!;
    return [element, element.querySelector('.remote-composer-input')!].map(item => {
      ctx.clearRect(0,0,1,1); ctx.fillStyle = getComputedStyle(item).backgroundColor; ctx.fillRect(0,0,1,1);
      return ctx.getImageData(0,0,1,1).data[3];
    });
  });
  expect(opaque).toEqual([255,255]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.getByLabel('Message', {exact:true}).scrollIntoViewIfNeeded();
  await testInfo.attach('remote-custom-theme-timeline', { body:await page.screenshot({path:testInfo.outputPath('remote-custom-theme-timeline.png')}),contentType:'image/png' });
});

test('phone sends attachments and execution choices with an idempotent retry', async ({ page }) => {
  const app = await fixture(page);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await page.getByLabel('Attach files', {exact:true}).setInputFiles({ name:'brief.txt', mimeType:'text/plain', buffer:Buffer.from('Review the product brief') });
  await expect(page.getByText('brief.txt', {exact:true})).toBeVisible();
  await expect.poll(async () => (await draftFileBytes(page))[0]?.size).toBe(Buffer.byteLength('Review the product brief') + 28);
  await selectControl(page.getByLabel('Execution mode', {exact:true}), 'plan');
  await page.getByLabel('Nexus', {exact:true}).check();
  app.uncertain();
  await page.getByRole('button', {name:'Send',exact:true}).click();
  await expect.poll(() => app.counts().actions.filter(item => item.method === 'chat.start').length).toBe(2);
  const requests = app.counts().actions.filter(item => item.method === 'chat.start').map(item => item.params);
  expect(requests[0]).toEqual(requests[1]);
  expect(requests[0]).toMatchObject({ executionMode:'plan', powerMode:'nexus', attachments:[{originalName:'brief.txt',base64Data:Buffer.from('Review the product brief').toString('base64')}] });
  await expect(page.getByText('brief.txt', {exact:true})).toHaveCount(0);
  await expect.poll(() => draftFileBytes(page)).toHaveLength(0);
});

test('native phone policy permits data media and file reads without allowing remote scripts', async ({ page }) => {
  const wave = Buffer.alloc(44 + 8000, 128);
  wave.write('RIFF', 0); wave.writeUInt32LE(wave.length - 8, 4); wave.write('WAVEfmt ', 8);
  wave.writeUInt32LE(16, 16); wave.writeUInt16LE(1, 20); wave.writeUInt16LE(1, 22);
  wave.writeUInt32LE(8000, 24); wave.writeUInt32LE(8000, 28); wave.writeUInt16LE(1, 32); wave.writeUInt16LE(8, 34);
  wave.write('data', 36); wave.writeUInt32LE(8000, 40);
  await page.setContent('<!doctype html><html><head></head><body></body></html>');
  const result = await page.evaluate(async ({ policy, source }) => {
    const violations: string[] = [];
    document.addEventListener('securitypolicyviolation', event => violations.push(event.effectiveDirective));
    const meta = document.createElement('meta'); meta.httpEquiv = 'Content-Security-Policy'; meta.content = policy; document.head.append(meta);
    const media = document.createElement('audio'); media.controls = true; media.muted = true; document.body.replaceChildren(media);
    const ready = new Promise<boolean>(resolve => {
      const deadline = setTimeout(() => resolve(false), 5000);
      media.onloadedmetadata = () => { clearTimeout(deadline); resolve(true); };
      media.onerror = () => { clearTimeout(deadline); resolve(false); };
    });
    media.src = source;
    const readable = await fetch(source).then(response => response.blob()).then(blob => blob.size === 8044 && blob.type === 'audio/wav').catch(() => false);
    const playable = await ready;
    if (playable) { await media.play(); media.pause(); }
    return { readable, playable, violations };
  }, { policy: nativePhoneCsp, source: `data:audio/wav;base64,${wave.toString('base64')}` });
  expect(result.readable).toBe(true);
  expect(result.playable).toBe(true);
  expect(result.violations).toEqual([]);
  expect(nativePhoneCsp.split(';').find(part => part.trim().startsWith('script-src'))?.trim()).toBe("script-src 'self'");
});

test('phone previews local images and interactive HTML without exposing the paired page', async ({ page }, testInfo) => {
  const app = await fixture(page);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation', {exact:true}), 'chat-1');
  app.emit('outputSnapshot', {blockId:'answer',channel:'answer',text:'![Local result](C:/reports/result.png)\n\n[Open report](C:/reports/result.html)'});
  await expect.poll(() => app.counts().actions.some(item => item.method === 'files.data')).toBe(true);
  await page.getByRole('button', {name:'Open report',exact:true}).click();
  const card = page.getByRole('dialog').getByTestId('html-preview');
  const staticFrame = card.locator('iframe').contentFrame();
  await expect(staticFrame.getByRole('button', {name:'Count 0',exact:true})).toBeVisible();
  await staticFrame.getByRole('button', {name:'Count 0',exact:true}).click();
  await expect(staticFrame.getByRole('button', {name:'Count 0',exact:true})).toBeVisible();
  expect(app.counts().actions.filter(item => item.method === 'preview.html')).toHaveLength(0);
  await expect(card.locator('iframe')).toHaveAttribute('sandbox', '');
  await card.getByRole('button', {name:'Run scripts',exact:true}).click();
  const frame = card.locator('iframe').contentFrame().locator('iframe').contentFrame();
  await expect(frame.getByRole('button', {name:'Count 0',exact:true})).toBeVisible();
  await frame.getByRole('button', {name:'Count 0',exact:true}).click();
  await expect(frame.getByRole('button', {name:'Count 1',exact:true})).toBeVisible();
  await expect(frame.locator('body')).toHaveAttribute('data-isolated','true');
  await expect(card.locator('iframe')).toHaveAttribute('sandbox', 'allow-scripts');
  await expect(page.getByRole('dialog')).toHaveCSS('position','fixed');
  await page.screenshot({ path:testInfo.outputPath('phone-html-preview.png') });
  await page.getByRole('button', {name:'Close',exact:true}).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect.poll(() => app.counts().actions.some(item => item.method === 'preview.release' && item.params.id === 'example')).toBe(true);
});

test('phone follows desktop theme and language with persistent independent overrides', async ({ page }) => {
  const app = await fixture(page);
  app.preferences({ locale:'zh-CN', appearance:{ version:2, initialized:true, revision:1, activeThemeId:'dream', plugins:[] } });
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await expect(page.locator('html')).toHaveClass(/theme-dream/);
  await expect(page.locator('html')).toHaveAttribute('lang', 'zh-CN');
  await page.getByRole('button', { name:'局域网', exact:true }).click();
  await selectControl(page.getByLabel('皮肤', {exact:true}), 'light');
  await selectControl(page.getByLabel('语言', {exact:true}), 'en');
  await expect(page.locator('html')).toHaveClass(/theme-light/);
  await page.reload();
  await expect(page.locator('html')).toHaveClass(/theme-light/);
  await expect(page.locator('html')).toHaveAttribute('lang','en');
});

test('paired phone cancels a pending ACP model request when its route disconnects', async ({page}) => {
  const app = await fixture(page);
  app.scopeModelOptions();
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation', {exact:true}), 'chat-1');
  await page.evaluate(() => {
    const fetch = window.fetch.bind(window);
    window.fetch = (input, init) => {
      if (typeof init?.body === 'string' && init.signal) {
        const { method, params } = JSON.parse(init.body);
        if (method === 'models.list' && params.model === 'gpt-6.3-astra' && params.externalAgent) {
          const signal = init.signal;
          window.fetch = fetch;
          document.body.dataset.modelProbe = 'pending';
          return new Promise<Response>((_, reject) => signal.addEventListener('abort', () => {
            document.body.dataset.modelProbe = 'cancelled';
            reject(signal.reason);
          }, { once:true }));
        }
      }
      return fetch(input, init);
    };
  });
  await selectControl(page.getByLabel('Model connection', {exact:true}), 'gpt-6.3-astra');
  await expect(page.locator('body')).toHaveAttribute('data-model-probe', 'pending');
  app.disconnect();
  await expect(page.locator('body')).toHaveAttribute('data-model-probe', 'cancelled');
});

test("remote Chat and Live choose provider models independently of saved desktop defaults", async ({ page, context }) => {
  await context.grantPermissions(["microphone"]);
  const app = await fixture(page);
  app.history();
  app.scopeModelOptions();
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  const chats = page.getByLabel('Conversation', { exact:true });
  await selectControl(chats, 'chat-1');
  await expect(page.getByTestId('service-tiers')).toHaveCount(0);
  await selectControl(page.getByLabel('Model connection', { exact:true }), 'qwen-plus');
  await page.getByRole('button', {name:/Default Model.*qwen-vl/}).click();
  await expect(page.getByLabel('Model connection', { exact:true })).toContainText('Qwen VL');
  await selectControl(page.getByLabel('Model connection', { exact:true }), 'gpt-6.3-astra');
  await page.getByRole('button', { name: 'Fast', exact: true }).click();
  await page.getByRole('button', { name: 'Intensity slider', exact: true }).click();
  await expect(page.locator('.nexa-intensity')).toHaveAttribute('data-service-tier', 'fast');
  await page.getByRole('button', { name: 'List', exact: true }).click();
  await selectControl(page.getByLabel('Model connection · Reasoning Effort', { exact:true }), 'persistent');
  await expect(page.getByText(/Persistent mode can use more tokens/)).toBeVisible();
  expect(app.counts().actions.some(({method,params}) => method === 'models.list' && params.model === 'gpt-6.3-astra' && params.externalAgent === true)).toBe(true);
  await selectControl(chats, 'chat-2');
  await expect(page.getByLabel('Model connection', { exact:true })).toContainText('Qwen VL');
  await selectControl(chats, 'chat-1');
  await page.reload();
  await expect(page.getByLabel('Model connection', { exact:true })).toContainText('GPT-6.3 Astra');
  await expect(page.getByRole('button', { name: 'Fast', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await page.getByLabel('Message', { exact:true }).fill('Use the newly selected model');
  await page.getByRole('button', { name:'Send', exact:true }).click();
  await expect.poll(() => app.counts().actions.find(item => item.method === 'chat.start')?.params.modelSelection).toEqual({ model:'gpt-6.3-astra', reasoningEnabled:true, reasoningEffort:'persistent', thinkingBudget:null, serviceTier:'fast' });
  await page.getByRole('button', { name:'Live', exact:true }).click();
  await selectControl(page.getByLabel('Observation model', { exact:true }), 'qwen-plus');
  await selectControl(page.getByLabel('Summary model', { exact:true }), 'qwen-vl');
  await page.getByRole('button', { name:'Start Live', exact:true }).click();
  await expect.poll(() => app.counts().actions.find(item => item.method === 'live.start')?.params.request.modelSelection?.model).toBe('qwen-plus');
  await page.getByRole('button', { name:'Stop capture', exact:true }).click();
});

test.describe('paired phone browser composer', () => {
  test.use({hasTouch:true});
  test('tapping the send position starts and ends voice on a narrow screen', async ({page,context}, info) => {
    await context.grantPermissions(['microphone']);
    await page.setViewportSize({width:390,height:740});
    const app = await fixture(page);
    app.enableDuplex();
    const {version, id, name, ...theme} = roseWaterTheme;
    app.preferences({locale:'en',appearance:{version,initialized:true,revision:1,activeThemeId:id,
      plugins:[{manifestVersion:version,kind:'theme-resource',id,name,theme}]}});
    await page.goto('/phone.html#pair=123456&server=desktop-1');
    const slot = page.getByTestId('mobile-composer-primary');
    const draft = page.getByRole('textbox',{name:'Message',exact:true});
    const start = slot.getByRole('button',{name:'Start voice chat',exact:true});
    await expect(start).toBeEnabled();
    for (const width of [320,390]) {
      await page.setViewportSize({width,height:740});
      await start.scrollIntoViewIfNeeded();
      const before = (await start.boundingBox())!;
      expect(before.width).toBeGreaterThanOrEqual(44);
      expect(before.x + before.width).toBeLessThanOrEqual(width);
      await draft.fill('Follow up');
      const send = slot.getByRole('button',{name:'Send',exact:true});
      await expect(send).toBeEnabled();
      const after = (await send.boundingBox())!;
      expect([after.x,after.width,after.height]).toEqual([before.x,before.width,before.height]);
      await draft.fill('');
    }
    await start.tap();
    await expect.poll(() => app.counts().audio).toBeGreaterThan(1);
    const dialog = page.getByRole('dialog',{name:'Voice conversation'});
    await expect(dialog.getByRole('heading')).toHaveCSS('color','rgb(255, 233, 227)');
    await expect.poll(async () => { const [r,g] = await waterColor(dialog); return r-g; }).toBeGreaterThan(30);
    await dialog.screenshot({path:info.outputPath('paired-water-rose.png')});
    await page.getByRole('button',{name:'Mute microphone',exact:true}).tap();
    await expect(page.getByRole('button',{name:'Unmute microphone',exact:true})).toHaveAttribute('aria-pressed','true');
    await page.getByRole('dialog',{name:'Voice conversation'}).getByRole('button',{name:'End voice chat',exact:true}).tap();
    await expect(slot.getByRole('button',{name:'Start voice chat again',exact:true})).toBeEnabled();
  });
});

test("paired chat plays native voice, delegates work and interrupts without ending microphone capture", async ({page, context}) => {
  await context.grantPermissions(['microphone']);
  const app = await fixture(page);
  app.enableDuplex();
  app.selectSessionDelegationModel('gpt-live-1.1', undefined, 'openAiRealtime', 'quartz');
  await page.addInitScript(() => {
    localStorage.setItem('nexa.chat.duplex:remote:desktop-1', JSON.stringify({
      connectionId: 'qwen', protocol: 'qwenRealtime', model: 'qwen3.5-omni-flash-realtime', voice: 'Ryan',
    }));
  });
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  const draft = page.getByLabel('Message', { exact: true });
  await draft.fill('Unsent notes');
  const control = page.getByTestId('chat-duplex-control');
  const capture = page.locator('details').filter({has:page.locator('summary').filter({hasText:'Take screenshot'})});
  await capture.locator('summary').click();
  await capture.getByRole('button', {name: 'Start voice chat', exact: true}).click();
  await expect.poll(() => app.counts().audio).toBeGreaterThan(1);
  expect(app.counts().actions.find(item => item.method === 'live.start').params.request).toMatchObject({
    connectionId: 'voice-openai', protocol: 'openAiRealtime', nativeModel: 'gpt-live-1.1', voice: 'quartz',
    voiceConversation: true, chatTools: true, conversationId: 'chat-1', images: false, microphone: true,
  });
  const pending = [{id: 'tool-1', prompt: 'Prepare the report'}];
  app.liveEvent({type: 'delegations', pending});
  app.liveEvent({type: 'delegations', pending});
  await expect.poll(() => app.counts().actions.filter(action => action.method === 'chat.start')).toHaveLength(1);
  expect(app.counts().actions.find(action => action.method === 'chat.start').params).toMatchObject({
    conversationId: 'chat-1', message: 'Prepare the report', attachments: [],
  });
  app.liveEvent({type: 'delegations', pending: [...pending, {id: 'tool-2', prompt: 'Use the June figures'}]});
  await expect.poll(() => app.counts().actions.find(action => action.method === 'chat.steer')?.params).toMatchObject({
    conversationId: 'chat-1', runId: 'run-1', message: 'Use the June figures',
  });
  await expect.poll(() => app.counts().actions.find(action => action.method === 'live.resolveDelegation' && action.params.id === 'tool-2')?.params.result).toBe('Instruction queued');
  app.finishRun('The report is ready.', true);
  await expect.poll(() => app.counts().actions.filter(action => action.method === 'live.resolveDelegation' && action.params.id === 'tool-1').map(action => action.params)).toEqual([
    {sessionId: 'live-1', id: 'tool-1', result: 'The report is ready.'},
  ]);
  await control.getByRole('button', {name:'Minimize window'}).click();
  await expectDraft(draft, 'Unsent notes');
  await control.getByRole('button', {name:'Voice conversation', exact:true}).click();
  app.liveEvent({type:'outputAudio',itemId:'reply-1',contentIndex:0,data:Buffer.alloc(96_000).toString('base64')});
  await expect(page.getByText('Speaking', {exact:true})).toBeVisible();
  app.liveEvent({type:'playbackInterrupted'});
  await expect(page.getByText('Speaking', {exact:true})).toHaveCount(0);
  await expect.poll(() => app.counts().actions.filter(action =>
    action.method === 'live.truncatePlayback' && action.params.itemId === 'reply-1',
  )).toHaveLength(1);
  const data = Buffer.alloc(96_000).toString('base64');
  for (let i = 0; i < 25; i++) app.liveEvent({type:'outputAudio',itemId:'long-reply',contentIndex:0,data});
  await expect(page.getByText('Speaking', {exact:true})).toBeVisible();
  const sent = app.counts().audio;
  await expect.poll(() => app.counts().audio).toBeGreaterThan(sent + 1);
  await expect(page.getByText(/Playback stopped partway/)).toHaveCount(0);
  expect(app.counts().actions.filter(action => action.method === 'live.truncatePlayback' && action.params.playbackOverrun)).toHaveLength(0);
  await control.getByRole('button', {name: 'End voice chat', exact: true}).click();
  await expect(control.getByText('Voice chat ended', {exact: true})).toBeVisible();
  await expectDraft(draft, 'Unsent notes');
  app.selectSessionDelegationModel('gpt-live-1', 'host');
  app.restoreDuplexDefault(true);
  await capture.locator('summary').click();
  await capture.getByRole('button', {name:'Start voice chat again', exact:true}).click();
  await expect.poll(() => app.counts().starts).toBe(2);
  await expect(control.getByRole('dialog')).toContainText('gpt-live-1');
  const hostStart = app.counts().actions.filter(action => action.method === 'live.start').at(-1);
  expect(hostStart?.params.request).toMatchObject({nativeModel:'gpt-live-1',chatTools:true,agentMode:{executionMode:'normal'}});
  const launches = app.counts().launches.length;
  app.liveEvent({type:'delegations',pending:[{id:'host-task',prompt:'Host-owned task'}]});
  const audioPackets = app.counts().audio;
  await expect.poll(() => app.counts().audio).toBeGreaterThan(audioPackets + 1);
  expect(app.counts().launches).toHaveLength(launches);
  await control.getByRole('button', {name: 'End voice chat', exact: true}).click();
});

test('Qwen Audio Live can delegate an utterance to the phone while native tools are available', async ({ page, context }) => {
  await context.grantPermissions(['microphone']);
  const app = await fixture(page);
  app.selectSessionDelegationModel('qwen-audio-4.0-realtime-preview', 'client', 'qwenAudioLive');
  app.enableDuplex();
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  const control = page.getByTestId('chat-duplex-control');
  await control.getByRole('button', {name:'Start voice chat',exact:true}).click();
  await expect.poll(() => app.counts().audio).toBeGreaterThan(1);
  expect(app.counts().actions.find(action => action.method === 'live.start')?.params.request).toMatchObject({
    protocol:'qwenAudioLive', nativeModel:'qwen-audio-4.0-realtime-preview', chatTools:true, conversationId:'chat-1',
  });
  const pending = [{id:'qwen-task',prompt:'Compare the approved notes'}];
  app.liveEvent({type:'delegations',pending});
  app.liveEvent({type:'delegations',pending});
  await expect.poll(() => app.counts().actions.filter(action => action.method === 'chat.start').map(action => action.params.message)).toEqual(['Compare the approved notes']);
  app.finishRun('Both notes agree.', true);
  await expect.poll(() => app.counts().actions.filter(action => action.method === 'live.resolveDelegation').map(action => action.params)).toEqual([
    {sessionId:'live-1',id:'qwen-task',result:'Both notes agree.'},
  ]);
  await control.getByRole('button', {name:'End voice chat',exact:true}).click();
});

test('paired duplex tells the phone to update an older computer when its cached selection is unavailable', async ({ page }) => {
  const app = await fixture(page);
  app.enableDuplex('legacy');
  app.setVoiceAccountsAvailable(false);
  await page.addInitScript(() => {
    localStorage.setItem('nexa.chat.duplex:remote:desktop-1', JSON.stringify({
      connectionId: 'removed', protocol: 'openAiRealtime', model: 'gpt-realtime-2.1',
    }));
  });
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  const control = page.getByTestId('chat-duplex-control');
  await control.getByRole('button', { name: 'Start voice chat', exact: true }).click();
  await expect(control.getByText(/Update Nexa on the paired computer/)).toBeVisible();
  expect(app.counts().starts).toBe(0);
  expect(app.counts().actions.filter(action => action.method === 'live.duplexPreference')).toHaveLength(0);
});

test('paired duplex uses the current chat account when the saved voice connection was removed', async ({ page, context }) => {
  await context.grantPermissions(['microphone']);
  const app = await fixture(page);
  app.enableDuplex('removed');
  await page.goto('/phone.html#pair=123456&server=desktop-1');

  const control = page.getByTestId('chat-duplex-control');
  const start = control.getByRole('button', { name: 'Start voice chat', exact: true });
  await start.click();
  await expect.poll(() => app.counts().audio).toBeGreaterThan(0);
  const request = app.counts().actions.find(action => action.method === 'live.start')?.params.request;
  expect(request).toMatchObject({
    connectionId:'qwen', protocol:'qwenRealtime', nativeModel:'qwen3.5-omni-flash-realtime',
  });
  expect(request).not.toHaveProperty('apiKey');
  await expect(control.getByText(/On the paired computer/)).toHaveCount(0);
  await control.getByRole('button', { name: 'End voice chat', exact: true }).click();
});

test('paired duplex ignores obsolete phone defaults and updates the next call when the computer saves a voice model', async ({ page, context }) => {
  await context.grantPermissions(['microphone']);
  const app = await fixture(page);
  app.enableDuplex('unset');
  await page.addInitScript(() => {
    localStorage.setItem('nexa.chat.duplex:remote:desktop-1', JSON.stringify({
      connectionId: 'voice-openai', protocol: 'openAiRealtime', model: 'gpt-realtime-2.1',
    }));
  });
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  const control = page.getByTestId('chat-duplex-control');
  await control.getByRole('button', { name: 'Start voice chat', exact: true }).click();
  await expect.poll(() => app.counts().audio).toBeGreaterThan(0);
  const started = () => app.counts().actions.filter(action => action.method === 'live.start')
    .map(action => action.params.request.connectionId);
  const reads = () => app.counts().actions.filter(action => action.method === 'live.duplexPreference').length;
  expect(started()).toEqual(['qwen']);
  const previousReads = reads();
  app.restoreDuplexDefault(true);
  await expect.poll(reads).toBeGreaterThan(previousReads);
  expect(app.counts().stopped).toBe(0);
  const dialog = control.getByRole('dialog',{name:'Voice conversation'});
  await expect(dialog).toContainText('qwen3.5-omni-flash-realtime');
  await expect(dialog).not.toContainText('gpt-realtime-2.1');
  await control.getByRole('button', { name: 'End voice chat', exact: true }).click();
  await expect(control.getByTestId('composer-live-shelf')).toHaveCount(0);
  await control.getByRole('button', { name: 'Start voice chat again', exact: true }).click();
  await expect.poll(started).toEqual(['qwen', 'voice-openai']);
  await expect(dialog).toContainText('gpt-realtime-2.1');
  await control.getByRole('button', { name: 'End voice chat', exact: true }).click();
});

for (const source of ['camera', 'screen'] as const) {
  test(`paired duplex sends optional ${source} frames from the phone and releases capture on hangup`, async ({ page, context }) => {
    await context.grantPermissions(['microphone', 'camera']);
    const app = await fixture(page);
    app.enableDuplex();
    if (source === 'screen') {
      await page.addInitScript(() => {
        // The system surface picker is outside the headless browser. Keep the browser video stream real.
        navigator.mediaDevices.getDisplayMedia = async () => {
          if (!navigator.userActivation.isActive) throw new Error('Screen capture requires a user gesture');
          document.documentElement.dataset.displayRequested = 'yes';
          return navigator.mediaDevices.getUserMedia({ video: true });
        };
      });
    }
    await page.goto('/phone.html#pair=123456&server=desktop-1');
    const control = page.getByTestId('chat-duplex-control');
    const capture = page.locator('details').filter({has:page.locator('summary').filter({hasText:'Take screenshot'})});
    await capture.locator('summary').click();
    await selectControl(capture.getByRole('combobox', { name: 'Visual input', exact: true }), source);
    expect(await page.evaluate(() => (window as any).__remoteTracks.length)).toBe(0);
    await capture.getByRole('button', { name: 'Start voice chat', exact: true }).click();
    await expect.poll(() => app.counts().frames).toBeGreaterThan(0);
    await expect.poll(() => app.counts().audio).toBeGreaterThan(0);
    if (source === 'screen') await expect(page.locator('html')).toHaveAttribute('data-display-requested', 'yes');
    expect(app.counts().actions.find(action => action.method === 'live.start')?.params.request).toMatchObject({
      images: true, microphone: true, voiceConversation: true,
    });
    await control.getByRole('button', { name: 'End voice chat', exact: true }).click();
    await expect(control.getByText('Voice chat ended', { exact: true })).toBeVisible();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__remoteTracks.every((track: MediaStreamTrack) => track.readyState === 'ended'),
    )).toBe(true);
  });
}

test('paired duplex reads the delegated answer while viewing an older search hit in the same chat', async ({ page, context }) => {
  await context.grantPermissions(['microphone']);
  const app = await fixture(page);
  app.enableDuplex('legacy');
  app.enableSearch({ id: 'chat-1', title: 'Product review' });
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  const control = page.getByTestId('chat-duplex-control');
  await control.getByRole('button', { name: 'Start voice chat', exact: true }).click();
  await expect.poll(() => app.counts().audio).toBeGreaterThan(0);
  expect(app.counts().actions.filter(action => action.method === 'live.duplexPreference')).toHaveLength(0);
  expect(app.counts().actions.find(action => action.method === 'live.start')?.params.request.connectionId).toBe('qwen');
  await control.getByRole('button',{name:'Minimize window'}).click();
  app.liveEvent({ type: 'delegations', pending: [{ id: 'report', prompt: 'Prepare the report' }] });
  await expect.poll(() => app.counts().launches).toHaveLength(1);
  app.emit('outputDelta', { blockId: 'progress', channel: 'answer', offset: 0, delta: 'Preparing the report' });
  await expect(page.getByText('Preparing the report', { exact: true })).toBeVisible();

  await page.getByRole('button', { name: 'Search all conversations' }).click();
  await page.getByRole('searchbox').fill('handover');
  await page.getByRole('button', { name: /Product review.*handover finding/i }).click();
  const hit = page.locator('[data-message-id="early"]');
  await expect(hit).toHaveText(/The handover finding/);
  const answer = 'The report is ready for Friday.';
  app.finishRun(answer, true);
  await expect.poll(() => app.counts().actions.find(action => action.method === 'chat.message')?.params).toMatchObject({
    conversationId: 'chat-1', messageId: 'final-message', offset: 0,
  });
  await expect.poll(() => app.counts().actions.filter(action => action.method === 'live.resolveDelegation').map(action => action.params)).toEqual([
    { sessionId: 'live-1', id: 'report', result: answer },
  ]);
  await expect(hit).toBeVisible();
  await expect(page.locator('[data-message-id="final-message"]')).toHaveCount(0);
  await control.getByRole('button', { name: 'End voice chat', exact: true }).click();
});

test("remote Live sustains microphone capture with 350 ms acknowledgement latency", async ({ page, context }) => {
  await context.grantPermissions(["microphone"]);
  const app = await fixture(page, 0, 350);
  await page.goto("/phone.html#pair=123456&server=desktop-1");
  await page.getByRole("button", { name: "Live", exact: true }).click();
  await page.getByRole("button", { name: "Start Live", exact: true }).click();
  await expect.poll(() => app.counts().audio, { timeout: 7000 }).toBeGreaterThan(35);
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Stop capture", exact: true })).toBeVisible();
  expect(app.counts().starts).toBe(1);
  await page.getByRole("button", { name: "Stop capture", exact: true }).click();
});

test('remote Live reconnects a stalled audio route without a terminal backpressure error', async ({ page, context }) => {
  await context.grantPermissions(['microphone']);
  const app = await fixture(page, 0, 6000);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await page.getByRole('button', {name:'Live',exact:true}).click();
  await page.getByRole('button', {name:'Start Live',exact:true}).click();
  await expect.poll(() => app.counts().sockets, {timeout:8000}).toBeGreaterThan(1);
  app.audioDelay(0);
  const audio = app.counts().audio;
  await expect.poll(() => app.counts().audio).toBeGreaterThan(audio + 5);
  expect(app.counts().starts).toBe(1); expect(app.counts().stopped).toBe(0);
  await expect(page.getByRole('alert')).toHaveCount(0);
  await page.getByRole('button', {name:'Stop capture',exact:true}).click();
});

test("phone microphone and camera pause across a route change then resume the same Live session", async ({
  page,
  context,
}) => {
  await context.grantPermissions(["microphone", "camera"]);
  const app = await fixture(page);
  await page.goto("/phone.html#pair=123456&server=desktop-1");
  await page.getByRole("button", { name: "Live", exact: true }).click();
  await selectControl(page.getByRole("combobox", { name: "Analysis mode", exact: true }), "qwenRealtime");
  await selectControl(page.getByLabel("Visual input", { exact: true }), "camera");
  await page.getByRole("button", { name: "Start Live", exact: true }).click();
  await expect.poll(() => app.counts().audio).toBeGreaterThan(3);
  await expect.poll(() => app.counts().frames).toBeGreaterThan(0);
  app.disconnect();
  await expect(page.getByText(/Finding a reachable connection/)).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() =>
        (window as any).__remoteTracks
          .filter((track: MediaStreamTrack) => track.kind === "video")
          .every((track: MediaStreamTrack) => !track.enabled),
      ),
    )
    .toBe(true);
  const pausedAudio = app.counts().audio;
  await page.waitForTimeout(400);
  expect(app.counts().audio).toBe(pausedAudio);
  app.restoreAway();
  await expect(
    page.getByRole("button", { name: "Public connection", exact: true }),
  ).toBeVisible();
  await expect.poll(() => app.counts().audio).toBeGreaterThan(pausedAudio + 3);
  expect(app.counts().starts).toBe(1);
  app.restoreLan();
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  await expect(
    page.getByRole("button", { name: "Local network", exact: true }),
  ).toBeVisible();
  const returnedAudio = app.counts().audio;
  await expect
    .poll(() => app.counts().audio)
    .toBeGreaterThan(returnedAudio + 3);
  expect(app.counts().starts).toBe(1);
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.screenshot({
    path: ".artifacts/remote-phone-live.png",
    fullPage: true,
  });
  await page.getByRole("button", { name: "Stop capture", exact: true }).click();
  await expect.poll(() => app.counts().stopped).toBe(1);
  await expect
    .poll(() =>
      page.evaluate(() =>
        (window as any).__remoteTracks.every(
          (track: MediaStreamTrack) => track.readyState === "ended",
        ),
      ),
    )
    .toBe(true);
  await page
    .getByRole("button", { name: "Create summary", exact: true })
    .click();
  await page
    .getByRole("button", { name: "Continue in chat", exact: true })
    .click();
  await expectDraft(page.getByLabel("Message", { exact: true }),
    /owner is still unconfirmed/,
  );
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= window.innerWidth,
    ),
  ).toBe(true);
});
test("revoking the phone releases capture and exposes the pairing recovery action", async ({
  page,
  context,
}) => {
  await context.grantPermissions(["microphone", "camera"]);
  const app = await fixture(page);
  await page.goto("/phone.html#pair=123456&server=desktop-1");
  await page.getByRole("button", { name: "Live", exact: true }).click();
  await page.getByRole("button", { name: "Start Live", exact: true }).click();
  await expect.poll(() => app.counts().audio).toBeGreaterThan(1);
  app.revoke();
  await expect(
    page.getByRole("button", { name: "Access revoked", exact: true }),
  ).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() =>
        (window as any).__remoteTracks.every(
          (track: MediaStreamTrack) => track.readyState === "ended",
        ),
      ),
    )
    .toBe(true);
  await expect(page.getByRole('dialog', { name: 'Live observation' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Start Live', exact: true })).toHaveCount(0);
  await page
    .getByRole("button", { name: "Access revoked", exact: true })
    .click();
  await page
    .getByRole("button", { name: "Forget this connection", exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: "Your agent, within reach" }),
  ).toBeVisible();
});

test('phone reviews a completed click with no reusable grant or raw diagnostic', async ({page})=>{
  const app=await fixture(page);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation',{exact:true}),'chat-1');
  app.reviewClick();
  app.emit('approvalRequested',{});
  const card=page.getByTestId('desktop-review');
  await expect(card).toContainText('cannot undo');
  await expect(card).not.toContainText('private-id');
  await expect(card.getByRole('button',{name:'Allow once'})).toHaveCount(0);
  await card.getByRole('button',{name:'Continue',exact:true}).click();
  await expect.poll(()=>app.counts().actions.find(action=>action.method==='approvals.respond')?.params)
    .toEqual({requestId:'review-1',decision:'select_option:0'});
});

test('phone sends the selected native answer without granting generic tool permission', async ({ page }) => {
  const app = await fixture(page);
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  await selectControl(page.getByLabel('Conversation', { exact: true }), 'chat-1');
  app.requests('single_choice', ['First native answer', 'Second native answer']);
  app.emit('approvalRequested', {});
  await expect(page.getByRole('button', { name: 'Allow once', exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: 'Second native answer', exact: true }).click();
  await expect.poll(() => app.counts().actions.find(action => action.method === 'approvals.respond')?.params)
    .toEqual({ requestId: 'approval-1', decision: 'select_option:1' });
});

test("phone replays missing UTF-8 deltas and forwards explicit approvals, answers, and stop", async ({
  page,
}) => {
  const app = await fixture(page);
  await page.goto("/phone.html#pair=123456&server=desktop-1");
  await selectControl(page.getByLabel("Conversation", { exact: true }), "chat-1");
  await expect(
    page.getByText("The agent is ready on your computer."),
  ).toBeVisible();
  app.emit("outputDelta", {
    blockId: "a",
    channel: "answer",
    offset: 0,
    delta: "你",
  });
  app.emit(
    "outputDelta",
    { blockId: "a", channel: "answer", offset: 3, delta: "-" },
    false,
  );
  app.emit("outputDelta", {
    blockId: "a",
    channel: "answer",
    offset: 4,
    delta: "好🙂",
  });
  await expect(page.getByText("你-好🙂", { exact: true })).toBeVisible();
  app.requests();
  app.emit("approvalRequested", {});
  await page.getByRole("button", { name: "Allow once", exact: true }).click();
  await expect
    .poll(
      () =>
        app
          .counts()
          .actions.find((action) => action.method === "approvals.respond")
          ?.params,
    )
    .toEqual({ requestId: "approval-1", decision: "allow_once" });
  await page.getByRole("radio", { name: "Friday", exact: true }).check();
  await page
    .getByRole("button", { name: "Submit answer", exact: true })
    .click();
  await expect
    .poll(
      () =>
        app
          .counts()
          .actions.find((action) => action.method === "interactions.respond")
          ?.params.input,
    )
    .toEqual({
      interactionId: "question-1",
      resumeToken: "resume-1",
      answers: { day: ["Friday"] },
    });
  await page.getByRole("button", { name: "Stop", exact: true }).click();
  await expect.poll(() => app.counts().actions.find(action => action.method === 'chat.stop')?.params)
    .toEqual({conversationId:'chat-1'});
});

test.describe('phone question card', () => {
  test.use({ hasTouch: true, viewport: { width: 320, height: 480 } });
  test('requires a deliberate answer and submits once by touch', async ({ page }) => {
    const app = await fixture(page);
    await page.goto('/phone.html#pair=123456&server=desktop-1');
    await selectControl(page.getByLabel('Conversation', { exact: true }), 'chat-1');
    app.requests();
    app.emit('interactionRequested', {});
    const submit = page.getByRole('button', { name: 'Submit answer', exact: true });
    await expect(submit).toBeDisabled();
    await page.getByText('Friday', { exact: true }).tap();
    await expect(submit).toBeEnabled();
    await submit.tap();
    await expect.poll(() => app.counts().actions.filter(a => a.method === 'interactions.respond')
      .map(a => a.params.input.answers)).toEqual([{ day: ['Friday'] }]);
    await expect(submit).toHaveCount(0);
    app.requests('single_choice', undefined, 'submitted');
    app.emit('interactionRequested', {});
    await expect(page.getByText('Open this chat on the paired computer to retry with your saved answers.')).toBeVisible();
    await expect(page.getByRole('radio', { name: 'Friday' })).toHaveCount(0);
    await expect(submit).toHaveCount(0);
  });
});

test("phone custom multi-choice answers preserve checked options through edits and clearing", async ({
  page,
}) => {
  const app = await fixture(page);
  app.enableSavedRetry();
  await page.goto("/phone.html#pair=123456&server=desktop-1");
  await selectControl(page.getByLabel("Conversation", { exact: true }), "chat-1");
  await expect(
    page.getByText("The agent is ready on your computer."),
  ).toBeVisible();
  app.requests("multi_choice");
  app.emit("approvalRequested", {});
  const friday = page.getByRole("checkbox", { name: "Friday", exact: true });
  const monday = page.getByRole("checkbox", { name: "Monday", exact: true });
  const custom = page.getByLabel("When should this ship?", { exact: true });
  await friday.check();
  await monday.check();
  await custom.fill("After the review");
  await expect(friday).toBeChecked();
  await expect(monday).toBeChecked();
  await custom.fill("");
  await expect(friday).toBeChecked();
  await expect(monday).toBeChecked();
  await custom.fill("Tuesday morning");
  await monday.uncheck();
  await expect(custom).toHaveValue("Tuesday morning");
  await page.getByRole("button", { name: "Submit answer", exact: true }).click();
  await expect
    .poll(
      () =>
        app.counts().actions.find(
          (action) => action.method === "interactions.respond",
        )?.params.input,
    )
    .toEqual({
      interactionId: "question-1",
      resumeToken: "resume-1",
      answers: { day: ["Friday", "Tuesday morning"] },
    });
  app.requests('multi_choice', undefined, 'acknowledged');
  await page.reload();
  const retry = page.getByRole('button', {name:'Retry with saved answers'});
  await expect(retry).toBeEnabled();
  await expect(friday).toHaveCount(0);
  await expect(custom).toHaveCount(0);
  await retry.click();
  await expect(retry).toHaveCount(0);
  expect(app.counts().actions.filter(action => action.method === 'interactions.respond')
    .slice(1).map(action => action.params.input)).toEqual([{
      interactionId:'question-1', resumeToken:'resume-1', retrySaved:{conversationId:'chat-1', runId:'run-1'},
    }]);
});

test("a slower public health probe still connects when the phone is away", async ({
  page,
}) => {
  const app = await fixture(page, 2500);
  app.disconnect();
  app.restoreAway();
  await page.goto("/phone.html#pair=123456&server=desktop-1");
  await expect(
    page.getByRole("button", { name: "Public connection", exact: true }),
  ).toBeVisible({ timeout: 10_000 });
  expect(app.counts().pairCount).toBe(1);
});

test("phone history paging rejects duplicate and cross-conversation responses", async ({
  page,
}) => {
  const app = await fixture(page);
  app.history();
  await page.goto("/phone.html#pair=123456&server=desktop-1");
  await selectControl(page.getByLabel("Conversation", { exact: true }), "chat-1");
  await page.getByRole("button", { name: "Read more", exact: true }).click();
  await page.getByRole("button", { name: "Read more", exact: true }).click();
  await expect.poll(() => app.pendingPages().text).toBe(2);
  app.releaseText();
  app.releaseText();
  await expect(
    page.getByText("First chunk + tail", { exact: true }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Earlier messages", exact: true })
    .click();
  await page
    .getByRole("button", { name: "Earlier messages", exact: true })
    .click();
  await expect.poll(() => app.pendingPages().history).toBe(2);
  app.releaseHistory();
  app.releaseHistory();
  await expect(page.getByText("Earlier 10", { exact: true })).toHaveCount(1);
  await page
    .getByRole("button", { name: "Earlier messages", exact: true })
    .click();
  await expect.poll(() => app.pendingPages().history).toBe(1);
  await selectControl(page.getByLabel("Conversation", { exact: true }), "chat-2");
  await expect(
    page.getByText("Second conversation", { exact: true }),
  ).toBeVisible();
  app.releaseHistory();
  await page.waitForTimeout(200);
  await expect(page.getByText("Earlier 5", { exact: true })).toHaveCount(0);
});

test("an old chat launch cannot clear the new conversation draft", async ({
  page,
}) => {
  const app = await fixture(page);
  app.history();
  app.holdLaunch();
  await page.goto("/phone.html#pair=123456&server=desktop-1");
  await selectControl(page.getByLabel("Conversation", { exact: true }), "chat-1");
  await page
    .getByLabel("Message", { exact: true })
    .fill("Start the first task");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => app.pendingPages().launches).toBe(1);
  await selectControl(page.getByLabel("Conversation", { exact: true }), "chat-2");
  await expect(
    page.getByText("Second conversation", { exact: true }),
  ).toBeVisible();
  await page.getByLabel("Message", { exact: true }).fill("Keep this new draft");
  app.releaseLaunch();
  await expect(
    page.getByRole("button", { name: "Send", exact: true }),
  ).toBeEnabled();
  await expectDraft(page.getByLabel("Message", { exact: true }),
    "Keep this new draft",
  );
  await expect(
    page.getByRole("button", { name: "Stop", exact: true }),
  ).toHaveCount(0);
});


test('phone sidebar opens an older body match without paging through the intervening chat', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('fixture.chatProjects.phone', JSON.stringify({ projects: [{ id:'reports', name:'Reports' }], memberships:{ old:'reports' } }));
  });
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat&projects');
  const phone = page.locator('.mobile-app');
  await phone.locator('.native-chat-header button').first().click();
  await phone.getByRole('button', { name: 'Search all conversations' }).click();
  await phone.getByRole('searchbox').fill('旧记录');
  await phone.getByRole('button', { name: /Previous work.*旧记录/ }).click();
  await expect(phone.locator('[data-message-id="historical"]')).toContainText('旧记录的正文');
  await phone.getByRole('button', { name: 'Scroll to bottom' }).click();
  await expect(phone.locator('[data-message-id="historical"]')).toHaveCount(0);
  await phone.locator('.native-chat-header button').first().click();
  await expect(phone.getByRole('button', { name:'Reports', exact:true })).toHaveAttribute('aria-pressed', 'true');
  await expect(phone.getByRole('navigation', { name:'Reports' }).getByText('Previous work')).toBeVisible();
  await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.seedArchives());
  await phone.getByRole('button', {name:'Archived conversations', exact:true}).click();
  await phone.getByRole('button', {name:'Search archived conversations'}).click();
  await phone.getByRole('searchbox', {name:'Search archived conversations'}).fill('decision');
  await phone.getByRole('button', {name:/Archived e.*decision/}).click();
  await expect(phone.locator('[data-message-id="archived-note"]')).toContainText('A previous decision.');
  await expect(phone.getByLabel('Message', {exact:true})).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__MOBILE_CONTINUITY__.actions
    .filter((item:any) => item.params.conversationId === 'e').map((item:any) => item.method))).toEqual(['chat.read']);
  await phone.getByRole('button', {name:'Restore', exact:true}).click();
  await expect(phone.getByLabel('Message', {exact:true})).toBeVisible();
  await expect(phone.locator('[data-message-id="archived-note"]')).toContainText('A previous decision.');
});

test('paired web search opens title and intermediate message hits outside the first history page', async ({ page }) => {
  const app = await fixture(page);
  app.enableSearch();
  await page.clock.install();
  await page.goto('/phone.html#pair=123456&server=desktop-1');
  const search = async (query: string) => {
    await page.getByRole('button', { name:'Search all conversations' }).click();
    await page.getByRole('searchbox').fill(query);
    await page.getByRole('button', { name:/Previous review/ }).click();
  };
  await search('Previous review');
  await expect(page.locator('[data-message-id="latest"]')).toHaveText(/Recent update/);
  await expect(page.getByLabel('Conversation', {exact:true})).toHaveValue('past');
  await expect(page.getByRole('option', {name:'Previous review'})).toBeAttached();
  await search('handover');
  await expect(page.locator('[data-message-id="early"]')).toBeInViewport();
  const historyResumes = app.counts().resumeCalls;
  await page.clock.fastForward(9_000);
  await page.clock.runFor(150);
  expect(app.counts().resumeCalls).toBe(historyResumes);
  await page.getByRole('button', {name:'Scroll to bottom'}).click();
  await expect(page.locator('[data-message-id="latest"]')).toHaveText(/Recent update/);
});

test('native phone reuses blank drafts, streams before completion, and manages conversations', async ({ page }, testInfo) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat');
  const phone = page.locator('.mobile-app');
  const fresh = phone.getByRole('button', {name:'New conversation',exact:true});
  await fresh.dblclick(); await fresh.click();
  expect(await page.evaluate(()=>(window as any).__MOBILE_CONTINUITY__.actions.filter((a:any)=>a.method==='chat.create').length)).toBe(0);
  await phone.getByLabel('Message',{exact:true}).fill('Continue the work');
  await phone.getByRole('button',{name:'Send',exact:true}).click();
  await expect(phone.getByRole('button',{name:'Stop',exact:true})).toBeVisible();
  await expect(phone.getByRole('button',{name:'Send',exact:true})).toHaveCount(0);
  expect(await page.evaluate(()=>(window as any).__MOBILE_CONTINUITY__.actions.filter((a:any)=>a.method==='chat.create').length)).toBe(1);
  await page.evaluate(()=>{(window as any).__MOBILE_CONTINUITY__.emit('outputDelta',{blockId:'answer',channel:'answer',offset:0,delta:'你好🌏'});});
  await expect(phone.getByText('你好🌏',{exact:true})).toBeVisible();
  await page.evaluate(()=>{(window as any).__MOBILE_CONTINUITY__.emit('outputDelta',{blockId:'answer',channel:'answer',offset:10,delta:' streaming'});});
  await expect(phone.getByText('你好🌏 streaming',{exact:true})).toBeVisible();
  await page.screenshot({path:testInfo.outputPath('mobile-streaming-control.png')});
  await phone.getByRole('button',{name:'Stop',exact:true}).click();
  await expect(phone.getByRole('button',{name:'Send',exact:true})).toBeVisible();
  await phone.getByRole('button',{name:'Conversation',exact:true}).click();
  await page.getByRole('button',{name:'Archive: Previous work',exact:true}).click();
  const archive=page.getByRole('dialog',{name:'Archive',exact:true});
  await archive.getByRole('button',{name:'Archive',exact:true}).click();
  await expect(page.getByRole('button',{name:'Archive: Previous work',exact:true})).toHaveCount(0);
  await page.getByText('Archived conversations',{exact:true}).click();
  await expect(page.getByRole('button',{name:'Unarchive: Previous work',exact:true})).toBeVisible();
  await page.evaluate(()=>(window as any).__MOBILE_CONTINUITY__.holdArchive());
  await page.getByText('Archived conversations',{exact:true}).click();
  await page.getByText('Archived conversations',{exact:true}).click();
  await expect.poll(()=>page.evaluate(()=>(window as any).__MOBILE_CONTINUITY__.archivePending())).toBe(true);
  await page.getByRole('button',{name:'Unarchive: Previous work',exact:true}).click();
  await expect(page.getByRole('button',{name:'Unarchive: Previous work',exact:true})).toHaveCount(0);
  await page.evaluate(()=>(window as any).__MOBILE_CONTINUITY__.releaseArchive());
  await expect(page.getByRole('button',{name:'Unarchive: Previous work',exact:true})).toHaveCount(0);
  await expect(page.getByRole('button',{name:'Archive: Previous work',exact:true})).toBeVisible();
  await expect(page.getByRole('button',{name:'Delete: New work',exact:true})).toHaveCount(0);
  await page.getByRole('button',{name:'Archive: New work',exact:true}).click();
  await archive.getByRole('button',{name:'Archive',exact:true}).click();
  await expect(page.getByRole('button',{name:'Unarchive: New work',exact:true})).toBeVisible();
  await page.getByRole('button',{name:'Delete: New work',exact:true}).click();
  const remove=page.getByRole('dialog',{name:'Delete',exact:true});
  await remove.getByRole('button',{name:'Delete',exact:true}).click();
  await expect(page.getByRole('button',{name:'Delete: New work',exact:true})).toHaveCount(0);
  expect(await page.evaluate(()=>(window as any).__MOBILE_CONTINUITY__.actions.filter((a:any)=>a.method==='chat.deleteArchived').length)).toBe(1);
});


test('native client refreshes negotiated chat capabilities after reconnect', async ({ page }) => {
  await page.goto('/');
  const result = await page.evaluate(async () => {
    // Import through the same source-root route as the existing native fixture.
    const { NativeClient } = await import(/* @vite-ignore */ '/e2e/fixtures/native-client-export.ts');
    const previous = (window as any).__TAURI_INTERNALS__;
    const previousEvents = (window as any).__TAURI_EVENT_PLUGIN_INTERNALS__;
    let callback: (value:any)=>void = () => {};
    (window as any).__TAURI_INTERNALS__ = {
      transformCallback: (fn:any) => { callback=fn; return 1; }, unregisterCallback:()=>{},
      invoke: async () => 1,
    };
    (window as any).__TAURI_EVENT_PLUGIN_INTERNALS__ = {unregisterListener:()=>{}};
    const client = new NativeClient({id:'pc',endpoint:'https://pc.test',token:'',device:{id:'phone',name:'Phone'},manifest:{serverId:'pc',endpoints:[],reconnectGraceSeconds:0}});
    let refreshes = 0;
    client.subscribe((event:any)=>{if(event.event==='connections:changed') refreshes++;});
    await client.start();
    const before = client.conversationManagementAvailable;
    callback({payload:{hostId:'pc',event:'connection:ready',payload:{manifest:{serverId:'pc',endpoints:[],reconnectGraceSeconds:0,capabilities:['chat-management-v1']}}}});
    const after = client.conversationManagementAvailable;
    callback({payload:{hostId:'pc',event:'connection:manifest',payload:{serverId:'other',capabilities:[]}}});
    const wrongIdentity = client.conversationManagementAvailable;
    callback({payload:{hostId:'pc',event:'connection:manifest',payload:{serverId:'pc',endpoints:[],reconnectGraceSeconds:0,capabilities:[]}}});
    const removed = client.conversationManagementAvailable;
    client.close();
    (window as any).__TAURI_INTERNALS__=previous;(window as any).__TAURI_EVENT_PLUGIN_INTERNALS__=previousEvents;
    return {before,after,wrongIdentity,removed,refreshes};
  });
  expect(result).toEqual({before:false,after:true,wrongIdentity:true,removed:false,refreshes:2});
});


test('native phone settles intermediate replies behind activity and keeps its final answer visible', async ({page}) => {
  await page.goto('/e2e/fixtures/mobile-shell.html?kind=chat');
  const phone=page.locator('.mobile-app');
  await phone.getByLabel('Message',{exact:true}).fill('Review report');
  await phone.getByRole('button',{name:'Send',exact:true}).click();
  await expect(phone.getByRole('button',{name:'Stop',exact:true})).toBeVisible();
  await page.evaluate(()=>{const f=(window as any).__MOBILE_CONTINUITY__;f.emit('outputSnapshot',{blockId:'intro',channel:'answer',text:'I will inspect the report.'});f.finish();});
  await expect(phone.getByText('Final report: all three sections are consistent.',{exact:true})).toBeVisible();
  await expect(phone.getByText('I will inspect the report.',{exact:true}).first()).not.toBeVisible();
  await expect(phone.getByRole('button',{name:'Send',exact:true})).toBeVisible();
});
