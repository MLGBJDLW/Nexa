import {
  attachModelDescriptors,
  catalogEndpointIdForSelection,
  endpointIdForSavedSelection,
  inferModelCatalogRegion,
  isImplicitDefaultEligible,
  modelDescriptorFacts,
  normalizeModelEndpointUrl,
  resolveExplicitModelSelection,
  selectImplicitDefault,
  shouldUseCatalogModelSelect,
  type ModelDescriptor,
} from '../src/lib/modelCatalog';
import { providerModelCatalogCacheKey, type ProviderModelCatalogSnapshot } from '../src/lib/providerModelCatalog';
import { resolveProviderModelCatalog } from '../src/lib/providerPresets';
// @ts-expect-error The contract runner intentionally omits Node ambient types.
import { readFileSync } from 'node:fs';
// @ts-expect-error The contract runner intentionally omits Node ambient types.
import { join } from 'node:path';

function assert(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

function assertEqual<T>(actual: T, expected: T, message: string): void {
  assert(Object.is(actual, expected), `${message}: expected ${String(expected)}, got ${String(actual)}`);
}

function descriptor(overrides: Partial<ModelDescriptor>): ModelDescriptor {
  return {
    schemaVersion: 2,
    id: 'model',
    aliases: [],
    displayName: 'Model',
    providerId: 'provider',
    family: 'model',
    version: null,
    lifecycle: 'active',
    access: 'public',
    regions: ['global'],
    endpointIds: ['text:provider'],
    endpointKinds: ['text'],
    inputModalities: ['text'],
    outputModalities: ['text'],
    capabilities: {},
    limits: {},
    pricingRef: null,
    releaseDate: null,
    deprecationDate: null,
    replacementModelId: null,
    source: 'official',
    lastVerifiedAt: '2026-08-01',
    productReadiness: 'product_ready',
    availableToCredential: true,
    recommended: false,
    ...overrides,
  };
}

function testImplicitDefaultsRespectLifecycleAccessAndReadiness(): void {
  const models = [
    { id: 'preview', descriptor: descriptor({ id: 'preview', lifecycle: 'preview', recommended: true }) },
    { id: 'gated', descriptor: descriptor({ id: 'gated', lifecycle: 'gated', recommended: true }) },
    { id: 'known', descriptor: descriptor({ id: 'known', productReadiness: 'known', recommended: true }) },
    { id: 'ready', descriptor: descriptor({ id: 'ready' }) },
  ];

  assertEqual(selectImplicitDefault(models)?.id, 'ready', 'only the safe product-ready model should default');
  assertEqual(isImplicitDefaultEligible(models[0].descriptor), false, 'preview must be explicit');
}

function testLegacyImagePresetProjectsCanonicalMetadata(): void {
  const [model] = attachModelDescriptors(
    [{
      id: 'qwen-image-3.0-pro',
      name: 'Qwen Image 3.0 Pro (Limited Preview)',
      recommended: false,
      source: 'official',
      status: 'preview',
      access: 'application',
      productReadiness: 'known',
    }],
    {
      surface: 'image',
      providerId: 'alibaba_model_studio',
      endpointId: 'image:qwen-dashscope-cn',
      region: 'cn-beijing',
      apiStyle: 'dashscope_multimodal',
      outputFormats: ['png'],
      supportedSizes: ['2048x2048'],
    },
  );

  assertEqual(model.descriptor.lifecycle, 'preview', 'lifecycle should survive projection');
  assertEqual(model.descriptor.access, 'application', 'access should survive projection');
  assertEqual(model.descriptor.outputModalities[0], 'image', 'image models should output image');
  assertEqual(model.descriptor.capabilities.imageGeneration, true, 'surface capability should be explicit');
  assertEqual(model.descriptor.limits.outputFormats?.[0], 'png', 'provider limits should project');
}

function testRecommendationDoesNotFabricateProductReadiness(): void {
  const [model] = attachModelDescriptors(
    [{ id: 'unverified', name: 'Unverified', recommended: true }],
    { surface: 'text', providerId: 'provider', endpointId: 'text:provider' },
  );

  assertEqual(model.descriptor.productReadiness, 'known', 'recommendation is not readiness evidence');
  assertEqual(isImplicitDefaultEligible(model.descriptor), false, 'unverified models must not default');
}

function testSettingsFactsExposeLifecycleAccessCapabilitiesAndAvailability(): void {
  const facts = modelDescriptorFacts(descriptor({
    lifecycle: 'deprecated',
    access: 'application',
    inputModalities: ['text', 'image'],
    outputModalities: ['image'],
    capabilities: { toolCalling: true, reasoning: { effortLevels: ['high'] }, asyncJobs: true },
    replacementModelId: 'model-v2',
    availableToCredential: false,
  }));

  for (const expected of [
    'lifecycle:deprecated',
    'readiness:product_ready',
    'access:application',
    'region:global',
    'io:text+image→image',
    'tools:true',
    'reasoning:true',
    'realtime:false',
    'async:true',
    'source:official',
    'verified:2026-08-01',
    'replacement:model-v2',
    'credential:unavailable',
  ]) {
    assert(facts.includes(expected), `settings facts should include ${expected}`);
  }
}

function testEndpointIdentityRequiresAnExactBaseUrlMatch(): void {
  const selected = descriptor({ endpointIds: ['text:openai'] });
  assertEqual(
    catalogEndpointIdForSelection(
      selected,
      'https://api.openai.com/v1',
      'https://api.openai.com/v1/',
    ),
    'text:openai',
    'normalized official URLs should retain the stable catalog endpoint',
  );
  assertEqual(
    catalogEndpointIdForSelection(
      selected,
      'https://api.openai.com/v1',
      'https://custom.example.test/v1',
    ),
    null,
    'a custom URL must not inherit the public OpenAI endpoint identity',
  );
  assert(
    providerModelCatalogCacheKey('open_ai', 'https://example.test/TenantA', 'key')
      !== providerModelCatalogCacheKey('open_ai', 'https://example.test/tenanta', 'key'),
    'case-sensitive paths must use isolated catalog cache keys',
  );
  assertEqual(
    normalizeModelEndpointUrl('HTTPS://EXAMPLE.TEST/TenantA/?workspace=A/'),
    'https://example.test/TenantA?workspace=A/',
    'normalization should lowercase the origin while preserving path/query case and suffixes',
  );
}

function testSavedExternalEndpointIdentityRequiresAnUnchangedScope(): void {
  const baseInput = {
    descriptor: null,
    catalogBaseUrl: null,
    configuredBaseUrl: 'https://tenant.example.test/TenantA/v1',
    persistedEndpointId: 'text:tenant-a',
    persistedProvider: 'open_ai',
    persistedBaseUrl: 'https://tenant.example.test/TenantA/v1/',
    currentProvider: 'open_ai',
  };
  assertEqual(
    endpointIdForSavedSelection(baseInput),
    'text:tenant-a',
    'an unchanged external endpoint identity should round-trip through the edit form',
  );
  assertEqual(
    endpointIdForSavedSelection({
      ...baseInput,
      configuredBaseUrl: 'https://tenant.example.test/TenantB/v1',
    }),
    null,
    'editing the endpoint URL must not retain a stale external identity',
  );
  assertEqual(
    endpointIdForSavedSelection({ ...baseInput, currentProvider: 'anthropic' }),
    null,
    'editing the provider must not retain a stale external identity',
  );
}

function testWizardRequiresAnExplicitNonEmptyModel(): void {
  const models = [{ id: 'known-model' }];
  assertEqual(resolveExplicitModelSelection(models, ''), null, 'an empty wizard model must not resolve');
  assertEqual(
    resolveExplicitModelSelection(models, 'known-model')?.id,
    'known-model',
    'an explicit wizard choice should resolve',
  );
}

function testUncataloguedImageModelsRemainEditable(): void {
  const models = [{ id: 'curated-image-model' }];
  assertEqual(
    shouldUseCatalogModelSelect('', models),
    true,
    'an empty image model should require an explicit curated selection',
  );
  assertEqual(
    shouldUseCatalogModelSelect('curated-image-model', models),
    true,
    'a curated image model should use the metadata-rich select',
  );
  assertEqual(
    shouldUseCatalogModelSelect('account-custom-image-model', models),
    false,
    'an uncatalogued saved image model should retain the editable text input',
  );
}

function testGlm53AndDeepSeekCurrentModelsExposeOfficialCapabilities(): void {
  type RawPreset = {
    id: string;
    provider: string;
    baseUrl: string;
    models: Array<Parameters<typeof attachModelDescriptors>[0][number]>;
  };
  const presets = JSON.parse(readFileSync(
    join(process.cwd(), '..', '..', 'shared', 'provider-presets.json'),
    'utf8',
  )) as RawPreset[];
  const findPreset = (provider: string, baseUrl: string) => presets.find(
    preset => preset.provider === provider && normalizeModelEndpointUrl(preset.baseUrl) === normalizeModelEndpointUrl(baseUrl),
  );
  const zhipu = findPreset('zhipu', 'https://open.bigmodel.cn/api/paas/v4');
  assert(zhipu, 'the ordinary Zhipu Model API preset should exist');
  const models = attachModelDescriptors(zhipu.models, {
    surface: 'text',
    providerId: zhipu.id,
    endpointId: `text:${zhipu.id}`,
    apiStyle: 'openai_chat',
  });
  assertEqual(selectImplicitDefault(models)?.id, 'glm-5.4', 'New Model API connections should select GLM-5.4');
  for (const id of ['glm-5.4', 'glm-5.3']) {
    const model = models.find(candidate => candidate.id === id);
    assert(model, id + ' should be discoverable');
    assertEqual(model.descriptor.lifecycle, 'active', id + ' is active');
    assertEqual(model.descriptor.productReadiness, 'product_ready', id + ' is product ready');
    assertEqual(model.descriptor.availableToCredential, true, id + ' Model API availability');
    assertEqual(model.descriptor.limits.contextTokens, 1_000_000, id + ' official context');
    assertEqual(model.descriptor.limits.maxOutputTokens, 131_072, id + ' official output limit');
    const reasoning = model.capabilities?.reasoning as {mode?: string; defaultEffort?: string} | undefined;
    assertEqual(reasoning?.mode, 'always', id + ' mandatory reasoning');
    assertEqual(reasoning?.defaultEffort, 'max', id + ' default effort');
  }

  const directFlash = models.find(candidate => candidate.id === 'glm-5.3-flash');
  assert(directFlash, 'the direct GLM-5.3-Flash model should be listed');
  assertEqual(directFlash.descriptor.limits.contextTokens, 1_000_000, 'direct Flash context');
  assertEqual(directFlash.descriptor.limits.maxOutputTokens, 131_072, 'direct Flash output');
  assert(directFlash.descriptor.inputModalities.includes('image'), 'direct Flash should accept images');
  assert(
    !directFlash.descriptor.inputModalities.includes('video'),
    'catalog claims must stop at Nexa current text/image wire support',
  );
  assertEqual(directFlash.descriptor.capabilities.vision, true, 'direct Flash vision capability');

  const zhipuInternational = findPreset('zhipu', 'https://api.z.ai/api/paas/v4');
  assert(zhipuInternational, 'the international Z.ai Model API preset should exist');
  assertEqual(zhipuInternational.id, 'zhipu-intl', 'international Z.ai endpoint identity');
  assertEqual(
    inferModelCatalogRegion(zhipuInternational.baseUrl),
    'international',
    'international Z.ai endpoint region',
  );
  assertEqual(
    inferModelCatalogRegion('https://api.z.ai.evil.example/api/paas/v4'),
    'global',
    'edited lookalike endpoints must not inherit the Z.ai region',
  );
  assert(zhipuInternational.id !== zhipu.id, 'China and international presets must stay distinct');
  const internationalModels = attachModelDescriptors(zhipuInternational.models, {
    surface: 'text',
    providerId: zhipuInternational.id,
    endpointId: `text:${zhipuInternational.id}`,
    apiStyle: 'openai_chat',
  });
  for (const [id, expectedVision] of [
    ['glm-5.4', true],
    ['glm-5.3', false],
    ['glm-5.3-flash', true],
  ] as const) {
    const candidate = internationalModels.find(model => model.id === id);
    assert(candidate, `${id} should be listed by the international Z.ai Model API`);
    assertEqual(candidate.descriptor.regions.join(','), 'international', `${id} regional identity`);
    assertEqual(candidate.descriptor.limits.contextTokens, 1_000_000, `${id} international context`);
    assertEqual(candidate.descriptor.limits.maxOutputTokens, 131_072, `${id} international output`);
    assertEqual(candidate.descriptor.capabilities.vision, expectedVision, `${id} international vision`);
    assert(!candidate.descriptor.inputModalities.includes('video'), `${id} native video upload`);
    assertEqual(candidate.descriptor.inputModalities.includes('file'), id === 'glm-5.4', `${id} inline document support`);
  }

  const openrouter = findPreset('openrouter', 'https://openrouter.ai/api/v1');
  assert(openrouter, 'the OpenRouter preset should exist');
  const openrouterModels = attachModelDescriptors(openrouter.models, {
    surface: 'text',
    providerId: openrouter.id,
    endpointId: `text:${openrouter.id}`,
    apiStyle: 'openai_chat',
  });
  for (const [id, expectedVision, expectedOutput] of [
    ['z-ai/glm-5.4', true, 943_718],
    ['z-ai/glm-5.3', false, 943_718],
    ['z-ai/glm-5.3-flash', true, 943_718],
  ] as const) {
    const candidate = openrouterModels.find(model => model.id === id);
    assert(candidate, `${id} should be listed by OpenRouter`);
    assertEqual(candidate.descriptor.limits.contextTokens, 1_048_576, `${id} safe route context`);
    assertEqual(candidate.descriptor.limits.maxOutputTokens, expectedOutput, `${id} current OpenRouter output`);
    assertEqual(candidate.descriptor.capabilities.vision, expectedVision, `${id} vision`);
    if (id === 'z-ai/glm-5.3-flash') {
      assertEqual(candidate.descriptor.inputModalities.join(','), 'text,image,video', 'OpenRouter advertised modalities');
      assertEqual(candidate.descriptor.capabilities.videoInput, undefined, 'advertised modalities do not promote an unverified application wire flag');
    }
    const candidateReasoning = candidate.capabilities?.reasoning as {
      mode?: string;
      effortLevels?: string[];
    } | null | undefined;
    assertEqual(candidateReasoning?.mode, 'always', `${id} mandatory reasoning`);
    assertEqual(
      candidateReasoning?.effortLevels?.join(','),
      'low,high,max',
      `${id} native efforts`,
    );
  }

  const google = findPreset('google', 'https://generativelanguage.googleapis.com/v1beta');
  assert(google, 'the direct Gemini API preset should exist');
  const googleModels = attachModelDescriptors(google.models, {
    surface: 'text',
    providerId: google.id,
    endpointId: `text:${google.id}`,
    apiStyle: 'gemini',
  });
  const gemini38 = googleModels.find(candidate => candidate.id === 'gemini-3.8-flash');
  assert(gemini38, 'Gemini 3.8 Flash should be listed by the direct API');
  assertEqual(selectImplicitDefault(googleModels)?.id, 'gemini-4-hydrogen', 'latest Gemini default');
  assertEqual(gemini38.descriptor.limits.contextTokens, 1_048_576, 'Gemini 3.8 context');
  assertEqual(gemini38.descriptor.limits.maxOutputTokens, 65_536, 'Gemini 3.8 output');
  assertEqual(gemini38.descriptor.capabilities.promptCache, true, 'Gemini 3.8 cache');
  assertEqual(gemini38.descriptor.capabilities.toolCalling, true, 'Gemini 3.8 tools');
  assertEqual(
    gemini38.descriptor.inputModalities.join(','),
    'text,image',
    'catalog claims should stop at Nexa supported Gemini wire inputs',
  );

  const meta = findPreset('open_ai', 'https://api.meta.ai/v1');
  assert(meta, 'the direct Meta Model API preset should exist');
  const metaModels = attachModelDescriptors(meta.models, {
    surface: 'text',
    providerId: meta.id,
    endpointId: `text:${meta.id}`,
    apiStyle: 'openai_chat',
  });
  const muse13 = metaModels.find(candidate => candidate.id === 'muse-spark-1.3');
  assert(muse13, 'Muse Spark 1.3 should be listed by Meta Model API');
  assertEqual(selectImplicitDefault(metaModels)?.id, 'muse-spark-1.3', 'latest Muse default');
  assertEqual(muse13.descriptor.limits.contextTokens, 1_048_576, 'Muse 1.3 context');
  assertEqual(muse13.descriptor.limits.maxOutputTokens, null, 'unknown direct Muse output limit');
  assertEqual(muse13.descriptor.capabilities.vision, true, 'Muse 1.3 vision');
  assertEqual(muse13.descriptor.capabilities.toolCalling, true, 'Muse 1.3 tools');
  assertEqual(muse13.descriptor.capabilities.parallelToolCalling, true, 'Muse 1.3 parallel tools');
  assertEqual(muse13.descriptor.capabilities.promptCache, true, 'Muse 1.3 cache');
  const museReasoning = muse13.capabilities?.reasoning as {
    mode?: string;
    effortLevels?: string[];
  } | null | undefined;
  assertEqual(museReasoning?.mode, 'always', 'Muse 1.3 reasoning is always on');
  assertEqual(
    museReasoning?.effortLevels?.join(','),
    'minimal,low,medium,high,xhigh,max',
    'Muse 1.3 standard tier exposes the currently documented effort modes',
  );

  for (const [id, expectedOutput] of [
    ['google/gemini-3.8-flash', 65_536],
    ['meta/muse-spark-1.3', 943_718],
  ] as const) {
    const routed = openrouterModels.find(candidate => candidate.id === id);
    assert(routed, `${id} should be listed by OpenRouter`);
    assertEqual(routed.descriptor.limits.contextTokens, 1_048_576, `${id} routed context`);
    assertEqual(routed.descriptor.limits.maxOutputTokens, expectedOutput, `${id} routed output`);
    assertEqual(routed.descriptor.capabilities.toolCalling, true, `${id} routed tools`);
  }

  const alibaba = findPreset(
    'alibaba_model_studio',
    'https://dashscope.aliyuncs.com/compatible-mode/v1',
  );
  assert(alibaba, 'the Alibaba Model Studio PAYG preset should exist');
  const alibabaModels = attachModelDescriptors(alibaba.models, {
    surface: 'text',
    providerId: alibaba.id,
    endpointId: `text:${alibaba.id}`,
    apiStyle: 'openai_chat',
  });
  const bailianGlm53 = alibabaModels.find(candidate => candidate.id === 'ZHIPU/GLM-5.3');
  assert(bailianGlm53, 'Alibaba PAYG should expose the exact Zhipu direct-supply ID');
  assertEqual(bailianGlm53.descriptor.access, 'account_enablement', 'Bailian model enablement');
  assertEqual(bailianGlm53.descriptor.regions[0], 'cn-beijing', 'Bailian model region');
  assertEqual(bailianGlm53.descriptor.limits.contextTokens, 1_048_576, 'Bailian context');
  assertEqual(bailianGlm53.descriptor.limits.maxOutputTokens, 131_072, 'Bailian output');
  assert(
    bailianGlm53.descriptor.capabilities.structuredOutput !== true,
    'conflicting Alibaba docs must not become a positive structured-output guarantee',
  );

  const deepseek = findPreset('deep_seek', 'https://api.deepseek.com');
  assert(deepseek, 'the official DeepSeek API preset should exist');
  const deepseekModels = attachModelDescriptors(deepseek.models, {
    surface: 'text',
    providerId: deepseek.id,
    endpointId: `text:${deepseek.id}`,
    apiStyle: 'openai_chat',
  });
  for (const id of [
    'deepseek-v4-pro',
    'deepseek-flash',
  ]) {
    const candidate = deepseekModels.find(model => model.id === id);
    assert(candidate, `${id} should be present in the official DeepSeek catalog`);
    assertEqual(candidate.descriptor.limits.contextTokens, 1_048_576, `${id} context`);
    assertEqual(candidate.descriptor.limits.maxOutputTokens, 393_216, `${id} output`);
    assertEqual(candidate.descriptor.capabilities.toolCalling, true, `${id} tools`);
    assertEqual(candidate.descriptor.capabilities.structuredOutput, true, `${id} JSON`);
    assertEqual(
      candidate.descriptor.capabilities.nativeWebSearch?.dialect,
      'deepSeekResponses',
      `${id} supports hosted search on the official Responses endpoint`,
    );
    assertEqual(candidate.descriptor.capabilities.nativeWebSearch?.supportsCitations,
      id === 'deepseek-flash', `${id} citation capability`);
  }
  const vision = deepseekModels.find(model => model.id === 'deepseek-flash');
  assert(vision, 'DeepSeek vision model');
  assertEqual(vision.descriptor.version, 'DeepSeek-V4.1-Flash-1214', 'current Flash revision');
  assertEqual(vision.descriptor.capabilities.parallelToolCalling, true, 'Flash parallel tools');
  assertEqual(vision.descriptor.capabilities.vision, true, 'DeepSeek vision capability');
  assert(vision.descriptor.inputModalities.includes('image'), 'DeepSeek vision input modality');
  for (const id of ['deepseek/deepseek-v4.1-flash-1214', '~deepseek/deepseek-flash-latest']) {
    const routed = openrouterModels.find(model => model.id === id);
    assert(routed, `${id} should be listed by OpenRouter`);
    assertEqual(routed.descriptor.limits.maxOutputTokens, 393_216, `${id} routed output`);
    assertEqual(routed.descriptor.capabilities.vision, true, `${id} routed vision`);
  }

  for (const codingPlanUrl of [
    'https://open.bigmodel.cn/api/coding/paas/v4',
    'https://api.z.ai/api/coding/paas/v4',
  ]) {
    assert(
      !findPreset('zhipu', codingPlanUrl),
      'Coding Plan must not be exposed outside its officially supported clients',
    );
  }

  for (const route of [
    { provider: 'qwen', baseUrl: 'https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1' },
    { provider: 'qwen', baseUrl: 'https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1' },
    { provider: 'siliconflow', baseUrl: 'https://api.siliconflow.cn/v1' },
  ]) {
    assert(
      findPreset(route.provider, route.baseUrl)?.models.some(model => model.id.toLowerCase().includes('glm-5.3')),
      `${route.provider} now has endpoint-specific October GLM-5.3 evidence`,
    );
  }
}

function testContributorDisclosureSurvivesFreshAndLegacyCachedSnapshots(): void {
  const id = 'upstage/solar-pro-4-contributor';
  const sibling = 'upstage/solar-mini-4-5';
  const bareName = 'Upstage: Solar Pro 4 Contributor';
  const refreshedAt = new Date().toISOString();
  const snapshot: ProviderModelCatalogSnapshot = {
    provider: 'openrouter',
    baseUrl: 'https://openrouter.ai/api/v1',
    refreshedAt,
    liveDiscoverySucceeded: true,
    models: [
      {
        id, name: bareName, recommended: false, source: 'official', status: 'active',
        regions: ['global'], lastVerifiedAt: refreshedAt,
        modalities: ['text'], supportsTools: true, supportsStructuredOutput: true, reasoningEfforts: [],
      },
      {
        id: sibling, name: 'Updated Solar Mini name', recommended: false, source: 'official', status: 'active',
        regions: ['global'], lastVerifiedAt: refreshedAt,
        modalities: ['text'], supportsTools: true, supportsStructuredOutput: true, reasoningEfforts: [],
      },
    ],
  };
  for (const descriptors of [
    undefined,
    snapshot.models.map(row => descriptor({
      id: row.id, displayName: row.name, providerId: 'openrouter', endpointIds: ['text:openrouter'],
      lastVerifiedAt: refreshedAt, productReadiness: 'callable', availableToCredential: true,
    })),
  ]) {
    const models = resolveProviderModelCatalog({ ...snapshot, descriptors }).models;
    const contributor = models.find(model => model.id === id);
    assert(contributor, 'contributor remains selectable');
    assert(contributor.name.startsWith('Data sharing:') && contributor.name.includes('Upstage may use prompts and outputs'), 'chooser name discloses contributor data use');
    assertEqual(contributor.descriptor.displayName, contributor.name, 'canonical and chooser labels agree');
    assertEqual(contributor.recommended, false, 'contributor is not recommended');
    assertEqual(isImplicitDefaultEligible(contributor.descriptor), false, 'contributor is not an implicit default');
    assertEqual(models.find(model => model.id === sibling)?.name, 'Updated Solar Mini name', 'sibling still receives upstream name updates');
    const custom = resolveProviderModelCatalog({ ...snapshot, descriptors, baseUrl: 'https://private.example/v1' }).models;
    assertEqual(custom.find(model => model.id === id)?.name, bareName, 'alternate endpoint does not inherit external data terms');
  }
}

function testQwenPreviewRoutingChangeSurvivesNewerCache(): void {
  const id = 'qwen4-max-preview';
  const bareName = 'Qwen4 Max Preview';
  for (const region of ['cn-beijing', 'ap-southeast-1']) {
    const snapshot: ProviderModelCatalogSnapshot = {
      provider: 'qwen',
      baseUrl: `https://token-plan.${region}.maas.aliyuncs.com/compatible-mode/v1`,
      refreshedAt: '2026-11-27T00:00:00Z',
      liveDiscoverySucceeded: true,
      models: [{
        id, name: bareName, recommended: false, source: 'official', status: 'preview',
        regions: [region], lastVerifiedAt: '2026-11-27', modalities: ['text'],
        supportsTools: true, supportsStructuredOutput: true, reasoningEfforts: [],
      }],
    };
    const resolved = resolveProviderModelCatalog(snapshot);
    const model = resolved.models.find(model => model.id === id);
    assert(model, 'still-callable Token Plan model remains selectable');
    assertEqual(model.descriptor.lifecycle, 'deprecated', 'current catalog keeps the route advisory');
    assertEqual(model.descriptor.replacementModelId, 'qwen4-max', 'replacement is advisory only');
    assertEqual(model.descriptor.deprecationDate, '2026-11-25', 'vendor retirement date is scoped');
    assert(model.name.includes('standard rate'), 'chooser exposes the vendor billing change');
    assertEqual(resolved.isRemoved(id), false, 'vendor redirect is not a hard shutdown');
  }
}

testImplicitDefaultsRespectLifecycleAccessAndReadiness();
testLegacyImagePresetProjectsCanonicalMetadata();
testRecommendationDoesNotFabricateProductReadiness();
testSettingsFactsExposeLifecycleAccessCapabilitiesAndAvailability();
testEndpointIdentityRequiresAnExactBaseUrlMatch();
testSavedExternalEndpointIdentityRequiresAnUnchangedScope();
testWizardRequiresAnExplicitNonEmptyModel();
testUncataloguedImageModelsRemainEditable();
testGlm53AndDeepSeekCurrentModelsExposeOfficialCapabilities();
testContributorDisclosureSurvivesFreshAndLegacyCachedSnapshots();
testQwenPreviewRoutingChangeSurvivesNewerCache();
