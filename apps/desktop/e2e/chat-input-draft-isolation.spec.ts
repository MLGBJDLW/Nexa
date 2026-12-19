import { delayDraftEditor, expectDraft } from './draft-editor';
import { draftFileBytes } from './draft-attachment-files';
import { expect, type Locator, test } from './timeline-test';

async function paintedSurfaceStyle(locator: Locator, includeSelf = true) {
  return locator.evaluate((target, includeTarget) => {
    const alphaOf = (color: string): number => {
      const normalized = color.trim();
      if (normalized === 'transparent') return 0;
      const rgb = normalized.match(/^rgba?\((.+)\)$/i);
      if (rgb) {
        const parts = rgb[1].split(/[\s,\/]+/).filter(Boolean);
        if (parts.length < 4) return 1;
        const alpha = parts[3];
        return alpha.endsWith('%') ? Number(alpha.slice(0, -1)) / 100 : Number(alpha);
      }
      const functionalAlpha = normalized.match(/\/\s*([0-9.]+)(%)?\s*\)$/);
      if (!functionalAlpha) return 1;
      const alpha = Number(functionalAlpha[1]);
      return functionalAlpha[2] ? alpha / 100 : alpha;
    };
    let element: Element | null = includeTarget ? target : target.parentElement;
    while (element) {
      const style = getComputedStyle(element);
      const backgroundAlpha = alphaOf(style.backgroundColor);
      const backdropFilter = style.backdropFilter
        || style.getPropertyValue('-webkit-backdrop-filter')
        || 'none';
      if (backgroundAlpha > 0 || backdropFilter !== 'none') {
        return {
          surface: element.getAttribute('data-theme-surface'),
          backgroundAlpha: Number(backgroundAlpha.toFixed(2)),
          backdropFilter,
        };
      }
      element = element.parentElement;
    }
    throw new Error('No painted surface found');
  }, includeSelf);
}

async function backdropFilterOwners(locator: Locator) {
  return locator.evaluate((target) => {
    const owners: Array<{ surface: string | null; filter: string }> = [];
    let element: Element | null = target;
    while (element) {
      const style = getComputedStyle(element);
      const filter = style.backdropFilter
        || style.getPropertyValue('-webkit-backdrop-filter')
        || 'none';
      if (filter !== 'none') {
        owners.push({
          surface: element.getAttribute('data-theme-surface'),
          filter,
        });
      }
      element = element.parentElement;
    }
    return owners;
  });
}

test.beforeEach(async ({ page }) => {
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
    const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value)) as T;
    const local = new URLSearchParams(location.search).has('local-connection');
    const provider = local ? 'ollama' : 'open_ai';
    const model = local ? 'team/research' : 'gpt-4.1';

    const conversations: Record<string, Conversation> = {
      'conv-draft-a': {
        id: 'conv-draft-a',
        title: 'Draft A',
        provider,
        model,
        systemPrompt: '',
        createdAt: nowIso,
        updatedAt: nowIso,
      },
      'conv-draft-b': {
        id: 'conv-draft-b',
        title: 'Draft B',
        provider: 'open_ai',
        model: 'gpt-4.1',
        systemPrompt: '',
        createdAt: nowIso,
        updatedAt: nowIso,
      },
    };

    const messagesByConversation: Record<string, Message[]> = {
      'conv-draft-a': [
        {
          id: 'm-draft-user-1',
          conversationId: 'conv-draft-a',
          role: 'user',
          content: 'first saved prompt',
          toolCallId: null,
          toolCalls: [],
          artifacts: null,
          tokenCount: 4,
          createdAt: nowIso,
          sortOrder: 0,
          thinking: null,
          imageAttachments: null,
        },
        {
          id: 'm-draft-assistant-1',
          conversationId: 'conv-draft-a',
          role: 'assistant',
          content: [
            'first saved answer',
            '',
            '```text',
            'theme-surface-local-scroll-contract-0123456789abcdefghijklmnopqrstuvwxyz-0123456789abcdefghijklmnopqrstuvwxyz-0123456789abcdefghijklmnopqrstuvwxyz-0123456789abcdefghijklmnopqrstuvwxyz',
            '```',
          ].join('\n'),
          toolCallId: null,
          toolCalls: [],
          artifacts: null,
          tokenCount: 4,
          createdAt: nowIso,
          sortOrder: 1,
          thinking: 'Checked the theme contrast before replying.',
          imageAttachments: null,
        },
        {
          id: 'm-draft-user-2',
          conversationId: 'conv-draft-a',
          role: 'user',
          content: 'second saved prompt',
          toolCallId: null,
          toolCalls: [],
          artifacts: null,
          tokenCount: 4,
          createdAt: nowIso,
          sortOrder: 2,
          thinking: null,
          imageAttachments: null,
        },
      ],
      'conv-draft-b': [],
    };

    const callbackMap = new Map<number, (event: unknown) => void>();
    let callbackSeq = 1;
    let listenerSeq = 1;

    const defaultAgentConfig = {
      id: 'cfg-draft-isolation',
      name: 'Draft Isolation Config',
      provider,
      apiKey: '',
      baseUrl: local ? 'https://models.example.test/ollama' : null,
      model,
      temperature: 0.3,
      maxTokens: 4096,
      contextWindow: local ? null : 1047576,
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
      switch (cmd) {
        case 'plugin:event|listen':
          return listenerSeq++;
        case 'plugin:event|unlisten':
          return null;
        case 'list_agent_configs_cmd':
          return [clone(defaultAgentConfig)];
        case 'get_model_context_policy_cmd':
        case 'save_model_context_policy_cmd': {
          const key = `e2e-context-policy:${String(args.model)}`;
          if (cmd === 'save_model_context_policy_cmd') {
            if (localStorage.getItem('e2e-policy-save-error')) throw new Error('save unavailable');
            localStorage.setItem(key, JSON.stringify(args.policy));
          }
          const policy = JSON.parse(localStorage.getItem(key) ?? '{"contextWindow":null,"autoCompactPercent":null}');
          const modelLimit = local ? null : 1047576;
          const capacity = policy.contextWindow ?? modelLimit;
          const reserve = capacity == null ? 32768 : Math.min(32768, Math.floor(capacity / 2));
          const safety = capacity == null ? 0 : capacity <= 8192 ? 256 : Math.min(8192, Math.max(1024, Math.floor(capacity / 25)));
          const budget = capacity == null ? null : capacity - reserve - safety;
          return { model: String(args.model), policy, modelLimit,
            effectiveContextWindow: capacity, contextAuthority: policy.contextWindow != null ? 'user_override' : local ? 'provider_managed' : 'catalog',
            responseTokenLimit: 384000, responseReserveTarget: 32768, responseReserveIsAutomatic: true,
            responseReserve: reserve, safetyReserve: safety, defaultCompactPercent: 90,
            promptBudget: budget, triggerTokens: budget == null ? null : Math.floor(budget * (policy.autoCompactPercent ?? 90) / 100),
            managedByProvider: localStorage.getItem('e2e-policy-managed') === 'true',
          };
        }
        case 'get_model_context_window':
          return 1047576;
        case 'list_conversations_cmd':
          return Object.values(conversations).map(clone);
        case 'get_conversation_cmd': {
          const id = String(args.id ?? '');
          return [clone(conversations[id]), clone(messagesByConversation[id] ?? [])];
        }
        case 'list_sources':
        case 'list_workflow_automations_cmd':
        case 'get_recent_queries':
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
        case 'list_user_memories_cmd':
          return [];
        case 'list_skills_cmd':
          return [];
        case 'list_mcp_servers_cmd':
          return [];
          return 0;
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
      unregisterListener: () => {},
    };
  });
});

test('drops multiple files into the textarea and keeps attachments in their conversation', async ({ page }) => {
  await page.goto('/chat/conv-draft-a');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Review these files');
  const transfer = await page.evaluateHandle(() => {
    const data = new DataTransfer();
    data.items.add(new File(['notes'], '报告.md', { type: '' }));
    data.items.add(new File(['%PDF-1.4'], 'résumé.pdf', { type: 'application/pdf' }));
    data.items.add(new File(['image'], '画像.png', { type: 'image/png' }));
    data.items.add(new File(['ignored'], 'unsupported.exe'));
    // File managers also advertise text and URI representations. These must
    // never be inserted into the user's draft alongside the attachments.
    data.setData('text/plain', 'C:\\work\\报告.md\n/Users/test/résumé.pdf\n/home/test/画像.png');
    data.setData('text/uri-list', 'file:///C:/work/notes.md');
    return data;
  });
  await input.dispatchEvent('dragenter', { dataTransfer: transfer });
  await expect(page.getByTestId('chat-input')).toHaveAttribute('data-dragging', 'true');
  await input.dispatchEvent('dragover', { dataTransfer: transfer });
  await input.dispatchEvent('drop', { dataTransfer: transfer });
  await expect(page.getByTestId('chat-input')).toHaveAttribute('data-dragging', 'false');
  await expect(page.getByTestId('chat-input').getByText('报告.md', { exact: true })).toBeVisible();
  await expect(page.getByTestId('chat-input').getByText('résumé.pdf', { exact: true })).toBeVisible();
  await expect(page.getByTestId('chat-attachment-thumbnail')).toHaveCount(1);
  await expect(page.getByTestId('chat-input').getByText('unsupported.exe')).toHaveCount(0);
  await expectDraft(input, 'Review these files');
  await page.getByRole('button', { name: /Draft B/ }).click();
  await expect(page.getByTestId('chat-attachment-thumbnail')).toHaveCount(0);
  await page.getByRole('button', { name: /Draft A/ }).click();
  await expect(page.getByTestId('chat-attachment-thumbnail')).toHaveCount(1);
  await expectDraft(input, 'Review these files');
  await transfer.dispose();
});

test('file drops outside the composer cannot navigate and a text drop inserts editable text', async ({ page }) => {
  const release = await delayDraftEditor(page);
  await page.goto('/chat/conv-draft-a');
  const editor = page.getByTestId('chat-input-textarea');
  await expect(editor).toBeVisible();
  const result = await page.evaluate(() => {
    const files = new DataTransfer();
    files.items.add(new File(['notes'], 'notes.txt', { type: 'text/plain' }));
    const fileDrop = new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: files });
    document.body.dispatchEvent(fileDrop);
    // A synthetic drop cannot perform a native textarea's default edit.
    const source = document.createElement('span');
    source.id = 'draft-drag-source';
    source.textContent = 'dragged text';
    source.draggable = true;
    source.style.cssText = 'position:fixed;top:120px;left:300px;z-index:1000;padding:12px';
    source.addEventListener('dragstart', event => event.dataTransfer?.setData('text/plain', 'dragged text'));
    document.body.appendChild(source);
    return fileDrop.defaultPrevented;
  });
  expect(result).toBe(true);
  await page.locator('#draft-drag-source').dragTo(editor);
  await expectDraft(editor, 'dragged text');
  await release();
  await expect(page.locator('.cm-content[data-testid="chat-input-textarea"]')).toBeVisible();
  await expectDraft(editor, 'dragged text');
});

test('a dropped file stays encrypted and belongs to its original draft across switches and tabs', async ({ page, context }) => {
  await page.goto('/chat/conv-draft-a');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('A before the read');
  await page.evaluate(() => {
    Object.assign(window, { draftReads: 0 });
    const read = FileReader.prototype.readAsDataURL;
    FileReader.prototype.readAsDataURL = function (blob) {
      (window as typeof window & { draftReads: number }).draftReads++;
      return read.call(this, blob);
    };
    const data = new DataTransfer();
    data.items.add(new File(['private-draft-notes'.repeat(60000)], 'slow-report.txt', { type: 'text/plain' }));
    document.querySelector('[data-testid="chat-input-textarea"]')!.dispatchEvent(
      new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: data }),
    );
  });
  await input.fill('A edited during the read');
  const expected = 'private-draft-notes'.repeat(60000);
  await expect.poll(async () => (await draftFileBytes(page))[0]?.size).toBe(expected.length + 2 * 28);
  const [stored] = await draftFileBytes(page);
  expect(stored.name).not.toContain('slow-report');
  expect(stored.containsPlaintext).toBe(false);
  const other = await context.newPage();
  await other.setViewportSize({ width: 390, height: 844 });
  await other.goto('/e2e/fixtures/mobile-shell.html?kind=chat&composer=1');
  await other.locator('.native-plus').click();
  await expect(other.locator('#remote-composer-options')).not.toContainText('slow-report.txt');
  await other.close();
  await page.getByRole('button', { name: /Draft B/ }).click();
  await expectDraft(input, '');
  await expect(input).toBeEnabled();
  await input.fill('B must stay separate');
  expect(await page.evaluate(() => (window as typeof window & { draftReads: number }).draftReads)).toBe(0);
  await page.getByRole('button', { name: /Draft A/ }).click();
  await expectDraft(input, 'A edited during the read');
  await expect(page.getByTestId('chat-input').getByText('slow-report.txt', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: /Draft B/ }).click();
  await expectDraft(input, 'B must stay separate');
  await expect(page.getByTestId('chat-input').getByText('slow-report.txt', { exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: /Draft A/ }).click();
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const invoke = host.invoke;
    host.invoke = (cmd: string, args: any) => {
      if (cmd === 'agent_chat_cmd') (window as any).sentDraft = args.request.attachments;
      return invoke(cmd, args);
    };
  });
  await input.press('Enter');
  await expect.poll(() => page.evaluate(() => (window as any).sentDraft?.[0]?.base64Data?.length)).toBe(4 * Math.ceil(expected.length / 3));
  expect(await page.evaluate(() => atob((window as any).sentDraft[0].base64Data) === 'private-draft-notes'.repeat(60000))).toBe(true);
  await expect(page.getByTestId('chat-attachments')).toHaveCount(0);
  await expect.poll(() => draftFileBytes(page)).toHaveLength(0);
});

test('a full temporary store preserves a rejected upload and edits made during retry', async ({ page }) => {
  await page.goto('/chat/conv-draft-a');
  const composer = page.getByTestId('chat-input');
  const input = page.getByTestId('chat-input-textarea');
  await expect(input).toBeEnabled();
  await page.evaluate(() => {
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (...args) {
      if (this.name === 'chunks') throw new DOMException('Full', 'QuotaExceededError');
      return put.apply(this, args);
    };
    const host = (window as any).__TAURI_INTERNALS__;
    const invoke = host.invoke;
    let rejected = false;
    host.invoke = async (cmd: string, args: any) => {
      if (cmd === 'agent_chat_cmd') {
        if (!rejected) { rejected = true; throw new Error('test route unavailable'); }
        (window as any).acceptedFiles = args.request.attachments;
        await new Promise<void>(resolve => { (window as any).finishDraftSend = resolve; });
      }
      return invoke(cmd, args);
    };
  });
  const picker = composer.locator('input[type=file]');
  await picker.setInputFiles({ name: 'first.txt', mimeType: 'text/plain', buffer: Buffer.from('private-draft-notes') });
  await input.fill('send original');
  await input.press('Enter');
  await expect(page.getByText('test route unavailable').first()).toBeVisible();
  await expect(composer.getByText('first.txt', {exact: true})).toBeVisible();
  await input.press('Enter');
  await page.waitForFunction(() => typeof (window as any).finishDraftSend === 'function');
  expect(await page.evaluate(() => atob((window as any).acceptedFiles[0].base64Data))).toBe('private-draft-notes');
  await picker.setInputFiles({ name: 'next.txt', mimeType: 'text/plain', buffer: Buffer.from('next') });
  await input.fill('keep this next draft');
  await page.evaluate(() => (window as any).finishDraftSend());
  await expect(composer.getByText('first.txt', {exact: true})).toHaveCount(0);
  await expect(composer.getByText('next.txt', {exact: true})).toBeVisible();
  await expectDraft(input, 'keep this next draft');
});

test('context settings preview the real budget, persist, and reset without changing the draft', async ({ page }) => {
  await page.goto('/chat/conv-draft-a');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Keep my draft');
  await page.getByTestId('chat-context-trigger').click();
  const panel = page.getByTestId('context-policy-panel');
  await expect(panel.getByRole('heading', { name: 'Context & compaction' })).toBeVisible();
  // The provider's 384K output ceiling must not be mistaken for its 32K
  // planning reserve in the live preview of a million-token context.
  await expect(panel).toContainText('above 906K input tokens');
  await expect(panel.getByRole('button', { name: 'Balanced · 90%', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await panel.getByRole('button', { name: 'Custom', exact: true }).click();
  await panel.getByRole('button', { name: '128K', exact: true }).click();
  await panel.getByRole('button', { name: 'Earlier · 65%', exact: true }).click();
  await expect(panel).toContainText('above 58.6K input tokens');
  await panel.getByTestId('context-policy-save').click();
  await expect(panel.getByRole('status')).toHaveText('Saved. Ready for the next turn.');
  await panel.getByRole('button', { name: 'Close', exact: true }).click();
  await expectDraft(input, 'Keep my draft');
  await page.reload();
  await page.getByTestId('chat-context-trigger').click();
  await expect(panel.getByTestId('context-policy-capacity')).toHaveValue('128000');
  await expect(panel.getByTestId('context-policy-threshold')).toHaveValue('65');
  await page.screenshot({ path: 'test-results/context-policy-custom.png', fullPage: true });
  await panel.getByRole('button', { name: 'Reset to automatic', exact: true }).click();
  await panel.getByTestId('context-policy-save').click();
  await expect(panel.getByRole('button', { name: 'Automatic', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(panel.getByTestId('context-policy-threshold')).toHaveValue('90');
});

test('context settings can save a 4096-token local window and preview its compaction trigger', async ({ page }) => {
  await page.goto('/chat/conv-draft-a?local-connection');
  await page.getByTestId('chat-context-trigger').click();
  const panel = page.getByTestId('context-policy-panel');
  await panel.getByRole('button', { name: 'Custom', exact: true }).click();
  await expect(panel.getByTestId('context-policy-capacity')).toHaveValue('');
  await panel.getByTestId('context-policy-capacity').fill('4096');
  await panel.getByTestId('context-policy-effort').fill('Deep');
  await expect(panel.getByTestId('context-policy-save')).toBeEnabled({ timeout: 2000 });
  await expect(panel).toContainText('above 1.6K input tokens');
  await panel.getByTestId('context-policy-save').click();
  await expect(panel.getByRole('status')).toHaveText('Saved. Ready for the next turn.');
  await page.reload();
  await page.getByTestId('chat-context-trigger').click();
  await expect(panel.getByTestId('context-policy-capacity')).toHaveValue('4096');
  await expect(panel.getByTestId('context-policy-effort')).toHaveValue('Deep');
  await panel.getByRole('button', { name: 'Reset to automatic', exact: true }).click();
  await panel.getByTestId('context-policy-save').click();
  await expect(panel.getByRole('status')).toHaveText('Saved. Ready for the next turn.');
  await expect(panel.getByTestId('context-policy-effort')).toHaveValue('');
});

test('context settings remain usable at narrow widths and keep edits on save failure', async ({ page }) => {
  await page.setViewportSize({ width: 820, height: 720 });
  await page.goto('/chat/conv-draft-a');
  await page.evaluate(() => localStorage.setItem('e2e-policy-save-error', 'true'));
  await page.getByTestId('chat-context-trigger').click();
  const panel = page.getByTestId('context-policy-panel');
  await panel.getByRole('button', { name: 'Custom', exact: true }).click();
  await panel.getByTestId('context-policy-capacity').fill('2000000');
  await expect(panel.getByTestId('context-policy-save')).toBeDisabled();
  await panel.getByTestId('context-policy-capacity').fill('64000');
  await panel.getByTestId('context-policy-save').click();
  await expect(panel.getByRole('alert')).toContainText('Could not save');
  await expect(panel.getByTestId('context-policy-capacity')).toHaveValue('64000');
  await page.evaluate(() => localStorage.removeItem('e2e-policy-save-error'));
  await panel.getByTestId('context-policy-save').click();
  await expect(panel.getByRole('status')).toBeVisible();
  const box = await panel.boundingBox();
  expect(box!.x).toBeGreaterThanOrEqual(0);
  expect(box!.x + box!.width).toBeLessThanOrEqual(820);
  expect(box!.y).toBeGreaterThanOrEqual(0);
  expect(box!.y + box!.height).toBeLessThanOrEqual(720);
  await page.screenshot({ path: 'test-results/context-policy-compact.png', fullPage: true });
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
});

test('subscription context settings honestly show provider management', async ({ page }) => {
  await page.goto('/chat/conv-draft-a');
  await page.evaluate(() => localStorage.setItem('e2e-policy-managed', 'true'));
  await page.getByTestId('chat-context-trigger').click();
  const panel = page.getByTestId('context-policy-panel');
  await expect(panel).toContainText('Managed by your subscription');
  await expect(panel.getByTestId('context-policy-save')).toHaveCount(0);
});

test('context controls and publisher SVGs are legible in Chinese dark mode', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'zh-CN');
    localStorage.setItem('nexa-theme', 'dark');
  });
  await page.goto('/chat/conv-draft-a');
  await page.getByTestId('chat-context-trigger').click();
  const panel = page.getByTestId('context-policy-panel');
  await panel.getByRole('button', { name: '自定义', exact: true }).click();
  await panel.getByRole('button', { name: '256K', exact: true }).click();
  await expect(panel.getByRole('button', { name: '保存设置', exact: true })).toBeInViewport();
  await page.screenshot({ path: 'test-results/context-policy-zh-dark.png', fullPage: true });
  const brands = await page.evaluate(async () => {
    const moduleUrl = '/src/lib/providerIcons.tsx';
    const { resolveProviderIconMeta } = await import(/* @vite-ignore */ moduleUrl);
    return ['xiaomi/mimo-v2.6-pro', 'cohere/command-a-plus', 'prism-ml/ternary-bonsai-2-27b', 'unbiased/pareto', 'inference-net/schematron-v2-turbo', 'sakana/fugu-max', 'inclusionai/ling-3.0-flash-vl', 'inception/mercury-2.5', 'nex-agi/nex-n2.5-pro', 'meta/muse-spark-1.3-contributor'].map(model => resolveProviderIconMeta({ provider: 'openrouter', providerId: 'openrouter', model }).asset);
  });
  for (const asset of brands) {
    expect(asset).toMatch(/^\/provider-icons\/.*\.svg$/);
    expect(asset).not.toContain('openrouter.svg');
    const response = await page.request.get(asset);
    expect(response.ok()).toBeTruthy();
    expect(await response.text()).toContain('<svg');
  }
});

test('keeps input drafts scoped to each conversation', async ({ page }) => {
  await page.goto('/chat/conv-draft-a');

  const input = page.getByTestId('chat-input-textarea');
  await input.fill('draft for A');

  await page.getByRole('button', { name: /Draft B/ }).click();
  await expectDraft(input, '');

  await input.fill('draft for B');

  await page.getByRole('button', { name: /Draft A/ }).click();
  await expectDraft(input, 'draft for A');

  await page.getByRole('button', { name: /Draft B/ }).click();
  await expectDraft(input, 'draft for B');
});

test('keeps an input draft after leaving and returning to chat', async ({ page }) => {
  await page.goto('/chat/conv-draft-a');

  const input = page.getByTestId('chat-input-textarea');
  await input.fill('draft survives page switch');

  await page.getByRole('link', { name: 'Search' }).click();
  await expect(page).toHaveURL(/\/$/);

  await page.locator('a[href="/chat"]').click();
  await expect(page).toHaveURL(/\/chat$/);

  await page.getByRole('button', { name: /Draft A/ }).click();
  await expectDraft(page.getByTestId('chat-input-textarea'), 'draft survives page switch');
});

test('centers only the composer for an empty chat and moves it to the bottom after the first send', async ({ page }) => {
  await page.goto('/chat/conv-draft-b');

  const composer = page.getByTestId('chat-input');
  const textarea = page.getByTestId('chat-input-textarea');
  await expect(composer).toHaveAttribute('data-placement', 'center');
  await expect(page.getByRole('button', { name: 'Search Knowledge', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Summarize', exact: true })).toHaveCount(0);

  await page.waitForTimeout(500);
  const centeredBounds = await composer.boundingBox();
  expect(centeredBounds).not.toBeNull();
  await page.screenshot({ path: 'test-results/new-chat-centered-composer.png', fullPage: true });
  await composer.evaluate((element) => {
    const targetWindow = window as typeof window & { __composerMotionSamples?: number[] };
    targetWindow.__composerMotionSamples = [];
    const startedAt = performance.now();
    const sample = () => {
      targetWindow.__composerMotionSamples?.push(element.getBoundingClientRect().y);
      if (performance.now() - startedAt < 800) requestAnimationFrame(sample);
    };
    requestAnimationFrame(sample);
  });

  await textarea.fill('Start from the centered composer.');
  await textarea.press('Enter');

  await expect(composer).toHaveAttribute('data-placement', 'bottom');
  await page.waitForTimeout(500);
  const bottomBounds = await composer.boundingBox();
  expect(bottomBounds).not.toBeNull();
  expect(bottomBounds!.y).toBeGreaterThan(centeredBounds!.y + 80);
  const motionSamples = await page.evaluate(() => (
    (window as typeof window & { __composerMotionSamples?: number[] }).__composerMotionSamples ?? []
  ));
  const distinctPositions = new Set(motionSamples.map((value) => Math.round(value)));
  expect(distinctPositions.size).toBeGreaterThan(3);
  await page.screenshot({ path: 'test-results/new-chat-bottom-composer.png', fullPage: true });
});

test('moves the empty-chat composer without travel animation when reduced motion is requested', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto('/chat/conv-draft-b');

  const composer = page.getByTestId('chat-input');
  const textarea = page.getByTestId('chat-input-textarea');
  await expect(composer).toHaveAttribute('data-placement', 'center');
  await textarea.fill('Move without animation.');
  await page.waitForTimeout(100);
  await composer.evaluate((element) => {
    const targetWindow = window as typeof window & { __reducedComposerMotionSamples?: number[] };
    targetWindow.__reducedComposerMotionSamples = [];
    const startedAt = performance.now();
    const sample = () => {
      targetWindow.__reducedComposerMotionSamples?.push(element.getBoundingClientRect().y);
      if (performance.now() - startedAt < 250) requestAnimationFrame(sample);
    };
    requestAnimationFrame(sample);
  });

  await textarea.press('Enter');
  await expect(composer).toHaveAttribute('data-placement', 'bottom');
  await page.waitForTimeout(300);

  const motionSamples = await page.evaluate(() => (
    (window as typeof window & { __reducedComposerMotionSamples?: number[] }).__reducedComposerMotionSamples ?? []
  ));
  const distinctPositions = new Set(motionSamples.map((value) => Math.round(value)));
  expect(distinctPositions.size).toBeLessThanOrEqual(2);
});

test('routes one custom wallpaper chrome surface through the active chat sidebar, toolbar, and composer', async ({ page }) => {
  await page.addInitScript(() => {
    const plugin = {
      manifestVersion: 2,
      kind: 'theme-resource',
      id: 'chat-chrome-contract',
      name: 'Chat Chrome Contract',
      theme: {
        baseTheme: 'light',
        mode: 'light',
        colors: {
          surface0: 'rgba(246, 238, 232, 0.12)',
          surface1: 'rgba(255, 248, 242, 0.15)',
          surface2: 'rgba(244, 222, 210, 0.18)',
          surface3: '#ead0c2', surface4: '#dfbca9', textPrimary: '#251913',
          textSecondary: '#59443a', textTertiary: '#786056',
          thinkingText: '#14532d', replyText: '#7c2d12', accent: '#c85d2e',
        },
        effects: { surfaceOpacity: 0.37, glassBlur: 23 },
        typography: {}, motion: {}, brand: {}, content: {},
        components: {
          header: { background: 'rgba(247, 240, 228, 0.43)' },
          card: { background: 'rgba(251, 246, 237, 0.52)' },
        },
        background: {
          kind: 'gradient', value: 'linear-gradient(135deg, #4f2418, #e09158)',
          opacity: 1, dim: 0.18, overlayColor: '#1f100b',
        },
      },
    };
    localStorage.setItem('nexa-theme-resource-plugins-v2', JSON.stringify([plugin]));
    localStorage.setItem('nexa-active-theme-v1', plugin.id);
  });

  await page.goto('/chat/conv-draft-a');
  await expect(page.locator('html')).toHaveAttribute('data-theme-backdrop', 'true');

  const sidebar = page.getByTestId('chat-history-sidebar').locator('[data-theme-surface=chrome]');
  const toolbarControl = page.getByTestId('chat-auto-tts-toggle');
  const composer = page.getByTestId('chat-input');
  const composerPanel = page.getByTestId('chat-composer-surface');
  const readingSurface = page.getByTestId('chat-reading-surface');
  const workspaceSurface = page.getByTestId('chat-workspace-surface');
  await expect(sidebar).toBeVisible();
  await expect(toolbarControl).toBeVisible();
  await expect(composer).toBeVisible();
  await expect(workspaceSurface).toHaveAttribute('data-theme-surface', 'content');
  await expect(composer).toHaveAttribute('data-theme-surface', 'transparent');
  await expect(readingSurface).toHaveAttribute('data-theme-surface', 'transparent');
  await expect(composerPanel).toHaveAttribute('data-theme-surface', 'panel');
  await expect(readingSurface).toBeVisible();

  expect({
    sidebar: await paintedSurfaceStyle(sidebar),
    toolbar: await paintedSurfaceStyle(toolbarControl, false),
    composer: await paintedSurfaceStyle(composer),
    composerPanel: await paintedSurfaceStyle(composerPanel),
    reading: await paintedSurfaceStyle(readingSurface),
  }).toEqual({
    sidebar: { surface: 'chrome', backgroundAlpha: 0.37, backdropFilter: 'blur(23px)' },
    toolbar: { surface: 'content', backgroundAlpha: 0.82, backdropFilter: 'blur(23px)' },
    composer: { surface: 'content', backgroundAlpha: 0.82, backdropFilter: 'blur(23px)' },
    composerPanel: { surface: 'panel', backgroundAlpha: 0.68, backdropFilter: 'none' },
    reading: { surface: 'content', backgroundAlpha: 0.82, backdropFilter: 'blur(23px)' },
  });
  const composerRecipe = await composerPanel.evaluate((element) => (
    getComputedStyle(element).backgroundImage
  ));
  expect(composerRecipe).toContain('rgba(251, 246, 237, 0.52)');
  expect({
    toolbar: await backdropFilterOwners(toolbarControl),
    composer: await backdropFilterOwners(page.getByTestId('chat-input-textarea')),
    reading: await backdropFilterOwners(readingSurface),
  }).toEqual({
    toolbar: [{ surface: 'content', filter: 'blur(23px)' }],
    composer: [{ surface: 'content', filter: 'blur(23px)' }],
    reading: [{ surface: 'content', filter: 'blur(23px)' }],
  });

  const assistantReply = page.locator('.chat-assistant-reply').first();
  await expect(assistantReply).toHaveCSS('color', 'rgb(124, 45, 18)');
  await page.getByTestId('thinking-trace-toggle').first().click();
  await expect(page.locator('.chat-thinking-text .thinking-trace-body').first())
    .toHaveCSS('color', 'rgb(20, 83, 45)');

  const textarea = page.getByTestId('chat-input-textarea');
  const restingComposerFocus = await composerPanel.evaluate((element) => {
    const style = getComputedStyle(element);
    return { borderColor: style.borderColor, outlineWidth: style.outlineWidth };
  });
  await textarea.focus();
  await expect(textarea).toBeFocused();
  const activeComposerFocus = await composerPanel.evaluate((element) => {
    const style = getComputedStyle(element);
    return { borderColor: style.borderColor, outlineWidth: style.outlineWidth };
  });
  expect(activeComposerFocus).toEqual(restingComposerFocus);
  const composerPanelLayout = await composerPanel.evaluate((element) => {
    const style = getComputedStyle(element);
    return {
      paddingTop: style.paddingTop,
      paddingBottom: style.paddingBottom,
      height: element.getBoundingClientRect().height,
    };
  });
  expect(composerPanelLayout).toEqual({
    paddingTop: '0px',
    paddingBottom: '0px',
    height: expect.any(Number),
  });
  expect(composerPanelLayout.height).toBeLessThan(210);

  const opaqueComposerStyle = await composerPanel.evaluate((panel) => {
    const root = document.documentElement;
    root.setAttribute('data-theme-backdrop', 'false');
    const style = getComputedStyle(panel);
    const result = {
      borderColor: style.borderColor,
      outlineWidth: style.outlineWidth,
      backgroundImage: style.backgroundImage,
    };
    root.setAttribute('data-theme-backdrop', 'true');
    return result;
  });
  expect(opaqueComposerStyle.borderColor).toBe(restingComposerFocus.borderColor);
  expect(opaqueComposerStyle.outlineWidth).toBe(restingComposerFocus.outlineWidth);
  expect(opaqueComposerStyle.backgroundImage).toContain('rgba(251, 246, 237, 0.52)');

  await page.screenshot({
    path: 'test-results/custom-wallpaper-chat-surfaces.png',
    fullPage: true,
  });
  await page.setViewportSize({ width: 820, height: 720 });
  await expect(toolbarControl).toBeVisible();
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  const compactViewport = await page.evaluate(() => ({
    clientWidth: document.documentElement.clientWidth,
    scrollWidth: document.documentElement.scrollWidth,
  }));
  expect(compactViewport.scrollWidth).toBeLessThanOrEqual(compactViewport.clientWidth);
  // Resizing retargets the existing composer position spring. Verify the
  // settled bound instead of sampling one fractional in-flight transform.
  await expect.poll(async () => {
    const bounds = await composer.boundingBox();
    return bounds ? bounds.x + bounds.width : Number.POSITIVE_INFINITY;
  }).toBeLessThanOrEqual(820);
  const compactComposerBounds = await composer.boundingBox();
  expect(compactComposerBounds).not.toBeNull();
  expect(compactComposerBounds!.x).toBeGreaterThanOrEqual(0);
  expect(compactComposerBounds!.x + compactComposerBounds!.width).toBeLessThanOrEqual(820);
  await page.screenshot({
    path: 'test-results/custom-wallpaper-chat-surfaces-compact.png',
    fullPage: true,
  });

  const cdpSession = await page.context().newCDPSession(page);
  await cdpSession.send('Emulation.setEmulatedMedia', {
    features: [{ name: 'prefers-reduced-transparency', value: 'reduce' }],
  });
  await expect(page.locator('.app-theme-backdrop')).toBeHidden();
  await expect.poll(async () => (
    await paintedSurfaceStyle(composer)
  ).backgroundAlpha).toBe(1);
  await expect.poll(async () => ({
    toolbar: await paintedSurfaceStyle(toolbarControl, false),
    composer: await paintedSurfaceStyle(composer),
    reading: await paintedSurfaceStyle(readingSurface),
  })).toEqual({
    toolbar: { surface: 'transparent', backgroundAlpha: 1, backdropFilter: 'none' },
    composer: { surface: 'transparent', backgroundAlpha: 1, backdropFilter: 'none' },
    reading: { surface: 'transparent', backgroundAlpha: 1, backdropFilter: 'none' },
  });
  await cdpSession.send('Emulation.setEmulatedMedia', { features: [] });
  await cdpSession.detach();
  await expect(page.locator('.app-theme-backdrop')).toBeVisible();

  await page.emulateMedia({ forcedColors: 'active' });
  await expect(page.locator('.app-theme-backdrop')).toBeHidden();
  expect({
    toolbar: await backdropFilterOwners(toolbarControl),
    composer: await backdropFilterOwners(textarea),
    reading: await backdropFilterOwners(readingSurface),
  }).toEqual({ toolbar: [], composer: [], reading: [] });
});

test('keeps the chat message root vertical-only', async ({ page }) => {
  await page.goto('/chat/conv-draft-a');

  const messageRoot = page.locator('[data-chat-scroll-root=true]');
  await expect(messageRoot).toBeVisible();

  const scrollContract = await messageRoot.evaluate((element) => {
    const style = getComputedStyle(element);
    return {
      overflowX: style.overflowX,
      horizontalOverflowPx: Math.max(0, element.scrollWidth - element.clientWidth),
    };
  });
  const rootCanShowHorizontalScrollbar = scrollContract.horizontalOverflowPx > 0
    && !['hidden', 'clip'].includes(scrollContract.overflowX);
  expect(
    rootCanShowHorizontalScrollbar,
    `chat message root must not own horizontal scrolling: ${JSON.stringify(scrollContract)}`,
  ).toBe(false);

  const baselineRootOverflow = scrollContract.horizontalOverflowPx;
  const userMessageText = page.getByTestId('chat-user-message-text').last();
  await userMessageText.evaluate((element) => {
    element.textContent = `https://example.invalid/${'x'.repeat(2_000)}`;
  });
  const rootOverflowAfterLongUserText = await messageRoot.evaluate((element) => (
    Math.max(0, element.scrollWidth - element.clientWidth)
  ));
  expect(rootOverflowAfterLongUserText).toBeLessThanOrEqual(baselineRootOverflow);
  const longUserTextLayout = await userMessageText.evaluate((element) => {
    const bubble = element.parentElement;
    const textRects = Array.from(element.getClientRects());
    const bubbleBounds = bubble?.getBoundingClientRect();
    return {
      overflowWrap: getComputedStyle(element).overflowWrap,
      wrappedHeight: element.getBoundingClientRect().height,
      rightEdge: Math.max(...textRects.map((rect) => rect.right)),
      bubbleRightEdge: bubbleBounds?.right ?? 0,
    };
  });
  expect(longUserTextLayout.overflowWrap).toBe('anywhere');
  expect(longUserTextLayout.wrappedHeight).toBeGreaterThan(24);
  expect(longUserTextLayout.rightEdge).toBeLessThanOrEqual(longUserTextLayout.bubbleRightEdge + 1);

  const localCodeScroller = messageRoot.locator('pre.overflow-x-auto').first();
  await expect(localCodeScroller).toBeVisible();
  const localScrollContract = await localCodeScroller.evaluate((element) => ({
    overflowX: getComputedStyle(element).overflowX,
    horizontalOverflowPx: Math.max(0, element.scrollWidth - element.clientWidth),
  }));
  expect(localScrollContract.overflowX).toBe('auto');
  expect(localScrollContract.horizontalOverflowPx).toBeGreaterThan(0);
});

test('navigates previous user inputs from the textarea boundary and restores the draft', async ({ page }) => {
  await page.goto('/chat/conv-draft-a');

  const input = page.getByTestId('chat-input-textarea');
  await input.fill('draft before history');

  await input.press('ArrowUp');
  await expectDraft(input, 'second saved prompt');

  await input.press('ArrowUp');
  await expectDraft(input, 'first saved prompt');

  await input.press('ArrowDown');
  await expectDraft(input, 'second saved prompt');

  await input.press('ArrowDown');
  await expectDraft(input, 'draft before history');
});

test('does not draw a focus halo around the composer after a pointer click', async ({ page }) => {
  await page.goto('/chat/conv-draft-a');

  const surface = page.getByTestId('chat-composer-surface');
  const input = page.getByTestId('chat-input-textarea');
  const readFocusChrome = () => surface.evaluate((element) => {
    const style = getComputedStyle(element);
    return {
      borderColor: style.borderColor,
      boxShadow: style.boxShadow,
      outlineColor: style.outlineColor,
      outlineStyle: style.outlineStyle,
      outlineWidth: style.outlineWidth,
    };
  });

  const before = await readFocusChrome();
  await input.click();
  await expect(input).toBeFocused();
  await expect.poll(readFocusChrome).toEqual(before);
});

test('keeps keyboard focus without drawing an outer composer halo', async ({ page }) => {
  await page.goto('/chat/conv-draft-a');

  const surface = page.getByTestId('chat-composer-surface');
  const input = page.getByTestId('chat-input-textarea');
  await input.focus();
  await page.keyboard.press('Shift+Tab');
  await page.keyboard.press('Tab');
  await expect(input).toBeFocused();
  await expect(surface).toHaveCSS('outline-style', 'none');
  await expect(surface).toHaveCSS('box-shadow', 'none');
});
