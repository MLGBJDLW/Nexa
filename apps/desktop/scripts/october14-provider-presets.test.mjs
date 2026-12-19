import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
const read = name => JSON.parse(readFileSync(new URL(`../../../shared/${name}.json`, import.meta.url), 'utf8'));
const providers = read('provider-presets');
const model = (provider, id) => providers.find(item => item.id === provider).models.find(item => item.id === id || item.aliases?.includes(id));

test('Kimi Pro rolling routing and retirement notices stay scoped to their published endpoints', () => {
  const kimi = model('openrouter', '~moonshotai/kimi-pro-latest');
  assert.equal(kimi.recommended, false);
  assert.deepEqual(kimi.inputModalities, ['text', 'image', 'video']);
  assert.deepEqual(kimi.capabilities.reasoning.effortLevels, ['none', 'low', 'high', 'max']);
  assert.equal(kimi.maxOutputTokens, 943718);
  assert(kimi.supportedParameters.includes('parallel_tool_calls'));
  assert(!model('openrouter', '~moonshotai/kimi-latest').supportedParameters.includes('parallel_tool_calls'));
  assert.equal(model('moonshot', '~moonshotai/kimi-pro-latest'), undefined);
  assert.equal(model('mistral', 'glm-5-2').status, 'removed');
  assert.equal(model('siliconflow', 'tencent/Hy4-preview').deprecationDate, '2026-12-07');
  for (const id of ['tencent/Hy4-preview', 'XingChenAGI/Xing4.0-29B']) {
    assert.equal(model('siliconflow', id).status, 'removed');
  }
  for (const preset of providers.filter(item => item.id.startsWith('tencent-'))) {
    assert.equal(model(preset.id, 'deepseek/deepseek-v4-flash-0731').status, 'removed');
    assert.equal(model(preset.id, 'deepseek/deepseek-flash').status, 'active');
    assert.equal(model(preset.id, 'deepseek-v4-pro-202606').status,
      preset.id === 'tencent-token-plan-cn' ? 'removed' : 'active');
  }
  assert.equal(model('google', 'gemini-3.1-flash-lite').replacementModelId, 'gemini-3.5-flash-lite');
  assert.equal(model('openrouter', 'anthropic/claude-sonnet-4.5').status, 'deprecated');
});

test('November 6 routes retain endpoint capabilities and remove unavailable MiniMax choices', () => {
  const tiny = model('openrouter', 'inclusionai/ling-3.0-tiny');
  assert.equal(tiny.contextTokens, 262144);
  assert.equal(tiny.maxOutputTokens, 250000);
  assert.equal(tiny.supportsTools, true);
  assert.equal(tiny.supportsStructuredOutput, true);
  assert.equal(tiny.capabilities.vision, false);
  assert.equal(model('openrouter', 'openrouter/auto-code').supportsTools, true);
  for (const id of ['minimax/minimax-01', 'minimax/minimax-m2', 'minimax/minimax-m2.1', 'minimax/minimax-m2-her']) {
    assert.equal(model('openrouter', id).status, 'removed');
    assert.equal(model('openrouter', id).replacementModelId, undefined);
  }
  const video = read('video-provider-presets').find(row => row.id === 'openrouter-video').models;
  for (const [id, duration] of [['google/gemini-omni-1.1-flash', 10], ['google/gemini-omni-1.2-flash', 15]]) {
    const row = video.find(row => row.modelId === id);
    assert.equal(row.selectable, true);
    assert.deepEqual(row.operationCapabilities.map(op => op.operation), ['text_to_video', 'image_to_video', 'first_last_frame']);
    assert.equal(Math.max(...row.operationCapabilities[0].durationOptions[0].durationsSeconds), duration);
  }
  const decisions = read('system-one-provider-presets').find(row => row.id === 'openrouter').models;
  assert.equal(decisions.some(row => row.id === 'cloudflare/clairic'), false, 'extraction-only routes cannot use the Decisions wire contract');
});

test('aggregators keep complete routed metadata and independent regional model access', () => {
  for (const [id, efforts] of [
    ['google/gemini-4-carbon', ['low', 'medium', 'high']],
    ['google/gemini-4-hydrogen', ['low', 'medium', 'high', 'xhigh']],
  ]) {
    const entry = model('openrouter', id);
    assert.equal(entry.capabilities.reasoning.mode, 'always');
    assert.deepEqual(entry.capabilities.reasoning.effortLevels, efforts);
    assert.equal(entry.supportsTools, true);
    assert.equal(entry.contextTokens, 1_048_576);
  }
  const siliconflow = providers.find(item => item.id === 'siliconflow');
  for (const id of ['Qwen/Qwen3.5-4B', 'Qwen/Qwen3-VL-32B-Instruct', 'deepseek-ai/DeepSeek-V4.1-Flash', 'zai-org/GLM-5.3-Flash']) {
    const entry = siliconflow.models.find(item => item.id === id);
    assert.ok(entry, `${id} must be available on its hosted endpoint`);
    assert.equal(entry.supportsTools, true);
    assert.equal(entry.capabilities.reasoning, null, 'a hosted model must not inherit native reasoning controls without hosted evidence');
  }
  assert.equal(model('siliconflow', 'Qwen/Qwen3-Coder-30B-A3B-Instruct').status, 'deprecated');
  assert.equal(model('siliconflow', 'Qwen/Qwen3-Coder-30B-A3B-Instruct').deprecationDate, '2026-11-16');
  for (const provider of ['qwen-token-plan-cn', 'qwen-token-plan-global']) {
    const entry = model(provider, 'qwen4-max-preview');
    assert.deepEqual(entry.capabilities.reasoning.effortLevels, ['low', 'medium', 'xhigh']);
    assert.equal(entry.maxOutputTokens, 393_216);
    assert.equal(entry.status, 'deprecated');
    assert.equal(entry.replacementModelId, 'qwen4-max');
  }
  for (const provider of ['alibaba-model-studio', 'qwen-cloud-intl']) {
    assert.equal(providers.find(item => item.id === provider).models.some(item => item.id === 'qwen4-max-preview'), false);
  }
  for (const [id, context, output] of [
    ['deepseek-v4-pro-0813', 1_000_000, 393_216],
    ['ZHIPU/GLM-5.3', 1_048_576, 131_072],
    ['ZHIPU/GLM-5.2', 1_048_576, 131_072],
    ['kimi/kimi-k3', 1_048_576, 1_048_576],
  ]) {
    const entry = model('qwen-cloud-intl', id);
    assert.equal(entry.contextTokens, context, `${id} uses the exact Singapore specification rather than rounded 1M prose`);
    assert.equal(entry.maxOutputTokens, output);
    assert.equal(entry.capabilities.reasoning, null, 'numeric limits do not establish native reasoning controls');
    assert.deepEqual(entry.regions, ['ap-southeast-1']);
  }
});

test('October 29 catalog keeps Particle capabilities and retires unavailable free decision routes without remapping them', () => {
  const particle = model('openrouter', 'particle-ai/particle-1');
  assert.equal(particle.contextTokens, 1_048_576);
  assert.equal(particle.maxOutputTokens, 943_718);
  assert.equal(particle.supportsTools, true);
  assert.equal(particle.capabilities.reasoning.mode, 'optional');
  assert(particle.capabilities.reasoning.effortLevels.includes('none'));
  const decisions = read('system-one-provider-presets').find(row => row.id === 'openrouter').models;
  for (const name of ['mammoth', 'elephant']) {
    const retired = decisions.find(row => row.id === `baseten/${name}-1:free`);
    assert.equal(retired.status, 'removed');
    assert.equal(retired.replacementModelId, undefined);
    assert.equal(decisions.find(row => row.id === `baseten/${name}-1`).status, 'active');
  }
});

test('October 28 Terra routes retain different reasoning controls and no automatic selection', () => {
  for (const [provider, id, mandatory] of [
    ['openai', 'gpt-6.1-terra', false],
    ['openrouter', 'openai/gpt-6.1-terra', false],
    ['openrouter', 'openai/gpt-6.1-terra-pro', true],
  ]) {
    const row = model(provider, id);
    assert.equal(row.contextTokens, 1_050_000);
    assert.equal(row.maxOutputTokens, 128_000);
    assert.equal(row.supportsTools, true);
    assert.equal(row.capabilities.vision, true);
    assert.equal(row.capabilities.reasoning.mode, mandatory ? 'always' : 'optional');
    assert.deepEqual(row.capabilities.reasoning.effortLevels, mandatory
      ? ['low', 'medium', 'high', 'xhigh', 'max']
      : ['none', 'low', 'medium', 'high', 'xhigh', 'max']);
    assert.equal(row.productReadiness, 'known');
    assert.equal(row.recommended, false);
  }
  const bonsai = model('openrouter', 'prism-ml/ternary-bonsai-2-9b');
  assert.equal(bonsai.contextTokens, 262_144);
  assert.equal(bonsai.maxOutputTokens, 65_536);
  assert.deepEqual(bonsai.capabilities.reasoning.effortLevels, []);
  assert.equal(bonsai.capabilities.reasoning.thinkingBudget.enabled, false);
  assert.equal(bonsai.supportedParameters.includes('reasoning_effort'), false);
  const flash = model('siliconflow', 'zai-org/GLM-5.3-Flash');
  assert.equal(flash.capabilities.vision, true);
  assert.equal(flash.capabilities.reasoning, null);
  assert.equal(model('zhipu-intl', 'glm-5.3-flashx-legal').access, 'public');
  assert.equal(model('zhipu', 'glm-5.3-flashx-legal').access, 'application');
});

test('October 23 shutdowns retire only the verified endpoints without paid replacements', () => {
  for (const id of ['gpt-4.1-nano', 'o4-mini', 'o3-mini']) {
    assert.equal(model('openai', id).status, 'removed');
    assert.equal(model('openai', id).deprecationDate, '2026-10-23');
  }
  const images = read('image-provider-presets').find(row => row.id === 'openai').models;
  assert.equal(images.find(row => row.id === 'gpt-image-1').status, 'removed');
  for (const id of ['gpt-image-1-mini', 'gpt-image-1.5', 'gpt-image-1.5-2025-12-16', 'chatgpt-image-latest']) {
    assert.equal(images.find(row => row.id === id).status, 'removed');
  }
  for (const id of ['arcee-ai/trinity-large-thinking', 'ibm-granite/granite-4.0-h-micro', 'nvidia/nemotron-3-super-120b-a12b:free']) {
    assert.equal(model('openrouter', id).status, 'removed');
    assert.equal(model('openrouter', id).replacementModelId, undefined);
  }
  assert.notEqual(model('openrouter', 'openai/gpt-4.1-nano').status, 'removed');
});

test('Titan embeddings expose only supported text dimensions and canonical decision models', () => {
  const embeddings = read('embedding-provider-presets').find(row => row.id === 'openrouter').models;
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
  const decisions = read('system-one-provider-presets').find(row => row.id === 'openrouter').models;
  const titanMultimodal = embeddings.find(row => row.id === 'amazon/titan-embed-image-v1');
  assert.equal(titanMultimodal.effectiveInputTokens, 128);
  assert.deepEqual(titanMultimodal.inputModalities, ['text']);
  assert.deepEqual(titanMultimodal.allowedDimensions, [1024, 384, 256]);
  assert.equal(decisions.find(row => row.id === 'liquid/d1.1').contextTokens, 65_536);
  assert.equal(decisions.find(row => row.id === '~liquid/d1-latest').contextTokens, 65_536);
});

test('new embedding routes preserve exact dimensions and text adapter boundaries', () => {
  const embeddings = read('embedding-provider-presets');
  const lookup = (provider, id) => embeddings.find(item => item.id === provider).models.find(item => item.id === id);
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
  for (const [id, dimensions] of [['mongodb/voyage-4', 1024], ['mongodb/voyage-4-large', 1024], ['mongodb/voyage-4-lite', 1024], ['mongodb/voyage-code-4', 1024], ['qwen/qwen3-embedding-4b', 2560], ['mistralai/mistral-embed-2312', 1024], ['mistralai/codestral-embed-2505', 1536]]) {
    const row = lookup('openrouter', id);
    assert.equal(row.dimensions, dimensions);
    assert.equal(row.supportsDimensionOverride, false);
    assert.equal(row.status, 'active');
  }
});

test('new native model IDs carry endpoint-specific limits and reasoning defaults', () => {
  const hydrogen = model('google', 'gemini-4-hydrogen');
  assert.equal(hydrogen.contextTokens, 1_048_576);
  assert.equal(hydrogen.maxOutputTokens, 65_536);
  assert.equal(hydrogen.capabilities.reasoning.mode, 'always');
  assert.equal(hydrogen.capabilities.reasoning.defaultEffort, 'high');
  assert.deepEqual(hydrogen.capabilities.reasoning.effortLevels, ['low', 'medium', 'high', 'xhigh']);
  assert.equal(model('openrouter', 'google/gemini-4-hydrogen').capabilities.reasoning.defaultEffort, 'medium');
  for (const id of ['google', 'vertex']) {
    const neon = model(id, 'gemini-4-neon');
    assert.equal(neon.maxOutputTokens, 65_536);
    assert.equal(neon.access, 'account_enablement');
    assert.deepEqual(neon.capabilities.reasoning.effortLevels, ['low', 'medium', 'high', 'xhigh']);
    assert.equal(neon.capabilities.reasoning.defaultEffort, 'high');
  }
  assert.equal(model('openrouter', 'google/gemini-4-neon').capabilities.reasoning.defaultEffort, 'medium');
  assert.equal(model('openrouter', 'thinkingmachines/inkling-2-small').supportsTools, true);
  assert.equal(model('openrouter', 'particle-ai/particle-1:free').capabilities.reasoning.mode, 'optional');
  assert.equal(model('siliconflow', 'Pro/zai-org/GLM-5.1').status, 'removed');
  assert.equal(model('siliconflow', 'Pro/zai-org/GLM-5.1').deprecationDate, '2026-11-10');
  assert.equal(model('vertex', 'gemini-4-hydrogen').access, 'account_enablement');
  assert.equal(model('vertex', 'gemini-4-carbon').status, 'gated');
  assert.equal(model('vertex-anthropic', 'claude-fable-5-2').recommended, false);
  for (const id of ['global.anthropic.claude-fable-5-2', 'global.anthropic.claude-mythos-5-2']) {
    assert.equal(model('bedrock', id).capabilities.reasoning.mode, 'always');
    assert.equal(model('bedrock', id).maxOutputTokens, 128_000);
  }
  const hostedMiniMax = model('alibaba-model-studio', 'MiniMax/MiniMax-M3.1-Flash');
  assert.equal(hostedMiniMax.capabilities.reasoning.mode, 'always');
  assert.deepEqual(hostedMiniMax.capabilities.reasoning.effortLevels, ['low', 'medium', 'high', 'xhigh', 'max']);
  assert.equal(model('zhipu', 'glm-5.3-flashx-legal').access, 'application');
  assert.equal(model('siliconflow', 'deepseek-ai/DeepSeek-V4.1-Flash').capabilities.reasoning, null);
  assert.equal(model('openrouter', 'recursive/flint-v1.0:free').capabilities.reasoning.mode, 'always');
  assert.equal(model('alibaba-model-studio', 'deepseek-v4.1-flash-1017').contextTokens, 1000000);
  assert.deepEqual(model('qwen-cloud-intl', 'deepseek-v4.1-flash-1017').regions, ['ap-southeast-1']);
  const qwen4 = model('qwen-token-plan-cn', 'qwen4-max-preview');
  assert.equal(qwen4.maxOutputTokens, 393_216);
  assert.equal(qwen4.capabilities.reasoning.defaultEffort, 'xhigh');
  assert.equal(qwen4.deprecationDate, '2026-11-25');
  const globalQwen4 = model('qwen-token-plan-global', 'qwen4-max-preview');
  assert.deepEqual(globalQwen4.regions, ['ap-southeast-1']);
  assert.deepEqual(globalQwen4.capabilities.reasoning.effortLevels, ['low', 'medium', 'xhigh']);
  const carbon = model('google', 'gemini-4-carbon');
  assert.equal(carbon.maxOutputTokens, 65_536);
  assert.equal(carbon.capabilities.reasoning.defaultEffort, 'medium');
  const ember = model('meta-model-api', 'muse-ember-1.0');
  assert.equal(ember.maxOutputTokens, 524_288);
  assert.equal(ember.capabilities.reasoning.defaultEffort, 'max');
  for (const id of ['claude-fable-5-2', 'claude-mythos-5-2']) {
    assert.equal(model('anthropic', id).capabilities.reasoning.mode, 'always');
    assert.equal(model('anthropic', id).maxOutputTokens, 128_000);
  }
  const argon = model('google', 'gemini-4-argon');
  assert.equal(argon.contextTokens, 1_048_576);
  assert.equal(argon.maxOutputTokens, 65_536);
  assert.equal(argon.capabilities.promptCache, true, 'Argon supports implicit cache reuse; explicit cache markers remain disabled by its runtime profile');
  assert.deepEqual(argon.capabilities.reasoning.effortLevels, ['low', 'medium', 'high']);
  for (const provider of ['google', 'vertex']) {
    for (const id of ['gemini-3.6-flash', 'gemini-3.7-flash', 'gemini-3.8-flash']) {
      assert.equal(model(provider, id).capabilities.reasoning.mode, 'always', `${provider}/${id} cannot disable thinking`);
    }
  }
  assert.equal(model('doubao', 'glm-5-2-260617').capabilities.reasoning.defaultEffort, 'high');
  assert.deepEqual(model('doubao', 'glm-5-2-260617').capabilities.reasoning.effortLevels, ['high', 'max']);
  for (const id of ['doubao-seed-2-0-mini-260428', 'doubao-seed-character-260628']) assert.equal(model('doubao', id).capabilities.reasoning.defaultEffort, 'medium');
  for (const id of ['deepseek-v4-pro-ga-260813', 'deepseek-v4-flash-ga-260731']) assert.equal(model('doubao', id).maxOutputTokens, 384_000);
  assert.equal(model('openrouter', 'liquid/lfm-2.5-24b-a2b').contextTokens, 128_000);
  assert.equal(model('openrouter', 'liquid/lfm-2.5-2.6b').contextTokens, 128_000);
  assert.equal(model('openrouter', 'liquid/lfm-2.5-2.6b:free').contextTokens, 65_536);
  assert.equal(model('openrouter', 'liquid/lfm-2.5-2.6b:free').replacementModelId, undefined, 'free selections must not silently switch to a paid route');
  const arkKimi = model('doubao', 'kimi-k3-1-pro-261024');
  assert.equal(arkKimi.contextTokens, 1_024_000);
  assert.equal(arkKimi.maxOutputTokens, 128_000);
  assert.deepEqual(arkKimi.capabilities.reasoning.effortLevels, ['low', 'high', 'max']);
  assert.equal(arkKimi.capabilities.reasoning.mode, 'always');
  for (const id of ['scaledown/summarize', 'scaledown/extract']) {
    assert.equal(model('openrouter', id).supportsTools, false);
    assert.equal(model('openrouter', id).recommended, false);
  }
});

test('confirmed route removals remain tombstones while future retirements remain deprecated', () => {
  for (const id of ['openai/gpt-3.5-turbo', 'openai/gpt-3.5-turbo-instruct']) {
    assert.equal(model('openrouter', id).status, 'removed');
    assert.equal(model('openrouter', id).replacementModelId, undefined);
  }
  assert.equal(model('openrouter', 'minimax/minimax-m3.1-flash:free').status, 'removed');
  assert.equal(model('openrouter', 'minimax/minimax-m3.1-flash:free').replacementModelId, undefined, 'an unavailable free route must never migrate into billing');
  assert.equal(model('openrouter', 'minimax/minimax-m3.1-flash').status, 'active');
  assert.equal(model('alibaba-model-studio', 'xiaomi/mimo-v2.5-pro').status, 'removed');
  assert.equal(model('alibaba-model-studio', 'xiaomi/mimo-v2.5-pro').replacementModelId, 'xiaomi/mimo-v2.6-pro-ultraspeed');
  for (const id of ['apodex/apodex-1.1-mini:free', 'inclusionai/ling-3.0-flash-fin', 'inclusionai/ling-3.0-flash-sante']) assert.equal(model('openrouter', id).status, 'removed');
  assert.equal(model('openrouter', 'google/gemini-2.5-pro-preview-05-06').status, 'removed');
  for (const id of ['gpt-4o', 'gpt-4o-mini', 'gpt-4.1', 'gpt-4.1-mini']) {
    assert.equal(model('openai', id).status, 'deprecated');
    assert.equal(model('openai', id).deprecationDate, '2027-01-14');
  }
  assert.equal(read('image-provider-presets').flatMap(item => item.models).find(item => item.id === 'inclusionai/ming-image-0.1-design').status, 'removed');
});

test('Bailian Kimi K3.1 Pro has distinct Beijing direct-supply entries and fixed maximum effort', () => {
  for (const id of ['kimi/kimi-k3.1-pro', 'kimi/kimi-k3.1-pro-highspeed']) {
    const entry = model('alibaba-model-studio', id);
    assert.ok(entry, `${id} must be selectable without a discovery credential`);
    assert.equal(entry.capabilities.reasoning.mode, 'always');
    assert.deepEqual(entry.capabilities.reasoning.effortLevels, ['max']);
    assert.equal(entry.capabilities.reasoning.thinkingBudget.enabled, false);
    assert.equal(entry.capabilities.vision, true);
    assert.equal(entry.supportsTools, true);
    assert.equal(entry.contextTokens, 1_048_576);
    assert.deepEqual(entry.regions, ['cn-beijing']);
    assert.ok(!read('provider-presets').find(item=>item.id==='qwen-cloud-intl').models.some(item=>item.id===id));
  }
});

test('routed aliases retain compatibility and new embedding routes use supported text contracts', () => {
  for (const [id, replacement] of [['gemini-3.7-flash', 'gemini-3.8-flash'], ['gemini-3.5-flash', 'gemini-3.6-flash']]) {
    assert.equal(model('google', id).status, 'deprecated');
    assert.equal(model('google', id).replacementModelId, replacement);
  }
  assert.equal(model('openrouter', 'unbiased/pareto').replacementModelId, undefined);
  const pareto = model('openrouter', '~unbiased/pareto-latest');
  assert.equal(pareto.deprecationDate, undefined);
  assert.equal(pareto.status, 'deprecated');
  assert.equal(pareto.contextTokens, 262144);
  assert.equal(pareto.supportsTools, false);
  const embeddings = read('embedding-provider-presets').find(row => row.id === 'openrouter').models;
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

test('November 4 hosted reasoning and Voyage aliases follow their endpoint contracts', () => {
  for(const id of ['mistral-large-4','mistral-large-4-0']) assert.deepEqual(model('mistral',id).capabilities.reasoning.effortLevels,['low','medium','high']);
  assert.deepEqual(model('mistral','zai-glm-5-3').capabilities.reasoning.effortLevels,['low','high','max']);
  assert.equal(model('mistral','deepseek-v4-1-flash-1017').status,'preview');
  assert.equal(model('siliconflow','zai-org/GLM-4.5V').status,'removed');
  for(const row of read('embedding-provider-presets').find(x=>x.id==='openrouter').models.filter(x=>x.id.startsWith('mongodb/'))) assert(row.aliases.includes(row.id.replace('mongodb/','voyageai/')));
});

test('November 12 routed Gemini Decisions remains opt-in on the supported Decisions endpoint', () => {
  const decisions = read('system-one-provider-presets');
  const router = decisions.find(row => row.id === 'openrouter');
  const model = router.models.find(row => row.id === 'google/gemini-decision-1');
  assert.equal(router.baseUrl, 'https://openrouter.ai/api/v1');
  assert.equal(router.models[0].id, 'nace-ai/drex-max-finance');
  assert.equal(model.recommended, false);
  assert.equal(model.contextTokens, 262144);
  assert.deepEqual(model.inputModalities, ['text', 'image', 'audio', 'video', 'file']);
  assert.deepEqual(model.outputModalities, ['decisions']);
  assert.equal(decisions.some(row => row.id === 'google'), false, 'native Google needs a separate wire adapter');
  assert.equal(providers.some(row => row.models?.some(model => model.id === 'google/gemini-decision-1')), false);
});

test('free Decider routes stay unique and opt-in on the Decisions provider', () => {
  const presets = read('system-one-provider-presets');
  const router = presets.find(row => row.id === 'openrouter');
  for (const id of [
    'perplexity/pplx-decider-v1.3:free', 'perplexity/pplx-decider-flash-v1.3:free',
    '~perplexity/pplx-decider-latest:free', '~perplexity/pplx-decider-flash-latest:free',
  ]) {
    const matches = router.models.filter(row => row.id === id);
    assert.equal(matches.length, 1, `${id} must appear exactly once in OpenRouter Decisions`);
    const [item] = matches;
    assert.equal(item.recommended, false);
    assert.equal(item.contextTokens, 262144);
    assert.equal(item.status, 'active');
    assert.equal(item.resolvedModel, undefined);
    assert.deepEqual(item.inputModalities, ['text', 'image']);
    assert.deepEqual(item.outputModalities, ['decisions']);
    assert.equal(providers.some(row => row.models?.some(model => model.id === id || model.aliases?.includes(id))), false);
    assert.equal(presets.some(row => row.id !== 'openrouter' && row.models?.some(model => model.id === id || model.aliases?.includes(id))), false);
  }
  for (const id of ['perplexity/pplx-decider-v1.2', 'perplexity/pplx-decider-flash-v1.2']) {
    const matches = router.models.filter(row => row.id === id);
    assert.equal(matches.length, 1, `${id} must remain a unique selectable route`);
    const [item] = matches;
    const announcedRetirement = id === 'perplexity/pplx-decider-flash-v1.2';
    assert.equal(item.status, announcedRetirement ? 'deprecated' : 'active');
    assert.equal(item.deprecationDate, announcedRetirement ? '2026-12-28' : undefined);
    assert.equal(item.resolvedModel, undefined);
    assert.equal(item.replacementModelId, undefined);
  }
});

test('HeyGen Decisions routes remain opt-in and retired router models retain saved IDs', () => {
  const router = read('system-one-provider-presets').find(row => row.id === 'openrouter');
  for (const [id, context] of [
    ['heygen/heygen-decision-1', 262144],
    ['heygen/heygen-decision-1-turbo', 262144],
  ]) {
    const matches = router.models.filter(row => row.id === id);
    assert.equal(matches.length, 1);
    const [entry] = matches;
    assert.equal(entry.contextTokens, context);
    assert.equal(entry.recommended, false);
    assert.equal(entry.status, 'active');
    assert.deepEqual(entry.inputModalities, ['text', 'image', 'video', 'audio']);
    assert.deepEqual(entry.outputModalities, ['decisions']);
    assert.equal(providers.some(row => row.models?.some(model => model.id === id)), false);
  }
  assert.equal(router.models.some(row => row.id === 'cloudflare/clairic'), false);
  for (const id of ['stepfun/step-3.5-flash', 'qwen/qwen3-vl-30b-a3b-thinking', 'tencent/hunyuan-a13b-instruct']) {
    const entry = model('openrouter', id);
    assert.equal(entry.status, 'removed');
    assert.equal(entry.deprecationDate, '2026-11-15');
    assert.equal(entry.replacementModelId, undefined);
  }
});

test('December 18 Mistral 5 routes are opt-in and keep distinct reasoning contracts', () => {
  const ids = [['mistral', '', ['low', 'high', 'max']], ['openrouter', 'mistralai/', ['low', 'high', 'max']], ['vercel-ai-gateway', 'mistral/', ['low', 'high']]];
  for (const [provider, prefix, efforts] of ids) {
    for (const size of ['nano', 'flash']) {
      const entry = model(provider, `${prefix}mistral-5-${size}`);
      assert.equal(entry.recommended, false);
      assert.equal(entry.contextTokens, 1_048_576);
      assert.equal(entry.maxOutputTokens, 262_144);
      assert.deepEqual(entry.inputModalities, ['text', 'image']);
      assert.equal(entry.supportsTools, true);
      assert.equal(entry.supportsStructuredOutput, true);
      assert.equal(entry.capabilities.reasoning.mode, 'always');
      assert.deepEqual(entry.capabilities.reasoning.effortLevels, efforts);
      assert.equal(entry.capabilities.reasoning.thinkingBudget.enabled, false);
    }
  }
  assert.equal(model('mistral', 'mistral-5-0-nano').id, 'mistral-5-nano');
  assert.equal(model('mistral', 'mistral-large-4').recommended, true);
  assert.equal(model('openrouter', 'google/gemini-4-hydrogen').recommended, true);
  assert.equal(model('vercel-ai-gateway', 'zai/glm-5.4').recommended, true);

  const tee = model('openrouter', 'deepseek/deepseek-v4.1-flash-1214:tee');
  assert.equal(tee.recommended, false);
  assert.equal(tee.maxOutputTokens, 943_718);
  assert.notEqual(tee.id, model('openrouter', 'deepseek/deepseek-v4.1-flash-1214').id);

  const inkling = model('openrouter', 'thinkingmachines/inkling-small');
  assert.equal(inkling.status, 'deprecated');
  assert.equal(inkling.deprecationDate, '2026-12-24');
  assert(!inkling.replacementModelId);
});
