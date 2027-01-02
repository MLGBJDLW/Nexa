import assert from 'node:assert/strict';
import test from 'node:test';
import providers from '../../../shared/provider-presets.json' with { type: 'json' };

const provider = id => providers.find(item => item.id === id);
const models = id => provider(id).models;
const model = (owner, id) => models(owner).find(item => item.id === id);
const chat = provider('openrouter');

test('gateway retirements stay independent of the publisher and regional routes', () => {
  const friendli = model('friendli', 'zai-org/GLM-5.2');
  assert.equal(friendli.status, 'removed');
  assert.equal(friendli.recommended, false);
  assert.equal(friendli.replacementModelId, undefined);
  assert.equal(friendli.deprecationDate, '2026-12-28');
  assert.equal(model('friendli', 'zai-org/GLM-5.3').status, 'active');
  const oldGlm = model('mistral', 'zai-glm-5-2');
  assert.ok(oldGlm.aliases.includes('glm-5-2'));
  assert.equal(oldGlm.status, 'removed');
  for (const id of ['z-ai/glm-5.1', 'z-ai/glm-4.7']) {
    const row = model('openrouter', id);
    assert.equal(row.status, 'active');
    assert.equal(row.deprecationDate, undefined);
    assert.equal(row.replacementModelId, undefined);
  }
  for (const endpoint of ['zhipu', 'zhipu-intl']) {
    assert.equal(model(endpoint, 'glm-4.7').deprecationDate, undefined);
  }
  assert.equal(model('siliconflow', 'Qwen/Qwen3-Coder-30B-A3B-Instruct').status, 'deprecated');
  assert.equal(model('siliconflow', 'Qwen/Qwen3-Coder-30B-A3B-Instruct').deprecationDate, '2026-11-16');
  assert.equal(model('siliconflow', 'Pro/zai-org/GLM-5.1').deprecationDate, '2026-11-10');
  assert.equal(model('siliconflow', 'tencent/Hy4-preview').deprecationDate, '2026-12-07');
  for (const id of ['tencent/Hy4-preview', 'XingChenAGI/Xing4.0-29B', 'Pro/zai-org/GLM-5.1', 'zai-org/GLM-4.5V']) {
    assert.equal(model('siliconflow', id).status, 'removed', id);
  }
  const baseten = models('baseten').filter(row => row.deprecationDate === '2026-12-23');
  assert.equal(baseten.length, 5);
  for (const row of baseten) {
    assert.equal(row.status, 'removed', row.id);
    assert.equal(model('baseten', row.replacementModelId)?.status, 'active', row.id);
  }
  for (const preset of providers.filter(item => item.id.startsWith('tencent-'))) {
    const oldFlash = model(preset.id, 'deepseek-v4-flash-202605');
    assert.ok(oldFlash.aliases.includes('deepseek/deepseek-v4-flash-0731'));
    assert.equal(oldFlash.status, 'removed');
    assert.equal(model(preset.id, 'deepseek/deepseek-flash').status, 'active');
    assert.equal(model(preset.id, 'deepseek-v4-pro-202606').status,
      preset.id === 'tencent-token-plan-cn' ? 'removed' : 'active');
  }
  assert.equal(model('google', 'gemini-3.1-flash-lite').replacementModelId, 'gemini-3.5-flash-lite');
  assert.equal(model('openrouter', 'anthropic/claude-sonnet-4.5').status, 'deprecated');
});

test('TokenHub retires Hy3 and the two legacy mainland role models on their own endpoints', () => {
  for (const endpoint of ['tencent-tokenhub-cn', 'tencent-tokenhub-cn-sg', 'tencent-tokenhub-intl', 'tencent-token-plan-cn']) {
    const row = model(endpoint, 'hy3');
    assert.deepEqual([row.status, row.recommended, row.deprecationDate], ['removed', false, '2026-12-30']);
    assert.equal(model(endpoint, row.replacementModelId).status, 'active');
  }
  for (const id of ['hy-role', 'hunyuan-role-latest']) {
    const routes = providers.filter(preset => preset.models.some(row => row.id === id));
    assert.deepEqual(routes.map(route => route.id), ['tencent-tokenhub-cn']);
    const row = model('tencent-tokenhub-cn', id);
    assert.equal(row.status, 'removed');
    assert.equal(row.deprecationDate, '2026-12-30');
    assert.equal(row.access, 'account_enablement');
    assert.equal(row.replacementModelId, undefined);
    assert.deepEqual(row.regions, ['cn-mainland']);
    assert.equal(row.contextTokens, 32_768);
    assert.equal(row.maxOutputTokens, 4_096);
  }
});

test('Ark announces same-route migration guidance without removing saved models', () => {
  for (const [id, deadline, replacement] of [
    ['doubao-seed-2-0-pro-260215', '2027-01-22', 'doubao-seed-2-1-lite-260915'],
    ['doubao-seed-2-0-code-preview-260215', '2026-11-24', 'doubao-seed-evolving'],
    ['glm-5-1-260428', '2026-11-24', 'doubao-seed-evolving'],
    ['deepseek-v4-pro-260425', '2026-11-24', 'deepseek-v4-1-flash-261017'],
  ]) {
    const row = model('doubao', id);
    assert.equal(row.status, deadline === '2026-11-24' ? 'removed' : 'deprecated');
    assert.equal(row.deprecationDate, deadline);
    assert.equal(row.replacementModelId, replacement);
    assert.equal(model('doubao', replacement).status, 'active');
  }
});

test('Token Plan keeps the preview billing notice and both regional Qwen controls', () => {
  for (const [provider, region] of [['qwen-token-plan-cn', 'cn-beijing'], ['qwen-token-plan-global', 'ap-southeast-1']]) {
    const active = model(provider, 'qwen4-max');
    assert.deepEqual(active.regions, [region]);
    assert.equal(active.access, 'account_enablement');
    assert.equal(active.recommended, true);
    const legacy = model(provider, 'qwen4-max-preview');
    assert.deepEqual(legacy.regions, [region]);
    assert.equal(legacy.status, 'deprecated');
    assert.equal(legacy.replacementModelId, 'qwen4-max');
    assert.equal(legacy.deprecationDate, '2026-11-25');
    assert.match(legacy.name, /standard rate/);
    assert.equal(legacy.recommended, false);
    assert.equal(legacy.maxOutputTokens, 393_216);
    assert.deepEqual(legacy.capabilities.reasoning.effortLevels, ['low', 'medium', 'xhigh']);
    assert.equal(legacy.capabilities.reasoning.defaultEffort, 'xhigh');
  }
  for (const provider of ['alibaba-model-studio', 'qwen-cloud-intl']) {
    assert.equal(model(provider, 'qwen4-max-preview'), undefined);
  }
});

test('Alibaba Beijing lifecycles distinguish retired models from upcoming shutdowns', () => {
  const models = provider('alibaba-model-studio').models;
  const mimo = models.find(m => m.id === 'xiaomi/mimo-v2.5-pro');
  assert.equal(mimo.status, 'removed');
  assert.equal(mimo.replacementModelId, 'xiaomi/mimo-v2.6-pro-ultraspeed');
  for (const id of ['qwen3-max-2026-01-23', 'qwen3.6-max-preview', 'qwen3-max-preview', 'qwen3-coder-next', 'qwen3-coder-plus', 'qwen3-vl-flash']) {
    const model = models.find(model => model.id === id);
    assert.equal(model.status, 'removed');
    assert.equal(model.deprecationDate, '2026-10-10');
    assert.ok(model.replacementModelId);
  }
  const plus = models.find(model => model.id === 'qwen3.5-plus');
  assert.equal(plus.status, 'deprecated');
  assert.equal(plus.deprecationDate, '2027-01-19');
  assert.equal(plus.replacementModelId, 'qwen3.8-flash');
});

test('Google-managed Claude snapshots keep their native route IDs, access and limits', () => {
  const vertex = models('vertex-anthropic');
  for (const id of ['claude-opus-4-5@20251101', 'claude-haiku-4-5@20251001', 'claude-sonnet-4-5@20250929']) {
    const model = vertex.find(entry => entry.id === id);
    assert.equal(model.contextTokens, 200_000);
    assert.equal(model.maxOutputTokens, 64_000);
    assert.equal(model.access, 'account_enablement');
    assert.ok(!vertex.some(entry => entry.id === id.replace('@', '-')));
  }
  assert.equal(vertex.find(m => m.id === 'claude-sonnet-4-5@20250929').deprecationDate, '2026-11-30');
  const opus = models('anthropic').find(m => m.id === 'claude-opus-4-5');
  assert.deepEqual(opus.aliases, ['claude-opus-4-5-20251101']);
  assert.equal(opus.status, 'deprecated');
  assert.equal(opus.deprecationDate, '2027-01-22');
  assert.equal(opus.replacementModelId, 'claude-opus-5-5');
  assert.equal(vertex.find(m => m.id === 'claude-opus-4-5@20251101').deprecationDate, '2027-01-22');
  assert.equal(vertex.find(m => m.id === 'claude-haiku-4-5@20251001').deprecationDate, '2027-02-28');
  for (const id of ['claude-mythos-5', 'claude-mythos-5-1', 'claude-mythos-5-2']) {
    assert.equal(vertex.find(m => m.id === id).status, 'gated');
  }
  assert.deepEqual(vertex.filter(m => m.capabilities?.serviceTiers?.includes('fast')).map(m => m.id).sort(),
    ['claude-fable-5-2', 'claude-mythos-5-2', 'claude-opus-5-6']);
});

test('Gemini reroutes and retirement dates stay scoped to their actual endpoints', () => {
  for (const id of ['gemini-3.6-flash', 'gemini-3.7-flash']) {
    const row = model('vertex', id);
    assert.equal(row.status, 'deprecated');
    assert.equal(row.deprecationDate, '2027-01-28');
    assert.equal(row.replacementModelId, 'gemini-4-hydrogen');
    const routed = model('openrouter', 'google/' + id);
    assert.equal(routed.status, 'deprecated');
    assert.equal(routed.deprecationDate, '2027-01-28');
    assert.equal(routed.replacementModelId, undefined);
  }
  assert.equal(model('google', 'gemini-3.6-flash').status, 'active');
  for (const [id, replacement] of [['gemini-3.7-flash', 'gemini-3.8-flash'], ['gemini-3.5-flash', 'gemini-3.6-flash']]) {
    assert.equal(model('google', id).status, 'deprecated');
    assert.equal(model('google', id).replacementModelId, replacement);
  }
  for (const id of ['gemini-2.5-flash', 'gemini-2.5-pro']) {
    const routed = model('openrouter', 'google/' + id);
    assert.equal(routed.status, 'removed');
    assert.equal(routed.deprecationDate, '2026-12-01');
    assert.equal(routed.replacementModelId, undefined);
    assert.equal(model('google', id).status, 'deprecated');
    assert.ok(model('google', id).replacementModelId);
  }
});

test('OpenAI and OpenRouter retire snapshots and rolling models independently', () => {
  for (const id of ['gpt-4.1-nano', 'o4-mini', 'o3-mini']) {
    assert.equal(model('openai', id).status, 'removed');
    assert.equal(model('openai', id).deprecationDate, '2026-10-23');
  }
  assert.notEqual(model('openrouter', 'openai/gpt-4.1-nano').status, 'removed');
  for (const id of ['gpt-4o', 'gpt-4o-mini', 'gpt-4.1', 'gpt-4.1-mini']) {
    assert.equal(model('openai', id).status, 'deprecated');
    assert.equal(model('openai', id).deprecationDate, '2027-01-14');
  }
  for (const id of ['openai/gpt-5', 'openai/gpt-5-mini', 'openai/gpt-5-nano']) {
    const row = chat.models.find(model => model.id === id);
    const retires = id !== 'openai/gpt-5-mini';
    assert.equal(row?.status, retires ? 'deprecated' : 'active', id);
    assert.equal(row.deprecationDate, retires ? '2027-02-09' : undefined, id);
    assert.equal(row.replacementModelId, undefined, id);
  }
  const openai = provider('openai');
  for (const [id, snapshot] of [
    ['gpt-5', '2025-08-07'], ['gpt-5-mini', '2025-08-07'], ['gpt-5-nano', '2025-08-07'],
    ['gpt-5-pro', '2025-10-06'], ['o3', '2025-04-16'], ['o3-pro', '2025-06-10'],
  ]) {
    const row = openai.models.find(model => model.id === id);
    assert.equal(row?.status, 'removed', id);
    assert.equal(row.deprecationDate, '2026-12-11', id);
    assert.ok(row.aliases.includes(`${id}-${snapshot}`), id);
  }
  for (const id of ['openai/gpt-5-image', 'openai/gpt-5-pro', 'openai/o3', 'openai/o3-pro']) {
    const row = chat.models.find(model => model.id === id);
    assert.equal(row?.status, 'removed', id);
    assert.equal(row.deprecationDate, '2026-12-11', id);
    assert.equal(row.replacementModelId, undefined, id);
  }
});

test('native and OpenRouter Grok Build retirements retain independent evidence', () => {
  const row = model('xai', 'grok-build-0.1');
  assert.equal(row.status, 'removed');
  assert.equal(row.deprecationDate, '2026-11-19');
  assert.equal(row.replacementModelId, undefined);
  assert.equal(model('xai', 'grok-code-fast-1').replacementModelId, undefined);
  const gateway = model('openrouter', 'x-ai/grok-build-0.1');
  assert.equal(gateway.status, 'removed');
  assert.equal(gateway.documentationRef, 'https://openrouter.ai/api/v1/models/x-ai/grok-build-0.1/endpoints');
  assert.equal(gateway.replacementModelId, undefined);
});

test('aggregator availability follows current endpoint evidence and announced retirement dates', () => {
  const inkling = model('openrouter', 'thinkingmachines/inkling-small');
  assert.equal(inkling.status, 'removed');
  assert.equal(inkling.deprecationDate, '2026-12-24');
  assert(!inkling.replacementModelId);
  for (const [id, date, status] of [
    ['thinkingmachines/inkling-2-small:free', '2026-11-19', 'removed'],
    ['meta-llama/llama-3.2-1b-instruct', '2026-11-20', 'removed'],
    ['meta-llama/llama-3.2-3b-instruct', undefined, 'active'],
    ['mistralai/mistral-medium-3-5', undefined, 'active'],
    ['mistralai/codestral-2508', '2026-12-31', 'removed'],
    ['openai/gpt-4o-2024-05-13', '2027-01-13', 'deprecated'],
    ['microsoft/phi-4', '2026-12-31', 'removed'],
    ...['openai/gpt-5.4-nano','openai/gpt-5.3-codex','openai/gpt-5.1'].map(id => [id,'2027-04-01','deprecated']),
  ]) {
    const m = provider('openrouter').models.find(m => m.id === id);
    assert.equal(m.status, status);
    assert.equal(m.deprecationDate, date);
  }
});

test('Pareto keeps its rolling route when dated variants retire', () => {
  for (const id of ['unbiased/pareto-26.10-preview', 'unbiased/pareto-26.10', 'unbiased/pareto-26.9']) {
    const m = model('openrouter', id);
    assert.equal(m.status, 'removed');
    assert.equal(m.deprecationDate, '2026-11-25');
    assert.equal(m.replacementModelId, undefined);
  }
  assert.equal(model('openrouter', 'unbiased/pareto').replacementModelId, undefined);
  const pareto = model('openrouter', '~unbiased/pareto-latest');
  assert.equal(pareto.deprecationDate, undefined);
  assert.equal(pareto.status, 'deprecated');
  assert.equal(pareto.contextTokens, 262144);
  assert.equal(pareto.supportsTools, false);
});

test('the paid Nemotron Safety retirement preserves the saved route without substituting its free sibling', () => {
  const paid = chat.models.find(row => row.id === 'nvidia/nemotron-3.5-content-safety');
  const free = chat.models.find(row => row.id === 'nvidia/nemotron-3.5-content-safety:free');
  assert.equal(paid?.status, 'removed');
  assert.equal(paid?.deprecationDate, '2026-11-30');
  assert.equal(paid?.recommended, false);
  assert.equal(paid?.replacementModelId, undefined);
  assert.equal(free?.status, 'removed');
  assert.equal(free?.deprecationDate, undefined);
  assert.ok(Date.parse(free.lastVerifiedAt) >= Date.parse('2026-11-06'));
});

test('retired gateway IDs remain unique and never migrate free selections into billing', () => {
  for (const id of [
    'arcee-ai/trinity-large-thinking', 'ibm-granite/granite-4.0-h-micro', 'nvidia/nemotron-3-super-120b-a12b:free',
    'openai/gpt-3.5-turbo', 'openai/gpt-3.5-turbo-instruct', 'openai/gpt-3.5-turbo-0613', 'openai/gpt-3.5-turbo-16k',
    'openai/gpt-4', 'mistralai/devstral-2512', 'mistralai/mistral-large', 'mistralai/mistral-large-2407',
    'mistralai/mistral-saba', 'mistralai/mixtral-8x22b-instruct', 'minimax/minimax-01', 'minimax/minimax-m2',
    'minimax/minimax-m2.1', 'minimax/minimax-m2-her', 'anthracite-org/magnum-v4-72b', 'mancer/weaver',
    'undi95/remm-slerp-l2-13b', 'apodex/apodex-1.1-mini:free', 'inclusionai/ling-3.0-flash-fin',
    'inclusionai/ling-3.0-flash-sante', 'google/gemini-2.5-pro-preview-05-06',
    'inclusionai/ling-3.0-flash', 'nousresearch/hermes-4-405b', 'nvidia/nemotron-3-nano-30b-a3b',
  ]) {
    const matches = chat.models.filter(row => row.id === id);
    assert.equal(matches.length, 1, id);
    const [row] = matches;
    assert.deepEqual([row.status, row.recommended, row.replacementModelId], ['removed', false, undefined], id);
  }
  for (const id of ['anthracite-org/magnum-v4-72b', 'mancer/weaver', 'undi95/remm-slerp-l2-13b']) {
    assert.ok(Date.parse(model('openrouter', id).lastVerifiedAt) >= Date.parse('2026-12-05'), id);
  }
  for (const id of ['stepfun/step-3.5-flash', 'qwen/qwen3-vl-30b-a3b-thinking', 'tencent/hunyuan-a13b-instruct']) {
    const row = model('openrouter', id);
    assert.equal(row.status, 'removed', id);
    assert.equal(row.deprecationDate, '2026-11-15', id);
    assert.equal(row.replacementModelId, undefined, id);
  }
  const free = model('openrouter', 'minimax/minimax-m3.1-flash:free');
  assert.equal(free.status, 'removed');
  assert.equal(free.replacementModelId, undefined);
  assert.equal(model('openrouter', 'minimax/minimax-m3.1-flash').status, 'active');
  const flint = model('openrouter', 'recursive/flint-v1.0:free');
  assert.equal(flint.status, 'removed');
  assert.equal(flint.capabilities.reasoning.mode, 'always');
  const original = model('openrouter', 'upstage/solar-mini4');
  assert.equal(original.status, 'removed');
  assert.equal(original.recommended, false);
  const mythomax = model('openrouter', 'gryphe/mythomax-l2-13b');
  assert.notEqual(mythomax.status, 'removed');
  assert.equal(mythomax.contextTokens, 4096);
  assert.equal(mythomax.maxOutputTokens, 3686);
  assert(mythomax.supportedParameters.includes('structured_outputs'));
  assert(!mythomax.supportedParameters.includes('response_format'));
});

test('OpenRouter preserves retired Nova and Ling variants independently', () => {
  const find = id => chat.models.find(row => row.id === id);
  const nova = find('amazon/nova-premier-v1');
  assert.equal(nova?.status, 'removed');
  assert.equal(nova?.deprecationDate, '2026-12-08');
  assert.equal(nova?.recommended, false);
  assert.equal(nova?.replacementModelId, undefined);
  assert.notEqual(find('amazon/nova-pro-v1')?.status, 'removed');

  const ling = find('inclusionai/ling-3.0-flash-vl');
  assert.equal(ling?.status, 'removed');
  assert.equal(ling?.recommended, false);
  assert.equal(ling?.deprecationDate, '2026-12-15');
  assert.equal(ling?.replacementModelId, undefined);
  assert.equal(find('inclusionai/ling-3.0-flash-vl:free')?.status, 'removed');
});

test('SiliconFlow January 8 DeepSeek retirement notice is advisory and mainland-only', () => {
  const mainland = models('siliconflow');
  const ids = ['DeepSeek-R1', 'DeepSeek-V3', 'DeepSeek-V3.1-Terminus'];
  const expected = ids.flatMap(name => [
    `deepseek-ai/${name}`, `Pro/deepseek-ai/${name}`,
  ]);
  assert.deepEqual(
    mainland.filter(row => row.deprecationDate === '2027-01-08').map(row => row.id).sort(),
    [...expected, 'Pro/moonshotai/Kimi-K2.6', 'Pro/deepseek-ai/DeepSeek-V3.2', 'Pro/Qwen/Qwen2.5-7B-Instruct'].toSorted(),
  );
  for (const id of expected) {
    const row = model('siliconflow', id);
    assert.equal(row.status, 'deprecated', id);
    assert.equal(row.recommended, false, id);
    assert.equal(row.replacementModelId, undefined, id);
    assert.equal(row.documentationRef, 'https://docs.siliconflow.cn/docs/release-notes/overview');
  }
  for (const name of ids) {
    const row = model('siliconflow-international', `deepseek-ai/${name}`);
    assert.equal(row.status, 'active');
    assert.equal(row.deprecationDate, undefined);
  }
  const current = model('siliconflow', 'deepseek-ai/DeepSeek-V4.1-Flash');
  assert.equal(current.status, 'active');
  assert.equal(current.recommended, true);
  assert.equal(current.deprecationDate, undefined);
});

test('new OpenRouter TEE contracts remain explicit paid selections separate from base models', () => {
  for (const [id, context, output, vision, parallel] of [
    ['meta/muse-glimmer-1.5', 1048576, 65536, true, false],
    ['tencent/hy4.1-flash', 1048576, 65536, true, false],
    ['deepseek/deepseek-v3.2', 163840, 65536, false, true],
    ['mistralai/mistral-nemo', 131072, 65536, false, true],
    ['openai/gpt-oss-120b', 131072, 65536, false, false],
    ['qwen/qwen3-30b-a3b-instruct-2507', 262144, 65536, false, true],
    ['qwen/qwen3-coder-next', 262144, 65536, false, true],
    ['qwen/qwen3-vl-30b-a3b-instruct', 262144, 16384, true, true],
  ]) {
    const row = model('openrouter', id + ':tee');
    assert.equal(row.status, 'active', id);
    assert.equal(row.recommended, false, id);
    assert.equal(row.contextTokens, context, id);
    assert.equal(row.maxOutputTokens, output, id);
    assert.equal(row.capabilities.vision, vision, id);
    assert.equal(row.supportsTools, true, id);
    assert.equal(row.supportsStructuredOutput, true, id);
    assert.equal(row.supportedParameters.includes('parallel_tool_calls'), parallel, id);
    assert.equal(row.replacementModelId, undefined, id);
  }
  assert.deepEqual(model('openrouter', 'tencent/hy4.1-flash:tee').capabilities.reasoning.effortLevels, ['none', 'high']);
  assert.equal(model('openrouter', 'deepseek/deepseek-v3.2:tee').capabilities.reasoning.defaultEnabled, false);
  assert.equal(model('openrouter', 'openai/gpt-oss-120b:tee').capabilities.reasoning.mode, 'always');
  assert.equal(model('openrouter', 'openai/gpt-6.2-cyber'), undefined);
});

test('SiliconFlow Jan 8 Pro notice is domestic-only and does not rewrite paid selections', () => {
  for(const id of ['Pro/moonshotai/Kimi-K2.6','Pro/deepseek-ai/DeepSeek-V3.2','Pro/Qwen/Qwen2.5-7B-Instruct']) {
    const row=model('siliconflow',id);
    assert.deepEqual([row.status,row.deprecationDate,row.recommended,row.replacementModelId],['deprecated','2027-01-08',false,undefined]);
  }
  assert.equal(model('siliconflow','Pro/moonshotai/Kimi-K2.5').status,'removed');
});

test('Alibaba March 1 notice is scoped to direct pay-as-you-go model IDs and preserves old selections', () => {
  const direct = 'alibaba-model-studio';
  for (const id of ['kimi-k2.5', 'MiniMax-M2.5', 'qwen3.5-flash', 'qwen3-coder-flash', 'qwen3-vl-plus']) {
    const row = model(direct, id);
    assert.deepEqual([row.status, row.deprecationDate, row.recommended], ['deprecated', '2027-03-01', false], id);
    assert.equal(row.replacementModelId, undefined);
  }
  const mini = model(direct, 'MiniMax/MiniMax-M2.7');
  assert.deepEqual([mini.status, mini.deprecationDate, mini.recommended], ['deprecated', '2027-01-01', false]);
  for (const id of ['qwen-token-plan-cn', 'qwen-token-plan-global']) {
    for (const mid of ['kimi-k2.5', 'MiniMax-M2.5', 'glm-5']) {
      assert.equal(model(id, mid).status, 'gated');
      assert.equal(model(id, mid).deprecationDate, undefined);
    }
  }
  assert.equal(model(direct, 'qwen4-max').recommended, true);
  assert.equal(model(direct, 'kimi/kimi-k2.5').status, 'removed');
  assert.equal(model(direct, 'kimi/kimi-k2.6').deprecationDate, '2027-01-01');
});
