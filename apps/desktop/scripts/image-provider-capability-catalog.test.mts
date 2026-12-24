import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';

import { extractImageProviderPresets, mergeOpenRouterImageDiscovery } from '../src/lib/imageProviderCapabilityCatalog.ts';
import type { CapabilityPackageView } from '../src/types/conversation.ts';

const rawRuntimePreset = {
  id: 'openai',
  name: 'OpenAI Images',
  provider: 'open_ai',
  apiStyle: 'openai_images',
  baseUrl: 'https://api.openai.com/v1',
  requiresApiKey: true,
  description: 'Runtime capability catalog fixture',
  models: [
    {
      id: 'gpt-image-2',
      name: 'GPT Image 2',
      recommended: true,
    },
  ],
  sizeOptions: [{ value: '1024x1024', label: '1024 x 1024' }],
  qualityOptions: ['high'],
  outputFormats: ['png'],
};

test('runtime image provider models are hydrated before the catalog picker reads modalities', () => {
  const capabilityPackage = {
    providerCatalogs: [
      {
        id: 'imageProviders',
        label: 'Image providers',
        itemKind: 'imageProviderPreset',
        items: [rawRuntimePreset],
      },
    ],
  } as unknown as CapabilityPackageView;

  const presets = extractImageProviderPresets(capabilityPackage, []);
  const descriptor = presets[0].models[0].descriptor;

  assert.deepEqual(descriptor.inputModalities, ['text']);
  assert.deepEqual(descriptor.outputModalities, ['image']);
  assert.equal(descriptor.providerId, 'openai');
  assert.deepEqual(descriptor.endpointIds, ['image:openai']);
  assert.deepEqual(descriptor.regions, ['global']);
  assert.deepEqual(descriptor.limits.supportedSizes, ['1024x1024']);
  assert.deepEqual(descriptor.limits.outputFormats, ['png']);
});

test('malformed runtime descriptors are reprojected instead of reaching the picker', () => {
  const capabilityPackage = {
    providerCatalogs: [
      {
        id: 'imageProviders',
        label: 'Image providers',
        itemKind: 'imageProviderPreset',
        items: [
          {
            ...rawRuntimePreset,
            models: [{ ...rawRuntimePreset.models[0], descriptor: {} }],
          },
        ],
      },
    ],
  } as unknown as CapabilityPackageView;

  const presets = extractImageProviderPresets(capabilityPackage, []);
  const descriptor = presets[0].models[0].descriptor;

  assert.deepEqual(descriptor.inputModalities, ['text']);
  assert.deepEqual(descriptor.outputModalities, ['image']);
});

test('native image catalog preserves per-model options and the xAI protocol', () => {
  const presets = extractImageProviderPresets({ providerCatalogs: [{ id: 'imageProviders', items: [{
    ...rawRuntimePreset, id: 'xai', apiStyle: 'xai_images', baseUrl: 'https://api.x.ai/v1',
    models: [{ id: 'grok-imagine-image-2.0', name: 'Grok Imagine Image 2.0', qualityOptions: ['auto', 'low', 'medium'], sizeOptions: [{ value: '16:9|2k', label: 'Landscape 2K' }] }],
  }] }] } as unknown as CapabilityPackageView, []);
  assert.equal(presets[0].apiStyle, 'xai_images');
  assert.deepEqual(presets[0].models[0].qualityOptions, ['auto', 'low', 'medium']);
  assert.deepEqual(presets[0].models[0].sizeOptions, [{ value: '16:9|2k', label: 'Landscape 2K' }]);
  assert.deepEqual(presets[0].models[0].descriptor.limits.supportedSizes, ['16:9|2k']);
  assert.deepEqual(presets[0].models[0].descriptor.outputModalities, ['image']);
});


test('model output formats override the provider fallback in image descriptors', () => {
  const capabilityPackage = { providerCatalogs: [{ id: 'imageProviders', items: [{ ...rawRuntimePreset, models: [{ ...rawRuntimePreset.models[0], outputFormats: ['jpeg'] }] }] }] } as unknown as CapabilityPackageView;
  const model = extractImageProviderPresets(capabilityPackage, [])[0].models[0];
  assert.deepEqual(model.outputFormats, ['jpeg']);
  assert.deepEqual(model.descriptor.limits.outputFormats, ['jpeg']);
});

test('Riverflow fallback matches its raster editing contract and Gemini keeps deprecated access', () => {
  const items = JSON.parse(readFileSync(new URL('../../../shared/image-provider-presets.json', import.meta.url), 'utf8'));
  const presets = extractImageProviderPresets({ providerCatalogs: [{ id: 'imageProviders', items }] } as unknown as CapabilityPackageView, []);
  const seedream = presets.find(provider => provider.id === 'openrouter-images')!.models.find(model => model.id === 'bytedance-seed/seedream-5-5')!;
  assert.deepEqual(seedream.descriptor.inputModalities, ['text', 'image']);
  assert.equal(seedream.supportedParameters?.input_references?.max, 10);
  assert(seedream.sizeOptions?.some(option => option.value === '9:19.5|1.5K'));
  for (const id of ['sourceful/riverflow-v2.6-pro', 'sourceful/riverflow-v2.7-pro', 'meta/muse-image-2']) {
    const model = presets.find(provider => provider.id === 'openrouter-images')!.models.find(model => model.id === id)!;
    assert.deepEqual(model.descriptor.inputModalities, ['text', 'image']);
    assert.deepEqual(model.outputFormats, ['png', 'jpeg', 'webp']);
    assert.ok(model.sizeOptions?.some(option => option.value === '4:5|4K'));
    assert.equal(model.supportedParameters?.input_references?.max, 10);
  }
  for (const id of ['minimax/minimax-h3-image', 'minimax/minimax-h3-image-highspeed']) {
    const h3 = presets.find(provider => provider.id === 'openrouter-images')!.models.find(model => model.id === id)!;
    assert.deepEqual(h3.descriptor.inputModalities, ['text', 'image']);
    assert.ok(h3.sizeOptions?.some(option => option.value === '4:5|4K'));
    assert.equal((h3.supportedParameters?.input_references as {max:number}).max, 16);
  }
  const gemini = presets.find(provider => provider.id === 'google-gemini')!.models.find(model => model.id === 'gemini-3.1-flash-image')!;
  assert.equal(gemini.descriptor.lifecycle, 'deprecated');
  assert.equal(gemini.recommended, false);
});

test('OpenRouter image sunsets preserve exact selections and never point free at paid', () => {
  const items = JSON.parse(readFileSync(new URL('../../../shared/image-provider-presets.json', import.meta.url), 'utf8'));
  const catalogs = extractImageProviderPresets({ providerCatalogs: [{ id: 'imageProviders', items }] } as unknown as CapabilityPackageView, []);
  const router = catalogs.find(preset => preset.id === 'openrouter-images')!;
  for (const [id, lifecycle, deadline] of [
    ['openai/gpt-image-1-mini', 'removed', '2026-12-01'],
    ['openai/gpt-5-image-mini', 'removed', '2026-12-01'],
    ['openai/gpt-5-image', 'removed', '2026-12-11'],
    ['openai/gpt-image-2', 'deprecated', '2027-02-10'],
  ]) {
    const model = router.models.find(row => row.id === id)!;
    assert.equal(model.descriptor.id, id);
    assert.equal(model.descriptor.lifecycle, lifecycle);
    assert.equal(model.descriptor.deprecationDate, deadline);
    assert.equal(model.descriptor.replacementModelId, null);
    assert.equal(model.descriptor.recommended, false);
  }
  const free = router.models.find(row => row.id === 'recraft/recraft-v4.1-flash-v2:free')!;
  const paid = router.models.find(row => row.id === 'recraft/recraft-v4.1-flash-v2')!;
  assert.deepEqual(free.descriptor.inputModalities, ['text']);
  assert.deepEqual(free.descriptor.outputModalities, ['image']);
  assert.equal(paid.descriptor.lifecycle, 'active');
  assert.equal(paid.descriptor.deprecationDate, null);
  for (const id of ['microsoft/mai-image-2.7', 'microsoft/mai-image-2.7-flash']) {
    const sibling = router.models.find(row => row.id === id)!;
    assert.equal(sibling.descriptor.lifecycle, 'active');
    assert.equal(sibling.descriptor.deprecationDate, null);
    assert.equal(sibling.descriptor.recommended, false);
  }
});

test('OpenRouter retirement tombstones survive missing and stale discovery without route aliases', () => {
  const items = JSON.parse(readFileSync(new URL('../../../shared/image-provider-presets.json', import.meta.url), 'utf8'));
  const catalogs = extractImageProviderPresets({ providerCatalogs: [{ id: 'imageProviders', items }] } as unknown as CapabilityPackageView, []);
  const router = catalogs.find(preset => preset.id === 'openrouter-images')!;
  const retiredIds = ['microsoft/mai-image-2.5', 'microsoft/mai-image-2.5-pro', 'recraft/recraft-v4.1-flash-v2:free'];
  const selection = retiredIds[2];
  const runtime = { ...router, models: router.models.filter(row => !retiredIds.includes(row.id)) };
  const controls = ['microsoft/mai-image-2.7', 'microsoft/mai-image-2.7-flash', 'recraft/recraft-v4.1-flash-v2'];
  const live = controls.map(id => ({ id, name: id }));
  for (const rows of [live, [...live, { id: selection, name: 'Stale live row', status: 'active', recommended: true }]]) {
    const merged = mergeOpenRouterImageDiscovery(runtime, rows, catalogs);
    for (const [index, id] of retiredIds.entries()) {
      const matches = merged.models.filter(row => row.id === id);
      assert.equal(matches.length, 1);
      assert.equal(matches[0].descriptor.lifecycle, 'removed');
      assert.equal(matches[0].descriptor.deprecationDate, index === 2 ? '2026-11-28' : '2026-11-27');
      assert.equal(matches[0].descriptor.replacementModelId, null);
      assert.equal(matches[0].recommended, false);
    }
    assert.deepEqual(merged.models.filter(row => row.descriptor.lifecycle !== 'removed').map(row => row.id), controls);
  }
});

test('GPT Image 1 unavailable on OpenRouter remains a tombstone even with a stale listing', () => {
  const items = JSON.parse(readFileSync(new URL('../../../shared/image-provider-presets.json', import.meta.url), 'utf8'));
  const catalogs = extractImageProviderPresets({ providerCatalogs: [{ id: 'imageProviders', items }] } as unknown as CapabilityPackageView, []);
  const id = 'openai/gpt-image-1';
  const router = catalogs.find(preset => preset.id === 'openrouter-images')!;
  const runtime = { ...router, models: router.models.filter(row => row.id !== id) };
  const merged = mergeOpenRouterImageDiscovery(runtime, [{ id, name: 'Stale GPT Image 1', status: 'active', recommended: true }], catalogs);
  const matches = merged.models.filter(row => row.id === id);
  assert.equal(matches.length, 1);
  assert.equal(matches[0].descriptor.lifecycle, 'removed');
  assert.equal(matches[0].descriptor.replacementModelId, null);
  assert.equal(matches[0].recommended, false);
});
