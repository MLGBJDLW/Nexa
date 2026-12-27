import assert from 'node:assert/strict';
import test from 'node:test';
import providers from '../../../shared/provider-presets.json' with { type: 'json' };

const provider = id => providers.find(item => item.id === id);
const models = id => provider(id).models;
const model = (owner, id) => models(owner).find(item => item.id === id);
const chat = provider('openrouter');

test('Native Responses and hosted inference profiles keep their endpoint-specific limits', () => {
  for (const id of ['gpt-6.2-astra', 'gpt-6.2-sol']) {
    const m = provider('openai').models.find(m => m.id === id);
    assert.equal(m.recommended, id === 'gpt-6.2-sol');
    assert.equal(m.contextTokens, 1050000);
    assert.equal(m.maxOutputTokens, 128000);
    assert.deepEqual(m.capabilities.reasoning.effortLevels, ['low', 'medium', 'high', 'xhigh', 'max']);
    assert.equal(m.capabilities.reasoning.mode, 'always');
    assert.equal(m.nativeWebSearch.dialect, 'openAiResponses');
    for (const scope of ['us', 'global']) {
      const profile = provider('bedrock').models.find(model => model.id === `${scope}.openai.${id}`);
      assert.equal(profile.access, 'account_enablement');
      assert.equal(profile.contextTokens, m.contextTokens);
      assert.equal(profile.maxOutputTokens, m.maxOutputTokens);
      assert.equal(profile.nativeWebSearch, undefined);
    }
  }
  for (const scope of ['global', 'us']) {
    const astra = model('bedrock', scope + '.openai.gpt-6.3-astra');
    assert.equal(astra.maxOutputTokens, 130_000);
    assert.equal(astra.recommended, false);
    const glm = model('bedrock', scope + '.zai.glm-5.4');
    assert.equal(glm.access, 'account_enablement');
    assert.deepEqual(glm.capabilities.reasoning.effortLevels, ['low', 'high', 'max']);
  }
  assert.equal(provider('openai').models.some(m => m.id.startsWith('gpt-6.2-') && m.id.endsWith('-pro')), false);
  for (const id of ['astra', 'astra-pro', 'sol', 'sol-pro']) {
    const m = provider('openrouter').models.find(m => m.id === `openai/gpt-6.2-${id}`);
    assert.equal(m.recommended, false);
    assert.deepEqual(m.capabilities.reasoning.effortLevels, ['low', 'medium', 'high', 'xhigh', 'max']);
    assert.ok(m.supportedParameters.includes('tools'));
    assert.ok(!m.supportedParameters.includes('temperature'));
  }
});

test('Terra routes retain different reasoning controls and no automatic selection', () => {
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

test('model limits and reasoning defaults follow the selected endpoint', () => {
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
  assert.equal(model('vertex', 'gemini-4-hydrogen').access, 'account_enablement');
  assert.equal(model('vertex', 'gemini-4-carbon').status, 'gated');
  assert.equal(model('vertex-anthropic', 'claude-fable-5-2').recommended, false);
  const hostedMiniMax = model('alibaba-model-studio', 'MiniMax/MiniMax-M3.1-Flash');
  assert.equal(hostedMiniMax.capabilities.reasoning.mode, 'always');
  assert.deepEqual(hostedMiniMax.capabilities.reasoning.effortLevels, ['low', 'medium', 'high', 'xhigh', 'max']);
  assert.equal(model('alibaba-model-studio', 'deepseek-v4.1-flash-1017').contextTokens, 1000000);
  assert.deepEqual(model('qwen-cloud-intl', 'deepseek-v4.1-flash-1017').regions, ['ap-southeast-1']);
  const carbon = model('google', 'gemini-4-carbon');
  assert.equal(carbon.maxOutputTokens, 65_536);
  assert.equal(carbon.capabilities.reasoning.defaultEffort, 'medium');
  const ember = model('meta-model-api', 'muse-ember-1.0');
  assert.equal(ember.maxOutputTokens, 524_288);
  assert.equal(ember.capabilities.reasoning.defaultEffort, 'max');
  for (const id of ['claude-fable-5-2', 'claude-mythos-5-2']) {
    for (const entry of [model('anthropic', id), model('bedrock', `global.anthropic.${id}`)]) {
      assert.equal(entry.capabilities.reasoning.mode, 'always');
      assert.equal(entry.maxOutputTokens, 128_000);
    }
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
  for (const id of ['liquid/lfm-2.5-24b-a2b', 'liquid/lfm-2.5-2.6b']) {
    assert.equal(model('openrouter', id).contextTokens, 128_000);
  }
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

test('Mistral aliases, hosted models and gateway controls remain distinct', () => {
  const ids = [['mistral', ''], ['openrouter', 'mistralai/'], ['vercel-ai-gateway', 'mistral/']];
  for (const [provider, prefix] of ids) {
    for (const size of ['nano', 'flash']) {
      const entry = model(provider, `${prefix}mistral-5-${size}`);
      assert.equal(entry.recommended, false);
      assert.equal(entry.contextTokens, 1_048_576);
      assert.equal(entry.maxOutputTokens, 262_144);
      assert.deepEqual(entry.inputModalities, provider === 'vercel-ai-gateway' ? ['text', 'image', 'file'] : ['text', 'image']);
      assert.equal(entry.supportsTools, true);
      assert.equal(entry.supportsStructuredOutput, true);
      assert.equal(entry.capabilities.reasoning.mode, 'always');
      assert.deepEqual(entry.capabilities.reasoning.effortLevels, ['low', 'high', 'max']);
      assert.equal(entry.capabilities.reasoning.thinkingBudget.enabled, false);
    }
  }
  const large = model('mistral', 'mistral-large-4');
  assert.ok(large.aliases.includes('mistral-large-4-0'));
  assert.deepEqual(large.capabilities.reasoning.effortLevels, ['low', 'medium', 'high']);
  assert.ok(model('mistral', 'mistral-5-nano').aliases.includes('mistral-5-0-nano'));
  assert.deepEqual(model('mistral', 'zai-glm-5-3').capabilities.reasoning.effortLevels, ['low', 'high', 'max']);
  const old = model('mistral', 'deepseek-v4-1-flash-1017');
  assert.equal(old.status, 'deprecated');
  assert.equal(old.replacementModelId, 'deepseek-v4-1-flash-1214');
  const current = model('mistral', old.replacementModelId);
  assert.deepEqual([current.contextTokens, current.maxOutputTokens, current.supportsTools], [1_000_000, 128_000, true]);
  assert.equal(model('mistral', 'mistral-large-4').recommended, true);
  assert.equal(model('openrouter', 'google/gemini-4-hydrogen').recommended, true);
  assert.equal(model('vercel-ai-gateway', 'zai/glm-5.4').recommended, true);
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
  const siliconflow = provider('siliconflow');
  for (const id of ['Qwen/Qwen3.5-4B', 'Qwen/Qwen3-VL-32B-Instruct', 'deepseek-ai/DeepSeek-V4.1-Flash', 'zai-org/GLM-5.3-Flash']) {
    const entry = siliconflow.models.find(item => item.id === id);
    assert.ok(entry, `${id} must be available on its hosted endpoint`);
    assert.equal(entry.supportsTools, true);
    assert.equal(entry.capabilities.reasoning, null, 'a hosted model must not inherit native reasoning controls without hosted evidence');
  }
  for (const region of ['alibaba-model-studio', 'qwen-cloud-intl']) {
    const pro = model(region, 'deepseek-v4-pro-0813');
    assert.deepEqual([pro.contextTokens, pro.maxOutputTokens, pro.supportsTools], [1_000_000, 393_216, true]);
    assert.deepEqual(pro.capabilities.reasoning.effortLevels, ['low', 'high', 'max']);
  }
  for (const [id, context, output] of [
    ['ZHIPU/GLM-5.3', 1_048_576, 131_072],
    ['ZHIPU/GLM-5.2', 1_048_576, 131_072],
    ['kimi/kimi-k3', 1_048_576, 1_048_576],
  ]) {
    const entry = model('qwen-cloud-intl', id);
    assert.equal(entry.contextTokens, context, `${id} uses the exact Singapore token limits`);
    assert.equal(entry.maxOutputTokens, output);
    assert.equal(entry.capabilities.reasoning, null, 'numeric limits do not establish native reasoning controls');
    assert.deepEqual(entry.regions, ['ap-southeast-1']);
  }
});

test('Macaron models require the Singapore cloud account', () => {
  for (const id of ['mindlab/macaron-v1.1-venti', 'mindlab/macaron-v1.1-coding-venti',
    'mindlab/macaron-v1-tall', 'mindlab/macaron-v1.1-venti-pro',
    'mindlab/macaron-v1.1-venti-max', 'mindlab/macaron-v1.1-venti-ultra']) {
    const row = model('qwen-cloud-intl', id);
    assert.deepEqual(row.regions, ['ap-southeast-1']);
    assert.equal(row.access, 'account_enablement');
    assert.equal(row.recommended, false);
    assert.deepEqual(row.capabilities.reasoning.effortLevels, ['low', 'medium', 'high', 'xhigh', 'max']);
    assert.equal(row.capabilities.reasoning.thinkingBudget.maxTokens, row.maxOutputTokens);
    assert.equal(row.inputModalities.includes('video'), /-(max|ultra)$/.test(id));
    assert.ok(providers.filter(p => p.id !== 'qwen-cloud-intl').every(p => !p.models.some(m => m.id === id)), id);
  }
  const pro = model('qwen-cloud-intl', 'mindlab/macaron-v1.1-venti-pro');
  assert.deepEqual(pro.inputModalities, ['text', 'image']);
  assert.equal(pro.contextTokens, 1_048_576);
  assert.equal(pro.maxOutputTokens, 131_072);
  assert.equal(pro.supportsTools, true);
  assert.equal(pro.supportsStructuredOutput, true);
});

test('Alibaba Prime remains explicit and follows each regional base model', () => {
  for (const [id, region] of [['alibaba-model-studio', 'cn-beijing'], ['qwen-cloud-intl', 'ap-southeast-1']]) {
    for (const [baseId, primeId] of [['kimi-k3.1-pro', 'kimi-k3.1-pro-prime'], ['glm-5.3', 'glm-5.3-prime'], ['glm-5.2', 'glm-5.2-fast-preview']]) {
      const base = models(id).find(m => m.id === baseId);
      const prime = models(id).find(m => m.id === primeId);
      assert.deepEqual(prime.capabilities, base.capabilities);
      assert.deepEqual(prime.regions, [region]);
      assert.deepEqual([prime.contextTokens, prime.maxOutputTokens], [base.contextTokens, base.maxOutputTokens]);
      assert.equal(prime.recommended, false);
      assert.equal(prime.access, 'account_enablement');
    }
  }
  for (const provider of ['qwen-token-plan-cn', 'qwen-token-plan-global']) {
    assert.ok(!models(provider).some(m => m.id.endsWith('-prime') || m.id === 'glm-5.2-fast-preview'));
  }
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
    assert.ok(!model('qwen-cloud-intl', id));
  }
});

test('Kimi Pro keeps its own rolling route and parallel tool controls', () => {
  const kimi = model('openrouter', '~moonshotai/kimi-pro-latest');
  assert.equal(kimi.recommended, false);
  assert.deepEqual(kimi.inputModalities, ['text', 'image', 'video']);
  assert.deepEqual(kimi.capabilities.reasoning.effortLevels, ['none', 'low', 'high', 'max']);
  assert.equal(kimi.maxOutputTokens, 943718);
  assert(kimi.supportedParameters.includes('parallel_tool_calls'));
  assert(model('openrouter', '~moonshotai/kimi-latest').supportedParameters.includes('parallel_tool_calls'));
  assert(!model('openrouter', 'moonshotai/kimi-k3.2-flash').supportedParameters.includes('parallel_tool_calls'));
  assert.equal(model('moonshot', '~moonshotai/kimi-pro-latest'), undefined);
});

test('OpenRouter chat variants keep their own token windows and tool controls', () => {
  const tee = model('openrouter', 'deepseek/deepseek-v4.1-flash-1214:tee');
  assert.equal(tee.recommended, false);
  assert.equal(tee.maxOutputTokens, 943_718);
  assert.notEqual(tee.id, model('openrouter', 'deepseek/deepseek-v4.1-flash-1214').id);
  for (const [id, context, output] of [
    ['tencent/hy4-flash', 1_048_576, 65_536],
    ['radixark/daisyrose-27b', 262_144, 235_929],
    ['thinkingmachines/inkling-2-mini', 1_048_576, 65_536],
  ]) {
    const row = model('openrouter', id);
    assert.deepEqual(row.inputModalities, ['text', 'image'], id);
    assert.deepEqual(row.outputModalities, ['text'], id);
    assert.deepEqual([row.contextTokens, row.maxOutputTokens], [context, output], id);
    assert.equal(row.supportsTools, true, id);
    assert.equal(row.supportsStructuredOutput, true, id);
    assert.equal(row.recommended, false, id);
    assert.equal(row.capabilities.reasoning.mode, 'optional', id);
  }
  assert.deepEqual(model('openrouter', 'tencent/hy4-flash').capabilities.reasoning,
    { mode: 'optional', defaultEnabled: true });
  const rose = model('openrouter', 'radixark/daisyrose-27b').capabilities.reasoning;
  assert.deepEqual(rose.effortLevels, ['none', 'low', 'medium', 'xhigh']);
  assert.equal(rose.defaultEffort, 'xhigh');
  assert.equal(rose.thinkingBudget.enabled, false);
  const mini = model('openrouter', 'thinkingmachines/inkling-2-mini');
  assert.equal(mini.status, 'active');
  assert.equal(mini.capabilities.reasoning.defaultEffort, 'high');
  assert.equal(mini.capabilities.reasoning.thinkingBudget.enabled, false);
  assert.ok(providers.filter(p => p !== chat).every(p => !p.models.some(m => m.id === mini.id)));
  assert.equal(model('openrouter', 'thinkingmachines/inkling-2-small').supportsTools, true);
  for (const id of ['xiaomi/mimo-v2.6-flash', 'xiaomi/mimo-v2.6-pro']) {
    assert.equal(model('openrouter', id).contextTokens, 1_048_576);
  }
  assert.equal(model('openrouter', 'deepseek/deepseek-v4-flash-vision-exp').maxOutputTokens, 262_144);
});

test('OpenRouter names independent limits for Ling, Particle and automatic code routing', () => {
  const tiny = model('openrouter', 'inclusionai/ling-3.0-tiny');
  assert.equal(tiny.contextTokens, 262144);
  assert.equal(tiny.maxOutputTokens, 250000);
  assert.equal(tiny.supportsTools, true);
  assert.equal(tiny.supportsStructuredOutput, true);
  assert.equal(tiny.capabilities.vision, false);
  assert.equal(model('openrouter', 'openrouter/auto-code').supportsTools, true);
  const particle = model('openrouter', 'particle-ai/particle-1');
  assert.equal(particle.contextTokens, 1_048_576);
  assert.equal(particle.maxOutputTokens, 943_718);
  assert.equal(particle.supportsTools, true);
  assert.equal(particle.capabilities.reasoning.mode, 'optional');
  assert(particle.capabilities.reasoning.effortLevels.includes('none'));
  assert.equal(model('openrouter', 'particle-ai/particle-1:free').capabilities.reasoning.mode, 'optional');
});

test('OpenRouter tool calling and structured output remain independent', () => {
  for (const id of ['minimax/minimax-m2.7', 'z-ai/glm-4.6v']) {
    const row = model('openrouter', id);
    assert.equal(row.supportsTools, true, id);
    assert.ok(row.supportedParameters.includes('tools'), id);
    assert.equal(row.supportsStructuredOutput, false, id);
    assert.ok(!row.supportedParameters.includes('response_format'), id);
    assert.ok(!row.supportedParameters.includes('structured_outputs'), id);
  }
  assert.equal(model('openrouter', 'minimax/minimax-m2.7').maxOutputTokens, 131_072);
  const pixtral = model('openrouter', 'mistralai/pixtral-large-2502');
  assert.deepEqual(pixtral.inputModalities, ['text', 'image']);
  assert.equal(pixtral.supportsTools, false);
  assert.equal(pixtral.supportsStructuredOutput, false);
  assert.equal(pixtral.capabilities.reasoning, null);
  assert.equal(pixtral.recommended, false);
  assert.equal(pixtral.maxOutputTokens, 102_400);
});

test('OpenRouter restores the Chimera route when Featherless resumes serving it', () => {
  const hosted = model('openrouter', 'tngtech/deepseek-r1t2-chimera');
  assert.equal(hosted.status, 'active');
  assert.equal(hosted.deprecationDate, undefined);
  assert.equal(hosted.contextTokens, 131_072);
  assert.equal(hosted.maxOutputTokens, 32_768);
  assert.equal(hosted.supportsTools, false);
  assert.equal(hosted.supportsStructuredOutput, true);
  assert.ok(hosted.supportedParameters.includes('structured_outputs'));
  assert.equal(hosted.capabilities.reasoning.mode, 'always');
  assert.deepEqual(hosted.inputModalities, ['text']);
  assert.deepEqual(hosted.outputModalities, ['text']);
  assert.equal(hosted.recommended, false);
  assert.equal(hosted.productReadiness, 'known');
  assert.equal(model('deepseek', hosted.id), undefined);
});

test('OpenRouter advertises current parameters on physical and moving routes', () => {
  for (const id of ['~z-ai/glm-flash-latest:tee', 'z-ai/glm-5.3-flash:tee', 'qwen/qwen3-coder-flash']) {
    assert.ok(model('openrouter', id).supportedParameters.includes('parallel_tool_calls'), id);
  }
  assert.equal(model('openrouter', 'qwen/qwen3.7-flash').maxOutputTokens, 131_072);
  assert.ok(!model('openrouter', 'tencent/hy4-flash').supportedParameters.includes('max_completion_tokens'));
  for (const id of [
    'deepseek/deepseek-v4.1-flash', 'deepseek/deepseek-v4-flash', 'deepseek/deepseek-v4-flash-0731',
    'z-ai/glm-4.7', '~deepseek/deepseek-v4-flash-latest', 'openrouter/pareto-code',
    'typesafe/jev-router', 'openrouter/auto-beta', 'openrouter/auto-code',
  ]) {
    assert.ok(!model('openrouter', id).supportedParameters.includes('top_a'), id);
  }
  const v31 = model('openrouter', 'deepseek/deepseek-chat-v3.1').supportedParameters;
  assert.ok(!v31.includes('logprobs') && !v31.includes('top_logprobs'));
  assert.ok(!model('openrouter', 'openrouter/free').supportedParameters.includes('logit_bias'));
  assert.ok(!model('openrouter', 'xiaomi/mimo-v2.6-flash').supportedParameters
    .some(key => ['parallel_tool_calls', 'logprobs', 'top_logprobs'].includes(key)));
  assert.ok(model('openrouter', 'inclusionai/ling-3.2-flash').supportedParameters.includes('response_format'));
  assert.equal(model('openrouter', 'tencent/hy3').status, 'removed');
  assert.equal(model('openrouter', 'tencent/hy3').replacementModelId, undefined);
});

test('verified OpenRouter reasoning does not invent effort levels or change neighboring IDs', () => {
  const find = id => chat.models.find(row => row.id === id);
  for (const id of ['inclusionai/lingsante-3.1-air-vl', 'inclusionai/ling-3.2-flash']) {
    const row = find(id);
    assert.equal(row?.recommended, false);
    const reasoning = row?.capabilities?.reasoning;
    assert.equal(reasoning?.mode, 'optional');
    assert.equal(reasoning?.defaultEnabled, true);
    assert.deepEqual(reasoning?.effortLevels, []);
    assert.equal(reasoning?.thinkingBudget?.enabled, false);
    assert(row?.supportedParameters.includes('reasoning'));
    assert(!row?.supportedParameters.includes('reasoning_effort'));
  }
  const ernie = find('baidu/ernie-5.5-flash-preview:free');
  assert.equal(ernie?.status, 'preview');
  assert.equal(ernie?.capabilities?.reasoning?.mode, 'optional');
  assert.deepEqual(ernie?.capabilities?.reasoning?.effortLevels, ['none', 'low', 'medium', 'high']);
  assert.equal(ernie?.capabilities?.reasoning?.defaultEffort, 'high');
  assert.equal(ernie?.capabilities?.reasoning?.defaultEnabled, true);
  assert(ernie?.supportedParameters.includes('reasoning_effort'));
  assert.equal(find('inclusionai/ling-3.2-flash:free')?.status, 'removed');
});

test('OpenRouter Qwen3.8 Flash keeps advertised tools and limits without stale penalties', () => {
  const row = chat.models.find(model => model.id === 'qwen/qwen3.8-flash');
  assert.equal(row?.status, 'active');
  assert.equal(row?.contextTokens, 1000000);
  assert.equal(row?.maxOutputTokens, 131072);
  for (const param of ['tools', 'reasoning', 'structured_outputs', 'presence_penalty', 'frequency_penalty']) {
    assert(row?.supportedParameters.includes(param), param);
  }
  for (const param of ['min_p', 'repetition_penalty']) {
    assert(!row?.supportedParameters.includes(param), param);
  }
});
