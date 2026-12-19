import { expect, test, type Page } from '@playwright/test';
import { publishFleetCandidates } from './fleet-fixture';

async function enableTaskToolsComposer(page: Page) {
  await page.addInitScript(() => {
    const native = (window as unknown as { __TAURI_INTERNALS__: { invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> } }).__TAURI_INTERNALS__;
    const invoke = native.invoke;
    native.invoke = async (cmd, args) => cmd === 'list_agent_configs_cmd'
      ? [{ id: 'task-tools-config', name: 'Task tools', provider: 'open_ai', model: 'gpt-4.1', apiKey: '', isDefault: true, temperature: 0.3, maxTokens: 4096 }]
      : invoke(cmd, args);
  });
}

test('Fleet opens the owning chat’s original backups for an interrupted document', async ({ page }) => {
  await enableTaskToolsComposer(page);
  await page.goto('/tasks?view=fleet');
  await page.evaluate(() => {
    const native = (window as any).__TAURI_INTERNALS__;
    const invoke = native.invoke;
    native.invoke = async (command: string, args: any) => {
      if (command === 'list_sources' || command === 'get_conversation_sources_cmd') return [];
      if (command === 'list_worker_candidates_cmd') return [{ id: 'recovery', label: 'Interrupted document', conversationId: 'conv-live', mode: 'artifact_staging', status: 'applying', hasBackup: true }];
      if (command === 'code_review_cmd') return args.request.action === 'list' ? [] : null;
      return invoke(command, args);
    };
    window.dispatchEvent(new CustomEvent('nexa:workspace-changed'));
  });
  await page.getByRole('link', { name: 'Review original file backups' }).click();
  await expect(page).toHaveURL(/\/chat\/conv-live$/);
  const panel = page.getByTestId('code-review-panel');
  await expect(panel.getByRole('listitem')).toContainText('Interrupted document');
  await expect(panel.getByRole('button', { name: 'Save original file backup…' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(panel).toHaveCount(0);
});

test('Live Fleet opens from task history, compares candidates and records each decision in its owning chat', async ({ page }) => {
  await page.goto('/tasks');
  const link = page.getByRole('link', { name: 'Live Fleet' });
  await expect(link).toBeVisible();
  await publishFleetCandidates(page, 'conv-live');
  await link.click();
  const board = page.getByTestId('fleet-board');
  await expect(board).toContainText('Prepare board brief');
  await expect(board).toContainText('Older task needs input');
  const candidates = board.getByTestId('fleet-candidate');
  await expect(candidates).toHaveCount(2);
  await expect(candidates.nth(1)).toContainText('Accept these candidates first');
  await expect(candidates.nth(1)).toContainText('First version');
  await expect(candidates.nth(1).getByRole('button', {name:'Apply'})).toBeDisabled();
  await expect(candidates.first().getByRole('link', {name:'Owning conversation'})).toHaveAttribute('href', '/chat/conv-live');
  await expect(candidates.first()).toContainText('Selected by the judge');
  await expect(candidates.first()).toContainText('cargo test · passed');
  await expect(candidates.first()).toContainText('3,180');
  await expect(candidates.nth(1)).not.toContainText('Tokens');
  await candidates.first().getByRole('button', { name: 'Changes' }).click();
  await expect(candidates.first()).toContainText('+Board brief');
  await expect(candidates.first()).toContainText('Updated executive summary');
  await expect(candidates.first()).toContainText('chunk-a · Linked evidence found');
  await expect(candidates.first()).toContainText('chunk-b · No linked evidence found');
  await candidates.first().getByRole('button', {name:'Original', exact:true}).click();
  await expect(candidates.first()).toContainText('Prior executive summary');
  const changes = candidates.first().getByRole('button', { name: 'Changes' });
  await changes.click();
  await page.evaluate(() => { (window as any).__fleetEvidenceLinked = false; });
  await changes.click();
  await expect(candidates.first()).toContainText('chunk-a · No linked evidence found');
  await candidates.first().getByRole('button', { name: 'Apply' }).click();
  await expect(candidates).toHaveCount(1);
  await expect(candidates.first().getByRole('button', {name:'Apply'})).toBeEnabled();
  await candidates.first().getByRole('button', { name: 'Discard' }).click();
  await expect(candidates).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__fleetDecisions)).toEqual([
    { conversationId: 'conv-live', id: 'candidate-0', accept: true },
    { conversationId: 'conv-live', id: 'candidate-1', accept: false },
  ]);
  await board.getByRole('link', { name: /Prepare board brief/ }).click();
  await expect(page).toHaveURL(/runId=run-live/);
});

test('Fleet explains missing, stale and failed required checks and allows discard', async ({page}) => {
  await page.goto('/tasks?view=fleet');
  await publishFleetCandidates(page, 'conv-live', true);
  const cards = page.getByTestId('fleet-board').getByTestId('fleet-candidate');
  const blocked = cards.nth(1);
  for (const status of ['tests · Stale', 'lint · Failed', 'build · Missing']) await expect(blocked).toContainText(status);
  await expect(blocked).toContainText('OOXML · research.docx · Failed');
  await expect(blocked).toContainText('Required package part is missing: word/document.xml');
  await expect(blocked.getByRole('button', {name:'Apply'})).toBeDisabled();
  await expect(blocked.getByRole('button', {name:'Discard'})).toBeEnabled();
  await cards.first().getByRole('button', {name:'Apply'}).click();
  await expect(cards).toHaveCount(1);
  await expect(cards.first().getByRole('button', {name:'Apply'})).toBeDisabled();
  await expect(cards.first()).not.toContainText('Accept these candidates first');
});

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');
    localStorage.setItem('last-route', '/tasks');

    const nowIso = new Date().toISOString();
    const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value)) as T;
    const callbackMap = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handlerId: number }>();
    let callbackSeq = 1;
    let listenerSeq = 1;
    let stopCount = 0;
    let openFileCount = 0;
    const invokeCalls: Array<{ cmd: string; args: Record<string, unknown> }> = [];
    const homeState = { pagination: false, completed: false };
    (window as unknown as { __taskHomeState: typeof homeState }).__taskHomeState = homeState;

    const runningTask = {
      run: {
        id: 'run-live',
        conversationId: 'conv-live',
        turnId: 'turn-live',
        userMessageId: 'msg-live',
        status: 'running',
        phase: 'tooling',
        title: 'Prepare board brief',
        routeKind: 'workflow',
        summary: 'Researcher and verifier are active',
        errorMessage: null,
        provider: 'open_ai',
        model: 'gpt-4.1',
        plan: null,
        artifacts: {
          kind: 'brief',
          authoritativeDetail: 'Full artifact body fetched on demand',
          verification: { kind: 'verification' },
          files: [{ path: 'board-brief.docx' }],
        },
        createdAt: nowIso,
        updatedAt: nowIso,
        startedAt: nowIso,
        finishedAt: null,
      },
      conversationTitle: 'Board launch thread',
      projectId: 'proj-launch',
      projectName: 'Launch plan',
      userMessagePreview: 'Research the launch risks and prepare a board-ready brief.',
      eventCount: 3,
      subtaskTotal: 3,
      subtaskCompleted: 1,
      subtaskFailed: 0,
      subtaskRunning: 2,
      artifactKinds: ['brief', 'files', 'verification'],
    };
    const failedTask = {
      run: {
        ...runningTask.run,
        id: 'run-failed',
        conversationId: 'conv-failed',
        turnId: 'turn-failed',
        userMessageId: 'msg-failed',
        status: 'failed',
        phase: 'done',
        title: 'Verify market claims',
        summary: 'Verifier blocked the result',
        errorMessage: 'Missing citations',
        finishedAt: nowIso,
      },
      conversationTitle: 'Evidence cleanup',
      projectId: null,
      projectName: null,
      userMessagePreview: 'Verify the market claims again with citations.',
      eventCount: 2,
      subtaskTotal: 2,
      subtaskCompleted: 1,
      subtaskFailed: 1,
      subtaskRunning: 0,
      artifactKinds: ['verification'],
    };
    const events = [
      { id: 'event-1', runId: 'run-live', eventType: 'status', label: 'Task queued', status: 'queued', payload: { eventSeq: 1, taskTimeline: { kind: 'subtask', visibility: 'user' } }, createdAt: nowIso },
      { id: 'event-2', runId: 'run-live', eventType: 'status', label: 'Researcher started', status: 'running', payload: null, createdAt: nowIso },
      { id: 'event-3', runId: 'run-live', eventType: 'verification', label: 'Evidence audit: passed', status: 'completed', payload: { eventSeq: 3, taskTimeline: { kind: 'verification', visibility: 'developer' } }, createdAt: nowIso },
    ];
    const subtasks = [
      { id: 'sub-1', parentRunId: 'run-live', label: 'Collect evidence', role: 'Researcher', status: 'completed', phase: 'done', input: null, output: { summary: 'Evidence collected' }, errorMessage: null, tokenBudget: 1600, createdAt: nowIso, updatedAt: nowIso, startedAt: nowIso, finishedAt: nowIso },
      { id: 'sub-2', parentRunId: 'run-live', label: 'Check citations', role: 'Verifier', status: 'running', phase: 'verification', input: null, output: null, errorMessage: null, tokenBudget: 900, createdAt: nowIso, updatedAt: nowIso, startedAt: nowIso, finishedAt: null },
      { id: 'sub-3', parentRunId: 'run-live', label: 'Challenge assumptions', role: 'Critic', status: 'queued', phase: 'queued', input: null, output: null, errorMessage: null, tokenBudget: 700, createdAt: nowIso, updatedAt: nowIso, startedAt: null, finishedAt: null },
    ];
    const graph = {
      runId: 'run-live',
      nodes: [
        { id: 'run-live', nodeType: 'supervisor', label: 'Prepare board brief', role: 'Supervisor', status: 'running', phase: 'tooling', summary: 'Researcher and verifier are active', errorMessage: null, input: null, output: null, tokenBudget: null, startedAt: nowIso, finishedAt: null },
        { id: 'sub-1', nodeType: 'subtask', label: 'Collect evidence', role: 'Researcher', status: 'completed', phase: 'done', summary: 'Evidence collected', errorMessage: null, input: null, output: { summary: 'Evidence collected' }, tokenBudget: 1600, startedAt: nowIso, finishedAt: nowIso },
        { id: 'sub-2', nodeType: 'subtask', label: 'Check citations', role: 'Verifier', status: 'running', phase: 'verification', summary: null, errorMessage: null, input: null, output: null, tokenBudget: 900, startedAt: nowIso, finishedAt: null },
        { id: 'sub-3', nodeType: 'subtask', label: 'Challenge assumptions', role: 'Critic', status: 'queued', phase: 'queued', summary: null, errorMessage: null, input: null, output: null, tokenBudget: 700, startedAt: null, finishedAt: null },
      ],
      edges: [
        { from: 'run-live', to: 'sub-1', label: 'delegates' },
        { from: 'run-live', to: 'sub-2', label: 'delegates' },
        { from: 'run-live', to: 'sub-3', label: 'delegates' },
      ],
    };
    const artifactSummaries = [
      { id: 'run-live:root', runId: 'run-live', kind: 'brief', title: 'Prepare board brief', summary: 'Board-ready launch brief', paths: ['board-brief.docx'], source: 'task_run', createdAt: nowIso, payload: runningTask.run.artifacts },
      { id: 'run-live:files', runId: 'run-live', kind: 'files', title: 'Files', summary: '1 item(s)', paths: ['board-brief.docx'], source: 'task_run', createdAt: nowIso, payload: [{ path: 'board-brief.docx' }] },
      { id: 'run-live:verification', runId: 'run-live', kind: 'verification', title: 'Verification', summary: 'Claims checked', paths: [], source: 'task_run', createdAt: nowIso, payload: { kind: 'verification' } },
    ];
    let savedArtifacts = [
      {
        id: 'artifact-1',
        runId: 'run-live',
        kind: 'brief',
        title: 'Editable board brief',
        summary: 'Saved editable draft',
        content: 'Draft v1',
        paths: ['board-brief.docx'],
        payload: { format: 'docx' },
        source: 'task_center',
        version: 1,
        createdAt: nowIso,
        updatedAt: nowIso,
      },
    ];
    let artifactVersions: Record<string, unknown[]> = {
      'artifact-1': [
        {
          id: 'artifact-1-v1',
          artifactId: 'artifact-1',
          version: 1,
          title: 'Editable board brief',
          summary: 'Saved editable draft',
          content: 'Draft v1',
          paths: ['board-brief.docx'],
          payload: { format: 'docx' },
          createdAt: nowIso,
        },
      ],
    };
    let artifactSeq = 2;
    let artifactUpdateCount = 0;
    const toolAccess = [
      { name: 'run_shell', category: 'system', canRead: true, canWrite: true, canExecute: true, canAccessNetwork: true, needsApproval: true, riskLevel: 'high', riskReason: 'Executes local shell commands.' },
      { name: 'edit_file', category: 'filesystem', canRead: true, canWrite: true, canExecute: false, canAccessNetwork: false, needsApproval: true, riskLevel: 'high', riskReason: 'Modifies files.' },
      { name: 'fetch_url', category: 'web', canRead: true, canWrite: false, canExecute: false, canAccessNetwork: true, needsApproval: false, riskLevel: 'low', riskReason: 'Reads remote URLs.' },
      { name: 'get_document_info', category: 'document_analysis', canRead: true, canWrite: false, canExecute: false, canAccessNetwork: false, needsApproval: false, riskLevel: 'low', riskReason: 'Reads Office/PDF metadata.' },
    ];

    const invoke = async (cmd: string, args: Record<string, unknown> = {}) => {
      invokeCalls.push({ cmd, args: clone(args) });
      switch (cmd) {
        case 'plugin:app|version':
          return '0.2.9';
        case 'check_update_from_source_cmd':
          return null;
        case 'plugin:updater|check':
          return null;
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
        case 'get_wizard_state_cmd':
          return { completed: true };
        case 'list_agent_configs_cmd':
        case 'list_conversations_cmd':
        case 'list_projects_cmd':
        case 'list_personas_cmd':
          return [];
        case 'list_agent_task_run_summaries_cmd':
          if (homeState.pagination) {
            if (args.cursor) return { items: [{ ...clone(failedTask), run: { ...clone(failedTask.run), title: 'Older completed task', status: 'completed' } }], nextCursor: null };
            return { items: [{ ...clone(runningTask), run: { ...clone(runningTask.run), status: homeState.completed ? 'completed' : 'running' } }], nextCursor: { updatedAt: nowIso, createdAt: nowIso, id: 'run-live' } };
          }
          if (args.status === 'attention') return { items: [{ ...clone(failedTask), run: { ...clone(failedTask.run), id: 'old-paused-run', title: 'Older task needs input', status: 'running', phase: 'paused' } }], nextCursor: null };
          return { items: [clone(runningTask), clone(failedTask)], nextCursor: null };
        case 'get_agent_task_run_summary_cmd':
          if (args.runId === 'run-live') return clone(runningTask);
          if (args.runId === 'run-failed') return clone(failedTask);
          if (args.runId !== 'old-task-run') return null;
          return { ...clone(failedTask), run: { ...clone(failedTask.run), id: 'old-task-run', title: 'Historical workflow output', status: 'completed', errorMessage: null } };
        case 'get_agent_task_run_events_cmd':
          return clone(events);
        case 'get_agent_task_run_plan_cmd':
          return { workflowIr: { version: 1, nodes: [
            { id: 'research', title: 'Review source evidence', phase: 'research', status: 'succeeded', dependencies: [], attempts: 1, allowedTools: ['read_file'], deliverable: { claims: ['Evidence collected'], evidence: ['source.pdf'], filesTouched: [], tests: [], uncertainties: [] } },
            { id: 'verify', title: 'Validate the deliverable', phase: 'verification', status: 'blocked', dependencies: ['research'], attempts: 1, allowedTools: ['run_shell'], deliverable: null },
          ], verificationGates: [{ id: 'tests', kind: 'tests', required: true, passed: null, detail: 'No successful test receipt yet.' }], completionContract: { requireVerificationGates: true, requireInteractionGates: false, requireEvidenceLedger: false }, checkpoint: { revision: 3 } } };
        case 'get_agent_task_history_cmd':
          return clone(events.filter(event => event.payload?.taskTimeline
            && (args.includeDeveloper || event.payload.taskTimeline.visibility !== 'developer'))
            .map(event => ({ ...event, source: 'taskEvent', eventSeq: event.payload?.eventSeq })));
        case 'get_agent_subtask_runs_cmd':
          return clone(subtasks);
        case 'get_agent_execution_graph_cmd':
          return clone(graph);
        case 'get_agent_task_artifacts_cmd':
          return clone(artifactSummaries);
        case 'list_agent_task_artifact_summaries_cmd':
          return artifactSummaries.map(({ payload: _payload, ...metadata }) => clone(metadata));
        case 'get_agent_task_artifact_detail_cmd': {
          const artifact = artifactSummaries.find(item => item.runId === args.runId && item.id === args.artifactId);
          if (!artifact) throw new Error('Task artifact not found');
          return clone(artifact);
        }
        case 'list_persisted_agent_task_artifacts_cmd':
          return clone(savedArtifacts.filter((artifact) => artifact.runId === String(args.runId ?? '')));
        case 'list_agent_task_artifact_versions_cmd':
          return clone(artifactVersions[String(args.artifactId ?? '')] ?? []);
        case 'create_agent_task_artifact_cmd': {
          const input = args.input as Record<string, unknown>;
          const createdAt = new Date().toISOString();
          const created = {
            id: `artifact-${artifactSeq++}`,
            runId: String(args.runId ?? ''),
            kind: String(input.kind ?? 'artifact'),
            title: String(input.title ?? 'Artifact'),
            summary: input.summary == null ? null : String(input.summary),
            content: String(input.content ?? ''),
            paths: Array.isArray(input.paths) ? input.paths : [],
            payload: input.payload ?? null,
            source: String(input.source ?? 'task_center'),
            version: 1,
            createdAt,
            updatedAt: createdAt,
          };
          savedArtifacts = [created, ...savedArtifacts];
          artifactVersions[created.id] = [
            {
              id: `${created.id}-v1`,
              artifactId: created.id,
              version: 1,
              title: created.title,
              summary: created.summary,
              content: created.content,
              paths: created.paths,
              payload: created.payload,
              createdAt,
            },
          ];
          return clone(created);
        }
        case 'update_agent_task_artifact_cmd': {
          const input = args.input as Record<string, unknown>;
          const id = String(args.artifactId ?? '');
          const updatedAt = new Date().toISOString();
          const existing = savedArtifacts.find((artifact) => artifact.id === id);
          if (!existing) return null;
          const updated = {
            ...existing,
            title: String(input.title ?? existing.title),
            summary: input.summary == null ? null : String(input.summary),
            content: String(input.content ?? existing.content),
            paths: Array.isArray(input.paths) ? input.paths : existing.paths,
            payload: input.payload ?? null,
            version: existing.version + 1,
            updatedAt,
          };
          savedArtifacts = savedArtifacts.map((artifact) => (artifact.id === id ? updated : artifact));
          artifactVersions[id] = [
            {
              id: `${id}-v${updated.version}`,
              artifactId: id,
              version: updated.version,
              title: updated.title,
              summary: updated.summary,
              content: updated.content,
              paths: updated.paths,
              payload: updated.payload,
              createdAt: updatedAt,
            },
            ...(artifactVersions[id] ?? []),
          ];
          artifactUpdateCount += 1;
          (window as unknown as { __artifactUpdateCount: number }).__artifactUpdateCount = artifactUpdateCount;
          return clone(updated);
        }
        case 'list_tool_access_map_cmd':
          return clone(toolAccess);
        case 'list_tool_permission_policies_cmd':
          return {
            session: [{ toolName: 'run_shell', decision: 'allow_session' }],
            persisted: [{ toolName: 'edit_file', decision: 'never', createdAt: nowIso }],
          };
        case 'list_project_memories_cmd':
          return [
            {
              id: 'mem-1',
              projectId: 'proj-launch',
              kind: 'decision',
              title: 'Board format',
              content: 'Use a concise board-ready brief with risks first.',
              source: 'manual',
              pinned: true,
              archived: false,
              confidence: 0.9,
              expiresAt: null,
              conflictStatus: 'clear',
              createdAt: nowIso,
              updatedAt: nowIso,
            },
          ];
        case 'create_project_memory_cmd':
          return {
            id: 'mem-created',
            projectId: String(args.projectId ?? ''),
            kind: 'decision',
            title: 'Saved task memory',
            content: 'Saved',
            source: 'task_center',
            pinned: true,
            archived: false,
            confidence: 0.8,
            expiresAt: null,
            conflictStatus: 'clear',
            createdAt: nowIso,
            updatedAt: nowIso,
          };
        case 'agent_stop_cmd':
          stopCount += 1;
          (window as unknown as { __taskStopCount: number }).__taskStopCount = stopCount;
          return null;
        case 'open_file_in_default_app':
          openFileCount += 1;
          (window as unknown as { __openFileCount: number }).__openFileCount = openFileCount;
          return null;
        case 'show_in_file_explorer':
          return null;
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
    (window as unknown as { __taskStopCount: number }).__taskStopCount = 0;
    (window as unknown as { __openFileCount: number }).__openFileCount = 0;
    (window as unknown as { __artifactUpdateCount: number }).__artifactUpdateCount = 0;
    (window as unknown as { __taskCenterInvokeCalls: Array<{ cmd: string; args: Record<string, unknown> }> }).__taskCenterInvokeCalls = invokeCalls;
    (window as unknown as { __TAURI_EVENT_PLUGIN_INTERNALS__: unknown }).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener: (_event: string, eventId: number) => {
        listeners.delete(eventId);
      },
    };
  });
});

test('task history forgets a deleted run across refresh and navigation', async ({ page }) => {
  const missing = 'deleted-task-run';
  await page.addInitScript(id => localStorage.setItem('nexa-task-center-selection', id), missing);
  await page.goto(`/tasks?runId=${missing}`);
  await expect(page.getByRole('button', { name: /Prepare board brief/ })).toBeVisible();
  await expect(page.getByText(`Not found: Agent task run ${missing}`, { exact: true })).toHaveCount(0);
  await expect(page).not.toHaveURL(/runId=/);
  expect(await page.evaluate(() => localStorage.getItem('nexa-task-center-selection'))).toBeNull();
  const reads = () => page.evaluate(id => (window as any).__taskCenterInvokeCalls.filter((call: any) => call.cmd === 'get_agent_task_run_summary_cmd' && call.args.runId === id).length, missing);
  const initial = await reads();
  await page.getByRole('button', {name:'Refresh', exact:true}).click();
  await page.getByRole('button', { name: /Prepare board brief/ }).click();
  await expect(page.getByRole('heading', { name: 'Prepare board brief' })).toBeVisible();
  expect(await reads()).toBe(initial);
});

test('workflow deep link selects an older task outside the first history page', async ({ page }) => {
  await page.goto('/tasks?runId=old-task-run');
  await expect(page.getByRole('heading', { name: 'Historical workflow output' })).toBeVisible();
  const requests = await page.evaluate(() => (window as unknown as { __taskCenterInvokeCalls: Array<{ cmd: string; args: Record<string, unknown> }> }).__taskCenterInvokeCalls);
  expect(requests.find(call => call.cmd === 'get_agent_task_run_summary_cmd')?.args).toEqual({ runId: 'old-task-run' });
});

test('task center manages runs, graph, project memory, artifacts, and risk map', async ({ page }, testInfo) => {
  await page.goto('/tasks');

  await expect(page.getByRole('heading', { name: 'Task Center' })).toBeVisible();
  await expect(page.getByText('Prepare board brief')).toBeVisible();
  await expect(page.getByText('Verify market claims')).toBeVisible();
  const initialCalls = await page.evaluate(() => {
    const calls = (window as unknown as { __taskCenterInvokeCalls: Array<{ cmd: string }> }).__taskCenterInvokeCalls;
    return calls.map((call) => call.cmd);
  });
  expect(initialCalls.filter((cmd) => cmd === 'list_agent_task_run_summaries_cmd').length).toBeLessThanOrEqual(2);
  expect(initialCalls.filter((cmd) => cmd.includes('get_agent_task_run') || cmd.includes('execution_graph'))).toEqual([]);

  await page.getByRole('button', { name: /Prepare board brief/ }).click();
  await expect(page.getByRole('heading', { name: 'Prepare board brief' })).toBeVisible();
  const workflow = page.getByTestId('workflow-run-inspector');
  await expect(workflow).toContainText('No successful test receipt yet.');
  const listReads = await page.evaluate(() => (window as any).__taskCenterInvokeCalls
    .filter((call: { cmd: string }) => call.cmd === 'list_agent_task_run_summaries_cmd').length);
  expect(listReads).toBe(initialCalls.filter(cmd => cmd === 'list_agent_task_run_summaries_cmd').length);
  await expect(workflow).toContainText('Required for completion');
  await workflow.getByRole('button', { name: /Review source evidence/ }).click();
  await expect(workflow).toContainText('Evidence collected');
  await workflow.screenshot({ path: testInfo.outputPath('workflow-run-timeline.png') });
  await page.evaluate(() => {
    const state = window as any;
    const original = state.__TAURI_INTERNALS__.invoke;
    const gate = new Promise<void>(resolve => { state.__releaseGraph = resolve; });
    state.__TAURI_INTERNALS__.invoke = async (cmd: string, args: unknown) => {
      const result = await original(cmd, args);
      if (cmd === 'get_agent_execution_graph_cmd') await gate;
      return result;
    };
  });
  await page.getByRole('button', { name: 'Execution Graph' }).dblclick();
  await page.evaluate(async () => {
    window.dispatchEvent(new CustomEvent('nexa-developer-mode-change', { detail: true }));
    await new Promise(requestAnimationFrame);
    (window as any).__releaseGraph();
    window.dispatchEvent(new CustomEvent('nexa-developer-mode-change', { detail: false }));
  });
  await expect(page.locator('body')).toContainText('Collect evidence');
  expect(await page.evaluate(() => (window as any).__taskCenterInvokeCalls
    .filter((call: { cmd: string }) => call.cmd === 'get_agent_execution_graph_cmd').length)).toBe(1);
  await expect(page.locator('body')).toContainText('Check citations');
  await expect(page.locator('body')).toContainText('Challenge assumptions');
  await page.getByRole('button', { name: 'Artifacts' }).click();
  await expect(page.getByText('brief').first()).toBeVisible();
  await expect(page.getByText('board-brief.docx')).toBeVisible();
  await page.getByRole('button', { name: 'Open file: board-brief.docx' }).click();
  await page.waitForFunction(
    () => (window as unknown as { __openFileCount?: number }).__openFileCount === 1,
    undefined,
    { timeout: 5000 },
  );
  await expect(page.getByText('Saved Artifacts', { exact: true })).toBeVisible();
  await expect(page.getByText('Editable board brief')).toBeVisible();
  const beforeSaveCalls = await page.evaluate(() => (window as any).__taskCenterInvokeCalls);
  expect(beforeSaveCalls.filter((call: { cmd: string }) => call.cmd === 'get_agent_task_artifacts_cmd' || call.cmd === 'get_agent_task_artifact_detail_cmd')).toHaveLength(0);
  expect(beforeSaveCalls.some((call: { cmd: string }) => call.cmd === 'list_agent_task_artifact_summaries_cmd')).toBe(true);
  await page.getByRole('button', { name: 'Save as editable' }).first().click();
  await expect(page.getByLabel('Title')).toHaveValue('Prepare board brief');
  const savedArtifactCalls = await page.evaluate(() => (window as any).__taskCenterInvokeCalls);
  expect(savedArtifactCalls.find((call: { cmd: string }) => call.cmd === 'get_agent_task_artifact_detail_cmd')?.args).toEqual({ runId: 'run-live', artifactId: 'run-live:root' });
  expect(savedArtifactCalls.find((call: { cmd: string }) => call.cmd === 'create_agent_task_artifact_cmd')?.args.input.payload.authoritativeDetail).toBe('Full artifact body fetched on demand');
  await page.getByLabel('Content').fill('Updated board brief content');
  await page.getByRole('button', { name: 'Save artifact' }).click();
  await page.waitForFunction(
    () => (window as unknown as { __artifactUpdateCount?: number }).__artifactUpdateCount === 1,
    undefined,
    { timeout: 5000 },
  );
  await expect(page.locator('body')).toContainText('v2');
  await page.getByRole('button', { name: 'Project Memory' }).click();
  await expect(page.getByText('Board format')).toBeVisible();
  await page.getByRole('button', { name: 'Tool Risk Map' }).click();
  await expect(page.getByText('run_shell')).toBeVisible();
  await expect(page.getByText('get_document_info')).toBeVisible();
  await expect(page.locator('body')).toContainText('Policy: allow session');
  await expect(page.locator('body')).toContainText('Policy: deny forever');

  await page.getByRole('button', { name: 'History', exact: true }).click();
  await expect(page.getByText('Task queued', { exact: true })).toBeVisible();
  await expect(page.getByText('Evidence audit: passed', { exact: true })).toHaveCount(0);
  await page.evaluate(() => {
    localStorage.setItem('nexa-developer-mode', 'true');
    window.dispatchEvent(new CustomEvent('nexa-developer-mode-change', { detail: true }));
  });
  await page.getByRole('button', { name: 'History', exact: true }).click();
  await expect(page.getByText('Evidence audit: passed', { exact: true })).toBeVisible();
  await page.evaluate(() => {
    localStorage.removeItem('nexa-developer-mode');
    window.dispatchEvent(new CustomEvent('nexa-developer-mode-change', { detail: false }));
  });
  await expect(page.getByText('Evidence audit: passed', { exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: 'History', exact: true }).click();
  await expect(page.getByText('Task queued', { exact: true })).toBeVisible();
  await expect(page.getByText('Evidence audit: passed', { exact: true })).toHaveCount(0);

  await page.getByRole('button', { name: 'Cancel task' }).click();
  await page.waitForFunction(
    () => (window as unknown as { __taskStopCount?: number }).__taskStopCount === 1,
    undefined,
    { timeout: 5000 },
  );
});

test('task home groups recent work and continues a task in one click', async ({ page }, testInfo) => {
  await enableTaskToolsComposer(page);
  await page.goto('/chat');
  const home = page.getByTestId('task-home');
  await expect(home).toHaveCount(0);
  await page.getByTestId('chat-more-options').click();
  await page.getByTestId('chat-task-tools-trigger').click();
  await expect(home).toBeVisible();
  await expect(home).toContainText('Launch plan');
  await expect(home).toContainText('Missing citations');
  await home.getByRole('button', { name: 'Waiting for you', exact: true }).click();
  await expect(home).toContainText('Older task needs input');
  await home.getByRole('button', { name: 'History', exact: true }).click();
  await expect(home).toContainText('Prepare board brief');
  await home.screenshot({ path: testInfo.outputPath('task-home.png') });
  await home.getByRole('button', { name: /Prepare board brief/ }).click();
  await expect(page).toHaveURL(/\/chat\/conv-live/);
});

test('task home refreshes the head after paging while an earlier task is active', async ({ page }) => {
  await enableTaskToolsComposer(page);
  await page.clock.install();
  await page.goto('/chat');
  await page.evaluate(() => { (window as unknown as { __taskHomeState: { pagination: boolean } }).__taskHomeState.pagination = true; });
  await page.getByTestId('chat-more-options').click();
  await page.getByTestId('chat-task-tools-trigger').click();
  const home = page.getByTestId('task-home');
  await home.getByRole('button', { name: 'Refresh', exact: true }).click();
  await home.getByRole('button', { name: 'Load more', exact: true }).click();
  await expect(home).toContainText('Older completed task');
  await page.evaluate(() => { (window as unknown as { __taskHomeState: { completed: boolean } }).__taskHomeState.completed = true; });
  await page.clock.fastForward(15_100);
  await expect(home.getByRole('button', { name: /Prepare board brief/ })).toContainText('Completed');
  await expect(home).not.toContainText('Older completed task');
  await page.evaluate(() => { (window as unknown as { __taskHomeState: { completed: boolean } }).__taskHomeState.completed = false; });
  await home.getByRole('button', { name: 'Refresh', exact: true }).click();
  await expect(home.getByRole('button', { name: /Prepare board brief/ })).toContainText('Running');
  await page.keyboard.press('Escape');
  await expect(home).toHaveCount(0);
  const summaryReads = () => page.evaluate(() => (window as unknown as { __taskCenterInvokeCalls: Array<{ cmd: string }> }).__taskCenterInvokeCalls.filter(call => call.cmd === 'list_agent_task_run_summaries_cmd').length);
  const closedReads = await summaryReads();
  await page.clock.fastForward(30_000);
  expect(await summaryReads()).toBe(closedReads);
});

test('unconfigured chat leaves task tools in the navigation', async ({ page }) => {
  await page.goto('/chat');
  await expect(page.getByRole('button', { name: 'Configure Provider' })).toBeVisible();
  await expect(page.getByTestId('task-home')).toHaveCount(0);
  expect(await page.evaluate(() => (window as unknown as { __taskCenterInvokeCalls: Array<{ cmd: string }> }).__taskCenterInvokeCalls.filter(call => call.cmd === 'list_agent_task_run_summaries_cmd'))).toEqual([]);
});

test('task center does not save a late artifact detail after selecting another task', async ({ page }) => {
  await page.goto('/tasks');
  await page.getByRole('button', { name: /Prepare board brief/ }).click();
  await page.getByRole('button', { name: 'Artifacts', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Save as editable' }).first()).toBeVisible();
  await page.evaluate(() => {
    const state = window as any;
    const original = state.__TAURI_INTERNALS__.invoke;
    state.__TAURI_INTERNALS__.invoke = async (cmd: string, args: Record<string, unknown>) => {
      const result = await original(cmd, args);
      if (cmd === 'get_agent_task_artifact_detail_cmd') {
        state.__artifactReadPending = true;
        await new Promise<void>(resolve => { state.__releaseArtifactDetail = resolve; });
        state.__artifactReadResolved = true;
      }
      return result;
    };
  });
  await page.getByRole('button', { name: 'Save as editable' }).first().click();
  await expect.poll(() => page.evaluate(() => (window as any).__artifactReadPending)).toBe(true);
  await page.getByRole('button', { name: /Verify market claims/ }).click();
  await expect(page.getByRole('heading', { name: 'Verify market claims' })).toBeVisible();
  await page.evaluate(() => (window as any).__releaseArtifactDetail());
  await expect.poll(() => page.evaluate(() => (window as any).__artifactReadResolved)).toBe(true);
  const calls = await page.evaluate(() => (window as any).__taskCenterInvokeCalls);
  expect(calls.filter((call: { cmd: string }) => call.cmd === 'create_agent_task_artifact_cmd')).toHaveLength(0);
});

test('task center bounds history transfer before long tool and output payloads reach the renderer', async ({ page }) => {
  await page.addInitScript(() => {
    const native = (window as any).__TAURI_INTERNALS__;
    const invoke = native.invoke;
    const metrics = { events: 0, bytes: 0, fullLedgerReads: 0 };
    Object.assign(window, { __historyTransfer: metrics });
    native.invoke = async (cmd: string, args: Record<string, unknown>) => {
      let result;
      if (cmd === 'get_agent_run_events_cmd') {
        metrics.fullLedgerReads++;
        result = Array.from({ length: 2_000 }, (_, i) => ({
          version: 2, runId: 'run-live', turnId: 'turn-live', eventSeq: i + 1,
          kind: i % 10 === 0 ? 'status' : 'outputDelta', phase: 'responding', visibility: 'user',
          label: `History item ${i}`, createdAt: '2026-09-20T00:00:00Z', payload: { content: 'x'.repeat(4_096) },
        }));
      } else if (cmd === 'get_agent_task_history_cmd') {
        result = Array.from({ length: 50 }, (_, i) => ({
          id: `run-live:${1501 + i * 10}`, runId: 'run-live', eventSeq: 1501 + i * 10,
          eventType: 'status', label: `History item ${1500 + i * 10}`, createdAt: '2026-09-20T00:00:00Z', source: 'agentRun',
        }));
      } else return invoke(cmd, args);
      metrics.events += result.length;
      metrics.bytes += JSON.stringify(result).length;
      return result;
    };
  });
  await page.goto('/tasks');
  await page.getByRole('button', { name: /Prepare board brief/ }).click();
  await page.getByRole('button', { name: 'History', exact: true }).click();
  await expect(page.getByText('History item 1990', { exact: true })).toBeVisible();
  const metrics = await page.evaluate(() => (window as any).__historyTransfer);
  console.log('task center history transfer:', JSON.stringify(metrics));
  expect(metrics.fullLedgerReads).toBe(0);
  expect(metrics.events).toBeLessThanOrEqual(100);
  expect(metrics.bytes).toBeLessThan(30_000);
});
