import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

function harness(invoke) {
  let now = 1_000_000;
  const source = readFileSync(new URL('../src/lib/subscriptionModelCatalog.ts', import.meta.url), 'utf8');
  const code = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 } }).outputText;
  const module = { exports: {} };
  vm.runInNewContext(code, { module, exports: module.exports, require: () => ({ invoke }), setTimeout, clearTimeout, Date: { now: () => now } });
  return { ...module.exports, advance: milliseconds => { now += milliseconds; } };
}
const models = [{ id: 'native', name: 'Native', reasoningEfforts: ['low', 'max'] }];

test('concurrent consumers, reopen and reasoning edits share one catalog request', async () => {
  let calls = 0, resolve;
  const cache = harness(() => { calls++; return new Promise(done => { resolve = done; }); });
  const first = cache.loadSubscriptionModels('github_copilot');
  const second = cache.loadSubscriptionModels('github_copilot');
  assert.equal(first, second);
  assert.equal(cache.getSubscriptionCatalogs().github_copilot.loading, true);
  resolve(models); await first;
  await cache.loadSubscriptionModels('github_copilot');
  assert.equal(calls, 1);
  cache.advance(5 * 60_000 + 1);
  const refresh = cache.loadSubscriptionModels('github_copilot');
  assert.equal(cache.getSubscriptionCatalogs().github_copilot.models, models);
  resolve([]); await refresh;
  assert.equal(cache.getSubscriptionCatalogs().github_copilot.models.length, 0);
  assert.equal(calls, 2);
});

test('failed refresh preserves usable data and throttles automatic retries', async () => {
  let calls = 0;
  const cache = harness(async () => { if (calls++) throw new Error('offline'); return models; });
  await cache.loadSubscriptionModels('openai_codex');
  await assert.rejects(cache.loadSubscriptionModels('openai_codex', true), /offline/);
  assert.equal(cache.getSubscriptionCatalogs().openai_codex.models, models);
  await assert.rejects(cache.loadSubscriptionModels('openai_codex'), /offline/);
  assert.equal(calls, 2);
});

test('the first identity check retires unowned cached and pending model reads', async () => {
  const queued = [];
  const cache = harness(() => new Promise(resolve => queued.push(resolve)));
  const unowned = cache.loadSubscriptionModels('openai_codex');
  queued.shift()(models);
  await unowned;
  cache.reconcileSubscriptionAccount('openai_codex', 'signed-in');
  assert.equal(cache.getSubscriptionCatalogs().openai_codex, undefined);
  assert.equal(queued.length, 0, 'identifying the account does not start discovery');
  const fresh = cache.loadSubscriptionModels('openai_codex');
  queued.shift()([]);
  await fresh;
  cache.reconcileSubscriptionAccount('openai_codex', 'signed-in');
  assert.equal((await cache.loadSubscriptionModels('openai_codex')).length, 0);

  const pending = cache.loadSubscriptionModels('github_copilot');
  cache.reconcileSubscriptionAccount('github_copilot', 'signed-in', []);
  queued.shift()(models);
  await assert.rejects(pending, /account changed/);
  assert.equal(cache.getSubscriptionCatalogs().github_copilot.models.length, 0);
});

test('account change rejects late results and never restores the old account catalog', async () => {
  const resolvers = [];
  const cache = harness(() => new Promise(resolve => resolvers.push(resolve)));
  cache.reconcileSubscriptionAccount('github_copilot', 'old');
  const old = cache.loadSubscriptionModels('github_copilot');
  const rejected = assert.rejects(old, /account changed/);
  cache.reconcileSubscriptionAccount('github_copilot', 'new');
  const current = cache.loadSubscriptionModels('github_copilot');
  resolvers[1]([]); await current;
  resolvers[0](models); await rejected;
  assert.equal(cache.getSubscriptionCatalogs().github_copilot.models.length, 0);
  cache.reconcileSubscriptionAccount('github_copilot', 'new', models);
  assert.equal(await cache.loadSubscriptionModels('github_copilot'), models);
  assert.equal(resolvers.length, 2, 'the authenticated account snapshot already listed the models');
  cache.reconcileSubscriptionAccount('github_copilot', 'new');
  assert.equal(await cache.loadSubscriptionModels('github_copilot'), models, 'a discovery failure is not a revocation');
  const late = cache.loadSubscriptionModels('github_copilot', true);
  const stale = assert.rejects(late, /account changed/);
  cache.reconcileSubscriptionAccount('github_copilot', 'new', []);
  resolvers[2](models);
  await stale;
  assert.equal((await cache.loadSubscriptionModels('github_copilot')).length, 0);
  cache.reconcileSubscriptionAccount('github_copilot', null);
  assert.equal(cache.getSubscriptionCatalogs().github_copilot, undefined);
});

test('ACP profiles keep independent catalogs and invalidate only the edited launch', async () => {
  const requests = [];
  const cache = harness(async (_command, args) => { requests.push(args); return [{ id: args.agentConfigId, name: args.agentConfigId, reasoningEfforts: [] }]; });
  await cache.loadSubscriptionModels('hermes', false, 'project-a');
  await cache.loadSubscriptionModels('hermes', false, 'project-b');
  const a = cache.runtimeCatalogKey('hermes', 'project-a');
  const b = cache.runtimeCatalogKey('hermes', 'project-b');
  assert.equal(cache.getSubscriptionCatalogs()[a].models[0].id, 'project-a');
  assert.equal(cache.getSubscriptionCatalogs()[b].models[0].id, 'project-b');
  cache.invalidateSubscriptionModels(a);
  await cache.loadSubscriptionModels('hermes', false, 'project-b');
  assert.equal(requests.length, 2);
  assert.equal(cache.getSubscriptionCatalogs()[b].models[0].id, 'project-b');
  await cache.loadSubscriptionModels('hermes', false, 'project-a');
  await cache.loadSubscriptionModels('opencode', false, 'project-c');
  const c = cache.runtimeCatalogKey('opencode', 'project-c');
  cache.invalidateExternalAgentCatalogs({ agentConfigId: 'project-a' });
  assert.equal(cache.getSubscriptionCatalogs()[a], undefined);
  assert.equal(cache.getSubscriptionCatalogs()[b].models[0].id, 'project-b');
  cache.invalidateExternalAgentCatalogs({ provider: 'hermes' });
  assert.equal(cache.getSubscriptionCatalogs()[b], undefined);
  assert.equal(cache.getSubscriptionCatalogs()[c].models[0].id, 'project-c');
});

test('late ACP catalogs and failures preserve the active model controls and retry only the failed probe', async () => {
  const requests = new Map();
  const cache = harness((_command, { model }) => new Promise((resolve, reject) => requests.set(model, { resolve, reject })));
  const load = (model, force = false) => cache.loadSubscriptionModels('github_copilot_acp', force, 'work', model);
  const snapshot = () => cache.getSubscriptionCatalogs()[cache.runtimeCatalogKey('github_copilot_acp', 'work')];
  const list = () => [{ id: 'first', name: 'First', reasoningEfforts: [] }, { id: 'second', name: 'Second', reasoningEfforts: [] }];
  const initial = load(undefined);
  const stale = load('first');
  const selected = load('second');
  assert.equal(load('second'), selected);
  const observed = list();
  observed[1].reasoningEfforts = ['low', 'max'];
  requests.get('second').resolve(observed);
  await selected;
  requests.get(undefined).resolve(list());
  await initial;
  requests.get('first').reject(new Error('model unavailable'));
  await assert.rejects(stale, /model unavailable/);
  assert.deepEqual(snapshot().models[1].reasoningEfforts, ['low', 'max']);
  assert.equal(snapshot().error, null);
  await assert.rejects(load('first'), /model unavailable/);
  assert.match(snapshot().error, /model unavailable/);
  await load('second');
  assert.equal(snapshot().error, null);
  const retry = load('first', true);
  requests.get('first').resolve(list());
  await retry;
  assert.deepEqual((await load('second'))[1].reasoningEfforts, ['low', 'max']);
});
