import assert from 'node:assert/strict';
import test from 'node:test';
import { legacyDuplexPreference, resolveDuplexPreference, sessionDelegationHandler } from '../src/features/live/duplexPreference.ts';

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
import { duplexProviders, liveModelInfo, duplexModels, acceptsDuplexSelection } from '../src/features/live/duplexPreference.ts';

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
