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
