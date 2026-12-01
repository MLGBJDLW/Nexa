import { expect, type Locator, test } from '@playwright/test';

async function selectNexaOption(trigger: Locator, value: string) {
  await trigger.click();
  await trigger.page().locator(`[role="option"][data-value=${JSON.stringify(value)}]`).click();
}

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');
    localStorage.setItem('last-route', '/workflows');

    const nowIso = new Date().toISOString();
    const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value)) as T;
    const savedAutomationInputs: Array<Record<string, unknown>> = [];
    const savedAutomations: Array<Record<string, unknown>> = [];
    const workflowCalls: Array<{ cmd: string; args: Record<string, unknown> }> = [];
    (window as unknown as { __workflowCalls: typeof workflowCalls }).__workflowCalls = workflowCalls;
    (window as unknown as { __savedAutomationInputs?: Array<Record<string, unknown>> }).__savedAutomationInputs = savedAutomationInputs;
    const schedulePreviewInputs: Array<Record<string, unknown>> = [];
    (window as unknown as { __schedulePreviewInputs?: Array<Record<string, unknown>> }).__schedulePreviewInputs = schedulePreviewInputs;
    const approvalDecisions: Array<Record<string, unknown>> = [];
    (window as unknown as { __approvalDecisions?: Array<Record<string, unknown>> }).__approvalDecisions = approvalDecisions;

    const workflowCatalog = [
      {
        id: 'connector_background',
        version: 1,
        label: 'Connector + Background Task',
        description: 'Assess connector setup and background-task lifecycle risks.',
        maxParallel: 3,
        promptTemplate: 'Run the Connector + Background Task workflow for this local automation goal:\n\nGoal:\n',
        tasks: [
          {
            id: 'plan',
            roleId: 'planner',
            roleLabel: 'Planner',
            task: 'Plan the workflow.',
            expectedOutput: 'Plan.',
            deliverableStyle: 'workflow plan',
            acceptanceCriteria: ['Keep approvals explicit.'],
          },
        ],
      },
    ];
    const sources = [
      {
        id: 'source-1',
        kind: 'local_folder',
        rootPath: 'D:\\Reports',
        includeGlobs: ['**/*'],
        excludeGlobs: [],
        createdAt: nowIso,
        updatedAt: nowIso,
      },
    ];
    const approvalAutomation = {
      id: 'automation-awaiting-approval',
      name: 'Approved daily review',
      description: 'Wait for explicit approval before launch.',
      workflowTemplateId: 'connector_background',
      prompt: 'Review the daily report.',
      triggerKind: 'schedule',
      trigger: { kind: 'schedule', cron: '0 9 * * *' },
      sourceScope: ['source-1'],
      approvalPolicy: {
        requireBeforeRun: true,
        allowedTools: ['read_file'],
        riskLevel: 'medium',
      },
      scheduleConfig: {
        version: 2,
        timezone: 'Asia/Shanghai',
        misfirePolicy: 'run_latest',
        misfireGraceSeconds: 300,
        overlapPolicy: 'skip',
        executionPolicy: {
          projectId: null,
          workspacePolicy: 'deny_writes',
          sourceRootFingerprint: null,
          agentConfigId: 'cfg-scheduled',
          provider: 'alibaba_model_studio',
          providerEndpointId: 'text:alibaba-model-studio',
          model: 'ZHIPU/GLM-5.3',
          contextWindow: null,
          powerMode: 'standard',
          orchestrationProfile: 'balanced',
          collaborationMode: 'direct',
          executionMode: null,
        },
        legacyNeedsReview: false,
      },
      enabled: true,
      status: 'waiting_approval',
      lastRunAt: null,
      nextRunAt: '2026-09-01T01:00:00Z',
      createdAt: nowIso,
      updatedAt: nowIso,
    };
    const approvalRun = {
      id: 'approval-run-1',
      automationId: approvalAutomation.id,
      taskRunId: null,
      status: 'waiting_approval',
      summary: 'Waiting for approval',
      occurrenceId: 'approval-occurrence-1',
      scheduledFor: '2026-09-01T01:00:00Z',
      definitionRevision: 3,
      attempt: 1,
      createdAt: nowIso,
      finishedAt: null,
    };
    const secondApprovalRun = {
      ...approvalRun,
      id: 'approval-run-2',
      occurrenceId: 'approval-occurrence-2',
      scheduledFor: '2026-09-01T02:00:00Z',
      attempt: 2,
    };
    const callbackMap = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handlerId: number }>();
    let callbackSeq = 1;
    let listenerSeq = 1;

    const invoke = async (cmd: string, args: Record<string, unknown> = {}) => {
      workflowCalls.push({ cmd, args: clone(args) });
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
        case 'get_wizard_state_cmd':
          return { completed: true, language: 'en', aiProvider: 'open_ai', sourceAdded: true };
        case 'list_workflow_templates_cmd':
          return clone(workflowCatalog);
        case 'list_workflow_packages_cmd':
          if (window.location.search.includes('scopedPackages=1') && args.projectId !== 'reports-project') return { packages: [], errors: [] };
          return { packages: [{
            name: 'Weekly evidence review',
            projectId: typeof args.projectId === 'string' ? args.projectId : undefined,
            recipe: { version: 1, kind: 'custom', templateSnapshot: clone(workflowCatalog[0]),
              inputs: { goal: 'Review last week', context: 'Weekly brief', constraints: [], replayValues: [],
                deliverable: { format: 'markdown', instructions: '' } },
              customInstructions: 'Cite the brief', recording: null },
          }], errors: [] };
        case 'list_workflow_automations_cmd':
          return new URLSearchParams(window.location.search).has('emptySchedules') ? [] : [clone(approvalAutomation), ...clone(savedAutomations)];
        case 'list_due_workflow_automations_cmd':
          return [];
        case 'list_workflow_automation_approvals_cmd':
          return approvalDecisions.length === 0
            ? [clone(approvalRun), ...(window.location.search.includes('multiApproval=1') ? [clone(secondApprovalRun)] : [])]
            : [];
        case 'list_projects_cmd':
          return window.location.search.includes('scopedPackages=1')
            ? [{ id: 'reports-project', name: 'Reports project', sourceScope: ['source-1'] }] : [];
        case 'list_sources':
          return clone(sources);
        case 'list_agent_configs_cmd':
          return [{
            id: 'cfg-scheduled',
            name: 'Scheduled GLM',
            provider: 'alibaba_model_studio',
            providerEndpointId: 'text:alibaba-model-studio',
            baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
            model: 'ZHIPU/GLM-5.3',
            contextWindow: null,
            isDefault: true,
          }];
        case 'material_batch_status_cmd':
          return {ready:false,claimed:false,changed:false,items:[{role:'Sales',state:'missing',files:[]}]};
        case 'get_learning_governance_snapshot_cmd':
          return {
            skillStats: [],
            pendingProposals: 0,
            proceduralMemoryCount: 0,
            memoryInjectionCount: 0,
            recommendations: [],
          };
        case 'save_workflow_automation_cmd': {
          const input = clone(args.input as Record<string, unknown>);
          const scheduleConfig = clone(args.scheduleConfig ?? approvalAutomation.scheduleConfig);
          const recipe = clone(args.recipe);
          savedAutomationInputs.push({ ...input, scheduleConfig, recipe, expectedRevision: args.expectedRevision });
          const saved = {
            ...(input as Record<string, unknown>),
            scheduleConfig, recipe,
            prompt: input.prompt || JSON.stringify(recipe),
            definitionRevision: Number(args.expectedRevision ?? 0) + 1,
            id: 'automation-recorded',
            triggerKind: 'manual',
            status: 'ready',
            lastRunAt: null,
            nextRunAt: null,
            createdAt: nowIso,
            updatedAt: nowIso,
          };
          savedAutomations.splice(0, savedAutomations.length, saved);
          return clone(saved);
        }
        case 'preview_workflow_authoring_cmd': {
          const prompt = (args.input as { prompt: string }).prompt || JSON.stringify(args.recipe);
          const replay = (args.recipe as { inputs?: { replayValues?: string[] } })?.inputs?.replayValues ?? [];
          return { prompt: `${prompt}\nRuntime values for this replay\n${replay.join('\n')}`, contentDigest: 'preview-digest', recipe: args.recipe, definitionRevision: null };
        }
        case 'preview_saved_workflow_run_cmd':
          return { prompt: 'Saved workflow preview', contentDigest: 'saved-preview-digest', resolvedInputs: args.inputs, definitionRevision: savedAutomations[0]?.definitionRevision ?? 1 };
        case 'start_workflow_automation_run_cmd':
          if (window.location.search.includes('failLaunch=1')) throw new Error('The selected model is unavailable');
          return { status: 'pending_approval', run: { ...approvalRun, automationId: args.id } };
        case 'list_workflow_run_history_cmd':
          return [{ ...approvalRun, id: 'historical-workflow-run', status: 'completed', definitionRevision: 1, taskRunId: 'old-task-run', conversationId: 'old-conversation' }];
        case 'get_workflow_run_snapshot_cmd':
          return { compiledPrompt: 'Original goal and original evidence from revision 1' };
        case 'preview_workflow_automation_schedule_cmd':
          schedulePreviewInputs.push(clone(args));
          return {
            cron: String(args.cron),
            timezone: String(args.timezone),
            occurrences: [1, 2, 3, 4, 5].map((day) => ({
              scheduledFor: `2026-09-0${day}T01:00:00Z`,
              localTime: `2026-09-0${day}T09:00:00+08:00[Asia/Shanghai]`,
            })),
          };
        case 'approve_workflow_automation_run_cmd':
          approvalDecisions.push({ decision: 'approved', ...clone(args) });
          return {
            conversationId: 'approval-conversation',
            taskRunId: 'approval-task-run',
            taskOrchestratorRunId: approvalRun.id,
            ticket: {},
          };
        case 'deny_workflow_automation_run_cmd':
          approvalDecisions.push({ decision: 'denied', ...clone(args) });
          return { ...clone(approvalRun), status: 'cancelled' };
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

test('a material batch saves its period, required files and source, and shows missing materials', async ({ page }) => {
  await page.goto('/workflows?tab=automations');
  await page.getByRole('button', {name:'Materials complete', exact:true}).click();
  await page.getByRole('textbox', {name:'Name',exact:true}).fill('Month end');
  await page.getByRole('textbox', {name:'Prompt',exact:true}).fill('Prepare the report.');
  await page.getByRole('textbox', {name:'Store or group'}).fill('East');
  await page.getByRole('textbox', {name:'Period',exact:true}).fill('2026-11');
  await page.getByRole('textbox', {name:'Material name'}).fill('Sales');
  await page.getByRole('textbox', {name:'Expected filename'}).fill('{store}-{period}-sales.xlsx');
  await page.getByRole('textbox', {name:'Exact first line or first-row cell (optional)'}).fill('{period}');
  await page.getByRole('button', {name:'Source scope', exact:true}).click();
  await page.getByRole('menuitemcheckbox').first().click();
  await page.keyboard.press('Escape');
  await page.getByRole('button', {name:'Save automation',exact:true}).click();
  await expect(page.getByText('Waiting for materials', {exact:true})).toBeVisible();
  await expect.poll(()=>page.evaluate(()=>(window as any).__savedAutomationInputs.at(-1)?.trigger)).toEqual({
    kind:'material_batch',store:'East',period:'2026-11',roles:[{name:'Sales',filename:'{store}-{period}-sales.xlsx',header:'{period}'}]
  });
});

test('scheduled tasks retain their link and tab when reopened', async ({ page }, testInfo) => {
  await page.goto('/workflows');
  const schedules = page.getByRole('button', { name: 'Automations', exact: true });
  const workflows = page.getByRole('link', { name: 'Workflows', exact: true });
  await expect(workflows).toHaveAttribute('aria-current', 'page');
  await schedules.click();
  await expect(page).toHaveURL(/\/workflows\?tab=automations$/);
  await expect(schedules).toHaveAttribute('aria-pressed', 'true');
  await expect(workflows).toHaveAttribute('aria-current', 'page');
  await expect(page.getByRole('heading', { name: 'Scheduled tasks', exact: true })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Saved tasks (1)', exact: true })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Approved daily review', exact: true })).toBeVisible();
  await page.reload();
  await expect(page.getByRole('button', { name: 'Automations', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await page.screenshot({ path: testInfo.outputPath('scheduled-tasks.png') });
  await workflows.click();
  await expect(workflows).toHaveAttribute('aria-current', 'page');
  await expect(schedules).toHaveAttribute('aria-pressed', 'false');
  await page.goBack();
  await expect(page.getByRole('heading', { name: 'Scheduled tasks', exact: true })).toBeVisible();
});

test('scheduled tasks show an actionable empty state', async ({ page }) => {
  await page.goto('/workflows?tab=automations&emptySchedules=1');
  await expect(page.getByRole('heading', { name: 'Scheduled tasks', exact: true })).toBeVisible();
  await expect(page.getByText('No tasks yet. Create a schedule to get started.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Create automation', exact: true })).toBeVisible();
});

test('scheduled tasks remain reachable without clipping the rail footer at minimum height', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 600 });
  await page.goto('/workflows');
  const rail = page.getByTestId('app-navigation-rail');
  const update = rail.getByTestId('sidebar-update-toggle');
  await expect(update).toBeInViewport({ ratio: 1 });
  const railBox = (await rail.boundingBox())!;
  const schedules = page.getByRole('button', { name: 'Automations', exact: true });
  await schedules.scrollIntoViewIfNeeded();
  await schedules.click();
  await expect(page).toHaveURL(/\/workflows\?tab=automations$/);
  const updateBox = (await update.boundingBox())!;
  expect(updateBox.y + updateBox.height).toBeLessThanOrEqual(railBox.y + railBox.height);
});

test('recorded workflow can be previewed and saved as an automation', async ({ page }) => {
  await page.goto('/workflows');

  await page.getByRole('button', { name: 'Record & Replay' }).click();
  await page.getByPlaceholder('Weekly report export').fill('Weekly report export');
  await page.getByPlaceholder('What the workflow should accomplish').fill('Download the recurring weekly report and summarize anomalies.');
  await page.getByPlaceholder('client\nperiod\noutput format').fill('period\nrecipient');
  await page.getByPlaceholder('client = Acme\nperiod = last week').fill('period = 2026-W25');
  await page.getByPlaceholder('Open report page and export CSV').fill('Open the report page, choose the weekly date range, and export CSV.');
  await page.getByPlaceholder('Export is complete\nResult was verified').fill('CSV exported\nSummary includes anomalies');

  await expect(page.getByText('Replay this recorded workflow as an adaptable Nexa procedure.')).toBeVisible();
  await expect(page.getByText('Workflow: Weekly report export')).toBeVisible();
  await expect(page.getByText('Runtime values for this replay')).toBeVisible();

  await page.getByRole('button', { name: 'Save as automation' }).click();

  const saved = await page.evaluate(() => (
    window as unknown as { __savedAutomationInputs?: Array<Record<string, unknown>> }
  ).__savedAutomationInputs?.[0]);
  expect(saved?.name).toBe('Weekly report export');
  expect(saved?.workflowTemplateId).toBe('connector_background');
  expect(saved?.trigger).toEqual({ kind: 'manual' });
  expect(String(saved?.prompt)).toContain('Workflow: Weekly report export');
  expect(String(saved?.prompt)).toContain('Success criteria');
  expect(saved?.recipe).toMatchObject({ version: 1, kind: 'recorded', inputs: { replayValues: ['period = 2026-W25'] }, recording: { successCriteria: ['CSV exported', 'Summary includes anomalies'] } });
  await page.getByRole('button', { name: 'Automations', exact: true }).click();
  const card = page.locator('article').filter({ hasText: 'Weekly report export' });
  await card.getByRole('button', { name: 'Update automation' }).click();
  await expect(page.getByPlaceholder('Open report page and export CSV')).toHaveValue('Open the report page, choose the weekly date range, and export CSV.');
  await expect(page.getByPlaceholder('client = Acme\nperiod = last week')).toHaveValue('period = 2026-W25');
});

test('a portable workflow opens for review without creating a schedule or run', async ({ page }) => {
  await page.goto('/workflows');
  const card = page.getByRole('article').filter({ has: page.getByRole('heading', { name: 'Weekly evidence review' }) });
  await card.getByRole('button').click();
  const panel = page.getByTestId('workflow-authoring');
  await expect(panel.getByRole('textbox', { name: 'Goal', exact: true })).toHaveValue('Review last week');
  const writes = await page.evaluate(() => (window as unknown as { __savedAutomationInputs: unknown[] }).__savedAutomationInputs.length);
  expect(writes).toBe(0);
  await page.goto('/workflows?scopedPackages=1');
  await expect(card).toHaveCount(0);
  await page.getByRole('combobox', { name: /Project boundary/ }).click();
  await page.getByRole('option', { name: 'Reports project' }).click();
  await card.getByRole('button').click();
  await panel.getByRole('button', { name: 'Save a copy' }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __savedAutomationInputs: Array<{ sourceScope: string[]; scheduleConfig: {executionPolicy: {projectId: string}} }> })
      .__savedAutomationInputs.map(input => [input.scheduleConfig.executionPolicy.projectId, ...input.sourceScope])
  )).toEqual([['reports-project', 'source-1']]);
});

test('template copy preserves full inputs, supports settings and runs with temporary inputs', async ({ page }, testInfo) => {
  await page.goto('/workflows');
  await page.getByRole('button', { name: 'Run', exact: true }).click();
  const panel = page.getByTestId('workflow-authoring');
  await expect(panel).toBeVisible();
  await panel.getByLabel('Name', { exact: true }).fill('Monthly evidence review');
  await panel.getByRole('textbox', { name: 'Goal', exact: true }).fill('Validate the monthly report');
  const longContext = 'Source evidence 数据\n'.repeat(900) + 'END_OF_REQUIRED_CONTEXT';
  await panel.getByRole('textbox', { name: 'Context', exact: true }).fill(longContext);
  await panel.getByLabel('Constraints (one per line)').fill('Cite all numbers\nKeep the source files unchanged');
  await panel.getByRole('button', { name: 'Add stage', exact: true }).click();
  await panel.getByRole('textbox', { name: 'Task', exact: true }).fill('Check the source-backed result');
  await panel.getByRole('textbox', { name: 'Expected output', exact: true }).fill('Verification receipt with evidence');
  await panel.getByRole('button', { name: 'Preview', exact: true }).click();
  await expect(panel.locator('pre')).toContainText('END_OF_REQUIRED_CONTEXT');
  await panel.screenshot({ path: testInfo.outputPath('workflow-authoring.png') });
  await panel.getByRole('button', { name: 'Save a copy', exact: true }).click();
  const card = page.locator('article').filter({ hasText: 'Monthly evidence review' });
  await expect(card).toBeVisible();
  await card.getByRole('button', { name: 'Update automation' }).click();
  await expect(panel.getByRole('textbox', { name: 'Context', exact: true })).toHaveValue(longContext);
  await panel.getByRole('button', { name: 'Close', exact: true }).click();
  await card.getByRole('button', { name: 'Trigger and permissions' }).click();
  await expect(page.getByRole('textbox', { name: 'Prompt', exact: true })).toHaveAttribute('readonly', '');
  await page.getByRole('button', { name: 'Folder', exact: true }).click();
  await page.getByLabel('Folder path').fill('D:\\Reports');
  await page.getByRole('button', { name: 'Save automation', exact: true }).click();
  await card.getByRole('button', { name: 'Run', exact: true }).click();
  await panel.getByRole('textbox', { name: 'Goal', exact: true }).fill('Validate only October');
  await panel.getByRole('button', { name: 'Run', exact: true }).click();
  await expect(panel).toHaveCount(0);
  const state = await page.evaluate(() => ({
    saved: (window as unknown as { __savedAutomationInputs: Array<Record<string, unknown>> }).__savedAutomationInputs,
    calls: (window as unknown as { __workflowCalls: Array<{ cmd: string; args: Record<string, unknown> }> }).__workflowCalls,
  }));
  expect(state.saved).toHaveLength(2);
  expect((state.saved[0].recipe as { templateSnapshot: { tasks: unknown[] } }).templateSnapshot.tasks).toHaveLength(2);
  expect(state.saved[1]).toMatchObject({ expectedRevision: 1, trigger: { kind: 'folder', path: 'D:\\Reports' }, recipe: { version: 1, inputs: { goal: 'Validate the monthly report', context: longContext } } });
  const launch = state.calls.find(call => call.cmd === 'start_workflow_automation_run_cmd');
  expect(launch?.args.options).toMatchObject({ expectedRevision: 2, previewDigest: 'saved-preview-digest', inputs: { goal: 'Validate only October' } });
  expect((launch?.args.options as { clientRequestId: string }).clientRequestId).toMatch(/^[0-9a-f-]{36}$/);
  await card.getByRole('button', { name: 'Run history' }).click();
  await page.getByRole('button', { name: 'View saved inputs' }).click();
  await expect(page.getByText('Original goal and original evidence from revision 1', { exact: true })).toBeVisible();
});

test('run failure keeps the authoring input dialog open for correction', async ({ page }) => {
  await page.goto('/workflows?failLaunch=1');
  await page.getByRole('button', { name: 'Run', exact: true }).click();
  const panel = page.getByTestId('workflow-authoring');
  await panel.getByRole('textbox', { name: 'Goal', exact: true }).fill('Review the unavailable model route');
  await panel.getByRole('button', { name: 'Save and run', exact: true }).click();
  await expect(panel.getByRole('alert')).toContainText('The selected model is unavailable');
  await expect(panel.getByRole('textbox', { name: 'Goal', exact: true })).toHaveValue('Review the unavailable model route');
});

test('scheduled workflow previews timezone and saves provider-managed execution policy', async ({ page }) => {
  await page.goto('/workflows');
  await page.getByRole('button', { name: 'Automations' }).click();

  await page.getByLabel('Name').fill('Weekday GLM review');
  await page.getByLabel('Description').fill('Review the latest report every weekday.');
  await page.getByLabel('Prompt').fill('Review the latest report and return only material changes.');
  await page.getByRole('button', { name: 'Schedule', exact: true }).click();
  await page.getByLabel('Cron').fill('0 9 * * 1-5');
  await page.getByLabel('Timezone (IANA)').fill('Asia/Shanghai');

  // The preview is debounced. Verify the edited form before Save resets it and
  // legitimately issues a new preview for the next blank form's defaults.
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __schedulePreviewInputs?: Array<Record<string, unknown>> })
      .__schedulePreviewInputs?.at(-1),
  )).toMatchObject({ cron: '0 9 * * 1-5', timezone: 'Asia/Shanghai', limit: 5 });
  await expect(page.getByText('Next 5 runs')).toBeVisible();
  await expect(page.getByText('2026-09-01T09:00:00+08:00[Asia/Shanghai]')).toBeVisible();
  await selectNexaOption(
    page.getByText('Agent configuration', { exact: true }).locator('..').locator('[data-nexa-select-trigger]'),
    'cfg-scheduled',
  );
  await expect(page.getByLabel('Model override')).toHaveValue('ZHIPU/GLM-5.3');
  await expect(page.getByLabel('Context window')).toHaveValue('');
  await expect(page.getByLabel('Context window')).toHaveAttribute('placeholder', 'Provider default (Auto)');
  await selectNexaOption(
    page.getByText('Power mode', { exact: true }).locator('..').locator('[data-nexa-select-trigger]'),
    'nexus',
  );
  await selectNexaOption(
    page.getByText('Orchestration profile', { exact: true }).locator('..').locator('[data-nexa-select-trigger]'),
    'codeUltra',
  );
  await page.getByLabel('Approval before run').uncheck();
  await page.getByLabel('Allowed tools').fill('read_file, web_search');
  await page.getByRole('button', { name: 'Save automation' }).click();

  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __savedAutomationInputs?: Array<Record<string, unknown>> })
      .__savedAutomationInputs?.[0],
  )).toMatchObject({ trigger: { kind: 'schedule', cron: '0 9 * * 1-5' } });
  const state = await page.evaluate(() => ({
    saved: (window as unknown as { __savedAutomationInputs?: Array<Record<string, unknown>> })
      .__savedAutomationInputs?.[0],
  }));
  expect(state.saved?.trigger).toEqual({ kind: 'schedule', cron: '0 9 * * 1-5' });
  expect(state.saved?.approvalPolicy).toEqual({
    requireBeforeRun: false,
    allowedTools: ['read_file', 'web_search'],
    riskLevel: 'medium',
  });
  expect(state.saved?.scheduleConfig).toMatchObject({
    version: 2,
    timezone: 'Asia/Shanghai',
    misfirePolicy: 'run_latest',
    overlapPolicy: 'skip',
    legacyNeedsReview: false,
    executionPolicy: {
      agentConfigId: 'cfg-scheduled',
      provider: 'alibaba_model_studio',
      providerEndpointId: 'text:alibaba-model-studio',
      model: 'ZHIPU/GLM-5.3',
      contextWindow: null,
      workspacePolicy: 'deny_writes',
      powerMode: 'nexus',
      orchestrationProfile: 'codeUltra',
    },
  });
});

test('isolated scheduled patch mode forces the visible safe execution contract', async ({ page }) => {
  await page.goto('/workflows');
  await page.getByRole('button', { name: 'Automations' }).click();

  await selectNexaOption(
    page.getByText('Workspace writes', { exact: true }).locator('..').locator('[data-nexa-select-trigger]'),
    'isolated_patch',
  );

  await expect(page.getByText(/Requires exactly one explicit Source and Code Ultra/)).toBeVisible();
  await expect(
    page.getByText('Orchestration profile', { exact: true }).locator('..').locator('[data-nexa-select-trigger]'),
  ).toContainText('Code Ultra');
  await expect(
    page.getByText('Overlap policy', { exact: true }).locator('..').locator('[data-nexa-select-trigger]'),
  ).toContainText('Skip while another run is active');
});

test('durable scheduled approval can be explicitly approved from Workbench', async ({ page }) => {
  await page.goto('/workflows');
  await page.getByRole('button', { name: 'Automations' }).click();

  await expect(page.getByText('Waiting for pre-run approval')).toBeVisible();
  await expect(page.getByText(/rev 3 · attempt 1/)).toBeVisible();
  await page.getByRole('button', { name: 'Approve and run' }).click();

  await expect(page).toHaveURL(/\/chat\/approval-conversation$/);
  const decisions = await page.evaluate(() => (
    window as unknown as { __approvalDecisions?: Array<Record<string, unknown>> }
  ).__approvalDecisions);
  expect(decisions).toEqual([{ decision: 'approved', runId: 'approval-run-1', conversationId: null }]);
});

test('durable scheduled approval can be denied without launching Chat', async ({ page }) => {
  await page.goto('/workflows');
  await page.getByRole('button', { name: 'Automations' }).click();

  await page.getByRole('button', { name: 'Deny' }).click();
  await expect(page.getByText('Waiting for pre-run approval')).toHaveCount(0);
  await expect(page).toHaveURL(/\/workflows\?tab=automations$/);
  const decisions = await page.evaluate(() => (
    window as unknown as { __approvalDecisions?: Array<Record<string, unknown>> }
  ).__approvalDecisions);
  expect(decisions).toEqual([{ decision: 'denied', runId: 'approval-run-1' }]);
});

test('every overlapping scheduled occurrence keeps its own approval controls', async ({ page }) => {
  await page.goto('/workflows?multiApproval=1');
  await page.getByRole('button', { name: 'Automations' }).click();

  await expect(page.getByText('Waiting for pre-run approval')).toHaveCount(2);
  await expect(page.getByRole('button', { name: 'Approve and run' })).toHaveCount(2);
  await expect(page.getByRole('button', { name: 'Deny' })).toHaveCount(2);
  await expect(page.getByText(/rev 3 · attempt 1/)).toBeVisible();
  await expect(page.getByText(/rev 3 · attempt 2/)).toBeVisible();
});
