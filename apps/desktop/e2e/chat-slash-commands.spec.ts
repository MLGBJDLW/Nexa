import { delayDraftEditor, expectDraft } from './draft-editor';
import { expect, test, type Locator } from './timeline-test';

test('user Markdown folds by rendered height, preserves source, and does not load remote images', async ({ page }) => {
  const imageRequests: string[] = [];
  page.on('request', request => { if (request.url().includes('example.invalid')) imageRequests.push(request.url()); });
  await page.goto('/chat/conv-slash?longMessage=1');
  const body = page.getByTestId('chat-user-message-body');
  const expand = body.getByRole('button', { name: 'Show more' });
  await expect(expand).toHaveAttribute('aria-expanded', 'false');
  await expect(body.locator('h1')).toHaveText('A long request');
  await expect(body.locator('strong')).toHaveText('Keep this text');
  expect(await body.getByTestId('chat-user-message-text').evaluate(el => el.parentElement!.clientHeight)).toBeLessThanOrEqual(121);
  await expand.click();
  await expect(body.getByRole('button', { name: 'Show less' })).toHaveAttribute('aria-expanded', 'true');
  await body.getByRole('button', { name: 'View source' }).click();
  await expect(body.getByTestId('chat-user-message-text')).toContainText('**Keep this text**');
  await expect(body.getByTestId('chat-user-message-text')).toContainText('<script>');
  expect(imageRequests).toEqual([]);
  expect(await page.evaluate(() => (window as unknown as { __unsafe?: boolean }).__unsafe)).toBeUndefined();
  await page.screenshot({ path: '../../.artifacts/chat-command-center/message-source.png' });
});

test('live Markdown and local slash commands keep original text and never send a command to the model', async ({ page }) => {
  const loadEditor = await delayDraftEditor(page);
  await page.goto('/chat/conv-slash');
  const input = page.getByTestId('chat-input-textarea');
  const initial = '先选中文，再继续';
  await input.fill(initial);
  await input.evaluate(element => (element as HTMLTextAreaElement).setSelectionRange(2, 4, 'backward'));
  await loadEditor();
  await expect(input).toHaveAttribute('contenteditable', 'true');
  await expect(input).toBeFocused();
  expect(await page.evaluate(() => window.getSelection()?.toString())).toBe('中文');
  await page.keyboard.insertText('稿');
  await expectDraft(input, '先选稿，再继续');
  await page.keyboard.press('Control+z');
  await expectDraft(input, initial);
  await page.keyboard.press('Control+z');
  await expectDraft(input, '');
  const source = '# Draft\n\n**中文输入**\n\n- keep raw text';
  await input.focus();
  await input.evaluate((element, text) => {
    const data = new DataTransfer();
    data.setData('text/plain', text);
    data.setData('text/html', '<p>Other clipboard representation</p>');
    element.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
  }, source);
  await expect(input.locator('.draft-heading').filter({hasText: /Draft|Setext heading/})).toContainText('Draft');
  await expect(input.locator('.draft-strong').filter({hasText: '中文输入'})).toContainText('中文输入');
  await expectDraft(input, source);
  await expect(input).toBeFocused();
  await input.fill('');
  await input.pressSequentially('**bold**');
  await expect(input.locator('.draft-strong').filter({hasText: 'bold'})).toHaveCSS('font-weight', '700');
  await expect(input.locator('.draft-delimiter').last()).toHaveCSS('font-size', '0px');
  await input.press('ArrowLeft');
  await input.press('ArrowLeft');
  await page.keyboard.insertText('er');
  await expectDraft(input, '**bolder**');
  await input.fill('Setext heading\n=============');
  await expect(input.locator('.draft-heading').filter({hasText: /Draft|Setext heading/})).toContainText('Setext heading');
  await input.fill('https://example.invalid/guide');
  await expect(input.locator('.draft-link')).toBeVisible();
  await input.fill('/model');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('agent-model-picker-menu')).toBeVisible();
  await expectDraft(input, '');
  await page.keyboard.press('Escape');
  await input.fill('/options');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('chat-more-options')).toHaveAttribute('aria-expanded', 'true');
  expect(await page.evaluate(() => (window as unknown as { __slashAgentChatCalls__: unknown[] }).__slashAgentChatCalls__.length)).toBe(0);
  await input.fill(source);
  await page.getByTestId('chat-send').click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __slashAgentChatCalls__: Array<{ message: string }> }).__slashAgentChatCalls__[0]?.message)).toBe(source);
});

test('command palette runs chat actions, searches conversations, restores focus, and supports a persisted custom chord', async ({ page }) => {
  await page.goto('/chat/conv-slash');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Keep my draft');
  await page.keyboard.press('Control+Shift+P');
  const dialog = page.getByRole('dialog', { name: /command palette/i });
  await expect(dialog).toBeVisible();
  await dialog.getByRole('combobox').fill('model');
  await dialog.getByRole('option').filter({ hasText: /default model/i }).click();
  await expect(page.getByTestId('agent-model-picker-menu')).toBeVisible();
  await page.keyboard.press('Escape');
  await input.focus();
  await page.keyboard.press('Control+k');
  await dialog.getByRole('combobox').fill('Slash commands');
  await expect(dialog.getByRole('option').filter({ hasText: 'Slash commands' })).toHaveCount(2);
  await page.keyboard.press('Escape');
  await expect(input).toBeFocused();
  await expectDraft(input, 'Keep my draft');
  await page.goto('/settings');
  const shortcut = page.getByTestId('palette-shortcut-input');
  await shortcut.focus();
  await page.keyboard.press('Control+Alt+O');
  await expect(shortcut).toHaveValue('Ctrl+Alt+O');
  await page.reload();
  await page.getByTestId('palette-shortcut-input').waitFor();
  await page.keyboard.press('Control+Alt+O');
  await expect(dialog).toBeVisible();
  await dialog.getByRole('combobox').fill('');
  await page.screenshot({ path: '../../.artifacts/chat-command-center/palette.png' });
});

test('IME confirmation cannot submit a draft and the compact composer fits narrow screens', async ({ page }) => {
  await page.setViewportSize({ width: 480, height: 800 });
  await page.goto('/chat/conv-slash?locale=zh-CN');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('正在输入');
  await input.dispatchEvent('keydown', { key: 'Enter', code: 'Enter', isComposing: true });
  expect(await page.evaluate(() => (window as unknown as { __slashAgentChatCalls__: unknown[] }).__slashAgentChatCalls__.length)).toBe(0);
  await expect(page.getByTestId('chat-advanced-options')).toBeHidden();
  const toolbar = page.getByTestId('chat-input-toolbar');
  expect(await toolbar.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await page.getByTestId('chat-more-options').click();
  await expect(page.getByTestId('chat-advanced-options').getByRole('button', {name:'多智能体编排器', exact:true})).toHaveCount(0);
  await page.getByRole('button', {name:'多智能体编排器', exact:true}).click();
  await expect(page.getByTestId('chat-quality-profile')).toBeHidden();
  await page.getByTestId('architecture-advanced').click();
  await expect(page.getByTestId('chat-quality-profile')).toBeVisible();
  await page.keyboard.press('Escape');
  await page.getByTestId('chat-more-options').click();
  await page.screenshot({ path: '../../.artifacts/chat-command-center/composer-narrow.png' });
});

async function selectNexaOption(trigger: Locator, value: string) {
  await trigger.click();
  await trigger.page().locator(`[role="option"][data-value=${JSON.stringify(value)}]`).click();
}

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    const testLocale = new URLSearchParams(window.location.search).get('locale') ?? 'en';
    localStorage.setItem('nexa-locale', testLocale);
    localStorage.setItem('nexa-developer-mode','true');

    const nowIso = new Date().toISOString();
    const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value)) as T;
    const agentChatCalls: Array<Record<string, unknown>> = [];
    const copilot = new URLSearchParams(location.search).has('copilot');
    const advisorReview = {reviewId:'team-review',receipts:[
      {slot:'custom-1',status:'completed',tokens:37,model:'analysis-model',provider:'open_ai',summary:'Check keyboard navigation.'},
      {slot:'reviewer',status:'timedOut',tokens:0},
    ]};

    const conversation = {
      id: 'conv-slash',
      title: 'Slash commands',
      provider: copilot ? 'github_copilot' : 'open_ai',
      model: 'gpt-4.1',
      systemPrompt: '',
      collectionContext: null,
      projectId: null,
      personaId: null,
      createdAt: nowIso,
      updatedAt: nowIso,
    };

    const defaultAgentConfig = {
      id: 'cfg-slash',
      name: 'Slash Config',
      provider: conversation.provider,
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

    const frontendSkill = {
      id: 'builtin-frontend-design',
      name: 'frontend-design',
      description: 'Create distinctive production-grade frontend interfaces.',
      content: 'Use this skill when building web UI.',
      enabled: true,
      createdAt: nowIso,
      updatedAt: nowIso,
      builtin: true,
      interface: {
        displayName: 'Frontend Design',
        shortDescription: 'Design and implement refined UI.',
        defaultPrompt: 'Use frontend-design for this UI task.\n\nTask:\n{{input}}',
      },
      dependencies: { tools: [] },
      policy: { allowImplicitInvocation: true },
      sourcePath: null,
      resources: [],
    };
    const extraSkills = Array.from({ length: 20 }, (_, index) => ({
      ...frontendSkill,
      id: `builtin-extra-${index}`,
      name: `z-extra-${String(index).padStart(2, '0')}`,
      interface: {
        ...frontendSkill.interface,
        displayName: `Z Extra ${index}`,
      },
    }));

    const callbackMap = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handlerId: number }>();
    let callbackSeq = 1;
    let listenerSeq = 1;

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
        case 'plugin:event|unlisten':
          listeners.delete(Number(args.eventId ?? 0));
          return null;
        case 'create_conversation_cmd':
          return clone(conversation);
        case 'agent_chat_cmd':
          agentChatCalls.push(clone(args));
          return null;
        case 'list_workflow_templates_cmd':
          return [];
        case 'list_builtin_skills_cmd':
          return [clone(frontendSkill), ...clone(extraSkills)];
        case 'list_skills_cmd':
          return [];
        case 'list_agent_configs_cmd':
          return new URLSearchParams(location.search).has('workers') ? [
            clone(defaultAgentConfig),
            {...defaultAgentConfig, id:'acp-ready',name:'Project Hermes',provider:'hermes',model:'provider-default',isDefault:false},
            {...defaultAgentConfig, id:'acp-locked',name:'Local Hermes',provider:'hermes',model:'other',isDefault:false},
          ] : [clone(defaultAgentConfig)];
        case 'worker_isolation_check_cmd':
          return localStorage.getItem('e2e-worker-isolation') || 'ok';
        case 'worker_route_catalog_cmd':
          return [
            {connectionId:'cfg-slash',provider:conversation.provider,runtime:copilot ? 'subscription' : 'api',binding:'a'.repeat(64)},
            {connectionId:'acp-ready',provider:'hermes',runtime:'acp',binding:'b'.repeat(64),models:['review-v2','review-v3']},
            {connectionId:'acp-locked',provider:'hermes',runtime:'acp',reason:'sandbox',models:[]},
          ];
        case 'model_choices_cmd':
          return {connectionId:args.connectionId,discoverySucceeded:true,error:null,models:['design-model','analysis-model'].map(id=>({id,name:id,available:true,reasoning:null,vision:null}))};
        case 'get_model_context_window':
          return 1047576;
        case 'get_wizard_state_cmd':
          return { completed: true, language: 'en', aiProvider: 'open_ai', sourceAdded: true };
        case 'list_conversations_cmd':
          return [clone(conversation)];
        case 'get_conversation_cmd': {
          if (location.search.includes('advisorRun')) return [clone(conversation),[{
            id:'team-user',conversationId:conversation.id,role:'user',content:'Study the task',
            artifacts:{collaborationMode:{kind:'agentCollaborationMode',version:1,mode:'mixtureOfAgents',preset:'custom'},
              moaRoles:{advisors:[{name:'Interaction specialist',brief:'Check controls',route:{
                model:'analysis-model',provider:'open_ai',connectionId:'cfg-slash'}}]}},
            toolCallId:null,toolCalls:[],thinking:null,sortOrder:0,tokenCount:0,createdAt:nowIso,
          },{
            id:'team-answer',conversationId:conversation.id,role:'assistant',content:'Tested the changes.',
            toolCallId:null,toolCalls:[],thinking:null,sortOrder:1,tokenCount:0,createdAt:nowIso,
          }]];
          const content = '# A long request\n\n**Keep this text**\n\n' + Array.from({ length: 18 }, (_, index) => '- Task ' + index + ': 这是原始需求。').join('\n') + '\n\n![remote](https://example.invalid/track.png)\n<script>window.__unsafe = true</script>';
          return [clone(conversation), new URLSearchParams(location.search).has('longMessage') ? [{ id: 'long-user', conversationId: conversation.id, role: 'user', content, toolCallId: null, toolCalls: [], artifacts: null, thinking: null, sortOrder: 0, tokenCount: 0, createdAt: nowIso }] : []];
        }
        case 'get_agent_task_run_events_cmd':
          return location.search.includes('advisorRun') ? [{
            id:'receipt',runId:'team-run',eventType:'advisorReview',label:'Advisor review',createdAt:nowIso,
            payload:{taskTimeline:{kind:'advisorReview',version:1,visibility:'user',payload:advisorReview}}
          }] : [];
        case 'get_agent_task_runs_cmd':
          return location.search.includes('advisorRun') ? [{
            id:'team-run',userMessageId:'team-user',conversationId:conversation.id,turnId:'team-turn',title:'Review',
            status:'completed',phase:'completed',createdAt:nowIso,updatedAt:nowIso,
          }] : [];
        case 'get_conversation_turns_cmd':
          return location.search.includes('advisorRun') ? [{
            id:'team-turn',userMessageId:'team-user',assistantMessageId:'team-answer',status:'success',createdAt:nowIso,
            trace:{kind:'turnTrace',items:[{kind:'status',visibility:'user',text:'Advisor review',advisorReview}]}
          }] : [];
        case 'list_sources':
        case 'get_conversation_sources_cmd':
        case 'list_checkpoints_cmd':
        case 'list_mcp_servers_cmd':
        case 'list_projects_cmd':
        case 'list_personas_cmd':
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
        default:
          return null;
      }
    };

    (window as unknown as { __slashAgentChatCalls__: Array<Record<string, unknown>> }).__slashAgentChatCalls__ = agentChatCalls;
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

test('slash command menu can pin a skill for the next send', async ({ page }) => {
  await page.goto('/chat/conv-slash');

  const textarea = page.getByTestId('chat-input-textarea');
  await textarea.fill('/front');

  const menu = page.getByTestId('slash-command-menu');
  await expect(menu).toBeVisible();
  await expect(menu).toContainText('/frontend-design');

  await page.keyboard.press('Enter');
  await expectDraft(textarea, '');
  const capsule = page.getByTestId('active-slash-command');
  await expect(capsule).toBeVisible();
  await expect(capsule).toContainText('/frontend-design');

  await textarea.fill('build a dense dashboard');
  await page.getByTestId('chat-send').click();

  await expect.poll(
    () => page.evaluate(() =>
      (window as unknown as { __slashAgentChatCalls__: Array<Record<string, unknown>> })
        .__slashAgentChatCalls__[0]?.skillIds,
    ),
  ).toEqual(['builtin-frontend-design']);
  await expect.poll(
    () => page.evaluate(() =>
      String(((window as unknown as { __slashAgentChatCalls__: Array<Record<string, unknown>> })
        .__slashAgentChatCalls__[0]?.userArtifacts as Record<string, unknown> | undefined)
        ?.llmContextContent ?? ''),
    ),
  ).toContain('Use frontend-design for this UI task.');
  await expect.poll(
    () => page.evaluate(() =>
      String(((window as unknown as { __slashAgentChatCalls__: Array<Record<string, unknown>> })
        .__slashAgentChatCalls__[0]?.userArtifacts as Record<string, unknown> | undefined)
        ?.llmContextContent ?? ''),
    ),
  ).toContain('build a dense dashboard');
  await expect.poll(
    () => page.evaluate(() =>
      String((window as unknown as { __slashAgentChatCalls__: Array<Record<string, unknown>> })
        .__slashAgentChatCalls__[0]?.message ?? ''),
    ),
  ).toBe('build a dense dashboard');
});

test('live turn timing appears after three seconds without a global elapsed state', async ({ page }) => {
  await page.goto('/chat/conv-slash');
  await page.getByTestId('chat-input-textarea').fill('measure this turn');
  await page.getByTestId('chat-send').click();

  const elapsed = page.getByTestId('chat-turn-elapsed');
  await expect(elapsed).toBeVisible({ timeout: 6000 });
  await expect(elapsed).toContainText(/Thinking · \d+:\d{2}/);
  const duration = (await elapsed.innerText()).match(/(\d+):(\d{2})/)!;
  expect(Number(duration[1]) * 60 + Number(duration[2])).toBeGreaterThanOrEqual(3);

  // A docked workspace can leave the composer narrower than the app viewport.
  const row = page.getByTestId('chat-composer-primary-controls').locator('..');
  await row.evaluate(el => { el.style.width = '236px'; });
  const mode = (await page.getByTestId('chat-mode-segment').boundingBox())!;
  const timing = (await elapsed.boundingBox())!;
  expect(mode.x + mode.width <= timing.x || mode.y + mode.height <= timing.y).toBe(true);

  await page.getByTestId('chat-context-trigger').hover();
  await expect(page.getByTestId('chat-turn-timing-metrics')).toContainText('First event');
  await expect(page.getByTestId('chat-turn-timing-metrics')).toContainText('First visible output');
  await expect(page.getByTestId('chat-turn-timing-metrics')).toContainText('Total time');
});

test('an activated slash command can be cancelled without editing the prompt', async ({ page }) => {
  await page.goto('/chat/conv-slash');

  const textarea = page.getByTestId('chat-input-textarea');
  await textarea.fill('/front');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('active-slash-command')).toBeVisible();

  await page.getByTestId('remove-active-slash-command').click();

  await expect(page.getByTestId('active-slash-command')).toHaveCount(0);
  await expectDraft(textarea, '');
  await expect(textarea).toBeFocused();
});

test('slash command tabs filter the second-level option list', async ({ page }) => {
  await page.goto('/chat/conv-slash');

  const textarea = page.getByTestId('chat-input-textarea');
  await textarea.fill('/');

  const menu = page.getByTestId('slash-command-menu');
  await expect(menu).toBeVisible();
  await expect(page.getByTestId('slash-command-tab-all')).toHaveAttribute('aria-selected', 'true');

  await page.getByTestId('slash-command-tab-skill').click();
  await expect(page.getByTestId('slash-command-tab-skill')).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByTestId('slash-command-option-frontend-design')).toBeVisible();
  await expect(page.getByTestId('slash-command-option-plan')).toHaveCount(0);

  await page.getByTestId('slash-command-tab-command').click();
  await expect(page.getByTestId('slash-command-option-plan')).toHaveCount(1);
  await expect(page.getByTestId('slash-command-option-frontend-design')).toHaveCount(0);
});

test('slash command menu uses the shared collision-aware overlay portal', async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 520 });
  await page.goto('/chat/conv-slash');
  await page.getByTestId('chat-input-textarea').fill('/');
  await page.waitForTimeout(180);

  const bounds = await page.getByTestId('slash-command-menu').evaluate((menu) => {
    const rect = menu.getBoundingClientRect();
    const styles = getComputedStyle(menu);
    return {
      inOverlayRoot: Boolean(menu.closest('[data-nexa-overlay-root="true"]')),
      backdropFilter: styles.backdropFilter,
      animationName: styles.animationName,
      left: rect.left,
      right: rect.right,
      top: rect.top,
      bottom: rect.bottom,
      viewportWidth: window.innerWidth,
      viewportHeight: window.innerHeight,
    };
  });

  expect(bounds.inOverlayRoot).toBe(true);
  expect(bounds.backdropFilter).toMatch(/^(none|blur\(0px\))$/);
  expect(bounds.animationName).toContain('nexa-command-overlay');
  expect(bounds.left).toBeGreaterThanOrEqual(0);
  expect(bounds.top).toBeGreaterThanOrEqual(0);
  expect(bounds.right).toBeLessThanOrEqual(bounds.viewportWidth);
  expect(bounds.bottom).toBeLessThanOrEqual(bounds.viewportHeight);
});

test('slash command menu keeps all matched commands reachable in its scroll area', async ({ page }) => {
  await page.goto('/chat/conv-slash');
  await page.getByTestId('chat-input-textarea').fill('/');

  const list = page.getByTestId('slash-command-list');
  expect(await list.getByRole('option').count()).toBeGreaterThan(16);
  expect(await list.getByRole('option').count()).toBeLessThanOrEqual(64);
  await expect(page.getByTestId('slash-command-option-nexus')).toHaveCount(1);
  await expect(page.getByTestId('slash-command-option-plan')).toHaveCount(1);
});

test('runtime slash commands share button state, preserve drafts, and configure the next request', async ({ page }) => {
  await page.goto('/chat/conv-slash');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('/nex');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('chat-nexus-dialog')).toBeVisible();
  await expectDraft(input, '');
  await page.getByTestId('chat-nexus-confirm').click();
  await expect(page.getByTestId('chat-nexus-mode-banner')).toBeVisible();
  await input.fill('/nexus on Keep this draft');
  await page.keyboard.press('Enter');
  await expectDraft(input, 'Keep this draft');
  await expect(page.getByTestId('chat-nexus-dialog')).toBeHidden();
  await input.fill('/moa cross-model-code-review');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('architecture-active-preset')).toContainText('Code Review');
  await input.fill('/quality code-ultra');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('chat-architecture')).toHaveAttribute('title', /Code Ultra/);
  await input.fill('/plan');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('chat-plan-mode-banner')).toBeVisible();
  await input.fill('/normal');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('chat-plan-mode-banner')).toBeHidden();
  expect(await page.evaluate(() => (window as unknown as { __slashAgentChatCalls__: unknown[] }).__slashAgentChatCalls__.length)).toBe(0);
  await page.reload();
  await expect(page.getByTestId('chat-nexus-mode-banner')).toBeVisible();
  await expect(page.getByTestId('architecture-active-preset')).toBeVisible();
  await expect(page.getByTestId('chat-architecture')).toHaveAttribute('title', /Code Ultra/);
  await input.fill('Execute the requested work');
  await page.getByTestId('chat-send').click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __slashAgentChatCalls__: Array<Record<string, unknown>> }).__slashAgentChatCalls__[0])).toMatchObject({
    powerMode: 'nexus', collaborationMode: 'mixtureOfAgents', moaPreset: 'crossModelCodeReview', orchestrationProfile: 'codeUltra',
  });
  await expect(page.getByTestId('chat-stop')).toBeVisible();
  await input.fill('/nexus off');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('chat-nexus-mode-banner')).toBeHidden();
  await input.fill('/moa off');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('architecture-active-preset')).toBeHidden();
  await input.fill('/quality deep Next draft');
  await page.keyboard.press('Enter');
  await expectDraft(input, 'Next draft');
  await expect(page.getByTestId('chat-architecture')).toContainText('Deep');
  expect(await page.evaluate(() => (window as unknown as { __slashAgentChatCalls__: unknown[] }).__slashAgentChatCalls__.length)).toBe(1);
});

test('bare runtime commands and palette actions open the same pickers', async ({ page }) => {
  await page.goto('/chat/conv-slash');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('/moa');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('fleet-dock').getByRole('button', { name: 'Fast Review', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await input.fill('/quality');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('option', { name: 'Research Ultra', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await input.fill('Keep my draft');
  await page.keyboard.press('Control+Shift+P');
  const dialog = page.getByRole('dialog', { name: /command palette/i });
  await dialog.getByRole('combobox').fill('moa');
  await expect(dialog.getByRole('option', {name:'Multi-agent orchestrator',exact:true})).toHaveCount(1);
  await expect(dialog.getByRole('option', {name:'Mixture of Agents'})).toHaveCount(0);
  await dialog.getByRole('combobox').fill('Nexus');
  await dialog.getByRole('option', { name: 'Nexus mode', exact: true }).click();
  await expect(page.getByTestId('chat-nexus-dialog')).toBeVisible();
  await expectDraft(input, 'Keep my draft');
});

test('invalid and unavailable local commands never reach the model', async ({ page }) => {
  await page.goto('/chat/conv-slash');
  const input = page.getByTestId('chat-input-textarea');
  for (const command of ['/nexus unknown', '/quality invalid', '/stop']) {
    await input.fill(command);
    await page.getByTestId('chat-send').click();
    await expectDraft(input, command);
  }
  await expect(page.getByTestId('chat-nexus-mode-banner')).toBeHidden();
  expect(await page.evaluate(() => (window as unknown as { __slashAgentChatCalls__: unknown[] }).__slashAgentChatCalls__.length)).toBe(0);
});

test('registered browser button automatically has a local slash command', async ({ page }) => {
  await page.goto('/chat/conv-slash');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('/browser');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('browser-dock')).toBeVisible();
  await input.fill('/browser Keep my draft');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('browser-dock')).toHaveCount(0);
  await expectDraft(input, 'Keep my draft');
  expect(await page.evaluate(() => (window as unknown as { __slashAgentChatCalls__: unknown[] }).__slashAgentChatCalls__.length)).toBe(0);
});

test('slash command keyboard selection scrolls with the active row', async ({ page }) => {
  await page.goto('/chat/conv-slash');

  const textarea = page.getByTestId('chat-input-textarea');
  await textarea.fill('/');

  const list = page.getByTestId('slash-command-list');
  await expect(list).toBeVisible();

  for (let i = 0; i < 13; i += 1) {
    await page.keyboard.press('ArrowDown');
  }

  await expect.poll(async () => page.evaluate(() => {
    const listEl = document.querySelector('[data-testid=\"slash-command-list\"]');
    const activeEl = document.querySelector('[data-testid=\"slash-command-list\"] [aria-selected=\"true\"]');
    if (!listEl || !activeEl) return false;
    const listRect = listEl.getBoundingClientRect();
    const activeRect = activeEl.getBoundingClientRect();
    return activeRect.top >= listRect.top - 1 && activeRect.bottom <= listRect.bottom + 1;
  })).toBe(true);
});

test('slash command menu uses localized chrome and built-in command labels', async ({ page }) => {
  await page.goto('/chat/conv-slash?locale=zh-CN');

  const textarea = page.getByTestId('chat-input-textarea');
  await textarea.fill('/plan');

  const menu = page.getByTestId('slash-command-menu');
  await expect(menu).toBeVisible();
  await expect(menu).toContainText('斜杠命令');
  await expect(menu).toContainText('规划');
  await expect(menu).toContainText('进入只读规划模式，生成可审批的实现计划。');
});

test('plan mode switch keeps its divider centered between labels', async ({ page }) => {
  await page.goto('/chat/conv-slash?locale=zh-CN');

  await expect(page.getByTestId('chat-mode-segment')).toBeVisible();

  const metrics = await page.evaluate(() => {
    const segment = document.querySelector('[data-testid="chat-mode-segment"]');
    const plan = document.querySelector('[data-testid="chat-plan-mode"]');
    const normal = document.querySelector('[data-testid="chat-normal-mode"]');
    const divider = document.querySelector('[data-testid="chat-mode-divider"]');
    if (!segment || !plan || !normal || !divider) {
      throw new Error('mode switch elements missing');
    }

    const segmentRect = segment.getBoundingClientRect();
    const planRect = plan.getBoundingClientRect();
    const normalRect = normal.getBoundingClientRect();
    const dividerRect = divider.getBoundingClientRect();

    return {
      segmentCenter: segmentRect.left + segmentRect.width / 2,
      buttonBoundary: planRect.right,
      normalLeft: normalRect.left,
      dividerCenter: dividerRect.left + dividerRect.width / 2,
    };
  });

  expect(Math.abs(metrics.buttonBoundary - metrics.normalLeft)).toBeLessThan(0.5);
  expect(Math.abs(metrics.dividerCenter - metrics.segmentCenter)).toBeLessThan(0.75);
  expect(Math.abs(metrics.dividerCenter - metrics.buttonBoundary)).toBeLessThan(1);
});

test('a new chat keeps Nexus, advisor roles and quality through its first launch and the next turn', async ({ page }) => {
  await page.goto('/chat');
  const input = page.getByTestId('chat-input-textarea');
  await expect(input).toHaveAttribute('data-draft-key', '__new__');
  await input.fill('/nexus on');
  await input.press('Enter');
  await page.getByTestId('chat-nexus-confirm').click();
  await page.getByTestId('chat-architecture').click();
  const menu = page.getByTestId('architecture-menu');
  await menu.getByTestId('architecture-advanced').click();
  await selectNexaOption(menu.getByTestId('chat-quality-profile'), 'deep');
  await menu.getByTestId('architecture-roles').click();
  await menu.getByTestId('architecture-role-analyst').click();
  await menu.locator('[data-model="analysis-model"]').click();
  await menu.getByTestId('architecture-apply').click();
  const submitted = () => page.evaluate(() => (window as any).__slashAgentChatCalls__[0]);
  const policy = {
    powerMode: 'nexus', collaborationMode: 'mixtureOfAgents', moaPreset: 'custom', orchestrationProfile: 'deep',
    moaRoles: { analyst: {connectionId:'cfg-slash', model:'analysis-model'} },
  };
  await input.fill('First task');
  await input.press('Enter');
  await expect(page).toHaveURL(/\/chat\/conv-slash$/);
  await expect(input).toHaveAttribute('data-draft-key', 'conv-slash');
  await expect.poll(submitted).toMatchObject(policy);
  await expect(page.getByTestId('chat-nexus-mode-banner')).toBeVisible();
  await expect(page.getByTestId('architecture-active-preset')).toBeVisible();

  await page.goto('/chat');
  await expect(input).toHaveAttribute('data-draft-key', '__new__');
  await expect(page.getByTestId('chat-nexus-mode-banner')).toHaveCount(0);
  await expect(page.getByTestId('architecture-active-preset')).toHaveCount(0);
  await page.goto('/chat/conv-slash');
  await expect(page.getByTestId('chat-nexus-mode-banner')).toBeVisible();
  await input.fill('Second task');
  await input.press('Enter');
  await expect.poll(submitted).toMatchObject(policy);
  await input.fill('/nexus off');
  await input.press('Enter');
  await input.fill('/moa off');
  await input.press('Enter');
  await expect(page.getByTestId('chat-nexus-mode-banner')).toHaveCount(0);
  await expect(page.getByTestId('architecture-active-preset')).toHaveCount(0);
  await page.reload();
  await expect(input).toHaveAttribute('data-draft-key', 'conv-slash');
  await input.fill('Single actor');
  await input.press('Enter');
  await expect.poll(submitted).toMatchObject({powerMode:'standard', collaborationMode:'direct', orchestrationProfile:'deep'});
});

test('Nexus mode explains its cost, persists per conversation, and reaches the backend', async ({ page }) => {
  await page.goto('/chat/conv-slash');
  await page.getByTestId('chat-architecture').click();
  await page.getByTestId('architecture-expand').click();

  const nexusSwitch = page.getByTestId('chat-nexus-mode');
  await expect(nexusSwitch).toHaveAttribute('aria-pressed', 'false');
  await nexusSwitch.click();

  const dialog = page.getByTestId('chat-nexus-dialog');
  await expect(dialog).toBeVisible();
  await expect(page.getByRole('dialog', { name: 'About Nexus mode' })).toHaveCSS('opacity', '1');
  await expect(dialog).toContainText('budgets are resolved from the active endpoint and quality policy');
  await expect(dialog).toContainText('same blind spot');
  await page.getByTestId('chat-nexus-confirm').click();

  await expect(page.getByTestId('nexus-activation-effect')).toBeVisible();
  await expect(page.getByTestId('nexus-activation-effect')).toBeHidden();
  await expect(nexusSwitch).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByTestId('chat-nexus-mode-banner')).toContainText('dedicated verifier/judge lanes');

  await page.getByTestId('chat-input-textarea').fill('Review the cross-module change');
  await page.getByTestId('chat-send').click();
  await expect.poll(
    () => page.evaluate(() =>
      (window as unknown as { __slashAgentChatCalls__: Array<Record<string, unknown>> })
        .__slashAgentChatCalls__[0]?.powerMode,
    ),
  ).toBe('nexus');

  await page.reload();
  await page.getByTestId('chat-architecture').click();
  await page.getByTestId('architecture-expand').click();
  await expect(page.getByTestId('chat-nexus-mode')).toHaveAttribute('aria-pressed', 'true');
  await page.getByTestId('chat-nexus-mode').click();
  await expect(page.getByTestId('chat-nexus-mode')).toHaveAttribute('aria-pressed', 'false');

  await page.getByTestId('chat-nexus-mode').click();
  await expect(dialog).toBeHidden();
  await expect(page.getByTestId('chat-nexus-mode')).toHaveAttribute('aria-pressed', 'true');
  await page.getByTestId('chat-nexus-mode-banner').getByRole('button', { name: 'Details' }).click();
  await expect(dialog).toBeVisible();
});

test('Nexus activation respects reduced-motion preferences', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto('/chat/conv-slash');
  await page.getByTestId('chat-architecture').click();
  await page.getByTestId('architecture-expand').click();

  await page.getByTestId('chat-nexus-mode').click();
  await page.getByTestId('chat-nexus-confirm').click();

  await expect(page.getByTestId('chat-nexus-mode')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByTestId('nexus-activation-effect')).toHaveCount(0);
});

test('the orchestrator leaves Nexus controls clickable as the empty composer grows', async ({page}, info) => {
  await page.emulateMedia({reducedMotion:'reduce'});
  await page.goto('/chat/conv-slash');
  const composer = page.getByTestId('chat-composer-layout');
  await expect(composer).toHaveAttribute('data-placement','center');
  await page.getByTestId('chat-architecture').click();
  await page.getByTestId('architecture-expand').click();
  const dock = page.getByTestId('fleet-dock');
  await dock.getByTestId('chat-nexus-mode').click();
  await page.getByTestId('chat-nexus-confirm').click();
  const details = page.getByTestId('chat-nexus-mode-banner').getByRole('button',{name:'Details'});
  await expect(details).toBeVisible();
  await expect(composer).toHaveAttribute('data-placement','bottom');
  for (const [width,height] of [[1360,900],[1024,640]]) {
    await page.setViewportSize({width,height});
    await page.getByTestId('chat-input-textarea').fill(Array(height===640 ? 4 : 1).fill('Draft').join('\n'));
    await expect.poll(()=>details.evaluate(button=>{
      const panel=document.querySelector('[data-testid="fleet-dock"]')!.getBoundingClientRect();
      const target=button.getBoundingClientRect();
      return panel.height>0 && panel.bottom<=target.top &&
        button.contains(document.elementFromPoint(target.left+target.width/2,target.top+target.height/2));
    })).toBe(true);
  }
  await page.screenshot({path:info.outputPath('nexus-orchestrator-short.png')});
  await details.click();
  await expect(page.getByTestId('chat-nexus-dialog')).toBeVisible();
  await page.keyboard.press('Escape');
  await dock.getByRole('button',{name:'Close',exact:true}).click();
  await expect(composer).toHaveAttribute('data-placement','center');
  await expectDraft(page.getByTestId('chat-input-textarea'),'Draft\nDraft\nDraft\nDraft');
});

test('the unified quality select supports Home End Enter and Escape', async ({ page }) => {
  await page.goto('/chat/conv-slash');
  await page.getByTestId('chat-architecture').click();
  await page.getByTestId('architecture-expand').click();
  await page.getByTestId('architecture-advanced').click();
  const trigger = page.getByTestId('chat-quality-profile');

  await trigger.focus();
  await trigger.press('ArrowDown');
  await page.getByRole('option').last().press('End');
  await page.getByRole('option').last().press('Enter');
  await expect(trigger).toHaveAttribute('data-value', 'custom');

  await trigger.press('ArrowDown');
  await page.getByRole('option').first().press('Home');
  await page.getByRole('option').first().press('Escape');
  await expect(trigger).toBeFocused();
});

test('MoA and orchestration profiles remain independent from Nexus and reach the backend', async ({ page }) => {
  await page.goto('/chat/conv-slash');
  await page.getByTestId('chat-architecture').click();
  await page.getByTestId('architecture-expand').click();

  await page.getByTestId('team-codeUltra').click();
  await expect(page.getByTestId('architecture-active-preset')).toContainText('Code Review');
  await expect(page.getByTestId('chat-nexus-mode')).toHaveAttribute('aria-pressed', 'false');
  await page.getByTestId('architecture-advanced').click();
  await expect(page.getByTestId('chat-quality-profile')).toHaveAttribute('data-value','codeUltra');
  await expect(page.getByTestId('chat-architecture')).toHaveAttribute('title', /Code Ultra/);
  await expect(page.getByTestId('chat-quality-control')).toHaveAttribute('title',/provider reasoning stays separate/);

  await page.getByTestId('chat-nexus-mode').click();
  await page.getByTestId('chat-nexus-confirm').click();
  await expect(page.getByTestId('chat-nexus-mode')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByTestId('architecture-active-preset')).toContainText('Code Review');

  await page.getByTestId('chat-input-textarea').fill('Review and verify the implementation');
  await page.getByTestId('chat-send').click();
  await expect.poll(
    () => page.evaluate(() => {
      const request = (window as unknown as { __slashAgentChatCalls__: Array<Record<string, unknown>> })
        .__slashAgentChatCalls__[0];
      return [
        request?.powerMode,
        request?.collaborationMode,
        request?.moaPreset,
        request?.orchestrationProfile,
      ];
    }),
  ).toEqual(['nexus', 'mixtureOfAgents', 'crossModelCodeReview', 'codeUltra']);

  await page.reload();
  await page.getByTestId('chat-architecture').click();
  await page.getByTestId('architecture-expand').click();
  await expect(page.getByTestId('chat-nexus-mode')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByTestId('architecture-active-preset')).toContainText('Code Review');
  await page.getByTestId('chat-nexus-mode').click();
  await expect(page.getByTestId('chat-nexus-mode')).toHaveAttribute('aria-pressed', 'false');
  await expect(page.getByTestId('architecture-active-preset')).toBeVisible();
});

test('Custom orchestration exposes bounded runtime controls', async ({ page }) => {
  await page.goto('/chat/conv-slash');
  await page.getByTestId('chat-architecture').click();
  await page.getByTestId('architecture-expand').click();
  await page.getByTestId('architecture-advanced').click();
  await selectNexaOption(page.getByTestId('chat-quality-profile'), 'custom');
  await expect(page.getByTestId('chat-quality-custom-maxCallsPerTurn')).toHaveValue('');
  await page.getByTestId('chat-quality-custom-maxIterations').fill('48');
  await page.getByTestId('chat-quality-custom-maxParallel').fill('8');
  await page.getByTestId('chat-quality-custom-maxCallsPerTurn').fill('128');
  await page.getByTestId('chat-quality-custom-delegatedTokenBudget').fill('96000');
  await page.getByTestId('chat-quality-custom-retryLimit').fill('3');
  await page.getByTestId('chat-quality-custom-minEvidenceSources').fill('4');
  await page.getByTestId('chat-quality-custom-verificationReservePercent').fill('40');
  await page.getByTestId('chat-input-textarea').fill('Run a custom verified workflow');
  await page.getByTestId('chat-send').click();

  await expect.poll(
    () => page.evaluate(() => {
      const request = (window as unknown as { __slashAgentChatCalls__: Array<Record<string, unknown>> })
        .__slashAgentChatCalls__[0];
      return request?.customOrchestration;
    }),
  ).toMatchObject({
    maxIterations: 48,
    maxParallel: 8,
    maxCallsPerTurn: 128,
    delegatedTokenBudget: 96000,
    retryLimit: 3,
    minEvidenceSources: 4,
    verificationReservePercent: 40,
  });
});

test('Architecture stays editable during a run and preserves the preset, roles and quality together', async ({page}, info) => {
  await page.goto('/chat/conv-slash');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Run the original task');
  await page.getByTestId('chat-send').click();
  await expect(page.getByTestId('chat-stop')).toBeVisible();
  await page.getByTestId('chat-architecture').click();
  const menu = page.getByTestId('architecture-menu');
  await expect(menu.getByTestId('architecture-next-turn')).toContainText('next new task');
  await menu.getByTestId('team-deep').click();
  await menu.getByTestId('architecture-roles').click();
  await menu.getByTestId('architecture-role-reviewer').click();
  await menu.locator('[data-model="analysis-model"]').click();
  await menu.screenshot({path: info.outputPath('architecture-streaming.png')});
  await menu.getByTestId('architecture-expand').click();
  const dock = page.getByTestId('fleet-dock');
  await expect(dock.getByTestId('architecture-role-reviewer')).toContainText('analysis-model');
  await dock.getByTestId('architecture-apply').click();
  await expect(page.getByTestId('chat-stop')).toBeVisible();
  const requests = () => page.evaluate(()=>(window as any).__slashAgentChatCalls__);
  expect(await requests()).toEqual([expect.objectContaining({collaborationMode:'direct',orchestrationProfile:'balanced'})]);
  await page.reload();
  await input.fill('Check the next task');
  await page.getByTestId('chat-send').click();
  await expect.poll(requests).toEqual([expect.objectContaining({
    collaborationMode:'mixtureOfAgents',moaPreset:'milestone',orchestrationProfile:'deep',
    moaRoles:{reviewer:expect.objectContaining({connectionId:'cfg-slash',model:'analysis-model'})},
  })]);
});

test('A single compact preset configures review and execution without extra choices', async ({page}, info) => {
  await page.setViewportSize({width:1024,height:640});
  await page.goto('/chat/conv-slash?locale=zh-CN');
  const trigger = page.getByTestId('chat-architecture');
  await trigger.click();
  const menu = page.getByTestId('architecture-menu');
  await expect(menu.getByTestId('team-researchUltra')).toBeVisible();
  expect(await menu.evaluate(el => el.scrollHeight <= el.clientHeight + 1)).toBe(true);
  await menu.screenshot({path:info.outputPath('compact-presets.png')});
  expect(await menu.getByTestId('chat-moa-preset').count()).toBe(0);
  await expect(menu.getByTestId('chat-quality-profile')).toBeHidden();
  await expect(menu.getByTestId('architecture-role-reviewer')).toBeHidden();
  await menu.getByRole('button',{name:'深度研究',exact:true}).click();
  await expect(trigger).toContainText('深度研究');
  await expect(menu.getByTestId('team-researchUltra')).toHaveAttribute('aria-pressed','true');
  await expect(page.getByTestId('chat-quality-profile-banner')).toHaveCount(0);
  await menu.getByTestId('architecture-roles').click();
  await menu.getByTestId('architecture-role-analyst').click();
  await menu.locator('[data-model="analysis-model"]').click();
  await menu.getByTestId('team-codeUltra').click();
  await expect(menu.getByTestId('architecture-role-analyst')).toContainText('analysis-model');
  await menu.getByTestId('team-researchUltra').click();
  await expect(menu.getByTestId('architecture-apply')).toBeEnabled();
  await page.keyboard.press('Escape');
  await page.reload();
  await expect(trigger).toContainText('深度研究');
  await page.getByTestId('chat-input-textarea').fill('查证材料');
  await page.getByTestId('chat-send').click();
  await expect.poll(()=>page.evaluate(()=>(window as any).__slashAgentChatCalls__[0])).toMatchObject({
    powerMode:'standard', collaborationMode:'mixtureOfAgents', moaPreset:'deepResearch', orchestrationProfile:'researchUltra',
  });
  expect(await page.evaluate(()=>(window as any).__slashAgentChatCalls__[0].moaRoles)).toBeUndefined();
});

test('Architecture explains next-task changes in Chinese and discards an unapplied advisor', async ({ page }, info) => {
  await page.goto('/chat/conv-slash?locale=zh-CN');
  await page.getByTestId('chat-input-textarea').fill('检查当前任务');
  await page.getByTestId('chat-send').click();
  await expect(page.getByTestId('chat-stop')).toBeVisible();
  const trigger = page.getByTestId('chat-architecture');
  await trigger.click();
  const menu = page.getByTestId('architecture-menu');
  await expect(menu.getByTestId('architecture-next-turn')).toContainText('下个新任务');
  await menu.getByTestId('team-balanced').click();
  await menu.getByTestId('architecture-roles').click();
  await menu.getByTestId('architecture-role-analyst').click();
  await menu.locator('[data-model="analysis-model"]').click();
  await expect(menu.getByTestId('architecture-apply')).toBeEnabled();
  await menu.screenshot({path: info.outputPath('architecture-zh.png')});
  await page.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await trigger.click();
  await menu.getByTestId('architecture-roles').click();
  await expect(menu.getByTestId('architecture-role-analyst')).not.toContainText('analysis-model');
  await expect(menu.getByTestId('team-balanced')).toHaveAttribute('aria-pressed','true');
  await expect(page.getByTestId('chat-stop')).toBeVisible();
});

test('Architecture assigns roles in the existing MoA contract and restores them on reload',async({page},info)=>{
  await page.goto('/chat/conv-slash');
  const trigger=page.getByTestId('chat-architecture');
  await trigger.click();
  const menu=page.getByTestId('architecture-menu');
  await expect(menu).toContainText('gpt-4.1');
  await menu.getByTestId('architecture-custom').click();
  for(const [role,model] of [['architect','design-model'],['analyst','analysis-model']]){
    await menu.getByTestId('architecture-role-'+role).click();
    await menu.locator('[data-model="'+model+'"]').click();
  }
  await expect(menu).toContainText('Advisors selected (2)');
  await page.screenshot({path:info.outputPath('architecture.png')});
  await menu.getByTestId('architecture-apply').click();
  await expect(page.getByTestId('architecture-active-preset')).toContainText('Custom');
  await page.reload();
  await trigger.click();
  await menu.getByTestId('architecture-roles').click();
  await expect(menu.getByTestId('architecture-role-analyst')).toContainText('analysis-model');
  await page.keyboard.press('Escape');
  await page.getByTestId('chat-input-textarea').fill('Implement this feature');
  await page.getByTestId('chat-send').click();
  await expect.poll(()=>page.evaluate(()=>(window as any).__slashAgentChatCalls__[0])).toMatchObject({
    collaborationMode:'mixtureOfAgents',moaPreset:'custom',moaRoles:{
      architect:{connectionId:'cfg-slash',model:'design-model',provider:'open_ai'},
      analyst:{connectionId:'cfg-slash',model:'analysis-model',provider:'open_ai'}
    }});
  const sent=await page.evaluate(()=>(window as any).__slashAgentChatCalls__[0]);
  expect(JSON.stringify(sent.moaRoles)).not.toContain('apiKey');
  expect(sent.moaRoles.reviewer).toBeUndefined();
  expect(sent.modelSelection?.model).toBe('gpt-4.1');
});

test('Architecture edits custom advisors and applies a unified review and execution policy',async({page})=>{
  await page.goto('/chat/conv-slash');
  const trigger=page.getByTestId('chat-architecture');
  await trigger.click();
  const menu=page.getByTestId('architecture-menu');
  await menu.getByTestId('team-deep').click();
  await menu.getByTestId('architecture-roles').click();
  await menu.getByTestId('add-advisor').click();
  await menu.getByTestId('advisor-name').fill('Accessibility');
  await menu.getByTestId('advisor-brief').fill('Check touch targets');
  await expect(menu.getByTestId('advisor-save')).toBeDisabled();
  await menu.getByTestId('advisor-route').click();
  await menu.locator('[data-model="analysis-model"]').click();
  await menu.getByTestId('advisor-save').click();
  await menu.getByTestId('advisor-0').click();
  await menu.getByTestId('advisor-brief').fill('Check touch targets and focus');
  await menu.getByTestId('advisor-save').click();
  await menu.getByTestId('architecture-apply').click();
  await page.reload();
  await trigger.click();
  await menu.getByTestId('architecture-roles').click();
  await expect(menu.getByTestId('advisor-0')).toContainText('Accessibility');
  await expect(menu.getByTestId('team-deep')).toHaveAttribute('aria-pressed','true');
  await menu.getByTestId('team-library').locator('summary').click();
  await menu.getByTestId('team-name').fill('UI review');
  await menu.getByTestId('team-save').click();
  await menu.getByTestId('architecture-direct').click();
  await expect(menu).toHaveCount(0);
  await page.reload();
  await trigger.click();
  await menu.getByTestId('team-library').locator('summary').click();
  await menu.getByTestId('team-load').click();
  await menu.getByTestId('architecture-roles').click();
  await expect(menu.getByTestId('advisor-0')).toContainText('Accessibility');
  await page.keyboard.press('Escape');
  await page.getByTestId('chat-input-textarea').fill('Check the controls');
  await page.getByTestId('chat-send').click();
  await expect.poll(()=>page.evaluate(()=>(window as any).__slashAgentChatCalls__[0])).toMatchObject({
    collaborationMode:'mixtureOfAgents',moaPreset:'milestone',orchestrationProfile:'deep',
    moaRoles:{advisors:[{name:'Accessibility',brief:'Check touch targets and focus',
      route:{connectionId:'cfg-slash',provider:'open_ai',model:'analysis-model'}}]}});
});

test('Worker routing keeps checked ACP, advisor review and actor separate across reload', async ({page},info)=>{
  await page.addInitScript(()=>Object.defineProperty(navigator,'platform',{value:'Win32',configurable:true}));
  await page.goto('/chat/conv-slash?workers=1&locale=zh-CN');
  const trigger=page.getByTestId('chat-architecture');
  const menu=page.getByTestId('architecture-menu');
  await trigger.click();
  await menu.getByTestId('team-codeUltra').click();
  await menu.getByTestId('architecture-roles').click();
  const tab = menu.getByTestId('chat-worker-tab');
  await expect(tab).toBeVisible({timeout:2000});
  await tab.click();
  await menu.getByTestId('worker-review').click();
  await expect(menu.getByTestId('worker-connection-acp-locked')).toBeDisabled();
  await expect(menu.getByTestId('worker-connection-acp-locked')).toContainText('隔离');
  await page.evaluate(()=>localStorage.setItem('e2e-worker-isolation','program'));
  await menu.getByTestId('worker-connection-acp-ready').click();
  await expect(menu.getByRole('status')).toContainText('WSL');
  await expect(menu.locator('[data-model="review-v3"]')).toHaveCount(0);
  await page.evaluate(()=>localStorage.removeItem('e2e-worker-isolation'));
  await menu.getByRole('button',{name:'重试',exact:true}).click();
  await expect(menu.locator('[data-model="provider-default"]')).toHaveCount(0);
  await menu.locator('[data-model="review-v3"]').click();
  await expect(menu.getByTestId('worker-review')).toContainText('review-v3');
  await expect(menu.getByTestId('worker-apply')).toBeInViewport({ratio:0.99});
  await menu.screenshot({path:info.outputPath('worker-routes-zh.png')});
  await menu.getByTestId('worker-apply').click();
  await page.reload();
  await trigger.click();
  await menu.getByTestId('architecture-roles').click();
  await tab.click();
  await expect(menu.getByTestId('worker-review')).toContainText('review-v3');
  await menu.getByTestId('worker-review').click();
  await menu.getByTestId('worker-connection-acp-ready').click();
  await menu.locator('[data-model="review-v2"]').click();
  await menu.getByTestId('team-library').locator('summary').click();
  await menu.getByTestId('team-name').fill('Review team');
  await expect(menu.getByTestId('team-save')).toBeDisabled();
  await menu.getByTestId('worker-routes').getByRole('button',{name:'取消'}).click();
  await menu.getByTestId('team-save').click();
  await expect(menu.getByTestId('team-load')).toContainText('review-v3');
  await expect(menu.getByTestId('team-load')).not.toContainText('review-v2');
  await page.keyboard.press('Escape');
  await page.getByTestId('chat-input-textarea').fill('检查代码改动');
  await page.getByTestId('chat-send').click();
  await expect.poll(()=>page.evaluate(()=>(window as any).__slashAgentChatCalls__[0])).toMatchObject({
    agentConfigId:'cfg-slash',powerMode:'standard',collaborationMode:'mixtureOfAgents',
    moaPreset:'crossModelCodeReview',orchestrationProfile:'codeUltra',
    workerRoutes:{review:{connectionId:'acp-ready',provider:'hermes',model:'review-v3',binding:'b'.repeat(64)}},
  });
  expect(await page.evaluate(()=>(window as any).__slashAgentChatCalls__[0].moaRoles)).toBeUndefined();
});

test('Copilot keeps a pinned worker model when the host profile changes and the chat reopens', async ({page}) => {
  await page.goto('/chat/conv-slash?copilot=1');
  const trigger = page.getByTestId('chat-architecture');
  const menu = page.getByTestId('architecture-menu');
  await trigger.click();
  await menu.getByTestId('worker-general').click();
  await menu.getByTestId('worker-connection-cfg-slash').click();
  await menu.locator('[data-model="analysis-model"]').click();
  await menu.getByTestId('worker-apply').click();
  await trigger.click();
  await menu.getByTestId('architecture-advanced').click();
  await selectNexaOption(menu.getByTestId('chat-quality-profile'), 'deep');
  await page.reload();
  await page.getByTestId('chat-input-textarea').fill('Delegate the independent checks.');
  await page.getByTestId('chat-send').click();
  await expect.poll(()=>page.evaluate(()=>(window as any).__slashAgentChatCalls__[0])).toMatchObject({
    agentConfigId:'cfg-slash',collaborationMode:'direct',orchestrationProfile:'deep',
    workerRoutes:{general:{provider:'github_copilot',connectionId:'cfg-slash',model:'analysis-model',binding:'a'.repeat(64)}},
  });
});

test('Architecture reopens the latest advisor receipts in the fleet alongside worker activity',async({page})=>{
  await page.goto('/chat/conv-slash?advisorRun=1');
  const history = page.getByTestId('advisor-review');
  await expect(history).toContainText('Interaction specialist');
  await expect(history).toContainText('Check keyboard navigation.');
  await expect(history).not.toContainText('Check controls');
  await page.getByTestId('fleet-pill').click();
  const panel=page.getByTestId('team-review');
  await expect(panel).toContainText('Interaction specialist');
  await expect(panel).toContainText('37 tokens');
  await expect(panel).toContainText('Check keyboard navigation.');
  await expect(panel).toContainText('Timed out');
  await expect(panel).not.toContainText('Check controls');
});
