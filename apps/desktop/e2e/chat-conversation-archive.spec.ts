import { draftText, expectDraft } from './draft-editor';
import { selectControl } from './select-control';
import { expect, test } from './timeline-test';

test('sidebar search opens a message hit and restores the history list', async ({ page }) => {
  await page.goto('/chat/conv-active');
  await page.getByRole('button', { name: 'Search all conversations', exact: true }).click();
  const input = page.getByRole('searchbox', { name: 'Search all conversations' });
  await expect(input).toBeFocused();
  await input.fill('藏在正文');
  await page.getByRole('button', { name: /Active conversation.*藏在正文/ }).click();
  await expect(page).toHaveURL(/conv-active\?message=m-anchor/);
  await expect(page.getByTestId('conversation-select-conv-active')).toBeVisible();
});

test('chat worktree keeps the draft and requires a snapshot decision before archive', async ({ page }, testInfo) => {
  await page.goto('/chat/conv-active'); await page.getByTestId('chat-input-textarea').waitFor();
  await page.evaluate(() => {
    const state = window as unknown as { __TAURI_INTERNALS__: { invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown> }; __worktreeActions: string[] };
    const original = state.__TAURI_INTERNALS__.invoke; state.__worktreeActions = [];
    let record: Record<string, unknown> | null = null;
    state.__TAURI_INTERNALS__.invoke = async (command, args) => {
      if (command === 'get_chat_worktree_cmd') return record;
      if (command === 'change_chat_worktree_cmd') {
        const action = String(args?.action); state.__worktreeActions.push(action);
        record = { id: 'worktree-one', conversationId: 'conv-active', path: 'D:/Nexa/chat-worktrees/one', branch: 'nexa/chat-one', startSha: 'a'.repeat(40), status: action === 'archive' ? 'archived' : 'ready', snapshotSha: action === 'create' ? null : 'b'.repeat(40), detail: null };
        return record;
      }
      return original(command, args);
    };
  });
  const input = page.getByTestId('chat-input-textarea'); await input.fill('Keep my worktree draft');
  await page.keyboard.press('Control+Shift+P'); const palette = page.getByRole('dialog', { name: /Command Palette/i });
  await palette.getByRole('combobox').fill('Chat worktree'); await palette.getByRole('option', { name: 'Chat worktree', exact: true }).click();
  const panel = page.getByTestId('chat-worktree-panel'); await expect(panel).toBeVisible();
  await panel.getByRole('textbox', { name: 'Starting reference' }).fill('main');
  await panel.getByRole('button', { name: 'Create worktree', exact: true }).click();
  await expect(panel).toContainText('nexa/chat-one');
  await expect(panel.getByRole('button', { name: 'Archive with snapshot' })).toBeDisabled();
  await panel.getByRole('checkbox').check();
  await page.screenshot({ path: testInfo.outputPath('chat-worktree.png') });
  await panel.getByRole('button', { name: 'Archive with snapshot' }).click();
  await expect(panel).toContainText('archived');
  await panel.getByRole('button', { name: 'Restore snapshot' }).click(); await expect(panel).toContainText('ready');
  await page.keyboard.press('Escape'); await expectDraft(input, 'Keep my worktree draft');
  await input.fill('/worktree'); await page.keyboard.press('Enter'); await expect(panel).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as { __worktreeActions: string[] }).__worktreeActions)).toEqual(['create', 'archive', 'restore']);
});

test('MCP resources and prompt templates are reviewed before adding text to the draft', async ({ page }, testInfo) => {
  await page.goto('/chat/conv-active'); await page.getByTestId('chat-input-textarea').waitFor();
  await page.evaluate(() => {
    const state = window as unknown as { __TAURI_INTERNALS__: { invoke: (command:string,args?:Record<string,unknown>) => Promise<unknown> }; __mcpReads:Array<Record<string,unknown>> };
    const original = state.__TAURI_INTERNALS__.invoke; state.__mcpReads = [];
    state.__TAURI_INTERNALS__.invoke = async (command,args) => {
      if (command === 'list_mcp_servers_cmd') return [{ id:'knowledge',name:'Knowledge',enabled:true }];
      if (command === 'get_mcp_content_catalog_cmd') return { authorityEpoch:7,complete:true,diagnostics:null,resources:[{ name:'Report',uri:'notes://report' }],resourceTemplates:[{name:'Note',uriTemplate:'notes://{id}'}],prompts:[{name:'summarize',arguments:[{name:'topic',required:true}]}] };
      if (command === 'read_mcp_content_cmd') {
        state.__mcpReads.push(args!); const request=args?.request as { action:string };
        const content=request.action === 'get_prompt' ? 'Selected prompt template' : 'Quarterly report evidence';
        return { content,isError:false,artifacts:{ kind:'mcpToolResult',version:1,contentBlocks:[{type:'text',text:content}],notices:[] } };
      }
      return original(command,args);
    };
  });
  const input=page.getByTestId('chat-input-textarea'); await input.fill('Keep my draft');
  await page.keyboard.press('Control+Shift+P'); const palette=page.getByRole('dialog',{name:/command palette/i});
  await palette.getByRole('combobox').fill('MCP resources'); await palette.getByRole('option',{name:'MCP resources and prompts',exact:true}).click();
  const panel=page.getByTestId('mcp-content-panel'); await selectControl(panel.getByRole('combobox',{name:'Connector',exact:true}), 'knowledge');
  await selectControl(panel.getByRole('combobox',{name:'Resources',exact:true}), 'notes://report');
  expect(await page.evaluate(() => (window as unknown as {__mcpReads:unknown[]}).__mcpReads)).toEqual([]);
  await panel.getByRole('button',{name:'Read content',exact:true}).click(); await expect(panel).toContainText('Quarterly report evidence');
  await page.screenshot({path:testInfo.outputPath('mcp-resources.png')});
  await panel.getByRole('button',{name:'Add text to draft'}).click(); await expect(panel).toBeHidden(); await expectDraft(input, /Keep my draft\n\nMCP · Knowledge · notes:\/\/report\nQuarterly report evidence/);
  await input.fill('/mcp-context'); await page.keyboard.press('Enter'); await expect(panel).toBeVisible();
  await selectControl(panel.getByRole('combobox',{name:'Connector',exact:true}), 'knowledge');
  await selectControl(panel.getByRole('combobox',{name:'Resources',exact:true}), 'notes://{id}');
  await panel.getByRole('textbox',{name:'id',exact:true}).fill('folder/private');
  await panel.getByRole('button',{name:'Read content',exact:true}).click(); await expect(panel).toContainText('Quarterly report evidence');
  await page.screenshot({path:testInfo.outputPath('mcp-resource-template.png')});
  await selectControl(panel.getByRole('combobox',{name:'Content type',exact:true}), 'prompt');
  await selectControl(panel.getByRole('combobox',{name:'Prompt templates',exact:true}), 'summarize');
  await expect(panel.getByRole('button',{name:'Read content',exact:true})).toBeDisabled();
  await panel.getByRole('textbox',{name:'topic *',exact:true}).fill('quarter');
  await panel.getByRole('button',{name:'Read content',exact:true}).click(); await expect(panel).toContainText('Selected prompt template');
  const reads=await page.evaluate(() => (window as unknown as {__mcpReads:Array<{authorityEpoch:number;request:{action:string;arguments?:Record<string,string>}}>}).__mcpReads);
  expect(reads.map(read => read.authorityEpoch)).toEqual([7,7,7]);
  expect(reads[1].request).toEqual({action:'read_resource_template',uri_template:'notes://{id}',arguments:{id:'folder/private'}});
  expect(reads[2].request.arguments).toEqual({topic:'quarter'});
});

test('project checks require explicit enablement and expose receipts through hooks command', async ({ page }, testInfo) => {
  await page.goto('/chat/conv-active');
  await page.getByTestId('chat-input-textarea').waitFor();
  await page.evaluate(() => {
    const state = window as unknown as { __TAURI_INTERNALS__: { invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown> }; __hookSaves: unknown[] };
    state.__hookSaves = [];
    const original = state.__TAURI_INTERNALS__.invoke;
    let hooks: Array<Record<string, unknown>> = [];
    state.__TAURI_INTERNALS__.invoke = async (command, args) => {
      if (command === 'get_project_hooks_cmd') return {
        hooks, runs: hooks.length ? [{ id:'run-1',event:'before_complete',status:'failed',detail:'check: test assertions failed',createdAt:'2026-10-03 08:00:00' }] : [],
        catalog: { errors:[],tools:[{ name:'check',manifestHash:'a'.repeat(64),commandPreview:'npm test',runnable:true,warnings:[] }] },
      };
      if (command === 'save_project_hook_cmd') {
        state.__hookSaves.push(args);
        const hook = { ...(args?.hook as Record<string, unknown>),id:'hook-1' }; hooks = [hook]; return hook;
      }
      if (command === 'delete_project_hook_cmd') { hooks = []; return null; }
      return original(command, args);
    };
  });
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Keep this draft');
  await page.keyboard.press('Control+Shift+P');
  const palette = page.getByRole('dialog', { name:/command palette/i });
  await palette.getByRole('combobox').fill('Project checks');
  await palette.getByRole('option', { name:'Project checks',exact:true }).click();
  const panel = page.getByTestId('project-hooks-panel');
  await selectControl(panel.getByRole('combobox', { name:'Project tool',exact:true }), `check:${'a'.repeat(64)}`);
  await expect(panel).toContainText('npm test');
  expect(await page.evaluate(() => (window as unknown as { __hookSaves: unknown[] }).__hookSaves)).toEqual([]);
  await panel.getByRole('button', { name:'Enable check',exact:true }).click();
  await expect(panel.getByRole('button', { name:'Disable',exact:true })).toBeVisible();
  await panel.locator('summary').click();
  await expect(panel).toContainText('check: test assertions failed');
  await page.screenshot({ path:testInfo.outputPath('project-checks.png') });
  await panel.getByRole('button', { name:'Disable',exact:true }).click();
  await expect(panel).toContainText('Disabled');
  await page.keyboard.press('Escape'); await expectDraft(input, 'Keep this draft');
  await input.fill('/hooks'); await page.keyboard.press('Enter'); await expect(panel).toBeVisible();
  const saves = await page.evaluate(() => (window as unknown as { __hookSaves:Array<{ projectId:string;hook:{enabled:boolean;manifestHash:string;event:string} }> }).__hookSaves);
  expect(saves.map(save => save.hook.enabled)).toEqual([true,false]);
  expect(saves.every(save => save.projectId === 'project-legacy' && save.hook.manifestHash === 'a'.repeat(64) && save.hook.event === 'before_complete')).toBe(true);
});

test('project file rules share a local command and inspector without changing the draft', async ({ page }, testInfo) => {
  await page.goto('/chat/conv-active');
  await page.getByTestId('chat-input-textarea').waitFor();
  await page.evaluate(() => {
    const state = window as unknown as { __TAURI_INTERNALS__: { invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown> }; __ruleRequests: unknown[] };
    state.__ruleRequests = [];
    const original = state.__TAURI_INTERNALS__.invoke;
    state.__TAURI_INTERNALS__.invoke = async (command, args) => {
      if (command !== 'get_project_rules_cmd') return original(command, args);
      state.__ruleRequests.push(args);
      const child = args?.path === 'src/example.ts';
      return { revision: child ? 'child-snapshot' : 'root-snapshot', diagnostics: [], files: [{
        path: child ? 'D:/Project/src/AGENTS.md' : 'D:/Project/AGENTS.md',
        scope: child ? 'D:/Project/src' : 'D:/Project',
        revision: child ? 'updated-child-revision' : 'root-revision',
        content: child ? 'Run the frontend verification.' : 'Preserve manually entered report cells.',
        truncated: false,
      }] };
    };
  });
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Keep my draft');
  await page.keyboard.press('Control+Shift+P');
  const palette = page.getByRole('dialog', { name: /command palette/i });
  await palette.getByRole('combobox').fill('File rules');
  await palette.getByRole('option', { name: 'File rules', exact: true }).click();
  const panel = page.getByTestId('workspace-rules-panel');
  await expect(panel).toBeVisible();
  await panel.locator('summary').click();
  await expect(panel).toContainText('Preserve manually entered report cells.');
  await panel.getByRole('textbox', { name: 'File or folder path (optional)' }).fill('src/example.ts');
  await panel.getByRole('button', { name: 'Refresh rules' }).click();
  await expect(panel.locator('summary')).toHaveText('D:/Project/src/AGENTS.md');
  await panel.locator('summary').click();
  await expect(panel).toContainText('Run the frontend verification.');
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  await expectDraft(input, 'Keep my draft');
  await input.fill('/rules');
  await page.keyboard.press('Enter');
  await expect(panel).toBeVisible();
  await expect(panel.locator('summary')).toHaveText('D:/Project/AGENTS.md');
  const requests = await page.evaluate(() => (window as unknown as { __ruleRequests: Array<{ projectId: string; conversationId: string | null; path: string | null }> }).__ruleRequests);
  expect(requests.every(request => request.projectId === 'project-legacy' && request.conversationId === 'conv-active')).toBe(true);
  expect(requests.some(request => request.path === 'src/example.ts')).toBe(true);
  await panel.locator('summary').click();
  await page.screenshot({ path: testInfo.outputPath('workspace-file-rules.png') });
});

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', new URLSearchParams(location.search).get('locale') ?? 'en');
    localStorage.setItem('active-project-id', 'project-legacy');

    const nowIso = new Date().toISOString();
    const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value)) as T;
    const activeConversation = {
      id: 'conv-active',
      title: 'Active conversation',
      provider: 'open_ai',
      model: 'gpt-4.1',
      systemPrompt: 'Legacy copied project prompt',
      collectionContext: null,
      projectId: 'project-legacy',
      personaId: 'programmer',
      initialAutoTitlePending: false,
      archivedAt: null,
      createdAt: nowIso,
      updatedAt: nowIso,
    };
    const archivedConversation = {
      ...activeConversation,
      id: 'conv-archived',
      title: 'Archived conversation',
      archivedAt: nowIso,
    };
    const archivedMessages = [
      {
        id: 'msg-archived-user',
        conversationId: 'conv-archived',
        role: 'user',
        content: 'Keep this archived question available.',
        toolCallId: null,
        toolCalls: [],
        artifacts: null,
        tokenCount: 8,
        createdAt: nowIso,
        sortOrder: 0,
        thinking: null,
        imageAttachments: null,
      },
      {
        id: 'msg-archived-assistant',
        conversationId: 'conv-archived',
        role: 'assistant',
        content: 'This archived answer remains readable.',
        toolCallId: null,
        toolCalls: [],
        artifacts: null,
        tokenCount: 8,
        createdAt: nowIso,
        sortOrder: 1,
        thinking: null,
        imageAttachments: null,
      },
    ];
    let active = [activeConversation];
    if (new URL(location.href).searchParams.has('otherProject')) {
      active.push({ ...activeConversation, id: 'conv-elsewhere', title: 'Other project', projectId: 'project-elsewhere' });
    }
    let archived = [archivedConversation];
    const projects = [{
      id: 'project-legacy', name: 'Legacy project', description: '', icon: 'folder',
      color: '#3b82f6', systemPrompt: 'Current live project prompt', sourceScope: null,
      archived: false, createdAt: nowIso, updatedAt: nowIso,
    }];
    const pins = new Set<string>();
    const commands: string[] = [];
    const createConversationArgs: Array<Record<string, unknown>> = [];

    const defaultAgentConfig = {
      id: 'cfg-archive',
      name: 'Archive Config',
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

    const callbackMap = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handlerId: number }>();
    let callbackSeq = 1;
    let listenerSeq = 1;

    const invoke = async (cmd: string, args: Record<string, unknown> = {}) => {
      commands.push(cmd);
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
        case 'list_agent_configs_cmd':
          return [clone(defaultAgentConfig)];
        case 'get_model_context_window':
          return 1047576;
        case 'get_wizard_state_cmd':
          return { completed: true, language: 'en', aiProvider: 'open_ai', sourceAdded: true };
        case 'workspace_pins':
          if (Array.isArray(args.legacy)) {
            for (const id of args.legacy) {
              if ([...active, ...archived].some(conversation => conversation.id === id)) pins.add(id);
            }
          }
          if (typeof args.id === 'string') {
            if (args.pinned === true) pins.add(args.id);
            if (args.pinned === false) pins.delete(args.id);
          }
          return [...pins];
        case 'search_chat_history_cmd':
          return { items: args?.query === '藏在正文' ? [{ id: 'conv-active', title: 'Active conversation', messageId: 'm-anchor', messageOrder: 1, snippet: '藏在正文里的句子' }] : [], next: null };
        case 'list_conversations_cmd':
          return clone(active);
        case 'create_conversation_cmd': {
          createConversationArgs.push(clone(args));
          if (localStorage.getItem('e2e-fail-next-conversation-create') === '1') {
            localStorage.removeItem('e2e-fail-next-conversation-create');
            throw new Error('Injected conversation create failure');
          }
          if (localStorage.getItem('e2e-delay-conversation-create') === '1') {
            await new Promise((resolve) => setTimeout(resolve, 300));
          }
          const conversation = {
            ...activeConversation,
            id: 'conv-new',
            title: '',
            systemPrompt: String(args.systemPrompt ?? ''),
            projectId: args.projectId == null ? null : String(args.projectId),
            personaId: args.personaId == null ? null : String(args.personaId),
          };
          active = [conversation, ...active];
          return clone(conversation);
        }
        case 'list_archived_conversations_cmd':
          return clone(archived);
        case 'archive_conversation_cmd': {
          const id = String(args.id ?? '');
          const conversation = active.find((item) => item.id === id);
          if (!conversation) return null;
          active = active.filter((item) => item.id !== id);
          const next = { ...conversation, archivedAt: new Date().toISOString() };
          archived = [next, ...archived];
          return clone(next);
        }
        case 'unarchive_conversation_cmd': {
          const id = String(args.id ?? '');
          const conversation = archived.find((item) => item.id === id);
          if (!conversation) return null;
          archived = archived.filter((item) => item.id !== id);
          const next = { ...conversation, archivedAt: null };
          active = [next, ...active];
          return clone(next);
        }
        case 'delete_all_conversations_cmd': {
          const count = active.length;
          active = [];
          return count;
        }
        case 'delete_conversations_batch_cmd': {
          const ids = new Set(args.ids as string[]);
          if (localStorage.getItem('e2e-delay-conversation-delete') === '1') {
            localStorage.removeItem('e2e-delay-conversation-delete');
            await new Promise((resolve) => setTimeout(resolve, 750));
          }
          if (localStorage.getItem('e2e-reject-conversation-delete') === '1') {
            throw new Error('Cannot delete a conversation with an active task');
          }
          const before = active.length + archived.length;
          if (args.scope !== 'archived') active = active.filter(item => !ids.has(item.id));
          if (args.scope !== 'active') archived = archived.filter(item => !ids.has(item.id));
          return before - active.length - archived.length;
        }
        case 'delete_conversation_cmd': {
          const id = String(args.id ?? '');
          active = active.filter((item) => item.id !== id);
          archived = archived.filter((item) => item.id !== id);
          return null;
        }
        case 'agent_chat_cmd':
          if (localStorage.getItem('e2e-fail-next-agent-launch') === '1') {
            localStorage.removeItem('e2e-fail-next-agent-launch');
            throw new Error('Injected agent launch failure');
          }
          if (localStorage.getItem('e2e-delay-next-agent-launch') === '1') {
            localStorage.removeItem('e2e-delay-next-agent-launch');
            await new Promise((resolve) => setTimeout(resolve, 300));
          }
          return null;
        case 'get_conversation_cmd': {
          const id = String(args.id ?? '');
          const conversation = [...active, ...archived].find((item) => item.id === id);
          return [
            clone(conversation),
            id === 'conv-archived' ? clone(archivedMessages) : [],
          ];
        }
        case 'get_conversation_turns_cmd':
        case 'get_agent_task_runs_cmd':
        case 'list_sources':
        case 'get_conversation_sources_cmd':
        case 'list_user_memories_cmd':
        case 'list_skills_cmd':
        case 'list_mcp_servers_cmd':
        case 'list_checkpoints_cmd':
        case 'list_project_memories_cmd':
          return [];
        case 'list_personas_cmd':
          return [
            {
              id: 'default',
              name: 'Default',
              description: 'Balanced assistant',
              instructions: '',
              enabled: true,
              builtin: true,
              defaultSkillIds: [],
              createdAt: nowIso,
              updatedAt: nowIso,
            },
            {
              id: 'programmer',
              name: 'Programmer',
              description: 'Software engineering assistant',
              instructions: 'Act as a programmer.',
              enabled: true,
              builtin: true,
              defaultSkillIds: [],
              createdAt: nowIso,
              updatedAt: nowIso,
            },
          ];
        case 'list_projects_cmd':
          return clone(projects);
        case 'get_project_cmd':
          return clone(projects.find(project => project.id === args.id));
        case 'update_project_cmd': {
          const input = args.input as Record<string, unknown>;
          const index = projects.findIndex(project => project.id === args.id);
          projects[index] = { ...projects[index], ...input };
          (window as any).__PROJECT_UPDATE_INPUT__ = clone(input);
          return clone(projects[index]);
        }
        case 'create_project_cmd': {
          const input = args.input as { name: string; workspaceRoots?: string[] };
          (window as any).__PROJECT_CREATE_INPUT__ = clone(input);
          const project = { ...projects[0], ...input, id: `project-${projects.length}` };
          projects.push(project);
          return clone(project);
        }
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

    (window as unknown as { __ARCHIVE_COMMANDS__: string[] }).__ARCHIVE_COMMANDS__ = commands;
    (window as unknown as { __CREATE_CONVERSATION_ARGS__: Array<Record<string, unknown>> })
      .__CREATE_CONVERSATION_ARGS__ = createConversationArgs;
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
      invoke,
      metadata: { currentWindow: { label: 'main' } },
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

test('conversation actions offer archive and delete with reversible archive', async ({ page }) => {
  await page.goto('/chat/conv-active');

  await page.getByTestId('conversation-item-conv-active').hover();
  await page.getByTestId('conversation-actions-trigger-conv-active').click();
  const actions = page.getByTestId('conversation-actions-conv-active');
  await expect(actions.getByRole('button', { name: 'Archive' })).toBeVisible();
  await expect(actions.getByRole('button', { name: 'Delete' })).toBeVisible();

  await actions.getByRole('button', { name: 'Archive' }).click();
  await expect(page.getByTestId('conversation-item-conv-active')).toBeHidden();
  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(page.getByTestId('conversation-item-conv-active')).toBeVisible();
});

test('delete all keeps a conversation created while Undo is available', async ({ page }) => {
  await page.clock.install();
  await page.goto('/chat/conv-active');
  await page.getByTestId('chat-sidebar-menu-trigger').click();
  await page.getByRole('button', { name: 'Delete All', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Undo' })).toBeVisible();
  await page.getByTestId('chat-history-sidebar').getByRole('button', { name: 'New Chat' }).click();
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('This conversation did not exist at deletion time.');
  await input.press('Enter');
  await expect(page).toHaveURL(/\/chat\/conv-new$/);
  await page.clock.fastForward(5500);
  await expect.poll(() => page.evaluate(async () => {
    const rows = await (window as any).__TAURI_INTERNALS__.invoke('list_conversations_cmd');
    return rows.map((row: { id: string }) => row.id);
  }), { timeout: 8000 }).toEqual(['conv-new']);
  await expect(page.getByTestId('conversation-item-conv-new')).toBeVisible();
  await expect(page.getByTestId('conversation-item-conv-active')).toHaveCount(0);
});

for (const action of ['Archive', 'Delete']) test(`${action} releases the selected composer and Undo restores its draft`, async ({ page }) => {
  await page.goto('/chat');
  await page.getByTestId('conversation-select-conv-active').click();
  const input = page.getByTestId('chat-input-textarea');
  await expect(input).toHaveAttribute('data-draft-key', 'conv-active');
  await input.fill('Keep this draft with the removed chat.');
  await page.getByTestId('conversation-item-conv-active').hover();
  await page.getByTestId('conversation-actions-trigger-conv-active').click();
  await page.getByTestId('conversation-actions-conv-active').getByRole('button', { name: action }).click();
  await expect(page).toHaveURL(/\/chat$/);
  await expect(input).toHaveAttribute('data-draft-key', '__new__:project-legacy', { timeout: 2500 });
  await expectDraft(input, '');
  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(page).toHaveURL(/\/chat\/conv-active$/);
  await expectDraft(input, 'Keep this draft with the removed chat.');
});

test('confirmed deletion clears local drafts and cached history without clearing a new draft', async ({ page }) => {
  await page.clock.install();
  await page.goto('/chat/conv-archived');
  const answer = page.getByText('This archived answer remains readable.');
  await expect(answer).toBeVisible();
  await page.getByTestId('archived-conversation-banner').getByRole('button', { name: 'Restore' }).click();
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Private draft in the conversation being deleted');
  await page.getByTestId('conversation-item-conv-archived').hover();
  await page.getByTestId('conversation-actions-trigger-conv-archived').click();
  await page.getByTestId('conversation-actions-conv-archived').getByRole('button', { name: 'Delete' }).click();
  await expect(answer).toHaveCount(0);
  await input.fill('Keep this separate draft');
  await page.clock.fastForward(5500);
  await expect.poll(() => page.evaluate(async () => {
    const rows = await (window as any).__TAURI_INTERNALS__.invoke('list_conversations_cmd');
    return rows.map((row: { id: string }) => row.id);
  }), { timeout: 8000 }).toEqual(['conv-active']);
  await expectDraft(input, 'Keep this separate draft');
  await page.goBack();
  await expect(page).toHaveURL(/\/chat\/conv-archived$/);
  await expect(answer).toHaveCount(0);
  expect(await page.evaluate(() => sessionStorage.getItem('chat-input-drafts-v1'))).not.toContain('Private draft');
});

test('select all only deletes conversations in the visible project', async ({ page }) => {
  await page.clock.install();
  await page.goto('/chat/conv-active?otherProject');
  const sidebar = page.getByTestId('chat-history-sidebar');
  await sidebar.getByTestId('chat-sidebar-menu-trigger').click();
  await sidebar.getByRole('button', { name: 'Select', exact: true }).click();
  await sidebar.getByRole('checkbox').last().check();
  await expect(sidebar.getByText('1 selected', { exact: true })).toBeVisible({ timeout: 2000 });
  await sidebar.getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Undo' })).toBeVisible();
  await page.clock.fastForward(5500);
  await expect.poll(() => page.evaluate(async () => {
    const rows = await (window as any).__TAURI_INTERNALS__.invoke('list_conversations_cmd');
    return rows.map((row: { id: string }) => row.id);
  })).toEqual(['conv-elsewhere']);
});

test('a rejected delete restores the row without redirecting a newer conversation', async ({ page }) => {
  await page.clock.install();
  await page.goto('/chat/conv-active');
  await page.evaluate(() => localStorage.setItem('e2e-reject-conversation-delete', '1'));
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Keep this unsent draft when deletion is rejected.');
  await page.getByTestId('conversation-item-conv-active').hover();
  await page.getByTestId('conversation-actions-trigger-conv-active').click();
  await page.getByTestId('conversation-actions-conv-active').getByRole('button', { name: 'Delete' }).click();
  await expect(page.getByRole('button', { name: 'Undo' })).toBeVisible();
  await input.fill('Send this on a new conversation');
  await input.press('Enter');
  await expect(page).toHaveURL(/\/chat\/conv-new$/);
  await page.clock.fastForward(5500);
  await expect(page.getByTestId('conversation-item-conv-active')).toBeVisible();
  await expect(page).toHaveURL(/\/chat\/conv-new$/);
  await page.getByTestId('conversation-select-conv-active').click();
  await expectDraft(input, 'Keep this unsent draft when deletion is rejected.');
});

test('a chat restored by another client during archived deletion remains active', async ({ page }) => {
  await page.clock.install();
  await page.goto('/chat/conv-active');
  await page.getByTestId('chat-archive-nav').click();
  await page.getByTestId('archived-conversation-conv-archived').getByRole('button', { name: 'Delete' }).click();
  await expect(page.getByRole('button', { name: 'Undo' })).toBeVisible();
  await page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('unarchive_conversation_cmd', { id: 'conv-archived' }));
  await page.clock.fastForward(5500);
  await page.getByRole('button', { name: 'Back to conversations' }).click();
  await page.getByTestId('conversation-select-conv-archived').click();
  await expect(page.getByText('This archived answer remains readable.')).toBeVisible();
  await expect(page.getByTestId('chat-input-textarea')).toHaveAttribute('data-draft-key', 'conv-archived');
});

test('delete all preserves a chat archived on another client and its draft', async ({ page }) => {
  await page.clock.install();
  await page.goto('/chat/conv-active?otherProject');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Keep this draft with the newly archived conversation');
  await page.getByTestId('chat-sidebar-menu-trigger').click();
  await page.getByRole('button', { name: 'Delete All', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Undo' })).toBeVisible();
  await page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('archive_conversation_cmd', { id: 'conv-active' }));
  await page.clock.fastForward(5500);
  await expect.poll(() => page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('list_conversations_cmd'))).toEqual([]);
  await page.getByTestId('chat-archive-nav').click();
  await page.getByTestId('archived-conversation-conv-active').click();
  await page.getByTestId('archived-conversation-banner').getByRole('button', { name: 'Restore' }).click();
  await expectDraft(input, 'Keep this draft with the newly archived conversation');
});

test('an active run blocks delete all before the undo period', async ({ page }) => {
  await page.goto('/chat/conv-active');
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Start a task');
  await input.press('Enter');
  await expect(page.getByTestId('chat-stop')).toBeVisible();
  await page.getByTestId('chat-sidebar-menu-trigger').click();
  await page.getByRole('button', { name: 'Delete All', exact: true }).click();
  await expect(page.getByText('Stop the agent before archiving this conversation.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Undo' })).toHaveCount(0);
  await expect(page.getByTestId('conversation-item-conv-active')).toBeVisible();
});

test('a pending deletion stays hidden when chat remounts during the native write', async ({ page }) => {
  await page.clock.install();
  await page.goto('/chat/conv-active');
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = async (command: string, args: unknown) => {
      if (command === 'delete_conversations_batch_cmd') {
        await new Promise<void>(resolve => { (window as any).finishDelete = resolve; });
      }
      return original(command, args);
    };
  });
  await page.getByTestId('chat-sidebar-menu-trigger').click();
  await page.getByRole('button', { name: 'Delete All', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Undo' })).toBeVisible();
  await page.clock.fastForward(5500);
  await page.waitForFunction(() => typeof (window as any).finishDelete === 'function');
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await expect(page).toHaveURL(/\/settings/);
  await page.goBack();
  await expect(page.getByTestId('chat-input-textarea')).toBeEnabled();
  const row = page.getByTestId('conversation-item-conv-active');
  await expect(row).toHaveCount(0, { timeout: 2000 });
  await page.evaluate(() => (window as any).finishDelete());
  await expect.poll(() => page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('list_conversations_cmd'))).toEqual([]);
  await expect(row).toHaveCount(0);
});

test('conversation quick actions remain individually clickable', async ({ page }, testInfo) => {
  await page.goto('/chat/conv-active');
  const item = page.getByTestId('conversation-item-conv-active');

  expect(await item.evaluate((element) => ({
    rowIsSyntheticButton: element.getAttribute('role') === 'button',
    containsNestedButton: element.querySelector('button') !== null,
  }))).toEqual({
    rowIsSyntheticButton: false,
    containsNestedButton: true,
  });
  await expect(item.getByTestId('conversation-select-conv-active')).toHaveAttribute('type', 'button');
  await page.screenshot({ path: testInfo.outputPath('compact-conversation-sidebar.png') });

  await item.hover();
  const pin = item.getByRole('button', { name: 'Pinned' });
  const edit = item.getByRole('button', { name: 'Edit' });
  const move = item.getByRole('button', { name: 'Move to project' });
  for (const button of [pin, edit, move]) {
    await expect(button).toBeVisible();
    await expect(button).toBeEnabled();
    expect(await button.evaluate((element) => {
      const rect = element.getBoundingClientRect();
      const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
      return hit?.closest('button') === element;
    })).toBe(true);
  }

  // Leave the hovered row and operate its quick actions from the keyboard.
  await page.mouse.move(0, 0);
  await item.getByTestId('conversation-select-conv-active').focus();
  await page.keyboard.press('Tab');
  await expect(edit).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(move).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(item.getByTestId('conversation-actions-trigger-conv-active')).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(pin).toBeFocused();
  await expect(pin).toHaveAttribute('aria-pressed', 'false');
  await page.keyboard.press('Space');
  await expect(pin).toHaveAttribute('aria-pressed', 'true');
  await pin.click();
  await item.hover();
  await expect(pin).toHaveAttribute('aria-pressed', 'false');
  await item.getByRole('button', { name: 'Edit' }).click();
  await expect(item.getByRole('textbox')).toBeVisible();
  await item.getByRole('button', { name: 'Cancel' }).click();

  await item.hover();
  await item.getByRole('button', { name: 'Move to project' }).click();
  const moveMenu = page.getByTestId('conversation-move-menu');
  await expect(moveMenu.getByText('Move to Project', { exact: true })).toBeVisible();
  await expect(moveMenu.getByRole('menuitem', { name: 'Legacy project' })).toBeVisible();
  expect(await moveMenu.evaluate((element) => element.parentElement === document.body)).toBe(true);
});

test('archive feedback remains an overlay and never participates in the app layout', async ({ page }) => {
  await page.goto('/chat/conv-active');

  const appMain = page.locator('main');
  const before = await appMain.boundingBox();
  if (!before) throw new Error('app main layout is not measurable');

  const removedSonnerStyles = await page.evaluate(() => {
    const styles = Array.from(document.querySelectorAll('style'));
    const sonnerStyles = styles.filter((style) => style.textContent?.includes('[data-sonner-toaster]'));
    sonnerStyles.forEach((style) => style.remove());
    return sonnerStyles.length;
  });
  expect(removedSonnerStyles).toBeGreaterThan(0);

  await page.getByTestId('conversation-item-conv-active').hover();
  await page.getByTestId('conversation-actions-trigger-conv-active').click();
  await page.getByTestId('conversation-actions-conv-active').getByRole('button', { name: 'Archive' }).click();
  await expect(page.getByRole('button', { name: 'Undo' })).toBeVisible();

  const notificationLayout = await page.locator('[data-sonner-toaster]').evaluate((toaster) => {
    const rect = toaster.getBoundingClientRect();
    const style = getComputedStyle(toaster);
    return {
      position: style.position,
      right: window.innerWidth - rect.right,
      bottom: window.innerHeight - rect.bottom,
      portaledToBody: toaster.closest('section')?.parentElement === document.body,
    };
  });
  const after = await appMain.boundingBox();
  if (!after) throw new Error('app main layout disappeared after archive feedback');

  expect(notificationLayout).toMatchObject({ position: 'fixed', portaledToBody: true });
  expect(notificationLayout.right).toBeGreaterThanOrEqual(0);
  expect(notificationLayout.bottom).toBeGreaterThanOrEqual(0);
  expect(after).toEqual(before);
});

test('desktop project icons show their localized names in the picker and preview', async ({ page }) => {
  await page.goto('/chat/conv-active?locale=fr');
  const sidebar = page.getByTestId('chat-history-sidebar');
  await sidebar.getByRole('button', { name: 'Legacy project', exact: true }).click();
  await sidebar.getByRole('button', { name: 'Nouveau projet', exact: true }).click();
  const editor = page.getByTestId('project-editor');
  const preview = editor.getByRole('button', { name: 'Apparence', exact: true });
  await preview.click();
  const photography = editor.getByRole('button', { name: 'Photographie', exact: true });
  await expect(photography).toHaveAttribute('title', 'Photographie');
  await photography.click();
  await expect(photography).toHaveAttribute('aria-pressed', 'true');
  await expect(preview.getByTitle('Photographie', { exact: true })).toBeVisible();
});

test('project editor stays above the glass sidebar and covers the viewport', async ({ page }, testInfo) => {
  await page.addInitScript(() => {
    const plugin = {
      manifestVersion: 2, kind: 'theme-resource', id: 'project-glass', name: 'Project Glass',
      theme: {
        baseTheme: 'light', mode: 'light',
        colors: {
          surface0: '#fff8f5', surface1: '#fff5f4', surface2: '#f9e8e8',
          surface3: '#efdada', surface4: '#e6cdcd', textPrimary: '#35252c',
          textSecondary: '#60424d', textTertiary: '#865c6b', accent: '#ce7292',
        },
        effects: { surfaceOpacity: 0.37, glassBlur: 23 },
        typography: {}, motion: {}, brand: {}, content: {}, components: {},
        background: {
          kind: 'gradient', value: 'linear-gradient(135deg, #dec2cd, #f4e8da)',
          opacity: 1, dim: 0.1, overlayColor: '#372932',
        },
      },
    };
    localStorage.setItem('nexa-theme-resource-plugins-v2', JSON.stringify([plugin]));
    localStorage.setItem('nexa-active-theme-v1', plugin.id);
  });
  await page.goto('/chat/conv-active');
  await expect(page.locator('html')).toHaveAttribute('data-theme-backdrop', 'true');
  const sidebar = page.getByTestId('chat-history-sidebar');
  await sidebar.getByRole('button', { name: 'Legacy project', exact: true }).click();
  await sidebar.getByRole('button', { name: 'New Project', exact: true }).click();
  const editor = page.getByRole('dialog');
  await expect(editor).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath('project-glass-wide.png') });
  const bounds = await editor.boundingBox();
  expect(bounds!.width).toBeGreaterThan(550);
  expect(Math.abs(bounds!.x + bounds!.width / 2 - page.viewportSize()!.width / 2)).toBeLessThan(2);
  await expect(page.getByPlaceholder('Enter project name...')).toBeFocused();
  await expect(page.getByTestId('modal-viewport')).toHaveCSS('width', '1360px');
  await expect(page.getByTestId('modal-viewport')).toHaveCSS('height', '900px');
  await page.getByPlaceholder('Enter project name...').pressSequentially('Glass project');
  await expect(page.getByPlaceholder('Enter project name...')).toHaveValue('Glass project');
  await page.getByLabel('Primary folder', { exact: true }).fill('D:/work/glass-project');
  for (const viewport of [{ width: 760, height: 700 }, { width: 580, height: 460 }]) {
    await page.setViewportSize(viewport);
    const rect = await editor.boundingBox();
    expect(rect!.x).toBeGreaterThanOrEqual(8);
    expect(rect!.y).toBeGreaterThanOrEqual(8);
    expect(rect!.x + rect!.width).toBeLessThanOrEqual(viewport.width - 8);
    expect(rect!.y + rect!.height).toBeLessThanOrEqual(viewport.height - 8);
    await expect(page.getByTestId('project-save')).toBeInViewport();
    expect(await page.getByTestId('project-save').evaluate((element) => {
      const rect = element.getBoundingClientRect();
      return element.contains(document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2));
    })).toBe(true);
  }
  await page.screenshot({ path: testInfo.outputPath('project-glass-compact.png') });
  await page.getByTestId('project-save').click();
  await expect(editor).toBeHidden();
  await expect(page.getByTestId('project-new-conversation')).toContainText('Glass project');
  await page.setViewportSize({ width: 1360, height: 900 });
  const assertCentered = async () => {
    await expect(editor).toBeVisible();
    const box = await editor.boundingBox();
    expect(Math.abs(box!.x + box!.width / 2 - 680)).toBeLessThan(2);
    await expect(page.getByTestId('modal-viewport')).toHaveCSS('width', '1360px');
  };
  await sidebar.getByRole('button', { name: 'Glass project', exact: true }).click();
  await sidebar.getByRole('button', { name: 'Edit', exact: true }).last().click();
  await assertCentered();
  await page.keyboard.press('Escape');
  await expect(editor).toBeHidden();
  await sidebar.getByRole('button', { name: 'Glass project', exact: true }).click();
  await sidebar.getByTestId('project-workspace-open').click();
  await assertCentered();
  await page.keyboard.press('Escape');
  await expect(editor).toBeHidden();
  await sidebar.getByRole('button', { name: 'Glass project', exact: true }).click();
  await sidebar.getByRole('button', { name: 'Project memory', exact: true }).click();
  await assertCentered();
  await page.keyboard.press('Escape');
  await expect(editor).toBeHidden();
  await sidebar.getByRole('button', { name: 'Glass project', exact: true }).click();
  await sidebar.getByRole('button', { name: 'Delete Project', exact: true }).last().click();
  await assertCentered();
  await editor.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(editor).toBeHidden();
});

test('project memory filters locally and edits the original record without losing a new draft', async ({ page }) => {
  await page.goto('/chat/conv-active');
  const sidebar = page.getByTestId('chat-history-sidebar');
  await sidebar.getByRole('button', { name: 'Legacy project', exact: true }).click();
  await page.evaluate(() => {
    const state = window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown> };
      memoryCalls: unknown[];
    };
    const original = state.__TAURI_INTERNALS__.invoke;
    state.memoryCalls = [];
    const memory = { id: 'original', projectId: 'project-legacy', kind: 'constraint', title: 'Reports',
      content: 'Export as PDF', pinned: true, conflictStatus: 'suspected', source: 'dream', updatedAt: '2026-01-01' };
    state.__TAURI_INTERNALS__.invoke = async (command, args) => {
      if (command === 'list_project_memories_cmd') {
        state.memoryCalls.push(command);
        return [memory, { ...memory, id:'other', title:'Unrelated', content:'Other topic', pinned:false, conflictStatus:'clear' }];
      }
      if (command === 'update_project_memory_cmd') {
        state.memoryCalls.push(args);
        return { ...memory, ...(args?.input as object) };
      }
      return original(command, args);
    };
  });
  await sidebar.getByRole('button', {name:'Project memory', exact:true}).click();
  const dialog = page.getByRole('dialog');
  const draft = dialog.locator('textarea');
  await draft.fill('Unfinished note');
  const search = dialog.getByRole('searchbox');
  await search.fill('missing');
  await expect(dialog.getByText('No results found')).toBeVisible();
  await search.fill('pdf');
  await expect(dialog.getByText('Unrelated')).toBeHidden();
  await dialog.getByRole('button', {name:'Edit', exact:true}).click();
  await expect(draft).toHaveValue('Export as PDF');
  await draft.fill('更'.repeat(2001));
  await expect(dialog.getByRole('button', {name:'Save', exact:true})).toBeDisabled();
  await draft.fill('Export as Markdown');
  await dialog.getByRole('button', {name:'Save', exact:true}).click();
  await expect(dialog.getByText('Export as Markdown')).toBeVisible();
  await expect(draft).toHaveValue('Unfinished note');
  expect(await page.evaluate(() => (window as unknown as {memoryCalls:unknown[]}).memoryCalls)).toEqual([
    'list_project_memories_cmd',
    {id:'original', input:{content:'Export as Markdown'}},
  ]);
});

test('creating a project opens its own new conversation and first send uses that project', async ({ page }, testInfo) => {
  await page.goto('/chat/conv-active');
  const sidebar = page.getByTestId('chat-history-sidebar');
  await page.getByRole('textbox', { name: 'Type a message...' }).fill('Draft for the legacy conversation');
  await sidebar.getByRole('button', { name: 'Legacy project', exact: true }).click();
  await sidebar.getByRole('button', { name: 'New Project', exact: true }).click();
  await page.getByPlaceholder('Enter project name...').fill('Fresh project');
  await page.getByLabel('Primary folder', { exact: true }).fill('D:\\work\\fresh-project');
  const editor = page.getByRole('dialog');
  await expect(editor).toBeVisible();
  const bounds = await editor.boundingBox();
  expect(bounds!.width).toBeGreaterThan(550);
  await page.screenshot({ path: testInfo.outputPath('new-project-editor.png') });
  await page.setViewportSize({ width: 760, height: 700 });
  await expect(page.getByTestId('project-save')).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath('new-project-editor-narrow.png') });
  await page.getByTestId('project-save').click();
  await expect(page).toHaveURL(/\/chat$/);
  await expect(page.getByTestId('project-new-conversation')).toContainText('Fresh project');
  await expect(page.getByTestId('task-home')).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__PROJECT_CREATE_INPUT__.workspaceRoots)).toEqual(['D:\\work\\fresh-project']);
  await expect(page.getByRole('textbox', { name: 'Type a message...' })).toBeVisible();
  await expect(page.getByTestId('chat-input-toolbar')).toBeVisible();
  await expect(sidebar.getByTestId('conversation-item-conv-active')).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__CREATE_CONVERSATION_ARGS__.length)).toBe(0);
  await page.screenshot({ path: testInfo.outputPath('new-project-conversation.png') });
  await page.setViewportSize({ width: 680, height: 820 });
  await expect.poll(() => page.getByTestId('chat-workspace-surface').evaluate(element => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: testInfo.outputPath('new-project-conversation-narrow.png') });
  await expect(page.getByTestId('task-home')).toHaveCount(0);
  await expectDraft(page.getByRole('textbox', { name: 'Type a message...' }), '');
  await page.getByRole('textbox', { name: 'Type a message...' }).fill('First task in the fresh project');
  await page.getByRole('textbox', { name: 'Type a message...' }).press('Enter');
  await expect.poll(() => page.evaluate(() => (window as any).__CREATE_CONVERSATION_ARGS__[0]?.projectId)).toBe('project-1');
  await expect(page).toHaveURL(/\/chat\/conv-new$/);
});

test('new chat cannot accept input under the previous conversation draft owner', async ({ page }) => {
  await page.goto('/chat/conv-active');
  await expect(page.getByTestId('chat-input-textarea')).toBeEnabled();
  const owner = await page.getByTestId('chat-history-sidebar').getByRole('button', { name: 'New Chat', exact: true })
    .evaluate(button => {
      button.click();
      const input = document.querySelector<HTMLElement>('[data-testid="chat-input-textarea"]');
      return { key: input?.dataset.draftKey, canType: input?.isContentEditable === true };
    });
  expect(owner.canType && owner.key !== '__new__:project-legacy').toBe(false);
});

test('project drafts remain separate and browser navigation restores the selected project', async ({ page }) => {
  await page.goto('/chat/conv-active');
  const sidebar = page.getByTestId('chat-history-sidebar');
  const input = page.getByTestId('chat-input-textarea');
  await sidebar.getByRole('button', { name: 'New Chat', exact: true }).click();
  await input.fill('Unsent legacy project draft');
  await sidebar.getByRole('button', { name: 'Legacy project', exact: true }).click();
  await sidebar.getByRole('button', { name: 'New Project', exact: true }).click();
  await page.getByPlaceholder('Enter project name...').fill('Fresh project');
  await page.getByTestId('project-save').click();
  await expectDraft(input, '');
  await input.fill('Unsent fresh project draft');
  await sidebar.getByRole('button', { name: 'Fresh project', exact: true }).click();
  await sidebar.getByRole('button', { name: 'Legacy project', exact: true }).click();
  await expect(page.getByTestId('project-new-conversation')).toContainText('Legacy project');
  await expectDraft(input, 'Unsent legacy project draft');
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = (command: string, args: any) => command === 'agent_chat_cmd'
      ? new Promise((_resolve, reject) => { (window as any).__rejectProjectDraft = () => reject(new Error('Workspace folder is unavailable: D:/legacy-missing')); })
      : original(command, args);
  });
  await input.press('Enter');
  await expect.poll(() => page.evaluate(() => typeof (window as any).__rejectProjectDraft)).toBe('function');
  await page.goBack();
  await expect(sidebar.getByRole('button', { name: 'Fresh project', exact: true })).toBeVisible();
  await expectDraft(input, 'Unsent fresh project draft');
  await page.evaluate(async () => {
    (window as any).__rejectProjectDraft();
    await new Promise(requestAnimationFrame);
  });
  await expect(page.getByTestId('chat-reading-surface')).not.toContainText('D:/legacy-missing');
  await page.goForward();
  await expect(sidebar.getByRole('button', { name: 'Legacy project', exact: true })).toBeVisible();
  await expectDraft(input, 'Unsent legacy project draft');
  expect(await page.evaluate(() => (window as any).__CREATE_CONVERSATION_ARGS__.length)).toBe(1);
});

test('new chat stays an unpersisted draft until the first send', async ({ page }) => {
  await page.goto('/chat/conv-active');
  await page.getByTestId('chat-history-sidebar').getByRole('button', { name: 'New Chat' }).click();
  await expect(page).toHaveURL(/\/chat$/);
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __CREATE_CONVERSATION_ARGS__: Array<Record<string, unknown>> })
      .__CREATE_CONVERSATION_ARGS__.length,
  )).toBe(0);
  await expect(page.getByTestId('conversation-item-conv-new')).toHaveCount(0);

  await page.reload();
  await expect(page.getByTestId('conversation-item-conv-new')).toHaveCount(0);
  expect(await page.evaluate(() =>
    (window as unknown as { __CREATE_CONVERSATION_ARGS__: Array<Record<string, unknown>> })
      .__CREATE_CONVERSATION_ARGS__.length,
  )).toBe(0);
});

test('new chat resets the previous conversation persona before first persistence', async ({ page }) => {
  await page.goto('/chat/conv-active');
  await expect(page.getByRole('button', { name: 'Personas' })).toHaveAttribute('title', /Programmer/);

  await page.getByTestId('chat-history-sidebar').getByRole('button', { name: 'New Chat' }).click();
  await expect(page).toHaveURL(/\/chat$/);
  await expect(page.getByRole('button', { name: 'Personas' })).toHaveAttribute('title', /Default/);
  const input = page.getByRole('textbox', { name: 'Type a message...', exact: true });
  await input.fill('Hello from a fresh draft.');
  await input.press('Enter');
  await expect(input).not.toHaveAttribute('data-draft-key', /^__new__/);
  await expect(input).toBeFocused();
  await page.keyboard.insertText('Continue here.');
  await expectDraft(input, 'Continue here.');

  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __CREATE_CONVERSATION_ARGS__: Array<Record<string, unknown>> })
      .__CREATE_CONVERSATION_ARGS__[0],
  )).toMatchObject({ personaId: 'default' });
});

test('failed first persistence keeps the local draft available for retry', async ({ page }) => {
  await page.goto('/chat/conv-active');
  await page.getByTestId('chat-history-sidebar').getByRole('button', { name: 'New Chat' }).click();
  await page.evaluate(() => localStorage.setItem('e2e-fail-next-conversation-create', '1'));
  const input = page.getByRole('textbox', { name: 'Type a message...', exact: true });
  await input.fill('Keep this draft when persistence fails.');

  await input.press('Enter');

  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __CREATE_CONVERSATION_ARGS__: Array<Record<string, unknown>> })
      .__CREATE_CONVERSATION_ARGS__.length,
  )).toBe(1);
  await expectDraft(input, 'Keep this draft when persistence fails.');
  await expect(page).toHaveURL(/\/chat$/);
  await expect(page.getByTestId('conversation-item-conv-new')).toHaveCount(0);
});

test('rejected first turn rolls back its empty conversation and keeps the draft', async ({ page }) => {
  await page.goto('/chat/conv-active');
  await page.getByTestId('chat-history-sidebar').getByRole('button', { name: 'New Chat' }).click();
  await page.evaluate(() => localStorage.setItem('e2e-fail-next-agent-launch', '1'));
  const input = page.getByRole('textbox', { name: 'Type a message...', exact: true });
  await input.fill('Keep this draft when the agent launch is rejected.');

  await input.press('Enter');

  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __CREATE_CONVERSATION_ARGS__: Array<Record<string, unknown>> })
      .__CREATE_CONVERSATION_ARGS__.length,
  )).toBe(1);
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __ARCHIVE_COMMANDS__: string[] })
      .__ARCHIVE_COMMANDS__.filter((command) => command === 'delete_conversation_cmd').length,
  )).toBe(1);
  await expectDraft(input, 'Keep this draft when the agent launch is rejected.');
  await expect(page).toHaveURL(/\/chat$/);
  await expect(page.getByTestId('conversation-item-conv-new')).toHaveCount(0);
});

for (const outcome of ['accepted', 'rejected'] as const) test(`a deferred first send ${outcome} never redirects or leaks an error after navigation`, async ({ page }) => {
  await page.goto('/chat/conv-active');
  const sidebar = page.getByTestId('chat-history-sidebar');
  await sidebar.getByRole('button', { name: 'New Chat' }).click();
  await page.evaluate(outcome => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = (command: string, args: any) => command === 'agent_chat_cmd'
      ? new Promise((resolve, reject) => { (window as any).__finishLaunch = () => outcome === 'accepted'
        ? resolve(null) : reject(new Error('Workspace folder is unavailable: D:/old/Temp')); })
      : original(command, args);
  }, outcome);
  const input = page.getByRole('textbox', { name: 'Type a message...', exact: true });
  await input.fill('Start this conversation without stealing later navigation.');

  await input.press('Enter');
  await expect.poll(() => page.evaluate(() => typeof (window as any).__finishLaunch)).toBe('function');
  await sidebar.getByTestId('conversation-item-conv-active').click();
  await expect(page).toHaveURL(/\/chat\/conv-active$/);
  await page.evaluate(() => (window as any).__finishLaunch());

  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __CREATE_CONVERSATION_ARGS__: Array<Record<string, unknown>> })
      .__CREATE_CONVERSATION_ARGS__.length,
  )).toBe(1);
  await expect(page).toHaveURL(/\/chat\/conv-active$/);
  await expect(sidebar.getByTestId('conversation-item-conv-new')).toHaveCount(outcome === 'accepted' ? 1 : 0);
  await expect(page.getByTestId('chat-reading-surface')).not.toContainText('D:/old/Temp');
});

test('first persistence is single-flight when Enter is pressed repeatedly', async ({ page }) => {
  await page.goto('/chat/conv-active');
  await page.getByTestId('chat-history-sidebar').getByRole('button', { name: 'New Chat' }).click();
  await page.evaluate(() => localStorage.setItem('e2e-delay-conversation-create', '1'));
  const input = page.getByRole('textbox', { name: 'Type a message...', exact: true });
  await input.fill('Create exactly one conversation.');

  await input.press('Enter');
  await input.press('Enter');
  await page.waitForTimeout(500);

  expect(await page.evaluate(() =>
    (window as unknown as { __CREATE_CONVERSATION_ARGS__: Array<Record<string, unknown>> })
      .__CREATE_CONVERSATION_ARGS__.length,
  )).toBe(1);
});

test('archived conversations can be restored from the sidebar manager', async ({ page }) => {
  await page.goto('/chat/conv-active');

  await expect(page.getByTestId('chat-archive-nav')).toBeVisible();
  await page.getByTestId('chat-archive-nav').click();

  const archivedItem = page.getByTestId('archived-conversation-conv-archived');
  await expect(archivedItem).toContainText('Archived conversation');
  await expect(archivedItem.getByRole('button', { name: 'Delete' })).toBeVisible();
  await archivedItem.click();
  await expect(page.getByTestId('archived-conversation-banner')).toContainText('read-only');
  await expect(page.getByText('Keep this archived question available.')).toBeVisible();
  await expect(page.getByText('This archived answer remains readable.')).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Type a message...', exact: true })).toBeHidden();

  await archivedItem.getByRole('button', { name: 'Unarchive' }).click();
  await expect(archivedItem).toBeHidden();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __ARCHIVE_COMMANDS__: string[] }).__ARCHIVE_COMMANDS__,
  )).toContain('unarchive_conversation_cmd');

  await expect(page.getByText('Archived conversation', { exact: true })).toBeVisible();
});

test('archived deletion stays responsive and invokes the destructive command once', async ({ page }) => {
  await page.goto('/chat/conv-active');
  await page.getByTestId('chat-archive-nav').click();
  await page.evaluate(() => localStorage.setItem('e2e-delay-conversation-delete', '1'));

  const archivedItem = page.getByTestId('archived-conversation-conv-archived');
  await archivedItem.getByRole('button', { name: 'Delete' }).click();
  await expect(archivedItem).toBeHidden();

  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __ARCHIVE_COMMANDS__: string[] })
      .__ARCHIVE_COMMANDS__.filter((command) => command === 'delete_conversations_batch_cmd').length,
  ), { timeout: 7_000 }).toBe(1);

  await page.getByRole('button', { name: 'Back to conversations' }).click();
  await expect(page.getByTestId('conversation-item-conv-active')).toBeVisible();
  await page.waitForTimeout(900);
  expect(await page.evaluate(() =>
    (window as unknown as { __ARCHIVE_COMMANDS__: string[] })
      .__ARCHIVE_COMMANDS__.filter((command) => command === 'delete_conversations_batch_cmd').length,
  )).toBe(1);
});

test('a direct archived conversation link opens read-only without joining the active list', async ({ page }) => {
  await page.goto('/chat/conv-archived');

  const banner = page.getByTestId('archived-conversation-banner');
  await expect(banner).toBeVisible();
  await expect(page.getByTestId('archived-conversation-conv-archived')).toHaveAttribute(
    'aria-current',
    'page',
  );
  await expect(page.getByTestId('conversation-item-conv-archived')).toHaveCount(0);
  await expect(page.getByTestId('chat-input-textarea')).toHaveCount(0);

  await page.keyboard.press('Control+Shift+B');
  const dock = page.getByTestId('browser-dock');
  await expect(dock).toBeVisible();
  await expect(dock.getByRole('button', { name: 'Point out' })).toHaveCount(0);
  await expect(dock.getByRole('button', { name: 'Coordinate region' })).toHaveCount(0);
  await expect(dock.getByRole('button', { name: 'Send text' })).toHaveCount(0);

  await banner.getByRole('button', { name: 'Restore' }).click();
  await expect(banner).toBeHidden();
  await expect(page.getByTestId('conversation-item-conv-archived')).toBeVisible();
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  await expect(dock.getByRole('button', { name: 'Point out' })).toBeVisible();
});

test('responsive sidebar collapse is temporary and restores the user preference', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 720 });
  await page.goto('/chat/conv-active');

  const sidebar = page.getByTestId('chat-history-sidebar');
  await expect(sidebar).toHaveAttribute('data-collapsed', 'false');

  await page.setViewportSize({ width: 700, height: 720 });
  await expect(sidebar).toHaveAttribute('data-collapsed', 'true');
  await expect.poll(() => page.evaluate(() => localStorage.getItem('chat-sidebar-collapsed')))
    .toBeNull();

  await page.setViewportSize({ width: 1000, height: 720 });
  await expect(sidebar).toHaveAttribute('data-collapsed', 'false');
});

test('typing shortcuts do not toggle the conversation sidebar', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 720 });
  await page.goto('/chat/conv-active');

  const sidebar = page.getByTestId('chat-history-sidebar');
  const composer = page.getByRole('textbox', { name: 'Type a message...', exact: true });
  await composer.focus();
  await composer.press('Control+b');
  await expect(sidebar).toHaveAttribute('data-collapsed', 'false');
  await expect.poll(() => page.evaluate(() => localStorage.getItem('chat-sidebar-collapsed')))
    .toBeNull();
});


test('project workspace exposes its folders and explicitly saves a new primary root', async ({ page }) => {
  await page.goto('/chat/conv-active');
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    (window as any).__createdWorkspaceFolders = [];
    host.invoke = async (command: string, args: any) => {
      if (command === 'create_workspace_folder_cmd') {
        (window as any).__createdWorkspaceFolders.push(args.path);
        return args.path;
      }
      return original(command, args);
    };
  });
  const sidebar = page.getByTestId('chat-history-sidebar');
  await sidebar.getByRole('button', { name: 'Legacy project', exact: true }).click();
  await sidebar.getByRole('button', { name: 'New Project', exact: true }).click();
  await page.getByPlaceholder('Enter project name...').fill('Folder project');
  await page.getByLabel('Primary folder', { exact: true }).fill('D:/work/primary');
  expect(await page.evaluate(() => (window as any).__createdWorkspaceFolders)).toEqual([]);
  await page.getByRole('button', { name: 'Create folder', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__createdWorkspaceFolders)).toEqual(['D:/work/primary']);
  await page.getByTestId('project-save').click();
  await sidebar.getByRole('button', { name: 'Folder project', exact: true }).click();
  await page.getByTestId('project-workspace-open').click();
  await expect(page.getByTestId('project-workspace-folders')).toContainText('D:/work/primary');
  await page.getByTestId('project-workspace-folders').click();
  await expect(page.getByLabel('Primary folder', { exact: true })).toHaveValue('D:/work/primary');
  await page.getByRole('button', { name: 'Add folder', exact: true }).click();
  await page.getByLabel('Additional folder', { exact: true }).fill('D:/work/shared');
  await page.getByRole('button', { name: 'Make primary', exact: true }).click();
  await expect(page.getByLabel('Primary folder', { exact: true })).toHaveValue('D:/work/shared');
  await page.getByTestId('project-save').click();
  await expect.poll(() => page.evaluate(() => (window as any).__PROJECT_UPDATE_INPUT__?.workspaceRoots))
    .toEqual(['D:/work/shared', 'D:/work/primary']);
});

test('abandoned folder creation cannot overwrite a reopened project draft', async ({ page }) => {
  await page.goto('/chat/conv-active');
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = (command: string, args: any) => command === 'create_workspace_folder_cmd'
      ? new Promise(resolve => { (window as any).__finishFolderCreation = () => resolve(args.path); })
      : original(command, args);
  });
  const sidebar = page.getByTestId('chat-history-sidebar');
  const edit = async () => {
    await sidebar.getByRole('button', { name: 'Legacy project', exact: true }).click();
    await sidebar.getByRole('button', { name: 'Edit', exact: true }).last().click();
  };
  await edit();
  await page.getByLabel('Primary folder', { exact: true }).fill('D:/work/abandoned');
  await page.getByRole('button', { name: 'Create folder', exact: true }).click();
  await expect.poll(() => page.evaluate(() => typeof (window as any).__finishFolderCreation)).toBe('function');
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(page.getByTestId('project-editor')).toBeHidden();
  await edit();
  await page.getByLabel('Primary folder', { exact: true }).fill('D:/work/current');
  await page.evaluate(async () => {
    (window as any).__finishFolderCreation();
    await new Promise(requestAnimationFrame);
  });
  await expect(page.getByLabel('Primary folder', { exact: true })).toHaveValue('D:/work/current');
  await expect(page.locator('[data-sonner-toast]').filter({ hasText: 'Folder ready' })).toHaveCount(0);
});

test('a projectless workspace error opens provider settings for recovery', async ({ page }, testInfo) => {
  await page.goto('/chat/conv-active');
  const sidebar = page.getByTestId('chat-history-sidebar');
  await sidebar.getByRole('button', { name: 'Legacy project', exact: true }).click();
  await sidebar.getByRole('button', { name: 'All Conversations', exact: true }).click();
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = (command: string, args: any) => command === 'agent_chat_cmd'
      ? Promise.reject(new Error('Invalid input: Workspace folder is unavailable: D:/removed/Temp'))
      : original(command, args);
  });
  const input = page.getByTestId('chat-input-textarea');
  await input.fill('Start the external agent');
  await input.press('Enter');
  await expect(page.getByTestId('chat-reading-surface')).toContainText('D:/removed/Temp');
  await expectDraft(input, 'Start the external agent');
  await page.screenshot({ path: testInfo.outputPath('workspace-error-recovery.png'), animations: 'disabled' });
  await page.getByRole('button', { name: 'AI Providers', exact: true }).click({ timeout: 10000 });
  await expect(page).toHaveURL(/\/settings\?tab=providers$/);
  await expect(page.getByRole('tab', { name: 'AI Providers', exact: true })).toHaveAttribute('aria-selected', 'true');
});


test('review exports original files for accepted and interrupted document changes in this chat', async ({ page }) => {
  await page.goto('/chat/conv-active');
  const input = page.getByTestId('chat-input-textarea');
  await input.waitFor();
  await page.evaluate(() => {
    const calls: { command: string; args: unknown }[] = [];
    const state = Object.assign(window, { backupCalls: calls }) as typeof window & {
      __TAURI_INTERNALS__: { invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown> };
    };
    const original = state.__TAURI_INTERNALS__.invoke;
    const accepted = { id: 'a', label: 'Annual report', conversationId: 'conv-active', mode: 'artifact_staging', status: 'accepted', hasBackup: true };
    state.__TAURI_INTERNALS__.invoke = async (command, args) => {
      if (command === 'list_worker_candidates_cmd') {
        calls.push({ command, args });
        return [accepted, { ...accepted, id: 'b', label: 'Created presentation', hasBackup: false },
          { ...accepted, id: 'f', label: 'Interrupted report', status: 'applying' },
          { ...accepted, id: 'g', label: 'Started report', status: 'applying', hasBackup: false },
          { ...accepted, id: 'c', label: 'Pending report', status: 'ready' },
          { ...accepted, id: 'd', label: 'Code patch', mode: 'git_worktree' },
          { ...accepted, id: 'e', label: 'Other chat', conversationId: 'another' }];
      }
      if (command === 'export_worker_candidate_backup_cmd') {
        calls.push({ command, args });
        return calls.filter(call => call.command === command).length === 1 ? null : 'D:/reports/originals.zip';
      }
      if (command === 'code_review_cmd') return (args?.request as { action: string }).action === 'list' ? [] : null;
      return original(command, args);
    };
  });
  await input.fill('/review');
  await input.press('Enter');
  const panel = page.getByTestId('code-review-panel');
  await expect(panel).toBeVisible();
  const calls = () => page.evaluate(() => (window as unknown as { backupCalls: unknown[] }).backupCalls);
  expect(await calls()).toHaveLength(0);
  await panel.getByText('Document change history', { exact: true }).click();
  await expect(panel.getByText('Created presentation')).toBeVisible();
  await expect(panel.getByText(/Pending report|Code patch|Other chat|Started report/)).toHaveCount(0);
  await expect(panel.getByRole('button', { name: 'Save original file backup…' })).toHaveCount(2);
  const interrupted = panel.getByRole('listitem').filter({ hasText: 'Interrupted report' });
  await expect(interrupted).toContainText('Applying');
  const save = interrupted.getByRole('button', { name: 'Save original file backup…' });
  await save.click();
  await expect(save).toBeEnabled();
  await expect(panel.getByRole('alert')).toHaveCount(0);
  await save.click();
  await expect(panel).toContainText('Backup saved to D:/reports/originals.zip');
  expect(await calls()).toEqual([
    { command: 'list_worker_candidates_cmd', args: { conversationId: 'conv-active', projectId: null } },
    ...Array(2).fill({ command: 'export_worker_candidate_backup_cmd', args: { conversationId: 'conv-active', id: 'f' } }),
  ]);
});

test('review preserves drafts, deduplicates selected feedback and keeps old findings stale', async ({ page }, testInfo) => {
  await page.goto('/chat/conv-active'); await page.getByTestId('chat-input-textarea').waitFor();
  await page.evaluate(() => {
    const state=window as unknown as {__TAURI_INTERNALS__:{invoke:(command:string,args?:Record<string,unknown>)=>Promise<unknown>};__reviewChanged:boolean;__reviewActions:string[]};
    const original=state.__TAURI_INTERNALS__.invoke; state.__reviewChanged=false; state.__reviewActions=[];
    let review:any=null;
    state.__TAURI_INTERNALS__.invoke=async(command,args)=>{
      if(command!=='code_review_cmd')return original(command,args);
      const request=args?.request as any; state.__reviewActions.push(request.action);
      if(request.action==='list')return review?[{id:review.id,mode:review.mode,baseRef:review.baseRef,createdAt:review.createdAt}]:[];
      if(request.action==='start')review={id:'review-one',mode:request.mode,baseRef:'HEAD',baseSha:'a'.repeat(40),workspaceRoot:'D:/work/project',createdAt:'2026-10-03T03:00:00Z',snapshot:{revision:'a'.repeat(64),headSha:'b'.repeat(40),baseline:'a'.repeat(40),truncated:false,files:[{path:'代码.txt',patch:'--- a/代码.txt\n+++ b/代码.txt\n@@ -1,2 +1,2 @@\n first\n-old\n+new\n',truncated:false,binary:false}]},findings:[],pullRequest:null};
      if(request.action==='add')review.findings=[{id:'finding-one',...request.finding,status:'open',stale:false}];
      if(request.action==='feedback')return {marker:'[nexa-review:packet-one]',text:'[nexa-review:packet-one]\nFix the selected current finding.'};
      if(request.action==='get'&&review&&state.__reviewChanged){review.snapshot.revision='c'.repeat(64);review.findings=review.findings.map((finding:any)=>({...finding,stale: finding.status!=='resolved'}));}
      if(request.action==='disposition')review.findings=review.findings.map((finding:any)=>({...finding,status:request.status,stale:false}));
      if(request.action==='attach_pr')review.pullRequest={url:request.url,title:'Correct the parser',headSha:'d'.repeat(40),state:'OPEN',draft:false,reviewDecision:null,observedAt:'2026-10-03T03:01:00Z',matchesLocalHead:request.url.endsWith('/2'),partial:true,checks:[{name:'Rust tests',state:'FAILURE',url:null}],unresolvedThreads:[{id:'thread-one',path:'代码.txt',line:2,outdated:true,body:'Please check the changed branch.',url:null}]};
      return structuredClone(review);
    };
  });
  const input=page.getByTestId('chat-input-textarea'); await input.fill('Keep this draft');
  const open=async()=>{await page.keyboard.press('Control+Shift+P');const palette=page.getByRole('dialog',{name:/command palette/i});await palette.getByRole('combobox').fill('Code review');await palette.getByRole('option',{name:'Code review',exact:true}).click();};
  await open(); const panel=page.getByTestId('code-review-panel');
  await panel.getByRole('button',{name:'Start review',exact:true}).click(); await panel.getByRole('button',{name:'new 2',exact:true}).click();
  await panel.getByRole('textbox',{name:'Finding title',exact:true}).fill('Wrong result');
  await panel.getByRole('textbox',{name:'Explain the bug and its impact',exact:true}).fill('The changed branch drops the result.');
  await panel.getByRole('button',{name:'Record finding',exact:true}).click();
  await panel.getByRole('checkbox',{name:'Wrong result',exact:true}).check();
  await panel.getByRole('button',{name:/Add selected fixes to draft/}).click();
  await expectDraft(input, 'Keep this draft\n\n[nexa-review:packet-one]\nFix the selected current finding.');
  await open(); await panel.getByRole('checkbox',{name:'Wrong result',exact:true}).check();await panel.getByRole('button',{name:/Add selected fixes to draft/}).click();
  expect((await draftText(input)).match(/nexa-review:packet-one/g)).toHaveLength(1);
  await open(); await page.evaluate(()=>{(window as unknown as {__reviewChanged:boolean}).__reviewChanged=true;});
  await panel.getByRole('button',{name:'Refresh diff',exact:true}).click(); await expect(panel.getByRole('checkbox',{name:'Wrong result',exact:true})).toBeDisabled();
  await expect(panel.getByRole('button',{name:'Accept',exact:true})).toBeDisabled();
  await panel.getByRole('textbox',{name:'GitHub PR URL',exact:true}).fill('https://github.com/example/repo/pull/1');
  await panel.getByRole('button',{name:'Read / refresh PR',exact:true}).click(); await expect(panel).toContainText('The PR head differs from this local review.');
  await expect(panel.getByRole('button',{name:'Draft fix for failed checks'})).toBeDisabled();
  await panel.getByText('Checks at this SHA (1)',{exact:true}).click(); await expect(panel).toContainText('Rust tests');
  await page.screenshot({path:testInfo.outputPath('code-review.png')});
  await panel.getByRole('button',{name:'Verified fixed',exact:true}).click(); await expect(panel).toContainText('Resolved');
  await panel.getByRole('textbox',{name:'GitHub PR URL',exact:true}).fill('https://github.com/example/repo/pull/2');
  await panel.getByRole('button',{name:'Read / refresh PR',exact:true}).click();
  await panel.getByRole('button',{name:'Draft fix for failed checks'}).click();
  await expectDraft(input, /^Keep this draft[\s\S]*https:\/\/github\.com\/example\/repo\/pull\/2 @ d{40}\n- Rust tests \(FAILURE\)$/);
  await input.fill('/review');await page.keyboard.press('Enter');await expect(panel).toBeVisible();
  expect(await page.evaluate(()=>(window as unknown as {__reviewActions:string[]}).__reviewActions)).not.toContain('publish');
});
