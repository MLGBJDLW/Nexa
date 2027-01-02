import { readFileSync, readdirSync } from 'node:fs';
import { inspectDuplexCatalog } from './duplex-catalog.mjs';
import duplexCatalog from '../shared/duplex-provider-presets.json' with { type: 'json' };
import routerLive from '../eval/api-latency-2026-12-30/openrouter-realtime.json' with { type: 'json' };
import assert from 'node:assert/strict';
import { isChatModelId } from '../shared/chat-model-ids.mjs';
import agents from '../shared/external-agent-presets.json' with { type: 'json' };
import imagePresets from '../shared/image-provider-presets.json' with { type: 'json' };
import textPresets from '../shared/provider-presets.json' with { type: 'json' };
import sttPresets from '../shared/stt-provider-presets.json' with { type: 'json' };
import decisionPresets from '../shared/system-one-provider-presets.json' with { type: 'json' };
import ttsPresets from '../shared/tts-provider-presets.json' with { type: 'json' };
import videoPresets from '../shared/video-provider-presets.json' with { type: 'json' };
import {
  compareEndpointModels,
  compareCatalogInventory,
  deepgramCatalogRows,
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
  ['text:vercel-ai-gateway', 'zai/glm-5.4', {type:'language', context_window:1048576, max_tokens:262144, modalities:{input:['text','pdf']}}, {type:'reranking'}, [1048576, 262144]],
  ['text:qiniu-ai', 'z-ai/glm-5.4', {service_status:'available', context_length:1000000, max_tokens:128000}, {service_status:'unavailable'}, [1000000, 128000]],
  ['text:friendli', 'zai-org/GLM-5.4', {mode:'chat', context_length:1048576, max_completion_tokens:1048576}, {mode:'embedding'}, [1048576, 1048576]],
  ['text:zenmux', 'z-ai/glm-5.4', {output_modalities:['text'], context_length:1000000, max_tokens:128000, capabilities:{reasoning:true}}, {output_modalities:['image']}, [1000000, 128000]],
]) {
  const rows = normalizeGatewayChatCatalog(endpointId, [
    {id, ...extra}, {id:'another-chat', ...extra}, {id:'excluded', ...excluded},
    {id:'anthropic/claude-sonnet-5.6-batch', type:'language'},
  ]);
  assert.deepEqual(rows.map(row => row.id), [id, 'another-chat']);
  const model = normalizeDiscoveredModel(endpointId, rows[0]);
  if (endpointId === 'text:vercel-ai-gateway') assert.deepEqual(model.inputModalities, ['text','file']);
  if (endpointId === 'text:zenmux') assert.deepEqual(model.capabilities.reasoning, {});
  assert.deepEqual([model.limits.contextTokens, model.limits.maxOutputTokens], limits);
  const endpoint = {endpointId, models:[{id, lifecycle:'active', capabilities:{}}]};
  const comparison = compareCatalogInventory(endpoint, rows);
  assert.deepEqual(comparison.newIds, []);
  assert.deepEqual(comparison.missingIds, []);
  assert.equal(comparison.dynamicallyDiscoveredCount, 1);
  assert.deepEqual(compareCatalogInventory(endpoint, []).missingIds, [id]);
}
assert.ok(isChatModelId('private/model-batch'));
assert.ok(!isChatModelId('anthropic/claude-sonnet-5.6-batch', 'vercel-ai-gateway'));

const friendliId = 'zai-org/GLM-5.2';
const friendli = {endpointId: 'text:friendli', models: [{id: friendliId, lifecycle: 'active'}]};
const friendliNotice = deprecation_date => compareCatalogInventory(friendli, normalizeGatewayChatCatalog(
  friendli.endpointId, [{id: friendliId, mode: 'chat', deprecation_date}],
));
const friendliChange = friendliNotice('2026-12-28T00:00:00Z');
assert.deepEqual(friendliChange.lifecycleChanged, [{id: friendliId, curated: 'active', discovered: 'deprecated'}]);
assert.deepEqual(friendliChange.expirationChanged, [{id: friendliId, curated: null, discovered: '2026-12-28'}]);
assert.deepEqual(friendliNotice('2026-02-30T00:00:00Z').expirationChanged, []);
assert.deepEqual(friendliNotice(undefined).lifecycleChanged, []);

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
  { id: 'models/gemini-live-1' },
  { id: 'qwen-audio-3.1-live' },
  { id: 'qwen-audio-4.0-realtime-preview' },
  { id: 'qwen-audio-4-live' },
  { id: 'qwen-audio-4-asr-streaming' },
  { id: 'qwen-audio-4-asr' },
  { id: 'qwen-audio-4-tts' },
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

assert.deepEqual(normalizeCatalogModel('video', { modelId: 'MiniMax-H3', displayName: 'MiniMax H3', releaseStatus: 'ga', selectable: true }), { modelId: 'MiniMax-H3', displayName: 'MiniMax H3', releaseStatus: 'ga', selectable: true, id: 'MiniMax-H3', name: 'MiniMax H3', status: 'active' });
assert.equal(normalizeCatalogModel('video', { modelId: 'gated', displayName: 'Gated', releaseStatus: 'unverified' }).status, 'gated');
for (const model of videoPresets.flatMap(preset => preset.models).filter(m => m.releaseStatus === 'contract_pending')) {
  assert.equal(normalizeCatalogModel('video', model).status, 'gated');
  assert.equal(model.selectable, false);
}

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

const deepgramPage = {
  stt: [
    { canonical_name: 'nova-3-general', streaming: true },
    { canonical_name: 'nova-3-general', streaming: true },
    { canonical_name: 'nova-2-batch', streaming: false },
    { canonical_name: 'flux-general-en', streaming: true },
  ],
  tts: [{ canonical_name: 'aura-2-thalia-en' }, { canonical_name: 'flux-sienna-en' }],
};
assert.deepEqual(deepgramCatalogRows(deepgramPage), [
  { id: 'nova-3-general', operation: 'speech_to_text' },
  { id: 'aura-2-thalia-en', operation: 'text_to_speech' },
]);
assert.throws(() => deepgramCatalogRows({ ...deepgramPage, stt: [{}] }), /invalid_catalog/);
assert.throws(() => deepgramCatalogRows({ ...deepgramPage, tts: [] }), /incomplete_catalog/);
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
    input_modalities: [{ type: 'text', max_characters: 1000 }],
    output_modalities: [speechOutput(googleVoices, ['pcm', 'wav'])],
    endpoints: [{ provider_slug: 'google-vertex/global', output_modalities: [speechOutput(['voice-0'], ['pcm'])] }],
  },
  {
    id: 'heygen/heygen-voice-1-turbo',
    input_modalities: [{ type: 'text', max_characters: 10000 }],
    output_modalities: [speechOutput(heygenVoices, ['pcm'])],
    endpoints: [
      { provider_slug: 'heygen', input_modalities: [{type:'text',max_characters:10000}], output_modalities: [speechOutput(heygenVoices, ['pcm'])] },
      { provider_slug: 'text-only', input_modalities: [{type:'text',max_characters:10000}], output_modalities: [{ type: 'text' }] },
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
    id: 'heygen/heygen-voice-1-turbo', voices: heygenVoices, formats: ['pcm'], maxInputCharacters: 10000,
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

// OpenRouter aliases, provider-specific limits, and operation scope must not leak
// into existing saved routes or turn optional paid models into defaults.
const orChat = textPresets.find(preset => preset.id === 'openrouter').models;
const orText = id => orChat.find(model => model.id === id);
const museFree = orText('meta/muse-ember-1.1:free');
assert.equal(museFree.contextTokens, 1_048_576);
assert.equal(museFree.maxOutputTokens, 524_288);
assert.equal(museFree.recommended, false);
assert.equal(museFree.capabilities.reasoning.mode, 'always');
assert.equal(museFree.capabilities.reasoning.defaultEffort, 'max');
assert.ok(!museFree.supportedParameters.some(param => ['seed', 'top_k', 'repetition_penalty'].includes(param)));
assert.equal(orText('meta/muse-ember').status, 'active');
assert.equal(orText('stealth/tinsel-alpha').status, 'removed');
assert.equal(orText('stealth/tinsel-alpha').replacementModelId, undefined);
assert.equal(orText('tencent/hy4-preview').status, 'removed');
assert.equal(orText('tencent/hy4-preview').deprecationDate, '2026-12-09');
assert.equal(orText('tencent/hy4-preview').replacementModelId, undefined);
assert.equal(orText('tencent/hy4-preview').recommended, false);
assert.notEqual(orText('tencent/hy4').status, 'removed');

// Helium is opt-in, provider IDs are exact, and catalog limits cover one request.
for (const [provider, id, regions] of [
  ['google', 'gemini-helium', undefined],
  ['vertex', 'gemini-helium', ['global', 'us']],
  ['openrouter', 'google/gemini-helium', undefined],
  ['vercel-ai-gateway', 'google/gemini-helium', ['us']],
]) {
  const models = textPresets.find(entry => entry.id === provider).models;
  const helium = models.find(model => model.id === id);
  assert.equal(helium.recommended, false);
  assert.equal(helium.contextTokens, 1_048_576);
  assert.equal(helium.maxOutputTokens, 65_536);
  assert.equal(helium.access, provider === 'vertex' ? 'account_enablement' : 'public');
  assert.deepEqual(helium.regions, regions);
  assert.equal(helium.capabilities.reasoning.thinkingBudget.enabled, false);
  assert.deepEqual(helium.capabilities.reasoning.effortLevels, ['minimal', 'low', 'medium', 'high', 'xhigh']);
  assert.equal(helium.capabilities.reasoning.defaultEffort, provider === 'openrouter' ? 'medium' : undefined);
  assert.ok(!models.some(model => model.id === 'google/gemini-helium:batch'));
  assert.equal(Boolean(models.find(model => model.id === '~google/gemini-helium-latest')), provider === 'openrouter');
}
assert.equal(orText('google/gemini-4-hydrogen').recommended, true);
assert.equal(orText('~google/gemini-helium-latest').capabilities.reasoning.defaultEffort, 'medium');
for (const tag of ['embeddinggemma-2:270m', 'embeddinggemma-biomed:740m', 'nemotron-3.5-decision:8b', 'clef-2:latest']) {
  assert.equal(isChatModelId(tag), false);
}
assert.ok(isChatModelId('nemotron-3.5-lightning:latest'));

// The new FLUX route always returns a soundtrack, but does not accept an audio toggle.
// Do not inherit FLUX 3's last-frame input or any native BFL-only request fields.
const orVideo = videoPresets.find(preset => preset.id === 'openrouter-video');
const fluxVideo = orVideo.models.find(model => model.modelId === 'black-forest-labs/flux-3-1-video');
assert.equal(fluxVideo.selectable, true);
assert.equal(fluxVideo.pricing.kind, 'unavailable');
assert.deepEqual(fluxVideo.operationCapabilities.map(op => [op.operation, op.inputRoles]), [
  ['text_to_video', []],
  ['image_to_video', ['first_frame']],
  ['reference_to_video', ['reference_image', 'reference_video', 'reference_audio']],
]);
for (const op of fluxVideo.operationCapabilities) {
  assert.deepEqual(op.aspectRatios, ['21:9', '16:9', '4:3', '1:1', '3:4', '9:16', '2:1', '9:21']);
  assert.equal(op.supportsAudio, false);
  assert.equal(op.supportsSeed, false);
  assert.deepEqual(op.durationOptions.map(row => row.resolution), ['720p', '1080p', '2K', '4K']);
  for (const row of op.durationOptions) {
    assert.deepEqual(row.durationsSeconds, Array.from({ length: 16 }, (_, i) => i + 5));
  }
}
assert.ok(orVideo.models.find(model => model.modelId === 'black-forest-labs/flux-3-video')
  .operationCapabilities.some(op => op.operation === 'first_last_frame'));

for (const [id, ctx, out] of [
  ['moonshotai/kimi-k3.1-pro', 1_048_576, 943_718],
  ['z-ai/glm-5.3', 1_048_576, 943_718],
  ['qwen/qwen3.5-27b', 262_144, 235_929],
  ['qwen/qwen3.6-27b', 262_144, 65_536],
  ['qwen/qwen3.8-27b', 262_144, 65_536],
  ['amazon/ergo-1.0', 1_048_576, 131_072],
  ['google/gemma-4-31b-it', 131_072, 65_536],
]) {
  const route = orText(id + ':tee');
  assert.equal(route.recommended, false);
  assert.deepEqual([route.contextTokens, route.maxOutputTokens], [ctx, out]);
  assert.ok(!route.aliases?.includes(id));
  assert.ok(orText(id));
  assert.deepEqual(textPresets.filter(p => p.models.some(m => m.id === route.id)).map(p => p.id), ['openrouter']);
}

const nativeGoogle = imagePresets.find(preset => preset.id === 'google-gemini');
const orImages = imagePresets.find(preset => preset.id === 'openrouter-images');
const nativeBanana = nativeGoogle.models.find(model => model.id === 'gemini-nano-banana-3');
const orBanana = orImages.models.find(model => model.id === 'google/gemini-nano-banana-3');
assert.equal(nativeBanana.recommended, false);
assert.equal(orBanana.recommended, false);
assert.equal(nativeGoogle.models.find(model => model.recommended).id, 'gemini-nano-banana-2.1');
assert.deepEqual(orBanana.supportedParameters.resolution.values, ['1K', '2K', '4K', '8K']);
assert.deepEqual([orBanana.supportedParameters.n.max, orBanana.supportedParameters.input_references.max], [1, 14]);
assert.ok((nativeBanana.sizeOptions ?? nativeGoogle.sizeOptions).every(size => !size.value.includes('8K')));
assert.ok(orBanana.sizeOptions.some(size => size.value === '1:1|8K'));
assert.equal(orText(orBanana.id), undefined);

for (const [provider, modelId, existingDefault, apiStyle, audioInput, finalization] of [
  ['google-transcribe', 'gemini-transcribe-1', 'gemini-3.5-transcribe', 'gemini_interactions_asr', 'completeFile', 'endOfFile'],
  ['google-transcribe-live', 'gemini-transcribe-live-1', 'gemini-3.5-transcribe-live', 'gemini_realtime_asr', 'chunkStream', 'clientCommit'],
]) {
  const preset = sttPresets.find(p => p.id === provider);
  assert.equal(preset.apiStyle, apiStyle);
  assert.equal(preset.transcription.audioInput, audioInput);
  assert.equal(preset.transcription.finalization, finalization);
  assert.ok(preset.requiresApiKey);
  assert.deepEqual(preset.models.filter(model => model.recommended).map(model => model.id), [modelId]);
  assert.equal(preset.models.find(model=>model.id===existingDefault)?.recommended,false);
  const model = preset.models.find(model => model.id === modelId);
  assert.equal(model.status, 'active');
  assert.equal(model.recommended, true);
  assert.equal(model.aliases, undefined);
  assert.deepEqual(sttPresets.filter(p => p.models.some(model => model.id === modelId)).map(p => p.id), [provider]);
  assert.ok(!isChatModelId(`models/${modelId}`));
  assert.ok(!isChatModelId(`google/${modelId}`));
}
const orStt = sttPresets.find(preset => preset.id === 'openrouter');
for (const id of ['cohere/transcribe-2', 'cohere/transcribe-2-nano']) {
  assert.equal(orStt.models.find(model => model.id === id).recommended, false);
  assert.equal(orText(id), undefined);
}
assert.equal(orStt.transcription.transcriptDelivery, 'finalOnly');
assert.equal(orStt.transcription.engineStreamingCapable, false);
assert.equal(orStt.models.find(model => model.recommended).id, 'openai/whisper-large-v3-turbo');
for (const [id, deadline] of [
  ['nace-ai/drex-v1.5', '2026-12-15'], ['nace-ai/drex-v2.0', '2026-12-15'],
  ['nace-ai/drex-max', '2026-12-19'], ['nace-ai/drex-max-finance', '2026-12-19'],
  ['togethercomputer/tev1-4b-experimental', '2026-12-22'],
]) {
  const model = openRouterDecision.models.find(model => model.id === id);
  assert.equal(model.status, 'removed');
  assert.equal(model.recommended, false);
  assert.equal(model.deprecationDate, deadline);
  assert.equal(model.replacementModelId, undefined);
  assert.equal(orText(id), undefined);
}
const deciderFlash = openRouterDecision.models.find(model => model.id === '~perplexity/pplx-decider-flash-latest');
assert.equal(deciderFlash.status, 'removed');
assert.equal(deciderFlash.recommended, false);
assert.equal(deciderFlash.replacementModelId, undefined);
assert.equal(deciderFlash.deprecationDate, '2026-12-28');
assert.ok(!openRouterDecision.models.some(model => model.recommended));

{
  const model = (provider, id) => textPresets.find(row => row.id === provider).models.find(row => row.id === id);
  const openRouterDates = {
    'google/gemini-3.7-flash': '2027-01-28',
    'google/gemini-3.6-flash': '2027-01-28',
    'inclusionai/ling-3.2-flash': '2027-01-04',
    'openai/gpt-audio': '2027-01-20',
    'openai/gpt-audio-mini': '2027-01-20',
    'openai/gpt-5': '2027-02-09',
    'openai/gpt-5-nano': '2027-02-09',
    'openai/gpt-4.1-mini': '2027-01-14',
    'anthropic/claude-opus-4.1': '2027-01-08',
    'moonshotai/kimi-k2.5': '2027-01-26',
    'fireworks/ember-1': '2027-01-19',
    'qwen/qwen3.8-2.4t-a95b': '2027-01-19',
  };
  for (const [id, date] of Object.entries(openRouterDates)) {
    assert.equal(model('openrouter', id).status, 'deprecated', id);
    assert.equal(model('openrouter', id).deprecationDate, date, id);
  }
  for (const id of ['google/gemini-3.1-flash-lite-preview','google/gemini-2.5-pro-preview']) {
    const entry = orText(id);
    assert.deepEqual([entry.status,entry.recommended,entry.deprecationDate,entry.replacementModelId],
      ['removed',false,'2026-12-28',undefined]);
  }
  for (const id of ['perplexity/sonar','perplexity/sonar-deep-research','perplexity/sonar-reasoning-pro']) {
    const entry = orText(id);
    assert.equal(entry.supportsStructuredOutput,true);
    assert.ok(entry.supportedParameters.includes('structured_outputs'));
    assert.ok(!entry.supportedParameters.includes('response_format'));
    assert.equal(entry.supportsTools,false);
  }
  assert.equal(orText('perplexity/sonar-pro').supportsStructuredOutput,false);
  assert.equal(model('vercel-ai-gateway', 'subquadratic/subq-savant-1.5').maxOutputTokens, 4_194_304);
  assert.equal(orText('subquadratic/subq-savant-1.5').maxOutputTokens, 32_768);
  assert.equal(openRouterDecision.models.find(row => row.id === 'subquadratic/subq-snap-1.3').contextTokens, 393_216);
  assert.equal(isChatModelId('subquadratic/subq-snap-1.3'), false);
  assert.equal(model('openai', 'gpt-5').status, 'removed');
  assert.equal(model('google', 'gemini-4-argon').replacementModelId, 'gemini-4-carbon');
  assert.equal(model('google', 'gemini-4-argon').access, 'account_enablement');
  assert.ok(model('anthropic', 'claude-haiku-4-5').aliases.includes('claude-haiku-4-5-20251001'));
  assert.equal(model('vertex', 'gemini-4-argon').status, 'active');
  assert.equal(model('openrouter', 'google/gemini-4-argon').status, 'active');
}

{
  for (const [id, contextTokens, inputs] of [
    ['nace-ai/drex-max-v2', 262144, ['text', 'image']],
    ['morph/prism', 16384, ['text']],
  ]) {
    const item = openRouterDecision.models.find(row => row.id === id);
    assert.deepEqual([item.contextTokens, item.inputModalities, item.outputModalities, item.recommended],
      [contextTokens, inputs, ['decisions'], false]);
  }
  const decisions = openRouterDecision.models;
  const juice = orText('juice/juice-1');
  assert.deepEqual([juice.contextTokens, juice.maxOutputTokens, juice.inputModalities, juice.outputModalities, juice.supportsTools, juice.supportsStructuredOutput, juice.recommended],
    [32000, 28800, ['text', 'image'], ['text'], false, false, false]);
  // A constrained tool selector always returns exactly one call. It cannot
  // produce a final chat answer, even when the gateway reports text output.
  for (const id of ['scaledown/toolcall:free', 'scaledown/toolcall-fast', 'scaledown/toolcall-fast:free']) {
    assert.equal(isChatModelId(id), false);
    assert.ok(!decisions.some(model => model.id === id), id);
  }
  assert.equal(orText('scaledown/toolcall-fast:free').status, 'removed');
  assert.equal(orText('scaledown/toolcall-fast:free').replacementModelId, undefined);
  for (const [id, context, max, inputs] of [
    ['google/gemini-decision-2', 262144, 235929, ['text', 'image', 'audio', 'video', 'file']],
    ['liquid/d1.3', 65536, 58982, ['text', 'image']],
    ['nvidia/nemotron-3.5-decision-8b', 131072, 117964, ['text']],
    ['nvidia/nemotron-3.5-decision-8b:free', 131072, 117964, ['text']],
  ]) {
    const row = decisions.find(model => model.id === id);
    assert.deepEqual([row.contextTokens, row.maxOutputTokens, row.inputModalities, row.outputModalities, row.recommended],
      [context, max, inputs, ['decisions'], false]);
    assert.ok(!orText(id), id);
  }
}

// December 17: the free Ember ID is a tombstone, never a paid substitution.
{
  assert.deepEqual([museFree.status, museFree.deprecationDate, museFree.replacementModelId], ['removed', '2026-12-16', undefined]);
  const paid = orText('meta/muse-ember-1.1');
  assert.deepEqual([paid.status, paid.recommended, paid.maxOutputTokens], ['active', false, 524_288]);
  const vercel = textPresets.find(preset => preset.id === 'vercel-ai-gateway').models;
  assert.equal(vercel.find(model => model.recommended).id, 'zai/glm-5.4');
  for (const [id, tools] of [['deepseek/deepseek-v4.1-flash-1214', true], ['meta/muse-ember-1.1', true], ['juice/juice-1', false]]) {
    const model = vercel.find(row => row.id === id);
    assert.deepEqual([model?.supportsTools, model?.recommended], [tools, false]);
  }
  assert.ok(!vercel.some(model => ['typesafe-ai/jev-1.16.0', 'langchain/raven-1'].includes(model.id)));
}
{
  assert.equal(orStt.models.find(m => m.id === 'stepfun/stepaudio-3-asr-max').recommended, false);
  const tts = ttsPresets.find(preset => preset.id === 'openrouter');
  for (const id of ['fish-audio/s3-pro', 'stepfun/stepaudio-3-tts']) {
    const m = tts.models.find(row => row.id === id);
    assert.deepEqual([m.outputFormats, m.speedRange, m.recommended], [['mp3'], [0.5, 2], false]);
  }
  assert.equal(tts.models.find(m => m.recommended).id, 'hexgrad/kokoro-82m');
  assert.deepEqual(tts.voiceGroups.find(g => g.modelIds.includes('stepfun/stepaudio-3-tts')).voices, [
    'lively-girl', 'livelybreezy-female', 'elegantgentle-female', 'magnetic-voiced-male',
    'vibrant-youth', 'soft-spoken-gentleman', 'zixinnansheng',
  ]);
  assert.ok(tts.models.some(m => m.id === 'fish-audio/s3-pro:free'));
  const img = orImages.models.find(m => m.id === 'meta/muse-image-2');
  assert.deepEqual([img.inputModalities, img.outputModalities, img.recommended], [['text', 'image'], ['image'], false]);
  const vid = orVideo.models.find(m => m.modelId === 'meta/muse-video-2');
  assert.deepEqual(vid.operationCapabilities.map(m => [m.operation, m.inputRoles, m.durationOptions[0].resolution, m.supportsAudio, m.supportsSeed]),
    [['text_to_video', [], '720p', true, false]]);
  assert.deepEqual(vid.operationCapabilities[0].durationOptions[0].durationsSeconds, Array.from({length:27}, (_, index) => index + 4));
  for (const id of ['typesafe/jev-1.16', 'langchain/raven-1:free', 'perplexity/guardian-1-decider']) {
    const row = openRouterDecision.models.find(row => row.id === id);
    assert.deepEqual([row.recommended, row.outputModalities], [false, ['decisions']]);
    assert.ok(!orText(id));
  }
  const retiredFlash = openRouterDecision.models.find(row => row.id === 'perplexity/pplx-decider-flash-v1.2');
  assert.deepEqual([retiredFlash.status, retiredFlash.deprecationDate, retiredFlash.recommended, retiredFlash.replacementModelId], ['removed', '2026-12-28', false, undefined]);
}
{
  for (const [id, version, command, pack] of [
    ['cline', '3.0.77', 'npx', 'cline'],
    ['codebuddy-code', '2.193.0', 'npx', '@tencent-ai/codebuddy-code'],
    ['codex-acp', '2.18.0', 'codex-acp', '@agentclientprotocol/codex-acp'],
    ['gemini', '0.74.1', 'gemini', '@google/gemini-cli'],
    ['qwen-code', '0.36.0', 'qwen', '@qwen-code/qwen-code'],
    ['qoder', '1.2.9', 'npx', '@qoder-ai/qodercli'],
    ['minimax-code', '0.9.4', 'npx', '@minimax-ai/code-acp'],
  ]) {
    const row = agents.find(item => item.registryId === id);
    const pin = pack + '@' + version;
    assert.deepEqual([row.registryVersion, row.command, row.distribution.npx.package], [version, command, pin]);
    const flag = id === 'minimax-code' ? 'acp' : '--acp';
    if (command === 'npx') assert.deepEqual(row.args, ['--yes', pin, flag]);
    assert.deepEqual(row.distribution.npx.args, id === 'codex-acp' ? undefined : [flag]);
  }
  assert.ok(!agents.some(row => ['agoragentic-acp', 'kimi'].includes(row.registryId)));
}

// OpenCode's canonical and compatibility IDs keep the same verified ACP payload.
{
  const canonical = agents.find(entry => entry.id === 'opencode');
  const compatibility = agents.find(entry => entry.id === 'acp-opencode-v2');
  assert.equal(canonical.registryId, 'opencode');
  assert.equal(compatibility.registryId, 'opencode-v2');
  assert.deepEqual([canonical.registryVersion, compatibility.registryVersion], ['2.7.0', '2.7.0']);
  assert.deepEqual(canonical.distribution.binary, compatibility.distribution.binary);
  assert.equal(Object.keys(canonical.distribution.binary).length, 8);
  for (const artifact of Object.values(canonical.distribution.binary)) {
    assert.ok(artifact.archive.includes('/v' + canonical.registryVersion + '/'));
    assert.match(artifact.sha256, /^[a-f0-9]{64}$/);
    assert.deepEqual(artifact.args, ['acp']);
  }
}

{
  const devin = agents.find(entry => entry.registryId === 'devin');
  assert.equal(devin.registryVersion, '3000.18.13');
  assert.equal(Object.keys(devin.distribution.binary).length, 6);
  for (const artifact of Object.values(devin.distribution.binary)) {
    assert.ok(artifact.archive.startsWith('https://static.devin.ai/cli/' + devin.registryVersion + '/'));
    assert.match(artifact.sha256, /^[a-f0-9]{64}$/);
    assert.deepEqual(artifact.args, ['acp']);
  }
}


// Versioned ACP archives retain all eight Claude desktop platforms and exact pins.
{
  const claude = agents.find(row => row.registryId === 'claude-acp');
  assert.equal(claude.registryVersion, '0.120.1');
  assert.equal(claude.distribution.npx.package, '@agentclientprotocol/claude-agent-acp@0.120.1');
  assert.equal(Object.keys(claude.distribution.binary).length, 8);
  for (const artifact of Object.values(claude.distribution.binary)) {
    assert.ok(artifact.archive.includes('/v0.120.1/'));
    assert.match(artifact.sha256, /^[a-f0-9]{64}$/);
  }
  const grok = agents.find(row => row.registryId === 'grok-build');
  assert.equal(grok.registryVersion, '1.0.124');
  assert.equal(grok.distribution.npx.package, '@xai-official/grok@1.0.124');
  assert.deepEqual(grok.args, ['--yes', grok.distribution.npx.package, 'agent', 'stdio']);
}

// Exact reviewed pins retain invocation and six publisher digests.
{
  const droid = agents.find(row => row.registryId === 'factory-droid');
  assert.equal(droid.distribution.npx.package, 'droid@1.44.1');
  assert.deepEqual(droid.args, ['--yes','droid@1.44.1','exec','--output-format','acp-daemon']);
  assert.equal(droid.distribution.npx.env.DROID_DISABLE_AUTO_UPDATE, 'true');
  const fast = agents.find(row => row.registryId === 'fast-agent');
  assert.equal(fast.distribution.uvx.package, 'fast-agent-acp==0.11.10');
  assert.deepEqual(fast.args,['fast-agent-acp==0.11.10','-x']);
  const vibe = agents.find(row=>row.registryId==='mistral-vibe');
  assert.equal(vibe.registryVersion, '3.2.10');
  assert.equal(Object.keys(vibe.distribution.binary).length, 6);
  for (const artifact of Object.values(vibe.distribution.binary)) {
    assert.ok(artifact.archive.includes('/v3.2.10/'));
    assert.match(artifact.sha256,/^[a-f0-9]{64}$/);
  }
}
// ACP releases retain exact launch and platform distribution contracts.
{
  const kimi = agents.find(row => row.registryId === 'kimi-code');
  assert.equal(kimi.registryVersion, '2.12.0');
  assert.equal(kimi.distribution.npx.package, '@moonshot-ai/kimi-code@2.12.0');
  assert.deepEqual(kimi.args, ['--yes', kimi.distribution.npx.package, 'acp']);
  const sigit = agents.find(row => row.registryId === 'sigit');
  assert.equal(sigit.registryVersion, '1.7.13');
  assert.equal(sigit.distribution.npx.package, '@smbcloud/sigit@1.7.13');
  assert.deepEqual(sigit.args, ['--yes', sigit.distribution.npx.package]);
  assert.deepEqual(Object.keys(sigit.distribution.binary).sort(), [
    'darwin-aarch64', 'darwin-x86_64', 'linux-aarch64',
    'linux-x86_64', 'windows-aarch64', 'windows-x86_64',
  ]);
  assert.deepEqual(Object.fromEntries(Object.entries(sigit.distribution.binary).map(
    ([platform, artifact]) => [platform, artifact.sha256],
  )), {
    'darwin-aarch64': '00ad9bf74df917340e20991d103989718ebe2c05041046c408f04b26deed4f27',
    'darwin-x86_64': 'ce1b436fc38fc263f15ee96741dd3b5f03a3ac8e13b3ee921612ec3a313ca2fe',
    'linux-aarch64': '1d231da1a643ba51651c80354cb2c1c937cdaefae65f38e594dbd6edf70e3fa6',
    'linux-x86_64': '0ec49b17f310fd3607b03c507f513f9d673868578916549b8494fd52a4198cea',
    'windows-aarch64': '34163dca6ae6e99de01d04527739f681a32fc6068e7a1a02b33a73df2bfa6ecf',
    'windows-x86_64': '962048fc9962407701bd62b6a9cb61035e823055b7b5730e4fb5caac94490e1d',
  });
  for (const artifact of Object.values(sigit.distribution.binary)) {
    assert.ok(artifact.archive.startsWith('https://github.com/getsigit/sigit/releases/download/v1.7.13/'));
    assert.match(artifact.sha256, /^[a-f0-9]{64}$/);
  }
  assert.ok(!agents.some(row => row.registryId === 'kimi'));
}


{
  const checked = inspectDuplexCatalog(duplexCatalog, textPresets);
  assert.deepEqual(checked.errors, []);
  // The account-scoped /api/alpha/realtime/models snapshot contains STT
  // and TTS endpoints as well. Neither one-way mode is a conversation.
  const router = duplexCatalog.protocols.find(p => p.id === 'openRouterRealtime');
  const conversations = routerLive.filter(m => m.inputs.includes('audio') && m.outputs.includes('audio'));
  assert.deepEqual(router.models.map(m => m.id).sort(), conversations.map(m => m.id).sort());
  for (const row of conversations) {
    const profile = duplexCatalog.profiles[router.models.find(m => m.id === row.id).profile];
    assert.equal(profile.frames, row.inputs.includes('image') || row.inputs.includes('video'), row.id);
    assert.equal(profile.textInput !== false, row.inputs.includes('text'), row.id);
    assert.equal(profile.functionTools, row.functions, row.id);
    assert.equal(profile.wire, row.events.includes('gpt_live') ? 'gptLive' : 'realtime', row.id);
  }
  for (const badOrigin of ['https://example.org/v1', 'https://openrouter.ai/v1', 'https://openrouter.ai/api/v1/other']) {
    const altered = structuredClone(duplexCatalog);
    altered.protocols.find(route => route.id === router.id).accountBases = [badOrigin];
    assert.ok(inspectDuplexCatalog(altered, textPresets).errors.some(s => s.includes('invalid OpenRouter account')));
  }
  assert.equal(checked.routes.find(route => route.protocol === 'qwenRealtime').workspaceDefaultModel, 'qwen3.8-omni-flash-realtime');
  for (const id of ['nonexistent', 'qwen3.5-omni-flash-realtime']) {
    const invalid = structuredClone(duplexCatalog);
    invalid.protocols.find(route => route.id === 'qwenRealtime').workspaceDefaultModel = id;
    assert.ok(inspectDuplexCatalog(invalid, textPresets).errors.some(error => error.includes('invalid workspace default')));
  }
  const identities = new Set();
  for (const route of duplexCatalog.protocols) {
    for (const id of [...route.models.map(row => row.id), route.translator, route.serviceModel].filter(Boolean)) {
      assert.equal(isChatModelId(id), false, id);
      identities.add(id);
    }
    const damaged = structuredClone(duplexCatalog);
    damaged.profiles[route.models[0].profile].voiceSetsByHost = { 'invalid.example.com': 'missing' };
    assert.ok(inspectDuplexCatalog(damaged, textPresets).errors.length);
  }
  for (const mutate of [
    route => { route.defaultModel = 'nonexistent'; },
    route => { route.models[0].profile = 'unsupported'; },
    route => { route.models[0].replacement = route.models[0].id; },
    route => { route.accountBases = ['http://insecure.invalid/v1']; },
    route => { route.models.push({ ...route.models[0] }); },
    route => { route.models[0].expiresAt = '2027-02-31'; },
  ]) {
    const damaged = structuredClone(duplexCatalog);
    mutate(damaged.protocols[0]);
    assert.ok(inspectDuplexCatalog(damaged, textPresets).errors.length);
  }

  // Refuse a second list of exact model IDs in the live adapters or selectors.
  // Tests can use literal fixtures to exercise a particular protocol version.
  for (const folder of ['crates/core/src/live_analysis/', 'apps/desktop/src/features/live/',
    'apps/desktop/src-tauri/src/commands/live/', 'apps/mobile/src-tauri/src/']) {
    const root = new URL('../' + folder, import.meta.url);
    for (const file of readdirSync(root)) {
      if (!/\.(rs|tsx?)$/.test(file) || /tests?\./.test(file)) continue;
      if (folder.includes('/mobile/') && file !== 'live.rs') continue;
      const production = readFileSync(new URL(file, root), 'utf8').split(/^#\[(?:cfg\(test\)|test|tokio::test)\]/m)[0];
      for (const match of production.matchAll(/["'\x60]([^"'\x60\r\n]+)["'\x60]/g)) {
        assert.ok(!identities.has(match[1]), folder + file + ': read ' + match[1] + ' from the shared duplex catalog');
      }
    }
  }
}


// Operation-specific IDs stay out of chat discovery.
for (const id of ['muse-realtime-voice-1.0','glm-realtime','glm-realtime-flash','glm-realtime-air','amazon.nova-2-5-sonic','amazon.nova-2-sonic-v1:0',
  'kinfra-text-embedding-0.6b', 'kinfra-vl-embedding-8b', 'hy-decision-v0.1-flash',
  ...decisionPresets.find(preset => preset.id === 'baseten').models.map(model => model.id)]) {
  assert.equal(isChatModelId(id), false, id);
}
for (const id of ['muse-ember-1.1','glm-5.4','amazon.nova-2-pro-v1:0','stepaudio-3-chat','gpt-audio']) assert.equal(isChatModelId(id), true, id);
for(const [id,version] of [['amp-acp','0.15.0'],['kimchi','1.72.0'],['nova','1.1.72']]) {
  const row=agents.find(a=>a.registryId===id);
  assert.equal(row.registryVersion,version);
  if(id==='nova') assert.deepEqual(row.args,['--yes','@compass-ai/nova@1.1.72','acp']);
  else assert.equal(Object.values(row.distribution.binary).length,5);
}

process.stdout.write('model catalog audit fixtures passed\n');

// Publisher-verified binary versions retain all platform pins and argv.
for (const [id, version, count, argv] of [
  ['crow-cli', '0.1.57', 5, ['acp']],
  ['harn', '0.10.206', 5, ['serve', 'acp']],
]) {
  const agent = agents.find(entry => entry.registryId === id);
  assert.equal(agent.registryVersion, version);
  assert.equal(Object.keys(agent.distribution.binary).length, count);
  for (const artifact of Object.values(agent.distribution.binary)) {
    assert.ok(artifact.archive.includes('/v' + version + '/'));
    assert.match(artifact.sha256, /^[a-f0-9]{64}$/);
    assert.deepEqual(artifact.args, argv);
  }
}
