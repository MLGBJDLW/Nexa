import assert from 'node:assert/strict';
import test from 'node:test';
import providers from '../../../shared/provider-presets.json' with { type: 'json' };
import decisionPresets from '../../../shared/system-one-provider-presets.json' with { type: 'json' };
import embeddingPresets from '../../../shared/embedding-provider-presets.json' with { type: 'json' };
import imagePresets from '../../../shared/image-provider-presets.json' with { type: 'json' };
import ttsPresets from '../../../shared/tts-provider-presets.json' with { type: 'json' };
import videoPresets from '../../../shared/video-provider-presets.json' with { type: 'json' };
import runway from '../../../crates/core/src/media_generation/adapters/fixtures/runway-video-contracts.json' with { type: 'json' };

const chat = providers.find(row => row.id === 'openrouter');
const decision = decisionPresets.find(row => row.id === 'openrouter');
const embeddings = embeddingPresets.find(row => row.id === 'openrouter').models;
const image = imagePresets.find(row => row.id === 'openrouter-images');
const speech = ttsPresets.find(row => row.id === 'openrouter');
const video = videoPresets.find(row => row.id === 'openrouter-video').models;
const isChat = id => providers.some(p => p.models.some(m => m.id === id || m.aliases?.includes(id)));
const decisionModel = id => decision.models.find(row => row.id === id);

test('decision-only models keep per-route modalities, limits and opt-in status', () => {
  assert.equal(decision.baseUrl, 'https://openrouter.ai/api/v1');
  assert.ok(decision.models.every(row => !row.recommended || row.status === 'active'));
  assert.equal(decisionPresets.some(row => row.id === 'google'), false, 'native Google needs a separate wire adapter');
  assert.equal(decisionModel('cloudflare/clairic'), undefined, 'extraction-only route');
  for (const [id, context, inputs] of [
    ['google/gemini-decision-1', 262_144, ['text', 'image', 'audio', 'video', 'file']],
    ['heygen/heygen-decision-1', 262_144, ['text', 'image', 'video', 'audio']],
    ['heygen/heygen-decision-1-turbo', 262_144, ['text', 'image', 'video', 'audio']],
    ['baseten/groundhog-1', 131_072, ['text', 'image']],
    ['baseten/bison-1', 135_168, ['text', 'image']],
  ]) {
    const matches = decision.models.filter(row => row.id === id);
    assert.equal(matches.length, 1, id);
    const [row] = matches;
    assert.equal(row.contextTokens, context, id);
    assert.equal(row.recommended, false, id);
    if (id.startsWith('heygen/')) assert.equal(row.status, 'active', id);
    assert.deepEqual(row.inputModalities, inputs, id);
    assert.deepEqual(row.outputModalities, ['decisions'], id);
    assert.equal(isChat(id), false, id);
  }
  const microsoft = decisionModel('microsoft/microsoft-decision-1.1');
  assert.deepEqual(microsoft.inputModalities, ['text', 'image']);
  assert.deepEqual(microsoft.outputModalities, ['decisions']);
  for (const name of ['mammoth', 'elephant']) {
    const paid = 'baseten/' + name + '-1';
    const retired = decisionModel(paid + ':free');
    assert.equal(retired.status, 'removed');
    assert.equal(retired.replacementModelId, undefined);
    assert.equal(decisionModel(paid).status, 'active');
  }
});

test('Liquid decision variants retain their retirement and migration history', () => {
  for (const [id, date] of [['liquid/d1', '2026-11-20'], ['liquid/d1.1', '2026-11-24']]) {
    const row = decisionModel(id);
    assert.equal(row.status, 'removed');
    assert.equal(row.deprecationDate, date);
    assert.equal(row.replacementModelId, 'liquid/d1.2');
  }
  for (const id of ['liquid/d1.2', 'liquid/d1.2-ultra']) {
    const row = decisionModel(id);
    assert.equal(row.contextTokens, 65_536);
    assert.equal(row.recommended, false);
    assert.deepEqual(row.outputModalities, ['decisions']);
    assert.equal(isChat(id), false);
  }
  assert.equal(decisionModel('liquid/d1.1').contextTokens, 65_536);
  assert.equal(decisionModel('liquid/d1.2').status, 'active');
  assert.equal(decisionModel('liquid/d1-ultra').status, 'active');
  assert.equal(decisionModel('liquid/d1-ultra').deprecationDate, undefined);
  assert.equal(decisionModel('~liquid/d1-latest').status, 'active');
  assert.equal(decisionModel('~liquid/d1-latest').contextTokens, 65_536);
});

test('free Decider routes stay unique and opt-in on the Decisions provider', () => {
  for (const id of [
    'perplexity/pplx-decider-v1.3:free', 'perplexity/pplx-decider-flash-v1.3:free',
    '~perplexity/pplx-decider-latest:free', '~perplexity/pplx-decider-flash-latest:free',
  ]) {
    const matches = decision.models.filter(row => row.id === id);
    assert.equal(matches.length, 1, `${id} must appear exactly once in OpenRouter Decisions`);
    const [item] = matches;
    assert.equal(item.recommended, false);
    assert.equal(item.contextTokens, 262144);
    assert.equal(item.status, 'deprecated');
    assert.equal(item.deprecationDate, '2027-01-08');
    assert.equal(item.replacementModelId, undefined);
    assert.equal(item.resolvedModel, undefined);
    assert.deepEqual(item.inputModalities, ['text', 'image']);
    assert.deepEqual(item.outputModalities, ['decisions']);
    assert.equal(isChat(id), false);
    assert.equal(decisionPresets.some(row => row.id !== 'openrouter' && row.models?.some(model => model.id === id || model.aliases?.includes(id))), false);
  }
  const paidAlias = decisionModel('~perplexity/pplx-decider-flash-latest');
  assert.deepEqual([paidAlias.status, paidAlias.deprecationDate, paidAlias.recommended, paidAlias.replacementModelId], ['removed', '2026-12-28', false, undefined]);
  for (const id of ['perplexity/pplx-decider-v1.2', 'perplexity/pplx-decider-flash-v1.2']) {
    const matches = decision.models.filter(row => row.id === id);
    assert.equal(matches.length, 1, `${id} must remain a unique historical or selectable route`);
    const [item] = matches;
    const confirmedRetirement = id === 'perplexity/pplx-decider-flash-v1.2';
    assert.equal(item.status, confirmedRetirement ? 'removed' : 'active');
    assert.equal(item.deprecationDate, confirmedRetirement ? '2026-12-28' : undefined);
    assert.equal(item.resolvedModel, undefined);
    assert.equal(item.replacementModelId, undefined);
  }
});

test('stable Alibaba Decision Model is opt-in and bound to its workspace region', () => {
  const routes = decisionPresets.filter(preset => preset.models.some(row => row.id === 'decision-model'));
  const regions = { cn: 'cn-beijing', intl: 'ap-southeast-1', us: 'us-east-1', de: 'eu-central-1', jp: 'ap-northeast-1', hk: 'cn-hongkong' };
  assert.equal(routes.length, Object.keys(regions).length);
  for (const [suffix, region] of Object.entries(regions)) {
    const route = routes.find(item => item.id === `alibaba-model-studio-${suffix}`);
    const row = route.models.find(row => row.id === 'decision-model');
    assert.equal(route.baseUrl, '');
    assert.equal(route.baseUrlPlaceholder, `https://<WorkspaceId>.${region}.maas.aliyuncs.com/compatible-mode/v1`);
    assert.deepEqual(row.regions, [region]);
    assert.equal(row.access, 'account_enablement');
    assert.equal(row.recommended, false);
    assert.equal(row.contextTokens, 268_288);
    assert.deepEqual(row.inputModalities, ['text', 'image']);
    assert.deepEqual(row.outputModalities, ['decisions']);
    if (suffix !== 'cn' && suffix !== 'intl') {
      assert.equal(route.models.length, 1);
      continue;
    }
    const announced = route.models.find(m => m.id === 'decision-model-preview');
    assert.equal(announced.status, 'removed');
    assert.equal(announced.deprecationDate, '2026-12-14');
    assert.equal(announced.access, 'account_enablement');
    assert.equal(announced.replacementModelId, undefined);
    const snapshot = route.models.find(m => m.id === 'decision-model-preview-2026-09-24');
    assert.equal(snapshot.status, 'preview');
    assert.equal(snapshot.deprecationDate, undefined);
  }
  assert.equal(isChat('decision-model'), false);
});

test('chat and decision IDs stay opt-in on their advertised OpenRouter operations', () => {
  const chatId = 'inclusionai/lingsante-3.1-air-vl';
  const decisionId = 'antdigital/lingdt-decision-fast-1.0:free';
  const vision = chat.models.find(row => row.id === chatId);
  assert.equal(vision?.recommended, false);
  assert.equal(vision?.contextTokens, 131072);
  assert.equal(vision?.maxOutputTokens, 32768);
  assert.equal(vision?.supportsTools, true);
  assert.equal(vision?.supportsStructuredOutput, true);
  assert.deepEqual(vision?.inputModalities, ['text', 'image']);
  assert.deepEqual(vision?.outputModalities, ['text']);
  assert.equal(vision?.capabilities?.reasoning?.mode, 'optional');

  const classifier = decision.models.find(row => row.id === decisionId);
  assert.equal(classifier?.contextTokens, 32768);
  assert.equal(classifier?.recommended, false);
  assert.deepEqual(classifier?.inputModalities, ['text']);
  assert.deepEqual(classifier?.outputModalities, ['decisions']);
  assert(!chat.models.some(row => row.id === decisionId));
  assert(!decision.models.some(row => row.id === chatId));
  assert(!image.models.some(row => [chatId, decisionId].includes(row.id)));
  assert(!speech.models.some(row => [chatId, decisionId].includes(row.id)));
});

test('Titan embedding adapters preserve the supported text dimensions', () => {
  for (const [id, dimensions, context, allowed] of [
    ['amazon/titan-embed-text-v1', 1536, 8192, []],
    ['amazon/titan-embed-text-v2', 1024, 8192, [1024, 512, 256]],
  ]) {
    const row = embeddings.find(row => row.id === id);
    assert.equal(row.dimensions, dimensions);
    assert.equal(row.contextTokens, context);
    assert.deepEqual(row.inputModalities, ['text']);
    assert.equal(row.supportsDimensionOverride, allowed.length > 0);
    assert.deepEqual(row.allowedDimensions ?? [], allowed);
  }
  const titanMultimodal = embeddings.find(row => row.id === 'amazon/titan-embed-image-v1');
  assert.equal(titanMultimodal.effectiveInputTokens, 128);
  assert.deepEqual(titanMultimodal.inputModalities, ['text']);
  assert.deepEqual(titanMultimodal.allowedDimensions, [1024, 384, 256]);
});

test('Jina, Voyage, Qwen and Mistral keep their embedding dimensions and aliases', () => {
  const lookup = (provider, id) => embeddingPresets.find(item => item.id === provider).models.find(item => item.id === id);
  for (const version of ['v5', 'v5.1']) {
    for (const [size, dimensions, context] of [['small', 1024, 32768], ['nano', 768, 8192]]) {
      const id = `jina-embeddings-${version}-omni-${size}`;
      const row = lookup('jina', id);
      assert.equal(row?.dimensions, dimensions, id);
      assert.equal(row.contextTokens, context);
      assert.deepEqual(row.inputModalities, ['text']);
      assert.deepEqual(row.aliases, [`jina-ai/${id}`]);
      assert.equal(row.minDimensions, 32);
      assert.equal(row.maxDimensions, dimensions);
      assert.equal(row.recommended, false);
    }
  }
  for (const row of embeddings.filter(m => m.id.startsWith('mongodb/'))) {
    assert.ok(row.aliases.includes(row.id.replace('mongodb/', 'voyageai/')));
  }
  for (const [id, dimensions] of [['mongodb/voyage-4', 1024], ['mongodb/voyage-4-large', 1024], ['mongodb/voyage-4-lite', 1024], ['mongodb/voyage-code-4', 1024], ['qwen/qwen3-embedding-4b', 2560], ['mistralai/mistral-embed-2312', 1024], ['mistralai/codestral-embed-2505', 1536]]) {
    const row = lookup('openrouter', id);
    assert.equal(row.dimensions, dimensions);
    assert.equal(row.supportsDimensionOverride, false);
    assert.equal(row.status, 'active');
  }
});

test('Cohere light variants and routed embeddings keep fixed vector widths', () => {
  const cohere = embeddingPresets.find(p => p.id === 'cohere').models;
  for (const id of ['embed-english-light-v3.0', 'embed-multilingual-light-v3.0']) {
    const row = cohere.find(m => m.id === id);
    assert.equal(row.dimensions, 384);
    assert.equal(row.supportsDimensionOverride, false);
    assert.equal(row.recommended, false);
  }
  assert.equal(cohere.find(m => m.id === 'embed-v5.0-fast').recommended, true);
  assert.equal(cohere.find(m => m.id === 'embed-english-v3.0').dimensions, 1024);
  for (const [id, dimensions, context] of [
    ['liquid/lfm-2.5-embedding-350m:free', 1024, 512],
    ['nvidia/nemotron-3-embed-1b:free', 2048, 4096],
    ['google/gemini-embedding-2', 3072, 8192],
    ['mongodb/voyage-multimodal-3.5', 1024, 32000],
  ]) {
    const row = embeddings.find(row => row.id === id);
    assert.equal(row.dimensions, dimensions);
    assert.equal(row.contextTokens, context);
    assert.deepEqual(row.inputModalities, ['text']);
    assert.equal(row.supportsDimensionOverride, false);
  }
});

test('retired embedding IDs retain their own dimensions and stay isolated from successors', () => {
  for (const [id, date] of [
    ['nvidia/llama-nemotron-embed-vl-1b-v2:free', '2026-11-16'],
    ['nvidia/nemotron-3-embed-1b:free', '2026-12-08'],
    ['nvidia/nemotron-3.5-embed-8b:free', '2026-12-30'],
  ]) {
    const old = embeddings.find(row => row.id === id);
    assert.equal(old.status, 'removed', id);
    assert.equal(old.deprecationDate, date, id);
    assert.equal(old.replacementModelId, undefined, id);
    assert.equal(old.recommended, false, id);
  }
  const other = embeddings.find(row => row.id === 'nvidia/nemotron-3.5-embed-1b:free');
  assert.equal(other.status, 'active');
  assert(!other.aliases?.includes('nvidia/nemotron-3-embed-1b:free'));
});

test('image retirements and output controls stay on the correct provider', () => {
  assert.equal(image.models.find(row => row.id === 'recraft/recraft-v2').status, 'removed');
  const openai = imagePresets.find(row => row.id === 'openai').models;
  for (const id of ['gpt-image-1', 'gpt-image-1-mini', 'gpt-image-1.5', 'gpt-image-1.5-2025-12-16', 'chatgpt-image-latest']) {
    assert.equal(openai.find(row => row.id === id).status, 'removed', id);
  }
  assert.equal(imagePresets.flatMap(item => item.models).find(item => item.id === 'inclusionai/ming-image-0.1-design').status, 'removed');
  for (const id of ['microsoft/mai-image-2.7', 'microsoft/mai-image-2.7-flash']) {
    const m = image.models.find(row => row.id === id);
    assert.equal(m.supportedParameters.input_references.max, 5);
    assert.deepEqual(m.supportedParameters.background.values, ['opaque', 'transparent']);
    assert.equal(m.sizeOptions.filter(o => o.value === 'auto').length, 1);
  }
  const native = openai.find(m => m.id === 'gpt-image-2');
  const routed = image.models.find(m => m.id === 'openai/gpt-image-2');
  for (const model of [native, routed]) {
    assert.equal(model.status, 'deprecated');
    assert.equal(model.deprecationDate, '2027-02-10');
    assert.equal(model.recommended, false);
    assert.equal(model.replacementModelId, undefined);
  }
  assert.match(native.documentationRef, /^https:\/\/developers\.openai\.com\//);
  assert.equal(routed.documentationRef, 'https://openrouter.ai/openai/gpt-image-2');
});

test('video variants expose only their supported frame operations and durations', () => {
  for (const [id, duration] of [['google/gemini-omni-1.1-flash', 10], ['google/gemini-omni-1.2-flash', 15]]) {
    const row = video.find(row => row.modelId === id);
    assert.equal(row.selectable, true);
    assert.deepEqual(row.operationCapabilities.map(op => op.operation), ['text_to_video', 'image_to_video', 'first_last_frame']);
    assert.equal(Math.max(...row.operationCapabilities[0].durationOptions[0].durationsSeconds), duration);
  }
  const flash = video.find(row => row.modelId === 'bytedance/seedance-2.5-flash');
  assert.equal(flash.selectable, true);
  assert.deepEqual(flash.operationCapabilities.map(op => op.operation), ['text_to_video', 'image_to_video', 'first_last_frame']);
  for (const op of flash.operationCapabilities) {
    assert.equal(op.supportsAudio, true);
    assert.equal(op.supportsSeed, true);
    assert.deepEqual(op.durationOptions.map(o => o.resolution), ['480p', '720p']);
    for (const option of op.durationOptions) {
      assert.equal(option.durationsSeconds[0], 4);
      assert.equal(option.durationsSeconds.at(-1), 30);
      assert.equal(option.durationsSeconds.includes(-1), false);
    }
  }
  for (const id of ['heygen/avatar-iv', 'heygen/heygen-avatar-6', 'heygen/heygen-avatar-6-turbo']) {
    const avatar = video.find(row => row.modelId === id);
    assert.equal(avatar.selectable, true);
    const [op] = avatar.operationCapabilities;
    assert.equal(op.durationSource, 'reference_audio');
    assert.equal(op.inputRoles.includes('reference_video'), id !== 'heygen/avatar-iv');
    assert.equal(op.supportsAudio, false);
  }
  for (const [id, seconds] of [['black-forest-labs/flux-video-edit', 15], ['black-forest-labs/flux-video-upscale', 60], ['runway/aleph-2', 30]]) {
    const [op] = video.find(row => row.modelId === id).operationCapabilities;
    assert.equal(op.durationSource, 'input_video');
    assert.deepEqual(op.inputRoles, ['input_video']);
    assert.ok(op.durationOptions.every(option => option.maxDurationSeconds === seconds));
  }
});

test('Runway Hailuo text operations match the publisher schema', () => {
  const models = videoPresets.find(p => p.id === 'runway-global').models;
  for (const id of ['hailuo3_highspeed', 'hailuo3_lite']) {
    const model = models.find(m => m.modelId === id);
    assert.deepEqual(model.operationCapabilities.map(o => o.operation),
      ['text_to_video', 'image_to_video', 'first_last_frame', 'video_to_video']);
    const op = model.operationCapabilities[0];
    const wire = op.wireContract;
    assert.deepEqual(op.inputRoles, []);
    assert.equal(op.supportsAudio, false);
    assert.equal(op.supportsSeed, false);
    assert.equal(wire.promptMax, 7000);
    assert.equal(wire.maxReferenceImages + wire.maxReferenceVideos + wire.maxReferenceAudio, 0);
    const { fields } = runway.contracts.find(c => c.model === id && c.path === '/v1/text_to_video');
    for (const option of op.durationOptions) {
      assert.equal(option.minDurationSeconds, fields.duration.minimum);
      assert.equal(option.maxDurationSeconds, fields.duration.maximum);
      assert.ok(fields.resolution.enum.includes(option.resolution.toLowerCase()));
    }
    assert.equal(op.aspectRatios.includes('adaptive'), false);
  }
});

test('Qianfan Qwen3 embeddings are fixed-dimension opt-ins without default changes', () => {
  const q = embeddingPresets.find(row => row.id === 'baidu-qianfan');
  assert.equal(q.baseUrl, 'https://qianfan.baidubce.com/v2');
  assert.equal(q.apiStyle, 'openai_embeddings');
  assert.deepEqual(q.models.filter(row => row.recommended).map(row=>row.id), ['embedding-v1']);
  for(const [id,dim] of [['qwen3-embedding-0.6b',1024],['qwen3-embedding-4b',2560],['qwen3-embedding-8b',4096]]) {
    const row=q.models.find(m=>m.id===id);
    assert.deepEqual([row.dimensions,row.supportsDimensionOverride,row.effectiveInputTokens,row.maxBatchSize,row.access,row.recommended], [dim,false,8192,16,'account_enablement',false]);
  }
});
test('SiliconFlow domestic Pro vector route retains its identity and is advised deprecated', () => {
  const cn=embeddingPresets.find(row=>row.id==='siliconflow-cn');
  const pro=cn.models.find(row=>row.id==='Pro/BAAI/bge-m3');
  assert.deepEqual([pro.status,pro.deprecationDate,pro.dimensions,pro.replacementModelId],['deprecated','2027-01-08',1024,undefined]);
  assert.equal(cn.models.find(row=>row.id==='BAAI/bge-m3').status,'active');
});

test('Model Studio future retirement is endpoint-scoped across media and vector operations', () => {
  const id = 'qwen-image-2.0-pro-2026-03-03';
  for (const endpoint of ['qwen-dashscope-cn','qwen-dashscope-intl']) {
    const model = imagePresets.find(row => row.id === endpoint).models.find(row => row.id === id);
    assert.deepEqual([model.status, model.deprecationDate, model.recommended], ['deprecated','2027-03-01',false]);
    assert.equal(model.replacementModelId, undefined);
  }
  const em = embeddingPresets.find(row => row.id === 'alibaba-model-studio-cn');
  for (const mid of ['text-embedding-v1','text-embedding-v2']) {
    const model = em.models.find(row => row.id === mid);
    assert.deepEqual([model.status, model.deprecationDate, model.recommended], ['deprecated','2027-03-01',false]);
    assert.equal(model.replacementModelId, undefined);
    assert.equal(model.dimensions, 1536);
  }
  assert.equal(em.models.find(row => row.id === 'qwen3.7-text-embedding').recommended, true);
  assert.equal(isChat('river/river-1-base'), false, 'raw-text completion rather than instruction model');
  assert.equal(decisionModel('langchain/raven-1'), undefined, 'paid route must not replace a free saved ID; per-input contract needs resolution');
});
