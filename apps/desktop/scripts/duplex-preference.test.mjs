import assert from 'node:assert/strict';
import test from 'node:test';
import { defaultDuplexSelection, legacyDuplexPreference, resolveDuplexPreference, sessionDelegationHandler,
  supportsLiveFrames, supportsLiveText, supportsLiveTools, supportsOpenRouterControl } from '../src/features/live/duplexPreference.ts';

const openai = {
  id: 'openai', model: 'text', nativeProtocols: ['openAiRealtime'],
  duplexModels: { openAiRealtime: ['audio-1', 'audio-2'] }, voiceConversation: true, isDefault: true,
};
const gemini = {
  id: 'google', model: 'gemini-audio', nativeProtocols: ['geminiLive'],
  duplexModels: { geminiLive: ['gemini-audio'] }, voiceConversation: true, isDefault: false,
};
const primary = { connectionId: 'openai', protocol: 'openAiRealtime', model: 'audio-1' };
const explicit = { ...primary, model: 'audio-2' };
const secondary = { connectionId: 'google', protocol: 'geminiLive', model: 'gemini-audio' };

test('voice routing honors the saved model, detects missing choices, and requires an unambiguous compatible default', async () => {
  assert.equal(sessionDelegationHandler(openai, 'openAiRealtime', 'gpt-live-1.2'), 'client');
  assert.equal(sessionDelegationHandler({ ...openai, sessionDelegationModels: [] }, 'openAiRealtime', 'gpt-live-1.2'), undefined);
  const resolve = (saved, connections, requested) => resolveDuplexPreference({ duplexPreference: async () => saved }, connections, requested);
  assert.deepEqual(await resolve(explicit, [openai, gemini], secondary), explicit);
  assert.equal(await resolve(explicit, [gemini]), null);
  assert.equal(await resolve(explicit, [{ ...openai, voiceConversation: false }, gemini]), null);
  assert.equal(await resolve({ ...explicit, model: 'retired' }, [openai, gemini]), null);
  assert.deepEqual(await resolve(null, [gemini, openai]), primary);
  assert.deepEqual(await resolve(null, [gemini, { ...openai, voiceConversation: false }]), secondary);
  assert.equal(await resolve(null, [gemini, { ...openai, isDefault: false }]), null);
  assert.deepEqual(await resolve(null, [openai, gemini], secondary), secondary);
  await assert.rejects(resolveDuplexPreference({ duplexPreference: async () => { throw Error('offline'); } }, [openai]), /offline/);
});

test('only legacy clients use local voice preferences and old observation sessions opt in to migration', async () => {
  const storage = new Map();
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: { getItem: key => storage.get(key) ?? null } });
  const old = { connectionId: primary.connectionId, protocol: primary.protocol, nativeModel: explicit.model, model: 'observer-text-model' };
  storage.set('nexa.live.setup:desktop', JSON.stringify(old));
  assert.equal(legacyDuplexPreference('desktop'), null);
  storage.set('nexa.live.setup:desktop', JSON.stringify({ ...old, voiceConversation: true }));
  assert.deepEqual(legacyDuplexPreference('desktop'), explicit);
  storage.set('nexa.chat.duplex:desktop', JSON.stringify(secondary));
  assert.deepEqual(legacyDuplexPreference('desktop'), secondary);
  const phone = { preferenceKey: 'remote:host' };
  storage.set('nexa.chat.duplex:remote:host', JSON.stringify(secondary));
  assert.deepEqual(await resolveDuplexPreference(phone, [openai, gemini]), secondary);
  assert.deepEqual(await resolveDuplexPreference({ ...phone, duplexPreference: async () => null }, [openai, gemini]), primary);
});

test('saved voices follow the advertised account and model across local and paired clients', async () => {
  const route = { ...openai, duplexVoices: { openAiRealtime: { 'audio-1': { presets: ['ash'], custom: false } } } };
  const saved = { ...primary, voice: 'ash' };
  const resolve = (selection, accounts) => resolveDuplexPreference({ duplexPreference: async () => selection }, accounts, undefined, null);
  assert.deepEqual(await resolve(saved, [route]), saved);
  assert.deepEqual(await resolve(saved, [openai]), primary);
  assert.deepEqual(await resolve({ ...saved, voice: 'Kore' }, [route]), primary);
  assert.deepEqual(await resolve({ ...saved, model: 'retired' }, [route]), primary);
  assert.deepEqual(await resolve(saved, [gemini]), secondary);
});

import catalog from '../../../shared/duplex-provider-presets.json' with { type:'json' };
import { duplexProviders, liveModelInfo, duplexModels, acceptsDuplexSelection, qwenVoiceAccountBase } from '../src/features/live/duplexPreference.ts';

test('Omni supports workspace IDs and matching official URLs without widening the credential scope', () => {
  for (const [region, code, regional] of [
    ['beijing', 'cn-beijing', 'dashscope'],
    ['singapore', 'ap-southeast-1', 'dashscope-intl'],
  ]) {
    const host = `ws-demo.${code}.maas.aliyuncs.com`;
    const url = `https://${host}/compatible-mode/v1`;
    for (const input of [' ws-DEMO ', host, 'https://' + host, url, url + '/']) {
      assert.equal(qwenVoiceAccountBase('qwenRealtime', region, input), url);
      assert.equal(qwenVoiceAccountBase('qwenAudioLive', region, input), url);
    }
    assert.equal(qwenVoiceAccountBase('qwenRealtime', region, ''), `https://${regional}.aliyuncs.com/compatible-mode/v1`);
    assert.equal(qwenVoiceAccountBase('qwenAudioLive', region, ''), null);
    for (const bad of ['-ws', 'a'.repeat(64), 'trial', 'token-plan', 'user@' + host,
      'http://' + host, host + '.example.com', url + '?override=1', url + '#x',
      `ws-demo.${region === 'beijing' ? 'ap-southeast-1' : 'cn-beijing'}.maas.aliyuncs.com`]) {
      assert.equal(qwenVoiceAccountBase('qwenRealtime', region, bad), null, bad);
    }
  }
});

test('Audio Live keeps the legacy preview and only advertises foreground tools for 4-Live', async () => {
  const protocol = 'qwenAudioLive';
  const old = 'qwen-audio-4.0-realtime-preview', current = 'qwen-audio-4-live', flash = 'qwen-audio-3.1-realtime-flash';
  const models = [old, flash, current];
  const account = { ...openai, nativeProtocols:[protocol], duplexModels:{[protocol]:models},
    toolModels:models, sessionDelegationModels:models, sessionDelegationHandler:'client' };
  assert.deepEqual(duplexModels(account,protocol), [old, current]);
  assert.equal(defaultDuplexSelection([account]).model, old);
  assert.equal(sessionDelegationHandler(account,protocol,old), 'client');
  assert.equal(sessionDelegationHandler(account,protocol,current), undefined);
  assert.equal(supportsLiveTools(account,protocol,current), true);
  assert.equal(supportsLiveTools(account,protocol,flash), false);
  assert.equal(supportsLiveFrames(account,protocol,current), false);
  assert.ok(liveModelInfo('qwenRealtime',flash));
  const stale = {connectionId:account.id,protocol,model:flash};
  assert.equal(await resolveDuplexPreference({duplexPreference:async()=>stale},[account],undefined,account.id),null);
});

test('workspace upgrades preserve explicit preferences and respect a paired host’s catalog', async () => {
  const protocol = 'qwenRealtime';
  const { model: old, workspaceDefaultModel: latest } = duplexProviders[protocol];
  assert.equal(latest, 'qwen3.8-omni-flash-realtime');
  assert.equal(liveModelInfo(protocol, old).replacement, latest);
  const account = { ...openai, id:'voice-account:ws', model:latest, duplexOnly:true, nativeProtocols:[protocol], duplexModels:{[protocol]:[latest,old]} };
  const previous = { connectionId:account.id, protocol, model:old };
  const current = { ...previous, model:latest };
  const resolve = (saved, connection) => resolveDuplexPreference({duplexPreference:async () => saved}, [connection]);
  assert.deepEqual(await resolve(null,account), current);
  assert.deepEqual(await resolve(previous,account), previous);
  const regional = { ...account, model:old, duplexModels:{[protocol]:[old]} };
  assert.deepEqual(await resolve(null,regional), previous);
  assert.equal(await resolve(current,regional), null);
});

test('every duplex route inherits the reviewed catalog while a paired host owns its advertised subset',()=>{
  for (const route of catalog.protocols) {
    assert.equal(duplexProviders[route.id].model,route.defaultModel);
    assert.deepEqual(duplexModels({},route.id),[route.defaultModel]);
    const connection={id:'account',voiceConversation:true,nativeProtocols:[route.id],duplexModels:{[route.id]:[route.defaultModel]}};
    for(const row of route.models) {
      const profile=liveModelInfo(route.id,row.id);
      assert.equal(profile.capabilities,catalog.profiles[row.profile]);
      assert.equal(acceptsDuplexSelection([connection],{connectionId:'account',protocol:route.id,model:row.id}),row.id===route.defaultModel);
    }
  }
  const m=liveModelInfo('openAiRealtime','gpt-realtime-mini');
  assert.equal(m.expiresAt,'2027-01-20');
  assert.equal(m.replacement,'gpt-realtime-2.1-mini');
  assert.equal(liveModelInfo('geminiLive','models/gemini-live-duplex-1').capabilities.wire,'geminiInteractions');
  assert.equal(liveModelInfo('stepRealtime','grok-voice-3.0'),undefined);
});

test('an unavailable dedicated voice account cannot switch credentials during call setup', async () => {
  const dedicated = { ...explicit, connectionId: 'voice-account:gone' };
  const transport = { duplexPreference: async () => dedicated };
  for (const chat of [undefined, null, openai.id]) {
    assert.equal(await resolveDuplexPreference(transport, [openai, gemini], undefined, chat), null);
    const other = { ...gemini, id: dedicated.connectionId, duplexOnly: true };
    assert.equal(await resolveDuplexPreference(transport, [openai, other], undefined, chat), null);
  }
});

test('OpenRouter voice capabilities intersect the host models, session and protocol', async () => {
  const protocol = 'openRouterRealtime';
  const route = catalog.protocols.find(row => row.id === protocol);
  const models = route.models.map(row => row.id);
  const account = {
    ...openai, id:'router', nativeProtocols:[protocol], duplexModels:{[protocol]:[...models,'unknown-stt']},
    audioOnlyModels:[], toolModels:models,
  };
  assert.deepEqual(duplexModels(account,protocol),models);
  assert.equal(defaultDuplexSelection([account]).model,route.defaultModel);
  assert.equal(defaultDuplexSelection([{ ...account, externalAgent:true }]),null);
  for (const model of models) {
    const selection = {connectionId:account.id,protocol,model};
    assert.equal(acceptsDuplexSelection([account],selection),true);
    assert.deepEqual(await resolveDuplexPreference({duplexPreference:async()=>selection},[account]),selection);
    const capability = liveModelInfo(protocol,model).capabilities;
    assert.equal(supportsLiveFrames(account,protocol,model),capability.frames);
    assert.equal(supportsLiveFrames({...account,audioOnlyModels:[model]},protocol,model),false);
    assert.equal(supportsLiveText({mode:protocol,model,textInput:true}),capability.textInput !== false && capability.wire !== 'gptLive');
    assert.equal(supportsLiveTools(account,protocol,model),capability.functionTools);
    assert.equal(supportsLiveTools({...account,toolModels:[]},protocol,model),false);
    assert.equal(supportsLiveText({mode:protocol,model,textInput:false}),false);
    assert.equal(supportsOpenRouterControl({...account, nativeProtocols:[]},model),false);
    assert.equal(supportsOpenRouterControl({...account, toolModels:[]},model),false);
  }
  assert.deepEqual(models.filter(m=>supportsOpenRouterControl(account,m)).sort(),
    ['openai/gpt-realtime-2.1','openai/gpt-realtime-2.1-mini']);
  for(const model of ['meta/muse-realtime-voice-1.0','google/gemini-live-duplex-1','unknown-stt']) {
    assert.equal(supportsLiveText({mode:protocol,model,textInput:true}),false);
  }
  const stale = {connectionId:account.id,protocol,model:'unknown-stt'};
  assert.equal(await resolveDuplexPreference({duplexPreference:async()=>stale},[account],undefined,account.id),null);
});
