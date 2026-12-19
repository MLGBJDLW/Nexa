import assert from 'node:assert/strict';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

// Resolve through Vite, which owns the esbuild dependency under strict pnpm.
const { build } = createRequire(import.meta.resolve('vite'))('esbuild');

// Bundle the actual UI catalog (including its shared JSON) as Vite does.
const compiled = await build({
  entryPoints: [fileURLToPath(new URL('../src/lib/providerPresets.ts', import.meta.url))],
  bundle: true,
  platform: 'node',
  format: 'esm',
  write: false,
});
const { findProviderPreset, findProviderModelPreset } = await import(
  `data:text/javascript;base64,${Buffer.from(compiled.outputFiles[0].text).toString('base64')}`
);

test('Qwen September models retain region, alias, vision and effort controls in the UI catalog', () => {
  for (const [baseUrl, presetId, region] of [
    ['https://dashscope.aliyuncs.com/compatible-mode/v1', 'alibaba-model-studio', 'cn-beijing'],
    ['https://workspace123.cn-beijing.maas.aliyuncs.com/compatible-mode/v1', 'alibaba-model-studio', 'cn-beijing'],
    ['https://dashscope-intl.aliyuncs.com/compatible-mode/v1', 'qwen-cloud-intl', 'ap-southeast-1'],
    ['https://workspace123.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1', 'qwen-cloud-intl', 'ap-southeast-1'],
  ]) {
    const route = { provider: 'alibaba_model_studio', baseUrl };
    const glm = findProviderModelPreset({ ...route, model: 'glm-5.4' });
    assert.deepEqual(glm.descriptor.regions, [region]);
    assert.equal(glm.descriptor.limits.contextTokens, 1_048_576);
    assert.equal(glm.descriptor.limits.maxOutputTokens, 131_072);
    assert.equal(glm.supportsTools, true);
    assert.equal(findProviderPreset(route)?.id, presetId);
    assert.equal(findProviderPreset(route)?.models.find(model => model.recommended)?.id, 'qwen4-max');
    const compact = findProviderModelPreset({ ...route, model: 'qwen4-35b-a3b' });
    assert.equal(compact?.recommended, false);
    assert.deepEqual(compact?.descriptor.regions, [region]);
    assert.deepEqual(compact?.descriptor.inputModalities, ['text', 'image', 'video']);
    assert.equal(compact?.descriptor.limits.contextTokens, 1_000_000);
    assert.equal(compact?.descriptor.limits.maxOutputTokens, 262_144);
    assert.deepEqual(compact?.capabilities.reasoning.effortLevels, ['low', 'high', 'xhigh']);
    assert.equal(compact?.capabilities.reasoning.effortBudgetExclusive, true);
    assert.equal(findProviderModelPreset({ ...route, model: 'MiniMax/MiniMax-M4' })?.id ?? null,
      region === 'cn-beijing' ? 'MiniMax/MiniMax-M4' : null);
    const max = findProviderModelPreset({ ...route, model: 'qwen3.8-max-2026-09-02' });
    assert.equal(max?.id, 'qwen3.8-max-0902');
    assert.equal(max?.descriptor.limits.contextTokens, 1_000_000);
    assert.equal(max?.descriptor.limits.maxOutputTokens, 131_072);
    assert.deepEqual(max?.descriptor.regions, [region]);
    const omni = findProviderModelPreset({ ...route, model: 'qwen3.8-omni-flash' });
    assert.deepEqual(omni?.descriptor.inputModalities, ['text', 'image', 'audio', 'video']);
    assert.deepEqual(omni?.descriptor.outputModalities, ['text']);
    assert.equal(omni?.descriptor.limits.contextTokens, 1_000_000);
    assert.equal(omni?.capabilities.vision, true);
    assert.equal(omni?.capabilities.reasoning.mode, 'optional');
    assert.equal(omni?.capabilities.reasoning.defaultEffort, 'low');
    assert.equal(omni?.capabilities.reasoning.thinkingBudget.enabled, false);
  }
});

test('Qwen4 Max exposes its GA chat controls in both Token Plan regions', () => {
  for (const region of ['cn-beijing', 'ap-southeast-1']) {
    const glm = findProviderModelPreset({
      provider: 'qwen', baseUrl: `https://token-plan.${region}.maas.aliyuncs.com/compatible-mode/v1`, model: 'glm-5.4',
    });
    assert.deepEqual(glm.descriptor.inputModalities, ['text', 'image']);
    assert.equal(glm.descriptor.limits.maxOutputTokens, null);
    assert.deepEqual(glm.capabilities.reasoning.effortLevels, ['low', 'high', 'max']);
    assert.equal(findProviderModelPreset({
      provider: 'qwen', baseUrl: `https://token-plan.${region}.maas.aliyuncs.com/compatible-mode/v1`, model: 'qwen4-35b-a3b',
    }), null);
    const model = findProviderModelPreset({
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
  assert.equal(findProviderModelPreset({
    provider: 'qwen',
    baseUrl: 'https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1',
    model: 'qwen3.8-omni-flash',
  }), null);
});
