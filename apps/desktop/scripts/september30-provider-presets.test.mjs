import assert from 'node:assert/strict';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const { build } = createRequire(import.meta.resolve('vite'))('esbuild');
async function loadPresets(filename) {
  const compiled = await build({ entryPoints: [fileURLToPath(new URL(filename, import.meta.url))], bundle: true, platform: 'node', format: 'esm', write: false });
  return import(`data:text/javascript;base64,${Buffer.from(compiled.outputFiles[0].text).toString('base64')}`);
}
const { findProviderModelPreset: find, findProviderPreset, isRemovedProviderModel, retiredProviderTypes } = await loadPresets('../src/lib/providerPresets.ts');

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
    ['open_ai', 'https://ai-gateway.vercel.sh/v1', 'minimax/minimax-m4', 262_144, true],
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
    assert.equal(row.descriptor.limits.contextTokens, 1_000_000);
    assert.equal(row.descriptor.limits.maxOutputTokens, output);
    assert.equal(row.supportsStructuredOutput, structured);
  }
});

test('gateway reasoning controls and regional hosted models do not leak into direct or subscription routes', () => {
  const economy = { provider: 'open_ai', model: 'deepseek-v4.1-flash-economy' };
  for (const baseUrl of ['https://tokenhub.tencentmaas.com/v1', 'https://tokenhub-intl.tencentmaas.com/v1']) {
    assert.equal(find({ ...economy, baseUrl }).descriptor.limits.maxOutputTokens, 393_216);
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
  assert.equal(find({ provider: 'open_ai', baseUrl: 'https://api.meta.ai/v1', model: glimmer.id }), null);
  const helium = find({ provider: 'open_ai', baseUrl: 'https://zenmux.ai/api/v1', model: 'google/gemini-helium' });
  assert.equal(helium.descriptor.limits.maxOutputTokens, 65_536);
  assert.deepEqual(helium.capabilities.reasoning.effortLevels, []);
  for (const model of ['qwen4:latest', 'muse-glimmer-1.5:latest', 'molmoweb2:latest']) {
    const local = find({ provider: 'ollama', model });
    assert.equal(local.recommended, false);
    assert.equal(local.descriptor.limits.contextTokens, null);
    assert.deepEqual(local.descriptor.inputModalities, ['text', 'image']);
    assert.equal(local.supportsTools, model !== 'molmoweb2:latest');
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
  assert.ok(plan, 'Token Plan added this exact model in the October catalog');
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

test('embedding models keep regional vector dimensions and batch limits', async () => {
  const { EMBEDDING_PROVIDER_PRESETS: presets, findEmbeddingProviderPreset } = await loadPresets('../src/lib/embeddingProviderPresets.ts');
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
