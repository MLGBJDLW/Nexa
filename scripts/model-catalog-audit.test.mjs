import assert from 'node:assert/strict';
import {
  compareEndpointModels,
  compareCatalogInventory,
  fetchCatalogPages,
  googleCatalogMethod,
  mistralCatalogCapability,
  supportsCatalogOperation,
  driftDetected,
  normalizeCatalogModel,
  normalizeDiscoveredModel,
  normalizeGatewayChatCatalog,
  normalizeGoogleCatalog,
  normalizeMistralCatalog,
  siliconFlowCatalogSubtype,
  summarizeSpeechInventory,
  summarizeAudioOperationModels,
} from './model-catalog-audit-lib.mjs';

for (const [endpointId, id, extra, excluded, limits] of [
  ['text:vercel-ai-gateway', 'zai/glm-5.4', {type:'language', context_window:1048576, max_tokens:262144}, {type:'reranking'}, [1048576, 262144]],
  ['text:qiniu-ai', 'z-ai/glm-5.4', {service_status:'available', context_length:1000000, max_tokens:128000}, {service_status:'unavailable'}, [1000000, 128000]],
  ['text:friendli', 'zai-org/GLM-5.4', {mode:'chat', context_length:1048576, max_completion_tokens:1048576}, {mode:'embedding'}, [1048576, 1048576]],
  ['text:zenmux', 'z-ai/glm-5.4', {output_modalities:['text'], context_length:1000000, max_tokens:128000, capabilities:{reasoning:true}}, {output_modalities:['image']}, [1000000, 128000]],
]) {
  const rows = normalizeGatewayChatCatalog(endpointId, [
    {id, ...extra}, {id:'another-chat', ...extra}, {id:'excluded', ...excluded},
  ]);
  assert.deepEqual(rows.map(row => row.id), [id, 'another-chat']);
  const model = normalizeDiscoveredModel(endpointId, rows[0]);
  if (endpointId === 'text:zenmux') assert.deepEqual(model.capabilities.reasoning, {});
  assert.deepEqual([model.limits.contextTokens, model.limits.maxOutputTokens], limits);
  const endpoint = {endpointId, models:[{id, lifecycle:'active', capabilities:{}}]};
  const comparison = compareCatalogInventory(endpoint, rows);
  assert.deepEqual(comparison.newIds, []);
  assert.deepEqual(comparison.missingIds, []);
  assert.equal(comparison.dynamicallyDiscoveredCount, 1);
  assert.deepEqual(compareCatalogInventory(endpoint, []).missingIds, [id]);
}

const endpoint = {
  endpointId: 'text:tenant-a',
  models: [{
    id: 'model-a',
    aliases: ['model-a-latest'],
    lifecycle: 'active',
    regions: ['us-east'],
    capabilities: { toolCalling: true },
  }],
};

const changed = compareEndpointModels(endpoint, [{
  id: 'model-a',
  status: 'deprecated',
  regions: ['eu-west'],
  capabilities: { toolCalling: false },
}]);
assert.deepEqual(changed.capabilityChanged, [{ id: 'model-a', fields: ['toolCalling'] }]);
assert.deepEqual(changed.lifecycleChanged, [{ id: 'model-a', curated: 'active', discovered: 'deprecated' }]);
assert.equal(changed.regionChanged.length, 1);
assert.equal(driftDetected(changed), true);

const mistralBase = 'https://api.mistral.ai/v1';
const mistralRows = [
  { id: 'voxtral-chat', max_context_length: 128000, capabilities: { completion_chat: true, function_calling: true, vision: false } },
  { id: 'voxtral-file', capabilities: { audio_transcription: true } },
  { id: 'voxtral-realtime', capabilities: { audio_transcription_realtime: true } },
  { id: 'voxtral-speech', capabilities: { audio_speech: true } },
];
for (const [id, baseUrl, provider, expected] of [
  ['text:mistral', mistralBase, 'open_ai', 'voxtral-chat'],
  ['speech_to_text:mistral', mistralBase, 'mistral', 'voxtral-file'],
  ['speech_to_text:mistral-realtime', mistralBase + '/audio/transcriptions/realtime', 'mistral', 'voxtral-realtime'],
  ['text_to_speech:mistral', mistralBase, 'mistral', 'voxtral-speech'],
]) {
  const scope = { endpointId: id, baseUrl, provider };
  const operation = mistralCatalogCapability(scope);
  const rows = normalizeMistralCatalog(operation, mistralRows);
  assert.deepEqual(rows.map(row => row.id), [expected]);
  assert.deepEqual(compareCatalogInventory({ ...scope, operationSpecific: true, models: [] }, rows).newIds, [expected]);
  assert.equal(mistralCatalogCapability({ ...scope, baseUrl: 'https://example.org/v1' }), null);
  if (id === 'text:mistral') {
    const model = normalizeDiscoveredModel(id, rows[0]);
    assert.deepEqual(model.limits, { contextTokens: 128000 });
    assert.deepEqual(model.capabilities, { vision: false, toolCalling: true });
  }
}
assert.equal(mistralCatalogCapability({ endpointId: 'text_to_speech:mistral-realtime', provider: 'mistral', baseUrl: mistralBase }), null);
assert.throws(() => normalizeMistralCatalog('audio_speech', [{ id: 'unknown' }]), /invalid_catalog/);
assert.throws(() => normalizeMistralCatalog('completion_chat', [{ id: 'unknown', capabilities: { completion_chat: 'false' } }]), /invalid_catalog/);

const announced = compareEndpointModels(endpoint, [{ id: 'model-a', expiration_date: '2026-11-18' }]);
assert.deepEqual(announced.lifecycleChanged, [{ id:'model-a', curated:'active', discovered:'deprecated' }]);
assert.deepEqual(announced.expirationChanged, [{ id:'model-a', curated:null, discovered:'2026-11-18' }]);
const openaiShutdown = compareCatalogInventory({ ...endpoint, endpointId: 'text:openai' }, [
  { id: 'model-a', shutdown_date: '2999-01-14' },
]);
assert.deepEqual(openaiShutdown.lifecycleChanged, announced.lifecycleChanged);
assert.deepEqual(openaiShutdown.expirationChanged, [{ id: 'model-a', curated: null, discovered: '2999-01-14' }]);
assert.equal(normalizeDiscoveredModel('text:openai', { shutdown_date: '2000-01-01' }).lifecycle, 'removed');
assert.equal(normalizeDiscoveredModel('text:tenant-a', { shutdown_date: '2027-01-14' }).expiration_date, undefined);
assert.equal(normalizeDiscoveredModel('text:openai', { shutdown_date: '2027-02-31' }).expiration_date, undefined);
const nativeDeepSeek = {
  id: 'deepseek-flash', context_window: 1_048_576, max_output_tokens: 393_216,
  input_modalities: ['text', 'image'], output_modalities: ['text'],
  effort: { supported_levels: ['low', 'high', 'max'], default_level: 'high' },
};
const directDeepSeek = normalizeDiscoveredModel('text:deepseek', nativeDeepSeek);
assert.deepEqual(directDeepSeek.limits, { contextTokens: 1_048_576, maxOutputTokens: 393_216 });
assert.deepEqual(directDeepSeek.capabilities.reasoning, { effortLevels: ['high', 'low', 'max'], defaultEffort: 'high' });
assert.deepEqual(normalizeDiscoveredModel('text:openrouter', nativeDeepSeek).limits, {});
assert.equal(normalizeDiscoveredModel('text:openrouter', nativeDeepSeek).capabilities.reasoning, undefined);
assert.equal(normalizeDiscoveredModel('text:openrouter', { supported_parameters: ['response_format'] }).capabilities.structuredOutput, false);
assert.equal(normalizeDiscoveredModel('text:openrouter', { supported_parameters: ['structured_outputs'] }).capabilities.structuredOutput, true);
const isolated = compareEndpointModels(endpoint, [{ id: 'tenant-b-only-model' }]);
assert.deepEqual(isolated.newIds, ['tenant-b-only-model']);
assert.deepEqual(isolated.missingIds, ['model-a']);
assert.equal(isolated.capabilityChanged.length, 0);

const clean = compareEndpointModels(endpoint, [{
  id: 'model-a',
  regions: ['us-east'],
  capabilities: { toolCalling: true },
}]);
assert.equal(driftDetected(clean), false);

const aliasOnly = compareEndpointModels(endpoint, [{
  id: 'MODEL-A-LATEST',
  regions: ['us-east'],
  capabilities: { toolCalling: true },
}]);
assert.deepEqual(aliasOnly.newIds, []);
assert.deepEqual(aliasOnly.missingIds, []);
assert.equal(driftDetected(aliasOnly), false);

const resolvedAliases = compareEndpointModels({ models: [
  { id:'jev-latest', discoveryId:'~typesafe/jev-latest', capabilities:{} },
  { id:'~typesafe/jev-latest', capabilities:{} },
] }, [{ id:'~typesafe/jev-latest' }]);
assert.deepEqual(resolvedAliases.missingIds, []);
assert.deepEqual(resolvedAliases.newIds, []);
const router = { endpointId: 'text:openrouter', models: [{
  id: 'google/gemini-4-carbon', lifecycle: 'active',
  capabilities: { toolCalling: true, reasoning: { mode: 'optional', defaultEnabled: false } },
  limits: { contextTokens: 100 },
}] };
const liveRouter = [
  { id: 'google/gemini-4-carbon', context_length: 200,
    supported_parameters: ['tools', 'reasoning'], reasoning: { mandatory: false, default_enabled: true },
    architecture: { output_modalities: ['text'] }, endpoints: ['/api/v1/chat/completions'] },
  { id: 'google/a-future-gemini', architecture: { output_modalities: ['text'] }, endpoints: ['/api/v1/chat/completions'] },
  { id: 'google/batch-only:batch', architecture: { output_modalities: ['text'] }, endpoints: ['/api/v1/batches'] },
  { id: 'google/image-only', architecture: { output_modalities: ['image'] } },
  // These models have text metadata but require a voice session or produce a tool call only.
  { id: 'models/gemini-3.8-live-extended-thinking' },
  { id: 'qwen-audio-3.1-live' },
  { id: 'qwen-audio-4.0-realtime-preview' },
  { id: 'qwen-audio-3.0-realtime-flash' },
  { id: 'qwen3.5-omni-flash-realtime-2026-03-15' },
  { id: 'scaledown/toolcall:free', architecture: { output_modalities: ['text'] }, endpoints: ['/api/v1/chat/completions'] },
];
const newRouter = compareCatalogInventory(router, liveRouter);
assert.deepEqual(newRouter.newIds, ['google/a-future-gemini']);
assert.deepEqual(newRouter.missingIds, []);
assert.deepEqual(newRouter.capabilityChanged, [{ id: 'google/gemini-4-carbon', fields: ['reasoning.defaultEnabled'] }]);
assert.deepEqual(newRouter.limitChanged, [{ id: 'google/gemini-4-carbon', fields: ['contextTokens'] }]);
assert.equal(driftDetected(newRouter), true);
const newlyDeclared = compareCatalogInventory({ endpointId: 'text:openrouter', models: [{ id: 'existing-id', capabilities: {}, limits: {} }] }, [{
  id: 'existing-id', supported_parameters: ['tools', 'reasoning', 'reasoning_effort'], context_length: 65536,
  reasoning: { mandatory: true, supported_efforts: ['low', 'high'], default_effort: 'high', supports_max_tokens: false },
}]);
assert.ok(newlyDeclared.capabilityChanged[0].fields.includes('reasoning'));
assert.ok(newlyDeclared.capabilityChanged[0].fields.includes('toolCalling'));
assert.deepEqual(newlyDeclared.limitChanged, [{ id: 'existing-id', fields: ['contextTokens'] }]);
assert.equal(newlyDeclared.parameterChanged.length, 1);
const reasoningChanged = compareCatalogInventory({ endpointId: 'text:openrouter', models: [{
  id: 'existing-id', capabilities: { reasoning: { effortLevels: ['high', 'low'], defaultEffort: 'low', thinkingBudget: { enabled: true } } },
}] }, [{ id: 'existing-id', reasoning: { supported_efforts: ['low', 'high', 'xhigh'], default_effort: 'high', supports_max_tokens: false } }]);
assert.deepEqual(reasoningChanged.capabilityChanged[0].fields, ['reasoning.defaultEffort', 'reasoning.effortLevels', 'reasoning.thinkingBudget.enabled']);
const reasoningWithdrawn = compareCatalogInventory(router, [{
  id: router.models[0].id, supported_parameters: ['tools'], reasoning: null,
}]);
assert.ok(reasoningWithdrawn.capabilityChanged[0].fields.includes('reasoning'), 'a complete parameter list can withdraw stale reasoning controls');
assert.equal(normalizeDiscoveredModel('text:openrouter', { id: 'plain', supported_parameters: [] }).capabilities.reasoning, null);
assert.equal(normalizeDiscoveredModel('text:openrouter', {
  id: 'mandatory', supported_parameters: [], reasoning: { mandatory: true },
}).capabilities.reasoning.mode, 'always', 'explicit intrinsic reasoning survives a lack of configurable parameters');
for (const invalid of [undefined, null, 'reasoning', [null], ['tools', {}]]) {
  const normalized = normalizeDiscoveredModel('text:openrouter', {
    id: 'unknown', supported_parameters: invalid,
    architecture: { input_modalities: 4, output_modalities: 'text' },
  });
  assert.equal(Object.hasOwn(normalized.capabilities, 'reasoning'), false, 'unknown parameters do not establish a capability withdrawal');
  assert.equal(Object.hasOwn(normalized.capabilities, 'vision'), false);
}
const googleRows = [
  { name: 'models/gemini-chat', supportedGenerationMethods: ['generateContent'], inputTokenLimit: 1048576, outputTokenLimit: 65536 },
  { name: 'models/gemini-embedding', supportedGenerationMethods: ['embedContent'], inputTokenLimit: 8192 },
  { name: 'models/unknown', supportedGenerationMethods: 'embedContent' },
];
const googleEmbedding = normalizeGoogleCatalog({ endpointId: 'embedding:google-gemini' }, googleRows);
assert.deepEqual(googleEmbedding.map(model => model.id), ['gemini-embedding']);
assert.equal(googleEmbedding[0].context_length, 8192);
assert.deepEqual(googleEmbedding[0].output_modalities, ['embeddings']);
assert.deepEqual(compareCatalogInventory({ endpointId: 'embedding:google-gemini', models: [{ id: 'gemini-embedding' }] }, googleEmbedding).missingIds, []);
const googleChat = normalizeGoogleCatalog({ endpointId: 'text:google' }, googleRows);
assert.deepEqual(googleChat.map(model => model.id), ['gemini-chat']);
assert.equal(googleChat[0].top_provider.max_completion_tokens, 65536);
for (const surface of ['image', 'speech_to_text', 'text_to_speech']) {
  const endpoint = { endpointId: `${surface}:google-gemini` };
  assert.equal(googleCatalogMethod(endpoint), null);
  assert.equal(normalizeGoogleCatalog(endpoint, googleRows), null,
    'text model listings do not assert image or speech model support');
}
for (const provider of ['open_ai', 'siliconflow']) {
  for (const surface of ['image', 'embedding', 'speech_to_text', 'text_to_speech', 'decision', 'video']) {
    const endpoint = { endpointId: `${surface}:${provider}`, provider, baseUrl: 'https://catalog.example/v1', models: [] };
    assert.equal(supportsCatalogOperation(endpoint), false,
      'generic authenticated inventories cannot establish an operation contract');
    assert.deepEqual(compareCatalogInventory(endpoint, [{ id: 'gpt-6-sol' }]).newIds, []);
  }
}
assert.equal(supportsCatalogOperation({ endpointId: 'embedding:openrouter' }, '/embeddings/models'), true);
assert.equal(supportsCatalogOperation({ endpointId: 'embedding:google-gemini', provider: 'google', baseUrl: 'https://generativelanguage.googleapis.com/v1beta' }), true);
assert.deepEqual(compareCatalogInventory({ endpointId: 'embedding:jina', models: [] }, [{ id: 'jina-ai/untyped-unknown-model' }]).newIds, []);
assert.deepEqual(compareCatalogInventory({ endpointId: 'video:openrouter-video', operationSpecific: true, models: [] }, [{ id: 'new-video-model' }]).newIds, ['new-video-model']);
const retiredOnly = compareCatalogInventory({ ...router, models: [{ ...router.models[0], lifecycle: 'removed' }] }, []);
assert.equal(driftDetected(retiredOnly), false, 'existing tombstones are not repeated missing-model alerts');
const retiredWithAlias = { ...router, models: [{ ...router.models[0], lifecycle: 'removed', aliases: ['prior-alias'] }] };
const relisted = compareCatalogInventory(retiredWithAlias, [{ id: 'prior-alias' }, liveRouter[0]]);
assert.deepEqual(relisted.relistedIds, [liveRouter[0].id]);
assert.deepEqual(relisted.newIds, []);
assert.equal(driftDetected(relisted), true);
assert.deepEqual(compareCatalogInventory(retiredWithAlias, [{ ...liveRouter[0], status: 'removed' }]).relistedIds, []);
const denseEmbeddings = compareCatalogInventory({ endpointId: 'embedding:jina', models: [{
  id: 'jina-embeddings-v4', inputModalities: ['text'], outputModalities: ['embedding'], capabilities: { vision: false },
}] }, [
  { id: 'jina-ai/jina-embeddings-v4', input_modalities: ['text', 'image'], output_modalities: ['embeddings'] },
  { id: 'jina-ai/jina-colbert-v2', input_modalities: ['text'], output_modalities: ['embeddings'] },
]);
assert.equal(driftDetected(denseEmbeddings), false, 'unsupported vector shape and unimplemented modality expansion do not create permanent drift');
const qianfan = { endpointId: 'embedding:baidu-qianfan', baseUrl: 'https://qianfan.baidubce.com/v2', models: [] };
assert.equal(supportsCatalogOperation(qianfan), true);
assert.equal(supportsCatalogOperation({ ...qianfan, baseUrl: 'https://private.example/v2' }), false);
const qianfanInventory = compareCatalogInventory(qianfan, [
  { id: 'dense', type: 'embeddings', architecture: { input_modalities: ['text'], output_modalities: ['embedding'] } },
  { id: 'vision-only', type: 'embeddings', architecture: { input_modalities: ['image'] } },
  { id: 'reranker', type: 'rerank' },
]);
assert.deepEqual(qianfanInventory.newIds, ['dense']);
const requests = [];
const pagedRows = await fetchCatalogPages('https://catalog.example/models?output_modalities=text', {
  fetchImpl: async url => {
    requests.push(url);
    return { ok: true, json: async () => requests.length === 1
      ? { data: [{ id: 'page-one' }], total_count: 2, links: { next: '/models?offset=1&output_modalities=text' } }
      : { data: [{ id: 'new-on-page-two' }], total_count: 2 } };
  },
});
assert.deepEqual(pagedRows.map(model => model.id), ['page-one', 'new-on-page-two']);
assert.equal(requests.length, 2);
await assert.rejects(fetchCatalogPages('https://catalog.example/models', {
  fetchImpl: async () => ({ ok: true, json: async () => ({ data: [], links: { next: 'https://foreign.example/models' } }) }),
}), /invalid_pagination/);
await assert.rejects(fetchCatalogPages('https://catalog.example/models', {
  fetchImpl: async () => ({ ok: true, json: async () => ({ error: 'not a catalog' }) }),
}), /invalid_catalog/);
await assert.rejects(fetchCatalogPages('https://catalog.example/models', {
  fetchImpl: async () => ({ ok: true, json: async () => ({ data: [{ id: 'incomplete' }], total_count: 2 }) }),
}), /incomplete_catalog/);
process.stdout.write('model catalog audit fixtures passed\n');

assert.deepEqual(normalizeCatalogModel('video', { modelId: 'MiniMax-H3', displayName: 'MiniMax H3', releaseStatus: 'ga', selectable: true }), { modelId: 'MiniMax-H3', displayName: 'MiniMax H3', releaseStatus: 'ga', selectable: true, id: 'MiniMax-H3', name: 'MiniMax H3', status: 'active' });
assert.equal(normalizeCatalogModel('video', { modelId: 'gated', displayName: 'Gated', releaseStatus: 'unverified' }).status, 'gated');

// A withdrawn deadline is explicit evidence, unlike missing metadata; it is
// not by itself permission to reactivate a retired model.
const datedEndpoint = { ...endpoint, models: [{ ...endpoint.models[0], lifecycle: 'deprecated', deprecationDate: '2026-11-20' }] };
const withdrawn = compareEndpointModels(datedEndpoint, [{ id: 'model-a', expiration_date: null }]);
assert.deepEqual(withdrawn.expirationChanged, [{ id: 'model-a', curated: '2026-11-20', discovered: null }]);
assert.deepEqual(withdrawn.lifecycleChanged, []);
for (const metadata of [{}, { expiration_date: undefined }, { expiration_date: '' }, { expiration_date: 0 }]) {
  assert.deepEqual(compareEndpointModels(datedEndpoint, [{ id: 'model-a', ...metadata }]).expirationChanged, []);
}
assert.deepEqual(compareEndpointModels(endpoint, [{ id: 'model-a', expiration_date: null }]).expirationChanged, []);

const speechOutput = (voices, formats) => ({
  type: 'speech',
  supported_parameters: {
    voice: { type: 'enum', values: voices },
    response_format: { type: 'enum', values: formats },
    instructions: { type: 'unknown' },
  },
});
const googleVoices = Array.from({ length: 30 }, (_, i) => `voice-${i}`);
const heygenVoices = Array.from({ length: 10 }, (_, i) => `preset-${i}`);
assert.deepEqual(summarizeSpeechInventory([
  {
    id: 'google/gemini-2.5-flash-tts',
    output_modalities: [speechOutput(googleVoices, ['pcm', 'wav'])],
    endpoints: [{ provider_slug: 'google-vertex/global', output_modalities: [speechOutput(['voice-0'], ['pcm'])] }],
  },
  {
    id: 'heygen/heygen-voice-1-turbo',
    output_modalities: [speechOutput(heygenVoices, ['pcm'])],
    endpoints: [
      { provider_slug: 'heygen', output_modalities: [speechOutput(heygenVoices, ['pcm'])] },
      { provider_slug: 'text-only', output_modalities: [{ type: 'text' }] },
    ],
  },
  { id: 'example/audio', output_modalities: [{ type: 'audio' }] },
  { id: 'example/transcription', output_modalities: [{ type: 'transcription' }] },
  { id: 'example/untyped-voice', output_modalities: [speechOutput([123], ['pcm'])] },
]), [
  {
    id: 'google/gemini-2.5-flash-tts', voices: googleVoices, formats: ['pcm', 'wav'],
    endpoints: [{ provider: 'google-vertex/global', voices: ['voice-0'], formats: ['pcm'] }],
  },
  {
    id: 'heygen/heygen-voice-1-turbo', voices: heygenVoices, formats: ['pcm'],
    endpoints: [{ provider: 'heygen', voices: heygenVoices, formats: ['pcm'] }],
  },
  { id: 'example/untyped-voice', formats: ['pcm'], endpoints: [] },
]);

const transcriptionRow = {
  id: 'openai/whisper-1',
  architecture: { input_modalities: ['audio'], output_modalities: ['transcription'] },
  endpoints: ['/api/v1/audio/transcriptions'],
};
assert.deepEqual(summarizeAudioOperationModels([
  transcriptionRow,
  { ...transcriptionRow, id: 'microsoft/mai-transcribe-1.5', expiration_date: '2026-12-22' },
  { ...transcriptionRow, id: 'generic/audio', endpoints: ['/api/v1/chat/completions'] },
  { ...transcriptionRow, id: 'generic/text', architecture: { ...transcriptionRow.architecture, input_modalities: ['text'] } },
  { ...transcriptionRow, id: 'generic/speech', architecture: { ...transcriptionRow.architecture, output_modalities: ['speech'] } },
], 'speech_to_text'), [{ id: 'openai/whisper-1' }, { id: 'microsoft/mai-transcribe-1.5', expiration_date: '2026-12-22' }]);
assert.throws(() => summarizeAudioOperationModels([{ id: 'generic/audio' }], 'speech_to_text'), /invalid_catalog/);
assert.deepEqual(summarizeAudioOperationModels([
  {id: 'fish-audio/s3-pro:free', architecture: {input_modalities: ['text'], output_modalities: ['speech']}, endpoints: ['/api/v1/audio/speech']},
  transcriptionRow,
], 'text_to_speech'), [{id: 'fish-audio/s3-pro:free'}]);

for (const [surface, subtype] of [['text', 'chat'], ['embedding', 'embedding'], ['speech_to_text', 'speech-to-text']]) {
  for (const [preset, baseUrl] of [
    [surface === 'embedding' ? 'siliconflow-cn' : 'siliconflow', 'https://api.siliconflow.cn/v1'],
    ['siliconflow-international', 'https://api.siliconflow.com/v1'],
  ]) {
    const scoped = { endpointId: `${surface}:${preset}`, provider: 'siliconflow', baseUrl, models: [], operationSpecific: true };
    assert.equal(siliconFlowCatalogSubtype(scoped), subtype);
    assert.equal(siliconFlowCatalogSubtype({ ...scoped, baseUrl: 'https://private.example/v1' }), null);
    assert.equal(siliconFlowCatalogSubtype({ ...scoped, endpointId: `text_to_speech:${preset}` }), null);
    assert.deepEqual(compareCatalogInventory(scoped, [{ id: 'publisher/model' }]).newIds, ['publisher/model']);
    assert.deepEqual(compareCatalogInventory(scoped, []).newIds, []);
    assert.throws(() => compareCatalogInventory(scoped, [{ id: 'other', sub_type: 'reranker' }]), /invalid_catalog/);
    assert.throws(() => compareCatalogInventory(scoped, [{ name: 'missing-wire-id' }]), /invalid_catalog/);
  }
}

const decisionPresets = (await import('../shared/system-one-provider-presets.json', { with: { type: 'json' } })).default;
const openRouterDecision = decisionPresets.find(preset => preset.id === 'openrouter');
const liquidD13Ultra = openRouterDecision.models.find(model => model.id === 'liquid/d1.3-ultra');
assert.deepEqual(liquidD13Ultra?.inputModalities, ['text', 'image']);
assert.deepEqual(liquidD13Ultra?.outputModalities, ['decisions']);
assert.equal(liquidD13Ultra?.contextTokens, 65_536);
assert.equal(liquidD13Ultra?.recommended, false);
assert.equal(liquidD13Ultra?.resolvedModel, undefined);
assert.ok(openRouterDecision.models.some(model => model.id === 'liquid/d1.2-ultra'));
assert.ok(decisionPresets.filter(preset => preset !== openRouterDecision)
  .every(preset => !preset.models.some(model => model.id === 'liquid/d1.3-ultra')));
