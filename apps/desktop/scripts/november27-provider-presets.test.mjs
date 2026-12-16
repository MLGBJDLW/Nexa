import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const readCatalog = file => JSON.parse(readFileSync(new URL(`../../../shared/${file}`, import.meta.url), 'utf8'));
const chat = readCatalog('provider-presets.json').find(preset => preset.id === 'openrouter');
const decision = readCatalog('system-one-provider-presets.json').find(preset => preset.id === 'openrouter');
const image = readCatalog('image-provider-presets.json').find(preset => preset.id === 'openrouter-images');
const speech = readCatalog('tts-provider-presets.json').find(preset => preset.id === 'openrouter');

test('the exact new chat and decision IDs stay opt-in on their advertised OpenRouter operations', () => {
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

test('OpenRouter GLM 4.6V keeps tools without advertising unsupported JSON output', () => {
  const model = chat.models.find(row => row.id === 'z-ai/glm-4.6v');
  assert.equal(model?.supportsTools, true);
  assert.equal(model?.supportsStructuredOutput, false);
  assert(model?.supportedParameters.includes('tools'));
  assert(!model?.supportedParameters.includes('structured_outputs'));
  assert(!model?.supportedParameters.includes('response_format'));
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

test('the paid Nemotron Safety retirement preserves the saved route without substituting its free sibling', () => {
  const paid = chat.models.find(row => row.id === 'nvidia/nemotron-3.5-content-safety');
  const free = chat.models.find(row => row.id === 'nvidia/nemotron-3.5-content-safety:free');
  assert.equal(paid?.status, 'removed');
  assert.equal(paid?.deprecationDate, '2026-11-30');
  assert.equal(paid?.recommended, false);
  assert.equal(paid?.replacementModelId, undefined);
  assert.equal(free?.status, 'removed');
  assert.equal(free?.deprecationDate, undefined);
  assert.equal(free?.lastVerifiedAt, '2026-11-06');
});

test('December 5 retirements retain exact OpenRouter IDs without selecting replacements', () => {
  for (const id of ['anthracite-org/magnum-v4-72b', 'mancer/weaver', 'undi95/remm-slerp-l2-13b']) {
    const row = chat.models.find(model => model.id === id);
    assert.equal(row?.status, 'removed', id);
    assert.equal(row?.lastVerifiedAt, '2026-12-05', id);
    assert.equal(row?.recommended, false, id);
    assert.equal(row?.replacementModelId, undefined, id);
  }
  const mythomax = chat.models.find(model => model.id === 'gryphe/mythomax-l2-13b');
  assert.notEqual(mythomax?.status, 'removed');
  assert.equal(mythomax?.contextTokens, 4096);
  assert.equal(mythomax?.maxOutputTokens, 3686);
  assert(mythomax?.supportedParameters.includes('structured_outputs'));
  assert(!mythomax?.supportedParameters.includes('response_format'));
});

test('the eight additional OpenRouter retirements do not redirect saved IDs or tombstone adjacent routes', () => {
  const ids = [
    'mistralai/devstral-2512',
    'mistralai/mistral-large',
    'mistralai/mistral-large-2407',
    'mistralai/mistral-saba',
    'mistralai/mixtral-8x22b-instruct',
    'openai/gpt-3.5-turbo-0613',
    'openai/gpt-3.5-turbo-16k',
    'openai/gpt-4',
  ];
  for (const id of ids) {
    const matches = chat.models.filter(model => model.id === id);
    assert.equal(matches.length, 1, id);
    assert.equal(matches[0].status, 'removed', id);
    assert.equal(matches[0].recommended, false, id);
    assert.equal(matches[0].replacementModelId, undefined, id);
  }
  for (const id of ['openai/gpt-5', 'openai/gpt-5-mini', 'openai/gpt-5-nano']) {
    const row = chat.models.find(model => model.id === id);
    const retires = id !== 'openai/gpt-5-mini';
    assert.equal(row?.status, retires ? 'deprecated' : 'active', id);
    assert.equal(row.deprecationDate, retires ? '2027-02-09' : undefined, id);
    assert.equal(row.replacementModelId, undefined, id);
  }
  const openai = readCatalog('provider-presets.json').find(preset => preset.id === 'openai');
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
  const original = chat.models.find(model => model.id === 'upstage/solar-mini4');
  assert.equal(original?.status, 'removed');
  assert.equal(original?.recommended, false);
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

test('December 8 OpenRouter retirements preserve saved chat and vector identities', () => {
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

  const embedding = readCatalog('embedding-provider-presets.json').find(preset => preset.id === 'openrouter');
  const old = embedding.models.find(row => row.id === 'nvidia/nemotron-3-embed-1b:free');
  assert.equal(old?.status, 'removed');
  assert.equal(old?.deprecationDate, '2026-12-08');
  assert.equal(old?.dimensions, 2048);
  assert.equal(old?.supportsDimensionOverride, false);
  assert.equal(old?.recommended, false);
  assert.equal(old?.replacementModelId, undefined);
  const other = embedding.models.find(row => row.id === 'nvidia/nemotron-3.5-embed-1b:free');
  assert.equal(other?.status, 'active');
  assert(!other?.aliases?.includes(old.id));
});
