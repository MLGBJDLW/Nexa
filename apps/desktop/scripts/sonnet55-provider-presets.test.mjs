import assert from 'node:assert/strict';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const { build } = createRequire(import.meta.resolve('vite'))('esbuild');
const compiled = await build({
  stdin: {
    contents: `export * from './providerPresets.ts';
      export * from './reasoningControls.ts';
      export * from './providerModelCatalog.ts';`,
    resolveDir: fileURLToPath(new URL('../src/lib', import.meta.url)),
  },
  bundle: true, platform: 'node', format: 'esm', write: false,
});
const { PROVIDER_PRESETS, getReasoningCapability, modelServiceTiers,
  defaultReasoningEffort, catalogModelsForSnapshot, resolveProviderModelCatalog, removedProviderModel } = await import(
  `data:text/javascript;base64,${Buffer.from(compiled.outputFiles[0].text).toString('base64')}`
);

test('service tiers expire independently of model availability at the UTC cutoff', () => {
  const model = { capabilities: { serviceTiers: ['fast'], serviceTiersUntil: '2026-11-30' }, descriptor: { availableToCredential: true } };
  assert.deepEqual(modelServiceTiers(model, Date.parse('2026-11-29T23:59:59.999Z')), ['fast']);
  assert.equal(modelServiceTiers(model, Date.parse('2026-11-30T00:00:00Z')), undefined);
  assert.equal(modelServiceTiers({ ...model, descriptor: { availableToCredential: false } }, 0), undefined);
});

test('agent reasoning intensity enables optional models without exposing an off mode', () => {
  const router = getReasoningCapability({ provider: 'openrouter', baseUrl: 'https://openrouter.ai/api/v1', model: 'upstage/solar-mini-4-5' });
  assert.equal(router.defaultEnabled, false);
  assert.equal(defaultReasoningEffort(router), 'medium');
  const haiku = getReasoningCapability({ provider: 'anthropic', baseUrl: 'https://api.anthropic.com/v1', model: 'claude-haiku-5-5' });
  assert.equal(haiku.mode, 'optional');
  assert.equal(haiku.defaultEnabled, true);
  assert.equal(defaultReasoningEffort(haiku), 'medium');
  assert.equal(haiku.disabledMode, undefined);
  assert.equal(haiku.thinkingBudget.enabled, false);
});

for (const [provider, id, offMode] of [
  ['anthropic', 'claude-sonnet-5-5', 'between_tools'],
  ['openrouter', 'anthropic/claude-sonnet-5.5', undefined],
  ['openrouter', '~anthropic/claude-sonnet-latest', undefined],
]) {
  test(`Sonnet 5.5 UI catalog and hydration respect ${provider}/${id}`, () => {
    const preset = PROVIDER_PRESETS.find(preset => preset.id === provider);
    const model = preset.models.find(model => model.id === id);
    assert.ok(model, 'model must be selectable');
    assert.equal(model.descriptor.limits.contextTokens, 1_000_000);
    assert.equal(model.descriptor.limits.maxOutputTokens, 128_000);
    assert.ok(model.descriptor.availableToCredential == null, 'documentation does not prove account access');
    const reasoning = getReasoningCapability({ provider, baseUrl: preset.baseUrl, model: id });
    assert.equal(reasoning?.disabledMode, offMode);
    assert.equal(defaultReasoningEffort(reasoning), 'high');
    assert.deepEqual(reasoning?.effortLevels, ['low', 'medium', 'high', 'xhigh', 'max']);
    assert.equal(reasoning?.thinkingBudget?.enabled, false);
    assert.equal(reasoning?.mode, provider === 'anthropic' ? 'optional' : 'always');
    const hydrated = catalogModelsForSnapshot({ provider, baseUrl: preset.baseUrl,
      refreshedAt: '2026-09-29', liveDiscoverySucceeded: false, models: [], descriptors: [model.descriptor] });
    const hydratedModel = hydrated.find(candidate => candidate.id === id);
    assert.ok(hydratedModel);
    assert.equal(hydratedModel.descriptor.capabilities.reasoning?.disabledMode, offMode);
    assert.equal(getReasoningCapability({ provider, baseUrl: 'https://private.example/v1', model: id }), null);
  });
}


test('retired native Sonnet 4.5 filters both saved spellings without redirecting other hosts', () => {
  const provider = 'anthropic';
  const baseUrl = 'https://api.anthropic.com/v1';
  const ids = ['claude-sonnet-4-5', 'claude-sonnet-4-5-20250929'];
  const models = ids.map(id => ({ id, name: id }));
  const snapshot = { provider, baseUrl, refreshedAt: '2026-11-29', liveDiscoverySucceeded: true, models };
  const direct = resolveProviderModelCatalog(snapshot);
  for (const id of ids) {
    assert.deepEqual(removedProviderModel(provider, id)?.aliases, [ids[1]]);
    assert.equal(removedProviderModel(provider, id)?.replacementModelId, 'claude-sonnet-5-5');
    assert.equal(direct.isRemoved(id), true);
    assert.equal(direct.canSuggest(id), false);
    assert.equal(direct.models.some(row => row.id === id), false);
  }
  assert.deepEqual(snapshot.models.map(row => row.id), ids);
  const privateCatalog = resolveProviderModelCatalog({ ...snapshot, baseUrl: 'https://private.example/v1' });
  for (const id of ids) assert.equal(privateCatalog.isRemoved(id), false);
  const openRouter = PROVIDER_PRESETS.find(preset => preset.id === 'openrouter');
  const managed = openRouter.models.find(row => row.id === 'anthropic/claude-sonnet-4.5');
  assert.equal(managed?.descriptor.lifecycle, 'deprecated');
  assert.equal(managed?.descriptor.deprecationDate, null);
  const vertex = PROVIDER_PRESETS.find(preset => preset.id === 'vertex-anthropic');
  assert.equal(vertex.models.some(row => row.id === 'claude-sonnet-4-5@20250929'), false);
  assert.equal(removedProviderModel(vertex.id, 'claude-sonnet-4-5@20250929')?.deprecationDate, '2026-11-30');
});

test('new OpenRouter chat IDs are exact opt-in entries, not aliases of other models', () => {
  const { models } = PROVIDER_PRESETS.find(preset => preset.id === 'openrouter');
  for (const [id, context, output, modalities, structured] of [
    ['stepfun/step-5', 1_048_576, 943_718, ['text', 'image', 'video'], true],
    ['inclusionai/ling-3.2-air', 262_144, 32_768, ['text', 'image'], false],
  ]) {
    const model = models.find(row => row.id === id);
    assert.equal(model?.recommended, false);
    assert.deepEqual(model?.descriptor.aliases, []);
    assert.deepEqual(model?.descriptor.inputModalities, modalities);
    assert.equal(model?.descriptor.limits.contextTokens, context);
    assert.equal(model?.descriptor.limits.maxOutputTokens, output);
    assert.equal(model?.supportsTools, true);
    assert.equal(model?.supportsStructuredOutput, structured);
  }
  for (const [id, lifecycle, date] of [
    ['upstage/solar-mini-4-5', 'active', null],
    ['sao10k/l3-lunaris-8b', 'active', null],
    ['microsoft/phi-4', 'deprecated', '2026-12-31'],
  ]) {
    const model = models.find(row => row.id === id);
    assert.equal(model?.descriptor.lifecycle, lifecycle);
    assert.equal(model?.descriptor.deprecationDate, date);
  }
  for (const id of ['sao10k/l3.1-euryale-70b', 'google/gemini-2.5-flash', 'google/gemini-2.5-pro', 'openai/gpt-5-image-mini']) {
    assert.equal(models.find(row => row.id === id), undefined);
    assert.equal(removedProviderModel('openrouter', id)?.deprecationDate, '2026-12-01');
  }
  assert.equal(models.some(row => row.id === 'stepfun/step-5-preview'), false);
  assert.equal(removedProviderModel('openrouter', 'stepfun/step-5-preview')?.deprecationDate, '2026-12-03');
  assert.equal(removedProviderModel('openrouter', 'stepfun/step-5-preview')?.replacementModelId, undefined);
  assert.deepEqual(models.find(row => row.id === 'qwen/qwen4-35b-a3b')?.capabilities.reasoning.effortLevels,
    ['none', 'low', 'high', 'xhigh']);
  for (const id of ['upstage/solar-mini4', 'upstage/solar-mini4-20260922']) {
    assert.equal(removedProviderModel('openrouter', id)?.replacementModelId, 'upstage/solar-mini-4-5');
  }
  assert.ok(models.every(row => row.id !== 'liquid/d1.3-ultra'));
});

test('December OpenRouter routes are explicit opt-ins and unavailable saved IDs are retained', () => {
  const { models } = PROVIDER_PRESETS.find(preset => preset.id === 'openrouter');
  for (const [id, context, output] of [
    ['deepseek/deepseek-v4.1-flash-1017:tee', 1048576, 943718],
    ['z-ai/glm-5.3-flash:tee', 1048576, 943718],
    ['recursive/flint-v1.1:free', 262144, 235929],
  ]) {
    const row = models.find(model => model.id === id);
    assert.equal(row?.recommended, false);
    assert.deepEqual(row?.descriptor.aliases, []);
    assert.equal(row?.descriptor.limits.contextTokens, context);
    assert.equal(row?.descriptor.limits.maxOutputTokens, output);
    assert.equal(row?.supportsTools, true);
  }
  assert.equal(models.find(row => row.id === 'recursive/flint-v1.1:free')?.supportsStructuredOutput, false);
  for (const id of [
    'inclusionai/ling-3.0-tiny', 'inclusionai/ling-3.2-flash:free',
    'moondream/moondream3-preview', 'moondream/moondream3.1-9b-a2b', 'moonshotai/kimi-k2-0905',
    'nex-agi/nex-n2.5-mini', 'nex-agi/nex-n2.5-pro', 'nex-agi/nex-n2.6', 'recursive/flint-v1.0:free',
  ]) {
    assert.equal(models.find(row => row.id === id), undefined);
    assert(removedProviderModel('openrouter', id));
  }
  assert.equal(removedProviderModel('openrouter', 'moonshotai/kimi-k2-0905')?.deprecationDate, '2026-12-31');
  assert.equal(models.find(row => row.id === 'inclusionai/ling-3.2-flash')?.descriptor.limits.contextTokens, 262_144);
  assert.equal(removedProviderModel('openrouter', 'particle-ai/particle-1:free'), undefined);
  for (const [id, target] of [
    ['~recursive/flint-latest:free', 'recursive/flint-v1.1:free'],
    ['~deepseek/deepseek-flash-latest:tee', 'deepseek/deepseek-v4.1-flash-1017:tee'],
    ['~z-ai/glm-flash-latest:tee', 'z-ai/glm-5.3-flash:tee'],
  ]) {
    const alias = models.find(row => row.id === id);
    const current = models.find(row => row.id === target);
    assert.equal(alias.recommended, false);
    assert.deepEqual(alias.capabilities.reasoning, current.capabilities.reasoning);
    assert.equal(alias.supportsStructuredOutput, current.supportsStructuredOutput);
  }
});
