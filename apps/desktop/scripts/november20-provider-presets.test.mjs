import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
const presets = JSON.parse(readFileSync(new URL('../../../shared/provider-presets.json', import.meta.url), 'utf8'));
const models = id => presets.find(p => p.id === id).models;
test('OpenRouter withdrawal clears only the exact GLM route announcement', () => {
  const glm = models('openrouter').find(m => m.id === 'z-ai/glm-5.1');
  assert.equal(glm.status, 'active');
  assert.equal(glm.deprecationDate, undefined);
  assert.equal(models('doubao').find(m => m.id === 'glm-5-1-260428').deprecationDate, '2026-11-24');
  assert.equal(models('vertex').find(m => m.id === 'gemini-3.6-flash').status, 'deprecated');
});
test('Pixtral aggregator route does not invent tools or structured output', () => {
  const m = models('openrouter').find(m => m.id === 'mistralai/pixtral-large-2502');
  assert.deepEqual(m.inputModalities, ['text', 'image']);
  assert.equal(m.supportsTools, false);
  assert.equal(m.supportsStructuredOutput, false);
  assert.equal(m.capabilities.reasoning, null);
  assert.equal(m.recommended, false);
  assert.equal(m.maxOutputTokens, 102400);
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

test('OpenRouter withdrew the GLM 4.7 expiration without changing direct routes', () => {
  const glm = models('openrouter').find(m => m.id === 'z-ai/glm-4.7');
  assert.equal(glm.status, 'active');
  assert.equal(glm.deprecationDate, undefined);
  for (const endpoint of ['zhipu', 'zhipu-intl']) {
    assert.equal(models(endpoint).find(m => m.id === 'glm-4.7').deprecationDate, undefined);
  }
  const decisions = JSON.parse(readFileSync(new URL('../../../shared/system-one-provider-presets.json', import.meta.url), 'utf8'));
  const m = decisions.find(p => p.id === 'openrouter').models.find(m => m.id === 'liquid/d1-ultra');
  assert.equal(m.status, 'active'); assert.equal(m.deprecationDate, undefined);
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
  assert.equal(vertex.find(m => m.id === 'claude-opus-4-5@20251101').deprecationDate, undefined);
  for (const id of ['claude-mythos-5', 'claude-mythos-5-1', 'claude-mythos-5-2']) {
    assert.equal(vertex.find(m => m.id === id).status, 'gated');
  }
  assert.deepEqual(vertex.filter(m => m.capabilities?.serviceTiers?.includes('fast')).map(m => m.id).sort(),
    ['claude-fable-5-2', 'claude-mythos-5-2']);
});
