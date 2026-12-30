import assert from 'node:assert/strict';
import test from 'node:test';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const { build } = createRequire(import.meta.resolve('vite'))('esbuild');
const { outputFiles } = await build({
  stdin: {
    contents: "export * from './providerCapabilityLinks'; export * from './providerCredentials';",
    resolveDir: fileURLToPath(new URL('../src/lib/', import.meta.url)),
  },
  bundle: true, platform: 'node', format: 'esm', write: false,
});
const { providerCapabilityLinks, featureCredential } = await import(
  'data:text/javascript;base64,' + Buffer.from(outputFiles[0].text).toString('base64')
);
const root = 'https://openrouter.ai/api/v1';
const account = { provider: 'openrouter', id: 'router', apiKey: 'test-only-key', model: 'fixture-chat' };
const candidates = source => providerCapabilityLinks(source, {}, { provider: 'tfidf' }, k => k)
  .filter(row => /^(?:image|tts|stt|embedding|video)\//.test(row.id));

test('OpenRouter media routes retain one saved account and never copy its key', () => {
  for (const baseUrl of [undefined, root, root + '/']) {
    const source = { ...account, baseUrl };
    const routes = candidates(source);
    assert.equal(routes.length, 5);
    for (const [feature, key] of Object.entries({
      image: 'imageGeneration', stt: 'speechToText', tts: 'textToSpeech', embedding: 'embedding',
    })) {
      const route = routes.find(row => row.group === feature);
      const patch = route.patch[key];
      assert.equal(patch.connectionId, source.id);
      assert.equal(patch.apiKey, '');
      assert.ok(patch.model || patch.apiModel);
      const endpoint = patch.apiBaseUrl ?? patch.baseUrl;
      assert.equal(endpoint, root);
      const resolved = featureCredential([{ ...source, id:'another', isDefault:true }, source],
        feature, [{ id:route.id.split('/')[1], baseUrl:root }], 'openrouter', endpoint, patch.connectionId);
      assert.equal(resolved?.id, source.id);
    }
    // Video has a separate host-owned account selector and save action.
    const video = routes.find(row => row.id === 'video/openrouter-video');
    assert.equal(video.linked, true);
    assert.equal(video.patch, undefined);
    assert.equal(JSON.stringify(routes).includes(account.apiKey), false);
  }
});

test('OpenRouter media routes decline unreviewed endpoints', () => {
  for (const baseUrl of ['https://openrouter.ai.example/api/v1', root + '?proxy=1',
    'https://openrouter.ai/private', 'http://openrouter.ai/api/v1', 'https://openrouter.ai:444/api/v1']) {
    assert.deepEqual(candidates({ ...account, baseUrl }), []);
  }
});
