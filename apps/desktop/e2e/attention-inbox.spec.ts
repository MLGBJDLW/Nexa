import { expect, test } from './timeline-test';

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');
    const now = new Date().toISOString();
    const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value));
    const workspaceTest = new URLSearchParams(location.search).has('workspace');
    const project = {
      id: 'workspace-project', name: 'Research workspace', description: '', icon: 'folder', color: '#334455',
      workspaceRoots: ['D:\\project'], sourceScope: null, archived: false, systemPrompt: '', createdAt: now, updatedAt: now,
    };
    if (workspaceTest) localStorage.setItem('active-project-id', project.id);
    const workspace = { projectReads: 0, decisions: [] as unknown[], changes: [] as unknown[] };
    window.addEventListener('nexa:workspace-changed', event => {
      const detail = (event as CustomEvent).detail;
      if (detail?.projectFoldersChanged) workspace.changes.push(detail);
    });
    const conversations = ['alpha', 'beta'].map(id => ({
      id, title: `${id} chat`, provider: 'open_ai', model: 'gpt-4.1', systemPrompt: '',
      projectId: workspaceTest ? project.id : location.search.includes('fleet') ? 'fleet-project' : null, personaId: null, initialAutoTitlePending: false, archivedAt: null, createdAt: now, updatedAt: now,
    }));
    const callbacks = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handler: number }>();
    let sequence = 0;
    let eventSequence = 0;
    let failDecision = true;
    const approval = {
      id: 'approval-alpha', toolName: 'run_shell', permissionKey: 'test-key', targetKind: 'shell', targetValue: 'workspace',
      argumentsPreview: '{}', riskLevel: 'high', reason: 'Run the requested verification command.',
      createdAt: now, expiresAt: new Date(Date.now() + 60_000).toISOString(),
    };
    let pending: unknown[] = new URLSearchParams(location.search).has('restore')
      ? [{ conversationId: 'alpha', runId: 'run-alpha', request: approval }] : [];
    const decisions: string[] = [];
    const emit = (kind: string, payload: unknown) => {
      const envelope = { conversationId: 'alpha', runEvent: {
        version: 2, runId: 'run-alpha', turnId: 'turn-alpha', eventSeq: ++eventSequence,
        kind, phase: 'approval', visibility: 'user', persistence: 'durable', displayKind: 'approval', importance: 'high',
        label: 'Approval', payload, createdAt: now,
      } };
      for (const [id, listener] of listeners) {
        if (listener.event === 'agent://run-event') callbacks.get(listener.handler)?.({ event: listener.event, id, payload: envelope });
      }
    };
    const config = { id: 'config', name: 'Test model', provider: 'open_ai', apiKey: '', baseUrl: null, model: 'gpt-4.1', temperature: 0.3, maxTokens: 4096, contextWindow: 100000, isDefault: true, createdAt: now, updatedAt: now };
    const invoke = async (cmd: string, args: Record<string, unknown> = {}) => {
      switch (cmd) {
        case 'plugin:event|listen': { const id = ++sequence; listeners.set(id, { event: String(args.event), handler: Number(args.handler) }); return id; }
        case 'plugin:event|unlisten': listeners.delete(Number(args.eventId)); return null;
        case 'get_wizard_state_cmd': return { completed: true, language: 'en' };
        case 'list_agent_configs_cmd': return [config];
        case 'get_model_context_window': return 100000;
        case 'list_project_worktree_bindings_cmd': return args.projectId === 'fleet-project' && location.search.includes('idle-worktree')
          ? [{conversationId:'alpha',title:'alpha chat',branch:'nexa/brief'}] : [];
        case 'list_conversations_cmd': return clone(conversations);
        case 'get_conversation_cmd': return [clone(conversations.find(c => c.id === args.id)), []];
        case 'list_pending_tool_approvals_cmd': return clone(pending);
        case 'list_projects_cmd':
          workspace.projectReads++;
          return workspaceTest ? [clone(project)] : [];
        case 'approve_tool_call_cmd':
          if (args.requestId === 'workspace-alpha') {
            workspace.decisions.push(args.decision);
            return null; // The host commits and issues its event separately.
          }
          decisions.push(String(args.requestId));
          if (failDecision) { failDecision = false; throw new Error('Host temporarily unavailable'); }
          pending = [];
          emit('approvalResolved', { requestId: approval.id });
          return null;
        case 'get_conversation_turns_cmd': case 'get_agent_task_runs_cmd': case 'list_interaction_requests_cmd':
        case 'list_sources': case 'list_personas_cmd': case 'list_checkpoints_cmd':
        case 'list_skills_cmd': case 'list_mcp_servers_cmd': case 'list_user_memories_cmd': case 'get_conversation_sources_cmd': return [];
        default: return null;
      }
    };
    Object.assign(window, {
      __ATTENTION_TEST__: {
        decisions, workspace,
        requestWorkspace: (folders: string[], truncated: boolean) => {
          const request = {
            ...approval, id: 'workspace-alpha', toolName: 'add_workspace_folder', targetKind: 'workspace_folder',
            targetValue: folders.join('\n'), choices: ['Add to project and continue', 'Decline'],
            argumentsPreview: truncated ? '{"folders":[' : JSON.stringify({ folders, project: project.name, tool: 'read_files' }),
            reason: 'Add folders to the project for all conversations.',
          };
          pending = [{ conversationId: 'alpha', runId: 'run-alpha', request }];
          emit('approvalRequested', { request });
        },
        resolveWorkspace: (folders: string[]) => {
          const submitted = workspace.decisions[0];
          const decision = submitted === 'select_option:0' ? { select_option: 0 }
            : submitted === 'select_option:1' ? { select_option: 1 } : 'deny';
          if (submitted === 'select_option:0') project.workspaceRoots.push(...folders);
          pending = [];
          emit('approvalResolved', { requestId: 'workspace-alpha', decision });
        },
        request: () => { pending = [{ conversationId: 'alpha', runId: 'run-alpha', request: approval }]; emit('approvalRequested', { request: approval }); },
        expire: () => { approval.expiresAt = new Date(Date.now() - 1000).toISOString(); document.dispatchEvent(new Event('visibilitychange')); },
        clear: () => { pending = []; document.dispatchEvent(new Event('visibilitychange')); },
      },
      __TAURI_INTERNALS__: {
        invoke, metadata: { currentWindow: { label: 'main' } }, convertFileSrc: (path: string) => path,
        transformCallback: (callback: (event: unknown) => void) => { const id = ++sequence; callbacks.set(id, callback); return id; },
        unregisterCallback: (id: number) => callbacks.delete(id),
      },
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: (_event: string, id: number) => listeners.delete(id) },
    });
  });
});

test('Fleet waits for unhandled project attention and respects dismissal for that request', async ({ page }) => {
  await page.goto('/chat/beta?fleet');
  await expect(page.getByTestId('chat-input-textarea')).toBeVisible();
  await page.clock.install();
  await page.evaluate(() => (window as any).__ATTENTION_TEST__.request());
  await expect(page.getByTestId('fleet-pill')).toBeVisible();
  await page.clock.fastForward(2500);
  const dock = page.getByTestId('fleet-dock');
  await expect(dock).toHaveCount(0);
  await page.clock.fastForward(550);
  await expect(dock).toContainText('Run the requested verification command.');
  await dock.getByRole('button', {name:'Close', exact:true}).click();
  await page.clock.fastForward(11000);
  await expect(dock).toHaveCount(0);
});

test('an idle worktree in a sibling chat reveals Fleet and links to its owner', async ({page}) => {
  await page.goto('/chat/beta?fleet&idle-worktree');
  const pill = page.getByTestId('fleet-pill');
  await expect(pill).toBeVisible();
  await expect(page.getByTestId('fleet-dock')).toHaveCount(0);
  await pill.click();
  const owner = page.getByTestId('fleet-dock').getByRole('link', {name:'alpha chat · nexa/brief'});
  await expect(owner).toHaveAttribute('href','/chat/alpha');
  await expect(pill).toBeHidden();
  await page.keyboard.press('Escape');
  await expect(pill).toBeFocused();
  await pill.click();
  await owner.click();
  await expect(page).toHaveURL(/\/chat\/alpha/);
});

test('background approval remains discoverable across routes, and failed submission can be retried', async ({ page }) => {
  await page.goto('/chat/beta');
  await expect(page.getByTestId('conversation-item-alpha')).toBeVisible();
  await page.evaluate(() => (window as any).__ATTENTION_TEST__.request());
  await expect(page.getByTestId('conversation-approval-alpha')).toBeVisible();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.getByTestId('attention-inbox-count')).toHaveText('1');
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByTestId('attention-inbox-toggle').click();
  await page.getByTestId('attention-item-approval:approval-alpha').click();
  await expect(page).toHaveURL(/\/chat\/alpha$/);
  const dialog = page.getByRole('dialog', { name: 'run_shell', exact: true });
  await expect(dialog).toContainText('Run the requested verification command.');
  await expect(page.getByTestId('approval-deadline')).toContainText('Respond within');
  await dialog.getByRole('button', { name: 'Allow Once', exact: true }).click();
  await expect(page.getByTestId('approval-submit-error')).toContainText('Host temporarily unavailable');
  await dialog.getByRole('button', { name: 'Allow Once', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.getByTestId('attention-inbox-count')).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__ATTENTION_TEST__.decisions)).toEqual(['approval-alpha', 'approval-alpha']);
});

test('pending host snapshot restores outside chat, expiry disables decisions and host resolution clears the count', async ({ page }) => {
  await page.goto('/settings?restore=1');
  await expect(page.getByTestId('attention-inbox-count')).toHaveText('1');
  const reads = await page.evaluate(async () => {
    const host = (window as any).__TAURI_INTERNALS__;
    const invoke = host.invoke;
    let count = 0;
    host.invoke = async (command: string, args: unknown) => {
      const result = await invoke(command, args);
      if (command !== 'list_pending_tool_approvals_cmd' || ++count > 8) return result;
      return [...result, { ...result[0], runId: 'stale-run' }];
    };
    document.dispatchEvent(new Event('visibilitychange'));
    await new Promise(requestAnimationFrame);
    host.invoke = invoke;
    return count;
  });
  expect(reads).toBe(1);
  await expect(page.getByTestId('attention-inbox-count')).toHaveText('1');
  await page.evaluate(() => (window as any).__ATTENTION_TEST__.expire());
  await page.getByTestId('attention-inbox-toggle').click();
  await page.getByTestId('attention-item-approval:approval-alpha').click();
  const dialog = page.getByRole('dialog', { name: 'run_shell', exact: true });
  await expect(page.getByTestId('approval-deadline')).toContainText('expired');
  await expect(dialog.getByRole('button', { name: 'Allow Once', exact: true })).toBeDisabled();
  await page.evaluate(() => (window as any).__ATTENTION_TEST__.clear());
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.getByTestId('attention-inbox-count')).toHaveCount(0);
});

for (const outcome of ['approve', 'deny', 'incomplete preview'] as const) {
  test('workspace folder approval handles ' + outcome + ' and refreshes only committed additions', async ({ page }) => {
    await page.goto('/chat/alpha?workspace');
    const sidebar = page.getByTestId('chat-history-sidebar');
    const switcher = sidebar.getByRole('button', { name: 'Research workspace', exact: true });
    await expect(switcher).toBeVisible();
    const folders = ['D:\\REA\\desktop-companion-re', 'D:\\参考 文件\\第二份材料'];
    const truncated = outcome === 'incomplete preview';
    await page.evaluate(({ folders, truncated }) => (window as any).__ATTENTION_TEST__.requestWorkspace(folders, truncated), { folders, truncated });
    const dialog = page.getByRole('dialog', { name: 'Add folders to the project?', exact: true });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole('button', { name: /Allow Once|Session|Advanced/i })).toHaveCount(0);
    const add = dialog.getByRole('button', { name: 'Approve and add', exact: true });
    if (truncated) {
      await expect(dialog.getByRole('alert')).toContainText('can only be denied');
      await expect(add).toHaveCount(0);
    } else {
      await expect(dialog).toContainText('for all its conversations');
      await expect(dialog.getByText('Research workspace', { exact: true })).toBeVisible();
      await expect(dialog.getByText('read_files', { exact: true })).toBeVisible();
      await expect(dialog.getByTestId('approval-workspace-folders').getByRole('listitem')).toHaveText(folders);
      await expect(add).toBeEnabled();
    }
    const host = () => page.evaluate(() => (window as any).__ATTENTION_TEST__.workspace);
    const initialReads = (await host()).projectReads;
    const accept = outcome === 'approve';
    const action = accept ? add : dialog.getByRole('button', { name: 'Deny', exact: true });
    await action.click();
    await expect(action).toBeDisabled();
    expect(await host()).toEqual({
      projectReads: initialReads, changes: [],
      decisions: [accept ? 'select_option:0' : truncated ? 'deny' : 'select_option:1'],
    });
    await page.evaluate(folders => (window as any).__ATTENTION_TEST__.resolveWorkspace(folders), folders);
    await expect(dialog).toHaveCount(0);
    await expect(page.getByTestId('attention-inbox-count')).toHaveCount(0);
    if (accept) {
      await expect.poll(async () => (await host()).projectReads).toBeGreaterThan(initialReads);
      expect((await host()).changes).toEqual([{ conversationId: 'alpha', projectFoldersChanged: true }]);
    } else {
      expect((await host()).changes).toEqual([]);
      expect((await host()).projectReads).toBe(initialReads);
    }
    await switcher.click();
    await sidebar.getByRole('button', { name: 'Edit', exact: true }).click();
    const editor = page.getByTestId('project-editor');
    await expect(editor.getByLabel('Primary folder', { exact: true })).toHaveValue('D:\\project');
    const extra = editor.getByLabel('Additional folder', { exact: true });
    await expect(extra).toHaveCount(accept ? folders.length : 0);
    if (accept) {
      for (const [index, path] of folders.entries()) await expect(extra.nth(index)).toHaveValue(path);
    }
  });
}
