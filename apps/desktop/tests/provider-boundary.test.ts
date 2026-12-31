import { bailianSearchProvider, deepSeekSearchProvider, searchAccountOptions, searchActivation } from '../src/lib/webSearchConnections';
import { credentialFeatureEndpoint, findSharedProviderCredential, providerCredentialScope } from '../src/lib/providerCredentials';
import { changeSystemOneProvider, DEFAULT_SYSTEM_ONE_CONFIG, systemOneBaseUrl, systemOneConfigured } from '../src/lib/systemOneProviders';

function assert(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

function assertEqual<T>(actual: T, expected: T, message: string): void {
  assert(Object.is(actual, expected), `${message}: expected ${String(expected)}, got ${String(actual)}`);
}

const alibabaChat = 'https://dashscope.aliyuncs.com/compatible-mode/v1';
const alibabaRealtimeSpeech = 'https://dashscope.aliyuncs.com/api-ws/v1';
assertEqual(
  providerCredentialScope('alibaba_model_studio', alibabaChat),
  'alibaba-model-studio:beijing',
  'canonical Alibaba chat endpoint should share its regional credential',
);
assertEqual(
  providerCredentialScope('alibaba_model_studio', alibabaRealtimeSpeech),
  'alibaba-model-studio:beijing',
  'canonical Alibaba realtime speech should share the Beijing credential',
);

for (const endpoint of [
  'https://dashscope.aliyuncs.com/evil',
  `${alibabaChat}?workspace=other`,
  `${alibabaChat}#edited`,
  'http://dashscope.aliyuncs.com/compatible-mode/v1',
  'https://dashscope.aliyuncs.com:8443/compatible-mode/v1',
]) {
  assert(
    providerCredentialScope('alibaba_model_studio', endpoint).startsWith('endpoint:'),
    `edited endpoint must keep an isolated credential scope: ${endpoint}`,
  );
}

assertEqual(
  providerCredentialScope('open_ai', 'https://api.meta.ai/v1'),
  'meta-model-api',
  'the exact Meta Model API endpoint should keep its own credential scope',
);
for (const endpoint of [
  'https://api.meta.ai/v2',
  'https://api.meta.ai.evil.example/v1',
  'http://api.meta.ai/v1',
]) {
  assert(
    providerCredentialScope('open_ai', endpoint).startsWith('endpoint:'),
    `edited Meta endpoints must keep isolated credentials: ${endpoint}`,
  );
}

assertEqual(
  providerCredentialScope('zhipu', 'https://open.bigmodel.cn/api/paas/v4'),
  'zhipu:china',
  'China Zhipu Model API should keep its regional credential scope',
);
assertEqual(
  providerCredentialScope('zhipu', 'https://api.z.ai/api/paas/v4'),
  'zhipu:international',
  'international Z.ai Model API should keep a separate credential scope',
);
assertEqual(
  providerCredentialScope('zhipu'),
  'zhipu:china',
  'the legacy/default Zhipu provider identity should continue to resolve to China',
);
for (const endpoint of [
  'https://open.bigmodel.cn/api/coding/paas/v4',
  'https://api.z.ai/api/coding/paas/v4',
  'https://api.z.ai/api/paas/v4?workspace=other',
  'http://api.z.ai/api/paas/v4',
]) {
  assert(
    providerCredentialScope('zhipu', endpoint).startsWith('endpoint:'),
    `Coding Plan and edited Z.ai routes must keep isolated credentials: ${endpoint}`,
  );
}

for (const [provider, chat, speech] of [
  ['google', 'https://generativelanguage.googleapis.com/v1beta', 'wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent'],
  ['mistral', 'https://api.mistral.ai/v1', 'https://api.mistral.ai/v1/audio/transcriptions/realtime'],
]) {
  assertEqual(providerCredentialScope(provider, chat), providerCredentialScope(provider, speech), `${provider} realtime speech reuses its official chat key`);
}

const minimaxUs = { provider: 'open_ai', baseUrl: 'https://api-us.minimax.io/v1', apiKey: 'fixture', name: 'US' };
assertEqual(providerCredentialScope(minimaxUs.provider, minimaxUs.baseUrl), 'minimax:us', 'MiniMax US is independently scoped');
assertEqual(findSharedProviderCredential([minimaxUs], 'open_ai', 'https://api.minimax.io/v1'), null, 'US chat never supplies a global chat key');
assertEqual(credentialFeatureEndpoint(minimaxUs, 'video', { id: 'minimax-global', baseUrl: 'https://api.minimax.io' }), null, 'US chat never supplies the global video key');
const grok = { provider: 'open_ai', baseUrl: 'https://api.grok.com/v1', apiKey: 'fixture', name: 'Grok' };
assertEqual(providerCredentialScope(grok.provider, grok.baseUrl), 'xai:grok', 'Grok has its own credential binding');
assertEqual(findSharedProviderCredential([grok], 'open_ai', 'https://api.x.ai/v1'), null, 'Grok credentials stay on their selected host');
assertEqual(findSharedProviderCredential([{ ...grok, baseUrl: 'https://api.x.ai/v1' }], grok.provider, grok.baseUrl), null,
  'the new host never inherits a saved xAI credential');

const jina = changeSystemOneProvider({ ...DEFAULT_SYSTEM_ONE_CONFIG, apiKey: 'other' }, 'jina');
assertEqual(jina.apiKey, '', 'Jina decisions require a matching account');
assertEqual(systemOneBaseUrl(jina), 'https://api.jina.ai/v1', 'Jina decisions use the native base URL');
assertEqual(jina.model, 'jina-decision-v1', 'explicitly choosing Jina selects the decision model');
assert(systemOneConfigured(jina, true), 'Jina accepts its decision model');
assert(!systemOneConfigured({ ...jina, model: 'jina-embeddings-v5.1-omni-small' }, true), 'Jina embeddings cannot answer decisions');
assert(!systemOneConfigured({ ...jina, provider: 'openrouter', baseUrl: null, model: 'nace-ai/drex-max' }, true), 'retired routes remain unavailable with valid credentials');

const baseten = changeSystemOneProvider(jina, 'baseten');
assertEqual(baseten.model, '', 'Baseten requires an explicit decision model choice');
assert(systemOneConfigured({ ...baseten, model: 'decision-models/baseten-bison-latest' }, true), 'accept the direct Baseten model');
assert(!systemOneConfigured({ ...baseten, model: 'baseten/bison-1' }, true), 'OpenRouter IDs cannot be used on Baseten');
const cnTokenHub = { provider: 'open_ai', baseUrl: 'https://tokenhub.tencentmaas.com/v1' };
const cnEmbedding = { id: 'tencent-tokenhub-cn', baseUrl: cnTokenHub.baseUrl };
assertEqual(credentialFeatureEndpoint(cnTokenHub, 'embedding', cnEmbedding), cnEmbedding.baseUrl, 'TokenHub embeddings reuse the matching account');
for (const baseUrl of ['https://tokenhub-intl.tencentcloudmaas.com/v1', 'https://tokenhub-intl.tencentmaas.com/v1', 'https://tokenhub.tencentmaas.com/plan/v3']) {
  assertEqual(credentialFeatureEndpoint({ ...cnTokenHub, baseUrl }, 'embedding', cnEmbedding), null, 'TokenHub plans and accounts stay separate');
}

const sgWorkspace = 'https://ws-a.ap-southeast-1.maas.aliyuncs.com';
const saved = { provider: 'alibaba_model_studio', baseUrl: sgWorkspace + '/compatible-mode/v1', apiKey: 'fixture', name: 'workspace' };
const tts = credentialFeatureEndpoint(saved, 'tts', { id: 'qwen-audio-generation' });
assertEqual(tts, sgWorkspace + '/api/v1/services/audio/tts/SpeechSynthesizer', 'audio generation keeps the selected workspace');
assertEqual(findSharedProviderCredential([saved], 'qwen', tts), saved, 'the selected tenant owns both paths');
assertEqual(findSharedProviderCredential([saved], 'qwen', tts?.replace('ws-a.', 'ws-b.')), null, 'workspaces do not share keys');
assertEqual(credentialFeatureEndpoint(saved, 'systemOne', { id: 'alibaba-model-studio-cn' }), null, 'the selected region must match');
for (const [suffix, region] of [['us', 'us-east-1'], ['de', 'eu-central-1'], ['jp', 'ap-northeast-1'], ['hk', 'cn-hongkong']]) {
  const baseUrl = `https://ws-a.${region}.maas.aliyuncs.com/compatible-mode/v1`;
  const config = changeSystemOneProvider(DEFAULT_SYSTEM_ONE_CONFIG, `alibaba-model-studio-${suffix}`, [saved, { ...saved, baseUrl }]);
  assertEqual(systemOneBaseUrl(config), baseUrl, `${region} uses the matching workspace`);
  assertEqual(systemOneBaseUrl({ ...config, baseUrl: saved.baseUrl }), null, `${region} rejects a different region`);
}
assertEqual(credentialFeatureEndpoint({provider:'qwen', baseUrl:'https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1'}, 'tts', {id:'qwen-audio-generation'}), null, 'Token Plan does not provide a PAYG workspace key');
assertEqual(credentialFeatureEndpoint({provider:'custom',baseUrl:'https://proxy.example/v1'}, 'embedding', {id:'openai',baseUrl:'https://api.openai.com/v1'}), null, 'a proxy key stays with the proxy');
assertEqual(credentialFeatureEndpoint({provider:'deep_seek',baseUrl:'https://api.deepseek.com'}, 'webSearch', {id:'deepseek',baseUrl:'https://api.deepseek.com/v1/tools/search'}), 'https://api.deepseek.com/v1/tools/search', 'DeepSeek Search accepts its native key');

const savedSearch = { provider: saved.provider, baseUrl: saved.baseUrl, name: saved.name, id: 'sg-test', model: 'qwen4-max', hasApiKey: true };
const linked = searchActivation(bailianSearchProvider, [savedSearch], true);
assertEqual(linked.connectionId, 'sg-test', 'the only suitable workspace can supply the search credential');
assertEqual(linked.baseUrl, sgWorkspace + '/api/v1/services/aigc/multimodal-generation/generation', 'web search stays in the same workspace');
assertEqual(linked.apiKey, '', 'no key is copied into web settings');
assertEqual(searchActivation(bailianSearchProvider, [savedSearch, { ...savedSearch, id: 'other' }], true).connectionId, undefined, 'multiple accounts require a selection');
assertEqual(searchActivation({ ...bailianSearchProvider, apiKey: 'manual' }, [savedSearch], true).connectionId, undefined, 'manual key takes precedence');
assertEqual(searchActivation({ ...bailianSearchProvider, baseUrl: 'https://proxy.example/search' }, [savedSearch], true).connectionId, undefined, 'custom endpoints remain unchanged');
assertEqual(searchAccountOptions(deepSeekSearchProvider, [savedSearch]).length, 0, 'Bailian keys are never offered to DeepSeek');
assertEqual(searchActivation(deepSeekSearchProvider, [{ ...savedSearch, provider: 'deep_seek', baseUrl: 'https://api.deepseek.com/v1' }], true).connectionId,
  'sg-test', 'the only official DeepSeek account can be reused');
for (const baseUrl of ['https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1', 'https://coding.dashscope.aliyuncs.com/v1', 'https://proxy.example/v1']) {
  assertEqual(searchAccountOptions(bailianSearchProvider, [{ ...savedSearch, baseUrl }]).length, 0, 'only reviewed search origins qualify');
}

const vaWorkspace = 'https://ws-a.us-east-1.maas.aliyuncs.com';
assertEqual(searchActivation(bailianSearchProvider, [{ ...savedSearch, baseUrl: vaWorkspace + '/compatible-mode/v1' }], true).baseUrl,
  vaWorkspace + '/api/v1/services/aigc/multimodal-generation/generation', 'Virginia search uses the exact workspace host');
assertEqual(searchAccountOptions(bailianSearchProvider, [{ ...savedSearch, baseUrl: 'https://ws-a.eu-central-1.maas.aliyuncs.com/compatible-mode/v1' }]).length,
  0, 'a region without web search support does not offer the binding');
