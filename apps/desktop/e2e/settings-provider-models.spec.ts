import { selectControl } from './select-control';
import { expect, type Locator, test } from "@playwright/test";
import { readFileSync } from "node:fs";
import { bindProviderModelCatalogCredential, providerModelCatalogCacheKey } from '../src/lib/providerModelCatalog';
import { attachModelDescriptors } from '../src/lib/modelCatalog';
import { bindTtsVoiceCatalogCredential, ttsVoiceCatalogCacheKey } from '../src/lib/ttsVoiceCatalog';

const imageProviderPresets = JSON.parse(
  readFileSync(new URL("../../../shared/image-provider-presets.json", import.meta.url), "utf8"),
) as unknown[];

test('knowledge export settings issue and revoke a selected source grant', async ({ page }) => {
  await page.goto('/settings', { waitUntil: 'domcontentloaded' });
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = async (command: string, args: any) => {
      if (command === 'list_sources') return [
        { id: '10000000-0000-4000-8000-000000000001', rootPath: '/notes/shared' },
        { id: '10000000-0000-4000-8000-000000000002', rootPath: '/notes/private' },
      ];
      if (command === 'list_knowledge_exports') return [];
      if (command === 'approve_knowledge_export') {
        (window as any).__knowledgeSources = args.sourceIds;
        return { grant: { id: 'grant', sourceIds: args.sourceIds, rootPaths: ['/notes/shared'] }, configuration: { demo: 'local-client-config' } };
      }
      if (command === 'revoke_knowledge_export') {
        (window as any).__revokedKnowledge = args.id;
        return;
      }
      return original(command, args);
    };
  });
  await page.getByRole('tab', { name: 'Models & Embedding', exact: true }).click();
  await page.getByRole('button', { name: /Share knowledge via MCP/ }).click();
  const approve = page.getByRole('button', { name: 'Approve selected sources' });
  await expect(approve).toBeDisabled();
  await page.getByRole('checkbox', { name: '/notes/shared' }).check();
  await approve.click();
  await expect(page.getByRole('textbox', { name: /private configuration/ })).toHaveValue(/local-client-config/);
  expect(await page.evaluate(() => (window as any).__knowledgeSources)).toEqual(['10000000-0000-4000-8000-000000000001']);
  await page.getByRole('button', { name: 'Revoke access' }).click();
  await expect(page.getByRole('textbox', { name: /private configuration/ })).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__revokedKnowledge)).toBe('grant');
});

test('video settings bind a model to an account of the same provider', async ({ page }) => {
  await page.goto('/settings');
  const catalog: Array<{
    providerId: string;
    models: { modelId: string; displayName: string; selectable: boolean }[];
  }> = JSON.parse(readFileSync(new URL('../../../shared/video-provider-presets.json', import.meta.url), 'utf8'));
  const presets = catalog.map(preset => ({
    providerId: preset.providerId,
    models: preset.models.filter(model => model.selectable)
      .map(({ modelId, displayName }) => ({ modelId, displayName })),
  }));
  await page.evaluate((presets) => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    const view = {
      providerId: 'openrouter', models: { openrouter: 'alibaba/wan-2.6' },
      accounts: { openrouter: { connectionId: 'deleted-account', hasKey: false } },
      connections: [
        { id: 'runway-account', name: 'Runway team', providerId: 'runway' },
        { id: 'router-account', name: 'OpenRouter team', providerId: 'openrouter' },
        { id: 'ark-account', name: 'Ark Beijing', providerId: 'bytedance' },
      ],
      presets,
    };
    host.invoke = async (command: string, args: any) => {
      if (command === 'get_video_generation_settings_cmd') return view;
      if (command === 'save_video_generation_settings_cmd') {
        (window as any).__savedVideoRoute = args.input;
        const { providerId, connectionId } = args.input;
        return { ...view, providerId, accounts: { [providerId]: { connectionId, hasKey: false } } };
      }
      return original(command, args);
    };
  }, presets);
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  const panel = page.locator('[data-provider-category="video-generation"]');
  await expectNexaValue(panel.getByRole('combobox').nth(1), 'alibaba/wan-2.6');
  await expectNexaValue(panel.getByRole('combobox').nth(2), 'deleted-account');
  await expect(panel.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  await selectControl(panel.getByRole('combobox').nth(1), 'google/veo-3.1');
  await selectControl(panel.getByRole('combobox').nth(1), 'black-forest-labs/flux-video-edit');
  await expect(panel.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  await selectControl(panel.getByRole('combobox').nth(2), 'router-account');
  await expect(panel.locator('input[type=password]')).toHaveCount(0);
  await panel.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(panel.getByRole('status')).toHaveText('Video settings saved');
  expect(await page.evaluate(() => (window as any).__savedVideoRoute)).toEqual({
    providerId:'openrouter', modelId:'black-forest-labs/flux-video-edit', connectionId:'router-account', apiKey:null,
  });
  await selectControl(panel.getByRole('combobox').nth(0), 'bytedance');
  await selectControl(panel.getByRole('combobox').nth(1), 'doubao-seedance-2-6-261215');
  await selectControl(panel.getByRole('combobox').nth(2), 'ark-account');
  await panel.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(panel.getByRole('status')).toHaveText('Video settings saved');
  expect(await page.evaluate(() => (window as any).__savedVideoRoute)).toEqual({
    providerId: 'bytedance', modelId: 'doubao-seedance-2-6-261215', connectionId: 'ark-account', apiKey: null,
  });
  await selectControl(panel.getByRole('combobox').nth(0), 'runway');
  await selectControl(panel.getByRole('combobox').nth(2), 'runway-account');
  await expect(panel.locator('input[type=password]')).toHaveCount(0);
  await panel.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(panel.getByRole('status')).toHaveText('Video settings saved');
  expect(await page.evaluate(() => (window as any).__savedVideoRoute)).toEqual({
    providerId: 'runway', modelId: 'gen4.5', connectionId: 'runway-account', apiKey: null,
  });
});

for (const [provider, placeholder, endpoint] of [
  ['strata', 'http://127.0.0.1:8080/v1', 'https://inference.example.test/team/strata/v1'],
  ['ollama', 'http://localhost:11434', 'https://inference.example.test/team/ollama'],
] as const) {
  test(`${provider} discovers and saves a remote model behind a proxy`, async ({ page }) => {
    await page.goto('/settings');
    await page.evaluate((provider) => {
      const host = (window as any).__TAURI_INTERNALS__;
      const original = host.invoke;
      host.invoke = async (command: string, args: any) => {
        if (command === 'refresh_provider_model_catalog_cmd' && args.config.provider === provider) {
          (window as any).__lastDiscovery = args.config;
          return {
            provider, baseUrl: args.config.baseUrl, refreshedAt: new Date().toISOString(),
            liveDiscoverySucceeded: true, models: [{
              id: 'my-served-model', name: 'my-served-model', source: 'discovered', status: 'active',
              recommended: false, regions: ['local'], lastVerifiedAt: null, modalities: ['text'],
              supportsTools: null, supportsStructuredOutput: null, reasoningEfforts: [],
            }],
          };
        }
        return original(command, args);
      };
    }, provider);
    await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
    await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
    await page.locator(`[data-provider-preset-id="${provider}"]`).click();
    const form = page.locator('form').filter({ has: page.getByRole('button', { name: 'Save', exact: true }) });
    await form.getByPlaceholder(placeholder).fill(endpoint);
    const refresh = form.getByTestId('refresh-provider-models');
    await expect(refresh).toBeEnabled();
    await form.locator('input[type="password"]').fill('local-instance-key');
    await refresh.click();
    await expect.poll(() => page.evaluate(() => (window as any).__lastDiscovery)).toMatchObject({ provider, baseUrl: endpoint, apiKey: 'local-instance-key' });
    await selectControl(form.getByTestId('default-model-picker'), 'my-served-model');
    await form.getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => page.evaluate(() => (window as any).__savedAgentConfig)).toMatchObject({
      provider, baseUrl: endpoint, model: 'my-served-model', apiKey: 'local-instance-key',
    });
  });
}

test('GLM Coding Plan shows a credential entry and does not treat ZCode sign-in as ACP authentication', async ({ page }, testInfo) => {
  await page.goto('/settings');
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = async (command: string, args: any) => {
      if (command === 'inspect_external_agent_cmd' && args.provider === 'acp_glm_acp_agent') {
        if (!args.launch.env?.Z_AI_API_KEY) {
          throw new Error('GLM Agent needs a Coding Plan API key. ZCode account sign-in does not authenticate this ACP adapter. No prompt was sent.');
        }
        return { models: ['glm-5.4', 'glm-5.3', 'glm-5.3-flash'].map(id => ({ id, name: id, reasoningEfforts: [] })),
          configOptions: [], commands: [] };
      }
      return original(command, args);
    };
  });
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
  await page.getByRole('tab', { name: 'External agents', exact: true }).click();
  await page.locator('[data-provider-preset-id="acp-glm-acp-agent"]').click();
  const form = page.getByTestId('external-agent-form');
  const probe = form.getByRole('button', { name: /check connection/i });
  await expect(form.getByTestId('glm-coding-plan-credentials')).toContainText('ZCode account sign-in is separate');
  await form.getByText('Advanced', { exact: true }).click();
  await form.getByLabel('Working directory', { exact: true }).fill('D:/removed/Temp');
  await form.getByRole('button', { name: 'Use automatic workspace', exact: true }).click();
  await expect(form.getByLabel('Working directory', { exact: true })).toHaveValue('');
  await probe.click();
  await expect(form.getByRole('alert')).toContainText('No prompt was sent');
  await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  const planKey = form.getByLabel('GLM Coding Plan API key', { exact: true });
  await planKey.fill('fixture-plan-key');
  await selectControl(form.getByRole('combobox', { name: 'Coding Plan model endpoint' }), 'https://open.bigmodel.cn/api/coding/paas/v4');
  await expect(planKey).toHaveValue('fixture-plan-key');
  expect(await form.locator('textarea').last().inputValue()).not.toContain('fixture-plan-key');
  await probe.click();
  const picker = form.getByRole('combobox', { name: 'Default Model' });
  await expect(picker).toContainText('glm-5.4');
  await selectControl(picker, 'glm-5.3');
  await selectControl(picker, 'glm-5.4');
  await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
  await form.screenshot({ path: testInfo.outputPath('glm-coding-plan-setup.png') });
  await form.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem('nexa-e2e-acp-launch') ?? '{}').launch)).toMatchObject({
    env: { Z_AI_API_KEY: 'fixture-plan-key', ACP_GLM_BASE_URL: 'https://open.bigmodel.cn/api/coding/paas/v4' },
    configOptionsModel: 'glm-5.4',
  });
  expect(await page.evaluate(() => (window as any).__savedAgentConfig.model)).toBe('glm-5.4');
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem('nexa-e2e-acp-launch') ?? '{}').launch?.workingDirectory)).toBe('');
});

test('Copilot API imports an account and discovers its models independently of CLI runtimes', async ({ page }, testInfo) => {
  await page.goto('/settings');
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = async (command: string, args: any) => {
      if (command === 'import_github_copilot_api_token_cmd') return 'test-github-account-token';
      if (command !== 'refresh_provider_model_catalog_cmd' || args.config.provider !== 'github_copilot_api') return original(command, args);
      return { provider:'github_copilot_api', baseUrl:args.config.baseUrl, refreshedAt:new Date().toISOString(), liveDiscoverySucceeded:true,
        models:[{id:'claude-opus-5.5',name:'Claude Opus 5.5',recommended:false,source:'discovered',status:'active',modalities:['text','image'],supportsTools:true,reasoningEfforts:['low','medium','high'],
          capabilities:{vision:true,reasoning:{mode:'optional',defaultEnabled:true,defaultEffort:'low',effortLevels:['low','medium','high'],effortBudgetExclusive:true}}}] };
    };
  });
  await page.getByRole('tab', { name:'AI Providers', exact:true }).click();
  await page.getByRole('button', { name:'Add Provider', exact:true }).click();
  await page.getByRole('button', { name:/GitHub Copilot API/ }).click();
  const form = page.locator('form').filter({ has:page.getByRole('button', { name:'Save', exact:true }) });
  await expect(form.getByTestId('copilot-api-account')).toBeVisible();
  await form.getByRole('button', { name:'Use GitHub CLI account', exact:true }).click();
  await expect(form.locator('input[type="password"]')).toHaveValue('test-github-account-token');
  await form.getByTestId('refresh-provider-models').click();
  await selectControl(form.getByTestId('default-model-picker'), 'claude-opus-5.5');
  await expect(form.getByTestId('default-model-picker')).toContainText('Claude Opus 5.5');
  await expect(form.getByTestId('provider-model-catalog-status')).toBeVisible();
  await form.screenshot({ path:testInfo.outputPath('copilot-api-provider.png') });
  await form.getByRole('button', { name:'Save', exact:true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAgentConfig)).toMatchObject({provider:'github_copilot_api',model:'claude-opus-5.5',apiKey:'test-github-account-token',reasoningEnabled:true,reasoningEffort:'low'});
  await page.getByRole('button', { name:'Add Provider', exact:true }).click();
  await page.getByRole('button', { name:/GitHub Copilot API/ }).click();
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = (command: string, args: any) => command === 'import_github_copilot_api_token_cmd'
      ? new Promise(resolve => { (window as any).__finishGithubImport = () => resolve('late-account-token'); })
      : original(command, args);
  });
  await form.getByRole('button', { name:'Use GitHub CLI account', exact:true }).click();
  const providerField = form.locator('label').filter({ hasText:'Provider Type' }).locator('xpath=..');
  await selectControl(providerField.locator('[data-nexa-select-trigger]:not(#image-generation-source)'), 'open_ai');
  await page.evaluate(() => (window as any).__finishGithubImport());
  await expect(form.locator('input[type="password"]')).toHaveValue('');
});

test('usage groups providers and compares models without collapsing filter choices', async ({ page }, testInfo) => {
  await page.goto('/settings');
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    const records = [
      { providerId: 'open_ai', modelId: 'shared-model', totalTokens: 1200, requestCount: 3 },
      { providerId: 'open_ai', modelId: 'small-model', totalTokens: 300, requestCount: 2 },
      { providerId: 'open_router', modelId: 'openai/shared-model', totalTokens: 800, requestCount: 4 },
      { providerId: 'anthropic', modelId: 'claude-test', totalTokens: 500, requestCount: 1 },
    ].map((row) => ({ ...row, key: `${row.providerId} / ${row.modelId}`, agentRunCount: 1, turnCount: 1,
      successCount: row.requestCount, promptTokens: row.totalTokens * 0.6, completionTokens: row.totalTokens * 0.4,
      thinkingTokens: row.totalTokens * 0.1, cacheReadTokens: 100, cacheMissTokens: 50, estimatedCostMicros: null }));
    host.invoke = async (command: string, args: any) => {
      if (command !== 'get_ai_usage_analytics_cmd') return original(command, args);
      const filter = args.filter;
      const rows = records.filter((row) => (!filter.providerId || row.providerId === filter.providerId)
        && (!filter.modelId || row.modelId === filter.modelId)
        && (!filter.modelIds || filter.modelIds.includes(row.modelId)));
      const sum = (key: string) => rows.reduce((total, row) => total + (row as any)[key], 0);
      const totals = { requestCount: sum('requestCount'), agentRunCount: rows.length, totalTokens: sum('totalTokens'),
        promptTokens: sum('promptTokens'), completionTokens: sum('completionTokens'), thinkingTokens: sum('thinkingTokens'),
        cacheReadTokens: sum('cacheReadTokens'), cacheMissTokens: sum('cacheMissTokens'), cacheCreationTokens: 0,
        providerReportedPercent: 100, normalizedPercent: 0, estimatedPercent: 0, unknownPercent: 0, estimatedCostMicros: null };
      return { totals, byModel: rows, byOperation: [],
        timeSeries: [1, 10_000, 25_000, 50_000, 1_000_000, 25_000, ...Array.from({ length: 90 }, (_, i) => i + 2)].map((factor, day) => ({
          ...totals, date: new Date(Date.now() - day * 86_400_000).toISOString().slice(0, 10),
          totalTokens: totals.totalTokens * factor,
        })),
        availableFilters: { providers: ['open_ai', 'open_router', 'anthropic'], models: ['shared-model', 'openai/shared-model', 'small-model', 'claude-test'], operations: ['agent_main'] } };
    };
  });
  await page.getByRole('tab', { name: 'AI Usage', exact: true }).click();
  const tab = page.getByTestId('usage-analytics-tab');
  const breakdown = page.getByTestId('usage-model-breakdown');
  await expect(page.getByTestId('usage-contribution-heatmap')).toBeVisible();
  await expect(page.getByTestId('usage-model-group')).toHaveCount(3);
  await expect(page.getByTestId('usage-model-row')).toHaveCount(4);
  await expect(page.getByRole('option', { name: 'Weekly', exact: true })).toHaveCount(0);
  await breakdown.getByRole('button', { name: 'Model', exact: true }).click();
  const shared = page.getByTestId('usage-model-group').filter({ hasText: 'shared-model' });
  await expect(shared.getByTestId('usage-group-total')).toContainText('2,000');
  await expect(shared.getByTestId('usage-group-total')).toContainText('7');
  await selectControl(page.getByRole('combobox', { name: 'All models', exact: true }), 'shared-model');
  await expect(page.getByTestId('usage-model-group')).toHaveCount(1);
  await expect(shared.getByTestId('usage-model-row')).toHaveCount(2);
  const activity = page.getByTestId('usage-contribution-heatmap');
  await expect(activity.getByRole('gridcell', { name: /· 2,000 Tokens$/ })).toHaveCount(1);
  const busyDays = activity.getByRole('gridcell', { name: /· (20,000,000|50,000,000|100,000,000) Tokens$/ });
  await expect(busyDays).toHaveCount(4);
  expect(await busyDays.evaluateAll(cells => new Set(cells.map(cell => getComputedStyle(cell).backgroundColor)).size)).toBe(3);
  await busyDays.first().click();
  await expect(activity.getByText(/· 50,000,000 Tokens$/)).toBeVisible();
  await selectControl(page.getByRole('combobox', { name: 'Usage trend' }), 'requests');
  await expect(activity.getByRole('gridcell', { name: /· 7 Requests$/ })).toHaveCount(96);
  expect(await activity.getByRole('gridcell', { name: /· 7 Requests$/ }).evaluateAll(cells =>
    new Set(cells.map(cell => getComputedStyle(cell).backgroundColor)).size)).toBe(1);
  await selectControl(page.getByRole('combobox', { name: 'All providers', exact: true }), 'anthropic');
  await expect(breakdown.getByText('No usage records in this range.', { exact: true })).toBeVisible();
  await page.getByRole('combobox', { name: 'All models', exact: true }).click();
  await expect(page.getByRole('option')).toHaveCount(4);
  await page.keyboard.press('Escape');
  await page.getByRole('combobox', { name: 'All providers', exact: true }).click();
  await expect(page.getByRole('option')).toHaveCount(4);
  await page.keyboard.press('Escape');
  await selectControl(page.getByRole('combobox', { name: 'All providers', exact: true }), 'open_ai');
  await expect(page.getByTestId('usage-model-row')).toHaveCount(1);
  await tab.getByRole('button', { name: 'Clear filters', exact: true }).click();
  await expect(page.getByTestId('usage-model-row')).toHaveCount(4);
  await breakdown.getByLabel('Filter providers or models').fill('small');
  await expect(page.getByTestId('usage-model-row')).toHaveCount(1);
  await breakdown.getByLabel('Filter providers or models').fill('');
  await breakdown.getByRole('button', { name: 'Provider', exact: true }).click();
  await page.getByTestId('usage-model-row').first().locator('summary').click();
  await expect(page.getByTestId('usage-model-row').first().getByText('Avg/request', { exact: true })).toBeVisible();
  await breakdown.scrollIntoViewIfNeeded();
  await page.screenshot({ path: testInfo.outputPath('usage-wide.png') });
  await page.setViewportSize({ width: 480, height: 1200 });
  await page.getByTestId('usage-contribution-heatmap').scrollIntoViewIfNeeded();
  await expect(page.getByTestId('usage-contribution-heatmap').locator('[role="gridcell"][tabindex="0"]').last()).toBeInViewport();
  await expect.poll(() => breakdown.evaluate((element) => element.scrollWidth <= element.clientWidth + 1)).toBe(true);
  await breakdown.scrollIntoViewIfNeeded();
  await page.screenshot({ path: testInfo.outputPath('usage-narrow.png') });
});

test('expanded settings keep compact spacing and controls inside narrow content', async ({ page }, testInfo) => {
  test.setTimeout(90_000);
  await page.setViewportSize({ width: 480, height: 900 });
  await page.goto('/settings');
  const settings = page.getByTestId('settings-page');
  const category = settings.getByRole('combobox', { name: 'Settings', exact: true });
  for (const tabName of ['Appearance', 'Theme', 'Models & Embedding', 'AI Providers', 'Media Processing', 'Data & Privacy', 'Extensions']) {
    await category.selectOption({ label: tabName });
    await expect(settings.getByRole('tabpanel', { name: tabName, exact: true })).toBeVisible();
    const disclosures = settings.locator('section > button[aria-expanded="false"]');
    while (await disclosures.count()) await disclosures.first().click();
    if (tabName === 'Appearance') {
      for (const id of ['search-preferences', 'file-size-preferences', 'agent-behavior-preferences', 'dreaming-preferences', 'permissions-preferences']) {
        const toggle = page.getByTestId(`${id}-trigger`);
        await expect(toggle).toHaveAttribute('aria-expanded', 'false');
        await toggle.click();
      }
      const search = page.getByTestId('search-preferences-panel');
      await search.getByLabel('Default Search Limit').fill('37');
      await search.getByLabel('Min Search Similarity').fill('0');
      await page.getByTestId('agent-behavior-preferences-panel').getByRole('switch', { name: 'Dynamic Tool Visibility', exact: true }).click();
      const codeMode = page.getByRole('switch', { name: 'Code Mode (experimental)', exact: true });
      await expect(codeMode).not.toBeChecked();
      await codeMode.click();
      await page.getByTestId('appearance-runtime-settings').getByRole('button', { name: 'Save', exact: true }).click();
      await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAppConfig?: { defaultSearchLimit?: number } }).__savedAppConfig?.defaultSearchLimit)).toBe(37);
      await expect.poll(() => page.evaluate(() => (window as any).__savedAppConfig?.minSearchSimilarity)).toBe(0);
      await page.reload();
      await page.getByTestId('search-preferences-trigger').click();
      await page.getByTestId('agent-behavior-preferences-trigger').click();
      await expect(search.getByLabel('Default Search Limit')).toHaveValue('37');
      await expect(search.getByLabel('Min Search Similarity')).toHaveValue('0');
      await expect(page.getByTestId('agent-behavior-preferences-panel').getByRole('switch', { name: 'Dynamic Tool Visibility', exact: true })).toBeChecked();
      await expect(codeMode).toBeChecked();
      await selectControl(page.getByLabel('Context management', { exact: true }), 'history');
      await page.getByTestId('appearance-runtime-settings').getByRole('button', { name: 'Save', exact: true }).click();
      await expect.poll(() => page.evaluate(() => (window as any).__savedAppConfig)).toMatchObject({ defaultSearchLimit: 37, minSearchSimilarity: 0, dynamicToolVisibility: true, contextManagementMode: 'history' });
      await page.reload();
      for (const id of ['search-preferences', 'file-size-preferences', 'agent-behavior-preferences', 'dreaming-preferences', 'permissions-preferences']) await page.getByTestId(`${id}-trigger`).click();
    }
    await expect.poll(() => settings.evaluate(element => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(1);
    // All tabs share the 12px form rhythm already used by Appearance.
    const bodyStacks = settings.locator('section > div:last-child > div[class*="space-y-"], section > [role="region"] > div > div[class*="space-y-"]');
    for (const stack of await bodyStacks.all()) {
      const gap = await stack.evaluate(element => {
        const children = Array.from(element.children).filter(child => child.getBoundingClientRect().height > 0);
        return Math.max(0, ...children.slice(0, -1).map(child => Number.parseFloat(getComputedStyle(child).marginBottom) || 0));
      });
      expect.soft(gap, `${tabName} form spacing`).toBeLessThanOrEqual(12);
    }
    await page.screenshot({ path: testInfo.outputPath(`settings-${tabName.replaceAll(/[^a-z0-9]+/gi, '-').toLowerCase()}.png`) });
  }
});

test('image settings select GPT Image and Grok Image 2 with model-specific options', async ({ page }, testInfo) => {
  test.setTimeout(90_000);
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers' }).click();
  const panel = page.getByTestId('image-generation-settings-panel');
  await panel.getByRole('button', { name: 'Expand image generation settings' }).click();
  const selects = panel.locator('[data-nexa-select-trigger]:not(#image-generation-source)');
  await selectControl(selects.nth(0), 'openai');
  await panel.locator('input[type="password"]').fill('openai-image-test-key');
  await expectNexaValue(selects.nth(1), 'gpt-image-2.6-flare');
  const quality = panel.getByRole('combobox', { name: 'Quality', exact: true });
  await selectControl(quality, 'max');
  await selects.nth(1).click();
  const sunburst = page.locator('[role="option"][data-value="gpt-image-2.5-sunburst"]');
  await expect(sunburst).toBeVisible();
  for (const id of ['gpt-image-1', 'gpt-image-1-mini', 'gpt-image-1.5', 'gpt-image-1.5-2025-12-16', 'chatgpt-image-latest']) {
    await expect(page.locator(`[role="option"][data-value="${id}"]`)).toHaveCount(0);
  }
  await sunburst.click();
  await expectNexaValue(quality, 'max');
  await panel.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAppConfig?: { imageGeneration: unknown } }).__savedAppConfig?.imageGeneration)).toMatchObject({ model: 'gpt-image-2.5-sunburst', quality: 'max', apiStyle: 'openai_images' });
  await selectControl(selects.nth(1), 'gpt-image-2');
  await expectNexaValue(quality, 'auto');
  await quality.click();
  await expect(page.locator('[role="option"][data-value="max"]')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await selectControl(selects.nth(1), 'gpt-image-2.5-flare');
  await selectControl(selects.nth(2), '3840x2160');
  await panel.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAppConfig?: { imageGeneration: unknown } }).__savedAppConfig?.imageGeneration)).toMatchObject({ model: 'gpt-image-2.5-flare', size: '3840x2160' });
  await selectControl(selects.nth(0), 'xai');
  await selects.nth(2).click();
  await expect(page.locator('[role="option"][data-value="3840x2160"]')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(panel.locator('input[type="password"]')).toHaveValue('');
  await panel.locator('input[type="password"]').fill('xai-image-test-key');
  await expectNexaValue(selects.nth(1), 'grok-imagine-image-2.0');
  await selectControl(selects.nth(2), '16:9|2k');
  await selectControl(quality, 'medium');
  await panel.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAppConfig?: { imageGeneration: unknown } }).__savedAppConfig?.imageGeneration)).toMatchObject({ model: 'grok-imagine-image-2.0', apiStyle: 'xai_images', baseUrl: 'https://api.x.ai/v1', size: '16:9|2k', quality: 'medium', outputFormat: 'jpeg' });
  await panel.screenshot({ path: testInfo.outputPath('image-model-settings.png') });
});

test('structured decisions save opt-in settings and clear credentials across providers', async ({ page }, testInfo) => {
  await page.addInitScript(() => localStorage.setItem('nexa-e2e-decision-connection', '1'));
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  const panel = page.getByTestId('system-one-settings');
  await panel.locator('button[aria-expanded="false"]').click();
  await expect(panel.getByRole('checkbox')).not.toBeChecked();
  await panel.getByRole('checkbox').check();
  const save = panel.getByRole('button', { name: 'Save', exact: true });
  await expect(save).toBeDisabled();
  await panel.getByRole('combobox', { name: 'Model', exact: true }).fill('jev-latest');
  await panel.locator('input[type="password"]').fill('typesafe-fixture-key');
  await save.click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAppConfig?: { systemOne: unknown } }).__savedAppConfig?.systemOne)).toMatchObject({ enabled: true, provider: 'typesafe', model: 'jev-latest', apiKey: 'typesafe-fixture-key' });
  await selectControl(panel.locator('[data-nexa-select-trigger]:not(#image-generation-source)'), 'openrouter');
  await expect(panel.locator('input[type="password"]')).toHaveValue('');
  await expect(panel.getByTestId('shared-credential-notice')).toHaveAttribute('data-state', 'reusing');
  const decisionModel = panel.getByRole('combobox', { name: 'Model', exact: true });
  await expect(decisionModel).toHaveValue('');
  await expect(save).toBeDisabled();
  await decisionModel.fill('~perplexity/pplx-decider-flash-latest');
  const retired = panel.getByRole('status').filter({ hasText: /pplx-decider-flash-latest has been retired/ });
  await expect(retired).toBeVisible();
  await expect(save).toBeDisabled();
  await decisionModel.fill('~perplexity/pplx-decider-flash-latest:free');
  await expect(retired).toHaveCount(0);
  await expect(save).toBeEnabled();
  await save.click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAppConfig?.systemOne)).toMatchObject({ provider: 'openrouter', apiKey: '' });
  await panel.locator('input[type="password"]').fill('router-fixture-key');
  await save.click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAppConfig?: { systemOne: unknown } }).__savedAppConfig?.systemOne)).toMatchObject({ enabled: true, provider: 'openrouter', model: '~perplexity/pplx-decider-flash-latest:free', baseUrl: 'https://openrouter.ai/api/v1', apiKey: 'router-fixture-key' });
  await selectControl(panel.getByRole('combobox', { name: 'Decision provider' }), 'jina');
  await expectNexaValue(panel.getByRole('combobox', { name: 'Model', exact: true }), 'jina-decision-v1');
  await expect(panel.locator('input[type="password"]')).toHaveValue('');
  await expect(save).toBeDisabled();
  await page.setViewportSize({ width: 680, height: 820 });
  await expect.poll(() => panel.evaluate(element => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(1);
  await panel.screenshot({ path: testInfo.outputPath('system-one-settings.png') });
});

async function expectNexaValue(trigger: Locator, value: string) {
  await expect(trigger).toHaveAttribute("data-value", value);
}

async function backgroundAlpha(locator: Locator): Promise<number> {
  return locator.evaluate((element) => {
    const color = getComputedStyle(element).backgroundColor.trim();
    if (color === "transparent") return 0;
    const rgb = color.match(/^rgba?\((.+)\)$/i);
    if (rgb) {
      const parts = rgb[1].split(/[\s,\/]+/).filter(Boolean);
      return parts.length >= 4 ? Number(parts[3]) : 1;
    }
    const functionalAlpha = color.match(/\/\s*([0-9.]+)\s*\)$/);
    return functionalAlpha ? Number(functionalAlpha[1]) : 1;
  });
}

async function largeOpaqueSurfaceClasses(root: Locator): Promise<string[]> {
  return root.locator('*').evaluateAll((elements) => elements.flatMap((element) => {
    if (element.closest('[role="dialog"]')) return [];
    const surfaceClass = Array.from(element.classList).find((className) => /^bg-surface-[0-2]$/.test(className));
    if (!surfaceClass) return [];
    const bounds = element.getBoundingClientRect();
    if (bounds.width < 300 || bounds.height < 48 || bounds.width * bounds.height < 20_000) return [];
    const color = getComputedStyle(element).backgroundColor.trim();
    const rgb = color.match(/^rgba?\((.+)\)$/i);
    const functionalAlpha = color.match(/\/\s*([0-9.]+)\s*\)$/);
    const alpha = rgb
      ? (rgb[1].split(/[\s,\/]+/).filter(Boolean).length >= 4
          ? Number(rgb[1].split(/[\s,\/]+/).filter(Boolean)[3])
          : 1)
      : (functionalAlpha ? Number(functionalAlpha[1]) : (color === 'transparent' ? 0 : 1));
    if (alpha < 0.86) return [];
    return [`${element.tagName.toLowerCase()}.${surfaceClass}:${alpha.toFixed(2)}`];
  }));
}

async function expectNexaOptions(trigger: Locator, expectedNames: string[]) {
  await trigger.click();
  const options = trigger.page().getByRole("option");
  const labels = await options.allTextContents();
  for (const expectedName of expectedNames) {
    expect(labels.some(label => label.includes(expectedName))).toBe(true);
  }
  await trigger.page().keyboard.press("Escape");
}

async function expectNexaOption(
  trigger: Locator,
  value: string,
  expectation: "visible" | "absent",
  text?: string,
) {
  await trigger.click();
  const option = trigger.page().locator(`[role="option"][data-value=${JSON.stringify(value)}]`);
  if (expectation === "visible") {
    await expect(option).toBeVisible();
    if (text) await expect(option).toContainText(text);
  } else {
    await expect(option).toHaveCount(0);
  }
  await trigger.page().keyboard.press("Escape");
}

test.beforeEach(async ({ page }) => {
  await page.addInitScript((runtimeImageProviderPresets) => {
    localStorage.setItem("nexa-locale", "en");

    const nowIso = new Date().toISOString();
    const callbackMap = new Map<number, (event: unknown) => void>();
    const listeners = new Map<number, { event: string; handlerId: number }>();
    let callbackSeq = 1;
    let listenerSeq = 1;

    const anthropicConfig = {
      id: "cfg-anthropic",
      name: "Anthropic Team",
      provider: "anthropic",
      apiKey: "sk-ant-demo",
      baseUrl: "https://api.anthropic.com/v1",
      model: "claude-sonnet-4-6",
      temperature: 0.3,
      maxTokens: 4096,
      contextWindow: 200000,
      isDefault: false,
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

    const qwenConfig = {
      ...anthropicConfig,
      id: "cfg-qwen",
      name: "Qwen CN",
      provider: "qwen",
      apiKey: "sk-qwen-demo",
      baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1",
      model: "qwen3.6-plus",
      isDefault: true,
    };

    let localEmbeddingReady = true;
    const embedderConfig = {
      provider: "tfidf",
      apiKey: "",
      apiBaseUrl: "",
      apiModel: "",
      localModel: "",
      modelPath: "",
      vectorDimensions: 384,
    };

    const ocrConfig = {
      enabled: false,
      confidenceThreshold: 0.5,
      llmFallbackEnabled: false,
      detLimitSideLen: 2048,
      useCls: false,
      modelPath: "",
      languages: ["en"],
    };

    const videoConfig = {
      enabled: false,
      transcriptionMode: "inherit_speech_to_text",
      failurePolicy: "best_effort",
      whisperModel: "base",
      language: null,
      translateToEnglish: false,
      ffmpegPath: null,
      frameExtractionEnabled: false,
      frameIntervalSecs: 10,
      modelPath: "C:\\Nexa\\models\\whisper",
      sceneThreshold: 0.4,
      useGpu: true,
      preferEmbeddedSubtitles: true,
      beamSize: 5,
    };

    const appConfig = {
      defaultSearchLimit: 20,
      minSearchSimilarity: 0.2,
      maxTextFileSize: 104857600,
      maxVideoFileSize: 2147483648,
      maxAudioFileSize: 536870912,
      confirmDestructive: true,
      shellAccessMode: "restricted",
      toolApprovalMode: "ask",
      hfMirrorBaseUrl: "https://hf-mirror.com",
      ghproxyBaseUrl: "https://mirror.ghproxy.com",
      localModelRoot: "",
      imageGeneration: {
        provider: "open_ai",
        apiStyle: "openai_images",
        apiKey: "",
        baseUrl: "https://api.openai.com/v1",
        model: "gpt-image-2",
        size: "1024x1024",
        quality: null,
        outputFormat: "png",
      },
      textToSpeech: {
        provider: "open_ai",
        apiStyle: "openai_speech",
        apiKey: "",
        baseUrl: "https://api.openai.com/v1",
        model: "gpt-4o-mini-tts",
        voice: "coral",
        outputFormat: "wav",
        speed: 1,
      },
    };
    const savedAppConfig = localStorage.getItem('nexa-e2e-saved-app-config');
    if (savedAppConfig) Object.assign(appConfig, JSON.parse(savedAppConfig));

    let registryReadMode = "registry";
    let registryRevision = 3;
    let appearanceRegistry = {
      version: 2,
      initialized: false,
      revision: 0,
      activeThemeId: "dark",
      previousThemeId: null as string | null,
      plugins: [] as Array<Record<string, unknown>>,
    };
    const registryProjection = () => ({
      schemaVersion: 1,
      settingsRevisions: [{
        profileId: "settings-v2:agent:cfg-qwen",
        scope: { kind: "agent", id: "cfg-qwen" },
        revision: 3,
      }],
      connections: [{
        schemaVersion: 1,
        id: "connection:qwen",
        revision: 3,
        adapterProviderId: "qwen",
        providerId: "alibaba_model_studio",
        endpointId: "text:qwen-cloud-cn",
        baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        endpointFingerprint: "endpoint:qwen",
        credentialRef: "legacy-agent-config:cfg-qwen",
        enabled: true,
        health: "configured",
        source: { kind: "agent", id: "cfg-qwen" },
        sourceRevision: 3,
      }],
      modelDefinitions: [],
      modelTargets: [{
        id: "target:qwen",
        revision: 3,
        connectionId: "connection:qwen",
        upstreamModelId: "qwen3.6-plus",
        availability: "callable",
        source: { kind: "agent", id: "cfg-qwen" },
        sourceRevision: 3,
      }],
      capabilities: [{
        bindingId: "binding:qwen",
        bindingRevision: 3,
        capabilityId: "text_generation",
        source: { kind: "agent", id: "cfg-qwen" },
        sourceRevision: 3,
        primary: {
          target: {
            id: "target:qwen",
            revision: 3,
            connectionId: "connection:qwen",
            upstreamModelId: "qwen3.6-plus",
            availability: "callable",
            source: { kind: "agent", id: "cfg-qwen" },
            sourceRevision: 3,
          },
          connection: {
            schemaVersion: 1,
            id: "connection:qwen",
            revision: 3,
            adapterProviderId: "qwen",
            providerId: "alibaba_model_studio",
            endpointId: "text:qwen-cloud-cn",
            baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1",
            endpointFingerprint: "endpoint:qwen",
            credentialRef: "legacy-agent-config:cfg-qwen",
            enabled: true,
            health: "configured",
            source: { kind: "agent", id: "cfg-qwen" },
            sourceRevision: 3,
          },
          eligibility: { eligible: true, reasonCodes: [] },
        },
        fallbacks: [],
        fallbackMode: "disabled",
        constraints: {
          requireSameConnection: true,
          allowCrossProvider: false,
          allowCrossRegion: false,
          requiresStreaming: false,
          allowedRegions: [],
          dataClasses: [],
        },
      }],
      activations: [{
        capabilityId: "text_generation",
        scope: { kind: "agent", id: "cfg-qwen" },
        readMode: registryReadMode,
        registryRevision,
        parityStatus: "matched",
        parity: { status: "matched" },
      }],
    });

    const clone = <T>(value: T): T => JSON.parse(JSON.stringify(value)) as T;

    const invoke = async (cmd: string, _args: Record<string, unknown> = {}) => {
      switch (cmd) {
        case "plugin:event|listen": {
          const listenerId = listenerSeq++;
          listeners.set(listenerId, {
            event: String(_args.event ?? ""),
            handlerId: Number(_args.handler ?? 0),
          });
          return listenerId;
        }
        case "plugin:event|unlisten": {
          listeners.delete(Number(_args.eventId ?? 0));
          return null;
        }
        case "plugin:shell|open":
          localStorage.setItem("nexa-e2e-opened-subscription-url", String(_args.path ?? ""));
          return null;
        case "get_wizard_state_cmd":
          return { completed: true };
        case "hydrate_appearance_registry_cmd":
          if (!appearanceRegistry.initialized) {
            appearanceRegistry = {
              ...appearanceRegistry,
              initialized: true,
              revision: appearanceRegistry.revision + 1,
              activeThemeId: String(_args.activeThemeId ?? "dark"),
              plugins: clone((_args.plugins as Array<Record<string, unknown>> | undefined) ?? []),
            };
          }
          return clone(appearanceRegistry);
        case "get_appearance_registry_cmd":
          return clone(appearanceRegistry);
        case "apply_appearance_plugin_cmd": {
          if (localStorage.getItem("nexa-test-reject-appearance") === "true") {
            throw new Error("simulated appearance persistence failure");
          }
          const plugin = clone(_args.plugin as Record<string, unknown>);
          const id = String(plugin.id ?? "");
          appearanceRegistry = {
            ...appearanceRegistry,
            initialized: true,
            revision: appearanceRegistry.revision + 1,
            previousThemeId: appearanceRegistry.activeThemeId === id
              ? appearanceRegistry.previousThemeId
              : appearanceRegistry.activeThemeId,
            activeThemeId: id,
            plugins: [...appearanceRegistry.plugins.filter(item => item.id !== id), plugin],
          };
          return clone(appearanceRegistry);
        }
        case "activate_appearance_cmd": {
          const nextId = String(_args.themeId ?? "dark");
          appearanceRegistry = {
            ...appearanceRegistry,
            revision: appearanceRegistry.revision + 1,
            previousThemeId: appearanceRegistry.activeThemeId,
            activeThemeId: nextId,
          };
          return clone(appearanceRegistry);
        }
        case "rollback_appearance_cmd": {
          const previous = appearanceRegistry.previousThemeId;
          if (!previous) throw new Error("no previous appearance");
          appearanceRegistry = {
            ...appearanceRegistry,
            revision: appearanceRegistry.revision + 1,
            activeThemeId: previous,
            previousThemeId: appearanceRegistry.activeThemeId,
          };
          return clone(appearanceRegistry);
        }
        case "remove_appearance_cmd": {
          const removedId = String(_args.themeId ?? "");
          appearanceRegistry = {
            ...appearanceRegistry,
            revision: appearanceRegistry.revision + 1,
            activeThemeId: appearanceRegistry.activeThemeId === removedId ? "dark" : appearanceRegistry.activeThemeId,
            plugins: appearanceRegistry.plugins.filter(item => item.id !== removedId),
          };
          return clone(appearanceRegistry);
        }
        case "live_connections_cmd":
          return JSON.parse(sessionStorage.getItem("nexa-e2e-voice-connections") ?? "[]");
        case "save_live_voice_account_cmd": {
          const omni = _args.protocol === 'qwenRealtime';
          const models = omni
            ? ["qwen3.8-omni-flash-realtime", "qwen3.5-omni-flash-realtime"]
            : ["qwen-audio-4.0-realtime-preview", "qwen-audio-4-live"];
          const account = { id:"voice-workspace", name:"Workspace voice", model:models[0], duplexOnly:true, voiceConversation:true,
            nativeProtocols:[_args.protocol], duplexModels:{[_args.protocol]:models}, audioOnlyModels:omni ? [] : models, toolModels:models };
          sessionStorage.setItem("nexa-e2e-voice-endpoint", JSON.stringify({protocol:_args.protocol,baseUrl:_args.baseUrl}));
          sessionStorage.setItem("nexa-e2e-voice-connections", JSON.stringify([account]));
          return account;
        }
        case "live_duplex_preference_cmd":
          if (_args.legacy && !sessionStorage.getItem("nexa-e2e-voice-preference")) {
            sessionStorage.setItem("nexa-e2e-voice-preference", JSON.stringify(_args.legacy));
          }
          return JSON.parse(sessionStorage.getItem("nexa-e2e-voice-preference") ?? "null");
        case "save_live_duplex_preference_cmd":
          sessionStorage.setItem("nexa-e2e-voice-preference", JSON.stringify(_args.selection));
          return null;
        case "list_agent_configs_cmd":
          if (localStorage.getItem('nexa-e2e-decision-connection')) return [{
            ...clone(anthropicConfig), provider: 'openrouter', name: 'My router', apiKey: 'router-chat-fixture', baseUrl: 'https://openrouter.ai/api/v1',
          }];
          if (localStorage.getItem("nexa-e2e-retired-kimi")) return [{
            ...clone(anthropicConfig), provider:"moonshot", name:"Saved Kimi", model:"kimi-k2.5",
            baseUrl:"https://api.moonshot.cn/v1", modelId:"kimi-k2.5",
            modelSelectionResolution:{ kind:"replacement",modelId:"kimi-k3",requiresUserNotice:true },
          }];
          if (localStorage.getItem("nexa-e2e-stale-subscription-provider")) return [{
            ...clone(anthropicConfig), provider: localStorage.getItem("nexa-e2e-stale-subscription-provider"),
            name: "Existing plan", apiKey: "", baseUrl: null, model: "retired-native-model", reasoningEffort: "high",
          }];
          return [clone(anthropicConfig), clone(qwenConfig)];
        case "list_subscription_models_cmd": {
          if (localStorage.getItem("nexa-e2e-subscription-models-fail") === "1") throw new Error("Subscription model catalog unavailable");
          return _args.provider === "github_copilot"
            ? [{ id: "claude-sonnet-4.6", name: "Claude Sonnet 4.6", reasoningEfforts: ["low", "high"] }, { id: "gpt-5.4", name: "GPT-5.4", reasoningEfforts: [] }]
            : [{ id: "gpt-6", name: "GPT-6", reasoningEfforts: ["low", "high", "ultra"] }];
        }
        case 'get_external_agent_registry_cmd':
          return JSON.parse(localStorage.getItem('nexa-e2e-acp-directory') ?? 'null');
        case 'check_external_agent_updates_cmd':
          if (localStorage.getItem('nexa-e2e-acp-directory-offline') === '1') throw new Error('Directory is offline; cached agents remain available');
          return JSON.parse(localStorage.getItem('nexa-e2e-acp-directory') ?? 'null');
        case 'update_external_agent_cmd': {
          if (localStorage.getItem('nexa-e2e-acp-update-fails') === '1') throw new Error('Candidate ACP handshake failed; current release retained');
          const snapshot = JSON.parse(localStorage.getItem('nexa-e2e-acp-directory') ?? 'null');
          const entry = snapshot.entries.find((entry: any) => entry.preset.provider === _args.provider && entry.fingerprint === _args.fingerprint);
          if (!entry) throw new Error('Directory changed');
          entry.preset.registryVersion = entry.availableVersion;
          entry.updateAvailable = false;
          localStorage.setItem('nexa-e2e-acp-directory', JSON.stringify(snapshot));
          return snapshot;
        }
        case 'acp_wsl_targets_cmd':
          return { executable: 'C:\\Windows\\System32\\wsl.exe', distributions: ['Ubuntu', 'Work Linux'] };
        case 'get_external_agent_launch_cmd':
          if (localStorage.getItem('nexa-e2e-legacy-acp-reasoning')) return { executable: null, workingDirectory: '', configOptions: { effort: 'high' } };
          return { executable: null, workingDirectory: '' };
        case 'authenticate_external_agent_cmd': {
          localStorage.setItem('nexa-e2e-acp-authenticated', '1');
          if (_args.methodId === 'terminal') {
            const payload = { sessionId: 'login-terminal', kind: 'exit', exitCode: 0 };
            for (const [id, listener] of listeners) {
              if (listener.event === 'terminal:event') callbackMap.get(listener.handlerId)?.({ id, event: listener.event, payload });
            }
            return { terminal: { id: 'login-terminal', shell: 'Agent sign-in', cwd: 'D:\\fixture' } };
          }
          return { catalog: { models: [{ id: 'vendor/native-model', name: 'Native model', reasoningEfforts: [] }], configOptions: [], commands: [], requiresAuthentication: false } };
        }
        case 'cancel_external_agent_setup_cmd':
          localStorage.setItem('nexa-e2e-acp-cancelled', String(_args.requestId));
          return null;
        case 'inspect_external_agent_cmd': {
          if ((localStorage.getItem('nexa-e2e-acp-needs-auth') || localStorage.getItem('nexa-e2e-acp-needs-setup')) && !localStorage.getItem('nexa-e2e-acp-authenticated')) {
            const setupError = localStorage.getItem('nexa-e2e-acp-needs-setup') ? 'No provider configured; complete native setup' : undefined;
            return { models: [], configOptions: [], commands: [], requiresAuthentication: !setupError, setupError, authMethods: [
              { id: 'oauth', name: 'Personal account', kind: 'agent' },
              { id: 'terminal', name: 'Terminal sign-in', kind: 'terminal' },
            ] };
          }
          const delay = Number(localStorage.getItem('nexa-e2e-acp-probe-delay') ?? '0');
          if (delay) await new Promise(resolve => setTimeout(resolve, delay));
          const launch = _args.launch as { configOptions?: Record<string, string> };
          if (localStorage.getItem('nexa-e2e-dependent-reasoning')) {
            const second = _args.model === 'second';
            if (second && launch.configOptions?.reasoning_effort) throw new Error('Stale model reasoning was retained');
            return { models: [{ id: second ? 'second' : 'first', name: second ? 'Second' : 'First', reasoningEfforts: second ? ['low'] : ['low', 'high'] }, { id: second ? 'first' : 'second', name: second ? 'First' : 'Second', reasoningEfforts: [] }],
              configOptions: [{ id: 'reasoning_effort', name: 'Native reasoning', currentValue: launch.configOptions?.reasoning_effort ?? 'low', options: (second ? ['low'] : ['low', 'high']).map(value => ({ value, name: value })) }], commands: [] };
          }
          return { models: [{ id: 'vendor/native-model', name: 'Native model', reasoningEfforts: ['low', 'high'] }],
            configOptions: [{ id: 'effort', name: 'Native reasoning', category: 'thought_level', currentValue: launch.configOptions?.effort ?? 'low', options: [{ value: 'low', name: 'Low' }, { value: 'high', name: 'High' }] }], commands: ['context', 'compact'] };
        }
        case 'save_external_agent_profile_cmd':
          localStorage.setItem('nexa-e2e-acp-launch', JSON.stringify({ provider: (_args.config as { provider: string }).provider, launch: _args.launch }));
          (window as unknown as { __savedAgentConfig?: unknown }).__savedAgentConfig = clone(_args.config);
          return { ...(_args.config as Record<string, unknown>), id: 'external-profile' };
        case "get_codex_account_snapshot_cmd": {
          const state = localStorage.getItem("nexa-e2e-codex-account") ?? "signed-in";
          const oneShotDelayMs = Number(
            localStorage.getItem("nexa-e2e-codex-next-snapshot-delay-ms") ?? 0,
          );
          if (oneShotDelayMs > 0) {
            localStorage.removeItem("nexa-e2e-codex-next-snapshot-delay-ms");
            await new Promise((resolve) => window.setTimeout(resolve, oneShotDelayMs));
          }
          if (state === "pending") {
            const delayMs = Number(localStorage.getItem("nexa-e2e-codex-snapshot-delay-ms") ?? 0);
            if (delayMs > 0) {
              const active = Number(localStorage.getItem("nexa-e2e-codex-snapshot-active") ?? 0) + 1;
              const maximum = Math.max(
                active,
                Number(localStorage.getItem("nexa-e2e-codex-snapshot-max-active") ?? 0),
              );
              localStorage.setItem("nexa-e2e-codex-snapshot-active", String(active));
              localStorage.setItem("nexa-e2e-codex-snapshot-max-active", String(maximum));
              await new Promise((resolve) => window.setTimeout(resolve, delayMs));
              localStorage.setItem("nexa-e2e-codex-snapshot-active", String(active - 1));
            }
          }
          const base = {
            available: true,
            runtimeVersion: "codex-cli 0.153.0",
            errorCode: null,
            requiresOpenaiAuth: true,
            rateLimits: [],
            usage: null,
            pendingLogin: null,
            lastLogin: null,
          };
          if (state === "signed-in") {
            return {
              ...base,
              account: { accountType: "chatgpt", email: "reader@example.com", planType: "pro" },
              rateLimits: [{
                id: "codex",
                name: "Codex",
                planType: "pro",
                primary: { usedPercent: 18, windowDurationMins: 300, resetsAt: 1788426673 },
                secondary: null,
              }],
              usage: { lifetimeTokens: 1234567, currentStreakDays: 4 },
            };
          }
          if (state === "pending") {
            return {
              ...base,
              account: null,
              pendingLogin: {
                loginId: "login-device",
                kind: "deviceCode",
                authUrl: null,
                verificationUrl: "https://auth.openai.com/codex/device",
                userCode: "ABCD-EFGH",
              },
            };
          }
          return { ...base, account: null };
        }
        case "start_codex_account_login_cmd": {
          const kind = String(_args.kind ?? "browser");
          localStorage.setItem("nexa-e2e-codex-account", "pending");
          return kind === "deviceCode"
            ? {
                loginId: "login-device",
                kind: "deviceCode",
                authUrl: null,
                verificationUrl: "https://auth.openai.com/codex/device",
                userCode: "ABCD-EFGH",
              }
            : {
                loginId: "login-browser",
                kind: "browser",
                authUrl: "https://auth.openai.com/oauth/authorize",
                verificationUrl: null,
                userCode: null,
              };
        }
        case "cancel_codex_account_login_cmd":
          localStorage.setItem("nexa-e2e-codex-account", "signed-out");
          return null;
        case "logout_codex_account_cmd":
          localStorage.setItem("nexa-e2e-codex-account", "signed-out");
          return {
            available: true,
            runtimeVersion: "codex-cli 0.153.0",
            errorCode: null,
            requiresOpenaiAuth: true,
            account: null,
            rateLimits: [],
            usage: null,
            pendingLogin: null,
            lastLogin: null,
          };
        case "get_copilot_account_snapshot_cmd": {
          const state = localStorage.getItem("nexa-e2e-copilot-account") ?? "verified";
          const base = {
            available: true,
            runtimeVersion: "1.0.79",
            errorCode: null,
            authenticated: false,
            entitlementVerified: false,
            authType: null,
            login: null,
            host: "https://github.com",
            models: [],
            quotas: [],
            loginPending: false,
            loginError: null,
          };
          if (state === "pending") return { ...base, loginPending: true };
          if (state === "signed-out") return base;
          const catalogAvailable = state !== "quota-only" && localStorage.getItem("nexa-e2e-subscription-models-fail") !== "1";
          return {
            ...base,
            authenticated: true,
            entitlementVerified: catalogAvailable,
            authType: "user",
            login: "octocat",
            models: catalogAvailable ? [
              { id: "claude-sonnet-4.6", name: "Claude Sonnet 4.6", reasoningEfforts: [] },
              { id: "gpt-5.4", name: "GPT-5.4", reasoningEfforts: ["low", "medium", "high"] },
            ] : [],
            quotas: [{
              id: "premium_interactions",
              remainingPercent: 64,
              resetDate: "2026-10-01T00:00:00Z",
              unlimited: false,
            }],
          };
        }
        case "start_copilot_account_login_cmd":
          localStorage.setItem("nexa-e2e-copilot-account", "pending");
          return null;
        case "cancel_copilot_account_login_cmd":
          localStorage.setItem("nexa-e2e-copilot-account", "signed-out");
          return null;
        case "list_agent_task_run_summaries_cmd":
          return { items: [], nextCursor: null };
        case "list_conversations_cmd":
          return [];
        case "list_sources":
        case "list_workflow_templates_cmd":
        case "list_workflow_automations_cmd":
        case "list_workflow_automation_approvals_cmd":
        case "list_due_workflow_automations_cmd":
        case "list_projects_cmd":
        case "get_conversation_sources_cmd":
        case "list_checkpoints_cmd":
        case "list_user_memories_cmd":
        case "list_agent_procedural_memories_cmd":
        case "list_personas_cmd":
        case "list_skills_cmd":
        case "get_web_search_status_cmd":
          return [];
        case "list_mcp_servers_cmd": {
          if (localStorage.getItem("e2e-mcp-reload-race") !== "1") return [];
          const reloaded = localStorage.getItem("e2e-mcp-config-reloaded") === "1";
          if (reloaded) {
            await new Promise(resolve => setTimeout(resolve, 250));
          }
          return [{
            id: "user-json:docs",
            name: "Docs",
            transport: "streamable_http",
            command: null,
            args: null,
            url: "https://example.com/mcp",
            envJson: null,
            headersJson: null,
            enabled: !reloaded,
            createdAt: nowIso,
            updatedAt: nowIso,
            builtinId: null,
          }];
        }
        case "list_mcp_tools_cmd": {
          const calls = Number(localStorage.getItem("e2e-mcp-list-tools-calls") ?? "0");
          localStorage.setItem("e2e-mcp-list-tools-calls", String(calls + 1));
          return [];
        }
        case "get_user_extension_layout_cmd":
          return {
            version: 1,
            root: "C:\\Users\\Test\\.nexa",
            capabilitiesDir: "C:\\Users\\Test\\.nexa\\capabilities",
            skillsDir: "C:\\Users\\Test\\.nexa\\skills",
            themesDir: "C:\\Users\\Test\\.nexa\\themes",
            workflowsDir: "C:\\Users\\Test\\.nexa\\workflows",
            connectorsDir: "C:\\Users\\Test\\.nexa\\connectors",
            mcpConfigPath: "C:\\Users\\Test\\.nexa\\connectors\\mcp.json",
            legacyAppDataDir: "C:\\Users\\Test\\AppData\\Roaming\\com.nexa.desktop",
          };
        case "reload_user_skill_files_cmd":
          localStorage.setItem("e2e-user-skill-files-reloaded", "1");
          return { updated: 1, unchanged: 0, unregistered: 0, rejected: [] };
        case "prepare_mcp_config_file_cmd":
          return "C:\\Users\\Test\\.nexa\\connectors\\mcp.json";
        case "reload_mcp_config_file_cmd":
          localStorage.setItem("e2e-mcp-config-reloaded", "1");
          return {
            path: "C:\\Users\\Test\\.nexa\\connectors\\mcp.json",
            imported: 0,
            removed: 0,
            disabledAfterChange: 0,
          };
        case "open_file_in_default_app":
          localStorage.setItem("e2e-opened-mcp-config", String(_args.path ?? ""));
          return null;
        case "get_recent_queries": {
          const recentQueries = JSON.parse(localStorage.getItem("nexa-e2e-recent-queries") ?? "[]") as unknown;
          return clone(Array.isArray(recentQueries) ? recentQueries : []);
        }
        case "list_skill_change_proposals_cmd": {
          const proposals = JSON.parse(localStorage.getItem("nexa-e2e-skill-change-proposals") ?? "[]") as unknown;
          return clone(Array.isArray(proposals) ? proposals : []);
        }
        case "set_conversation_sources_cmd":
        case "update_conversation_system_prompt_cmd":
        case "compact_conversation_cmd":
        case "agent_stop_cmd":
        case "get_learning_governance_snapshot_cmd":
          return null;
        case "get_index_stats":
          return { totalDocuments: 0, totalChunks: 0, ftsRows: 0 };
        case "get_privacy_config":
          return { enabled: false, excludePatterns: [], redactPatterns: [] };
        case "get_embedder_config_cmd":
          return clone(embedderConfig);
        case "check_local_model_cmd":
          return localEmbeddingReady;
        case "delete_local_model_cmd":
          Object.assign(window, { __embeddingDeleteArgs: clone(_args) });
          if (localStorage.getItem('fail-embedding-delete') === '1') throw new Error('Model is in use');
          if (localStorage.getItem('hold-embedding-delete') === '1') {
            await new Promise<void>(resolve => { Object.assign(window, { finishEmbeddingDelete: resolve }); });
          }
          localEmbeddingReady = false;
          return null;
        case "get_app_config_cmd":
          if (localStorage.getItem('fail-app-config-read') === '1') throw new Error('Config read unavailable');
          return clone(appConfig);
        case "get_capability_registry_projection_cmd":
          return clone(registryProjection());
        case "set_capability_registry_read_mode_cmd":
          registryReadMode = String(_args.mode);
          registryRevision += 1;
          (window as unknown as { __registryModeArgs?: unknown }).__registryModeArgs = clone(_args);
          return clone(registryProjection().activations[0]);
        case "save_agent_config_cmd":
          (window as unknown as { __savedAgentConfig?: unknown }).__savedAgentConfig = clone(
            _args.config,
          );
          return null;
        case "save_app_config_cmd":
          (window as unknown as { __savedAppConfig?: unknown }).__savedAppConfig = clone(
            _args.config,
          );
          Object.assign(appConfig, clone(_args.config));
          localStorage.setItem('nexa-e2e-saved-app-config', JSON.stringify(appConfig));
          return null;
        case "list_capability_packages_cmd":
          return [
            {
              id: "image-generation",
              name: "Image Generation",
              capability: "Image creation",
              description: "Routes image requests through provider-specific adapters.",
              builtIn: true,
              tools: ["generate_image"],
              settingsSurfaces: ["image-generation"],
              workflows: ["generate-image"],
              settingsSchema: null,
              providerCatalogs: [
                {
                  id: "imageProviders",
                  label: "Image providers",
                  itemKind: "imageProviderPreset",
                  items: runtimeImageProviderPresets,
                },
              ],
              runtimeChecks: [],
            },
          ];
        case "get_ocr_config_cmd":
          return clone(ocrConfig);
        case "check_ocr_models_cmd":
          return true;
        case "get_video_config_cmd":
          return clone(videoConfig);
        case "check_whisper_model_cmd":
          return false;
        case "get_managed_model_paths_cmd":
        case "consolidate_model_storage_cmd": {
          const customRoot = typeof _args.root === "string" && _args.root.trim() ? _args.root.trim() : null;
          const root = customRoot || "C:\\Users\\Test\\.nexa\\models";
          const paths = { root, embedding: `${root}\\paraphrase-multilingual-MiniLM-L12-v2`, ocr: `${root}\\paddleocr`, whisper: `${root}\\whisper` };
          if (cmd === "consolidate_model_storage_cmd") {
            if (localStorage.getItem('hold-model-consolidation') === '1') {
              await new Promise<void>(resolve => { Object.assign(window, { finishModelConsolidation: resolve }); });
            }
            Object.assign(appConfig, { localModelRoot: root });
            Object.assign(embedderConfig, { modelPath: paths.embedding });
            Object.assign(ocrConfig, { modelPath: paths.ocr });
            Object.assign(videoConfig, { modelPath: paths.whisper });
            Object.assign(window, { __savedAppConfig: clone(appConfig), __savedOcrConfig: clone(ocrConfig), __savedVideoConfig: clone(videoConfig), __consolidationCalled: true });
            return { paths, copiedFiles: 3, copiedBytes: 1000, retainedSources: [] };
          }
          return paths;
        }
        case "save_embedder_config_cmd":
          (window as unknown as { __savedEmbedConfig?: unknown }).__savedEmbedConfig = clone(_args.config);
          return null;
        case "save_ocr_config_cmd":
          (window as unknown as { __savedOcrConfig?: unknown }).__savedOcrConfig = clone(_args.config);
          return null;
        case "save_video_config_cmd":
          Object.assign(videoConfig, clone(_args.config));
          (window as unknown as { __savedVideoConfig?: unknown }).__savedVideoConfig = clone(videoConfig);
          return null;
        case "delete_ocr_models_cmd":
          (window as unknown as { __ocrDeleted?: boolean }).__ocrDeleted = true;
          return null;
        case "test_agent_connection_cmd":
        case "refresh_provider_model_catalog_cmd": {
          const config = _args.config as {
            provider?: string;
            baseUrl?: string | null;
            providerEndpointId?: string | null;
          };
          if (cmd === "test_agent_connection_cmd") {
            (
              window as unknown as { __lastTestAgentConfig?: unknown }
            ).__lastTestAgentConfig = clone(config);
          }
          return {
            provider: config.provider ?? "alibaba_model_studio",
            baseUrl: config.baseUrl ?? null,
            refreshedAt: "2026-07-31T08:00:00Z",
            liveDiscoverySucceeded: true,
            models: [
              {
                id: "qwen3.7-max",
                name: "Qwen3.7 Max",
                tagKey: "providers.tagLatest",
                recommended: true,
                capabilities: { vision: false },
                source: "official",
                status: "active",
                regions: ["cn-beijing"],
                lastVerifiedAt: "2026-07-31T08:00:00Z",
                modalities: ["text"],
                supportsTools: true,
                supportsStructuredOutput: null,
                reasoningEfforts: [],
              },
              {
                id: "account-only-model",
                name: "account-only-model",
                recommended: false,
                capabilities: null,
                source: "discovered",
                status: "active",
                regions: ["cn-beijing"],
                lastVerifiedAt: "2026-07-31T08:00:00Z",
                modalities: ["text"],
                supportsTools: false,
                supportsStructuredOutput: false,
                reasoningEfforts: [],
              },
            ],
          };
        }
        case "refresh_tts_voice_catalog_cmd": {
          const config = _args.config as {
            provider?: string;
            apiStyle?: string;
            baseUrl?: string | null;
            model?: string;
          };
          return {
            provider: config.provider ?? "qwen",
            apiStyle: config.apiStyle ?? "dashscope_speech",
            baseUrl: config.baseUrl ?? null,
            model: config.model ?? "qwen-audio-3.0-tts-flash",
            refreshedAt: "2026-07-31T09:00:00Z",
            liveDiscoverySucceeded: true,
            voices: [
              {
                id: "account-designed-voice",
                name: "Account Designed Voice",
                recommended: false,
                source: "discovered",
                modelIds: [],
                languages: ["zh-CN", "en-US"],
                gender: null,
                description: "Private account voice",
                previewUrl: null,
              },
            ],
          };
        }
        case "discover_openrouter_image_models_cmd":
          return [
            { id: 'google/gemini-nano-banana-2.1', name: 'Nano Banana 2.1', inputModalities: ['text'], outputModalities: ['image'], outputFormats: ['png'], recommended: true, productReadiness: 'product_ready' },
            { id: 'test-publisher/new-image', name: 'New discovered image', outputFormats: ['jpeg'], source: 'discovered', qualityOptions: ['high'], sizeOptions: [{ value: '2K', label: '2K' }], inputModalities: ['text'], outputModalities: ['image'] },
          ];
        case "synthesize_speech_preview_cmd": {
          Object.assign(window, { __previewUsedSharedKey: (_args.config as { apiKey?: string })?.apiKey === qwenConfig.apiKey });
          const preview = {
            assetId: "speech-preview",
            path: "C:\\Nexa\\cache\\speech-preview.wav",
            mediaType: "audio/wav",
            bytes: 128,
          };
          if (_args.text === "Delay this preview.") {
            return await new Promise((resolve) => {
              (
                window as unknown as { __resolveDelayedSpeechPreview?: () => void }
              ).__resolveDelayedSpeechPreview = () => resolve(preview);
            });
          }
          return preview;
        }
        case "generate_theme_resource_plugin_cmd":
          return {
            manifestVersion: 2,
            kind: "theme-resource",
            id: "theme-generated-ocean",
            name: "Generated Ocean",
            description: String(_args.description ?? "").slice(0, 500),
            theme: {
              baseTheme: "dark",
              mode: "dark",
              colors: {
                surface0: "#08131f",
                surface1: "#102235",
                textPrimary: "#f2f8ff",
                textSecondary: "#a8bed1",
                thinkingText: "#7dd3fc",
                replyText: "#fef3c7",
                accent: "#38bdf8",
              },
              effects: { surfaceOpacity: 0.9, glassBlur: 14 },
              typography: {},
              motion: { cursorStyle: "fluid" },
              brand: { logoVariant: "auto" },
              content: { tagline: "Quiet focus", statusText: "Ready to explore" },
              components: {},
              background: {
                kind: "gradient",
                value: "linear-gradient(145deg, #08131f, #164e63)",
                fit: "cover",
                position: "center",
              },
            },
          };
        case "generate_theme_background_cmd":
        case "resolve_theme_background_cmd":
          return {
            assetId: "a".repeat(64),
            path: "C:\\Nexa\\themes\\generated-ocean.png",
            mediaType: "image/png",
            bytes: 2048,
          };
        case "garbage_collect_theme_assets_cmd":
          return { removedFiles: 0, removedBytes: 0 };
        default:
          return null;
      }
    };

    (
      window as unknown as { __TAURI_INTERNALS__: unknown }
    ).__TAURI_INTERNALS__ = {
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

    (
      window as unknown as { __TAURI_EVENT_PLUGIN_INTERNALS__: unknown }
    ).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener: (_event: string, eventId: number) => {
        listeners.delete(eventId);
      },
    };
  }, imageProviderPresets);
});

test('settings persists the selected context management mode and keeps summary as the default', async ({ page }) => {
  await page.addInitScript(() => {
    if (!sessionStorage.getItem('app-config-failure-seeded')) {
      sessionStorage.setItem('app-config-failure-seeded', '1');
      localStorage.setItem('fail-app-config-read', '1');
    }
  });
  await page.goto('/settings');
  await expect(page.getByTestId('app-config-load-error')).toBeVisible();
  await expect(page.getByTestId('context-management-settings')).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__savedAppConfig)).toBeUndefined();
  await page.evaluate(() => localStorage.removeItem('fail-app-config-read'));
  await page.getByTestId('app-config-load-error').getByRole('button', { name: 'Retry', exact: true }).click();
  await page.getByRole('tab', { name:'Appearance', exact:true }).click();
  const mode = page.getByLabel('Context management', { exact:true });
  await expect(mode).toBeVisible();
  await expect(mode).toHaveAttribute('data-value', 'summary');
  await selectControl(mode, 'history');
  await expect(page.getByTestId('context-management-settings')).toContainText('no summary-model call');
  const panel = page.getByTestId('context-management-settings');
  await panel.getByRole('button', { name:'Save', exact:true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAppConfig?.contextManagementMode)).toBe('history');
  await page.reload();
  await expect(mode).toHaveAttribute('data-value', 'history');
  await expect(panel).toContainText('no summary-model call');
  await selectControl(mode, 'summary');
  await panel.getByRole('button', { name:'Save', exact:true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAppConfig?.contextManagementMode)).toBe('summary');
  await page.reload();
  await expect(mode).toHaveAttribute('data-value', 'summary');
});

test('retired Kimi stays editable and a stale cache cannot restore it to model choices', async ({ page }, testInfo) => {
  const models = ['kimi-k2.5','kimi-k3','kimi-k2.7-code-highspeed'].map(id => ({
    id, name:id === 'kimi-k2.5' ? 'Kimi K2.5' : id === 'kimi-k3' ? 'Kimi K3' : 'Kimi K2.7 Code Highspeed',
    recommended:id === 'kimi-k3', source:'official' as const,status:'active' as const,regions:['cn'],
    access:'public' as const,productReadiness:'product_ready' as const,availableToCredential:true,
    lastVerifiedAt:'2026-08-01',modalities:['text' as const],supportsTools:true,supportsStructuredOutput:true,reasoningEfforts:[],
  }));
  const snapshot = bindProviderModelCatalogCredential({
    provider:'moonshot',baseUrl:'https://api.moonshot.cn/v1',refreshedAt:new Date().toISOString(),liveDiscoverySucceeded:true,models,
    descriptors:attachModelDescriptors(models,{ surface:'text',providerId:'moonshot',endpointId:'text:moonshot',apiStyle:'openai_chat' }).map(model => model.descriptor),
  },'sk-ant-demo');
  const key = providerModelCatalogCacheKey(snapshot.provider,snapshot.baseUrl,'sk-ant-demo');
  await page.addInitScript(({ key,snapshot }) => {
    localStorage.setItem('nexa-e2e-retired-kimi','1');
    localStorage.setItem(key,JSON.stringify({ version:3,snapshot }));
  },{key,snapshot});
  await page.goto('/settings');
  await page.getByRole('tab',{name:'AI Providers',exact:true}).click();
  await page.getByTitle('Edit').first().click();
  const form = page.locator('form');
  await expect(form.locator('input[value="kimi-k2.5"]')).toBeVisible();
  await expect(page.getByTestId('model-selection-resolution-notice')).toContainText('has been retired');
  await form.locator('input[value="Saved Kimi"]').fill('Renamed Kimi');
  await form.getByRole('button',{name:'Save',exact:true}).click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAgentConfig)).toMatchObject({name:'Renamed Kimi',model:'kimi-k2.5'});
  await page.getByTitle('Edit').first().click();
  await form.getByRole('button',{name:'Choose from preset models',exact:true}).click();
  const field = page.getByTestId('default-model-field');
  await expect(field).not.toContainText('Kimi K2.5');
  await expect(page.getByTestId('model-selection-resolution-notice')).toHaveCount(0);
  await page.getByTestId('default-model-picker').click();
  await expect(page.getByRole('option').filter({hasText:'Kimi K2.5'})).toHaveCount(0);
  await page.getByRole('option').filter({hasText:'Kimi K2.7 Code Highspeed'}).click();
  await expect(field).toContainText('Kimi K2.7 Code Highspeed');
  await form.screenshot({path:testInfo.outputPath('kimi-model-settings.png')});
});

test("settings provider form shows updated preset models for add and edit flows", async ({ page }) => {
  const presets = JSON.parse(
    readFileSync(new URL("../../../shared/provider-presets.json", import.meta.url), "utf8"),
  ) as Array<{ id: string; provider: string; models: Array<{ id: string; status?: string }> }>;
  const picker = page.getByTestId("default-model-picker");
  const provider = page.locator("label").filter({ hasText: "Provider Type" })
    .locator("xpath=..").locator("[data-nexa-select-trigger]:not(#image-generation-source)");
  const checkModels = async (id: string, switchProvider = false) => {
    const preset = presets.find(item => item.id === id)!;
    if (switchProvider) await selectControl(provider, preset.provider);
    const expected = preset.models.filter(model => model.status !== "removed").map(model => model.id).sort();
    await picker.click();
    const options = page.getByRole("option");
    await expect(options).toHaveCount(expected.length);
    const actual = await options.evaluateAll(nodes => nodes.map(node => node.getAttribute("data-value")).sort());
    expect(actual, id).toEqual(expected);
    await page.keyboard.press("Escape");
    await expect(options).toHaveCount(0);
  };

  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("button", { name: /Anthropic/i }).click();
  await checkModels("anthropic");
  for (const id of ["google", "alibaba-model-studio", "zhipu", "deepseek", "moonshot"]) {
    await checkModels(id, true);
  }
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.getByTitle("Edit").first().click();
  await checkModels("anthropic");
});

test("settings exposes the secret-free registry and durable runtime rollback", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();

  const registryDisclosure = page.getByTestId("capability-registry-disclosure-trigger");
  await expect(registryDisclosure).toBeVisible();
  await expect(registryDisclosure).toHaveAttribute("aria-expanded", "false");
  await expect(registryDisclosure).toHaveAttribute("aria-controls", /.+-panel$/);
  await expect(registryDisclosure).toContainText("1 connections · 1 models · 1 routes");
  await expect(page.getByTestId("capability-registry-panel")).toHaveCount(0);

  await registryDisclosure.click();
  await expect(registryDisclosure).toHaveAttribute("aria-expanded", "true");
  const registry = page.getByTestId("capability-registry-panel");
  await expect(registry).toBeVisible();
  await expect(registry.getByTestId("registry-connections")).toContainText("Alibaba Model Studio");
  await expect(registry.getByTestId("registry-connections")).toContainText("Configured");
  await expect(registry.getByTestId("registry-models")).toContainText("qwen3.6-plus");
  await expect(registry.getByTestId("registry-capabilities")).toContainText("Text Generation");
  await expect(registry.getByTestId("registry-capabilities")).toContainText("Registry");
  await expect(page.getByText("sk-qwen-demo")).toHaveCount(0);

  await registry.getByRole("button", { name: "Use legacy" }).click();
  await expect(registry.getByTestId("registry-capabilities")).toContainText("Legacy");
  const args = await page.evaluate(() => (
    window as unknown as { __registryModeArgs?: unknown }
  ).__registryModeArgs);
  expect(args).toMatchObject({
    capabilityId: "text_generation",
    mode: "legacy",
    expectedRevision: 3,
    scope: { kind: "agent", id: "cfg-qwen" },
  });
});

test("provider catalog prioritizes configured entries and reflows at 320px", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();

  const providerCards = page.locator("[data-provider-preset-id]");
  await expect(providerCards.nth(0)).toHaveAttribute("data-provider-preset-id", "anthropic");
  await expect(providerCards.nth(1)).toHaveAttribute("data-provider-preset-id", "alibaba-model-studio");
  await expect(providerCards.nth(0)).toContainText("Configured");
  await expect(providerCards.nth(1)).toContainText("Configured");
  await expect(providerCards.last()).toHaveAttribute("data-provider-preset-id", "custom");

  const search = page.getByRole("searchbox", { name: "Search providers" });
  await search.fill("qwen3.6-plus");
  expect(await providerCards.count()).toBeGreaterThan(0);
  await expect(page.locator('[data-provider-preset-id="alibaba-model-studio"]')).toBeVisible();
  await expect(page.locator('[data-provider-preset-id="custom"]')).toHaveCount(0);

  await search.fill("no-provider-can-match-this");
  await expect(providerCards).toHaveCount(0);
  await expect(page.getByText("No providers match this search.")).toBeVisible();
  await search.press("Escape");
  await expect(providerCards).not.toHaveCount(0);

  await page.setViewportSize({ width: 320, height: 760 });
  const providerGrid = providerCards.first().locator("xpath=..");
  const gridSize = await providerGrid.evaluate((element) => ({
    clientWidth: element.clientWidth,
    scrollWidth: element.scrollWidth,
  }));
  expect(gridSize.scrollWidth).toBeLessThanOrEqual(gridSize.clientWidth);
});

test("editing a provider preserves automatic subagent budgets", async ({ page }) => {
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers' }).click();
  await page.getByTitle('Edit').first().click();
  const form = page.locator('form').filter({ has: page.getByRole('button', { name: 'Save', exact: true }) });
  await form.locator('input').first().fill('Renamed provider');
  await form.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAgentConfig)).toMatchObject({
    subagentMaxCallsPerTurn: null,
    subagentTokenBudget: null,
    delegationLimitsV2: {
      maxCallsPerTurn: null,
      totalActualTokensSoftLimit: null,
      runDeadlineMs: null,
    },
  });
});

test("subagent tool inheritance remains distinct from an explicit empty allowlist", async ({ page }) => {
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers' }).click();
  await page.getByTitle('Edit').first().click();
  const form = page.locator('form').filter({ has: page.getByRole('button', { name: 'Save', exact: true }) });
  const inherit = form.getByRole('checkbox', { name: 'Inherit tools authorized for the parent' });
  await form.getByRole('button', { name: /^Advanced Settings/ }).click();
  if (!await inherit.isVisible()) await form.getByRole('button', { name: /^Subagents/ }).click();
  await inherit.check();
  await form.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAgentConfig?.subagentAllowedTools)).toBeNull();

  await page.getByTitle('Edit').first().click();
  const edited = page.locator('form').filter({ has: page.getByRole('button', { name: 'Save', exact: true }) });
  await edited.getByRole('button', { name: /^Advanced Settings/ }).click();
  if (!await edited.getByRole('checkbox', { name: 'Inherit tools authorized for the parent' }).isVisible()) {
    await edited.getByRole('button', { name: /^Subagents/ }).click();
  }
  await edited.getByRole('button', { name: 'Disable all', exact: true }).first().click();
  await expect(edited.getByRole('checkbox', { name: 'Inherit tools authorized for the parent' })).not.toBeChecked();
  await edited.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAgentConfig?.subagentAllowedTools)).toEqual([]);
});

test("legacy provider output caps are retired without manual cleanup", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByTitle("Edit").first().click();

  await expect(page.getByText('Per-request output limit', { exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: /^Advanced Settings/ }).click();
  await page.getByRole('button', { name: /^Execution limits/ }).click();
  const toolRoundsInput = page.getByRole("spinbutton", { name: "Max Verified Tool Rounds" });
  await toolRoundsInput.fill("0");

  const form = toolRoundsInput.locator("xpath=ancestor::form");
  await expect(form.getByRole('button', { name: /^Provider streaming/ })).toHaveAttribute('aria-expanded', 'false');
  await expect(form.getByRole('button', { name: /^Summarization \(Cost Saving\)/ })).toHaveAttribute('aria-expanded', 'false');
  await expect(form.getByRole('button', { name: /^Subagents/ })).toHaveAttribute('aria-expanded', 'false');
  const invalidInputs = await form.locator("input:invalid").evaluateAll((inputs) =>
    inputs.map((input) => {
      const element = input as HTMLInputElement;
      return {
        name: element.getAttribute("name"),
        value: element.value,
        min: element.min,
        max: element.max,
        validationMessage: element.validationMessage,
      };
    }),
  );
  expect(invalidInputs).toEqual([]);
  await form.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(() => page.evaluate(() => (
    window as unknown as {
      __savedAgentConfig?: { maxTokens?: number | null; maxIterations?: number | null };
    }
  ).__savedAgentConfig)).toEqual(expect.objectContaining({
    maxTokens: null,
    maxIterations: 0,
  }));
});

test("native OpenAI keeps Sol as default and saves Astra 6.3 in a narrow settings column", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("button", { name: /^OpenAI/ }).click();

  await page.setViewportSize({ width: 320, height: 760 });
  const picker = page.getByTestId("default-model-picker");
  await expect(picker).toBeVisible();
  await expectNexaValue(picker, "gpt-6.2-sol");
  expect(await picker.evaluate((element) => ({
    clientWidth: element.clientWidth,
    scrollWidth: element.scrollWidth,
    overflow: getComputedStyle(element).overflow,
  }))).toEqual(expect.objectContaining({ overflow: "hidden" }));
  expect(await picker.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);

  await picker.click();
  const options = page.locator('[cmdk-item][role="option"]');
  await expect(options.nth(0)).toHaveAttribute("data-value", "gpt-6.2-sol");
  await expect(options.nth(1)).toHaveAttribute("data-value", "gpt-6.3-astra");
  const search = page.getByPlaceholder("Search models by name, provider, or ID");
  await search.fill("gpt-6.3-astra");
  const option = page.locator('[role="option"][data-value="gpt-6.3-astra"]');
  await expect(option).toBeVisible();
  await expect(option).toContainText("gpt-6.3-astra");
  await expect(option).toContainText("text+image+audio→text");
  await search.fill("GPT63astra");
  await option.click();
  const form = picker.locator("xpath=ancestor::form");
  await form.locator('input[placeholder="sk-..."]').fill("native-openai-fixture");
  await form.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAgentConfig?: unknown }).__savedAgentConfig)).toMatchObject({
    provider: "open_ai", baseUrl: "https://api.openai.com/v1", model: "gpt-6.3-astra",
  });
});

test('setup offers matching features after saving and can continue without linking any', async ({ page }) => {
  await page.goto('/wizard');
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = async (command: string, args: any) => {
      if (command === 'save_agent_config_cmd') {
        ((window as any).__wizardSaveIds ??= []).push(args.config.id);
        return { ...args.config, id: 'wizard-account' };
      }
      if (command === 'link_provider_capabilities_cmd') (window as any).__unexpectedWizardLink = true;
      return original(command, args);
    };
  });
  await page.getByRole('button', { name: 'Get started' }).click();
  await page.getByRole('button', { name: 'Continue', exact: true }).click();
  await page.getByRole('button', { name: 'OpenAI', exact: true }).click();
  await page.locator('[data-nexa-select-trigger]').click();
  await page.getByRole('option').filter({ hasNotText: 'Removed' }).first().click();
  await page.getByPlaceholder('API key').fill('wizard-key-fixture');
  await page.getByRole('button', { name: 'Test connection' }).click();
  const dialog = page.getByRole('dialog', { name: /Link features/ });
  await expect(dialog.getByRole('checkbox', { name: /Text to Speech/ }).first()).toBeVisible();
  await dialog.getByRole('button', { name: 'Done' }).click();
  await page.getByRole('button', { name: 'Connection successful' }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__wizardSaveIds)).toEqual([null, 'wizard-account']);
  await expect(dialog).toHaveCount(0);
  await page.getByRole('button', { name: 'Continue', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Add your first knowledge folder' })).toBeVisible();
  expect(await page.evaluate(() => (window as any).__unexpectedWizardLink)).toBeUndefined();
});

test('a newly saved API key links only the selected features by account ID', async ({ page }) => {
  await page.goto('/settings');
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = async (command: string, args: any) => {
      if (command === 'save_agent_config_cmd') return { ...args.config, id: 'new-router-account' };
      if (command === 'link_provider_capabilities_cmd') { (window as any).__linkPatch = args; return; }
      return original(command, args);
    };
  });
  await page.getByRole('tab', { name: 'AI Providers' }).click();
  await page.getByRole('button', { name: 'Add Provider' }).click();
  await page.getByRole('button', { name: /^OpenRouter/ }).click();
  await page.getByPlaceholder('sk-...').fill('sk-local-fixture');
  await page.getByRole('button', { name: 'Refresh models' }).click();
  const model = page.getByTestId('default-model-field').locator('[data-nexa-select-trigger]');
  await selectControl(model, 'account-only-model');
  await page.locator('form').getByRole('button', { name: 'Save', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: /Link features/ });
  await expect(dialog.getByRole('checkbox', { name: /Video generation/ })).toBeChecked();
  await expect(dialog.getByRole('button', { name: 'Link selected' })).toBeDisabled();
  await dialog.getByRole('button', { name: 'Select All' }).click();
  await dialog.getByRole('button', { name: 'Clear All' }).click();
  await dialog.getByRole('checkbox', { name: /Knowledge embeddings/ }).check();
  await dialog.getByRole('button', { name: 'Link selected' }).click();
  await expect(dialog).toHaveCount(0);
  const args = await page.evaluate(() => (window as any).__linkPatch);
  expect(Object.keys(args.patch)).toEqual(['embedding']);
  expect(args.patch.embedding).toMatchObject({ connectionId: 'new-router-account', apiKey: '', provider: 'api' });
  expect(JSON.stringify(args)).not.toContain('sk-local-fixture');
});

test("provider refresh keeps account-discovered models selectable and cached", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("button", { name: /^OpenRouter/ }).click();

  await page.locator('input[placeholder="sk-..."]').fill("sk-account");
  await page.getByRole("button", { name: "Refresh models" }).click();

  await expect(page.getByTestId("provider-model-catalog-status")).toContainText("Live account catalog");
  const modelField = page
    .getByTestId("default-model-field");
  const modelSelect = modelField.locator("[data-nexa-select-trigger]:not(#image-generation-source)");
  await expectNexaOption(modelSelect, "account-only-model", "visible", "Discovered");
  await selectControl(modelSelect, "account-only-model");
  await expectNexaValue(modelSelect, "account-only-model");
  await modelSelect.click();
  await page.locator('[cmdk-input]').fill('Gemini 4');
  for (const variant of ['argon', 'carbon', 'hydrogen']) {
    await expect(page.locator(`[role="option"][data-value="google/gemini-4-${variant}"]`)).toBeVisible();
  }
  await page.locator('[cmdk-input]').fill('Fable 5.2');
  await page.locator('[role="option"][data-value="anthropic/claude-fable-5.2"]').click();
  await expectNexaValue(modelSelect, 'anthropic/claude-fable-5.2');

  await expect.poll(() => page.evaluate(() => Object.keys(localStorage)
    .some((key) => key.startsWith("nexa-provider-model-catalog-v1:")))).toBe(true);
});

test("OpenRouter contributor keeps its data-use warning in the chooser after an account refresh", async ({ page }) => {
  await page.goto("/settings");
  await page.evaluate(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = async (command: string, args: any) => {
      const result = await original(command, args);
      if (command !== "refresh_provider_model_catalog_cmd" || args.config.provider !== "openrouter") return result;
      return {
        ...result,
        refreshedAt: "2026-11-27T00:00:00Z",
        models: [...result.models, {
          id: "upstage/solar-pro-4-contributor", name: "Upstage: Solar Pro 4 Contributor", source: "official",
          status: "active", recommended: false, regions: ["global"], lastVerifiedAt: "2026-11-27",
          modalities: ["text"], supportsTools: true, supportsStructuredOutput: true, reasoningEfforts: [],
        }],
      };
    };
  });
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("button", { name: /^OpenRouter/ }).click();
  await page.getByPlaceholder("sk-...").fill("router-fixture");
  await page.getByRole("button", { name: "Refresh models" }).click();
  await expect(page.getByTestId("provider-model-catalog-status")).toContainText("Live account catalog");
  const chooser = page.getByTestId("default-model-field").locator("[data-nexa-select-trigger]");
  await expectNexaValue(chooser, "google/gemini-4-hydrogen");
  await chooser.click();
  await page.locator("[cmdk-input]").fill("Solar Pro 4 Contributor");
  const disclosure = page.locator('[role="option"][data-value="upstage/solar-pro-4-contributor"]')
    .getByText(/Data sharing:.*Upstage may use prompts and outputs/);
  await expect(disclosure).toBeVisible();
  await expect(disclosure).toHaveCSS("white-space", "normal");
  await expect(disclosure).not.toHaveCSS("text-overflow", "ellipsis");
});

test("an edited public base URL cannot inherit catalog identity or capabilities", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("button", { name: /^OpenAI/ }).click();

  await page.locator('input[placeholder="sk-..."]').fill("sk-account");
  await selectControl(
    page.getByTestId("default-model-field").locator("[data-nexa-select-trigger]:not(#image-generation-source)"),
    "gpt-5.6",
  );
  const baseUrlField = page
    .locator("label")
    .filter({ hasText: "Base URL" })
    .locator("xpath=..");
  await baseUrlField.getByRole("textbox").fill("https://api.openai.com/evil?tenant=1");
  await page.getByRole("button", { name: /^Advanced Settings/ }).click();
  await expect(page.getByRole("checkbox", { name: "Enable reasoning" })).toHaveCount(0);
  await expect(page.getByTestId("default-model-picker")).toHaveCount(0);
  await page.getByRole("button", { name: "Test Connection" }).click();

  await expect.poll(() => page.evaluate(() => (
    window as unknown as {
      __lastTestAgentConfig?: { providerEndpointId?: string | null };
    }
  ).__lastTestAgentConfig?.providerEndpointId)).toBeNull();
});

test("settings uses the MiniMax logo for its OpenAI-compatible preset", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();

  for (const id of ["minimax", "minimax-us"]) {
    const card = page.locator(`[data-provider-preset-id="${id}"]`);
    await expect(card).toBeVisible();
    const glyph = card.locator('[title="MiniMax"] > span');
    await expect(glyph).toHaveAttribute("style", /provider-icons\/minimax\.svg/);
    await expect(glyph).not.toHaveAttribute("style", /provider-icons\/openai\.svg/);
  }
  await page.locator('[data-provider-preset-id="minimax-us"]').click();
  const baseUrl = page.locator("form label").filter({ hasText: "Base URL" }).locator("xpath=..");
  await expect(baseUrl.getByRole("textbox")).toHaveValue("https://api-us.minimax.io/v1");
  const model = page.getByTestId("default-model-field").locator("[data-nexa-select-trigger]");
  await expectNexaOption(model, "MiniMax-M3.1-Flash", "absent");
  await selectControl(model, "MiniMax-M4-Highspeed");
  await expectNexaValue(model, "MiniMax-M4-Highspeed");
});

test("provider settings keep normalized model defaults without duplicate reasoning controls", async ({ page }) => {
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers' }).click();
  await page.getByTitle('Edit').first().click();
  const model = page.getByTestId('default-model-field').locator('[data-nexa-select-trigger]:not(#image-generation-source)');
  await selectControl(model, 'claude-sonnet-5-5');
  await expect(page.getByRole('checkbox', { name: 'Enable up-front thinking' })).toHaveCount(0);
  await expect(page.locator('label').filter({ hasText: 'Thinking Budget' })).toHaveCount(0);
  await expect(page.locator('label').filter({ hasText: 'Reasoning Effort' })).toHaveCount(0);
  const form = page.locator('form').filter({ has: page.getByRole('button', { name: 'Save', exact: true }) });
  await form.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAgentConfig)).toMatchObject({
    model: 'claude-sonnet-5-5', reasoningEnabled: true, thinkingBudget: null, reasoningEffort: 'high',
  });
});

test("settings exposes Meta Model API with Muse Spark 1.3 as its verified default", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();

  const metaCard = page.getByRole("button", { name: /^Meta Model API/ });
  await expect(metaCard).toBeVisible();
  await expect(metaCard.locator('[title="Meta"]')).toBeVisible();
  await metaCard.click();

  const baseUrlField = page
    .locator("label")
    .filter({ hasText: "Base URL" })
    .locator("xpath=..");
  await expect(baseUrlField.getByRole("textbox")).toHaveValue("https://api.meta.ai/v1");

  const modelField = page.getByTestId("default-model-field");
  const modelSelect = modelField.locator("[data-nexa-select-trigger]:not(#image-generation-source)");
  await expectNexaValue(modelSelect, "muse-spark-1.3");
  await expectNexaOptions(modelSelect, ["Muse Spark 1.3"]);
  await expect(modelField.getByTestId("model-descriptor-badges")).toContainText("text+image→text");

  await page.getByRole("button", { name: /^Advanced Settings/ }).click();
  await expect(page.getByRole("checkbox", { name: "Reasoning is always on for this model." })).toHaveCount(0);

});

test('October model defaults and dialogue speech controls remain available', async ({ page }, testInfo) => {
  test.setTimeout(90_000);
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  await page.getByTitle('Edit').first().click();
  const model = page.getByTestId('default-model-field').locator('[data-nexa-select-trigger]:not(#image-generation-source)');
  await selectControl(model, 'claude-haiku-5-5');
  await expect(page.getByRole('checkbox', { name: 'Enable Reasoning / Thinking', exact: true })).toHaveCount(0);
  await page.locator('form').getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAgentConfig)).toMatchObject({ model: 'claude-haiku-5-5' });
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  const speech = page.getByTestId('text-to-speech-settings-panel');
  await speech.locator('button').first().click();
  const selects = speech.locator('[data-nexa-select-trigger]:not(#image-generation-source)');
  await selectControl(selects.nth(0), 'elevenlabs');
  await selectControl(selects.nth(1), 'eleven_v4_turbo');
  const speed = speech.locator('input[type=number]');
  await expect(speed).toBeDisabled();
  await expect(speed).toHaveValue('1');
  await selectControl(selects.nth(0), 'dashscope-cosyvoice');
  await selectControl(selects.nth(1), 'qwen-audio-3.1-tts-flash');
  await expect(speech.getByTestId('tts-voice-input')).toHaveValue('longanhuan_v3.1');
  await speech.screenshot({ path: testInfo.outputPath('october-speech-settings.png') });
});

test('Qwen Token Plan settings save the Qwen4 default effort without an implicit budget', async ({ page }) => {
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers' }).click();
  await page.getByRole('button', { name: 'Add Provider' }).click();
  await page.getByRole('button', { name: /^Qwen Token Plan/ }).click();
  const form = page.locator('form').filter({ has: page.getByRole('button', { name: 'Save', exact: true }) });
  await form.locator('input[type="password"]').fill('sk-sp-test-fixture');
  const model = page.getByTestId('default-model-field').locator('[data-nexa-select-trigger]:not(#image-generation-source)');
  await selectControl(model, 'qwen4-max');
  await form.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAgentConfig)).toMatchObject({
    provider: 'qwen', model: 'qwen4-max', reasoningEnabled: true, reasoningEffort: 'high', thinkingBudget: null,
  });
});

test("settings exposes current Qwen3.8 Token Plan models without the retired preview", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();

  const tokenPlanCard = page.getByRole("button", { name: /^Qwen Token Plan/ });
  await expect(tokenPlanCard).toContainText("sk-sp key");
  const globalTokenPlanCard = page.getByRole("button", {
    name: /^QwenCloud Token Plan \(Global\)/,
  });
  await expect(globalTokenPlanCard).toBeVisible();
  await expect(globalTokenPlanCard).toContainText("sk-sp key");
  await tokenPlanCard.click();

  const baseUrlField = page
    .locator("label")
    .filter({ hasText: "Base URL" })
    .locator("xpath=..");
  await expect(baseUrlField.getByRole("textbox")).toHaveValue(
    "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
  );

  const modelField = page
    .getByTestId("default-model-field");
  const modelSelect = modelField.locator("[data-nexa-select-trigger]:not(#image-generation-source)");
  await expectNexaValue(modelSelect, "");
  await expectNexaOptions(modelSelect, ["Qwen3.8 Max", "Qwen3.8 Flash"]);
  await expectNexaOption(modelSelect, "deepseek-v4.1-flash-1214", "visible");
  await expectNexaOption(modelSelect, "qwen4-max", "visible");
  await expectNexaOption(modelSelect, "qwen4-max-preview", "visible");
  await expectNexaOption(modelSelect, "auto", "visible");
  await expectNexaOption(modelSelect, "glm-5.3", "visible");
  await expectNexaOption(modelSelect, "deepseek-v4.1-flash", "visible");
  await expectNexaOption(modelSelect, "deepseek-v4.1-flash-1017", "visible");
  await expectNexaOption(modelSelect, "qwen3.7-flash", "absent");
  await modelSelect.click();
  const retiredPreview = page.locator('[role="option"][data-value="qwen3.8-max-preview"]');
  await expect(retiredPreview).toHaveCount(0);
  await page.keyboard.press("Escape");
  await selectControl(modelSelect, "qwen3.8-flash");
  await expect(modelField.getByTestId("model-descriptor-badges")).toContainText("Access: account enablement");
});

test("settings projects the Codex subscription account and usage without an API key", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await expect(page.getByTestId("codex-subscription-account")).toHaveCount(0);
  await expect(page.getByTestId("copilot-subscription-account")).toHaveCount(0);
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("tab", { name: "External agents", exact: true }).click();
  await page.getByRole("button", { name: "ChatGPT / Codex", exact: false }).click();

  const account = page.getByTestId("codex-subscription-account");
  await expect(page.getByText("Accounts & subscription agents", { exact: true })).toBeVisible();
  await expect(account).toContainText("reader@example.com");
  await expect(account).toContainText("Pro");
  await expect(account).toContainText("82% remaining");
  await expect(account).toContainText("1,234,567 lifetime tokens");
  await expect(account).not.toContainText("API key");
});

for (const runtime of ['codex', 'copilot'] as const) {
  test(`${runtime} cancelled login cannot be restored by a shared stale refresh`, async ({ page }) => {
    await page.goto('/settings');
    await page.evaluate(name => localStorage.setItem(`nexa-e2e-${name}-account`, 'pending'), runtime);
    await page.reload();
    await page.getByRole('tab', { name: 'AI Providers' }).click();
    await page.getByRole('button', { name: 'Add Provider' }).click();
    await page.getByRole('tab', { name: 'External agents', exact: true }).click();
    await page.locator(`[data-provider-preset-id="${runtime === 'codex' ? 'openai-codex' : 'github-copilot'}"]`).click();
    const account = page.getByTestId(`${runtime}-subscription-account`);
    await expect(account.getByTestId(`${runtime}-login-pending`)).toBeVisible();
    await page.evaluate(name => {
      const state = window as any;
      const invoke = state.__TAURI_INTERNALS__.invoke;
      let hold = true;
      state.__TAURI_INTERNALS__.invoke = async (command: string, args: unknown) => {
        const result = await invoke(command, args);
        if (command === `get_${name}_account_snapshot_cmd` && hold) {
          hold = false;
          await new Promise(resolve => { state.__releaseStaleLoginRead = resolve; });
        }
        return result;
      };
    }, runtime);
    await account.getByRole('button', { name: 'Refresh', exact: true }).click();
    await expect.poll(() => page.evaluate(() => Boolean((window as any).__releaseStaleLoginRead))).toBe(true);
    await account.getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(account.getByTestId(`${runtime}-login-pending`)).toHaveCount(0);
    await account.getByRole('button', { name: 'Refresh', exact: true }).click();
    await page.evaluate(() => (window as any).__releaseStaleLoginRead());
    await expect(account.getByRole('button', { name: 'Refresh', exact: true })).toBeEnabled();
    await expect(account.getByTestId(`${runtime}-login-pending`)).toHaveCount(0);
    await expect(account).toContainText('Signed out');
  });

  test(`${runtime} login polling recovers after a failed account read`, async ({ page }) => {
    await page.goto('/settings');
    await page.evaluate(name => {
      localStorage.setItem(`nexa-e2e-${name}-account`, 'pending');
      localStorage.setItem('nexa-e2e-subscription-models-fail', '1');
    }, runtime);
    await page.reload();
    await page.getByRole('tab', { name: 'AI Providers' }).click();
    await page.getByRole('button', { name: 'Add Provider' }).click();
    await page.getByRole('tab', { name: 'External agents', exact: true }).click();
    await page.locator(`[data-provider-preset-id="${runtime === 'codex' ? 'openai-codex' : 'github-copilot'}"]`).click();
    const account = page.getByTestId(`${runtime}-subscription-account`);
    await expect(account.getByTestId(`${runtime}-login-pending`)).toBeVisible();
    const save = page.getByTestId('subscription-agent-form').getByRole('button', { name: 'Save', exact: true });
    await expect(save).toBeDisabled();
    await page.evaluate(name => {
      const host = (window as any).__TAURI_INTERNALS__;
      const invoke = host.invoke;
      let fail = true;
      host.invoke = (command: string, args: unknown) => {
        if (command === `get_${name}_account_snapshot_cmd`) {
          if (fail) {
            fail = false;
            localStorage.setItem('nexa-e2e-login-read-failed', '1');
            return Promise.reject(new Error('transient account read failure'));
          }
          localStorage.setItem(`nexa-e2e-${name}-account`, name === 'codex' ? 'signed-in' : 'verified');
          localStorage.removeItem('nexa-e2e-subscription-models-fail');
        }
        return invoke(command, args);
      };
    }, runtime);
    await expect.poll(() => page.evaluate(() => localStorage.getItem('nexa-e2e-login-read-failed'))).toBe('1');
    await expect(account.getByTestId(`${runtime}-login-pending`)).toBeVisible();
    await expect(account).toContainText(runtime === 'codex' ? 'reader@example.com' : 'octocat');
    await expect(account.getByTestId(`${runtime}-login-pending`)).toHaveCount(0);
    await expect(save).toBeEnabled();
    if (runtime === 'codex') {
      await account.getByRole('button', { name: 'Sign out' }).click();
      await expect(account).toContainText('Signed out');
      await expect(save).toBeDisabled();
    }
  });
}

test("settings completes the official Codex device-code launch and cancellation flow", async ({ page }) => {
  await page.goto("/settings");
  await page.evaluate(() => {
    localStorage.setItem("nexa-e2e-codex-account", "signed-out");
    localStorage.setItem("nexa-e2e-codex-snapshot-delay-ms", "2000");
    localStorage.setItem("nexa-e2e-codex-snapshot-active", "0");
    localStorage.setItem("nexa-e2e-codex-snapshot-max-active", "0");
  });
  await page.reload();
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await expect(page.getByTestId("codex-subscription-account")).toHaveCount(0);
  await expect(page.getByTestId("copilot-subscription-account")).toHaveCount(0);
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("tab", { name: "External agents", exact: true }).click();
  await page.getByRole("button", { name: "ChatGPT / Codex", exact: false }).click();

  const account = page.getByTestId("codex-subscription-account");
  await account.getByRole("button", { name: "Use device code" }).click();
  await expect(account.getByTestId("codex-login-pending")).toContainText("ABCD-EFGH");
  await expect.poll(() => page.evaluate(() => (
    localStorage.getItem("nexa-e2e-opened-subscription-url")
  ))).toBe("https://auth.openai.com/codex/device");
  await page.waitForTimeout(3_800);
  await expect.poll(() => page.evaluate(() => Number(
    localStorage.getItem("nexa-e2e-codex-snapshot-max-active") ?? 0,
  ))).toBe(1);
  await page.evaluate(() => localStorage.removeItem("nexa-e2e-codex-snapshot-delay-ms"));
  await account.getByRole("button", { name: "Cancel" }).click();
  await expect(account.getByTestId("codex-login-pending")).toHaveCount(0);
});

test("settings discards a stale account refresh after login starts", async ({ page }) => {
  await page.goto("/");
  await page.evaluate(() => localStorage.setItem("nexa-e2e-codex-account", "signed-out"));
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await expect(page.getByTestId("codex-subscription-account")).toHaveCount(0);
  await expect(page.getByTestId("copilot-subscription-account")).toHaveCount(0);
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("tab", { name: "External agents", exact: true }).click();
  await page.getByRole("button", { name: "ChatGPT / Codex", exact: false }).click();

  const account = page.getByTestId("codex-subscription-account");
  await expect(account.getByRole("button", { name: "Use device code" })).toBeVisible();
  await page.evaluate(() => {
    localStorage.setItem("nexa-e2e-codex-next-snapshot-delay-ms", "600");
  });
  await account.getByRole("button", { name: "Refresh", exact: true }).click();
  await expect.poll(() => page.evaluate(() => (
    localStorage.getItem("nexa-e2e-codex-next-snapshot-delay-ms")
  ))).toBeNull();
  await account.getByRole("button", { name: "Use device code" }).click();
  await expect(account.getByTestId("codex-login-pending")).toContainText("ABCD-EFGH");

  await page.waitForTimeout(900);
  await expect(account.getByTestId("codex-login-pending")).toContainText("ABCD-EFGH");
});

test("settings verifies GitHub Copilot subscription models and quota through the SDK", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await expect(page.getByTestId("codex-subscription-account")).toHaveCount(0);
  await expect(page.getByTestId("copilot-subscription-account")).toHaveCount(0);
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("tab", { name: "External agents", exact: true }).click();
  await page.locator('[data-provider-preset-id="github-copilot"]').click();

  const account = page.getByTestId("copilot-subscription-account");
  await expect(account).toContainText("Subscription verified");
  await expect(account).toContainText("octocat");
  await expect(account).toContainText("2 subscription models available");
  await expect(account).toContainText("Claude Sonnet 4.6");
  await expect(account).toContainText("GPT-5.4");
  await expect(account).toContainText("64% remaining");
  await expect(account).not.toContainText(/(?:ghu_|gho_|github_pat_)[A-Za-z0-9_]+/);
});

test("Copilot quotas remain visible when optional model entitlement discovery fails", async ({ page }) => {
  await page.goto("/settings");
  await page.evaluate(() => localStorage.setItem("nexa-e2e-copilot-account", "quota-only"));
  await page.reload();
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("tab", { name: "External agents", exact: true }).click();
  await page.locator('[data-provider-preset-id="github-copilot"]').click();
  await expect(page.getByTestId("copilot-subscription-account")).toContainText("64% remaining");
});

test("settings starts and cancels the official Copilot CLI browser login", async ({ page }) => {
  await page.goto("/settings");
  await page.evaluate(() => localStorage.setItem("nexa-e2e-copilot-account", "signed-out"));
  await page.reload();
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await expect(page.getByTestId("codex-subscription-account")).toHaveCount(0);
  await expect(page.getByTestId("copilot-subscription-account")).toHaveCount(0);
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("tab", { name: "External agents", exact: true }).click();
  await page.locator('[data-provider-preset-id="github-copilot"]').click();

  const account = page.getByTestId("copilot-subscription-account");
  await account.getByRole("button", { name: "Sign in with GitHub" }).click();
  await expect(account.getByTestId("copilot-login-pending")).toBeVisible();
  await account.getByRole("button", { name: "Cancel" }).click();
  await expect(account.getByTestId("copilot-login-pending")).toHaveCount(0);
});

test("settings selects the public GLM flagship route by default", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();

  await expect(page.getByRole("button", { name: /GLM Coding Plan/ })).toBeVisible();
  const zhipuCard = page.getByRole("button", { name: /^Zhipu \(GLM\)/ });
  await expect(zhipuCard).toContainText("GLM-5.4");
  await zhipuCard.click();

  const baseUrlField = page
    .locator("label")
    .filter({ hasText: "Base URL" })
    .locator("xpath=..");
  await expect(baseUrlField.getByRole("textbox")).toHaveValue(
    "https://open.bigmodel.cn/api/paas/v4",
  );

  const modelField = page.getByTestId("default-model-field");
  const modelSelect = modelField.locator("[data-nexa-select-trigger]:not(#image-generation-source)");
  await expectNexaValue(modelSelect, "glm-5.4");
  await modelSelect.click();
  for (const id of ["glm-5.4", "glm-5.3", "glm-5.3-flash"]) {
    const option = page.getByRole("option").and(page.locator(`[data-value="${id}"]`));
    await expect(option).toBeVisible();
    await expect(option).toHaveAttribute("data-disabled", "false");
  }
  await page.keyboard.press("Escape");
  await selectControl(modelSelect, "glm-5.3");
  await selectControl(modelSelect, "glm-5.4");
  await expectNexaValue(modelSelect, "glm-5.4");
});

test("settings exposes the complete current Qwen3.8 family through QwenCloud international", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();

  const qwenCloudCard = page.getByRole("button", { name: /^QwenCloud \(International\)/ });
  await expect(qwenCloudCard).toContainText("Singapore pay-as-you-go");
  await qwenCloudCard.click();

  const baseUrlField = page
    .locator("label")
    .filter({ hasText: "Base URL" })
    .locator("xpath=..");
  await expect(baseUrlField.getByRole("textbox")).toHaveValue(
    "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
  );

  const modelField = page
    .getByTestId("default-model-field");
  const modelSelect = modelField.locator("[data-nexa-select-trigger]:not(#image-generation-source)");
  await expectNexaValue(modelSelect, "qwen4-max");
  await expectNexaOptions(modelSelect, [
    "Qwen3.8 Max",
    "Qwen3.8 Flash",
    "Qwen3.8 2.4T A95B",
    "Qwen3.8 27B",
    "Qwen3.7 Flash",
    "Qwen3.7 Plus",
    "Qwen3.7 Max",
  ]);
});

test("settings migrates legacy Qwen pay-as-you-go configs to the Alibaba catalog", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByTitle("Edit").nth(1).click();

  const modelField = page
    .getByTestId("default-model-field");
  const modelSelect = modelField.locator("[data-nexa-select-trigger]:not(#image-generation-source)");
  await expectNexaValue(modelSelect, "qwen3.6-plus");
  await expectNexaOptions(modelSelect, [
    "Qwen3.8 Max",
    "Qwen3.8 Flash",
    "Qwen3.8 2.4T A95B",
    "Qwen3.8 27B",
    "Qwen3.7 Max",
    "DeepSeek V4 Pro",
  ]);
  await expectNexaOption(modelSelect, "qwen3.8-max-preview", "absent");
});

test("settings exposes Alibaba Model Studio and SiliconFlow as router presets", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();

  const alibaba = page.getByRole("button", { name: /^Alibaba Cloud Model Studio/ });
  await expect(alibaba).toContainText("DeepSeek, Kimi, GLM, and MiniMax");
  await expect(alibaba.locator('[title="Alibaba Cloud"] > span')).toHaveAttribute(
    "style",
    /provider-icons\/alibabacloud\.svg/,
  );

  const siliconFlow = page.getByRole("button", { name: /^SiliconFlow Chinese/ });
  await expect(page.getByRole("button", { name: /^SiliconFlow \(International\)/ })).toBeVisible();
  await expect(siliconFlow).toContainText("GLM, DeepSeek, Qwen");
  await expect(siliconFlow.locator('[title="SiliconFlow"] > span')).toHaveAttribute(
    "style",
    /provider-icons\/siliconflow\.svg/,
  );
  await alibaba.click();
  const picker = page.getByTestId("default-model-picker");
  await selectControl(picker, "ZHIPU/GLM-5.3-FlashX");
  await selectControl(picker, "ZHIPU/GLM-5.4");
  await expectNexaValue(picker, "ZHIPU/GLM-5.4");
});

test("settings exposes image generation model config under AI providers", async ({
  page,
}) => {
  const pageErrors: string[] = [];
  page.on("pageerror", (error) => pageErrors.push(error.stack ?? error.message));

  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();

  const panel = page.getByTestId("image-generation-settings-panel");
  await expect(panel).toBeVisible();
  await expect(panel.getByRole("heading", { name: "Image Generation" })).toBeVisible();
  await expect(panel.getByText("Qwen Image (DashScope Beijing)")).toBeVisible();
  await expect(panel.getByText("Qwen CN API key")).toBeVisible();
  await expect(panel.locator("[data-nexa-select-trigger]:not(#image-generation-source)")).toHaveCount(0);

  await panel.getByRole("button", { name: "Expand image generation settings" }).click();
  await expect(panel.getByText("Image generation source", { exact: true })).toBeVisible();
  const selects = panel.locator("[data-nexa-select-trigger]:not(#image-generation-source)");
  await expectNexaValue(selects.nth(0), "qwen-dashscope-cn");
  await selectControl(selects.nth(1), "qwen-image-2.0-pro");
  await expectNexaValue(selects.nth(1), "qwen-image-2.0-pro");
  await selectControl(selects.nth(1), "qwen-image-3.0-pro");
  await expect(panel.getByTestId("model-descriptor-badges")).toContainText("Status: preview");
  await expect(panel.getByTestId("model-descriptor-badges")).toContainText("Access: application");
  await selectControl(selects.nth(1), "qwen-image-2.0-pro");

  await selectControl(selects.nth(0), "google-gemini");
  await selectControl(selects.nth(1), "gemini-3.1-flash-image");
  await expectNexaValue(selects.nth(1), "gemini-3.1-flash-image");
  await expectNexaOptions(selects.nth(1), [
    "Gemini 3.1 Flash Image",
    "Gemini 3.1 Flash Lite Image",
    "Gemini 3 Pro Image",
  ]);
  await selectControl(selects.nth(0), "qwen-dashscope-cn");
  await selectControl(selects.nth(1), "qwen-image-2.0-pro");

  await panel.getByRole("button", { name: "Save" }).click();
  await page.waitForFunction(() => {
    const saved = (window as unknown as { __savedAppConfig?: { imageGeneration?: { provider?: string; apiKey?: string } } })
      .__savedAppConfig;
    return saved?.imageGeneration?.provider === "qwen" &&
      saved.imageGeneration.apiKey === "sk-qwen-demo";
  });
  expect(pageErrors).toEqual([]);
});

test("settings promotes low-latency speech providers with their own logos", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();

  const panel = page.getByTestId("text-to-speech-settings-panel");
  await expect(panel.getByRole("heading", { name: "Text to Speech" })).toBeVisible();
  await panel.locator("button").first().click();

  const selects = panel.locator("[data-nexa-select-trigger]:not(#image-generation-source)");
  await selectControl(selects.nth(1), "gpt-4o-mini-tts");
  await selectControl(selects.nth(0), "groq");
  await selectControl(selects.nth(1), "canopylabs/orpheus-v1-english");
  await expectNexaValue(selects.nth(1), "canopylabs/orpheus-v1-english");
  await expectNexaValue(selects.nth(2), "wav");
  await expect(panel.locator('[title="Groq"] > span')).toHaveAttribute("style", /provider-icons\/groq\.svg/);
  await expect(panel.getByTestId("tts-voice-catalog")).toContainText("Hannah");
  await expect(panel.getByTestId("tts-voice-catalog")).not.toContainText("Fahad");
  await selectControl(selects.nth(1), "canopylabs/orpheus-arabic-saudi");
  await expect(panel.getByTestId("tts-voice-catalog")).toContainText("Fahad");
  await expect(panel.getByTestId("tts-voice-catalog")).not.toContainText("Hannah");

  await selectControl(selects.nth(0), "elevenlabs");
  await selectControl(selects.nth(1), "eleven_flash_v2_5");
  await expectNexaValue(selects.nth(1), "eleven_flash_v2_5");
  await expect(panel.locator('[title="ElevenLabs"] > span')).toHaveAttribute(
    "style",
    /provider-icons\/elevenlabs\.svg/,
  );

  await selectControl(selects.nth(0), "minimax");
  await selectControl(selects.nth(1), "speech-2.8-turbo");
  await expectNexaValue(selects.nth(1), "speech-2.8-turbo");

  await selectControl(selects.nth(0), "dashscope-cosyvoice");
  await selectControl(selects.nth(1), "qwen-audio-3.0-tts-flash");
  await expectNexaValue(selects.nth(1), "qwen-audio-3.0-tts-flash");
  await expect(panel.getByTestId("tts-voice-input")).toHaveValue("longanhuan_v3.6");
  await expect(panel.getByTestId("shared-credential-notice")).toHaveAttribute("data-state", "reusing");
  await panel.getByRole("button", { name: "Refresh voices" }).click();
  await expect(panel.getByTestId("tts-voice-catalog-status")).toContainText("Live account voice catalog");
  await panel.getByTestId("tts-voice-search").fill("designed");
  await panel.getByRole("button", { name: /Account Designed Voice/ }).click();
  await expect(panel.getByTestId("tts-voice-input")).toHaveValue("account-designed-voice");
  await panel.getByRole("button", { name: "Preview voice" }).click();
  await expect(panel.locator("audio")).toHaveCount(1);
  expect(await page.evaluate(() => (window as Window & { __previewUsedSharedKey?: boolean }).__previewUsedSharedKey)).toBe(true);
  await panel.getByTestId("tts-voice-input").fill("account-designed-voice-v2");
  await expect(panel.locator("audio")).toHaveCount(0);
  await panel.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedAppConfig?: { textToSpeech?: unknown } }
  ).__savedAppConfig?.textToSpeech)).toMatchObject({ voice: "account-designed-voice-v2", apiKey: "" });

  await selectControl(selects.nth(0), "siliconflow");
  await selectControl(selects.nth(1), "fnlp/MOSS-TTSD-v0.5");
  await expectNexaValue(selects.nth(1), "fnlp/MOSS-TTSD-v0.5");
  await expect(panel.locator('[title="SiliconFlow"] > span')).toHaveAttribute(
    "style",
    /provider-icons\/siliconflow\.svg/,
  );

  const sttPanel = page.getByTestId("speech-to-text-settings-panel");
  await expect(sttPanel.getByRole("heading", { name: "Speech to Text" })).toBeVisible();
  await sttPanel.locator("button").first().click();
  const sttProvider = sttPanel.getByTestId("stt-provider-select");
  const sttModel = sttPanel.locator("[data-nexa-select-trigger]:not(#image-generation-source)").nth(1);

  await selectControl(sttProvider, "openai-live");
  await selectControl(sttModel, "gpt-live-transcribe");
  await expectNexaValue(sttModel, "gpt-live-transcribe");

  await selectControl(sttProvider, "groq");
  await selectControl(sttModel, "whisper-large-v3-turbo");
  await expectNexaValue(sttModel, "whisper-large-v3-turbo");

  await selectControl(sttProvider, "alibaba-qwen-asr");
  await selectControl(sttModel, "qwen3-asr-flash");
  await expectNexaValue(sttModel, "qwen3-asr-flash");
  await expect(sttPanel.getByText("After recording", { exact: true })).toBeVisible();

  await selectControl(sttProvider, "alibaba-qwen-realtime");
  await selectControl(sttModel, "qwen3-asr-flash-realtime");
  await expect(sttPanel.getByText("Live partials", { exact: true })).toBeVisible();
  await expectNexaValue(sttModel, "qwen3-asr-flash-realtime");
  await expect(sttPanel.getByTestId("shared-credential-notice")).toHaveAttribute("data-state", "reusing");
  await expect(sttPanel.locator('[title="Alibaba Cloud"] > span')).toHaveAttribute(
    "style",
    /provider-icons\/alibabacloud\.svg/,
  );
  await sttPanel.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedAppConfig?: { speechToText?: unknown } }
  ).__savedAppConfig?.speechToText)).toMatchObject({ model: "qwen3-asr-flash-realtime", apiKey: "" });

  await selectControl(sttProvider, "alibaba-qwen-asr");
  await selectControl(sttModel, "qwen3-asr-flash");
  await expectNexaValue(sttModel, "qwen3-asr-flash");
  await expect(sttPanel.getByText("After recording", { exact: true })).toBeVisible();
  await sttPanel.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedAppConfig?: { speechToText?: unknown } }
  ).__savedAppConfig?.speechToText)).toMatchObject({
    apiStyle: "dashscope_asr", model: "qwen3-asr-flash", apiKey: "",
  });

  await selectControl(sttProvider, "siliconflow");
  await selectControl(sttModel, "FunAudioLLM/SenseVoiceSmall");
  await expectNexaValue(sttModel, "FunAudioLLM/SenseVoiceSmall");
});

test("speech preset defaults and model changes retain valid voice choices", async ({ page }) => {
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers' }).click();
  const tts = page.getByTestId('text-to-speech-settings-panel');
  await tts.locator('button').first().click();
  const selects = tts.locator('[data-nexa-select-trigger]:not(#image-generation-source)');
  await selectControl(selects.nth(0), 'groq');
  await expectNexaValue(selects.nth(1), 'canopylabs/orpheus-v1-english');
  await expect(tts.getByTestId('tts-voice-input')).toHaveValue('hannah');
  await selectControl(selects.nth(1), 'canopylabs/orpheus-arabic-saudi');
  await expect(tts.getByTestId('tts-voice-input')).toHaveValue('abdullah');
  await selectControl(selects.nth(0), 'dashscope-cosyvoice');
  await expectNexaValue(selects.nth(1), 'qwen-audio-3.1-tts-flash');
  await selectControl(selects.nth(1), 'qwen-audio-3.0-tts-plus');
  await expect(tts.getByTestId('tts-voice-input')).toHaveValue('longanlingxin');
  await expect(tts.getByTestId('tts-voice-catalog')).not.toContainText('longanhuan_v3.6');
  await selectControl(selects.nth(1), 'cosyvoice-v3.5-flash');
  await expect(tts.getByTestId('tts-voice-input')).toHaveValue('');
  await expect(tts.getByRole('button', { name: 'Preview voice' })).toBeDisabled();
  await tts.getByTestId('tts-voice-input').fill('my-private-voice');
  await selectControl(selects.nth(1), 'cosyvoice-v3.5-plus');
  await expect(tts.getByTestId('tts-voice-input')).toHaveValue('my-private-voice');
  const stt = page.getByTestId('speech-to-text-settings-panel');
  await stt.locator('button').first().click();
  await selectControl(stt.getByTestId('stt-provider-select'), 'openai');
  await expectNexaValue(stt.locator('[data-nexa-select-trigger]:not(#image-generation-source)').nth(1), 'gpt-transcribe');
  await expect(stt.getByText('After recording', { exact: true })).toBeVisible();
});

test('a withdrawn Orpheus voice stays editable without returning from a previous catalog', async ({ page }) => {
  const speech = {
    provider: 'openrouter', apiStyle: 'openai_speech', baseUrl: 'https://openrouter.ai/api/v1',
    apiKey: 'fixture-speech-key', model: 'canopylabs/orpheus-3b-0.1-ft', voice: 'zoe', outputFormat: 'mp3', speed: 1,
  };
  const snapshot = bindTtsVoiceCatalogCredential({
    provider: speech.provider, apiStyle: speech.apiStyle, baseUrl: speech.baseUrl, model: speech.model,
    refreshedAt: new Date().toISOString(), liveDiscoverySucceeded: true,
    voices: ['zoe', 'tara'].map(id => ({
      id, name: id, source: 'discovered' as const, modelIds: [speech.model], recommended: false,
      gender: null, languages: [], description: null, previewUrl: null,
    })),
  }, speech);
  await page.goto('/');
  await page.evaluate(({ speech, key, snapshot }) => {
    localStorage.setItem('nexa-e2e-saved-app-config', JSON.stringify({ textToSpeech: speech }));
    localStorage.setItem(key, JSON.stringify({ version: 2, snapshot }));
  }, { speech, key: ttsVoiceCatalogCacheKey(speech), snapshot });
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers' }).click();
  const panel = page.getByTestId('text-to-speech-settings-panel');
  await panel.locator('button').first().click();
  const selected = panel.getByTestId('tts-voice-input');
  await expect(selected).toHaveValue('zoe');
  const choices = panel.getByTestId('tts-voice-catalog');
  await expect(choices).toContainText('tara');
  await expect(choices).not.toContainText('zoe');
  await expect(panel.getByText(/Voice zoe is no longer available/)).toBeVisible();
  await expect(panel.getByRole('button', { name: 'Preview voice' })).toBeDisabled();
  const save = panel.getByRole('button', { name: 'Save', exact: true });
  await expect(save).toBeDisabled();
  await panel.getByRole('button', { name: 'Refresh voices' }).click();
  await expect(choices).toContainText('Account Designed Voice');
  await expect(selected).toHaveValue('zoe');
  await expect(save).toBeDisabled();
  await choices.getByRole('button', { name: /Account Designed Voice/ }).click();
  await expect(panel.getByRole('button', { name: 'Preview voice' })).toBeEnabled();
  await save.click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAppConfig?.textToSpeech))
    .toMatchObject({ ...speech, voice: 'account-designed-voice' });
});

test("settings discards a stale voice preview after synthesis settings change", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();

  const panel = page.getByTestId("text-to-speech-settings-panel");
  await panel.locator("button").first().click();
  await selectControl(panel.locator("[data-nexa-select-trigger]:not(#image-generation-source)").first(), "dashscope-cosyvoice");
  await selectControl(panel.locator("[data-nexa-select-trigger]:not(#image-generation-source)").nth(1), "qwen-audio-3.0-tts-flash");
  const previewText = panel
    .locator("label")
    .filter({ hasText: "Preview text" })
    .locator("xpath=..")
    .getByRole("textbox");
  await previewText.fill("Delay this preview.");
  await panel.getByRole("button", { name: "Preview voice" }).click();

  await panel.getByTestId("tts-voice-input").fill("longanhuan_v3.6-updated");
  await expect(panel.getByRole("button", { name: "Preview voice" })).toBeEnabled();
  await page.evaluate(() => {
    (
      window as unknown as { __resolveDelayedSpeechPreview?: () => void }
    ).__resolveDelayedSpeechPreview?.();
  });

  await expect(panel.locator("audio")).toHaveCount(0);
});

test("settings never reuses a provider key for a user-edited endpoint", async ({ page }) => {
  const baseUrlInput = (panel: Locator) => panel.getByRole('textbox', { name: 'Base URL', exact: true });

  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();

  const imagePanel = page.getByTestId("image-generation-settings-panel");
  await expect(imagePanel.getByText("Qwen CN API key")).toBeVisible();
  await imagePanel.getByRole("button", { name: "Expand image generation settings" }).click();
  await baseUrlInput(imagePanel).fill("https://proxy.example.com/v1");
  await expect(imagePanel.getByText("Qwen CN API key")).toHaveCount(0);
  await imagePanel.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__savedAppConfig?.imageGeneration))
    .toMatchObject({ baseUrl: "https://proxy.example.com/v1", apiKey: "" });

  const ttsPanel = page.getByTestId("text-to-speech-settings-panel");
  await ttsPanel.locator("button").first().click();
  await selectControl(ttsPanel.locator("[data-nexa-select-trigger]:not(#image-generation-source)").first(), "dashscope-cosyvoice");
  await expect(ttsPanel.getByTestId("shared-credential-notice")).toHaveAttribute("data-state", "reusing");
  await baseUrlInput(ttsPanel).fill("http://dashscope.aliyuncs.com/api/v1/services/audio/tts");
  await expect(ttsPanel.getByTestId("shared-credential-notice")).toHaveCount(0);
  await expect(ttsPanel.getByRole("button", { name: "Save" })).toBeDisabled();

  const sttPanel = page.getByTestId("speech-to-text-settings-panel");
  await sttPanel.locator("button").first().click();
  await selectControl(sttPanel.getByTestId("stt-provider-select"), "alibaba-qwen-realtime");
  await expect(sttPanel.getByTestId("shared-credential-notice")).toHaveAttribute("data-state", "reusing");
  await baseUrlInput(sttPanel).fill("https://dashscope.aliyuncs.com:8443/api/v1/services/audio/asr/transcription");
  await expect(sttPanel.getByTestId("shared-credential-notice")).toHaveCount(0);
  await expect(sttPanel.getByRole("button", { name: "Save" })).toBeDisabled();
});

test("settings keeps local and cloud speech engines in one provider category", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await expect(page.locator('[data-provider-category="image-generation"]')).toContainText("Image generation");
  const speechCategory = page.locator('[data-provider-category="speech"]');
  await expect(speechCategory).toContainText("Speech");
  await expect(speechCategory.getByRole("heading", { level: 3 })).toHaveText([
    "Text to Speech", "Speech to Text", "Duplex voice models",
  ]);
  const duplex = speechCategory.getByTestId("duplex-settings-panel");
  const toggle = duplex.getByRole("button", { name: /Duplex voice models/ });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(duplex.getByLabel("Voice provider")).toHaveCount(0);
  await toggle.click();
  await selectControl(duplex.getByLabel("Voice provider"), "geminiLive");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(toggle).toContainText("Choose an available voice connection and model in Settings.");
  await toggle.press("Enter");
  await expect(duplex.getByLabel("Voice provider")).toHaveAttribute("data-value", "geminiLive");
  await duplex.getByRole("button", { name: "Add an API key" }).click();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(duplex.getByLabel("Voice provider")).toHaveAttribute("data-value", "geminiLive");
  const localTts = speechCategory.getByTestId("text-to-speech-settings-panel");
  await localTts.locator("button").first().click();
  await selectControl(localTts.locator("[data-nexa-select-trigger]:not(#image-generation-source)").first(), "sherpa-onnx");
  await expect(localTts.getByTestId("tts-local-executable")).toHaveValue("sherpa-onnx-offline-tts");

  const localStt = speechCategory.getByTestId("speech-to-text-settings-panel");
  await localStt.locator("button").first().click();
  await selectControl(localStt.getByTestId("stt-provider-select"), "sherpa-zipformer");
  await expect(localStt.getByTestId("stt-sherpa-executable")).toHaveValue("sherpa-onnx");
});

test("desktop startup imports an existing native voice model before the user opens chat or voice settings", async ({ page }) => {
  await page.addInitScript(() => {
    Object.assign(window, { isTauri: true });
    localStorage.setItem("nexa.live.setup:desktop", JSON.stringify({
      connectionId: "saved-voice", protocol: "openAiRealtime", nativeModel: "gpt-realtime-2.1", voiceConversation: true,
    }));
  });
  await page.goto("/settings?tab=appearance", { waitUntil: "domcontentloaded" });
  await expect.poll(() => page.evaluate(() => JSON.parse(sessionStorage.getItem("nexa-e2e-voice-preference") ?? "null"))).toEqual({
    connectionId: "saved-voice", protocol: "openAiRealtime", model: "gpt-realtime-2.1",
  });
});

test("duplex settings save the selected connection and model across reloads and flag a removed connection", async ({ page }) => {
  const openai = {
    id: "openai", name: "Primary OpenAI", model: "chat", isDefault: true, voiceConversation: true,
    nativeProtocols: ["openAiRealtime"], duplexModels: { openAiRealtime: ["gpt-realtime-2.1"] },
  };
  const qwen = {
    id: "qwen", name: "My Qwen", model: "text", isDefault: false, voiceConversation: true,
    nativeProtocols: ["qwenRealtime"], duplexModels: { qwenRealtime: ["qwen3.5-omni-flash-realtime", "qwen3.5-omni-plus-realtime"] },
    duplexVoices: { qwenRealtime: { "qwen3.5-omni-plus-realtime": { presets: ["Tina", "Ryan"], custom: false } } },
  };
  await page.goto("/settings");
  await page.evaluate(items => sessionStorage.setItem("nexa-e2e-voice-connections", JSON.stringify(items)), [openai, qwen]);
  await page.goto("/settings?tab=providers&duplex=setup");
  const panel = page.getByTestId("duplex-settings-panel");
  const summary = panel.getByRole("button", { name: /Duplex voice models/ });
  const provider = panel.getByLabel("Voice provider");
  await expect(provider).toHaveAttribute("data-value", "openAiRealtime");
  await selectControl(provider, "qwenRealtime");
  await selectControl(panel.getByLabel("Live model"), "qwen3.5-omni-plus-realtime");
  await selectControl(panel.getByRole("combobox", {name:"Voice", exact:true}), "Ryan");
  await expect(summary).toContainText("OpenAI Realtime");
  await panel.getByRole("button", { name: "Save", exact: true }).click();
  await expect(panel.getByRole("status")).toHaveText("Voice settings saved");
  await expect(summary).toContainText("Qwen Omni Realtime · qwen3.5-omni-plus-realtime");
  await expect(page).toHaveURL(/\/settings\?/);
  await page.reload();
  await expect(provider).toHaveAttribute("data-value", "qwenRealtime");
  await expect(panel.getByRole("combobox", {name:"Voice", exact:true})).toHaveAttribute("data-value", "Ryan");
  await expect(panel.getByLabel("Saved API connection")).toHaveAttribute("data-value", "qwen");
  await expect(panel.getByLabel("Live model")).toHaveAttribute("data-value", "qwen3.5-omni-plus-realtime");
  await page.evaluate(item => sessionStorage.setItem("nexa-e2e-voice-connections", JSON.stringify([item])), openai);
  await page.reload();
  await expect(panel.getByRole("alert")).toHaveText("Choose an available voice connection and model in Settings.");
  await expect(summary).toContainText("Choose an available voice connection and model in Settings.");
  expect(await page.evaluate(() => JSON.parse(sessionStorage.getItem("nexa-e2e-voice-preference") ?? "null"))).toEqual({
    connectionId: "qwen", protocol: "qwenRealtime", model: "qwen3.5-omni-plus-realtime", voice: "Ryan",
  });
});

test("Qwen Omni explains the workspace requirement, validates the host, and offers a reversible upgrade", async ({ page }) => {
  const old = "qwen3.5-omni-flash-realtime", latest = "qwen3.8-omni-flash-realtime";
  await page.goto("/settings");
  await page.evaluate(model => sessionStorage.setItem("nexa-e2e-voice-connections", JSON.stringify([{
    id:"shared", name:"Regional", model, isDefault:true, voiceConversation:true,
    nativeProtocols:["qwenRealtime"], duplexModels:{qwenRealtime:[model]},
  }])), old);
  await page.goto("/settings?tab=providers&duplex=setup");
  const panel = page.getByTestId("duplex-settings-panel");
  await expect(panel.getByTestId("duplex-workspace-hint")).toContainText(latest);
  await expect(panel.getByTestId("duplex-upgrade")).toHaveCount(0);
  await panel.getByRole("button", {name:"Dedicated voice key"}).click();
  await panel.locator('input[type="password"]').fill("fixture-key");
  const add = panel.getByRole("button", {name:"Add", exact:true});
  await expect(add).toBeEnabled();
  const workspace = panel.getByLabel("Workspace ID", {exact:true});
  await workspace.fill("ws-voice.cn-beijing.maas.aliyuncs.com.invalid");
  await expect(add).toBeDisabled();
  await expect(panel.getByRole("alert")).toContainText("region");
  await workspace.fill("ws-voice");
  await add.click();
  await expect.poll(() => page.evaluate(() => JSON.parse(sessionStorage.getItem("nexa-e2e-voice-endpoint") ?? "null"))).toEqual({
    protocol:"qwenRealtime", baseUrl:"https://ws-voice.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
  });
  const model = panel.getByLabel("Live model");
  await expect(model).toHaveAttribute("data-value", latest);
  await expect(panel.getByTestId("duplex-workspace-hint")).toHaveCount(0);
  await selectControl(model, old);
  await panel.getByRole("button", {name:"Save", exact:true}).click();
  await expect(panel.getByRole("status")).toHaveText("Voice settings saved");
  await page.reload();
  await expect(model).toHaveAttribute("data-value", old);
  await panel.getByTestId("duplex-upgrade").getByRole("button").click();
  await expect(model).toHaveAttribute("data-value", latest);
  await panel.getByRole("button", {name:"Save", exact:true}).click();
  await expect(panel.getByRole("status")).toHaveText("Voice settings saved");
  await page.reload();
  await expect(model).toHaveAttribute("data-value", latest);
});

test("Qwen Audio Live saves its regional workspace and foreground model", async ({ page }) => {
  await page.goto("/settings?tab=providers&duplex=setup");
  const panel = page.getByTestId("duplex-settings-panel");
  await selectControl(panel.getByLabel("Voice provider"), "qwenAudioLive");
  await panel.getByRole("button", {name:"Dedicated voice key"}).click();
  await panel.locator('input[type="password"]').fill("fixture-key");
  const add = panel.getByRole("button", {name:"Add", exact:true});
  await expect(add).toBeDisabled();
  await selectControl(panel.getByLabel("Qwen workspace endpoint"), "singapore");
  await panel.getByLabel("Workspace ID").fill("ws-voice");
  await add.click();
  await expect.poll(() => page.evaluate(() => JSON.parse(sessionStorage.getItem("nexa-e2e-voice-endpoint") ?? "null"))).toEqual({
    protocol:"qwenAudioLive", baseUrl:"https://ws-voice.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1",
  });
  await expect(panel.getByLabel("Live model")).toHaveAttribute("data-value", "qwen-audio-4.0-realtime-preview");
  await selectControl(panel.getByLabel("Live model"), "qwen-audio-4-live");
  await expect(panel.getByText("Audio only", {exact:true})).toBeVisible();
  await panel.getByRole("button", {name:"Save", exact:true}).click();
  await page.reload();
  await expect(panel.getByLabel("Voice provider")).toHaveAttribute("data-value", "qwenAudioLive");
  await expect(panel.getByLabel("Live model")).toHaveAttribute("data-value", "qwen-audio-4-live");
});

test("media settings expose truthful policies and keep microphone controls with voice input", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "Media Processing" }).click();

  const videoSection = page
    .getByRole("heading", { name: "Video Analysis" })
    .locator("xpath=ancestor::section");
  await videoSection.locator("button").first().click();
  await expect(videoSection.getByText("Transcription source")).toBeVisible();
  await expect(videoSection.getByText("Failure policy")).toBeVisible();
  await expect(videoSection.getByText("GPU Acceleration")).toHaveCount(0);
  await expect(videoSection.getByText("Beam Search Width")).toHaveCount(0);
  await expect(videoSection.getByText("Microphone", { exact: true })).toHaveCount(0);

  await page.getByRole("tab", { name: "AI Providers" }).click();
  const speechInput = page.getByTestId("speech-to-text-settings-panel");
  await speechInput.locator("button").first().click();
  await expect(speechInput.getByText("Voice Input", { exact: true })).toBeVisible();
  await expect(speechInput.getByText("Runtime not ready")).toBeVisible();
});

test("settings applies a managed model root and exposes OCR deletion", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "Data & Privacy", exact: true }).click();

  const rootInput = page.getByRole("textbox", { name: "Local model storage" });
  await expect(rootInput).toHaveValue("C:\\Users\\Test\\.nexa\\models");
  await rootInput.fill("D:\\NexaModels");
  await page.getByRole("button", { name: "Consolidate and use" }).click();

  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedAppConfig?: { localModelRoot?: string } }
  ).__savedAppConfig?.localModelRoot)).toBe("D:\\NexaModels");
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedOcrConfig?: { modelPath?: string } }
  ).__savedOcrConfig?.modelPath)).toBe("D:\\NexaModels\\paddleocr");
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedVideoConfig?: { modelPath?: string } }
  ).__savedVideoConfig?.modelPath)).toBe("D:\\NexaModels\\whisper");

  await page.getByRole("button", { name: "Consolidate to default" }).click();
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedAppConfig?: { localModelRoot?: string } }
  ).__savedAppConfig?.localModelRoot)).toBe("C:\\Users\\Test\\.nexa\\models");
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedVideoConfig?: { modelPath?: string } }
  ).__savedVideoConfig?.modelPath)).toBe("C:\\Users\\Test\\.nexa\\models\\whisper");

  await page.getByRole("tab", { name: "Models & Embedding", exact: true }).click();
  await page.getByRole("button", { name: /^Models Manage AI models/ }).click();
  const ocrCard = page.getByRole("heading", { name: "OCR Model" }).locator("xpath=../../..");
  await ocrCard.getByRole("button", { name: "Delete model" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __ocrDeleted?: boolean }
  ).__ocrDeleted)).toBe(true);
});

test("settings discard leaves speech drafts unpersisted while keeping saved Whisper edits", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "Models & Embedding" }).click();
  await page.getByRole("button", { name: /^Models Manage AI models/ }).click();

  let whisperCard = page
    .getByRole("heading", { name: "Speech Recognition Model" })
    .locator("xpath=../../..");
  await whisperCard.getByRole("button", { name: "Expand" }).click();
  await selectControl(page.locator("#download-whisper-model"), "small");
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedVideoConfig?: { whisperModel?: string } }
  ).__savedVideoConfig?.whisperModel)).toBe("small");

  await page.getByRole("tab", { name: "AI Providers" }).click();
  const localTts = page.getByTestId("text-to-speech-settings-panel");
  await localTts.locator("button").first().click();
  await selectControl(localTts.locator("[data-nexa-select-trigger]:not(#image-generation-source)").first(), "sherpa-onnx");

  await page.getByRole("tab", { name: "Appearance" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Discard changes" }).click();
  await expect(page.getByRole("heading", { name: "Appearance", exact: true })).toBeVisible();

  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedAppConfig?: unknown }
  ).__savedAppConfig)).toBeUndefined();

  await page.getByRole("tab", { name: "Models & Embedding" }).click();
  await page.getByRole("button", { name: /^Models Manage AI models/ }).click();
  whisperCard = page
    .getByRole("heading", { name: "Speech Recognition Model" })
    .locator("xpath=../../..");
  await whisperCard.getByRole("button", { name: "Expand" }).click();
  await expect(page.locator("#download-whisper-model")).toHaveAttribute('data-value', "small");
});

test("appearance installs the backend-normalized theme draft only after explicit save", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("nexa-active-theme-v1", "dark"));
  await page.goto("/settings");

  const summary = page.getByTestId("theme-summary-card");
  await expect(summary).toContainText("Dark");
  await expect(page.getByTestId("theme-studio")).toHaveCount(0);

  await summary.getByRole("button", { name: "Customize theme" }).click();
  await expect(page.getByRole("tab", { name: "Theme", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByTestId("theme-studio")).toBeVisible();
  await expect(page.getByRole("button", { name: "Advanced colors" })).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("button", { name: "Background & effects" })).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("button", { name: "Import & export" })).toHaveAttribute("aria-expanded", "false");

  const requestedDescription = `calm moonlit ocean with cyan glass ${"and quiet stars ".repeat(40)}`;
  const normalizedDescription = requestedDescription.slice(0, 500);
  await page.getByPlaceholder(/calm moonlit ocean/i).fill(requestedDescription);
  await page.getByRole("button", { name: "Generate theme draft" }).click();
  await expect(page.getByLabel("Name")).toHaveValue("Generated Ocean");
  await expect(page.getByTestId("theme-preview-thinking-text")).toHaveCSS("color", "rgb(125, 211, 252)");
  await expect(page.getByTestId("theme-preview-reply-text")).toHaveCSS("color", "rgb(254, 243, 199)");
  await page.getByRole("button", { name: "Panel styles" }).click();
  await page.getByRole("group", { name: "Navigation rail" }).getByLabel("Background").fill("rgba(8, 19, 31, 0.92)");
  await expect.poll(() => page.evaluate(() => (
    JSON.parse(localStorage.getItem("nexa-theme-resource-plugins-v2") ?? "[]") as unknown[]
  ).length)).toBe(0);

  await page.getByRole("button", { name: "Generate matching image" }).click();
  await page.getByRole("button", { name: "Save and apply" }).click();
  await expect.poll(() => page.evaluate(() => {
    const stored = JSON.parse(localStorage.getItem("nexa-theme-resource-plugins-v2") ?? "[]") as Array<{
      id?: string;
      description?: string;
      theme?: { background?: { assetId?: string }; components?: { rail?: { background?: string } } };
    }>;
    return stored[0];
  })).toEqual(expect.objectContaining({
    id: "theme-generated-ocean",
    description: normalizedDescription,
    theme: expect.objectContaining({
      background: expect.objectContaining({ assetId: "a".repeat(64) }),
      components: expect.objectContaining({
        rail: expect.objectContaining({ background: "rgba(8, 19, 31, 0.92)" }),
      }),
    }),
  }));

  await page.evaluate(() => localStorage.setItem("nexa-test-reject-appearance", "true"));
  await page.getByLabel("Name").fill("Rejected Update");
  await page.getByRole("button", { name: "Save and apply" }).click();
  await expect.poll(() => page.evaluate(() => {
    const stored = JSON.parse(localStorage.getItem("nexa-theme-resource-plugins-v2") ?? "[]") as Array<{ name?: string }>;
    return { name: stored[0]?.name, active: localStorage.getItem("nexa-active-theme-v1") };
  })).toEqual({ name: "Generated Ocean", active: "theme-generated-ocean" });
});

test('web search settings link only the saved account ID and detach after an endpoint edit', async ({ page }) => {
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'Extensions', exact: true }).click();
  const section = page.locator('section').filter({ has: page.getByRole('heading', { name: 'Web search', exact: true }) });
  await section.getByRole('button').first().click();
  const bailian = section.getByTestId('web-search-source-bailian');
  await bailian.getByRole('button', { name: 'Expand: Alibaba Cloud Model Studio Search', exact: true }).click();
  const account = bailian.getByRole('combobox', { name: 'Saved connection', exact: true });
  await expect(account).toBeVisible();
  await selectControl(bailian.getByRole('combobox', { name: /Alibaba Cloud Model Studio Search:/ }), 'enabled');
  await expectNexaValue(account, 'cfg-qwen');
  await expect(bailian.locator('input[type="password"]')).toHaveValue('');
  const save = section.getByRole('button', { name: 'Save', exact: true });
  const saved = () => page.evaluate(() => (window as any).__savedAppConfig?.webSearch?.customProviders.find((row: any) => row.preset === 'bailian'));
  await save.click();
  await expect.poll(saved).toMatchObject({ enabled: true, connectionId: 'cfg-qwen', apiKey: '' });
  await bailian.getByLabel('Instance URL').fill('https://proxy.example/search');
  await expectNexaValue(account, 'manual');
  await save.click();
  await expect.poll(saved).toMatchObject({ connectionId: null, apiKey: '', baseUrl: 'https://proxy.example/search' });
});

test("web search settings keep model-native search distinct and persist sortable source priority", async ({ page }, testInfo) => {
  test.setTimeout(90_000);
  await page.goto("/settings");
  await page.getByRole("tab", { name: "Extensions", exact: true }).click();

  const section = page.locator("section").filter({
    has: page.getByRole("heading", { name: "Web search", exact: true }),
  });
  await section.getByRole("button").first().click();

  const support = section.getByTestId("provider-native-search-support");
  await expect(support).toContainText("OpenAI");
  await expect(support).toContainText("xAI");
  await expect(support).toContainText("OpenRouter");
  await expect(support.getByTestId('native-search-source-google')).toContainText('Google Search grounding');
  await expect(support.getByTestId('native-search-source-vertex')).toContainText('Google Search grounding');
  await expect(support).toContainText('current chat model');
  await expect(support.getByRole('combobox')).toHaveCount(1);

  const engineField = section.locator("label").filter({ hasText: "Provider-native engine" });
  await selectControl(engineField.locator("[data-nexa-select-trigger]:not(#image-generation-source)"), "exa");
  await selectControl(section.getByRole('combobox', { name: 'Search execution', exact: true }), 'hybrid');
  await selectControl(section.getByRole('combobox', { name: 'Provider priority', exact: true }), 'custom_first');

  const sources = section.getByTestId('web-search-sources');
  const rows = sources.locator(':scope > [data-testid^="web-search-source-"]');
  await expect(rows).toHaveCount(7);
  const bailian = sources.getByTestId('web-search-source-bailian');
  await bailian.getByRole('button', { name: 'Expand: Alibaba Cloud Model Studio Search', exact: true }).click();
  await expect(bailian.getByLabel('Instance URL')).toHaveValue('https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation');
  await expect(bailian).toContainText('qwen3.5-flash');
  await bailian.getByRole('button', { name: 'Collapse: Alibaba Cloud Model Studio Search', exact: true }).click();
  await expect(sources.locator('input[type="number"]')).toHaveCount(0);
  const brave = sources.getByTestId('web-search-source-brave');
  await expect(brave.locator('input')).toHaveCount(0);
  await selectControl(brave.getByRole('combobox'), 'enabled');
  await brave.getByRole('button', { name: 'Expand: Brave Search API', exact: true }).click();
  await brave.getByLabel('API key', { exact: true }).fill('brave-search-test-key');
  await expect(brave.getByLabel('Instance URL')).toHaveValue('https://api.search.brave.com/res/v1/web/search');
  await brave.getByRole('button', { name: 'Collapse: Brave Search API', exact: true }).click();

  const braveHandle = brave.getByRole('button', { name: 'Reorder Brave Search API', exact: true });
  await braveHandle.focus();
  await page.keyboard.press('Space');
  await expect(braveHandle).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.press('ArrowDown');
  await expect(section.getByRole('status')).toContainText('over droppable area deepseek');
  await page.keyboard.press('Space');
  await expect(rows.first()).toHaveAttribute('data-testid', 'web-search-source-deepseek');
  await expect(rows.nth(1)).toHaveAttribute('data-testid', 'web-search-source-brave');

  const tavilyHandle = sources.getByRole('button', { name: 'Reorder Tavily Search', exact: true });
  await tavilyHandle.scrollIntoViewIfNeeded();
  const start = await tavilyHandle.boundingBox();
  const target = await sources.getByRole('button', { name: 'Reorder DeepSeek Search & Fetch', exact: true }).boundingBox();
  expect(start).not.toBeNull();
  expect(target).not.toBeNull();
  await page.mouse.move(start!.x + start!.width / 2, start!.y + start!.height / 2);
  await page.mouse.down();
  await page.mouse.move(start!.x + start!.width / 2, start!.y + start!.height / 2 - 8);
  await page.mouse.move(target!.x + target!.width / 2, target!.y + target!.height / 2, { steps: 8 });
  await page.mouse.up();
  await expect(rows.first()).toHaveAttribute('data-testid', 'web-search-source-tavily');
  await section.locator('summary').filter({ hasText: 'Advanced Settings' }).click();
  await selectControl(section.getByRole('combobox', { name: 'Reranker', exact: true }), 'research');
  await section.getByRole("button", { name: "Save", exact: true }).click();

  await expect.poll(() => page.evaluate(() => {
    const saved = (window as unknown as {
      __savedAppConfig?: { webSearch?: { customProviders: Array<{ priority: number }> } };
    }).__savedAppConfig?.webSearch;
    return saved ? { ...saved, customProviders: [...saved.customProviders].sort((left, right) => left.priority - right.priority) } : null;
  })).toMatchObject({
    executionMode: 'hybrid', providerMode: 'custom_first', providerNativeEngine: 'exa', reranker: 'research',
    customProviders: [
      { preset: 'tavily', priority: 1 },
      { preset: 'deepseek', priority: 2 },
      { preset: 'brave', priority: 3, enabled: true, apiKey: 'brave-search-test-key', baseUrl: 'https://api.search.brave.com/res/v1/web/search' },
      { preset: 'anysearch', priority: 4 },
      { preset: 'serpapi_google', priority: 5 },
      { preset: 'searxng', priority: 6 },
      { preset: 'bailian', priority: 7, enabled: false },
    ],
  });
  await page.reload();
  await page.getByRole('tab', { name: 'Extensions', exact: true }).click();
  await section.getByRole('button').first().click();
  await expect.poll(() => rows.evaluateAll(elements => elements.map(element => element.getAttribute('data-testid')))).toEqual([
    'web-search-source-tavily', 'web-search-source-deepseek', 'web-search-source-brave',
    'web-search-source-anysearch', 'web-search-source-serpapi_google', 'web-search-source-searxng', 'web-search-source-bailian',
  ]);
  await expectNexaValue(section.getByRole('combobox', { name: 'Search execution', exact: true }), 'hybrid');
  await expectNexaValue(section.getByRole('combobox', { name: 'Provider-native engine', exact: true }), 'exa');
  await expectNexaValue(brave.getByRole('combobox'), 'enabled');
  await brave.getByRole('button', { name: 'Expand: Brave Search API', exact: true }).click();
  await expect(brave.getByLabel('API key', { exact: true })).toHaveValue('brave-search-test-key');
  await brave.getByRole('button', { name: 'Collapse: Brave Search API', exact: true }).click();
  await section.getByRole('combobox', { name: 'Search execution', exact: true }).scrollIntoViewIfNeeded();
  await page.screenshot({ path: testInfo.outputPath('search-settings-desktop.png') });
  await page.setViewportSize({ width: 480, height: 900 });
  await expect.poll(() => section.evaluate(element => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(1);
  await sources.scrollIntoViewIfNeeded();
  const save = section.getByRole('button', { name: 'Save', exact: true });
  await save.evaluate(button => button.scrollIntoView({ block: 'end' }));
  await expect.poll(() => save.evaluate(button => {
    const rect = button.getBoundingClientRect();
    return [rect.left + 4, rect.right - 4].every(x => [rect.top + 4, rect.bottom - 4].every(y => {
      const hit = document.elementFromPoint(x, y);
      return hit === button || (hit !== null && button.contains(hit));
    }));
  })).toBe(true);
  await save.click();
  await page.screenshot({ path: testInfo.outputPath('search-settings-narrow.png') });
  await selectControl(section.getByRole('combobox', { name: 'Search execution', exact: true }), 'nexaRouter');
  await page.evaluate(() => localStorage.setItem('fail-app-config-read', '1'));
  const category = page.getByRole('combobox', { name: 'Settings', exact: true });
  await category.selectOption({ label: 'Appearance' });
  await page.getByRole('dialog').getByRole('button', { name: 'Discard changes', exact: true }).click();
  await expect(page.getByTestId('app-config-load-error')).toBeVisible();
  await expectNexaValue(section.getByRole('combobox', { name: 'Search execution', exact: true }), 'nexaRouter');
  await page.evaluate(() => localStorage.removeItem('fail-app-config-read'));
  await page.getByRole('dialog').getByRole('button', { name: 'Discard changes', exact: true }).click();
  await expect(category).toHaveValue('appearance');
  await expect(page.getByRole('tabpanel', { name: 'Appearance', exact: true })).toBeVisible();
  await category.selectOption({ label: 'Extensions' });
  await section.getByRole('button').first().click();
  await expectNexaValue(section.getByRole('combobox', { name: 'Search execution', exact: true }), 'hybrid');
});

test("Theme Studio isolates a dark draft from the active light palette", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("nexa-active-theme-v1", "light");
    localStorage.setItem("nexa-theme", "light");
  });
  await page.goto("/settings");
  await page.getByTestId("theme-summary-card").getByRole("button", { name: "Customize theme" }).click();

  const previewSurface2 = await page.getByTestId("theme-live-preview").evaluate((element) => (
    getComputedStyle(element).getPropertyValue("--color-surface-2").trim().toLowerCase()
  ));
  expect(previewSurface2).toBe("#1a1a25");
});

test("settings offers Qwen key reuse plus Jina and Mistral embedding presets", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "Models & Embedding" }).click();

  const section = page.locator("section").filter({
    has: page.getByRole("heading", { name: "Embedding Configuration" }),
  });
  await section.getByRole("button", { name: "Online API", exact: true }).click();

  const selects = section.locator("[data-nexa-select-trigger]:not(#image-generation-source)");
  await selectControl(selects.nth(0), "alibaba-model-studio-cn");
  await selectControl(selects.nth(1), "text-embedding-v4");
  await expectNexaValue(selects.nth(1), "text-embedding-v4");
  await expectNexaValue(section.getByRole('combobox', { name: 'Vector dimensions' }), '1024');
  await expect(section.getByTestId("shared-credential-notice")).toHaveAttribute("data-state", "reusing");
  await section.getByRole("button", { name: "Save Config" }).click();
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { __savedEmbedConfig?: { apiKey?: string; apiModel?: string } }
  ).__savedEmbedConfig)).toEqual(expect.objectContaining({
    apiKey: "sk-qwen-demo",
    apiModel: "text-embedding-v4",
  }));

  await selectControl(selects.nth(0), "jina");
  await selectControl(selects.nth(1), "jina-embeddings-v5-text-small");
  await expectNexaValue(selects.nth(1), "jina-embeddings-v5-text-small");
  await expect(section.getByRole("spinbutton")).toHaveValue("1024");
  await expect(section.getByRole("spinbutton")).toBeEnabled();
  await expect(section.getByRole("spinbutton")).toHaveAttribute('min', '32');
  await expect(section.locator('[title="Jina AI"] > span')).toHaveAttribute(
    "style",
    /provider-icons\/jina\.svg/,
  );
  await selectControl(selects.nth(1), "jina-embeddings-v5.1-omni-nano");
  await expect(section.getByRole("spinbutton")).toHaveValue("768");
  await expect(section.getByRole("spinbutton")).toHaveAttribute("max", "768");

  await selectControl(selects.nth(0), "mistral");
  await selectControl(selects.nth(1), "mistral-embed");
  await expectNexaValue(selects.nth(1), "mistral-embed");
  await expect(section.getByRole("spinbutton")).toHaveValue("1024");
});

test("dream theme is decorative and quieter away from home", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("nexa-theme", "dream"));

  await page.goto("/settings");
  const appearanceHeading = page.getByRole("heading", { name: "Appearance", exact: true });
  await expect(appearanceHeading).toBeVisible();
  const shell = page.locator('[data-app-area]');
  const workspace = page.locator('[data-theme-surface="workspace"]');
  await shell.evaluate((element) => element.setAttribute('data-app-area', 'home'));
  const homeBackdrop = shell.locator('.app-theme-backdrop');
  await expect(homeBackdrop).toHaveCSS('pointer-events', 'none');
  await expect(homeBackdrop).toHaveCSS('opacity', '0.92');
  expect(await backgroundAlpha(workspace)).toBe(0);
  await page.screenshot({ path: 'test-results/dream-home.png', fullPage: true });

  await shell.evaluate((element) => element.setAttribute('data-app-area', 'task'));
  await expect(shell.locator('.app-theme-backdrop')).toHaveCSS('opacity', '0.72');
  const appearancePanel = appearanceHeading.locator('xpath=ancestor::section[1]');
  const appearancePanelAlpha = await backgroundAlpha(appearancePanel);
  expect(appearancePanelAlpha).toBeGreaterThanOrEqual(0.62);
  expect(appearancePanelAlpha).toBeLessThanOrEqual(0.78);
  await page.screenshot({ path: 'test-results/dream-settings.png', fullPage: true });

  const cdpSession = await page.context().newCDPSession(page);
  await cdpSession.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-transparency", value: "reduce" }],
  });
  await expect(homeBackdrop).toBeHidden();
  expect(await backgroundAlpha(workspace)).toBe(1);
  await expect(workspace).toHaveCSS("backdrop-filter", "none");
  await expect(workspace).not.toHaveCSS("background-color", "rgb(255, 255, 255)");
  await cdpSession.send("Emulation.setEmulatedMedia", { features: [] });
  await cdpSession.detach();
});

test("custom wallpaper appearances cover every workspace surface without sacrificing chat readability", async ({ page }) => {
  await page.addInitScript(() => {
    const plugin = {
      manifestVersion: 2,
      kind: "theme-resource",
      id: "wallpaper-coverage",
      name: "Wallpaper Coverage",
      theme: {
        baseTheme: "light",
        mode: "light",
        colors: {
          surface0: "#f6eee8",
          surface1: "#fff8f2",
          surface2: "#f4ded2",
          surface3: "#ead0c2",
          surface4: "#dfbca9",
          textPrimary: "#251913",
          textSecondary: "#59443a",
          textTertiary: "#786056",
          accent: "#c85d2e",
        },
        effects: { surfaceOpacity: 0.72, glassBlur: 18 },
        typography: {},
        motion: {},
        brand: {},
        content: {},
        components: {},
        background: {
          kind: "gradient",
          value: "linear-gradient(135deg, #4f2418, #e09158)",
          opacity: 1,
          dim: 0.18,
          overlayColor: "#1f100b",
        },
      },
    };
    localStorage.setItem("nexa-theme-resource-plugins-v2", JSON.stringify([plugin]));
    localStorage.setItem("nexa-active-theme-v1", plugin.id);
    localStorage.setItem("nexa-e2e-recent-queries", JSON.stringify([{
      id: "recent-wallpaper-query",
      queryText: "wallpaper surface roles",
      resultCount: 3,
      searchTimeMs: 12,
      createdAt: "2026-08-19T00:00:00Z",
    }]));
    localStorage.setItem("nexa-e2e-skill-change-proposals", JSON.stringify([{
      id: "proposal-surface-review",
      action: "create",
      skillId: null,
      name: "Surface Review",
      description: "Dialog readability regression fixture",
      content: "# Surface Review",
      resourceBundle: [],
      rationale: "Keep overlays separate from wallpaper panels.",
      warnings: [],
      status: "pending",
      conversationId: null,
      source: "manual",
      confidence: 0.9,
      evidence: null,
      createdAt: "2026-08-19T00:00:00Z",
      updatedAt: "2026-08-19T00:00:00Z",
      appliedAt: null,
      rejectedAt: null,
    }]));
  });

  await page.goto("/settings");
  await expect(page.locator("html")).toHaveAttribute("data-custom-theme", "true");
  await expect(page.locator(".app-theme-backdrop")).toBeVisible();
  const settingsPage = page.getByTestId("settings-page");
  await expect(settingsPage).toBeVisible();

  const settingsContent = page.locator("main");
  const rail = page.getByTestId("app-navigation-rail");
  const titlebar = page.getByTestId("app-titlebar");
  const backdropBounds = await page.locator(".app-theme-backdrop").boundingBox();
  const frameBounds = await page.locator(".app-window-frame").boundingBox();
  expect(backdropBounds).not.toBeNull();
  expect(frameBounds).not.toBeNull();
  expect(backdropBounds!.x).toBeLessThanOrEqual(frameBounds!.x);
  expect(backdropBounds!.y).toBeLessThanOrEqual(frameBounds!.y);
  expect(backdropBounds!.x + backdropBounds!.width).toBeGreaterThanOrEqual(frameBounds!.x + frameBounds!.width);
  expect(backdropBounds!.y + backdropBounds!.height).toBeGreaterThanOrEqual(frameBounds!.y + frameBounds!.height);
  const surfaceAlphas = {
    settingsContent: await backgroundAlpha(settingsContent),
    settingsHeader: await backgroundAlpha(page.getByTestId("settings-page-header")),
    settingsPanel: await backgroundAlpha(
      page.getByRole("heading", { name: "Appearance", exact: true }).locator('xpath=ancestor::section[1]'),
    ),
    rail: await backgroundAlpha(rail),
    titlebar: await backgroundAlpha(titlebar),
    searchPage: 0,
    sourcesPage: 0,
    knowledgePage: 0,
    taskPage: 0,
    workflowPage: 0,
    chatSidebar: 0,
    chatContent: 0,
  };

  for (const tabName of [
    "Appearance",
    "Theme",
    "Models & Embedding",
    "AI Providers",
    "AI Usage",
    "Media Processing",
    "Data & Privacy",
    "Extensions",
  ]) {
    await page.getByRole("tab", { name: tabName, exact: true }).click();
    await expect.poll(() => largeOpaqueSurfaceClasses(settingsPage)).toEqual([]);
    if (tabName === "Extensions") {
      const skillsSection = page.locator("section").filter({
        has: page.getByRole("heading", { name: "Skills", exact: true }),
      });
      await skillsSection.getByRole("button").first().click();
      await skillsSection.getByRole("button", { name: "Preview", exact: true }).click();
      const dialog = page.getByRole("dialog", { name: "Surface Review" });
      await expect(dialog).toBeVisible();
      expect(await backgroundAlpha(dialog)).toBe(1);
      await dialog.getByRole("button", { name: "Close", exact: true }).click();
    }
  }
  await page.getByRole("tab", { name: "Appearance", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Appearance", exact: true })).toBeVisible();
  const nestedAppearancePanel = settingsPage
    .locator('[data-theme-surface="panel"] [data-theme-surface="panel"]')
    .first();
  await expect(nestedAppearancePanel).toBeVisible();
  const nestedPanelBlurOwners = await nestedAppearancePanel.evaluate((target) => {
    const owners: string[] = [];
    let element: Element | null = target;
    while (element) {
      const style = getComputedStyle(element);
      const filter = style.backdropFilter
        || style.getPropertyValue("-webkit-backdrop-filter")
        || "none";
      if (filter !== "none") owners.push(filter);
      element = element.parentElement;
    }
    return owners;
  });
  expect(nestedPanelBlurOwners).toEqual(["blur(18px)"]);
  await page.screenshot({ path: 'test-results/custom-wallpaper-settings.png', fullPage: true });

  await page.goto("/");
  const routeSurface = page.locator("main[data-theme-surface]").first();
  await expect(routeSurface).toHaveAttribute("data-theme-surface", "content");
  await expect(routeSurface).toHaveAttribute("data-theme-unified-canvas", "true");
  surfaceAlphas.searchPage = await backgroundAlpha(routeSurface);
  await page.getByRole("textbox").first().focus();
  const recentQueryDropdown = page.getByTestId("recent-query-dropdown");
  await expect(recentQueryDropdown).toBeVisible();
  expect(await backgroundAlpha(recentQueryDropdown)).toBe(1);
  await page.keyboard.press("Escape");
  const searchEmptyState = page.locator('[data-theme-unified-canvas="true"] [data-theme-component="card"]').first();
  await expect(searchEmptyState).toBeVisible();
  expect(await backgroundAlpha(searchEmptyState)).toBe(0);
  await page.screenshot({ path: 'test-results/custom-wallpaper-search.png', fullPage: true });

  await page.goto("/sources");
  await expect(routeSurface).toHaveAttribute("data-theme-surface", "content");
  await expect(routeSurface).toHaveAttribute("data-theme-unified-canvas", "true");
  await expect(page.getByRole("heading", { name: "Source Management", exact: true })).toBeVisible();
  surfaceAlphas.sourcesPage = await backgroundAlpha(routeSurface);
  const sourcesEmptyState = page.locator('[data-theme-unified-canvas="true"] [data-theme-component="card"]').first();
  await expect(sourcesEmptyState).toBeVisible();
  expect(await backgroundAlpha(sourcesEmptyState)).toBe(0);
  await page.screenshot({ path: 'test-results/custom-wallpaper-sources.png', fullPage: true });

  await page.goto("/knowledge");
  await expect(routeSurface).toHaveAttribute("data-theme-surface", "content");
  await expect(routeSurface).toHaveAttribute("data-theme-unified-canvas", "true");
  await expect(page.getByRole("heading", { name: "Knowledge", exact: true })).toBeVisible();
  surfaceAlphas.knowledgePage = await backgroundAlpha(routeSurface);
  await page.screenshot({ path: 'test-results/custom-wallpaper-knowledge.png', fullPage: true });

  await page.goto("/tasks");
  await expect(routeSurface).toHaveAttribute("data-theme-surface", "page");
  surfaceAlphas.taskPage = await backgroundAlpha(routeSurface);
  const refreshTasks = page.getByRole("button", { name: "Refresh", exact: true });
  await expect(refreshTasks).toBeVisible();
  const refreshRestingBackground = await refreshTasks.evaluate(
    (element) => getComputedStyle(element).backgroundColor,
  );
  await refreshTasks.hover();
  await expect.poll(() => refreshTasks.evaluate(
    (element) => getComputedStyle(element).backgroundColor,
  ))
    .not.toBe(refreshRestingBackground);

  await page.goto("/workflows");
  await expect(routeSurface).toHaveAttribute("data-theme-surface", "page");
  const workflowSurface = page.locator("main .min-h-full.bg-surface-0").first();
  await expect(workflowSurface).toBeVisible();
  surfaceAlphas.workflowPage = await backgroundAlpha(workflowSurface);

  await page.goto("/chat");
  const chatSidebar = page.getByTestId("chat-history-sidebar").locator('[data-theme-surface="chrome"]').first();
  const chatContent = page.getByTestId("chat-reading-surface");
  const chatWorkspace = page.getByTestId("chat-workspace-surface");
  await expect(chatSidebar).toBeVisible();
  await expect(page.getByTestId("chat-input")).toHaveAttribute("data-placement", "center");
  await expect(chatContent).toHaveCSS("backdrop-filter", "none");
  await expect(chatWorkspace).toHaveCSS("backdrop-filter", "blur(18px)");
  surfaceAlphas.chatSidebar = await backgroundAlpha(chatSidebar);
  surfaceAlphas.chatContent = await backgroundAlpha(chatWorkspace);

  expect(surfaceAlphas).toEqual({
    settingsContent: 0,
    settingsHeader: 0.72,
    settingsPanel: 0.72,
    rail: 0.72,
    titlebar: 0.72,
    searchPage: 0.82,
    sourcesPage: 0.82,
    knowledgePage: 0.82,
    taskPage: 0,
    workflowPage: 0,
    chatSidebar: 0.72,
    chatContent: 0.82,
  });
});

test("extensions exposes one user-owned .nexa home and reloads registered skill files", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "Extensions", exact: true }).click();

  const extensionHome = page.getByTestId("user-extension-home");
  await expect(extensionHome).toContainText("Nexa extension home");
  await expect(extensionHome).toContainText("C:\\Users\\Test\\.nexa");
  await extensionHome.getByRole("button", { name: "Open folder", exact: true }).click();
  await expect.poll(() => page.evaluate(() => localStorage.getItem("e2e-opened-mcp-config")))
    .toBe("C:\\Users\\Test\\.nexa");
  await extensionHome.getByRole("button", { name: "Reload skill files", exact: true }).click();
  await expect.poll(() => page.evaluate(() => localStorage.getItem("e2e-user-skill-files-reloaded")))
    .toBe("1");
});

test("extensions exposes a user-owned MCP JSON workflow", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("e2e-mcp-reload-race", "1"));
  await page.goto("/settings");
  await page.getByRole("tab", { name: "Extensions", exact: true }).click();

  const mcpSection = page.locator("section").filter({
    has: page.getByRole("heading", { name: "MCP Connectors", exact: true }),
  });
  await mcpSection.getByRole("button").first().click();
  await expect(mcpSection.getByText(/\.nexa\\connectors\\mcp\.json/)).toBeVisible();
  await expect(mcpSection.getByRole("button", { name: "Open JSON", exact: true })).toBeVisible();
  await expect(mcpSection.getByRole("button", { name: "Reload JSON", exact: true })).toBeVisible();

  await expect.poll(() => page.evaluate(() => localStorage.getItem("e2e-mcp-list-tools-calls")))
    .toBe("1");

  await mcpSection.getByRole("button", { name: "Open JSON", exact: true }).click();
  await expect.poll(() => page.evaluate(() => localStorage.getItem("e2e-opened-mcp-config")))
    .toContain(".nexa\\connectors\\mcp.json");
  await mcpSection.getByRole("button", { name: "Reload JSON", exact: true }).click();
  await expect.poll(() => page.evaluate(() => localStorage.getItem("e2e-mcp-config-reloaded")))
    .toBe("1");
  await page.waitForTimeout(400);
  expect(await page.evaluate(() => localStorage.getItem("e2e-mcp-list-tools-calls"))).toBe("1");
});

test("custom appearances without a visual background keep the ordinary opaque shell", async ({ page }) => {
  await page.addInitScript(() => {
    const plugin = {
      manifestVersion: 2,
      kind: "theme-resource",
      id: "palette-only",
      name: "Palette Only",
      theme: {
        baseTheme: "dark",
        mode: "dark",
        colors: { accent: "#22c55e" },
        effects: { surfaceOpacity: 0.35, glassBlur: 24 },
        typography: {},
        motion: {},
        brand: {},
        content: {},
        components: {
          header: { background: "rgba(20, 32, 45, 0.74)" },
          card: { background: "rgba(32, 48, 64, 0.66)" },
        },
        background: { kind: "none" },
      },
    };
    localStorage.setItem("nexa-theme-resource-plugins-v2", JSON.stringify([plugin]));
    localStorage.setItem("nexa-active-theme-v1", plugin.id);
  });

  await page.goto("/settings");
  await expect(page.locator("html")).toHaveAttribute("data-theme-backdrop", "false");
  await expect(page.locator(".app-theme-backdrop")).toBeHidden();
  expect(await backgroundAlpha(page.getByTestId("app-navigation-rail"))).toBe(1);
  expect(await backgroundAlpha(page.getByTestId("app-titlebar"))).toBe(0.74);
  const appearancePanel = page.getByRole("heading", { name: "Appearance", exact: true })
    .locator("xpath=ancestor::section[1]");
  expect(await backgroundAlpha(appearancePanel)).toBe(0.66);
  await expect(appearancePanel).toHaveCSS("backdrop-filter", "none");
});

for (const runtime of ["GitHub Copilot", "ChatGPT / Codex"]) {
  test(`settings saves ${runtime} as an explicitly added usable model configuration`, async ({ page }) => {
    await page.goto("/settings");
    await page.getByRole("tab", { name: "AI Providers" }).click();
    await page.getByRole("button", { name: "Add Provider" }).click();
    await page.getByRole("tab", { name: "External agents", exact: true }).click();
    await page.locator(`[data-provider-preset-id="${runtime === 'GitHub Copilot' ? 'github-copilot' : 'openai-codex'}"]`).click();
    const form = page.getByTestId("subscription-agent-form");
    const model = runtime === "GitHub Copilot" ? "claude-sonnet-4.6" : "gpt-6";
    await expect(form.getByRole("combobox")).toHaveCount(0);
    await expect(form).toContainText("Choose the model and reasoning level in Chat");
    await expect(form.getByRole("button", { name: "Save", exact: true })).toBeEnabled();
    await form.getByRole("button", { name: "Save", exact: true }).click();
    await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAgentConfig?: unknown }).__savedAgentConfig)).toEqual(expect.objectContaining({
      provider: runtime === "GitHub Copilot" ? "github_copilot" : "openai_codex",
      model, apiKey: "", baseUrl: null,
    }));
  });
}

for (const provider of ["github_copilot", "openai_codex"]) {
  for (const offline of [false, true]) {
    test(`existing ${provider} can be renamed without replacing a retired model (offline=${offline})`, async ({ page }) => {
      await page.addInitScript(({ provider, offline }) => {
        localStorage.setItem("nexa-e2e-stale-subscription-provider", provider);
        if (offline) localStorage.setItem("nexa-e2e-subscription-models-fail", "1");
      }, { provider, offline });
      await page.goto("/settings");
      await page.getByRole("tab", { name: "AI Providers" }).click();
      await page.getByRole("tab", { name: "External agents", exact: true }).click();
      await page.getByTitle("Edit").first().click();
      const form = page.getByTestId("subscription-agent-form");
      if (offline) await expect(form.getByRole("alert")).toContainText("catalog unavailable");
      await form.locator("input").last().fill("Renamed plan");
      await expect(form.getByRole("button", { name: "Save", exact: true })).toBeEnabled();
      await form.getByRole("button", { name: "Save", exact: true }).click();
      await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAgentConfig?: unknown }).__savedAgentConfig)).toMatchObject({
        provider, name: "Renamed plan", model: "retired-native-model", reasoningEffort: "high",
      });
    });
  }
}

test("subscription catalog failure invalidates stale models and prevents saving", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("tab", { name: "AI Providers" }).click();
  await page.getByRole("button", { name: "Add Provider" }).click();
  await page.getByRole("tab", { name: "External agents", exact: true }).click();
  await page.locator('[data-provider-preset-id="github-copilot"]').click();
  const form = page.getByTestId("subscription-agent-form");
  await expect(form.getByRole("button", { name: "Save", exact: true })).toBeEnabled();
  await page.evaluate(() => localStorage.setItem("nexa-e2e-subscription-models-fail", "1"));
  await form.getByRole("button", { name: "Refresh models", exact: true }).click();
  await expect(form.getByRole("alert")).toContainText("catalog unavailable");
  await expect(form.getByRole("button", { name: "Save", exact: true })).toBeDisabled();
});

test('WSL worker setup preserves the selected distribution and literal ACP arguments', async ({page},info)=>{
  await page.setViewportSize({width:680,height:860});
  await page.addInitScript(()=>Object.defineProperty(navigator,'platform',{value:'Win32',configurable:true}));
  await page.goto('/settings');
  await page.getByRole('combobox', {name:'Settings',exact:true}).selectOption({label:'AI Providers'});
  await page.getByRole('button',{name:'Add Provider',exact:true}).click();
  await page.getByRole('tab',{name:'External agents',exact:true}).click();
  await page.locator('[data-provider-preset-id="hermes"]').click();
  const form=page.getByTestId('external-agent-form');
  await form.locator('summary').filter({hasText:'Advanced'}).click();
  await form.getByTestId('acp-wsl-setup').click();
  await selectControl(form.getByTestId('acp-wsl-distro'),'Work Linux');
  await expect(form.getByTestId('acp-wsl-executable')).toHaveValue('hermes');
  await form.getByTestId('acp-wsl-args').fill('acp\n--label\nTest worker');
  await form.getByTestId('acp-wsl-apply').scrollIntoViewIfNeeded();
  await page.screenshot({path:info.outputPath('wsl-setup.png')});
  await form.getByTestId('acp-wsl-apply').click();
  const save=form.getByRole('button',{name:'Save',exact:true});
  await expect(save).toBeDisabled();
  await form.getByRole('button',{name:'Check connection',exact:true}).click();
  await save.click();
  await expect.poll(()=>page.evaluate(()=>JSON.parse(localStorage.getItem('nexa-e2e-acp-launch')??'null'))).toMatchObject({
    provider:'hermes',launch:{executable:'C:\\Windows\\System32\\wsl.exe',args:['--distribution','Work Linux','--exec','hermes','acp','--label','Test worker']},
  });
});

for (const [name, provider, presetId] of [
  ['Google Antigravity', 'acp_antigravity_acp', 'acp-antigravity-acp'],
  ['GitLab Duo', 'acp_gitlab_duo', 'acp-gitlab-duo'],
  ['Gemini CLI', 'gemini_cli', 'gemini-cli'], ['OpenCode', 'opencode', 'opencode'], ['Hermes Agent', 'hermes', 'hermes'],
  ['GitHub Copilot CLI', 'github_copilot_acp', 'copilot-acp'], ['Claude Code', 'claude_code_acp', 'claude-code-acp'],
  ['Codex CLI', 'codex_acp', 'codex-acp'], ['Qwen Code', 'qwen_code', 'qwen-code'], ['Goose', 'goose', 'goose'], ['Auggie', 'auggie', 'auggie'],
]) {
  test(`ACP external agent ${name} saves a verified launch separately from API credentials`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width: 680, height: 850 });
    await page.goto('/settings');
    await page.getByRole('combobox', { name: 'Settings', exact: true }).selectOption({ label: 'AI Providers' });
    await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
    await expect(page.locator(`[data-provider-preset-id="${presetId}"]`)).toHaveCount(0);
    await page.getByRole('tab', { name: 'External agents', exact: true }).click();
    await expect(page.locator('[data-provider-preset-id="openai"]')).toHaveCount(0);
    await page.locator(`[data-provider-preset-id="${presetId}"]`).click();
    const form = page.getByTestId('external-agent-form');
    await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
    if (!(await form.getByLabel('Working directory', { exact: true }).isVisible())) await form.locator('summary').filter({ hasText: 'Advanced' }).click();
    await form.getByLabel('Working directory', { exact: true }).fill('D:\\工作区\\Example');
    await form.getByRole('button', { name: /^(?:Download \/ check connection|Check connection)$/ }).click();
    await expect(form.getByRole('status')).toContainText('Inference has not been tested');
    await expect(form.getByRole('combobox', { name: 'Default Model', exact: true })).toHaveAttribute('data-value', 'vendor/native-model');
    await expect(form.getByRole('combobox', { name: 'Native reasoning', exact: true })).toHaveCount(0);
    await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await page.screenshot({ path: testInfo.outputPath('external-agent-settings-narrow.png') });
    await form.getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem('nexa-e2e-acp-launch') ?? 'null'))).toMatchObject({ provider, launch: { executable: null, workingDirectory: 'D:\\工作区\\Example', configOptions: {} } });
    await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAgentConfig?: unknown }).__savedAgentConfig)).toMatchObject({ provider, model: 'vendor/native-model', apiKey: '', baseUrl: null });
  });
}

test('ACP directory updates preserve the current release on failure and load new agents without a rebuild', async ({ page }) => {
  const presets = JSON.parse(readFileSync(new URL('../../../shared/external-agent-presets.json', import.meta.url), 'utf8'));
  const google = presets.find((preset: any) => preset.registryId === 'codex-acp');
  const future = { ...google, id: 'acp-future-agent', provider: 'acp_future_agent', name: 'Future directory agent', registryId: 'future-agent', registryVersion: '2.0.0', icon: '/provider-icons/agents/custom.svg' };
  const entries = [...presets, future].map((preset: any) => ({ preset: preset === google ? { ...preset, registryVersion: '1.3.0' } : preset, availableVersion: preset === google ? '1.4.0' : preset.registryVersion ?? null, updateAvailable: preset === google, fingerprint: preset.provider }));
  await page.addInitScript(snapshot => localStorage.setItem('nexa-e2e-acp-directory', JSON.stringify(snapshot)), { source: 'https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json', checkedAt: 1792000000, entries });
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
  await page.getByRole('tab', { name: 'External agents', exact: true }).click();
  await expect(page.locator('[data-provider-preset-id="acp-future-agent"]')).toBeVisible();
  await page.locator('[data-provider-preset-id="codex-acp"]').click();
  const form = page.getByTestId('external-agent-form');
  await expect(form).toContainText('Registry release · 1.3.0');
  await page.evaluate(() => localStorage.setItem('nexa-e2e-acp-update-fails', '1'));
  await form.getByRole('button', { name: 'Use 1.4.0', exact: true }).click();
  await expect(form.getByRole('alert')).toContainText('current release retained');
  await expect(form).toContainText('Registry release · 1.3.0');
  await page.evaluate(() => localStorage.removeItem('nexa-e2e-acp-update-fails'));
  await form.getByRole('button', { name: 'Use 1.4.0', exact: true }).click();
  await expect(form).toContainText('Registry release · 1.4.0');
  await expect(form.getByRole('button', { name: 'Use 1.4.0', exact: true })).toHaveCount(0);
  await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
  await page.evaluate(() => localStorage.setItem('nexa-e2e-acp-directory-offline', '1'));
  await form.getByRole('button', { name: 'Check agent updates', exact: true }).click();
  await expect(form).toContainText('cached agents remain available');
  await expect(form).toContainText('Registry release · 1.4.0');
});

test('ACP profiles can connect and save without a manual working directory', async ({ page }) => {
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
  await page.getByRole('tab', { name: 'External agents', exact: true }).click();
  await page.locator('[data-provider-preset-id="gemini-cli"]').click();
  const form = page.getByTestId('external-agent-form');
  await expect(form.getByRole('button', { name: /^(?:Download \/ check connection|Check connection)$/ })).toBeEnabled();
  await form.getByRole('button', { name: /^(?:Download \/ check connection|Check connection)$/ }).click();
  await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
  await form.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem('nexa-e2e-acp-launch') ?? 'null'))).toMatchObject({ launch: { workingDirectory: '' } });
});

test('registry agents and custom ACP profiles expose validated literal launch configuration', async ({ page }) => {
  await page.goto('/settings');
  await page.getByRole('tab',{name:'AI Providers',exact:true}).click();
  await page.getByRole('button',{name:'Add Provider',exact:true}).click();
  await page.getByRole('tab',{name:'External agents',exact:true}).click();
  for (const id of ['acp-pi-acp','acp-antigravity-acp','acp-kimi-code','acp-kiro','opencode','acp-cursor','acp-cline','acp-mistral-vibe','custom-acp']) {
    await expect(page.locator(`[data-provider-preset-id="${id}"]`)).toHaveCount(1);
  }
  for (const id of ['acp-kimi','acp-opencode-v2']) {
    await expect(page.locator(`[data-provider-preset-id="${id}"]`)).toHaveCount(0);
  }
  await page.locator('[data-provider-preset-id="acp-pi-acp"]').click();
  const form=page.getByTestId('external-agent-form');
  const presets = JSON.parse(readFileSync(new URL('../../../shared/external-agent-presets.json', import.meta.url), 'utf8'));
  const pi = presets.find((preset: { registryId?: string }) => preset.registryId === 'pi-acp');
  await expect(form).toContainText(`Registry release · ${pi.registryVersion}`);
  await expect(form).toContainText('prepares the pinned package or official binary');
  await form.locator('summary').click();
  const args=form.getByRole('textbox',{name:/Arguments \(JSON/});
  const env=form.getByRole('textbox',{name:/Environment \(JSON/});
  await args.fill('["--yes","pi-acp@0.0.34"]');
  await env.fill('{"PROFILE":123}');
  await expect(form.getByRole('button',{name:'Download / check connection',exact:true})).toBeDisabled();
  await expect(form.getByRole('alert')).toContainText('JSON');
  await env.fill('{"PROFILE":"work with spaces"}');
  await form.getByRole('button',{name:'Download / check connection',exact:true}).click();
  await form.getByRole('button',{name:'Save',exact:true}).click();
  await expect.poll(()=>page.evaluate(()=>JSON.parse(localStorage.getItem('nexa-e2e-acp-launch') ?? 'null'))).toMatchObject({
    provider:'acp_pi_acp',launch:{args:['--yes','pi-acp@0.0.34'],env:{PROFILE:'work with spaces'}},
  });
});

test('ACP external agent launch edits discard stale connection probes', async ({ page }) => {
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  await page.getByRole('tab', { name: 'External agents', exact: true }).click();
  await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
  await page.getByRole('button', { name: /Gemini CLI/ }).click();
  const form = page.getByTestId('external-agent-form');
  if (!(await form.getByLabel('Working directory', { exact: true }).isVisible())) await form.locator('summary').filter({ hasText: 'Advanced' }).click();
  await form.getByLabel('Working directory', { exact: true }).fill('D:\\first');
  await page.evaluate(() => localStorage.setItem('nexa-e2e-acp-probe-delay', '700'));
  await form.getByRole('button', { name: /^(?:Download \/ check connection|Check connection)$/ }).click();
  if (!(await form.getByLabel('Working directory', { exact: true }).isVisible())) await form.locator('summary').filter({ hasText: 'Advanced' }).click();
  await form.getByLabel('Working directory', { exact: true }).fill('D:\\second');
  await page.waitForTimeout(850);
  await expect(form.getByRole('status')).toHaveCount(0);
  await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
});

test('ACP model changes discard uncategorized native reasoning before verifying the new catalog', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('nexa-e2e-dependent-reasoning', '1'));
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
  await page.getByRole('tab', { name: 'External agents', exact: true }).click();
  await page.locator('[data-provider-preset-id="goose"]').click();
  const form = page.getByTestId('external-agent-form');
  if (!(await form.getByLabel('Working directory', { exact: true }).isVisible())) await form.locator('summary').filter({ hasText: 'Advanced' }).click();
  await form.getByLabel('Working directory', { exact: true }).fill('D:\\example');
  await form.getByRole('button', { name: /^(?:Download \/ check connection|Check connection)$/ }).click();
  await expect(form.getByRole('combobox', { name: 'Native reasoning', exact: true })).toHaveCount(0);
  await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
  await selectControl(form.getByRole('combobox', { name: 'Default Model', exact: true }), 'second');
  await expect(form.getByRole('combobox', { name: 'Native reasoning', exact: true })).toHaveCount(0);
  await expect(form.getByRole('alert')).toHaveCount(0);
  await form.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem('nexa-e2e-acp-launch') ?? 'null'))).toMatchObject({ launch: { configOptions: {} } });
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAgentConfig?: unknown }).__savedAgentConfig)).toMatchObject({ model: 'second', reasoningEffort: null });
});

test('a saved OpenCode V2 profile can select a replacement for a retired model', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-e2e-stale-subscription-provider', 'acp_opencode_v2');
    localStorage.setItem('nexa-e2e-legacy-acp-reasoning', '1');
  });
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  await page.getByRole('tab', { name: 'External agents', exact: true }).click();
  await page.getByTitle('Edit').first().click();
  const form = page.getByTestId('external-agent-form');
  await expect(form).toContainText('OpenCode V2');
  if (!(await form.getByLabel('Working directory', { exact: true }).isVisible())) await form.locator('summary').filter({ hasText: 'Advanced' }).click();
  await form.getByLabel('Working directory', { exact: true }).fill('D:\\example');
  await form.getByRole('button', { name: /^(?:Download \/ check connection|Check connection)$/ }).click();
  const model = form.getByRole('combobox', { name: 'Default Model', exact: true });
  await expect(model).toHaveAttribute('data-value', 'retired-native-model');
  await model.click();
  await expect(page.getByRole('option', { name: 'Native model', exact: true })).toHaveCount(1);
  await page.keyboard.press('Escape');
  await expect(form.getByRole('combobox', { name: 'Native reasoning', exact: true })).toHaveCount(0);
  await selectControl(model, 'vendor/native-model');
  await form.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAgentConfig?: unknown }).__savedAgentConfig)).toMatchObject({ model: 'vendor/native-model', reasoningEffort: null });
  await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem('nexa-e2e-acp-launch') ?? 'null'))).toMatchObject({ launch: { configOptions: {} } });
});

test("Qwen Audio and dynamically discovered OpenRouter image models are usable in settings", async ({ page }) => {
  await page.setViewportSize({ width: 820, height: 900 });
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers' }).click();
  const tts = page.getByTestId('text-to-speech-settings-panel');
  await tts.locator('button').first().click();
  await selectControl(tts.locator('[data-nexa-select-trigger]:not(#image-generation-source)').first(), 'qwen-audio-generation');
  await expect(tts.getByTestId('tts-voice-input')).toHaveCount(0);
  await expect(tts.getByRole('button', { name: 'Preview voice' })).toBeDisabled();
  await tts.locator('input[type=password]').fill('test-key');
  await tts.getByPlaceholder('https://<WorkspaceId>.cn-beijing.maas.aliyuncs.com/api/v1/services/audio/tts/SpeechSynthesizer').fill('https://workspace.cn-beijing.maas.aliyuncs.com/api/v1/services/audio/tts/SpeechSynthesizer');
  await expect(tts.getByRole('button', { name: 'Preview voice' })).toBeEnabled();
  await tts.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAppConfig?: { textToSpeech?: { apiStyle?: string } } }).__savedAppConfig?.textToSpeech?.apiStyle)).toBe('dashscope_audio_generation');
  const stt = page.getByTestId('speech-to-text-settings-panel');
  await stt.locator('button').first().click();
  await selectControl(stt.getByTestId('stt-provider-select'), 'alibaba-qwen-audio-streaming');
  await expectNexaValue(stt.locator('[data-nexa-select-trigger]:not(#image-generation-source)').nth(1), 'qwen-audio-3.1-asr-flash-streaming');
  const workspace = stt.getByPlaceholder('https://<WorkspaceId>.cn-beijing.maas.aliyuncs.com/api-ws/v1/inference');
  await workspace.fill('https://workspace.ap-southeast-1.maas.aliyuncs.com/api-ws/v1/inference');
  const asr = stt.getByRole('button', { name: 'Model catalog picker' });
  await selectControl(asr, 'qwen-audio-4-asr-streaming');
  await expectNexaValue(asr, 'qwen-audio-4-asr-streaming');
  await selectControl(stt.getByTestId('stt-provider-select'), 'alibaba-qwen-audio');
  await expect(stt.getByText('After recording', { exact: true })).toBeVisible();
  const image = page.getByTestId('image-generation-settings-panel');
  await image.getByRole('button', { name: 'Expand image generation settings' }).click();
  await selectControl(image.locator('[data-nexa-select-trigger]:not(#image-generation-source)').first(), 'openrouter-images');
  const imageModel = image.getByRole('button', { name: 'Model catalog picker' });
  await selectControl(imageModel, 'test-publisher/new-image');
  await expectNexaValue(imageModel, 'test-publisher/new-image');
  await expect(image).toContainText('2K');
  await image.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAppConfig?: { imageGeneration?: { outputFormat?: string } } }).__savedAppConfig?.imageGeneration?.outputFormat)).toBe('jpeg');
  expect(await image.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
});

test('saved OpenRouter image retirement stays selected but disabled after live discovery', async ({ page }) => {
  const retired = 'recraft/recraft-v4.1-flash-v2:free';
  await page.goto('/settings');
  await page.evaluate((model) => {
    localStorage.setItem('nexa-e2e-saved-app-config', JSON.stringify({
      imageGeneration: {
        source: 'apiKey',
        provider: 'openrouter',
        apiStyle: 'openrouter_images',
        apiKey: 'test-image-key',
        baseUrl: 'https://openrouter.ai/api/v1',
        model,
        size: 'auto',
        quality: null,
        outputFormat: 'png',
      },
    }));
  }, retired);
  await page.reload();
  await page.getByRole('tab', { name: 'AI Providers' }).click();
  const panel = page.getByTestId('image-generation-settings-panel');
  await panel.getByRole('button', { name: 'Expand image generation settings' }).click();
  const model = panel.getByRole('button', { name: 'Model catalog picker' });
  await expectNexaValue(model, retired);
  await model.click();
  await expect(page.getByRole('option', { name: /New discovered image/ })).toBeVisible();
  await expect(page.getByRole('option', { name: /Recraft V4.1 Flash V2.*free/ })).toHaveAttribute('aria-disabled', 'true');
  await page.keyboard.press('Escape');
  await panel.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __savedAppConfig?: { imageGeneration?: { model?: string } } }).__savedAppConfig?.imageGeneration?.model,
  )).toBe(retired);
});

test('image generation source follows chat or explicitly selects subscription and API', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 820, height: 900 });
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers' }).click();
  const panel = page.getByTestId('image-generation-settings-panel');
  await panel.getByRole('button', { name: 'Expand image generation settings' }).click();
  const source = panel.getByTestId('image-source-selector');
  await expect(source.getByRole('combobox')).toHaveAttribute('data-value', 'auto');
  await selectControl(source.getByRole('combobox'), 'subscription');
  await expect(panel.locator('input[type=password]')).toHaveCount(0);
  await expect(panel.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
  await panel.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAppConfig?: { imageGeneration?: { source?: string } } }).__savedAppConfig?.imageGeneration?.source)).toBe('subscription');
  await source.scrollIntoViewIfNeeded();
  await page.screenshot({ path: testInfo.outputPath('image-subscription-source.png') });
  await selectControl(source.getByRole('combobox'), 'apiKey');
  await expectNexaValue(panel.locator('[data-nexa-select-trigger]:not(#image-generation-source)').first(), 'qwen-dashscope-cn');
  await expect(panel.locator('input[type=password]')).toHaveValue('sk-qwen-demo');
  await selectControl(source.getByRole('combobox'), 'auto');
  await panel.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __savedAppConfig?: { imageGeneration?: { source?: string } } }).__savedAppConfig?.imageGeneration?.source)).toBe('auto');
  expect(await panel.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
});

test('bottom-edge model and provider menus stay inside the viewport and reach their last option', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 680, height: 300 });
  await page.goto('/settings');
  await page.getByRole('combobox', { name: 'Settings', exact: true }).selectOption({ label: 'AI Providers' });
  const panel = page.getByTestId('image-generation-settings-panel');
  await panel.getByRole('button', { name: 'Expand image generation settings' }).click();
  const triggers = panel.locator('[data-nexa-select-trigger]:not(#image-generation-source)');
  await selectControl(triggers.first(), 'openai');
  await triggers.nth(1).evaluate(el => el.scrollIntoView({ block: 'end' }));
  await triggers.nth(1).click();
  const content = page.locator('.nexa-combobox-content:visible');
  await expect(content).toBeVisible();
  await expect.poll(async () => {
    const box = await content.boundingBox();
    return Boolean(box && box.y >= 8 && box.y + box.height <= 292);
  }).toBe(true);
  const list = content.locator('.nexa-combobox-list');
  await list.evaluate(el => { el.scrollTop = el.scrollHeight; });
  await content.locator('[role="option"][data-value="gpt-image-2-2026-04-21"]').click();
  await expectNexaValue(triggers.nth(1), 'gpt-image-2-2026-04-21');
  await triggers.first().evaluate(el => el.scrollIntoView({ block: 'end' }));
  await triggers.first().click();
  const select = page.locator('.nexa-select-content:visible');
  await expect.poll(async () => {
    const box = await select.boundingBox();
    return Boolean(box && box.y >= 8 && box.y + box.height <= 292);
  }).toBe(true);
  await expect(select.locator('[role="option"][data-value="openai"]')).toBeFocused();
  const lastOption = select.getByRole('option').last();
  const lastValue = await lastOption.getAttribute('data-value');
  expect(lastValue).toBeTruthy();
  await page.keyboard.press('End');
  // Radix moves keyboard focus in a timeout; Enter must target the settled item.
  await expect(lastOption).toBeFocused();
  await expect(lastOption).toBeInViewport();
  await page.keyboard.press('Enter');
  await expectNexaValue(triggers.first(), lastValue!);
  await page.screenshot({ path: testInfo.outputPath('bottom-edge-selection.png') });
});


test('source settings deep link opens online embeddings and centralized storage', async ({ page }, testInfo) => {
  await page.goto('/settings?tab=models_embedding');
  const online = page.getByRole('button', { name: 'Online API', exact: true });
  await expect(online).toBeVisible();
  await online.click();
  await expect(page.getByRole('combobox', { name: 'Provider', exact: true })).toBeVisible();
  await page.getByRole('tab', { name: 'Data & Privacy', exact: true }).click();
  const discard = page.getByRole('dialog', { name: 'Discard unsaved changes?' });
  await expect(discard).toBeVisible();
  await expect(page.getByTestId('local-storage-settings')).toHaveCount(0);
  await discard.getByRole('button', { name: 'Discard changes', exact: true }).click();
  await expect(page.getByTestId('local-storage-settings')).toContainText('.nexa/AGENTS.md');
  await expect(page.getByRole('button', { name: 'Consolidate and use', exact: true })).toBeEnabled();
  await page.screenshot({ path: testInfo.outputPath('embedding-storage-entry.png'), fullPage: true });
});


test('model consolidation fences settings and download controls until verified readback', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('hold-model-consolidation', '1'));
  await page.goto('/settings?tab=data_privacy');
  await page.getByRole('button', { name: 'Consolidate and use', exact: true }).click();
  const models = page.getByRole('tab', { name: 'Models & Embedding', exact: true });
  await expect(models).toBeDisabled();
  await expect(page.getByRole('tab', { name: 'AI Providers', exact: true })).toBeDisabled();
  await expect(page.getByRole('textbox', { name: 'Local model storage' })).toBeDisabled();
  await expect(page.getByRole('button', { name: 'Consolidate to default', exact: true })).toBeDisabled();
  await page.evaluate(() => (window as unknown as { finishModelConsolidation: () => void }).finishModelConsolidation());
  await expect(models).toBeEnabled();
  await expect(page.getByRole('tab', { name: 'AI Providers', exact: true })).toBeEnabled();
  await models.click();
  await expect(page.getByRole('button', { name: 'Online API', exact: true })).toBeEnabled();
  await page.getByRole('button', { name: /^Models Manage AI models/ }).click();
  await expect(page.getByRole('button', { name: 'Delete model' }).first()).toBeEnabled();
});

test('deleting a local embedding model refreshes its card even with a non-local provider', async ({ page }) => {
  await page.goto('/settings?tab=models_embedding');
  await page.getByRole('button', { name: /^Models Manage AI models/ }).click();
  const card = page.getByRole('heading', { name: 'Embedding Model', exact: true }).locator('xpath=ancestor::div[contains(@class,"rounded-xl")][1]');
  await card.getByRole('button', { name: 'Delete Model', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(card.getByRole('button', { name: 'Download Model', exact: true })).toBeVisible();
  await expect(card).toContainText('Not Downloaded');
});

test('local embedding deletion shows pending state and keeps failures retryable', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('fail-embedding-delete', '1'));
  await page.goto('/settings?tab=models_embedding');
  await page.getByRole('button', { name: /^Models Manage AI models/ }).click();
  const card = page.getByRole('heading', { name: 'Embedding Model', exact: true }).locator('xpath=ancestor::div[contains(@class,"rounded-xl")][1]');
  await card.getByRole('button', { name: 'Delete Model', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(page.getByText(/Model is in use/)).toBeVisible();
  await expect(dialog).toBeVisible();
  await expect(card).toContainText('Ready');
  await page.evaluate(() => {
    localStorage.removeItem('fail-embedding-delete');
    localStorage.setItem('hold-embedding-delete', '1');
  });
  await dialog.getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(dialog.getByRole('button', { name: 'Delete', exact: true })).toBeDisabled();
  await expect(page.getByRole('button', { name: 'Online API', exact: true })).toBeDisabled();
  await page.evaluate(() => (window as unknown as { finishEmbeddingDelete: () => void }).finishEmbeddingDelete());
  await expect(dialog).toHaveCount(0);
  await expect(card).toContainText('Not Downloaded');
});

test('registry agents render their SVG identity in light and dark catalogs', async ({ page }, testInfo) => {
  await page.emulateMedia({colorScheme:'light'});
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
  const gatewayInk = async () => {
    const icon = page.locator('[data-provider-preset-id="vercel-ai-gateway"] [title="Vercel AI Gateway"] span');
    await expect(icon).toHaveCSS('mask-image', /provider-icons\/vercel\.svg/);
    return icon.evaluate(node => getComputedStyle(node).backgroundColor);
  };
  const lightInk = await gatewayInk();
  await page.getByRole('tab', { name: 'External agents', exact: true }).click();
  const presets = JSON.parse(readFileSync(new URL('../../../shared/external-agent-presets.json', import.meta.url), 'utf8'));
  for (const preset of presets) {
    const card = page.locator(`[data-provider-preset-id="${preset.id}"]`);
    if (preset.registryId === 'opencode-v2') {
      await expect(card).toHaveCount(0); // Existing installs use this compatibility alias.
      continue;
    }
    const icon = card.locator('[title]').first();
    await expect(icon).toHaveAttribute('title', preset.name);
    const mask = icon.locator('span[style]');
    await expect(mask).toHaveCSS('mask-image', new RegExp(preset.icon.replaceAll('.', '\\.')));
    const response = await page.request.get(preset.icon);
    expect(response.ok()).toBeTruthy();
    expect(await response.text()).toContain('<svg');
  }
  await page.getByPlaceholder('Search providers or models').fill('pi ACP');
  await page.screenshot({ path: testInfo.outputPath('external-agent-pi-light.png') });
  await page.evaluate(() => localStorage.setItem('nexa-active-theme-v1', 'midnight'));
  await page.reload();
  await expect.poll(() => page.evaluate(() => document.documentElement.style.colorScheme)).toBe('dark');
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
  expect(await gatewayInk()).not.toBe(lightInk);
  await page.getByRole('tab', { name: 'External agents', exact: true }).click();
  await page.getByPlaceholder('Search providers or models').fill('pi ACP');
  await page.screenshot({ path: testInfo.outputPath('external-agent-pi-dark.png') });
});

test('ACP setup retains native sign-in and the error after session configuration fails', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('nexa-e2e-acp-needs-setup', '1'));
  await page.goto('/settings?tab=providers');
  await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
  await page.getByRole('tab', { name: 'External agents', exact: true }).click();
  await page.locator('[data-provider-preset-id="codex-acp"]').click();
  const form = page.getByTestId('external-agent-form');
  await form.getByRole('button', { name: 'Download / check connection', exact: true }).click();
  await expect(form.getByRole('alert')).toContainText('No provider configured');
  await expect(form.getByTestId('external-agent-auth')).toBeVisible();
  await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  await expect(form.getByText('Session created', { exact: true })).toHaveCount(0);
  await form.getByRole('button', { name: 'Terminal sign-in', exact: true }).click();
  await expect(form.getByRole('status')).toContainText('Session created');
  await expect(form.getByRole('alert')).toHaveCount(0);
  await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
});

for (const method of ['Personal account', 'Terminal sign-in']) {
  test(`ACP setup completes explicit ${method} authentication before saving`, async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('nexa-e2e-acp-needs-auth', '1'));
    await page.goto('/settings?tab=providers');
    await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
    await page.getByRole('tab', { name: 'External agents', exact: true }).click();
    await page.locator('[data-provider-preset-id="codex-acp"]').click();
    const form = page.getByTestId('external-agent-form');
    await form.getByRole('button', { name: 'Download / check connection', exact: true }).click();
    await expect(form.getByTestId('external-agent-auth')).toBeVisible();
    await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
    await form.getByRole('button', { name: method, exact: true }).click();
    await expect(form.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
    await expect(form.getByRole('status')).toContainText('Session created');
    await expect(form.getByTestId('external-agent-auth')).toHaveCount(0);
    if (method === 'Personal account') {
      await page.getByRole('tab', { name: 'Appearance', exact: true }).click();
      const unsaved = page.getByRole('dialog', { name: 'Discard unsaved changes?' });
      await expect(unsaved).toBeVisible();
      await unsaved.getByRole('button', { name: 'Cancel', exact: true }).click();
      await expect(form).toBeVisible();
    }
    await form.getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem('nexa-e2e-acp-launch') ?? '{}').launch?.authenticationMethod ?? null))
      .toBe(method === 'Personal account' ? 'oauth' : null);
  });
}


test('settings tabs support keyboard navigation, compact model choices and reduced motion', async ({ page }, testInfo) => {
  await page.goto('/settings');
  const appearance = page.getByRole('tab', { name: 'Appearance', exact: true });
  await appearance.focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('tab', { name: 'Theme', exact: true })).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('tabpanel')).toHaveAttribute('aria-labelledby', 'settings-tab-theme');
  await page.keyboard.press('End');
  await expect(page.getByRole('tab', { name: 'Extensions', exact: true })).toBeFocused();
  const providers = page.getByRole('tab', { name: 'AI Providers', exact: true });
  await providers.click();
  const kinds = page.getByTestId('llm-connection-kinds');
  await kinds.getByRole('tab', { selected: true }).press('ArrowRight');
  const agents = kinds.getByRole('tab', { name: 'External agents' });
  await expect(agents).toBeFocused();
  await expect(agents).toHaveAttribute('aria-selected', 'true');
  await expect(agents.locator('.nexa-tab-indicator')).toBeVisible();
  await expect(providers.locator('.nexa-tab-indicator')).toBeVisible();
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.getByRole('tab', { name: 'Models & Embedding', exact: true }).click();
  await expect(page.getByTestId('settings-tab-panel')).toHaveAttribute('data-reduce-motion', 'true');
  await page.getByRole('button', { name: /^Models / }).click();
  const card = page.getByRole('heading', { name: 'Embedding Model', exact: true }).locator('xpath=ancestor::div[contains(@class,"rounded-xl")][1]');
  await card.getByRole('button', { name: 'Expand', exact: true }).click();
  await expect(card.getByRole('combobox')).toHaveAttribute('data-value', 'Qwen3Embedding06B');
  await card.getByRole('button', { name: 'Collapse', exact: true }).click();
  await expect(card.getByRole('region', { includeHidden: true })).toHaveAttribute('inert', '');
  await page.screenshot({ path: testInfo.outputPath('settings-compact-models.png') });
});


for (const cloud of [
  { id: 'vertex', provider: 'vertex', icon: 'vertexai', url: 'https://aiplatform.googleapis.com/v1/projects/demo/locations/global/publishers/google', model: 'gemini-3.5-flash', help: 'OAuth access token' },
  { id: 'vertex-anthropic', provider: 'vertex', icon: 'vertexai', url: 'https://aiplatform.googleapis.com/v1/projects/demo/locations/global/publishers/anthropic', model: 'claude-opus-5-5', help: 'OAuth access token' },
  { id: 'bedrock', provider: 'bedrock', icon: 'bedrock', url: 'https://bedrock-runtime.us-west-2.amazonaws.com', model: 'global.anthropic.claude-opus-5-5', help: 'Bedrock API key' },
]) {
  test(`cloud provider ${cloud.id} keeps its icon and native model contract on scoped endpoints`, async ({ page }, testInfo) => {
    await page.goto('/settings');
    await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
    await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
    const card = page.locator(`[data-provider-preset-id="${cloud.id}"]`);
    await expect(card.locator('span[style]').first()).toHaveAttribute('style', new RegExp(`provider-icons/${cloud.icon}\\.svg`));
    const icon = await page.request.get(`/provider-icons/${cloud.icon}.svg`);
    expect(icon.ok()).toBe(true);
    await card.click();
    await page.locator('input[type="password"]').fill('cloud-test-credential');
    await page.locator('label').filter({ hasText: 'Base URL' }).locator('xpath=..').getByRole('textbox').fill(cloud.url);
    await expect(page.getByTestId('cloud-provider-help')).toContainText(cloud.help);
    await selectControl(page.getByTestId('default-model-picker'), cloud.model);
    const form = page.getByTestId('default-model-picker').locator('xpath=ancestor::form');
    await form.screenshot({ path: testInfo.outputPath(`${cloud.id}-settings.png`) });
    await form.getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => page.evaluate(() => (window as any).__savedAgentConfig)).toMatchObject({ provider: cloud.provider, baseUrl: cloud.url, model: cloud.model, apiKey: 'cloud-test-credential' });
  });
}


test('desktop model storage exposes measured usage and refreshes it', async ({ page }) => {
  await page.addInitScript(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    (window as any).storageFixtureSize = 1;
    let allowed = false;
    host.invoke = (command: string, args: any) => {
      if (command === 'set_storage_report_access_cmd') { allowed = args.allowed; return Promise.resolve(); }
      if (command !== 'get_storage_usage_cmd') return original(command, args);
      const scans = (window as any).storageFixtureSize;
      return Promise.resolve({ totalBytes: scans * 1024 * 1024, partial: false,
        agentAccess: allowed, categories: [{ id: 'models', bytes: scans * 1024 * 1024,
          details: [{ path: '/data/models/sample.bin', table: null, bytes: scans * 1024 * 1024, cleanup: 'models' }] }],
        activeConversations: 3, archivedConversations: 1,
        database: { allocatedBytes: 0, reusableBytes: 0, mainFileBytes: 0, walBytes: 0 } });
    };
  });
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'Data & Privacy', exact: true }).click();
  const usage = page.getByTestId('storage-usage');
  await expect(usage.getByRole('img', { name: 'Storage by category' })).toBeVisible();
  await expect(usage).toContainText('1.0 MiB');
  await page.evaluate(() => { (window as any).storageFixtureSize = 2; });
  await usage.getByRole('button', { name: 'Refresh', exact: true }).click();
  await expect(usage).toContainText('2.0 MiB');
  await usage.locator('summary').click();
  await expect(usage.getByText('/data/models/sample.bin')).toBeVisible();
  const access = usage.getByRole('checkbox');
  await access.check();
  await expect(access).toBeChecked();
  await access.uncheck();
  await expect(access).not.toBeChecked();

  await expect(usage.getByRole('button', { name: 'Manage conversations', exact: true })).toBeVisible();
});


test('Cursor API key is forwarded to Cursor discovery without becoming an xAI key', async ({ page }) => {
  await page.addInitScript(() => {
    const host = (window as any).__TAURI_INTERNALS__;
    const original = host.invoke;
    host.invoke = (command: string, args: any) => {
      if (command === 'inspect_external_agent_cmd' && args.provider === 'acp_cursor') {
        (window as any).cursorProbe = args;
        return Promise.resolve({ models: [{ id: 'grok-4.7', name: 'Grok 4.7' }], currentModelId: 'grok-4.7', configOptions: [], commands: [] });
      }
      return original(command, args);
    };
  });
  await page.goto('/settings');
  await page.getByRole('tab', { name: 'AI Providers', exact: true }).click();
  await page.getByRole('button', { name: 'Add Provider', exact: true }).click();
  await page.getByRole('tab', { name: 'External agents', exact: true }).click();
  await page.locator('[data-provider-preset-id="acp-cursor"]').click();
  const form = page.getByTestId('external-agent-form');
  const key = form.getByLabel('Cursor API Key (optional)', { exact: true });
  await expect(key).toHaveAttribute('type', 'password');
  await key.fill('cursor-fixture-key');
  const environment = form.getByLabel('Environment (JSON object; stored encrypted)');
  await expect(environment).toHaveValue('');
  if (!await environment.isVisible()) await form.getByText('Advanced', { exact: true }).click();
  await environment.fill('{"LOG_LEVEL":"error"}');
  await form.getByRole('button', { name: /check connection/i }).click();
  await expect.poll(() => page.evaluate(() => (window as any).cursorProbe?.launch.env.CURSOR_API_KEY)).toBe('cursor-fixture-key');
  await expect(form.getByText(/select an included Grok or Composer model/i)).toBeVisible();
  expect(await page.evaluate(() => (window as any).cursorProbe?.launch.env.XAI_API_KEY)).toBeUndefined();
});
test('enabled package settings open the declared host panel in the selected project', async ({ page }) => {
  await page.goto('/settings');
  await page.evaluate(() => {
    const host = (window as unknown as { __TAURI_INTERNALS__: { invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> } }).__TAURI_INTERNALS__;
    const invoke = host.invoke;
    host.invoke = async (cmd, args) => {
      if (cmd === 'list_projects_cmd') return [{ id: 'project-a', name: 'Project A' }];
      if (cmd === 'get_package_host_snapshot_cmd') {
        const record = (id: string, state: string, settingsSurfaces: string[]) => ({
          id, state, health: 'healthy', dependencies: [], permissions: [], components: [], settingsSurfaces,
        });
        return { version: 1, records: [
          record('active-global', 'enabled', ['web-search', 'https://example.invalid/', 'appearance', 'web-search', 'constructor']),
          record('pending', 'validated', ['image-generation']),
          ...(args?.projectId === 'project-a' ? [record('scoped-office', 'enabled', ['office-runtime'])] : []),
        ] };
      }
      if (cmd === 'list_capability_packages_cmd' && args?.includeRuntimeChecks) return [{
        id: 'office-documents', runtimeChecks: [], settingsSchema: { configKey: 'officeRuntime', fields: [
          { key: 'requirements', label: 'Bundled requirements', kind: 'readOnlyPath' },
          { key: 'managedEnvironment', label: 'Managed Python environment', kind: 'readOnlyPath' },
          { key: 'pythonPath', label: 'Hidden secret', kind: 'readOnlyPath', secret: true },
        ] },
      }];
      if (cmd === 'check_office_runtime_cmd') return {
        status: 'ready', summary: 'Runtime ready', appManagedEnvPath: '/runtime/office', pythonPath: '/runtime/python',
        requirementsPath: '/runtime/requirements.txt', deps: [], dependencies: [], needsPythonInstall: false,
      };
      return invoke(cmd, args);
    };
  });
  await page.getByRole('tab', { name: 'Extensions', exact: true }).click();
  const host = page.getByRole('button', { name: /Package Host/ });
  await host.click();
  const row = page.getByTestId('package-host-record');
  await expect(row.filter({ hasText: 'Active Global' }).getByRole('link')).toHaveText(['Web search', 'Appearance']);
  await expect(row.filter({ hasText: 'Pending' }).getByRole('link')).toHaveCount(0);
  await expect(row.filter({ hasText: 'Scoped Office' })).toHaveCount(0);
  await row.filter({ hasText: 'Active Global' }).getByRole('link', { name: 'Web search' }).click();
  await expect(page.getByTestId('web-search-settings')).toBeVisible();
  await expect(page).toHaveURL(/tab=extensions&surface=web-search/);
  const region = page.getByRole('region', { name: /Package Host/ });
  await region.getByRole('combobox').first().click();
  await page.getByRole('option', { name: 'Project A', exact: true }).click();
  await row.filter({ hasText: 'Scoped Office' }).getByRole('link', { name: 'Document tools' }).click();
  await expect(page).toHaveURL(/tab=models_embedding&surface=office-runtime/);
  await expect(page.getByText('Bundled requirements')).toBeVisible();
  await expect(page.getByText('/runtime/requirements.txt', { exact: true })).toBeVisible();
  await expect(page.getByText('/runtime/office', { exact: true })).toBeVisible();
  await expect(page.getByText('Hidden secret')).toHaveCount(0);
});
