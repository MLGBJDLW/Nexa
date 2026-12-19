import { expect, test } from './timeline-test';
import { RUN_EVENT_FIXTURE_INIT_SCRIPT } from './run-event-fixture';

test.beforeEach(async ({ page }) => {
  await page.addInitScript({ content: RUN_EVENT_FIXTURE_INIT_SCRIPT });
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');

    type Conversation = {
      id: string;
      title: string;
      provider: string;
      model: string;
      systemPrompt: string;
      createdAt: string;
      updatedAt: string;
    };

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
    const nextId = (prefix: string) => `${prefix}-${Date.now()}-${seq++}`;
    const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value)) as T;

    const conversations: Record<string, Conversation> = {
      'conv-stream-a': {
        id: 'conv-stream-a',
        title: 'Stream A',
        provider: 'open_ai',
        model: 'gpt-4.1',
        systemPrompt: '',
        createdAt: nowIso,
        updatedAt: nowIso,
      },
      'conv-stream-b': {
        id: 'conv-stream-b',
        title: 'Stream B',
        provider: 'open_ai',
        model: 'gpt-4.1',
        systemPrompt: '',
        createdAt: nowIso,
        updatedAt: nowIso,
      },
    };

    const messagesByConversation: Record<string, Message[]> = {
      'conv-stream-a': [],
      'conv-stream-b': [
        {
          id: 'b-user-1',
          conversationId: 'conv-stream-b',
          role: 'user',
          content: 'This is the other chat.',
          toolCallId: null,
          toolCalls: [],
          artifacts: null,
          tokenCount: 0,
          createdAt: nowIso,
          sortOrder: 0,
          thinking: null,
          imageAttachments: null,
        },
      ],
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
          callback({
            event: eventName,
            id: listenerId,
            payload,
          });
        }
      }
    };

    (window as unknown as { __emitTestEvent: typeof emitEvent }).__emitTestEvent = emitEvent;

    const defaultAgentConfig = {
      id: 'cfg-stream-isolation',
      name: 'Stream Isolation Config',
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

    const invoke = async (cmd: string, args: Record<string, unknown> = {}) => {
      if (cmd === 'agent_chat_cmd') args = (args.request as Record<string, unknown>) ?? {};
      switch (cmd) {
        case 'plugin:event|listen': {
          const listenerId = listenerSeq++;
          listeners.set(listenerId, {
            event: String(args.event ?? ''),
            handlerId: Number(args.handler ?? 0),
          });
          return listenerId;
        }
        case 'plugin:event|unlisten': {
          listeners.delete(Number(args.eventId ?? 0));
          return null;
        }
        case 'list_agent_configs_cmd':
          return [clone(defaultAgentConfig)];
        case 'get_model_context_window':
          return 1047576;
        case 'list_conversations_cmd':
          return Object.values(conversations).map(clone);
        case 'get_conversation_cmd': {
          const id = String(args.id ?? '');
          return [clone(conversations[id]), clone(messagesByConversation[id] ?? [])];
        }
        case 'list_sources':
          return [];
        case 'get_conversation_sources_cmd':
          return [];
        case 'set_conversation_sources_cmd':
          return null;
        case 'update_conversation_system_prompt_cmd':
          return null;
        case 'list_checkpoints_cmd':
          return [];
        case 'compact_conversation_cmd':
          return null;
        case 'agent_stop_cmd':
          return null;
        case 'save_agent_config_cmd':
          return clone(defaultAgentConfig);
        case 'get_index_stats':
          return { totalDocuments: 0, totalChunks: 0, ftsRows: 0 };
        case 'get_privacy_config':
          return { enabled: Boolean((window as unknown as { __privacyHoldStream?: boolean }).__privacyHoldStream), excludePatterns: [], redactPatterns: [] };
        case 'get_recent_traces':
        case 'list_user_memories_cmd':
        case 'list_agent_procedural_memories_cmd':
          return [];
        case 'save_privacy_config': {
          (window as unknown as { __privacySaved?: boolean }).__privacySaved = true;
          emitEvent('privacy:revoked', { revision: 'privacy-e2e-revision' });
          emitEvent('agent://run-event', { conversationId: 'conv-stream-a', type: 'error', message: 'privateCODE late old terminal' });
          return null;
        }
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
        case 'list_user_memories_cmd':
          return [];
        case 'list_skills_cmd':
          return [];
        case 'list_mcp_servers_cmd':
          return [];
          return 0;
        case 'agent_chat_cmd': {
          const conversationId = String(args.conversationId ?? '');
          const currentMessages = messagesByConversation[conversationId] ?? [];
          const userText = String(args.message ?? '');
          const toolCallId = nextId('tool-search');
          const toolArgs = JSON.stringify({ query: 'retry isolation notes' });

          const userMessage: Message = {
            id: nextId('m-user'),
            conversationId,
            role: 'user',
            content: userText,
            toolCallId: null,
            toolCalls: [],
            artifacts: null,
            tokenCount: 0,
            createdAt: new Date().toISOString(),
            sortOrder: currentMessages.length,
            thinking: null,
            imageAttachments: null,
          };

          messagesByConversation[conversationId] = [...currentMessages, userMessage];
          conversations[conversationId].updatedAt = new Date().toISOString();

          setTimeout(() => {
            emitEvent('agent://run-event', {
              conversationId,
              type: 'thinking',
              content: 'Investigating retries only for chat A.',
            });
          }, 20);

          setTimeout(() => {
            emitEvent('agent://run-event', {
              conversationId,
              type: 'toolCallStart',
              callId: toolCallId,
              toolName: 'search_knowledge_base',
              arguments: toolArgs,
            });
          }, 70);

          setTimeout(() => {
            emitEvent('agent://run-event', {
              conversationId,
              type: 'toolCallResult',
              callId: toolCallId,
              toolName: 'search_knowledge_base',
              content: 'Found isolation-specific retry notes.',
              isError: false,
              artifacts: null,
            });
          }, 180);

          setTimeout(() => {
            if ((window as unknown as { __privacyHoldStream?: boolean }).__privacyHoldStream) return;
            const assistantToolMessage: Message = {
              id: nextId('m-assistant-tools'),
              conversationId,
              role: 'assistant',
              content: '',
              toolCallId: null,
              toolCalls: [{ id: toolCallId, name: 'search_knowledge_base', arguments: toolArgs }],
              artifacts: null,
              tokenCount: 0,
              createdAt: new Date().toISOString(),
              sortOrder: currentMessages.length + 1,
              thinking: 'Investigating retries only for chat A.',
              imageAttachments: null,
            };
            const toolMessage: Message = {
              id: nextId('m-tool'),
              conversationId,
              role: 'tool',
              content: 'Found isolation-specific retry notes.',
              toolCallId: toolCallId,
              toolCalls: [],
              artifacts: null,
              tokenCount: 0,
              createdAt: new Date().toISOString(),
              sortOrder: currentMessages.length + 2,
              thinking: null,
              imageAttachments: null,
            };
            const finalAssistantMessage: Message = {
              id: nextId('m-assistant-final'),
              conversationId,
              role: 'assistant',
              content: 'Final answer for chat A only.',
              toolCallId: null,
              toolCalls: [],
              artifacts: null,
              tokenCount: 0,
              createdAt: new Date().toISOString(),
              sortOrder: currentMessages.length + 3,
              thinking: null,
              imageAttachments: null,
            };
            messagesByConversation[conversationId] = [
              ...currentMessages,
              userMessage,
              assistantToolMessage,
              toolMessage,
              finalAssistantMessage,
            ];
            conversations[conversationId].updatedAt = new Date().toISOString();

            emitEvent('agent://run-event', {
              conversationId,
              type: 'done',
              message: finalAssistantMessage,
              usageTotal: {
                promptTokens: 1000,
                completionTokens: 200,
                totalTokens: 1200,
                thinkingTokens: 0,
              },
              lastPromptTokens: 1000,
              finishReason: 'stop',
              cached: false,
            });
          }, 320);

          return null;
        }
        default:
          return null;
      }
    };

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

for (const origin of ['conv-stream-a', 'conv-stream-b']) test(`retry of repeated text never sends an attachment from a different message in ${origin}`, async ({ page }) => {
  await page.goto(`/chat/${origin}`);
  const input = page.getByTestId('chat-input-textarea');
  await expect(input).toBeEnabled();
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    const sends: unknown[] = [];
    (window as any).sends = sends;
    host.invoke = (command: string, args: any) => {
      if (command === 'agent_chat_cmd') sends.push(args.request);
      return original(command, args);
    };
  });
  await page.getByTestId('chat-input').locator('input[type=file]').setInputFiles({
    name: 'private.txt', mimeType: 'text/plain', buffer: Buffer.from('Only for the new message'),
  });
  await input.fill('This is the other chat.');
  await input.press('Enter');
  await expect(page.getByText('Final answer for chat A only.')).toBeVisible();
  if (origin !== 'conv-stream-b') await page.getByTestId('conversation-select-conv-stream-b').click();
  const log = page.getByLabel('Chat messages');
  await log.locator('[data-chat-message-id="b-user-1"]').hover();
  await log.getByRole('button', { name: 'Retry', exact: true }).first().click();
  await expect.poll(() => page.evaluate(() => (window as any).sends.length)).toBe(2);
  const [first, retry] = await page.evaluate(() => (window as any).sends);
  expect(first.attachments).toHaveLength(1);
  expect(retry).toMatchObject({ conversationId: 'conv-stream-b', retryFromMessageId: 'b-user-1', attachments: [] });
});

for (const owner of ['original', 'another chat', 'another account']) test(`delayed vision retry stays with its original message and account (${owner})`, async ({ page }) => {
  await page.goto('/chat/conv-stream-a');
  await expect(page.getByTestId('chat-input-textarea')).toBeEnabled();
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    (window as any).retryRequests = [];
    host.invoke = async (command: string, args: any) => {
      if (command === 'get_conversation_cmd' && args.id === 'conv-stream-b') {
        const [conversation, messages] = await original(command, args);
        messages[0].imageAttachments = [{
          originalName: 'private.png', mediaType: 'image/png', attachmentHash: 'hash-b',
          base64Data: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
          visionAnalysis: { status: 'cached', profileHash: 'profile-b' },
        }];
        return [conversation, messages];
      }
      if (command === 'delete_vision_observation_cache_cmd') {
        return new Promise(resolve => { (window as any).finishVisionReset = () => resolve(1); });
      }
      if (command === 'agent_chat_cmd') (window as any).retryRequests.push(args.request);
      return original(command, args);
    };
  });
  await page.getByTestId('conversation-select-conv-stream-b').click();
  await page.getByRole('button', { name: 'Inspect image observation' }).press('Enter');
  await page.getByRole('button', { name: 'OCR only' }).click();
  await page.waitForFunction(() => typeof (window as any).finishVisionReset === 'function');
  if (owner === 'another chat') {
    await page.getByTestId('conversation-select-conv-stream-a').click();
    await expect(page.getByTestId('chat-input-textarea')).toHaveAttribute('data-draft-key', 'conv-stream-a');
  } else if (owner === 'another account') {
    await page.evaluate(async () => {
      const host = (window as any).__TAURI_INTERNALS__;
      const original = host.invoke;
      const [config] = await original('list_agent_configs_cmd');
      host.invoke = async (command: string, args: any) => {
        if (command === 'list_agent_configs_cmd') return [{ ...config, id: 'replacement-account' }];
        if (command === 'get_model_context_policy_cmd') (window as any).policyOwner = args.agentConfigId;
        return original(command, args);
      };
      (window as any).__emitTestEvent('agent-configs-changed', {});
    });
    await page.waitForFunction(() => (window as any).policyOwner === 'replacement-account');
  }
  await page.evaluate(async () => {
    (window as any).finishVisionReset();
    await new Promise(requestAnimationFrame);
  });
  const requests = await page.evaluate(() => (window as any).retryRequests);
  if (owner === 'original') {
    expect(requests).toMatchObject([{
      conversationId: 'conv-stream-b', agentConfigId: 'cfg-stream-isolation', retryFromMessageId: 'b-user-1',
      attachments: [{ originalName: 'private.png', visionAnalysis: null }], visionTurnOverride: 'ocr_only',
    }]);
  } else expect(requests).toEqual([]);
});

test('a failed launch leaves its retry notice in the original chat only', async ({ page }) => {
  await page.goto('/chat/conv-stream-a');
  const input = page.getByTestId('chat-input-textarea');
  await expect(input).toBeEnabled();
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = (command: string, args: unknown) => command === 'agent_chat_cmd'
      ? Promise.reject(new Error('Original conversation launch error'))
      : original(command, args);
  });
  await input.fill('Only in A');
  await input.press('Enter');
  const reading = page.getByTestId('chat-reading-surface');
  await expect(page.getByText(/Original conversation launch error/).first()).toBeVisible();
  await page.getByTestId('conversation-select-conv-stream-b').click();
  await expect(reading).toContainText('This is the other chat.');
  await expect(reading).not.toContainText('Original conversation launch error', { timeout: 2000 });
});

test('keeps stream content isolated to the conversation that started it', async ({ page }) => {
  await page.goto('/chat/conv-stream-a');

  await page.getByTestId('chat-input-textarea').fill('Check retries for chat A.');
  await page.getByTestId('chat-send').click();

  const chatLog = page.getByLabel('Chat messages');
  await page.waitForTimeout(100);

  await page.getByRole('button', { name: /Stream B/ }).click();

  await expect(page.getByText('This is the other chat.')).toBeVisible();
  // The idle composer offers voice chat until there is a draft to send.
  await expect(page.getByTestId('chat-stop')).toHaveCount(0);
  await page.getByTestId('chat-input-textarea').fill('Draft for chat B');
  await expect(page.getByTestId('chat-send')).toBeEnabled();
  await expect(page.getByText('Investigating retries only for chat A.')).toHaveCount(0);
  await expect(chatLog.getByTestId('tool-call-card')).toHaveCount(0);
  await expect(page.getByText('Final answer for chat A only.')).toHaveCount(0);

  await page.waitForTimeout(300);
  await page.getByRole('button', { name: /Stream A/ }).click();
  await expect(page.getByText('Final answer for chat A only.')).toBeVisible();
  await chatLog.getByRole('button', { name: /Thinking completed/ }).click();
  await expect(page.getByText('Investigating retries only for chat A.')).toBeVisible();
  await expect(page.getByText('This is the other chat.')).toHaveCount(0);
  await expect(chatLog.getByTestId('tool-call-card')).toBeVisible();
});

test('saving privacy on the settings route clears a chat stream and ignores its late terminal', async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as { __privacyHoldStream?: boolean }).__privacyHoldStream = true;
  });
  await page.goto('/chat/conv-stream-a');
  await page.getByTestId('chat-input-textarea').fill('Read the source, keeping my authored prompt.');
  await page.getByTestId('chat-send').click();
  await page.getByTestId('thinking-trace-toggle').click();
  await expect(page.getByTestId('tool-call-card')).toBeVisible();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('tab', { name: 'Data & Privacy', exact: true }).click();
  await page.getByRole('button', { name: /Privacy Settings/ }).click();
  await page.getByRole('button', { name: 'Email example', exact: true }).click();
  await page.getByRole('heading', { name: 'Redaction Rules', exact: true }).locator('..')
    .getByRole('button', { name: 'Add', exact: true }).click();
  await page.getByRole('button', { name: 'Save Config', exact: true }).click();
  await page.waitForFunction(() => (
    window as unknown as { __privacySaved?: boolean }
  ).__privacySaved === true);
  await page.getByRole('link', { name: 'Chat', exact: true }).click();
  await page.getByRole('button', { name: /Stream A/ }).click();
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  await expect(page.getByTestId('tool-call-card')).toHaveCount(0);
  await expect(page.getByText('Investigating retries only for chat A.')).toHaveCount(0);
  await expect(page.getByText('privateCODE late old terminal')).toHaveCount(0);
  await expect(page.getByText('Read the source, keeping my authored prompt.')).toBeVisible();
});


test('connection retries show one live flip counter and clear when recovered', async ({ page }, testInfo) => {
  await page.goto('/chat/conv-stream-a');
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  const emit = (state: string, attempt: number) => page.evaluate(({ state, attempt }) => {
    (window as unknown as { __emitTestEvent: (name: string, payload: Record<string, unknown>) => void }).__emitTestEvent('agent://run-event', {
      conversationId: 'conv-stream-a', type: 'connectionState', state: { state, providerId: 'open_ai', modelId: 'gpt-4.1', attempt, maxAttempts: 5, nextRetryAt: new Date(Date.now() + 8000).toISOString(), recoverable: true, queuedUserInputs: 0, turnPreserved: true, errorCategory: 'timeout' },
    });
  }, { state, attempt });
  await emit('reconnecting', 1);
  const banner = page.getByTestId('provider-connection-status');
  await expect(banner).toBeVisible();
  await expect(banner.getByLabel('Attempt 1 of 5', { exact: true })).toBeVisible();
  await emit('reconnecting', 2);
  await expect(banner.getByLabel('Attempt 2 of 5', { exact: true })).toBeVisible();
  await expect(page.getByTestId('connection-retry-countdown')).toBeVisible();
  await expect.poll(async () => {
    const notice = await banner.boundingBox();
    const composer = await page.getByTestId('chat-composer-layout').boundingBox();
    return Boolean(notice && composer && notice.y + notice.height <= composer.y + 1);
  }).toBe(true);
  await page.screenshot({ path: testInfo.outputPath('retry-flip-counter.png') });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await expect(banner.getByTestId('flip-number')).toHaveCount(0);
  await emit('recovered', 2);
  await expect(banner).toHaveCount(0);
});

for (const failure of [
  { state: 'failed', turnPreserved: true },
  { state: 'offline', turnPreserved: false },
]) {
  test(`connection ${failure.state} announces preservation and recovery guidance together`, async ({ page }) => {
    await page.goto('/chat/conv-stream-a');
    await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
    const emit = (state: string) => page.evaluate(({ state, turnPreserved }) => {
      (window as unknown as { __emitTestEvent: (name: string, payload: Record<string, unknown>) => void }).__emitTestEvent('agent://run-event', {
        conversationId: 'conv-stream-a', type: 'connectionState', state: { state, providerId: 'open_ai', modelId: 'gpt-4.1', attempt: 2, maxAttempts: 5, nextRetryAt: new Date(Date.now() + 8000).toISOString(), recoverable: true, queuedUserInputs: 0, turnPreserved, errorCategory: 'timeout' },
      });
    }, { state, turnPreserved: failure.turnPreserved });
    await emit('reconnecting');
    const banner = page.getByTestId('provider-connection-status');
    await expect(banner.getByRole('status')).toBeVisible();
    await emit(failure.state);
    const notice = banner.getByRole(failure.turnPreserved ? 'status' : 'alert');
    await expect(notice).toBeVisible();
    await expect(notice).toHaveAttribute('aria-atomic', 'true');
    await expect(notice).toContainText(failure.turnPreserved ? 'Your current turn is preserved.' : 'This turn could not be preserved.');
    await expect(notice).toContainText(failure.turnPreserved ? 'Resume task' : 'Check provider settings, then resend when the connection is available.');
    await expect(banner.getByRole(failure.turnPreserved ? 'alert' : 'status')).toHaveCount(0);
    await expect(page.getByTestId('connection-retry-countdown')).toHaveCount(0);
  });
}
