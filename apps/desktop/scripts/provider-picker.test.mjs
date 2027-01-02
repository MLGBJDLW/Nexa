import assert from 'node:assert/strict';
import test from 'node:test';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import agents from '../../../shared/external-agent-presets.json' with { type: 'json' };
import images from '../../../shared/image-provider-presets.json' with { type: 'json' };

// Compile the real picker and its dependencies once through Vite's esbuild.
const { build } = createRequire(import.meta.resolve('vite'))('esbuild');
const compiled = await build({
  stdin: {
    contents: `export * from './providerPresets.ts';
      export { readPickerCatalog, invalidatePickerReads } from './providerModelCatalog.ts';
      export { cachedModelChoices } from '../features/models/modelChoices.ts';
      export { defaultReasoningEffort } from './reasoningControls.ts';
      export { modelSelectionForConfig, findConfigForConversation } from './conversationModelSelection.ts';
      export { EMBEDDING_PROVIDER_PRESETS, findEmbeddingProviderPreset, embeddingDimensionsValid } from './embeddingProviderPresets.ts';`,
    resolveDir: fileURLToPath(new URL('../src/lib', import.meta.url)),
  },
  bundle: true, platform: 'node', format: 'esm', write: false,
});
const {
  PROVIDER_PRESETS, findProviderModelPreset: find, findProviderPreset,
  isRemovedProviderModel, retiredProviderTypes, removedProviderModel,
  getReasoningCapability, defaultReasoningEffort, modelServiceTiers,
  modelSelectionForConfig, findConfigForConversation,
  catalogModelsForSnapshot, resolveProviderModelCatalog,
  EMBEDDING_PROVIDER_PRESETS, findEmbeddingProviderPreset, embeddingDimensionsValid,
  readPickerCatalog, invalidatePickerReads, cachedModelChoices,
} = await import(`data:text/javascript;base64,${Buffer.from(compiled.outputFiles[0].text).toString('base64')}`);

test('reopened pickers share discovery, including failures, and never reuse a changed credential', async () => {
  const account = { provider: 'ollama', apiKey: 'alpha', baseUrl: 'http://localhost:11434', model: 'first' };
  const result = { provider: account.provider, baseUrl: account.baseUrl, models: [], refreshedAt: new Date().toISOString(), liveDiscoverySucceeded: true };
  let calls = 0;
  const load = async () => { calls++; return result; };
  const first = readPickerCatalog(account, load);
  assert.equal(readPickerCatalog(account, load), first);
  await first;
  await readPickerCatalog(account, load);
  assert.equal(calls, 1);
  await readPickerCatalog({ ...account, model: 'second' }, load);
  await readPickerCatalog({ ...account, apiKey: 'beta' }, load);
  assert.equal(calls, 3);
  const failed = async () => { calls++; throw new Error('Offline'); };
  await assert.rejects(readPickerCatalog(account, failed, true));
  await assert.rejects(readPickerCatalog(account, load));
  assert.equal(calls, 4);
  await readPickerCatalog(account, load, true);
  assert.equal(calls, 5);
  invalidatePickerReads();
});

test('interleaved model probes coalesce and stale results cannot repopulate an edited connection', async () => {
  const read = cachedModelChoices(async (connectionId, probe) => ({
    connectionId, models: [{id: probe.model}], discoverySucceeded: true,
  }));
  const a = { model: 'a', externalAgent: true };
  const first = read('work', false, a);
  const other = read('work', false, { ...a, model: 'b' });
  assert.equal(read('work', false, a), first);
  await Promise.all([first, other]);
  assert.equal(read.peek('work', a).models[0].id, 'a');
  const stale = read('work', true, a);
  read.invalidate();
  await assert.rejects(stale, /Connection changed/);
  assert.equal(read.peek('work', a), undefined);

  const pending = new Map();
  const delayed = cachedModelChoices((connectionId, probe) => new Promise(resolve => {
    pending.set(probe.model, () => resolve({ connectionId, models: [{id: probe.model}], discoverySucceeded: true }));
  }));
  const older = delayed('work', false, a);
  const refresh = delayed('work', true, { ...a, model: 'b' });
  const newer = delayed('work', false, { ...a, model: 'c' });
  pending.get('b')();
  await refresh;
  pending.get('a')();
  pending.get('c')();
  await assert.rejects(older, /Connection changed/);
  assert.equal((await newer).models[0].id, 'c');
  assert.equal(delayed.peek('work', a), undefined);
});

test('Qwen4 Token Plan preserves the selected level across old catalogs and conversation overrides', () => {
  for (const region of ['cn-beijing', 'ap-southeast-1']) {
    const baseUrl = `https://token-plan.${region}.maas.aliyuncs.com/compatible-mode/v1`;
    const saved = { id: 'fixture', provider: 'qwen', baseUrl, model: 'qwen4-max',
      reasoningEnabled: true, reasoningEffort: 'high', thinkingBudget: 131072 };
    const current = find(saved);
    const old = { ...current.capabilities.reasoning };
    delete old.effortBudgetExclusive;
    const snapshot = { provider: saved.provider, baseUrl, refreshedAt: '2026-12-30',
      descriptors: [{ ...current.descriptor, capabilities: { reasoning: old } }], models: [] };
    const resolved = catalogModelsForSnapshot(snapshot).find(row => row.id === saved.model);
    assert.equal(resolved.capabilities.reasoning.effortBudgetExclusive, true);
    assert.equal(defaultReasoningEffort(resolved.capabilities.reasoning), 'high');
    assert.equal(modelSelectionForConfig(saved).thinkingBudget, null);
    const selection = { model: saved.model, reasoningEffort: 'xhigh', thinkingBudget: 131072 };
    const restore = (modelSelection) => findConfigForConversation([saved],
      { provider: saved.provider, model: saved.model, agentConfigId: saved.id, modelSelection }, null);
    assert.equal(restore(selection).reasoningEffort, 'xhigh');
    assert.equal(restore(selection).thinkingBudget, null);
    for (const thinkingBudget of [8192, 131072]) {
      assert.equal(restore({ ...selection, reasoningEffort: null, thinkingBudget }).thinkingBudget, thinkingBudget);
    }
    assert.equal(modelSelectionForConfig({ ...saved, baseUrl: 'https://example.invalid/v1' }).thinkingBudget, 131072);
  }
});

test('native models project current limits and preserve gated preview identity in the picker', () => {
  const sol = find({ provider: 'open_ai', baseUrl: 'https://api.openai.com/v1', model: 'gpt-6.1-sol' });
  assert.equal(sol.descriptor.limits.contextTokens, 1_050_000);
  assert.equal(sol.descriptor.limits.maxOutputTokens, 128_000);
  assert.equal(sol.capabilities.reasoning.mode, 'always');
  assert.deepEqual(sol.capabilities.reasoning.effortLevels, ['low', 'medium', 'high', 'xhigh', 'max']);
  assert.equal(find({ provider: 'open_ai', baseUrl: 'https://private.example/v1', model: sol.id }), null);
  const minimax = find({ provider: 'open_ai', baseUrl: 'https://api.minimax.io/v1', model: 'MiniMax-M3.1-Flash-Preview' });
  assert.equal(minimax.descriptor.access, 'account_enablement');
  assert.equal(minimax.descriptor.limits.maxOutputTokens, 524_288);
  assert.deepEqual(minimax.descriptor.inputModalities, ['text', 'image']);
  assert.equal(find({ provider: 'open_ai', baseUrl: 'https://api.openai.com/v1', model: minimax.id }), null);
  const stable = find({ provider: 'open_ai', baseUrl: 'https://api.minimax.io/v1', model: 'MiniMax-M3.1-Flash' });
  assert.equal(stable.descriptor.access, 'public');
  assert.equal(stable.capabilities.reasoning.mode, 'always');
  assert.deepEqual(stable.capabilities.reasoning.effortLevels, ['low', 'medium', 'high', 'xhigh', 'max']);
  const us = findProviderPreset({ provider: 'open_ai', baseUrl: 'https://api-us.minimax.io/v1' });
  assert.equal(us.id, 'minimax-us');
  assert.deepEqual(us.models.map(m => m.id), ['MiniMax-M4', 'MiniMax-M4-Highspeed']);
  assert.ok(us.models.every(m => m.descriptor.regions.includes('us') && !m.recommended));
  for (const baseUrl of ['https://api.x.ai/v1', 'https://api.grok.com/v1/']) {
    const grok = find({ provider: 'open_ai', baseUrl, model: 'grok-4.7' });
    assert.equal(grok.descriptor.limits.contextTokens, 500_000);
    assert.equal(find({ provider: 'open_ai', baseUrl, model: 'grok-build-0.1' }), null);
  }
  assert.equal(findProviderPreset({ provider: 'open_ai', baseUrl: 'https://api.grok.com/v1?tenant=other' }), null);
  for (const [provider, baseUrl, model, output, structured] of [
    ['open_ai', 'https://api.minimax.io/v1', 'MiniMax-M4', 262_144, undefined],
    ['open_ai', 'https://api.minimax.io/v1', 'MiniMax-M4-Highspeed', 262_144, undefined],
    ['open_ai', 'https://api-us.minimax.io/v1', 'MiniMax-M4', 262_144, undefined],
    ['open_ai', 'https://api-us.minimax.io/v1', 'MiniMax-M4-Highspeed', 262_144, undefined],
    ['openrouter', 'https://openrouter.ai/api/v1', 'minimax/minimax-m4', 524_288, true],
    ['open_ai', 'https://ai-gateway.vercel.sh/v1', 'minimax/minimax-m4', 1_048_576, true],
    ['open_ai', 'https://tokenhub.tencentmaas.com/v1', 'minimax-m4', 262_144, false],
    ['open_ai', 'https://tokenhub-intl.tencentmaas.com/v1', 'minimax-m4', 262_144, false],
    ['open_ai', 'https://tokenhub-intl.tencentcloudmaas.com/v1', 'minimax-m4', 262_144, false],
    ['open_ai', 'https://tokenhub.tencentmaas.com/v1', 'minimax-m4-highspeed', 262_144, false],
    ['open_ai', 'https://tokenhub-intl.tencentmaas.com/v1', 'minimax-m4-highspeed', 262_144, false],
    ['open_ai', 'https://tokenhub-intl.tencentcloudmaas.com/v1', 'minimax-m4-highspeed', 262_144, false],
  ]) {
    const row = find({ provider, baseUrl, model });
    assert.equal(row.id, model);
    assert.equal(row.recommended, false);
    assert.equal(row.descriptor.limits.contextTokens, baseUrl === 'https://ai-gateway.vercel.sh/v1' ? 1_048_576 : 1_000_000);
    assert.equal(row.descriptor.limits.maxOutputTokens, output);
    assert.equal(row.supportsStructuredOutput, structured);
  }
});

test('gateway reasoning controls and regional hosted models do not leak into direct or subscription routes', () => {
  const economy = { provider: 'open_ai', model: 'deepseek-v4.1-flash-economy' };
  for (const baseUrl of ['https://tokenhub.tencentmaas.com/v1', 'https://tokenhub-intl.tencentmaas.com/v1']) {
    assert.equal(find({ ...economy, baseUrl }).descriptor.limits.maxOutputTokens, 393_216);
    const kimi = find({ ...economy, baseUrl, model: 'kimi-k3.2-flash' });
    assert.equal(kimi.descriptor.access, 'account_enablement');
    assert.equal(kimi.descriptor.limits.maxOutputTokens, 1_000_000);
    assert.ok(kimi.descriptor.capabilities.vision && kimi.descriptor.capabilities.toolCalling);
  }
  for (const baseUrl of ['https://tokenhub-intl.tencentcloudmaas.com/v1', 'https://tokenhub.tencentmaas.com/plan/v3']) {
    assert.equal(find({ ...economy, baseUrl, model: 'kimi-k3.2-flash' }), null);
  }
  assert.equal(find({ ...economy, baseUrl: 'https://tokenhub-intl.tencentcloudmaas.com/v1' }), null);
  const router = { provider: 'openrouter', baseUrl: 'https://openrouter.ai/api/v1' };
  for (const model of ['prime-intellect/intellect-4', 'prime-intellect/intellect-4:free']) {
    const intellect = find({ ...router, model });
    assert.equal(intellect.id, model);
    assert.equal(intellect.recommended, false);
    assert.deepEqual(intellect.capabilities.reasoning.effortLevels, ['low', 'high', 'max']);
  }
  const glimmer = find({ ...router, model: 'meta/muse-glimmer-1.5' });
  assert.deepEqual(glimmer.descriptor.inputModalities, ['text', 'image', 'video']);
  const teeGlimmer = find({ ...router, model: 'meta/muse-glimmer-1.5:tee' });
  assert.deepEqual(teeGlimmer.descriptor.inputModalities, ['text', 'image', 'video']);
  assert.deepEqual(teeGlimmer.capabilities.reasoning.effortLevels, ['low', 'medium', 'high', 'xhigh']);
  assert.equal(teeGlimmer.capabilities.reasoning.defaultEffort, 'medium');
  assert.equal(find({ provider: 'open_ai', baseUrl: 'https://api.meta.ai/v1', model: glimmer.id }), null);
  const helium = find({ provider: 'open_ai', baseUrl: 'https://zenmux.ai/api/v1', model: 'google/gemini-helium' });
  const fugu = find({ provider: 'open_ai', baseUrl: 'https://zenmux.ai/api/v1', model: 'sakana/fugu-max-v2' });
  assert.deepEqual(fugu.descriptor.inputModalities, ['text', 'image']);
  assert.equal(fugu.descriptor.capabilities.vision, true);
  const directStep = find({ provider: 'alibaba_model_studio', baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1', model: 'stepfun/step-5' });
  assert.deepEqual(directStep.capabilities.reasoning.effortLevels, ['low', 'medium', 'high']);
  assert.equal(directStep.descriptor.limits.maxOutputTokens, 65_536);
  assert.equal(find({ provider: 'alibaba_model_studio', baseUrl: 'https://dashscope-intl.aliyuncs.com/compatible-mode/v1', model: 'stepfun/step-5' }), null);
  assert.equal(helium.descriptor.limits.maxOutputTokens, 65_536);
  assert.deepEqual(helium.capabilities.reasoning.effortLevels, []);
  const flash = find({ provider: 'open_ai', baseUrl: 'https://api.qnaigc.com/v1', model: 'kimi-k3.2-flash' });
  assert.equal(flash.id, 'moonshotai/kimi-k3.2-flash');
  assert.equal(flash.descriptor.lifecycle, 'active');
  assert.equal(flash.descriptor.access, 'public');
  assert.equal(flash.recommended, false);
  assert.equal(flash.descriptor.limits.maxOutputTokens, null);
  const direct = find({ provider: 'moonshot', baseUrl: 'https://api.moonshot.cn/v1', model: 'kimi-k3.2-flash' });
  assert.equal(direct.descriptor.lifecycle, 'active');
  assert.equal(direct.descriptor.access, 'public');
  assert.equal(direct.descriptor.limits.maxOutputTokens, 1_048_576);
  assert.equal(direct.recommended, false);
  const vercel = { provider: 'open_ai', baseUrl: 'https://ai-gateway.vercel.sh/v1' };
  for (const [endpoint, model, limit, video] of [
    [router, flash.id, 943_718, true],
    [vercel, flash.id, 943_718, false],
    [router, 'tencent/hy4.1-flash', 65_536, false],
    [vercel, 'tencent/hy4.1-flash', 131_072, true],
  ]) {
    const row = find({ ...endpoint, model });
    assert.equal(row.descriptor.limits.maxOutputTokens, limit);
    assert.equal(row.descriptor.inputModalities.includes('video'), video);
    assert.ok(row.descriptor.capabilities.vision && row.descriptor.capabilities.toolCalling);
    assert.deepEqual(row.capabilities.reasoning.effortLevels,
      model === flash.id ? ['low', 'medium', 'high', 'xhigh', 'max'] : ['none', 'high']);
  }
  // Qiniu can still advertise retired IDs as available in its general list.
  assert.equal(isRemovedProviderModel('qiniu-ai', 'moonshotai/kimi-k2.5'), true);
  assert.equal(isRemovedProviderModel('openrouter', 'moonshotai/kimi-k2.5'), false);
  assert.equal(isRemovedProviderModel('qiniu-ai', 'tencent/hy4-preview'), true);
  assert.equal(isRemovedProviderModel('qiniu-ai', 'tencent/hy4'), false);
  for (const [baseUrl, model] of [
    ['https://ai-gateway.vercel.sh/v1', 'deepseek/deepseek-v4.1-flash-1214-ultrafast'],
    ['https://api.friendli.ai/serverless/v1', 'deepseek-ai/DeepSeek-V4.1-Flash-1214'],
    ['https://zenmux.ai/api/v1', 'meituan/longcat-2.6-flash-preview'],
    ['https://api.qnaigc.com/v1', 'moonshotai/kimi-k3.1-pro'],
  ]) {
    const entry = find({ provider: 'open_ai', baseUrl, model });
    assert.ok(entry.descriptor.capabilities.vision && entry.descriptor.capabilities.toolCalling);
    assert.equal(entry.recommended, false);
  }
  const globalFlow = { provider: 'siliconflow', baseUrl: 'https://api.siliconflow.com/v1' };
  assert.equal(findProviderPreset(globalFlow).id, 'siliconflow-international');
  assert.equal(findProviderPreset({provider:'siliconflow'}).id, 'siliconflow');
  assert.equal(findProviderPreset({ ...globalFlow, baseUrl: globalFlow.baseUrl + '/private' }), null);
  const revision = 'deepseek-ai/DeepSeek-V4.1-Flash-1214';
  const hosted = find({ ...globalFlow, model: revision });
  assert.deepEqual(hosted.descriptor.inputModalities, ['text', 'image']);
  assert.equal(hosted.descriptor.limits.maxOutputTokens, 393_216);
  assert.equal(find({ provider: 'siliconflow', baseUrl: 'https://api.siliconflow.cn/v1', model: revision }), null);
  for (const model of ['inkling-2-small:594b-a17b', 'qwen4:latest', 'muse-glimmer-1.5:latest', 'molmoweb2:latest', 'bonsai-2:latest', 'ornith-1.5:9b']) {
    const local = find({ provider: 'ollama', model });
    assert.equal(local.recommended, false);
    assert.equal(local.descriptor.limits.contextTokens, null);
    assert.deepEqual(local.descriptor.inputModalities, ['text', 'image']);
    assert.equal(local.supportsTools, model !== 'molmoweb2:latest');
  }
  for (const model of ['mistral-5-nano:latest', 'mistral-5-flash:latest', 'nemotron-3.5-lightning:latest', 'ornith:latest']) {
    const local = find({ provider: 'ollama', model });
    assert.deepEqual(local.descriptor.inputModalities, ['text']);
    assert.deepEqual(local.capabilities.reasoning.effortLevels, []);
    assert.equal(local.supportsTools, true);
    assert.equal(local.recommended, false);
  }
  const glm = find({ ...router, model: 'z-ai/glm-5.3-prime' });
  assert.deepEqual(glm.capabilities.reasoning.effortLevels, ['low', 'high', 'max']);
  const qwen = find({ ...router, model: 'qwen/qwen3.8-max-prime' });
  assert.equal(qwen.capabilities.reasoning.mode, 'always');
  assert.equal(qwen.capabilities.reasoning.defaultEffort, 'xhigh');
  assert.equal(find({ ...router, model: 'upstage/solar-mini-4-5' }).capabilities.reasoning.defaultEnabled, false);
  assert.equal(find({ ...router, model: 'upstage/solar-mini-4-5' }).capabilities.reasoning.defaultEffort, 'medium');
  const cn = { provider: 'alibaba_model_studio', baseUrl: 'https://work.cn-beijing.maas.aliyuncs.com/compatible-mode/v1' };
  const sg = { ...cn, baseUrl: 'https://work.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1' };
  assert.equal(find({ ...cn, model: 'ZHIPU/GLM-5.3-FlashX' }).descriptor.limits.maxOutputTokens, 131_072);
  assert.equal(find({ ...sg, model: 'ZHIPU/GLM-5.3-FlashX' }), null);
  assert.equal(find({ ...sg, model: 'deepseek-v4.1-flash' }).descriptor.limits.maxOutputTokens, 393_216);
  const hostedDeepSeek = find({ ...cn, model: 'vanchin/deepseek-v4.1-flash' });
  assert.equal(hostedDeepSeek.descriptor.access, 'account_enablement');
  assert.deepEqual(hostedDeepSeek.capabilities.reasoning.effortLevels, ['low', 'high', 'max']);
  assert.equal(find({ ...sg, model: hostedDeepSeek.id }), null);
  const hostedMimo = find({ ...cn, model: 'xiaomi/mimo-v2.6-pro-ultraspeed' });
  assert.equal(hostedMimo.descriptor.limits.contextTokens, 1_048_576);
  assert.equal(hostedMimo.capabilities.reasoning, null);
  const plan = find({ provider: 'qwen', baseUrl: 'https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1', model: 'deepseek-v4.1-flash' });
  assert.ok(plan, 'the exact Flash route is selectable on Token Plan');
  assert.equal(plan.descriptor.limits.maxOutputTokens, null, 'do not copy a PAYG output limit into Token Plan');
  const snapshot = find({ provider: 'qwen', baseUrl: 'https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1', model: 'deepseek-v4.1-flash-1017' });
  assert.ok(snapshot);
  assert.equal(snapshot.descriptor.limits.maxOutputTokens, null);
});

test('confirmed retirements disappear while still-supported legacy and future shutdowns remain', () => {
  const yi = findProviderPreset({ provider: 'yi', baseUrl: 'https://api.lingyiwanwu.com/v1' });
  assert.equal(yi.models.length, 0);
  assert.equal(retiredProviderTypes.has('yi'), true);
  assert.equal(retiredProviderTypes.has('open_ai'), false);
  assert.equal(retiredProviderTypes.has('custom'), false);
  for (const id of ['yi-large', 'yi-medium', 'yi-spark', 'yi-large-turbo']) assert.equal(isRemovedProviderModel('yi', id), true);
  for (const id of ['doubao-seed-code-preview-251028', 'doubao-seed-1-6-251015', 'doubao-seed-1-6-flash-250828']) assert.equal(isRemovedProviderModel('doubao', id), true);
  assert.equal(isRemovedProviderModel('doubao', 'doubao-seed-2-0-pro-260215'), false);
  assert.ok(find({ provider: 'google', model: 'gemini-2.5-pro' }));
});

for (const [model, vision] of [['antdigital/Ling-3.1-flash', false], ['antdigital/ling-3.2-air', true]]) {
  test(`${model} keeps its Beijing activation and toggle-only reasoning contract`, () => {
    const ling = find({ provider: 'alibaba_model_studio', baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1', model });
    assert.equal(ling.descriptor.limits.contextTokens, 1_048_576);
    assert.equal(ling.descriptor.limits.maxOutputTokens, 262_144);
    assert.equal(ling.descriptor.access, 'account_enablement');
    assert.equal(ling.capabilities.vision, vision);
    assert.equal(ling.capabilities.reasoning.defaultEnabled, true);
    assert.equal(ling.capabilities.reasoning.thinkingBudget, undefined);
    assert.equal(ling.capabilities.reasoning.effortLevels, undefined);
    for (const baseUrl of ['https://dashscope-intl.aliyuncs.com/compatible-mode/v1', 'https://private.example/v1']) {
      assert.equal(find({ provider: 'alibaba_model_studio', baseUrl, model }), null);
    }
  });
}

test('manual embedding dimensions stay bound to the selected route', () => {
  const byId=(provider,id)=>EMBEDDING_PROVIDER_PRESETS.find(p=>p.id===provider).models.find(m=>m.id===id);
  const id='Qwen/Qwen3-Embedding-4B';
  assert.equal(embeddingDimensionsValid(byId('siliconflow-cn',id),2560),true);
  assert.equal(embeddingDimensionsValid(byId('siliconflow-international',id),2560),false);
  assert.equal(embeddingDimensionsValid(byId('cohere','embed-v5.0-fast'),768),true);
  assert.equal(embeddingDimensionsValid(byId('cohere','embed-v4.0'),768),false);
  assert.equal(embeddingDimensionsValid(byId('mistral','mistral-embed'),1536),false);
  assert.equal(embeddingDimensionsValid(byId('mistral','codestral-embed'),3072),true);
  assert.equal(embeddingDimensionsValid(undefined,512),true);
  for(const value of [0,1.5,65537,NaN]) assert.equal(embeddingDimensionsValid(undefined,value),false);
});

test('embedding models keep regional vector dimensions and batch limits', () => {
  const presets = EMBEDDING_PROVIDER_PRESETS;
  const qwen = presets.find(preset => preset.id === 'alibaba-model-studio-cn').models;
  const zhipu = presets.find(preset => preset.id === 'zhipu');
  assert.equal(zhipu.models.find(model => model.id === 'embedding-3').effectiveInputTokens, 3072);
  const embedding2 = zhipu.models.find(model => model.id === 'embedding-2');
  assert.equal(embedding2.effectiveInputTokens * embedding2.maxBatchSize, 8192);
  assert.deepEqual(qwen.find(model => model.id === 'qwen3.7-text-embedding').allowedDimensions, [256, 512, 768, 1024, 1536, 2048, 2560]);
  assert.equal(qwen.find(model => model.id === 'qwen3.7-text-embedding-flash').maxBatchSize, 20);
  const workspace = host => `https://${host}.maas.aliyuncs.com/compatible-mode/v1`;
  const singapore = findEmbeddingProviderPreset(workspace('example.ap-southeast-1'));
  assert.equal(singapore.id, 'alibaba-model-studio-sg');
  assert.deepEqual(singapore.models.find(model => model.id === 'text-embedding-v3').allowedDimensions, [512, 768, 1024]);
  assert.deepEqual(findEmbeddingProviderPreset(workspace('example.cn-hongkong')).models.map(model => model.id), ['text-embedding-v4']);
  assert.equal(findEmbeddingProviderPreset(workspace('token-plan.cn-beijing')), null);
  for (const id of ['embed-v5.0-pro', 'embed-v5.0-fast']) {
    const model = presets.find(preset => preset.id === 'cohere').models.find(model => model.id === id);
    assert.equal(model.dimensions, 2048);
    assert.ok(model.allowedDimensions.includes(1536));
  }
});

test('Qwen models retain region, alias, vision and effort controls in the UI catalog', () => {
  for (const [baseUrl, presetId, region] of [
    ['https://dashscope.aliyuncs.com/compatible-mode/v1', 'alibaba-model-studio', 'cn-beijing'],
    ['https://workspace123.cn-beijing.maas.aliyuncs.com/compatible-mode/v1', 'alibaba-model-studio', 'cn-beijing'],
    ['https://dashscope-intl.aliyuncs.com/compatible-mode/v1', 'qwen-cloud-intl', 'ap-southeast-1'],
    ['https://workspace123.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1', 'qwen-cloud-intl', 'ap-southeast-1'],
  ]) {
    const route = { provider: 'alibaba_model_studio', baseUrl };
    const glm = find({ ...route, model: 'glm-5.4' });
    assert.deepEqual(glm.descriptor.regions, [region]);
    assert.equal(glm.descriptor.limits.contextTokens, 1_048_576);
    assert.equal(glm.descriptor.limits.maxOutputTokens, 131_072);
    assert.equal(glm.supportsTools, true);
    assert.equal(findProviderPreset(route)?.id, presetId);
    assert.equal(findProviderPreset(route)?.models.find(model => model.recommended)?.id, 'qwen4-max');
    const compact = find({ ...route, model: 'qwen4-35b-a3b' });
    assert.equal(compact?.recommended, false);
    assert.deepEqual(compact?.descriptor.regions, [region]);
    assert.deepEqual(compact?.descriptor.inputModalities, ['text', 'image', 'video']);
    assert.equal(compact?.descriptor.limits.contextTokens, 1_000_000);
    assert.equal(compact?.descriptor.limits.maxOutputTokens, 262_144);
    assert.deepEqual(compact?.capabilities.reasoning.effortLevels, ['low', 'high', 'xhigh']);
    assert.equal(compact?.capabilities.reasoning.effortBudgetExclusive, true);
    assert.equal(find({ ...route, model: 'MiniMax/MiniMax-M4' })?.id ?? null,
      region === 'cn-beijing' ? 'MiniMax/MiniMax-M4' : null);
    const max = find({ ...route, model: 'qwen3.8-max-2026-09-02' });
    assert.equal(max?.id, 'qwen3.8-max-0902');
    assert.equal(max?.descriptor.limits.contextTokens, 1_000_000);
    assert.equal(max?.descriptor.limits.maxOutputTokens, 131_072);
    assert.deepEqual(max?.descriptor.regions, [region]);
    const omni = find({ ...route, model: 'qwen3.8-omni-flash' });
    assert.deepEqual(omni?.descriptor.inputModalities, ['text', 'image', 'audio', 'video']);
    assert.deepEqual(omni?.descriptor.outputModalities, ['text']);
    assert.equal(omni?.descriptor.limits.contextTokens, 1_000_000);
    assert.equal(omni?.capabilities.vision, true);
    assert.equal(omni?.capabilities.reasoning.mode, 'optional');
    assert.equal(omni?.capabilities.reasoning.defaultEffort, 'low');
    assert.equal(omni?.capabilities.reasoning.thinkingBudget.enabled, false);
  }
});

test('Qwen4 Max and GLM 5.4 expose their own controls in both Token Plan regions', () => {
  for (const region of ['cn-beijing', 'ap-southeast-1']) {
    const glm = find({
      provider: 'qwen', baseUrl: `https://token-plan.${region}.maas.aliyuncs.com/compatible-mode/v1`, model: 'glm-5.4',
    });
    assert.deepEqual(glm.descriptor.inputModalities, ['text', 'image']);
    assert.equal(glm.descriptor.limits.maxOutputTokens, null);
    assert.deepEqual(glm.capabilities.reasoning.effortLevels, ['low', 'high', 'max']);
    const compact = find({
      provider: 'qwen', baseUrl: `https://token-plan.${region}.maas.aliyuncs.com/compatible-mode/v1`, model: 'qwen4-35b-a3b',
    });
    assert.equal(compact.descriptor.access, 'account_enablement');
    assert.equal(compact.recommended, false);
    assert.equal(compact.descriptor.capabilities.toolCalling, true);
    assert.equal(compact.capabilities.reasoning.effortBudgetExclusive, true);
    const team = find({
      provider: 'qwen', baseUrl: `https://token-plan.${region}.maas.aliyuncs.com/compatible-mode/v1`, model: 'kimi-k3.1-pro',
    });
    assert.equal(team.descriptor.lifecycle, 'gated');
    assert.deepEqual(team.descriptor.inputModalities, ['text', 'image']);
    assert.equal(team.descriptor.limits.maxOutputTokens, null);
    const model = find({
      provider: 'qwen', baseUrl: `https://token-plan.${region}.maas.aliyuncs.com/compatible-mode/v1`, model: 'qwen4-max',
    });
    assert.equal(model.descriptor.access, 'account_enablement');
    assert.deepEqual(model.descriptor.inputModalities, ['text', 'image', 'video']);
    assert.equal(model.descriptor.capabilities.toolCalling, true);
    assert.deepEqual(model.capabilities.reasoning.effortLevels, ['low', 'high', 'xhigh']);
    assert.equal(model.descriptor.limits.maxOutputTokens, 262144);
  }
});

test('Qwen PAYG model metadata cannot leak into subscription, trial, or private routes', () => {
  for (const baseUrl of [
    'https://trial.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1',
    'https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1',
    'https://workspace123.ap-southeast-1.maas.aliyuncs.com.evil.example/compatible-mode/v1',
    'https://workspace123.ap-southeast-1.maas.aliyuncs.com:8443/compatible-mode/v1',
    'https://workspace123.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1?other=1',
  ]) {
    assert.equal(findProviderPreset({ provider: 'alibaba_model_studio', baseUrl }), null);
  }
  assert.equal(find({
    provider: 'qwen',
    baseUrl: 'https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1',
    model: 'qwen3.8-omni-flash',
  }), null);
});

test('Meta, Step and Gemini aliases keep their endpoint-specific reasoning policies', () => {
  const meta = find({ provider: 'open_ai', baseUrl: 'https://api.meta.ai/v1', model: 'muse-wonder-1.0' });
  assert.equal(meta.descriptor.limits.contextTokens, 1048576);
  assert.equal(meta.descriptor.lifecycle, 'preview');
  assert.equal(meta.recommended, false);
  assert.equal(meta.capabilities.reasoning.mode, 'always');
  assert.equal(meta.capabilities.reasoning.defaultEffort, undefined);
  assert.deepEqual(meta.capabilities.reasoning.effortLevels, ['minimal', 'low', 'medium', 'high', 'xhigh', 'max']);
  assert.equal(find({ provider: 'open_ai', baseUrl: 'https://api.openai.com/v1', model: meta.id }), null);
  assert.equal(find({ provider: 'open_ai', baseUrl: 'https://tenant.example/v1', model: meta.id }), null);
  const router = find({ provider: 'openrouter', model: 'meta/muse-wonder' });
  assert.equal(router.descriptor.limits.maxOutputTokens, 943718);
  assert.equal(router.capabilities.reasoning.defaultEffort, 'medium');
  const step = find({ provider: 'openrouter', model: 'stepfun/step-5' });
  assert.equal(step.capabilities.reasoning.defaultEffort, 'max');
  for (const [family, output, highestEffort] of [
    ['carbon', 943718, 'high'], ['hydrogen', 65536, 'xhigh'], ['helium', 65536, 'xhigh'], ['neon', 65536, 'xhigh'],
  ]) {
    const id = `~google/gemini-${family}-latest`;
    const alias = find({ provider: 'openrouter', model: id });
    assert.equal(alias.id, id);
    assert.equal(alias.recommended, false);
    assert.equal(alias.descriptor.limits.maxOutputTokens, output);
    assert.equal(alias.capabilities.reasoning.effortLevels.at(-1), highestEffort);
    assert.equal(find({ provider: 'google', model: id }), null);
  }
  assert.equal(find({ provider: 'openrouter', model: '~google/gemini-hydrogen-latest' }).descriptor.lifecycle, 'legacy');
  for (const id of ['z-ai/glm-4.5', 'z-ai/glm-4.5v', 'z-ai/glm-5-turbo', 'meta/muse-spark-1.3-contributor', 'meta/muse-spark-1.2-contributor']) {
    assert.equal(isRemovedProviderModel('openrouter', id), true);
  }
  assert.equal(isRemovedProviderModel('zhipu', 'glm-5-turbo'), false);
  assert.equal(isRemovedProviderModel('openrouter', 'inclusionai/ling-3.0-flash-sante'), true);
  assert.equal(isRemovedProviderModel('openrouter', 'inclusionai/ling-3.0-flash-sante:free'), true);
  assert.equal(isRemovedProviderModel('openrouter', 'google/gemini-2.5-pro-preview-05-06'), true);
});

test('retired routes are removed while future shutdowns remain deprecated', () => {
  assert.equal(isRemovedProviderModel('mistral', 'zai-glm-5-2'), true);
  const retiredGlm = removedProviderModel('mistral', 'zai-glm-5-2');
  assert.equal(retiredGlm.deprecationDate, '2026-10-31');
  assert.equal(retiredGlm.replacementModelId, 'zai-glm-5-3');
  assert.equal(isRemovedProviderModel('zhipu', 'glm-5.2'), false);
  assert.equal(isRemovedProviderModel('openrouter', 'z-ai/glm-5.2'), false);
  assert.equal(isRemovedProviderModel('openrouter', 'upstage/solar-pro-3'), true);
  const solar = removedProviderModel('openrouter', 'upstage/solar-pro-3');
  assert.equal(solar.deprecationDate, '2026-10-30');
  assert.equal(solar.replacementModelId, 'upstage/solar-pro4');
  assert.ok(find({ provider: 'openrouter', model: solar.replacementModelId }));
  for (const model of ['kimi-k2.7-code', 'kimi-k2.7-code-highspeed', 'kimi-k2.6']) {
    const kimi = find({ provider: 'moonshot', baseUrl: 'https://api.moonshot.ai/v1', model });
    assert.equal(kimi.descriptor.lifecycle, 'deprecated');
    assert.equal(kimi.descriptor.access, 'account_enablement');
    assert.equal(kimi.recommended, false);
    assert.equal(isRemovedProviderModel('moonshot', model), false);
  }
  for (const id of ['MiniMax-M2.7', 'MiniMax-M2.7-highspeed', 'MiniMax-M2.5', 'MiniMax-M2.5-highspeed']) {
    const alias = find({ provider: 'open_ai', baseUrl: 'https://api.minimax.io/v1', model: id });
    assert.equal(alias.descriptor.lifecycle, 'legacy');
    assert.equal(alias.descriptor.access, 'account_enablement');
    assert.equal(alias.descriptor.replacementModelId, 'MiniMax-M3.1-Flash');
    assert.equal(alias.recommended, false);
    assert.equal(isRemovedProviderModel('minimax', id), false);
  }
  assert.equal(isRemovedProviderModel('alibaba-model-studio', 'MiniMax/MiniMax-M2.7'), false);
  for (const id of ['qwen-dashscope-cn','qwen-dashscope-intl']) {
    const rows = images.find(p => p.id === id).models;
    assert.equal(rows.find(m => m.id === 'qwen-image-2.1-turbo').status, 'active');
    for(const [name,limit] of [['qwen-image-2.1-turbo',10],['qwen-image-2.1-pro',10],['qwen-image-3.0',3],['qwen-image-3.0-pro',3]]) {
      const row=rows.find(m=>m.id===name);
      assert.equal(row.capabilities.imageEditing,true);
      assert.equal(row.capabilities.multiReferenceEditing,true);
      assert.equal(row.maxImages,limit);
      assert.deepEqual(row.inputModalities,['text','image']);
    }
  }
  const image1 = images.find(p => p.id === 'openai').models.find(m => m.id === 'gpt-image-1');
  assert.equal(image1.status, 'removed'); assert.equal(image1.deprecationDate, '2026-10-23');
});

test('updated ACP packages remain version-pinned and preserve companion archive metadata', () => {
  for (const id of ['qwen-code', 'copilot-acp']) {
    assert.ok(agents.find(preset => preset.id === id)?.distribution.npx);
  }
  for (const agent of agents.filter(p => p.registryId)) {
    for (const distribution of [agent.distribution.npx, agent.distribution.uvx].filter(Boolean)) {
      assert.ok(['@', '=='].some(separator => distribution.package.endsWith(separator + agent.registryVersion)),
        `${agent.id} pins the exact audited version`);
    }
    for (const binary of Object.values(agent.distribution.binary ?? {})) {
      assert.match(binary.sha256, /^[a-f0-9]{64}$/i, `${agent.id} needs a reviewed archive digest before bundling`);
    }
  }
  const agy = agents.find(p => p.registryId === 'antigravity-acp');
  assert.equal(agy.provider, 'acp_antigravity_acp');
  assert.equal(Object.keys(agy.distribution.binary).length, 6);
  for (const binary of Object.values(agy.distribution.binary)) {
    assert.deepEqual(binary.args, ['acp', '--process-per-session']);
  }
});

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

for (const [provider, id, offMode, effort] of [
  ['anthropic', 'claude-sonnet-5-5', 'between_tools', 'high'],
  ['anthropic', 'claude-sonnet-5-6', undefined, 'medium'],
  ['anthropic', 'claude-opus-5-6', undefined, 'medium'],
  ['openrouter', 'anthropic/claude-sonnet-5.5', undefined, 'high'],
  ['openrouter', 'anthropic/claude-sonnet-5.6', undefined, 'medium'],
  ['openrouter', 'anthropic/claude-opus-5.6', undefined, 'medium'],
  ['openrouter', '~anthropic/claude-sonnet-latest', undefined, 'medium'],
  ['openrouter', '~anthropic/claude-opus-latest', undefined, 'medium'],
]) {
  test(`Claude UI catalog and hydration respect ${provider}/${id}`, () => {
    const preset = PROVIDER_PRESETS.find(preset => preset.id === provider);
    const model = preset.models.find(model => model.id === id);
    assert.ok(model, 'model must be selectable');
    assert.equal(model.descriptor.limits.contextTokens, 1_000_000);
    assert.equal(model.descriptor.limits.maxOutputTokens, 128_000);
    assert.ok(model.descriptor.availableToCredential == null, 'documentation does not prove account access');
    const reasoning = getReasoningCapability({ provider, baseUrl: preset.baseUrl, model: id });
    assert.equal(reasoning?.disabledMode, offMode);
    assert.equal(defaultReasoningEffort(reasoning), effort);
    assert.deepEqual(reasoning?.effortLevels, ['low', 'medium', 'high', 'xhigh', 'max']);
    assert.equal(reasoning?.thinkingBudget?.enabled, false);
    assert.equal(reasoning?.mode, offMode ? 'optional' : 'always');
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
  assert.equal(managed?.descriptor.deprecationDate, '2027-03-30');
  const vertex = PROVIDER_PRESETS.find(preset => preset.id === 'vertex-anthropic');
  assert.equal(vertex.models.some(row => row.id === 'claude-sonnet-4-5@20250929'), false);
  assert.equal(removedProviderModel(vertex.id, 'claude-sonnet-4-5@20250929')?.deprecationDate, '2026-11-30');
});

test('dated OpenRouter retirements preserve route identity and new TEE is distinct', () => {
  const baseUrl = 'https://openrouter.ai/api/v1', provider = 'openrouter';
  const ids = ['microsoft/phi-4','mistralai/codestral-2508'];
  const snapshot = {provider,baseUrl,refreshedAt:'2027-01-01',liveDiscoverySucceeded:true,models:ids.map(id=>({id,name:id}))};
  const exact = resolveProviderModelCatalog(snapshot);
  for (const id of ids) {
    assert.equal(exact.isRemoved(id), true);
    assert.equal(exact.canSuggest(id), false);
    assert.equal(removedProviderModel(provider,id)?.deprecationDate, '2026-12-31');
    assert.equal(removedProviderModel(provider,id)?.replacementModelId, undefined);
  }
  const custom = resolveProviderModelCatalog({...snapshot,baseUrl:'https://private.example/v1'});
  assert.ok(ids.every(id=>!custom.isRemoved(id)));
  const tee = PROVIDER_PRESETS.find(p=>p.id===provider).models.find(m=>m.id==='z-ai/glm-5.4:tee');
  assert.deepEqual(tee?.descriptor.inputModalities,['text','image','video']);
  assert.equal(tee?.descriptor.limits.contextTokens,262144);
  assert.equal(tee?.descriptor.limits.maxOutputTokens,131072);
  assert.equal(tee?.recommended,false);
});

test('OpenRouter publishes exact chat variants and keeps their lifecycle independent', () => {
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

test('OpenRouter TEE and free routes keep separate saved and active identities', () => {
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

test('Baidu Qwen3 fixed dimensions are enforced at the picker boundary', () => {
  const preset = findEmbeddingProviderPreset('https://qianfan.baidubce.com/v2');
  assert.ok(preset);
  for (const [id, dimensions] of [
    ['qwen3-embedding-0.6b', 1024],
    ['qwen3-embedding-4b', 2560],
    ['qwen3-embedding-8b', 4096],
  ]) {
    const model = preset.models.find(row => row.id === id);
    assert.ok(model, id);
    assert.equal(model.descriptor.access, 'account_enablement');
    assert.equal(embeddingDimensionsValid(model, dimensions), true);
    assert.equal(embeddingDimensionsValid(model, dimensions - 1), false);
    assert.equal(model.recommended, false);
  }
});

test('TokenHub embeddings match the selected account and fixed output size', () => {
  for (const baseUrl of ['https://tokenhub.tencentmaas.com/v1', 'https://tokenhub-intl.tencentcloudmaas.com/v1']) {
    const preset = findEmbeddingProviderPreset(baseUrl);
    assert.ok(preset);
    for (const [id, dimensions] of [['kinfra-text-embedding-0.6b', 1024], ['kinfra-text-embedding-4b', 2560]]) {
      const model = preset.models.find(row => row.id === id);
      assert.ok(model);
      assert.equal(model.maxInputCharacters, 2000);
      assert.equal(embeddingDimensionsValid(model, dimensions), true);
      assert.equal(embeddingDimensionsValid(model, dimensions - 1), false);
    }
  }
  assert.equal(findEmbeddingProviderPreset('https://tokenhub-intl.tencentmaas.com/v1'), null);
});
