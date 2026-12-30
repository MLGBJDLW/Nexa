import { expectDraft } from './draft-editor';
import { expect, test } from './timeline-test';
import { RUN_EVENT_FIXTURE_INIT_SCRIPT } from './run-event-fixture';
import { registerWorkflowTrials } from '../../../eval/paired/workflow.mts';

for (const finalDelta of [false, true]) {
  test(`chat-steering keeps Done after the correction through durable handoff (final delta: ${finalDelta})`, async ({ page }) => {
    await page.goto('/');
    await page.evaluate(async (withDelta) => {
      const path = '/e2e/fixtures/steering-order.tsx';
      (await import(/* @vite-ignore */ path)).renderSteeringTerminalHandoff(withDelta);
    }, finalDelta);
    await expect(page.getByText('I was only asking', { exact: true })).toHaveCount(1);
    await page.getByRole('button', { name: 'Complete handoff' }).click();
    for (const persisted of [false, true]) {
      if (persisted) await page.getByRole('button', { name: 'Load durable history' }).click();
      const correction = page.getByText('I was only asking', { exact: true });
      const final = page.getByText('Final summary', { exact: true });
      await expect(correction).toHaveCount(1);
      await expect(final).toHaveCount(1);
      await expect(page.getByText('Earlier progress', { exact: true })).toHaveCount(1);
      expect((await correction.boundingBox())!.y).toBeLessThan((await final.boundingBox())!.y);
      expect((await page.getByText('Earlier progress', { exact: true }).boundingBox())!.y).toBeLessThan((await correction.boundingBox())!.y);
    }
  });
}

test('completed turns keep multiple steering bubbles between the correct work segments', async ({ page }) => {
  for (let reload = 0; reload < 2; reload++) {
    await page.goto('/');
    await page.evaluate(async () => {
      const path = '/e2e/fixtures/steering-order.tsx';
      (await import(/* @vite-ignore */ path)).renderSteeringHistory();
    });
    await expect(page.getByText('Final summary after both corrections')).toBeVisible();
    for (const label of ['First steering at its insertion point', 'Second steering at its insertion point']) {
      await expect(page.getByText(label, { exact: true })).toHaveCount(1);
    }
    const first = await page.getByText('First steering at its insertion point', { exact: true }).boundingBox();
    const second = await page.getByText('Second steering at its insertion point', { exact: true }).boundingBox();
    const final = await page.getByText('Final summary after both corrections').boundingBox();
    expect(first!.y).toBeLessThan(second!.y);
    expect(second!.y).toBeLessThan(final!.y);
    // Earlier assistant work stays in its own expandable segment before the
    // next steering bubble, even when every persisted timestamp is identical.
    expect((await page.getByText('Work before steering').boundingBox())!.y).toBeLessThan((await page.getByText('First steering at its insertion point').boundingBox())!.y);
  }
});

test.beforeEach(async ({ page }) => {
  await page.addInitScript({ content: RUN_EVENT_FIXTURE_INIT_SCRIPT });
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');

    type Message = {
      id: string;
      conversationId: string;
      role: 'system' | 'user' | 'assistant' | 'tool';
      content: string;
      toolCallId: string | null;
      toolCalls: Array<{ id: string; name: string; arguments: string }>;
      artifacts: Record<string, unknown> | null;
      tokenCount: number;
      createdAt: string;
      sortOrder: number;
      thinking: string | null;
      imageAttachments: null;
    };

    const nowIso = new Date().toISOString();
    let seq = 0;
    const nextId = (prefix: string) => `${prefix}-${seq++}`;
    const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value)) as T;

    const conversation = {
      id: 'conv-steering',
      title: 'Initial broad answer',
      initialAutoTitlePending: true,
      provider: 'open_ai',
      model: 'gpt-4.1',
      systemPrompt: '',
      collectionContext: null,
      projectId: null,
      createdAt: nowIso,
      updatedAt: nowIso,
    };
    const messages: Message[] = JSON.parse(sessionStorage.getItem('steering-history') || '[]');
    const staleRunningMode = () => localStorage.getItem('e2e-steering-stale-running') === '1';
    const retryMode = () => localStorage.getItem('e2e-steering-retry') === '1';
    const retryFailureMode = () => localStorage.getItem('e2e-steering-retry-failure') === '1';
    const retryPostCommitFailureMode = () =>
      localStorage.getItem('e2e-steering-retry-postcommit-failure') === '1';
    const pausedHydrationMode = () => localStorage.getItem('e2e-paused-hydration') === '1';
    const titleOnceMode = () => localStorage.getItem('e2e-title-once') === '1';
    let retryMessagesSeeded = false;
    let pausedMessagesSeeded = false;
    let titleGenerated = false;
    let postCommitRetryFailed = false;
    const diagnostics = {
      chatCalls: 0,
      resumeRequests: [] as Array<Record<string, unknown>>,
      stopCalls: 0,
      stops: [] as Array<Record<string, unknown>>,
      chatMessages: [] as string[],
      retryFromMessageIds: [] as Array<string | null>,
      retryRequests: [] as Array<Record<string, unknown>>,
      steerCalls: [] as Array<{ conversationId: string; message: string }>,
      titleCalls: [] as string[],
      retryDurableReadbacks: 0,
      retryRunEventReadbacks: 0,
    };

    const callbackMap = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handlerId: number }>();
    let callbackSeq = 1;
    let listenerSeq = 1;

    const emitEvent = (eventName: string, payload: Record<string, unknown>) => {
      const convert = (window as unknown as {
        __toRunEventFixture?: (
          name: string,
          value: Record<string, unknown>,
        ) => { eventName: string; payload: Record<string, unknown> };
      }).__toRunEventFixture;
      const converted = convert?.(eventName, payload);
      if (converted) {
        eventName = converted.eventName;
        payload = converted.payload;
      }
      for (const [listenerId, listener] of listeners.entries()) {
        if (listener.event !== eventName) continue;
        const callback = callbackMap.get(listener.handlerId);
        if (callback) {
          callback({ event: eventName, id: listenerId, payload });
        }
      }
    };

    (window as any).__EMIT_AGENT_PROGRESS__ = emitEvent;

    const defaultAgentConfig = {
      id: 'cfg-steering',
      name: 'Steering Config',
      provider: 'open_ai',
      apiKey: '',
      baseUrl: null,
      model: 'gpt-4.1',
      temperature: 0.3,
      maxTokens: 4096,
      contextWindow: 1047576,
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

    const appendUserMessage = (
      conversationId: string,
      content: string,
      artifacts: Record<string, unknown> | null = null,
    ) => {
      messages.push({
        id: nextId('m-user'),
        conversationId,
        role: 'user',
        content,
        toolCallId: null,
        toolCalls: [],
        artifacts,
        tokenCount: 0,
        createdAt: new Date().toISOString(),
        sortOrder: messages.length,
        thinking: null,
        imageAttachments: null,
      });
    };

    const ensureRetryMessages = () => {
      if (!retryMode() || retryMessagesSeeded) return;
      retryMessagesSeeded = true;
      messages.push(
        {
          id: 'm-retry-user',
          conversationId: conversation.id,
          role: 'user',
          content: 'Persisted retry prompt',
          toolCallId: null,
          toolCalls: [],
          artifacts: localStorage.getItem('e2e-broken-worker') ? {workerRoutes:{review:{model:'stale'}}} : null,
          tokenCount: 0,
          createdAt: nowIso,
          sortOrder: 0,
          thinking: null,
          imageAttachments: null,
        },
        {
          id: 'm-retry-assistant',
          conversationId: conversation.id,
          role: 'assistant',
          content: 'Persisted answer before retry.',
          toolCallId: null,
          toolCalls: [],
          artifacts: null,
          tokenCount: 0,
          createdAt: nowIso,
          sortOrder: 1,
          thinking: null,
          imageAttachments: null,
        },
      );
    };

    const ensurePausedMessages = () => {
      if (!pausedHydrationMode() || pausedMessagesSeeded) return;
      pausedMessagesSeeded = true;
      messages.push({
        id: 'm-paused-user',
        conversationId: conversation.id,
        role: 'user',
        content: 'Continue this task after a durable pause',
        toolCallId: null,
        toolCalls: [],
        artifacts: {
          kind:'chatSendContext', executionMode:{kind:'executionMode',version:1,mode:'plan'},
          powerMode:{kind:'agentPowerMode',version:1,mode:'nexus'},
          collaborationMode:{kind:'agentCollaborationMode',version:1,mode:'mixtureOfAgents',preset:'custom'},
          moaRoles:{analyst:{connectionId:'cfg-1',provider:'open_ai',model:'reviewer'}},
        },
        tokenCount: 0,
        createdAt: nowIso,
        sortOrder: 0,
        thinking: null,
        imageAttachments: null,
      });
    };

    const invoke = async (cmd: string, args: Record<string, unknown> = {}) => {
      if (cmd === 'agent_chat_cmd') args = (args.request as Record<string, unknown>) ?? {};
      ensureRetryMessages();
      ensurePausedMessages();
      if (titleOnceMode() && !titleGenerated) conversation.title = '';
      switch (cmd) {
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
        case 'create_fast_workspace_cmd': return 'fast-control-test';
        case 'computer_use_bar_enabled_cmd': return localStorage.getItem('test.controlMode') !== 'standard';
        case 'get_app_config_cmd': return {computerUseMode:localStorage.getItem('test.controlMode') ?? 'fast'};
        case 'list_agent_configs_cmd':
          return [clone(defaultAgentConfig)];
        case 'get_model_context_window':
          return 1047576;
        case 'get_wizard_state_cmd':
          return { completed: true, language: 'en', aiProvider: 'open_ai', sourceAdded: true };
        case 'list_conversations_cmd':
          return [clone(conversation)];
        case 'get_conversation_cmd':
          if (postCommitRetryFailed) {
            await new Promise((resolve) => setTimeout(resolve, 400));
            diagnostics.retryDurableReadbacks += 1;
          }
          return [clone(conversation), clone(messages)];
        case 'get_conversation_turns_cmd':
          return [];
        case 'get_task_resume_prompt_cmd':
          await new Promise(resolve => setTimeout(resolve, 40));
          return { run: { id: 'task-paused-hydration', conversationId: 'conv-steering', status: 'paused' },
            checkpoint: { id: 'checkpoint-paused-hydration', runId: 'task-paused-hydration' },
            prompt: 'Resume this Nexa task from a durable checkpoint. Verify interrupted actions before continuing.' };
        case 'get_agent_task_runs_cmd':
          if (pausedHydrationMode()) {
            return [{
              id: 'task-paused-hydration',
              conversationId: 'conv-steering',
              turnId: 'turn-paused-hydration',
              userMessageId: 'm-paused-user',
              status: 'paused',
              phase: 'paused',
              title: 'Paused durable run',
              routeKind: 'DirectResponse',
              summary: 'Paused with output retained',
              errorMessage: null,
              provider: 'open_ai',
              model: 'gpt-4.1',
              plan: null,
              artifacts: null,
              createdAt: nowIso,
              updatedAt: nowIso,
              startedAt: nowIso,
              finishedAt: null,
            }];
          }
          if (postCommitRetryFailed) {
            return [{
              id: 'task-retry-postcommit',
              conversationId: 'conv-steering',
              turnId: 'turn-retry-postcommit',
              userMessageId: 'm-retry-user',
              status: 'failed',
              phase: 'done',
              title: 'Committed retry run',
              routeKind: 'DirectResponse',
              summary: 'Retry setup failed before executor registration',
              errorMessage: 'run_event_launch_open_failed',
              provider: 'open_ai',
              model: 'gpt-4.1',
              plan: null,
              artifacts: null,
              createdAt: nowIso,
              updatedAt: nowIso,
              startedAt: null,
              finishedAt: nowIso,
            }];
          }
          return [
            {
              id: 'task-steering',
              conversationId: 'conv-steering',
              turnId: 'turn-steering',
              userMessageId: messages.find((message) => message.role === 'user')?.id ?? 'm-user-0',
              status: staleRunningMode() ? 'running' : 'completed',
              phase: staleRunningMode() ? 'responding' : 'done',
              title: 'Steering task run',
              routeKind: 'DirectResponse',
              summary: staleRunningMode() ? 'Task was active before app close' : 'Task completed',
              errorMessage: null,
              provider: 'open_ai',
              model: 'gpt-4.1',
              plan: null,
              artifacts: null,
              createdAt: nowIso,
              updatedAt: nowIso,
              startedAt: nowIso,
              finishedAt: nowIso,
            },
          ];
        case 'get_agent_task_run_events_cmd':
          return [];
        case 'get_agent_run_event_page_cmd': {
          const history = await invoke('get_agent_run_events_cmd', args) as Array<{ eventSeq: number }>;
          const after = Number(args.afterEventSeq ?? 0);
          const highWater = Number(args.durableHighWater ?? Math.max(after, ...history.map(event => event.eventSeq)));
          const events = history.filter(event => event.eventSeq > after && event.eventSeq <= highWater);
          return {
            events,
            durableHighWater: highWater,
            nextAfterEventSeq: events.length ? events[events.length - 1].eventSeq : null,
            hasMore: false,
          };
        }
        case 'get_agent_run_events_cmd':
          if (String(args.runId ?? '') === 'task-paused-hydration') {
            return [
              {
                version: 2,
                runId: 'task-paused-hydration',
                turnId: 'turn-paused-hydration',
                eventSeq: 1,
                kind: 'outputDelta',
                phase: 'responding',
                visibility: 'user',
                persistence: 'durable',
                displayKind: 'output',
                importance: 'normal',
                label: 'Partial durable output',
                status: 'running',
                payload: {
                  blockId: 'paused-answer',
                  channel: 'answer',
                  offset: 0,
                  delta: 'Partial durable answer before pause',
                },
                createdAt: nowIso,
              },
              {
                version: 2,
                runId: 'task-paused-hydration',
                turnId: 'turn-paused-hydration',
                eventSeq: 2,
                kind: 'status',
                phase: 'paused',
                visibility: 'user',
                persistence: 'durable',
                displayKind: 'status',
                importance: 'normal',
                label: 'Run paused with checkpoint',
                status: 'paused',
                payload: { checkpointId: 'checkpoint-paused-hydration' },
                createdAt: nowIso,
              },
            ];
          }
          if (String(args.runId ?? '') === 'task-retry-postcommit') {
            diagnostics.retryRunEventReadbacks += 1;
            return [{
              version: 2,
              runId: 'task-retry-postcommit',
              turnId: 'turn-retry-postcommit',
              eventSeq: 1,
              kind: 'error',
              phase: 'done',
              visibility: 'user',
              persistence: 'durable',
              displayKind: 'error',
              importance: 'high',
              label: 'Retry setup failed durably',
              status: 'failed',
              payload: { reason: 'run_event_launch_open_failed' },
              createdAt: nowIso,
            }];
          }
          return staleRunningMode()
            ? [
                {
                  runId: 'task-steering',
                  turnId: 'turn-steering',
                  eventSeq: 1,
                  version: 1,
                  kind: 'thinking',
                  phase: 'responding',
                  label: 'Working on a previous request.',
                  status: 'running',
                  payload: {
                    type: 'thinking',
                    content: 'Working on a previous request.',
                  },
                  createdAt: nowIso,
                },
              ]
            : [];
        case 'list_sources':
        case 'get_conversation_sources_cmd':
        case 'list_checkpoints_cmd':
        case 'list_user_memories_cmd':
        case 'list_skills_cmd':
        case 'list_mcp_servers_cmd':
        case 'list_projects_cmd':
          return [];
        case 'get_index_stats':
          return { totalDocuments: 0, totalChunks: 0, ftsRows: 0 };
        case 'get_privacy_config':
          return { enabled: false, excludePatterns: [], redactPatterns: [] };
        case 'get_embedder_config_cmd':
          return {
            provider: 'tfidf',
            apiKey: '',
            apiBaseUrl: '',
            apiModel: '',
            localModel: '',
            modelPath: '',
            vectorDimensions: 384,
          };
        case 'get_ocr_config_cmd':
          return {
            enabled: false,
            minConfidence: 0.5,
            llmFallback: false,
            detectionLimit: 2048,
            useCls: false,
          };
        case 'check_ocr_models_cmd':
          return false;
          return 0;
        case 'update_conversation_system_prompt_cmd':
        case 'compact_conversation_cmd':
        case 'save_agent_config_cmd':
          return null;
        case 'generate_title_cmd': {
          const conversationId = String(args.conversationId ?? '');
          diagnostics.titleCalls.push(conversationId);
          conversation.title = 'Focused edge case analysis';
          conversation.initialAutoTitlePending = false;
          titleGenerated = true;
          return conversation.title;
        }
        case 'agent_stop_cmd':
          diagnostics.stopCalls += 1;
          diagnostics.stops.push(clone(args));
          return null;
        case 'agent_chat_cmd': {
          diagnostics.chatCalls += 1;
          const chatCallNumber = diagnostics.chatCalls;
          const request = (
            args.request && typeof args.request === 'object'
              ? args.request
              : args
          ) as Record<string, unknown>;
          if (request.resumeCheckpointId) diagnostics.resumeRequests.push(clone(request));
          if (request.retryFromMessageId) diagnostics.retryRequests.push(clone(request));
          const conversationId = String(request.conversationId ?? '');
          const message = String(request.message ?? '');
          diagnostics.chatMessages.push(message);
          diagnostics.retryFromMessageIds.push(
            typeof request.retryFromMessageId === 'string' ? request.retryFromMessageId : null,
          );
          if (retryFailureMode() && typeof request.retryFromMessageId === 'string') {
            throw new Error('Retry launch rejected before the durable suffix changed.');
          }
          if (retryPostCommitFailureMode() && typeof request.retryFromMessageId === 'string') {
            const retryIndex = messages.findIndex((item) => item.id === request.retryFromMessageId);
            if (retryIndex >= 0) {
              messages.splice(retryIndex + 1);
              messages[retryIndex].content = message;
            }
            postCommitRetryFailed = true;
            throw new Error('Retry executor setup failed after the durable suffix changed.');
          }
          appendUserMessage(conversationId, message);
          if (localStorage.getItem('e2e-external-progress') === '1') return null;

          setTimeout(() => {
            emitEvent('agent://run-event', {
              conversationId,
              type: 'thinking',
              content: 'Working on the first request.',
            });
          }, 25);
          if (titleOnceMode()) {
            setTimeout(() => {
              const assistantMessage: Message = {
                id: nextId('m-assistant'),
                conversationId,
                role: 'assistant',
                content: `Completed answer ${chatCallNumber}`,
                toolCallId: null,
                toolCalls: [],
                artifacts: null,
                tokenCount: 0,
                createdAt: new Date().toISOString(),
                sortOrder: messages.length,
                thinking: null,
                imageAttachments: null,
              };
              messages.push(assistantMessage);
            sessionStorage.setItem('steering-history', JSON.stringify(messages));
              emitEvent('agent://run-event', {
                conversationId,
                type: 'done',
                message: assistantMessage,
                usageTotal: {
                  promptTokens: 100,
                  completionTokens: 20,
                  totalTokens: 120,
                  thinkingTokens: 0,
                },
                lastPromptTokens: 100,
                finishReason: 'stop',
                cached: false,
              });
            }, 125);
          }
          return null;
        }
        case 'agent_steer_cmd': {
          const conversationId = String(args.conversationId ?? '');
          const message = String(args.message ?? '');
          diagnostics.steerCalls.push({ conversationId, message });
          if (localStorage.getItem('e2e-external-progress') === '1') {
            throw 'steering_unavailable';
          }
          if (staleRunningMode()) {
            throw new Error('No running agent for this conversation.');
          }

          setTimeout(() => {
            appendUserMessage(conversationId, message, { kind: 'steering' });
            emitEvent('agent://run-event', {
              conversationId,
              type: 'steering',
              content: message,
            });
          }, 10);
          setTimeout(() => {
            emitEvent('agent://run-event', {
              conversationId,
              type: 'textDelta',
              delta: 'Adjusted answer after steering.',
            });
          }, 800);
          setTimeout(() => {
            const assistantMessage: Message = {
              id: nextId('m-assistant'),
              conversationId,
              role: 'assistant',
              content: 'Adjusted answer after steering.',
              toolCallId: null,
              toolCalls: [],
              artifacts: null,
              tokenCount: 0,
              createdAt: new Date().toISOString(),
              sortOrder: messages.length,
              thinking: null,
              imageAttachments: null,
            };
            messages.push(assistantMessage);
            sessionStorage.setItem('steering-history', JSON.stringify(messages));
            emitEvent('agent://run-event', {
              conversationId,
              type: 'done',
              message: assistantMessage,
              usageTotal: {
                promptTokens: 100,
                completionTokens: 20,
                totalTokens: 120,
                thinkingTokens: 0,
              },
              lastPromptTokens: 100,
              finishReason: 'stop',
              cached: false,
            });
          }, 1_200);
          return null;
        }
        default:
          return null;
      }
    };

    (window as unknown as { __STEERING_E2E__: typeof diagnostics }).__STEERING_E2E__ = diagnostics;
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
      invoke,
      transformCallback: (callback: (event: unknown) => void) => {
        const id = callbackSeq++;
        callbackMap.set(id, callback);
        return id;
      },
      unregisterCallback: (id: number) => {
        callbackMap.delete(id);
      },
      convertFileSrc: (filePath: string) => filePath,
    };
    (window as unknown as { __TAURI_EVENT_PLUGIN_INTERNALS__: unknown }).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener: (_event: string, eventId: number) => {
        listeners.delete(eventId);
      },
    };
  });
});

test('does not send stale restored running chats as steering messages', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('e2e-steering-stale-running', '1');
  });
  await page.goto('/chat/conv-steering');

  await page.waitForTimeout(100);
  const textbox = page.getByTestId('chat-input-textarea');
  await textbox.fill('start a new turn after restart');
  await page.getByTestId('chat-send').click();

  await page.locator('[data-testid="thinking-trace-toggle"][data-trace-state="active"]').click();
  await expect(page.getByText('Working on the first request.')).toBeVisible();

  const diagnostics = await page.evaluate(() => (window as unknown as {
    __STEERING_E2E__: {
      chatCalls: number;
      stopCalls: number;
      steerCalls: Array<{ conversationId: string; message: string }>;
    };
  }).__STEERING_E2E__);

  expect(diagnostics.chatCalls).toBe(1);
  expect(diagnostics.stopCalls).toBe(0);
  expect(diagnostics.steerCalls).toEqual([]);
});

test('keeps pasted images in the draft while the current reply is streaming', async ({ page }) => {
  await page.goto('/chat/conv-steering');
  const input = page.getByTestId('chat-input-textarea').first();
  await input.fill('Work on the first request');
  await input.press('Enter');
  await page.locator('[data-testid="thinking-trace-toggle"][data-trace-state="active"]').click();
  await expect(page.getByText('Working on the first request.')).toBeVisible();
  await input.fill('Use this screenshot next');
  await input.evaluate(element => {
    const canvas = document.createElement('canvas');
    canvas.width = 8; canvas.height = 8;
    const clipboardData = new DataTransfer();
    clipboardData.setData('text/html', `<img src="${canvas.toDataURL('image/png')}">`);
    element.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }));
  });
  await expect(page.getByTestId('chat-attachment-thumbnail')).toHaveCount(1);
  await expectDraft(input, 'Use this screenshot next');
  await expect(page.getByRole('button', { name: 'Stop', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Steering message', exact: true })).toHaveCount(0);
  await expect(page.getByTestId('chat-stop')).toBeEnabled();
});

test('retries a persisted user message after reopening a conversation', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('e2e-steering-retry', '1');
  });
  await page.goto('/chat/conv-steering');

  await expect(page.getByText('Persisted answer before retry.')).toBeVisible();
  await page.getByRole('button', { name: 'Retry' }).first().click();
  await page.locator('[data-testid="thinking-trace-toggle"][data-trace-state="active"]').click();
  await expect(page.getByText('Working on the first request.')).toBeVisible();

  const diagnostics = await page.evaluate(() => (window as unknown as {
    __STEERING_E2E__: {
      chatCalls: number;
      chatMessages: string[];
      retryFromMessageIds: Array<string | null>;
      steerCalls: Array<{ conversationId: string; message: string }>;
    };
  }).__STEERING_E2E__);

  expect(diagnostics.chatCalls).toBe(1);
  expect(diagnostics.chatMessages).toEqual(['Persisted retry prompt']);
  expect(diagnostics.retryFromMessageIds).toEqual(['m-retry-user']);
  expect(diagnostics.steerCalls).toEqual([]);
});

for (const launch of ['quick', 'delayed', 'uncommitted', 'rejected'] as const) {
  test(`Stop while retry is starting stays bound to the ${launch} launch`, async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('e2e-steering-retry', '1'));
    await page.goto('/chat/conv-steering');
    await expect(page.getByText('Persisted answer before retry.')).toBeVisible();
    await page.evaluate(mode => {
      const host = (window as any).__TAURI_INTERNALS__;
      const original = host.invoke;
      const diagnostics = (window as any).__STEERING_E2E__;
      host.invoke = async (cmd: string, args: Record<string, any>) => {
        if (cmd === 'agent_chat_cmd') {
          diagnostics.key = args.request.idempotencyKey;
          // A previous run's event can claim the empty projection before
          // the new launch has returned its authoritative identity.
          (window as any).__EMIT_AGENT_PROGRESS__('agent://run-event', {
            conversationId: 'conv-steering', runId: 'previous-run', type: 'thinking', content: 'Old turn',
          });
          (window as any).__EMIT_AGENT_PROGRESS__('agent://task-snapshot', {
            conversationId: 'conv-steering', type: 'taskRunUpdated',
            taskRun: { id: 'previous-run', conversationId: 'conv-steering', status: 'running', title: 'Old turn' },
          });
          await new Promise<void>(resolve => { diagnostics.release = resolve; });
          if (mode === 'rejected') throw new Error('Launch rejected');
          return { sessionId: 'conv-steering', runId: 'new-run', turnId: 'new-turn', state: 'starting' };
        }
        const result = await original(cmd, args);
        if (cmd === 'agent_stop_cmd' && mode === 'uncommitted' && args.target?.idempotencyKey) {
          throw new Error('Launch has not committed yet');
        }
        return result;
      };
    }, launch);

    await page.getByRole('button', { name: 'Retry' }).first().click();
    const stop = page.getByTestId('chat-stop');
    await expect(stop).toBeEnabled();
    await stop.dblclick();
    const key = await page.evaluate(() => (window as any).__STEERING_E2E__.key);
    expect(key).toBeTruthy();
    const stops = () => page.evaluate(() => (window as any).__STEERING_E2E__.stops);
    const byKey = { conversationId: 'conv-steering', target: { idempotencyKey: key } };
    const byRun = { conversationId: 'conv-steering', target: { runId: 'new-run' } };
    if (launch === 'delayed' || launch === 'uncommitted') {
      await expect.poll(stops).toEqual([byKey]);
      if (launch === 'uncommitted') await expect(stop).toBeEnabled();
      else await expect(stop).toHaveCount(0);
    } else expect(await stops()).toEqual([]);
    await page.evaluate(() => (window as any).__STEERING_E2E__.release());
    await expect(stop).toHaveCount(0);
    const expected = launch === 'delayed' ? [byKey] : launch === 'uncommitted' ? [byKey, byRun]
      : launch === 'quick' ? [byRun] : [];
    await expect.poll(stops).toEqual(expected);
  });
}

test('edits a persisted user message through the durable retry boundary', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('e2e-steering-retry', '1');
  });
  await page.goto('/chat/conv-steering');

  const userMessage = page.getByLabel('User message').filter({ hasText: 'Persisted retry prompt' });
  await expect(userMessage).toBeVisible();
  await userMessage.hover();
  await page.getByRole('button', { name: 'Edit' }).click();
  await page.getByRole('textbox', { name: 'Editing message' }).fill('Edited persisted prompt');
  await page.getByRole('button', { name: 'Save' }).click();

  await expect(page.getByText('Edited persisted prompt')).toHaveCount(1);
  await expect(page.getByText('Persisted retry prompt')).toHaveCount(0);
  await expect(page.getByText('Persisted answer before retry.')).toHaveCount(0);
  await page.locator('[data-testid="thinking-trace-toggle"][data-trace-state="active"]').click();
  await expect(page.getByText('Working on the first request.')).toBeVisible();

  const diagnostics = await page.evaluate(() => (window as unknown as {
    __STEERING_E2E__: {
      chatCalls: number;
      chatMessages: string[];
      retryFromMessageIds: Array<string | null>;
    };
  }).__STEERING_E2E__);

  expect(diagnostics.chatCalls).toBe(1);
  expect(diagnostics.chatMessages).toEqual(['Edited persisted prompt']);
  expect(diagnostics.retryFromMessageIds).toEqual(['m-retry-user']);
});

test('a late Stop acknowledgement leaves the replacement task running in the same chat', async ({ page }) => {
  await page.goto('/chat/conv-steering');
  const input = page.getByTestId('chat-input-textarea');
  await expect(input).toBeVisible();
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    let launch = 0;
    host.invoke = async (cmd: string, args: Record<string, any>) => {
      if (cmd === 'agent_chat_cmd') {
        launch++;
        return { sessionId: 'conv-steering', runId: `run-${launch}`, turnId: `turn-${launch}`, state: 'starting' };
      }
      const result = await original(cmd, args);
      if (cmd === 'agent_stop_cmd' && args.target?.runId === 'run-1') {
        await new Promise<void>(resolve => { (window as any).__STEERING_E2E__.releaseStop = resolve; });
      }
      return result;
    };
  });
  const stops = () => page.evaluate(() => (window as any).__STEERING_E2E__.stops);
  const stop = page.getByTestId('chat-stop');
  const first = { conversationId: 'conv-steering', target: { runId: 'run-1' } };
  const second = { conversationId: 'conv-steering', target: { runId: 'run-2' } };
  await input.fill('First run');
  await page.getByTestId('chat-send').click();
  await stop.dblclick();
  await expect.poll(stops).toEqual([first]);
  await page.evaluate(() => (window as any).__EMIT_AGENT_PROGRESS__('agent://task-snapshot', {
    conversationId: 'conv-steering', type: 'taskRunUpdated',
    taskRun: { id: 'run-1', conversationId: 'conv-steering', status: 'cancelled', title: 'First run' },
  }));
  await expect(stop).toHaveCount(0);
  await input.fill('Replacement run');
  await page.getByTestId('chat-send').click();
  await expect(stop).toBeEnabled();
  await page.evaluate(() => (window as any).__STEERING_E2E__.releaseStop());
  await stop.click();
  await expect.poll(stops).toEqual([first, second]);
  await expect(stop).toHaveCount(0);
});

test('a damaged worker route cannot silently fall back on retry or delete the original reply', async ({page})=>{
  await page.addInitScript(()=>{
    localStorage.setItem('e2e-steering-retry','1');
    localStorage.setItem('e2e-broken-worker','1');
  });
  await page.goto('/chat/conv-steering');
  await expect(page.getByText('Persisted answer before retry.')).toBeVisible();
  await page.getByRole('button',{name:'Retry'}).first().click();
  await expect(page.getByText('Connection changed. Select again.')).toBeVisible();
  expect(await page.evaluate(()=>(window as any).__STEERING_E2E__.chatCalls)).toBe(0);
  await expect(page.getByText('Persisted answer before retry.')).toBeVisible();
});

test('restores the persisted reply suffix when a retry launch is rejected', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('e2e-steering-retry', '1');
    localStorage.setItem('e2e-steering-retry-failure', '1');
  });
  await page.goto('/chat/conv-steering');

  await expect(page.getByText('Persisted answer before retry.')).toBeVisible();
  await page.getByRole('button', { name: 'Retry' }).first().click();

  await expect(page.getByText('Persisted answer before retry.')).toBeVisible();
  await expect(page.getByText('Persisted retry prompt')).toHaveCount(1);
  const diagnostics = await page.evaluate(() => (window as unknown as {
    __STEERING_E2E__: {
      chatCalls: number;
      retryFromMessageIds: Array<string | null>;
    };
  }).__STEERING_E2E__);
  expect(diagnostics.chatCalls).toBe(1);
  expect(diagnostics.retryFromMessageIds).toEqual(['m-retry-user']);
});

test('reconciles the durable reply suffix when retry setup fails after commit', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('e2e-steering-retry', '1');
    localStorage.setItem('e2e-steering-retry-postcommit-failure', '1');
  });
  await page.goto('/chat/conv-steering');

  await expect(page.getByText('Persisted answer before retry.')).toBeVisible();
  await page.getByRole('button', { name: 'Retry' }).first().click();

  const retryStatus = page.getByTestId('thinking-summary').filter({ hasText: 'Retry executor setup failed after the durable suffix changed' });
  await expect(retryStatus).toBeVisible();
  await expect(page.getByText('Persisted answer before retry.')).toHaveCount(0, { timeout: 100 });
  await expect(page.getByText('Persisted answer before retry.')).toHaveCount(0);
  await expect(page.getByText('Persisted retry prompt')).toHaveCount(1);
  await expect.poll(() => page.evaluate(() => {
    const diagnostics = (window as unknown as {
      __STEERING_E2E__: {
        retryDurableReadbacks: number;
        retryRunEventReadbacks: number;
      };
    }).__STEERING_E2E__;
    return diagnostics.retryDurableReadbacks > 0 && diagnostics.retryRunEventReadbacks > 0;
  })).toBe(true);
  await expect(retryStatus).toBeVisible();
  const diagnostics = await page.evaluate(() => (window as unknown as {
    __STEERING_E2E__: {
      retryDurableReadbacks: number;
      retryRunEventReadbacks: number;
    };
  }).__STEERING_E2E__);
  expect(diagnostics.retryDurableReadbacks).toBeGreaterThan(0);
  expect(diagnostics.retryRunEventReadbacks).toBeGreaterThan(0);
});

test('generates the initial empty chat title once and keeps it stable on later turns', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('e2e-title-once', '1');
  });
  await page.goto('/chat/conv-steering');

  const textbox = page.getByTestId('chat-input-textarea');
  await textbox.fill('name this conversation from the opening turn');
  await page.getByTestId('chat-send').click();
  await expect(page.getByText('Completed answer 1')).toBeVisible();
  await expect(page.getByText('Focused edge case analysis', { exact: true })).toBeVisible();

  await textbox.fill('a later follow-up must not rename it');
  await page.getByTestId('chat-send').click();
  await expect(page.getByText('Completed answer 2')).toBeVisible();
  await page.waitForTimeout(300);

  const diagnostics = await page.evaluate(() => (window as unknown as {
    __STEERING_E2E__: { titleCalls: string[] };
  }).__STEERING_E2E__);
  expect(diagnostics.titleCalls).toEqual(['conv-steering']);
  await expect(page.getByText('Focused edge case analysis', { exact: true })).toBeVisible();
});

test('Chat publishes first thinking and first answer synchronously, then batches subsequent tokens', async ({page}) => {
  await page.goto('/chat/conv-steering');
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  const metrics = await page.evaluate(async () => {
    const {streamStore} = await import('/src/lib/streamStore.ts');
    const id = 'first-answer-test';
    streamStore.startStream(id);
    streamStore.bindTurnHandle(id, {conversationId:id,runId:'ttft',turnId:'test',state:'running'});
    let notifications = 0;
    const stop=streamStore.subscribe((conversation:string)=>{ if(conversation===id) notifications++; });
    function send(channel:string,delta:string,offset:number,eventSeq:number) {
      streamStore.dispatch(id, {runEvent:{version:2,runId:'ttft',turnId:'test',eventSeq,kind:'outputDelta',
        phase:'responding',label:'Text',status:'running',visibility:'user',persistence:'durable',displayKind:'output',
        importance:'normal',payload:{blockId:channel,channel,offset,delta},createdAt:new Date().toISOString()}});
      return notifications;
    }
    const counts=[send('thinking','a',0,1),send('thinking','b',1,2),send('answer','c',0,3),send('answer','d',1,4)];
    await new Promise(requestAnimationFrame);
    const result={counts,notifications,answer:streamStore.getStream(id)?.streamText};
    stop();
    streamStore.clearStream(id);
    return result;
  });
  expect(metrics).toEqual({counts:[1,1,2,2],notifications:3,answer:'cd'});
});

test('Standard mode has no control bar launcher or keyboard entry', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('test.controlMode', 'standard'));
  await page.goto('/chat/conv-steering');
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event('nexa:toggle-computer-use')));
  await expect(page.getByTestId('open-computer-use-panel')).toHaveCount(0);
  await expect(page.getByTestId('computer-use-panel')).toHaveCount(0);
});

test('Fast from a shortcut leaves an active chat and its Stop button independent',async({page})=>{
  await page.goto('/chat/conv-steering');
  const chat=page.getByTestId('chat-input-textarea');
  await expect(chat).toBeVisible();
  await page.evaluate(()=>{
    const w=window as any;
    w.__separateRuns=[];
    const invoke=w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke=async (cmd:string,args:any,options:any)=>{
      if(cmd==='agent_chat_cmd'){
        w.__separateRuns.push([args.request.conversationId,args.request.userArtifacts?.computerUseFast===true]);
        return {sessionId:args.request.conversationId,runId:'run-'+args.request.conversationId,turnId:'turn-'+args.request.conversationId,state:'starting'};
      }
      return invoke(cmd,args,options);
    };
  });
  await chat.fill('Continue my ordinary chat work');
  await chat.press('Enter');
  await expect.poll(()=>page.evaluate(()=>(window as any).__separateRuns)).toEqual([['conv-steering',false]]);
  await page.evaluate(()=>window.dispatchEvent(new Event('nexa:toggle-computer-use')));
  const panel=page.getByTestId('computer-use-panel');
  await panel.getByRole('textbox').fill('Click the calendar');
  await panel.getByRole('textbox').press('Enter');
  await expect.poll(()=>page.evaluate(()=>(window as any).__separateRuns)).toEqual([['conv-steering',false],['fast-control-test',true]]);
  await expect(panel.getByRole('textbox')).toHaveValue('');
  await panel.getByRole('button',{name:'Stop current action'}).click();
  await expect.poll(()=>page.evaluate(()=>(window as any).__STEERING_E2E__.stops)).toEqual([
      {conversationId:'fast-control-test',target:{runId:'run-fast-control-test'}}]);
  await expect(page).toHaveURL(/chat\/conv-steering$/);
  await expect.poll(()=>page.evaluate(()=>(window as any).__STEERING_E2E__.steerCalls)).toEqual([]);
});

test('Fast explains an incompatible control route without exposing the host diagnostic or replacing chat',async({page})=>{
  await page.goto('/chat/conv-steering');
  await page.evaluate(()=>{
    const host=(window as any).__TAURI_INTERNALS__;
    const original=host.invoke;
    host.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='agent_chat_cmd' && args.request.userArtifacts?.computerUseFast) {
        throw new Error('Nexa Mode requires a direct API model. Select a model for fixture-private.');
      }
      return original(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  const field=panel.getByRole('textbox');
  await field.fill('Search my project');
  await field.press('Enter');
  await expect(panel.getByRole('alert')).toContainText('Choose a direct API model for Nexa Mode');
  await expect(panel).not.toContainText('fixture-private');
  await expect(field).toHaveValue('Search my project');
  await page.getByTestId('chat-input-textarea').fill('Keep using my chat model');
  await page.getByTestId('chat-input-textarea').press('Enter');
  await expect.poll(()=>page.evaluate(()=>(window as any).__STEERING_E2E__.chatMessages)).toEqual(['Keep using my chat model']);
});

test('Fast hides private startup errors without consuming the draft',async({page})=>{
  await page.goto('/chat/conv-steering');
  await page.evaluate(()=>{
    const host=(window as any).__TAURI_INTERNALS__;
    const original=host.invoke;
    host.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='create_fast_workspace_cmd')throw new Error('private fixture address or transcript');
      return original(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const bar=page.getByTestId('computer-use-panel');
  const draft=bar.getByRole('textbox');
  await draft.fill('Inspect my fixture');
  await draft.press('Enter');
  await expect(bar.getByRole('alert')).toContainText('Task interrupted');
  await expect(bar).not.toContainText('private fixture');
  await expect(draft).toHaveValue('Inspect my fixture');
  expect(await page.evaluate(()=>(window as any).__STEERING_E2E__.chatMessages)).toHaveLength(0);
});

test('Fast final-only reply and Stop are isolated from ordinary chat',async({page})=>{
  await page.addInitScript(()=>localStorage.setItem('e2e-title-once','1'));
  await page.goto('/chat/conv-steering');
  const draft=page.getByTestId('chat-input-textarea');
  await draft.fill('Keep this regular draft');
  await page.getByTestId('open-computer-use-panel').click();
  const bar=page.getByTestId('computer-use-panel');
  await bar.getByRole('textbox').fill('Where is the calendar?');
  await bar.getByRole('textbox').press('Enter');
  await expect(page.getByTestId('fast-pointer-reply')).toContainText('Completed answer 1');
  await expect(page).toHaveURL(/chat\/conv-steering$/);
  await expect(draft).toHaveText('Keep this regular draft');
  await expect(bar).not.toContainText('Completed answer 1');
  await expect(page.getByTestId('followup-suggestions')).toHaveCount(0);
});

test('Fast recolors, enlarges and clears its own caption without editing documents or making a model request',async({page},info)=>{
  await page.addInitScript(()=>localStorage.setItem('e2e-title-once','1'));
  await page.goto('/chat/conv-steering');
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  const reply=page.getByTestId('fast-pointer-reply');
  const field=panel.getByRole('textbox');
  const ask=async(text:string)=>{
    await field.fill(text);
    await field.press('Enter');
    await expect(field).toHaveValue('');
  };
  await ask('Where is the calendar?');
  await expect(reply).toContainText('Completed answer 1');
  await ask('把回复文字改成红色');
  await expect(reply.locator('span')).toHaveCSS('color','rgb(255, 114, 130)');
  await ask('make the reply bigger');
  await expect(reply.locator('span')).toHaveCSS('font-size','23px');
  await ask('把回复背景换成绿色');
  await expect(reply.locator('span')).toHaveCSS('background-color','rgb(83, 228, 140)');
  await expect(reply).toContainText('Completed answer 1');
  await reply.screenshot({path:info.outputPath('reply-look.png')});
  await ask('清除屏幕标注');
  await expect(reply).toHaveCount(0);
  expect(await page.evaluate(()=>(window as any).__STEERING_E2E__.chatMessages)).toEqual(['Where is the calendar?']);
  await ask('把文档里的标题改成红色');
  await expect.poll(()=>page.evaluate(()=>(window as any).__STEERING_E2E__.chatMessages)).toEqual(['Where is the calendar?','把文档里的标题改成红色']);
});

test('Fast projects the admitted tool source, control receipt and user takeover without leaking arguments', async ({page}) => {
  await page.goto('/chat/conv-steering');
  await page.getByTestId('open-computer-use-panel').click();
  const bar=page.getByTestId('computer-use-panel');
  await bar.getByRole('textbox').fill('Check my workspace');
  await bar.getByRole('textbox').press('Enter');
  await expect(bar.getByRole('button',{name:'Stop current action'})).toBeVisible();
  const send = (toolName:string, callId:string, artifacts?:object) => page.evaluate(({toolName,callId,artifacts}) => {
    (window as any).__EMIT_AGENT_PROGRESS__('agent://run-event',{
      conversationId:'fast-control-test', toolName, callId,
      arguments:'{"action":"click","targetKind":"window","text":"private-input"}',
      capabilities:{inputStreaming:'none',renderKind:'generic',readOnly:false,destructive:false,concurrencySafe:false,interruptBehavior:'block',resourceKeys:[]},
      ...(artifacts ? {type:'toolCallResult',artifacts,isError:'code' in artifacts,content:'private-receipt'} : {type:'toolCallStart'}),
    });
  },{toolName,callId,artifacts});
  const source = bar.getByTestId('fast-operation-source');
  await send('read_file','file');
  await expect(source).toHaveAttribute('data-source','files');
  await send('read_file','file',{});
  await send('web_search','web');
  await expect(source).toHaveAttribute('data-source','web');
  await send('web_search','web',{});
  await send('computer_use','screen');
  await expect(source).toHaveText('Screen');
  await send('computer_use','screen',{data:{delivery:'background',route:'invoke_pattern'}});
  await expect(source).toHaveText('UI control');
  await send('computer_use','withheld');
  await send('computer_use','withheld',{code:'desktop_pace_interrupted',sideEffect:'not_started'});
  await expect(bar.getByRole('alert')).toContainText('No input was sent for this step');
  await expect(bar).not.toContainText('private-');
});

test('Fast keeps intermediate attempts and routine final receipts off the desktop', async ({page}) => {
  await page.goto('/chat/conv-steering');
  await page.getByTestId('open-computer-use-panel').click();
  const bar=page.getByTestId('computer-use-panel');
  const reply=page.getByTestId('fast-pointer-reply');
  const stop=bar.getByRole('button',{name:'Stop current action'});
  for (const result of ['已关闭当前标签页。','已切换到目标应用。','The app is in the foreground.','Tab shortcut sent.','','<proposed_plan>Check the screen.</proposed_plan>','已打开，但需要登录。']) {
    await bar.getByRole('textbox').fill('Close the current tab');
    await bar.getByRole('textbox').press('Enter');
    await expect(stop).toBeVisible();
    await page.evaluate(()=>{
      const send=(window as any).__EMIT_AGENT_PROGRESS__;
      send('agent://run-event',{conversationId:'fast-control-test',type:'textDelta',delta:'Trying to click again…'});
    });
    await expect(reply).toHaveCount(0);
    await page.evaluate(result=>{
      const send=(payload:object)=>(window as any).__EMIT_AGENT_PROGRESS__('agent://run-event',{conversationId:'fast-control-test',...payload});
      const run={callId:crypto.randomUUID(),toolName:'computer_use',arguments:'{"action":"press","targetKind":"window"}',
        capabilities:{inputStreaming:'none',renderKind:'generic',readOnly:false,destructive:false,concurrencySafe:false,interruptBehavior:'block',resourceKeys:[]}};
      send({type:'toolCallStart',...run});
      send({type:'toolCallResult',...run,isError:false,content:'delivered'});
      send({type:'done',finishReason:'stop',message:{
        id:crypto.randomUUID(),conversationId:'fast-control-test',role:'assistant',content:result,
        toolCallId:null,toolCalls:[],artifacts:null,tokenCount:0,createdAt:new Date().toISOString(),
        sortOrder:1,thinking:null,imageAttachments:null,
      }});
    },result);
    await expect(stop).toHaveCount(0);
    if (result.includes('登录')) await expect(reply).toHaveText(result);
    else await expect(reply).toHaveCount(0);
  }
});

for (const status of ['cancelled', 'timed_out', 'paused', 'empty'] as const) {
  test(`Fast caption never promotes an unfinished reply after ${status}`, async ({ page }) => {
    await page.goto('/chat/conv-steering');
    await page.getByTestId('open-computer-use-panel').click();
    const bar = page.getByTestId('computer-use-panel');
    const reply = page.getByTestId('fast-pointer-reply');
    await bar.getByRole('textbox').fill('Inspect the reading theme');
    await bar.getByRole('textbox').press('Enter');
    const stop = bar.getByRole('button', { name: 'Stop current action' });
    await expect(stop).toBeVisible();
    await page.evaluate(() => {
      const send = (payload: object) => (window as any).__EMIT_AGENT_PROGRESS__('agent://run-event',
        { conversationId: 'fast-control-test', ...payload });
      send({ type: 'thinking', content: 'Private thought' });
      send({ type: 'controllerStatus', code: 'control_task_continuation', content: 'Internal guidance' });
      send({ type: 'textDelta', delta: 'A provisional reply.' });
    });
    await expect(reply).toHaveCount(0);
    await page.evaluate(status => (window as any).__EMIT_AGENT_PROGRESS__('agent://run-event', {
      conversationId: 'fast-control-test', type: 'done', status: status === 'empty' ? 'completed' : status,
      message: { role: 'assistant', content: status === 'empty' ? '' : 'Abandoned sample.' },
    }), status);
    await expect(stop).toHaveCount(0);
    await expect(reply).toHaveCount(0);
    await expect(bar).not.toContainText(/Private thought|Internal guidance|provisional reply|Abandoned sample/);
  });
}

test('Fast answer-only stream can show a complete sentence and Stop retires it',async({page})=>{
  await page.goto('/chat/conv-steering');
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  const field=panel.getByRole('textbox');
  await field.fill('Just answer in two sentences.');
  await field.press('Enter');
  const stop=panel.getByRole('button',{name:'Stop current action'});
  await expect(stop).toBeVisible();
  const reply=page.getByTestId('fast-pointer-reply');
  await page.evaluate(()=>{
    const send=(payload:object)=>(window as any).__EMIT_AGENT_PROGRESS__('agent://run-event',{conversationId:'fast-control-test',...payload});
    send({type:'controllerStatus',code:'fast_answer_only',content:'Answering without tools'});
    send({type:'textDelta',delta:'The first complete sentence'});
  });
  await expect(reply).toHaveText('The first complete…');
  await page.evaluate(()=>{
    const send=(payload:object)=>(window as any).__EMIT_AGENT_PROGRESS__('agent://run-event',{conversationId:'fast-control-test',...payload});
    send({type:'textDelta',delta:'. Still writing'});
  });
  await expect(reply).toHaveText('The first complete sentence.');
  await stop.click();
  await expect(reply).toHaveCount(0);
});

test('Fast recovery only fills a draft and requires a fresh normal request without replay', async({page})=>{
  await page.addInitScript(()=>{
    localStorage.setItem(JSON.stringify(['nexa.control.previous','cfg-steering','gpt-4.1']),'fast-control-prior');
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({adaptive:true}));
  });
  await page.goto('/chat/conv-steering');
  await page.evaluate(()=>{
    const w=window as any;
    const host=w.__TAURI_INTERNALS__;
    const invoke=host.invoke;
    w.__checkpointCalls=[];
    host.invoke=(cmd:string,args:any,options:any)=>{
      if(cmd==='fast_bar_checkpoint_cmd'){
        w.__checkpointData=args;
        return Promise.resolve({request:'Previous fixture task',views:2,delivered:1,uncertain:true});
      }
      if(cmd==='agent_chat_cmd')w.__checkpointCalls.push(args.request);
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  await panel.getByRole('button',{name:'Continue previous task'}).click();
  const field=panel.getByRole('textbox');
  await expect(field).toHaveValue(/Previous fixture task/);
  await expect(field).toHaveValue(/Check without repeating/);
  await expect(field).toHaveValue(/"Previous fixture task"/);
  expect(await page.evaluate(()=>(window as any).__checkpointData)).toMatchObject({workspace:'fast-control-prior',model:'gpt-4.1',connectionId:'cfg-steering'});
  expect(await page.evaluate(()=>(window as any).__checkpointCalls)).toEqual([]);
  await field.press('End');
  await field.pressSequentially(' Verify the current screen.');
  await expect(panel.locator('.cu-plan')).toHaveCount(0);
  await field.press('Enter');
  await expect.poll(()=>page.evaluate(()=>(window as any).__checkpointCalls)).toHaveLength(1);
  const fresh=await page.evaluate(()=>(window as any).__checkpointCalls[0]);
  expect(fresh).toMatchObject({
    conversationId:'fast-control-test',executionMode:'normal',userArtifacts:{computerUseFast:true,computerUseAdaptive:true}
  });
  expect(fresh.userArtifacts).not.toHaveProperty('computerUseTicket');
  expect(fresh.resumeCheckpointId).toBeFalsy();
  expect(fresh.retryFromMessageId).toBeFalsy();
});

for (const late of [false,true]) {
  test('Fast keeps a new task actionable when a review draft is '+(late?'late':'cleared'), async({page})=>{
    await page.addInitScript(()=>{
      localStorage.setItem(JSON.stringify(['nexa.control.previous','cfg-steering','gpt-4.1']),'fast-control-prior');
    });
    await page.goto('/chat/conv-steering');
    await page.evaluate(()=>{
      const w=window as any;
      const host=w.__TAURI_INTERNALS__;
      const invoke=host.invoke;
      host.invoke=(cmd:string,args:any,options:any)=>{
        if(cmd==='fast_bar_checkpoint_cmd')return new Promise(resolve=>{
          w.__resolveReview=()=>resolve({request:'Old review',views:2,delivered:1,uncertain:true});
        });
        if(cmd==='agent_chat_cmd')w.__newTask=args.request;
        return invoke(cmd,args,options);
      };
    });
    await page.getByTestId('open-computer-use-panel').click();
    const panel=page.getByTestId('computer-use-panel');
    const field=panel.getByRole('textbox');
    const text='能打开我们的taskbar吗?';
    await panel.getByRole('button',{name:'Continue previous task'}).click();
    await expect.poll(()=>page.evaluate(()=>!!(window as any).__resolveReview)).toBe(true);
    if(late)await field.fill(text);
    await page.evaluate(()=>(window as any).__resolveReview());
    if(!late){
      await expect(field).toHaveValue(/Old review/);
      await field.clear();
      await field.fill(text);
    }
    await expect(field).toHaveValue(text);
    await expect(panel.locator('.cu-plan')).toHaveCount(0);
    await field.press('Enter');
    await expect.poll(()=>page.evaluate(()=>(window as any).__newTask)).toMatchObject({
      message:text,executionMode:'normal',userArtifacts:{computerUseFast:true},
    });
  });
}

test('Fast control access fences voice tickets and project IDs across surface changes',async({page})=>{
  await page.goto('/chat/conv-steering');
  await page.evaluate(()=>{
    const w=window as any;
    const invoke=w.__TAURI_INTERNALS__.invoke;
    w.surfaceCalls={requests:[],workspaces:[]};
    w.__TAURI_INTERNALS__.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='create_fast_workspace_cmd'){
        w.surfaceCalls.workspaces.push(args);
        return 'fast-control-scope-'+w.surfaceCalls.workspaces.length;
      }
      if(cmd==='agent_chat_cmd'){
        w.surfaceCalls.requests.push(args.request);
        const id=args.request.conversationId;
        return {sessionId:id,runId:'run-'+id,turnId:'turn-'+id,state:'starting'};
      }
      return invoke(cmd,args,options);
    };
  });
  const select = (mode:string, project:string) => page.evaluate(({mode,project})=>{
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({
      surfaceMode:mode, surfaceProjectId:project, autoSend:false, instructions:'',
      realtime:{connectionId:'rt',protocol:'openAiRealtime',model:'real-voice'},
    }));
    window.dispatchEvent(new Event('nexa:fast-preferences'));
  },{mode,project});
  const snapshot = () => page.evaluate(()=>(window as any).surfaceCalls);
  await select('tools','project-a');
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  const input=panel.getByRole('textbox');
  for(const [index,[mode,project]] of [['tools','project-a'],['tools','project-b'],['screen','project-b'],['auto','project-b'],['auto','']].entries()){
    if(index) {
      await select(mode,project);
      await expect(panel.getByRole('button',{name:'Stop current action'})).toHaveCount(0);
    }
    await input.fill('Inspect the request '+index);
    await input.press('Enter');
    await expect.poll(async()=>(await snapshot()).requests.length).toBe(index+1);
    await expect(input).toHaveValue('');
    const {requests,workspaces}=await snapshot();
    const realtimeAllowed = mode === 'auto' && !project;
    expect(requests[index].userArtifacts.computerUseSurface).toEqual(realtimeAllowed ? undefined : {mode,...(mode!=='screen'?{projectId:project}:{})});
    expect(workspaces).toHaveLength(index+1);
    expect(workspaces[index].voice).toEqual(realtimeAllowed ? expect.objectContaining({model:'real-voice'}) : null);
    expect(new Set(workspaces.map((item:any)=>item.epoch)).size).toBe(index+1);
  }
  const chat=page.getByTestId('chat-input-textarea');
  await chat.fill('Ordinary chat');
  await chat.press('Enter');
  await expect.poll(async()=>(await snapshot()).requests.length).toBe(6);
  expect((await snapshot()).requests.at(-1).userArtifacts?.computerUseSurface).toBeUndefined();
});

if (process.env.NEXA_PAIRED_WORKFLOW === '1') registerWorkflowTrials(test);

for (const outcome of ['manual','direct','complete','cancel','nativeClose','rotate','resume','retry','rebind','lookup'] as const) {
  test('Fast interactive workflow requires approval and follows the native scheduler to '+outcome, async ({page})=>{
    await page.addInitScript(()=>localStorage.setItem('e2e-title-once','1'));
    if(outcome==='rebind')await page.addInitScript(()=>{
      localStorage.setItem(JSON.stringify(['nexa.control.previous','cfg-steering','gpt-4.1']),'fast-control-test');
    });
    await page.goto('/chat/conv-steering');
    await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
    await page.evaluate(async ending=>{
      const w=window as any;
      w.isTauri=true;
      Object.defineProperty(navigator,'platform',{configurable:true,value:'Win32'});
      const path='/e2e/fixtures/control-workflow-panel.tsx';
      const render=(await import(/* @vite-ignore */ path)).panelRenderer();
      const host=w.__TAURI_INTERNALS__;
      const invoke=host.invoke;
      const state=w.__controlTask={requests:[] as any[],commands:[] as any[],post:null as any,view:null as any};
      const id='host-grant';
      host.invoke=async(cmd:string,args:any,options:any)=>{
        if(cmd==='sync_computer_use_panel_cmd'){
          if(args.actions)state.post=args.actions.onmessage;
          state.view=args.view;
          render(args.view,state.post);
          return true;
        }
        if(cmd==='fit_computer_use_panel_cmd')return;
        if(ending==='rebind' && cmd==='fast_bar_checkpoint_cmd')
          return {request:'click History; scroll down',delivered:1,remaining:1,uncertain:false,workflowId:id,recoveryKey:'from-checkpoint'};
        if(ending==='rebind' && cmd==='create_fast_workspace_cmd')throw new Error('must reuse original workspace');
        if(cmd==='fast_control_workflow_cmd'){
          const c=args.command;
          state.commands.push(c);
          if(c.workspace!=='fast-control-test'||c.owner!==state.view.owner||c.epoch!==state.view.data.epoch)
            throw new Error('workflow binding lost');
          if(c.action==='approve'&&c.approved)return {id,state:'queued',remaining:3,ticket:'first',
            ...(ending==='cancel' && {matchedSteps:0,totalSteps:2})};
          if(c.id!==id)throw new Error('wrong grant');
          if(c.action==='progress'&&ending==='cancel')return {id,state:'running',remaining:3,matchedSteps:1,totalSteps:2};
          if(ending==='rebind'){
            if(c.action==='rebind'&&c.approved&&c.message==='from-checkpoint')return {id,state:'ready',remaining:1,ticket:'fresh'};
            if(c.action==='poll')return {id,state:'done',remaining:1};
            throw new Error('unexpected recovery action');
          }
          if(c.action==='pause')return {id,state:'paused',remaining:3,reason:'paused'};
          if(c.action==='cancel')return {id,state:'cancelled',remaining:3};
          if(c.action==='poll'&&state.requests.length===1&&['resume','retry'].includes(ending))
            return {id,state:'paused',remaining:3,reason:ending==='retry'?'no_progress':'paused'};
          if((c.action==='resume'||c.action==='retry')&&c.approved||c.action==='poll'&&state.requests.length===1)
            return {id,state:'ready',remaining:2,ticket:'second'};
          return {id,state:'done',remaining:2};
        }
        if(cmd==='agent_chat_cmd'){
          if (state.requests.length && args.request.userArtifacts?.computerUseWorkflowTicket === 'second') {
            w.__continuedFrom = {busy:state.view.data.busy,id:state.view.data.runId};
          }
          state.requests.push(args.request);
          if(['cancel','nativeClose','rotate'].includes(ending))return {sessionId:'fast-control-test',runId:'workflow-first',turnId:'turn-first',state:'running'};
        }
        return invoke(cmd,args,options);
      };
    },outcome);
    await page.getByTestId('open-computer-use-panel').click();
    const bar=page.getByTestId('computer-use-panel');
    const editor=bar.getByRole('textbox');
    const openTaskPanel=async()=>{
      await bar.locator('.cu-avatar').click({button:'right'});
      await bar.getByTestId('fast-task-tools').click();
      await expect(bar.getByTestId('fast-task-controls')).toBeVisible();
    };
    await expect(bar.locator('.cu-bar .lucide-workflow')).toHaveCount(0);
    await expect(bar.getByTestId('fast-task-tools')).toHaveCount(0);
    await expect(bar.getByTestId('fast-task-controls')).toHaveCount(0);
    if(outcome==='rebind'){
      await bar.getByRole('button',{name:'Continue previous task'}).click();
      await expect(editor).toHaveValue(/scroll down/);
      await editor.press('Enter');
      expect(await page.evaluate(()=>(window as any).__controlTask.commands)).toEqual([]);
      await bar.getByTestId('fast-task-rebind').click();
      await expect(bar.getByTestId('fast-task-status')).toContainText(/completed/i);
      const requests=await page.evaluate(()=>(window as any).__controlTask.requests);
      expect(requests).toHaveLength(1);
      expect(requests[0]).toMatchObject({conversationId:'fast-control-test',message:'continue',userArtifacts:{computerUseWorkflowTicket:'fresh'}});
      expect(JSON.stringify(requests)).not.toContain('from-checkpoint');
      return;
    }else if(outcome==='lookup'){
      const objective='打开阿里云控制台，找到 Token Plan，查看剩余额度并用方框标出数字';
      await openTaskPanel();
      await bar.getByTestId('fast-task-opt-in').check();
      await editor.fill(objective);
      await editor.press('Enter');
      await expect(bar.getByTestId('fast-lookup-hint')).toContainText('may switch windows');
      await expect(bar.getByTestId('fast-task-confirm')).toHaveCount(0);
      expect(await page.evaluate(()=>(window as any).__controlTask.requests)).toEqual([]);
      await bar.getByTestId('fast-lookup-send').click();
      await expect.poll(()=>page.evaluate(()=>(window as any).__controlTask.requests.length)).toBe(1);
      const [request]=await page.evaluate(()=>(window as any).__controlTask.requests);
      expect(request).toMatchObject({conversationId:'fast-control-test',message:objective,
        userArtifacts:{kind:'fastComputerUse',computerUseFast:true}});
      expect(request.userArtifacts.computerUseWorkflowTicket).toBeUndefined();
      expect(await page.evaluate(()=>(window as any).__controlTask.commands)).toEqual([]);
      return;
    }else if(outcome==='direct'){
      await editor.fill('click History; click Send');
      await expect(bar.getByTestId('fast-task-direct')).toHaveCount(0);
      await editor.fill('先点历史记录再点五月再向下滚动');
      await expect(bar.getByTestId('fast-task-controls')).toHaveCount(0);
      await editor.fill('点击历史记录，然后等我确认');
      await expect(bar.getByTestId('fast-task-direct')).toHaveCount(0);
      await editor.fill('click History; scroll down');
      await expect(bar.getByTestId('fast-task-controls')).toHaveCount(0);
      await openTaskPanel();
      await expect(bar.getByTestId('fast-task-direct')).toBeVisible();
      expect(await page.evaluate(()=>(window as any).__controlTask.commands)).toEqual([]);
      await bar.getByTestId('fast-task-direct').click();
    }else{
      if(outcome!=='manual'){
        await openTaskPanel();
        const opt=bar.getByTestId('fast-task-opt-in');
        await expect(opt).not.toBeChecked();
        await opt.check();
      }
      await editor.fill('click History; scroll down');
      if(outcome==='manual')await expect(bar.getByTestId('fast-task-controls')).toHaveCount(0);
      await editor.press('Enter');
    }
    if(outcome==='manual'){
      await page.waitForFunction(()=>(window as any).__controlTask.requests.length===1);
      // Observe two complete scheduler intervals after the terminal packet.
      await page.waitForFunction(()=>(window as any).__controlTask.view?.data.busy===false);
      await page.waitForTimeout(1100);
      const result=await page.evaluate(()=>{
        const state=(window as any).__controlTask;
        return {commands:state.commands.length,requests:state.requests.map((r:any)=>r.message)};
      });
      expect(result).toEqual({commands:0,requests:['click History; scroll down']});
      console.log('workflow fixture manual, one request, zero automatic continuations');
      return;
    }
    if(outcome!=='direct'){
      await expect(bar.getByTestId('fast-task-confirm')).toBeVisible();
      expect(await page.evaluate(()=>(window as any).__controlTask.commands)).toEqual([]);
      await bar.getByTestId('fast-task-confirm').click();
    }
    const read=()=>page.evaluate(()=>{
      const state=(window as any).__controlTask;
      return {state:state.view?.data.workflow?.state,commands:state.commands.map((c:any)=>c.action),
        requests:state.requests.map((r:any)=>[r.message,r.userArtifacts.computerUseWorkflowTicket])};
    });
    await expect.poll(async()=>(await read()).requests[0]).toEqual(['click History; scroll down','first']);
    if(outcome==='nativeClose'||outcome==='rotate'){
      await expect.poll(async()=>(await read()).state).toBe('running');
      await page.evaluate(ending=>{
        const state=(window as any).__controlTask;
          if(ending==='nativeClose')state.post({kind:'nativeClose'});
        else{
          localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({surfaceMode:'screen',instructions:''}));
          window.dispatchEvent(new Event('nexa:fast-preferences'));
        }
      },outcome);
      await expect.poll(async()=>(await read()).commands).toContain('cancel');
      expect((await read()).requests).toHaveLength(1);
    }else if(outcome==='cancel'){
      const status=bar.getByTestId('fast-task-status');
      await expect(status).toContainText('1/2');
      expect((await read()).requests).toHaveLength(1);
      await status.getByRole('button',{name:/pause/i}).click();
      await expect(status.getByRole('button',{name:/resume/i})).toBeVisible();
      await status.getByRole('button',{name:/stop/i}).click();
      await expect.poll(async()=>(await read()).state).toBe('cancelled');
      expect((await read()).commands.filter((command:string)=>command!=='progress')).toEqual(['approve','pause','cancel']);
      expect((await read()).requests).toHaveLength(1);
    }else{
      if(outcome==='retry'||outcome==='resume'){
        const button=bar.getByTestId('fast-task-status').getByRole('button',{name:outcome==='retry'?/retry/i:/resume/i});
        await expect(button).toBeVisible();
        expect((await read()).requests).toHaveLength(1);
        await button.click();
        await expect.poll(async()=>(await read()).commands).toContain(outcome);
      }
      await expect.poll(async()=>(await read()).state).toBe('done');
      expect((await read()).requests).toEqual([['click History; scroll down','first'],['continue','second']]);
      if(outcome==='complete'){
        expect(await page.evaluate(()=>(window as any).__continuedFrom)).toEqual({busy:true,id:'host-grant'});
        console.log('workflow fixture approved, two requests, one automatic continuation');
      }
    }
  });
}

test('Fast panel sends a dedicated control request even without custom instructions', async ({page}) => {
  await page.goto('/chat/conv-steering');
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const invoke = host.invoke;
    host.invoke = (cmd:string, args:any, options:any) => {
      if (cmd === 'agent_chat_cmd') (window as any).__panelRequest = args.request;
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const input = page.getByTestId('computer-use-panel').getByRole('textbox');
  await input.fill('Click the first visible video thumbnail');
  await input.press('Enter');
  await expect.poll(() => page.evaluate(() => !!(window as any).__panelRequest)).toBe(true);
  const request = await page.evaluate(() => (window as any).__panelRequest);
  expect(request.userArtifacts?.computerUseFast).toBe(true);
  expect(request.userArtifacts.computerUseModelReasoning).toBeUndefined();
  expect(request).toMatchObject({executionMode:'normal',powerMode:'standard',collaborationMode:'direct',orchestrationProfile:'balanced'});
  await expect(page.getByTestId('followup-suggestions')).toHaveCount(0);
});

test('Fast rapid reply is limited to the measured automatic connection and can be disabled', async({page})=>{
  await page.goto('/chat/conv-steering');
  await page.evaluate(()=>{
    const w=window as any;
    const native=w.__TAURI_INTERNALS__;
    const invoke=native.invoke;
    w.__speedRequests=[];
    w.__speedUrl='https://token-plan.cn-beijing.maas.aliyuncs.com/v1';
    native.invoke=async (cmd:string,args:any,opts:any)=>{
      if(cmd==='agent_chat_cmd')w.__speedRequests.push(args.request);
      const value=await invoke(cmd,args,opts);
      if(cmd==='list_agent_configs_cmd')return value.map((c:any)=>({...c,baseUrl:w.__speedUrl,model:'qwen4-max',provider:'qwen'}));
      return value;
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  await panel.getByRole('textbox').fill('什么是光合作用？');
  await panel.getByRole('textbox').press('Enter');
  await expect.poll(()=>page.evaluate(()=>(window as any).__speedRequests[0]?.userArtifacts?.computerUseRapidReply)).toBe(true);
  const request=await page.evaluate(()=>(window as any).__speedRequests[0]);
  expect(request.userArtifacts.computerUseModel).toBeUndefined();
  expect(request.agentConfigId).toEqual('cfg-steering');
  await panel.getByRole('button',{name:'Stop current action'}).click();
  await page.evaluate(()=>{
    localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({rapidReply:false}));
    window.dispatchEvent(new Event('nexa:fast-preferences'));
  });
  await panel.getByRole('textbox').fill('什么是白噪声？');
  await panel.getByRole('textbox').press('Enter');
  await expect.poll(()=>page.evaluate(()=>(window as any).__speedRequests.length)).toBe(2);
  expect(await page.evaluate(()=>(window as any).__speedRequests[1].userArtifacts.computerUseRapidReply)).toBeUndefined();
});

test('Fast bar uses the selected Pet independently of the standalone window and supports pet controls', async ({page},info)=>{
  await page.goto('/chat/conv-steering');
  await page.evaluate(()=>{
    const w=window as any;
    const invoke=w.__TAURI_INTERNALS__.invoke;
    const pet={enabled:false,selectedPetId:'builtin:pico',animationFpsCap:16,reducedMotion:false,idleActions:true};
    w.__petChanges=[];
    w.__TAURI_INTERNALS__.invoke=async (cmd:string,params:any,options:any)=>{
      if(cmd==='get_companion_settings_cmd')return {...pet};
      if(cmd==='scan_companion_packs_cmd')return {packs:[],errors:[]};
      if(cmd==='update_companion_settings_cmd'){
        w.__petChanges.push(params.patch);Object.assign(pet,params.patch);return {...pet};
      }
      if(cmd==='show_companion_cmd'){w.__petChanges.push('show');return;}
      return invoke(cmd,params,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  const avatar=panel.locator('.cu-avatar');
  const pet=avatar.locator('.cu-pet');
  await expect(pet).toHaveAttribute('aria-label','Pico');
  expect((await pet.boundingBox())!.width).toBe(64);
  expect((await panel.boundingBox())!.y).toBe(62);
  const pill=panel.locator('.cu-shell');
  const pos=(await avatar.boundingBox())!;
  const frame=(await pill.boundingBox())!;
  expect(Math.abs(pos.x+pos.width/2-frame.x-frame.width/2)).toBeLessThan(1);
  expect(pos.y+pos.height).toBeLessThanOrEqual(frame.y+1);
  expect(frame.height).toBeLessThanOrEqual(48);
  const textbox=panel.getByRole('textbox');
  await textbox.fill('Highlight the precise position of the requested control in the editor');
  await expect.poll(async()=> (await pill.boundingBox())!.width).toBeGreaterThan(frame.width+80);
  expect(Math.abs((await avatar.boundingBox())!.x-pos.x)).toBeLessThan(1);
  await textbox.fill('Keep me');
  await panel.screenshot({path:info.outputPath('pet-pico.png')});
  await avatar.click({button:'right'});
  const actions=panel.getByRole('group',{name:'Pet actions'});
  await expect(actions).toBeVisible();
  await actions.getByRole('button',{name:'Next pet'}).click();
  await expect(pet).toHaveAttribute('aria-label','Miso');
  await avatar.press('Shift+F10');
  await actions.getByRole('button',{name:'Enable desktop pet'}).click();
  await expect.poll(()=>page.evaluate(()=>(window as any).__petChanges)).toEqual([{selectedPetId:'builtin:miso'},{enabled:true},'show']);
  await avatar.click({button:'right'});
  await actions.getByRole('button',{name:'Pet',exact:true}).click();
  await expect(pet).toHaveAttribute('data-animation','beingPetted');
  const box=(await avatar.boundingBox())!;
  await page.mouse.move(box.x+18,box.y+22);
  await page.mouse.down();
  await page.mouse.move(box.x+104,box.y+76,{steps:6});
  await page.mouse.up();
  expect((await panel.boundingBox())!.y).toBeGreaterThan(98);
  await page.getByTestId('open-computer-use-panel').click();
  await expect(panel).toHaveAttribute('data-collapsed','true');
  await avatar.click();
  await expect(panel.getByRole('textbox')).toHaveValue('Keep me');
  expect(await page.evaluate(()=>(window as any).__STEERING_E2E__.chatMessages)).toEqual([]);
});

test('Fast bar honors an explicit pet opt-out without losing its drag grip',async({page})=>{
  await page.addInitScript(()=>localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({pet:false})));
  await page.goto('/chat/conv-steering');
  await page.getByTestId('open-computer-use-panel').click();
  const bar=page.getByTestId('computer-use-panel');
  await expect(bar.locator('.cu-avatar .nexa-logo-mark')).toBeVisible();
  await expect(bar.locator('.cu-pet')).toHaveCount(0);
});

test('Computer Use steers the active command without touching the composer or showing chat UI', async ({ page }, info) => {
  await page.addInitScript(() => localStorage.setItem('nexa.computerUse.preferences',JSON.stringify({pet:true})));
  await page.goto('/chat/conv-steering');
  const draft = page.getByRole('textbox', {name:'Type a message...',exact:true});
  await draft.fill('Keep this private draft');
  await page.getByTestId('open-computer-use-panel').click();
  const panel = page.getByTestId('computer-use-panel');
  const input = panel.getByRole('textbox');
  await expect(input).toBeFocused();
  await expect(panel.getByLabel('Miso')).toHaveAttribute('data-animation','idle');
  await panel.screenshot({path:info.outputPath('pet-idle.png')});
  await input.fill('Show me where to open the calendar');
  await input.press('Enter');
  await expect.poll(() => page.evaluate(() => (window as any).__STEERING_E2E__.chatMessages)).toEqual(['Show me where to open the calendar']);
  await expect(input).toHaveValue('');
  await input.fill('Highlight it without clicking');
  await panel.getByRole('button', {name:'Send',exact:true}).click();
  await expect(panel.getByTestId('computer-use-reply')).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => (window as any).__STEERING_E2E__.steerCalls)).toEqual([
    {conversationId:'fast-control-test',message:'Highlight it without clicking'},
  ]);
  await expect(draft).toHaveText('Keep this private draft');
  await input.fill('Keep this next request');
  await expect(panel).toBeInViewport({ratio: 1});
  expect((await panel.boundingBox())?.y).toBeLessThan(100);
  await page.screenshot({path:info.outputPath('computer-use-panel.png')});
  await page.getByTestId('open-computer-use-panel').click();
  await expect(panel).toHaveAttribute('data-collapsed','true');
  await panel.screenshot({path:info.outputPath('pet-collapsed.png')});
  await page.getByTestId('open-computer-use-panel').click();
  await expect(input).toHaveValue('Keep this next request');
  await expect(page.getByTestId('followup-suggestions')).toHaveCount(0);
  await expect(panel.getByTestId('computer-use-reply')).toHaveCount(0);
  await page.setViewportSize({width:360,height:680});
  await expect(panel.getByRole('button', {name:/chat|screen|attach|live|voice chat/i})).toHaveCount(0);
  expect(await panel.evaluate(node=>node.scrollWidth <= node.clientWidth)).toBe(true);
  await panel.screenshot({path:info.outputPath('pet-narrow.png')});
  await expect(page.getByTestId('chat-duplex-control').locator('dialog')).toHaveCount(0);
});

test('Fast bar has no screen sharing, attachment or chat actions and keeps control preferences', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('nexa.computerUse.preferences',
    JSON.stringify({instructions:'Confirm before sharing.', useModelReasoning:true, observeForeground:true,
      fastModel:{connectionId:'dedicated',provider:'deep_seek',providerEndpointId:'text:deepseek',model:'deepseek-flash'}})));
  await page.goto('/chat/conv-steering');
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const invoke = host.invoke;
    host.invoke = (cmd:string, args:any, options:any) => {
      if (cmd === 'agent_chat_cmd') (window as any).__command = args.request;
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel = page.getByTestId('computer-use-panel');
  await expect(panel.getByRole('textbox')).toBeFocused();
  await expect(panel.getByRole('button',{name:/screen|chat|more options|live|attach/i})).toHaveCount(0);
  await panel.getByRole('textbox').fill('Open Calendar');
  await panel.getByRole('textbox').press('Enter');
  await expect.poll(() => page.evaluate(() => (window as any).__command?.userArtifacts)).toMatchObject({
    computerUseFast:true,computerUseModelReasoning:true,computerUseInstructions:'Confirm before sharing.',
    computerUseModel:{connectionId:'dedicated',model:'deepseek-flash'},
  });
  expect(await page.evaluate(() => (window as any).__command.userArtifacts)).not.toHaveProperty('computerUseObserveForeground');
  expect(await page.evaluate(() => (window as any).__command.attachments)).toEqual([]);
});

test('Stop during the first panel request cancels creation or its exact launch and preserves both drafts', async ({page}) => {
  await page.goto('/chat');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Keep my main text');
  await page.evaluate(() => {
    const w = window as any;
    const host = w.__TAURI_INTERNALS__;
    const original = host.invoke;
    const db = w.__firstLaunch = {created:0,deleted:[],key:'',requests:0};
    host.invoke = async (cmd:string, args:any, options:any) => {
      if (cmd === 'create_fast_workspace_cmd') {
        db.created++;
        if (db.created === 1) await new Promise<void>(resolve => {db.release = resolve;});
        return 'fresh-'+db.created;
      }
      if (cmd === 'delete_conversation_cmd') { db.deleted.push(args.id); return null; }
      if (cmd === 'agent_chat_cmd') {
        db.requests++;
        db.key = args.request.idempotencyKey;
        if ('signal' in args.request || 'onConversationAllocated' in args.request) throw Error('local state crossed IPC');
        await new Promise<void>(resolve => {db.release = resolve;});
        return {sessionId:'fresh-2',turnId:'turn-2',runId:'run-2',state:'starting'};
      }
      if (cmd === 'get_conversation_cmd' && args.id === 'fresh-2') return [{...(await original('list_conversations_cmd',{}))[0],id:'fresh-2'},[]];
      return original(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel = page.getByTestId('computer-use-panel');
  const field = panel.getByRole('textbox');
  await field.fill('Read this surface');
  const stop = panel.getByRole('button',{name:'Stop current action'});
  const release = () => page.evaluate(() => (window as any).__firstLaunch.release());
  await field.press('Enter');
  await expect.poll(()=>page.evaluate(() => (window as any).__firstLaunch.created)).toBe(1);
  await stop.click();
  await expect(field).toHaveValue('Read this surface');
  // Retry while the first allocation is still awaiting its IPC reply.
  await field.press('Enter');
  await expect(stop).toBeVisible();
  expect(await page.evaluate(()=>(window as any).__firstLaunch.created)).toBe(1);
  await release();
  await expect.poll(()=>page.evaluate(() => (window as any).__firstLaunch.deleted)).toEqual(['fresh-1']);
  await expect.poll(()=>page.evaluate(() => (window as any).__firstLaunch.key)).toBeTruthy();
  expect(await page.evaluate(()=>(window as any).__firstLaunch.created)).toBe(2);
  await stop.click();
  const key = await page.evaluate(() => (window as any).__firstLaunch.key);
  await expect.poll(()=>page.evaluate(() => (window as any).__STEERING_E2E__.stops)).toEqual([
    {conversationId:'fresh-2',target:{idempotencyKey:key}},
  ]);
  await release();
  await expect(page).toHaveURL(/\/chat$/);
  await expect(field).toHaveValue('Read this surface');
  await expect(input).toHaveText('Keep my main text');
  expect(await page.evaluate(() => (window as any).__firstLaunch.requests)).toBe(1);
});

test('native panel rejects an expired transcript and honors a Stop sent just before launch acknowledgement', async ({page}) => {
  await page.goto('/chat/conv-steering');
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  await page.evaluate(() => {
    const w = window as any;
    w.isTauri = true;
    const original = w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke = async (cmd:string,args:any,options:any) => {
      if (cmd === 'sync_computer_use_panel_cmd') {
        if (args.actions) w.__sendAction = args.actions.onmessage;
        w.__view = args.view;
        return true;
      }
      if (cmd === 'agent_chat_cmd') {
        w.__STEERING_E2E__.chatMessages.push(args.request.message);
        return {sessionId:'fast-control-test',turnId:'accepted',runId:'just-started',state:'starting'};
      }
      return original(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  await page.waitForFunction(()=>!!(window as any).__view?.data.canSend);
  const post = (action:Record<string,unknown>) => page.evaluate(message=>{
    const w=window as any;
    w.__sendAction({...message,epoch:w.__view.data.epoch});
  },action);
  await post({kind:'submit',id:'expired',recordingId:'abandoned',text:'This was never armed'});
  await page.waitForFunction(()=>(window as any).__view?.data.response?.id==='expired');
  expect(await page.evaluate(()=>(window as any).__view.data.response.accepted)).toBe(false);
  await post({kind:'submit',id:'issued',text:'Click Calendar'});
  await page.waitForFunction(()=>(window as any).__view?.data.response?.id==='issued');
  await post({kind:'stop',launchId:'issued'});
  await expect.poll(()=>page.evaluate(()=>(window as any).__STEERING_E2E__.stops)).toEqual([
    {conversationId:'fast-control-test',target:{runId:'just-started'}},
  ]);
  expect(await page.evaluate(()=>(window as any).__STEERING_E2E__.chatMessages)).toEqual(['Click Calendar']);
});

test('immediate Retry after Stop waits for the exact durable prompt even when the text repeats', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('e2e-steering-retry', '1');
    localStorage.setItem('e2e-external-progress', '1');
  });
  await page.goto('/chat/conv-steering');
  await expect(page.getByText('Persisted answer before retry.')).toBeVisible();
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const invoke = host.invoke;
    const state = (window as any).__STEERING_E2E__;
    const gate = new Promise<void>(resolve => { state.releaseTail = resolve; });
    let stopped = false;
    host.invoke = async (cmd:string, args:any) => {
      if (cmd === 'agent_stop_cmd') stopped = true;
      const result = await invoke(cmd, args);
      if (cmd === 'agent_chat_cmd' && !args.request.retryFromMessageId) {
        return {sessionId:'conv-steering',turnId:'fresh-turn',runId:'fresh-run',state:'starting'};
      }
      if (cmd === 'get_conversation_timeline_page_cmd' && stopped) {
        const prompt = result.messages.at(-1);
        state.durableId = prompt.id;
        result.turns = [{id:'fresh-turn',conversationId:'conv-steering',userMessageId:prompt.id,status:'paused'}];
        result.entries = [{anchor:result.newestCursor,turnId:'fresh-turn',hasDetails:false,detailRevision:'paused-1'}];
        await gate;
      }
      return result;
    };
  });
  await page.getByTestId('chat-input-textarea').fill('Persisted retry prompt');
  await page.getByTestId('chat-send').click();
  await page.getByTestId('chat-stop').click();
  await page.waitForFunction(() => !!(window as any).__STEERING_E2E__.durableId);
  const prompts = page.getByLabel('User message').filter({hasText:'Persisted retry prompt'});
  await expect(prompts).toHaveCount(2);
  await prompts.last().hover();
  await page.getByRole('button', {name:'Retry',exact:true}).last().click();
  const id = await page.evaluate(() => {
    const state = (window as any).__STEERING_E2E__;
    state.releaseTail();
    return state.durableId;
  });
  expect(id).not.toBe('m-retry-user');
  await expect.poll(() => page.evaluate(() => (window as any).__STEERING_E2E__.retryRequests)).toMatchObject([{
    retryFromMessageId:id, retryExpectedTail:{userMessageId:id,turnId:'fresh-turn',detailRevision:'paused-1'},
  }]);
});

test('retry of a paused answer uses the original prompt without resuming the checkpoint', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('e2e-paused-hydration', '1'));
  await page.goto('/chat/conv-steering');
  await expect(page.getByText('Partial durable answer before pause')).toBeVisible();
  await expect(page.getByTestId('chat-send')).toHaveAccessibleName('Resume task');
  await page.getByRole('button', { name: 'Retry', exact: true }).first().click();
  await expect.poll(() => page.evaluate(() => (window as any).__STEERING_E2E__)).toMatchObject({
    resumeRequests: [],
    chatMessages: ['Continue this task after a durable pause'],
    retryFromMessageIds: ['m-paused-user'],
    retryRequests: [{ executionMode: 'plan', retryExpectedTail: { userMessageId:'m-paused-user' } }],
  });
  await expect(page.getByText('Partial durable answer before pause')).toHaveCount(0);
  await expect(page.getByTestId('chat-stop')).toBeEnabled();
});

test('reload preserves partial output and resumes with the send button without a typed continuation', async ({ page }, testInfo) => {
  await page.addInitScript(() => {
    localStorage.setItem('e2e-paused-hydration', '1');
  });
  await page.goto('/chat/conv-steering');

  await expect(page.getByText('Partial durable answer before pause')).toBeVisible();
  const send = page.getByTestId('chat-send');
  await expect(send).toHaveAccessibleName('Resume task');
  await expect(send).toBeEnabled();
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('An unsent draft');
  await expect(send).toHaveAccessibleName('Send');
  await input.clear();
  await expect(send).toHaveAccessibleName('Resume task');
  await page.reload();
  await expect(send).toHaveAccessibleName('Resume task');
  await page.screenshot({ path: testInfo.outputPath('resume-send-button.png') });
  await input.press('Enter');
  await input.press('Enter');
  await expect.poll(() => page.evaluate(() => (window as any).__STEERING_E2E__.resumeRequests.length)).toBe(1);
  const request = await page.evaluate(() => (window as any).__STEERING_E2E__.resumeRequests[0]);
  expect(request.resumeCheckpointId).toBe('checkpoint-paused-hydration');
  expect(request).toMatchObject({
    powerMode:'nexus', collaborationMode:'mixtureOfAgents', moaPreset:'custom',
    moaRoles:{analyst:{connectionId:'cfg-1',provider:'open_ai',model:'reviewer'}},
  });
  expect(request).not.toHaveProperty('continuationUserMessageId');
  expect(request.idempotencyKey).toBe('task-resume:checkpoint-paused-hydration');
  expect(request.message).toContain('durable checkpoint');
});

test('keeps short user message bubbles close to their text width', async ({ page }) => {
  await page.goto('/chat/conv-steering');

  const textbox = page.getByTestId('chat-input-textarea');
  await textbox.fill('继续');
  await page.getByTestId('chat-send').click();

  const bubble = page.getByLabel('User message').filter({ hasText: '继续' }).last();
  await expect(bubble).toBeVisible();

  const metrics = await bubble.evaluate((node) => {
    const rect = node.getBoundingClientRect();
    const text = node.querySelector('span.whitespace-pre-wrap');
    const textRect = text?.getBoundingClientRect();
    return {
      bubbleWidth: rect.width,
      textWidth: textRect?.width ?? 0,
    };
  });

  expect(metrics.bubbleWidth).toBeLessThan(metrics.textWidth + 80);
});

test('sends steering while an agent stream is running without stopping it', async ({ page }) => {
  await page.goto('/chat/conv-steering');

  const textbox = page.getByTestId('chat-input-textarea');
  await textbox.fill('start with a broad answer');
  await page.getByTestId('chat-send').click();

  await page.locator('[data-testid="thinking-trace-toggle"][data-trace-state="active"]').click();
  await expect(page.getByText('Working on the first request.')).toBeVisible();

  await textbox.fill('focus on edge cases instead');
  await page.getByTestId('chat-send').click();

  await expect(page.getByText('Steering', { exact: true })).toBeVisible();
  await expect(page.getByText('focus on edge cases instead')).toBeVisible();
  await expect(page.getByText('Adjusted answer after steering.')).toBeVisible();
  await expect.poll(() => page.evaluate(() => sessionStorage.getItem('steering-history'))).toContain('Adjusted answer after steering.');
  await expect(page.getByText('Initial broad answer', { exact: true })).toBeVisible();
  await expect(page.getByTestId('task-board')).toHaveCount(0);
  await expect(page.getByText('focus on edge cases instead')).toHaveCount(1);
  const steeringBubble = page.getByLabel('Steering message', { exact: true });
  await expect(steeringBubble).toBeVisible();
  await expect(steeringBubble.locator('..').getByRole('button', { name: 'Edit', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Edit', exact: true })).toHaveCount(1);
  const steering = page.getByText('focus on edge cases instead');
  const answer = page.getByText('Adjusted answer after steering.');
  expect((await steering.boundingBox())!.y).toBeLessThan((await answer.boundingBox())!.y);

  const diagnostics = await page.evaluate(() => (window as unknown as {
    __STEERING_E2E__: {
      chatCalls: number;
      stopCalls: number;
      steerCalls: Array<{ conversationId: string; message: string }>;
      titleCalls: string[];
    };
  }).__STEERING_E2E__);

  expect(diagnostics.chatCalls).toBe(1);
  expect(diagnostics.stopCalls).toBe(0);
  expect(diagnostics.steerCalls).toEqual([
    { conversationId: 'conv-steering', message: 'focus on edge cases instead' },
  ]);
  expect(diagnostics.titleCalls).toEqual([]);
  await page.reload();
  await expect(page.getByText('focus on edge cases instead')).toHaveCount(1);
  expect((await page.getByText('focus on edge cases instead').boundingBox())!.y).toBeLessThan((await page.getByText('Adjusted answer after steering.').boundingBox())!.y);
});


test('ACP external agent progress replaces one compact status and keeps cancellation available', async ({ page }, testInfo) => {
  await page.addInitScript(() => localStorage.setItem('e2e-external-progress', '1'));
  await page.goto('/chat/conv-steering');
  await page.getByTestId('chat-input-textarea').fill('Inspect the workspace');
  await page.getByTestId('chat-send').click();
  const progress = page.getByTestId('external-agent-progress');
  for (const [stage, label] of [['starting', 'Starting agent'], ['connecting', 'Connecting to agent'], ['model', 'Preparing session'], ['waiting', 'Waiting for response']]) {
    await page.evaluate(code => (window as any).__EMIT_AGENT_PROGRESS__('agent://run-event', {
      conversationId: 'conv-steering', type: 'controllerStatus', code: `external_agent_${code}`, content: `External agent: ${code}`,
    }), stage);
    await expect(progress).toHaveCount(1);
    await expect(progress).toContainText(label);
    await expect(page.getByTestId('chat-stop')).toBeEnabled();
    if (stage === 'connecting') {
      const input = page.getByTestId('chat-input-textarea');
      const correction = 'Inspect only the build folder';
      await input.fill(correction);
      await page.getByTestId('chat-send').click();
      await expect(page.getByText('Your message is still in the draft. Send it again when the agent is ready.')).toBeVisible();
      await expectDraft(input, correction);
      await expect(page.getByRole('log', { name: 'Chat messages' }).getByText(correction)).toHaveCount(0);
      expect(await page.evaluate(() => (window as any).__STEERING_E2E__.chatCalls)).toBe(1);
      await input.fill('');
    }
  }
  await page.setViewportSize({ width: 760, height: 700 });
  await expect.poll(async () => (await page.getByTestId('chat-history-sidebar').boundingBox())?.width ?? 0).toBe(0);
  await page.screenshot({ path: testInfo.outputPath('external-agent-startup.png') });
  await page.evaluate(() => (window as any).__EMIT_AGENT_PROGRESS__('agent://run-event', {
    conversationId: 'conv-steering', type: 'controllerStatus', code: 'external_agent_network_progress', content: 'Receiving model bytes',
  }));
  await expect(progress).toContainText('Receiving model output');
  await page.evaluate(() => (window as any).__EMIT_AGENT_PROGRESS__('agent://run-event', {
    conversationId: 'conv-steering', type: 'controllerStatus', code: 'external_agent_activity', content: 'Checking project files and the entry script.',
  }));
  await expect(progress).toContainText('Checking project files and the entry script.');
  await page.evaluate(() => (window as any).__EMIT_AGENT_PROGRESS__('agent://run-event', {
    conversationId: 'conv-steering', type: 'controllerStatus', code: 'external_agent_network_progress', content: 'Receiving model bytes',
  }));
  await expect(progress).toContainText('Checking project files and the entry script.');
  await page.evaluate(() => (window as any).__EMIT_AGENT_PROGRESS__('agent://run-event', {
    conversationId: 'conv-steering', type: 'controllerStatus', code: 'external_agent_reasoning_unavailable', content: 'This response does not include a readable reasoning summary.',
  }));
  await expect(page.getByTestId('external-agent-reasoning-unavailable')).toBeVisible();
  await expect(page.getByTestId('chat-stop')).toBeEnabled();
  await page.screenshot({ path: testInfo.outputPath('copilot-opaque-reasoning-progress.png') });
  await page.evaluate(() => (window as any).__EMIT_AGENT_PROGRESS__('agent://run-event', {
    conversationId: 'conv-steering', type: 'thinking', content: 'A readable provider summary arrived.',
  }));
  await expect(page.getByTestId('external-agent-reasoning-unavailable')).toHaveCount(0);
  await page.evaluate(() => (window as any).__EMIT_AGENT_PROGRESS__('agent://run-event', {
    conversationId: 'conv-steering', type: 'controllerStatus', code: 'external_agent_active', content: 'External agent: active',
  }));
  await expect(progress).toHaveCount(0);
  await page.getByTestId('chat-stop').click();
  await expect.poll(() => page.evaluate(() => (window as any).__STEERING_E2E__.stops))
    .toEqual([{ conversationId: 'conv-steering', target: { runId: 'run-conv-steering' } }]);
});

test('Fast local math can paint while the desktop workspace is being created, and Stop clears it', async ({page}) => {
  await page.goto('/chat/conv-steering');
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  await page.evaluate(() => {
    const w = window as any;
    w.isTauri = true;
    const original = w.__TAURI_INTERNALS__.invoke;
    w.__math={ paints:[], sent:0 };
    w.__TAURI_INTERNALS__.invoke = async (cmd:string,args:any,options:any) => {
      if (cmd==='sync_computer_use_panel_cmd') {
        if (args.actions) w.__math.post=args.actions.onmessage;
        w.__math.view=args.view;
        return true;
      }
      if(cmd==='fast_local_answer_cmd')return args.text==='七乘六'?'42':null;
      if(cmd==='fast_pointer_reply_cmd'){w.__math.paints.push(args.text);return;}
      if(cmd==='create_fast_workspace_cmd'){
        await new Promise<void>(resolve=>{w.__math.grant=resolve;});
      }
      if(cmd==='agent_chat_cmd')w.__math.sent++;
      return original(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  await page.waitForFunction(()=>!!(window as any).__math.view?.data.canSend);
  await page.evaluate(()=>{
    const state=(window as any).__math;
    state.post({kind:'submit',id:'exact',text:'七乘六',epoch:state.view.data.epoch});
  });
  await page.waitForFunction(()=>!!(window as any).__math.grant);
  await expect.poll(()=>page.evaluate(()=>(window as any).__math.paints.at(-1))).toBe('42');
  await page.evaluate(()=>{
    const state=(window as any).__math;
    state.post({kind:'stop',launchId:'exact',epoch:state.view.data.epoch});
  });
  await expect.poll(()=>page.evaluate(()=>(window as any).__math.paints.at(-1))).toBe('');
  await page.evaluate(()=>(window as any).__math.grant());
  await expect.poll(()=>page.evaluate(()=>(window as any).__math.sent)).toBe(0);
});

// Mirror the native panel channel. A drawing operation may edit its
// display-local scene only. It never submits or steers an agent request.
test('Fast desktop annotation receipts expose a scoped eraser without reopening the tool menu',async({page})=>{
  await page.goto('/chat/conv-steering');
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  await page.evaluate(async()=>{
    const w=window as any;
    w.isTauri=true;
    Object.defineProperty(navigator,'platform',{configurable:true,value:'Win32'});
    const path='/e2e/fixtures/control-workflow-panel.tsx';
    const render=(await import(/* @vite-ignore */ path)).panelRenderer();
    const host=w.__TAURI_INTERNALS__;
    const invoke=host.invoke;
    const state=w.__mark={post:null as any,view:null as any,cleared:false};
    host.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='sync_computer_use_panel_cmd'){
        if(args.actions)state.post=args.actions.onmessage;
        state.view=args.view;render(state.view,state.post);
        return true;
      }
      if(cmd==='fit_computer_use_panel_cmd')return;
      if(cmd==='annotation_panel_cmd')return {enabled:true,displays:[{index:0,count:1,ids:['amount']}]};
      if(cmd==='dismiss_computer_use_guides_cmd' && args.drawings){
        state.cleared=args.owner===state.view.owner && args.epoch===state.view.data.epoch &&
          args.conversationId==='fast-control-test';
        return;
      }
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  await panel.getByRole('textbox').fill('Check my account and box the remaining balance on screen');
  await panel.getByRole('textbox').press('Enter');
  await expect(panel.getByRole('button',{name:'Stop current action'})).toBeVisible();
  await page.evaluate(()=>{
    const send=(payload:object)=>(window as any).__EMIT_AGENT_PROGRESS__('agent://run-event',{conversationId:'fast-control-test',...payload});
    const run={callId:'mark',toolName:'computer_use',arguments:'{"action":"annotate","target":{"kind":"desktop"},"editCount":1}',
      capabilities:{inputStreaming:'none',renderKind:'generic',readOnly:true,destructive:false,concurrencySafe:false,interruptBehavior:'block',resourceKeys:[]}};
    send({type:'toolCallStart',...run});
    send({type:'toolCallResult',...run,isError:false,content:'ok',artifacts:{data:{status:'guide_shown',frame:9,drawingCount:1}}});
  });
  await page.waitForFunction(()=>(window as any).__mark.view?.data.annotations?.displays[0].count===1);
  await panel.locator('.cu-button:has(.lucide-eraser)').click();
  await page.waitForFunction(()=>(window as any).__mark.cleared && !(window as any).__mark.view.data.annotations);
  await expect(panel.getByTestId('fast-task-controls')).toHaveCount(0);
});

test('Fast drawing controls target the selected display without replaying gestures',async({page})=>{
  await page.addInitScript(()=>localStorage.setItem('e2e-title-once','1'));
  await page.goto('/chat/conv-steering');
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  await page.evaluate(async()=>{
    const w=window as any;
    w.isTauri=true;
    Object.defineProperty(navigator,'platform',{configurable:true,value:'Win32'});
    const path='/e2e/fixtures/control-workflow-panel.tsx';
    const render=(await import(/* @vite-ignore */ path)).panelRenderer();
    const host=w.__TAURI_INTERNALS__;
    const invoke=host.invoke;
    const state=w.__drawTest={actions:[] as string[],messages:0,post:null as any,view:null as any};
    host.invoke=async(cmd:string,args:any,options:any)=>{
      if(cmd==='sync_computer_use_panel_cmd'){
        if(args.actions)state.post=args.actions.onmessage;
        state.view=args.view;render(state.view,state.post);
        return true;
      }
      if(cmd==='fit_computer_use_panel_cmd')return;
      if(cmd==='agent_chat_cmd')state.messages++;
      if(cmd==='annotation_panel_cmd'){
        if(args.workspace!=='fast-control-test'||args.owner!==state.view.owner||args.epoch!==state.view.data.epoch)
          throw new Error('Wrong annotation owner');
        state.actions.push(args.action+'-'+args.displayIndex);
        return {enabled:true,displays:args.action==='dismiss'?[]:[
          {index:0,count:2,ids:['rect','note']},{index:1,count:args.action==='clear'?0:1,ids:['tip']}]};
      }
      return invoke(cmd,args,options);
    };
  });
  await page.getByTestId('open-computer-use-panel').click();
  const panel=page.getByTestId('computer-use-panel');
  const editor=panel.getByRole('textbox');
  await editor.fill('Draw a guide around the visible control');
  await editor.press('Enter');
  await expect(editor).toHaveValue('');
  await panel.locator('.cu-avatar').press('Shift+F10');
  await panel.getByTestId('fast-task-tools').click();
  const controls=panel.getByTestId('fast-task-controls');
  const second=controls.locator('.cu-task-row').filter({hasText:'Display 2'});
  await expect(second).toContainText('Shapes (1)');
  for(const name of ['Undo','Redo','Clear'])await second.getByRole('button',{name,exact:true}).click();
  await expect(second).toContainText('Shapes (0)');
  await controls.getByRole('button',{name:'Clear All'}).click();
  await expect(second).toHaveCount(0);
  expect(await page.evaluate(()=>({actions:(window as any).__drawTest.actions,messages:(window as any).__drawTest.messages})))
    .toEqual({actions:['list-0','undo-1','redo-1','clear-1','dismiss-0'],messages:1});
});
