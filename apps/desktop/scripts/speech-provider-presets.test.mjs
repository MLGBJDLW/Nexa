import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const { build } = createRequire(import.meta.resolve('vite'))('esbuild');
async function loadCatalog(name) {
  const compiled = await build({
    entryPoints: [fileURLToPath(new URL(`../src/lib/${name}.ts`, import.meta.url))],
    bundle: true, platform: 'node', format: 'esm', write: false,
  });
  return import(`data:text/javascript;base64,${Buffer.from(compiled.outputFiles[0].text).toString('base64')}`);
}
const tts = await loadCatalog('ttsProviderPresets');
const stt = await loadCatalog('sttProviderPresets');
const playback = await loadCatalog('../features/voice/speechPlaybackRequest');
const { finalAnswerToSpeechText, isTextToSpeechConfigured } = await loadCatalog('autoSpeech');

test('new STT choices keep old explicit IDs selectable and separate synthesis from transcription', () => {
  for (const [preset, next, old] of [
    ['google-transcribe', 'gemini-transcribe-1', 'gemini-3.5-transcribe'],
    ['google-transcribe-live', 'gemini-transcribe-live-1', 'gemini-3.5-transcribe-live'],
    ['elevenlabs-scribe', 'scribe_v3', 'scribe_v2'],
    ['mistral', 'voxtral-mini-transcribe-3-1', 'voxtral-mini-transcribe-3-0'],
    ['mistral-realtime', 'voxtral-mini-transcribe-realtime-3-1', 'voxtral-mini-transcribe-realtime-3-0'],
  ]) {
    const row = stt.STT_PROVIDER_PRESETS.find(p=>p.id===preset);
    assert.equal(stt.defaultSttItem(row.models).id, next);
    assert.equal(row.models.find(m=>m.id===old).recommended, false);
    assert.equal(stt.retiredSttModel({...row,model:old}),false);
    assert.deepEqual(stt.sttRuntimeCapabilities({...row,model:old}), row.transcription);
  }
  const scribe = stt.STT_PROVIDER_PRESETS.find(p=>p.id==='elevenlabs-scribe');
  assert.equal(scribe.transcription.audioInput,'completeFile');
  const flux = tts.TTS_PROVIDER_PRESETS.find(p=>p.id==='deepgram-flux-tts');
  assert.equal(flux.models.length, 356);
  assert.equal(new Set(flux.models.map(m=>m.id)).size,flux.models.length);
  const stableLanguages = new Set(['en','de','nl','fr','hi','it','ja','pt','ru','es']);
  for (const model of flux.models) {
    const language = model.id.split('-').at(-1);
    assert.equal(model.descriptor.lifecycle,stableLanguages.has(language) ? 'active' : 'preview');
    assert.equal(model.descriptor.availableToCredential,null);
  }
  assert.ok(flux.models.every(m=>m.id.startsWith('flux-') && !m.id.startsWith('flux-general-') && m.voiceOptional));
  assert.equal(tts.defaultTtsItem(flux.models).id,'flux-sienna-en');
  assert.equal(tts.ttsVoiceForModel(flux, 'flux-bo-zh', 'old-voice'), '');
  const config = {...flux, apiKey:'test-only', model:'flux-bo-zh', voice:'', outputFormat:'mp3'};
  assert.ok(isTextToSpeechConfigured(config));
  assert.equal(playback.speechPlaybackInputLimit(config),2000);
  assert.equal(isTextToSpeechConfigured({...config, model:'flux-general-en'}),false);
  const aura = tts.TTS_PROVIDER_PRESETS.find(p => p.id === 'deepgram-aura-tts');
  assert.equal(tts.defaultTtsItem(aura.models).id, 'aura-2-thalia-en');
  assert.equal(aura.models.filter(model => model.descriptor.lifecycle === 'active').length, 102);
  assert.equal(aura.models.filter(model => model.descriptor.lifecycle === 'gated').length, 2);
  const auraConfig = {...config, ...aura, model: 'aura-asteria-en'};
  assert.ok(isTextToSpeechConfigured(auraConfig));
  assert.equal(tts.ttsVoiceForModel(aura, auraConfig.model, 'old-voice'), '');
  assert.equal(playback.speechPlaybackInputLimit(auraConfig), 2000);
  for (const invalid of [{voice: 'old'}, {outputFormat: 'wav'}, {model: config.model}, {baseUrl: flux.baseUrl}]) {
    assert.equal(isTextToSpeechConfigured({...auraConfig, ...invalid}), false);
  }
  for (const id of ['mistral','mistral-realtime']) {
    const row=tts.TTS_PROVIDER_PRESETS.find(p=>p.id===id);
    assert.equal(tts.defaultTtsItem(row.models).id,'voxtral-mini-tts-3-1');
    assert.ok(row.models.some(m=>m.id==='voxtral-mini-tts-3-0' && !m.recommended));
    assert.equal(row.voices.filter(voice=>voice.id.startsWith('voice_')).length,43);
    assert.equal(tts.ttsVoiceForModel(row,'voxtral-mini-tts-3-1'),'voice_478');
    assert.equal(tts.ttsVoiceForModel(row,'voxtral-mini-tts-3-1','my-private-voice'),'my-private-voice');
  }
  const google=tts.TTS_PROVIDER_PRESETS.find(p=>p.id==='google-gemini');
  assert.equal(google.voices.length,30);
  assert.equal(tts.ttsVoiceForModel(google,'gemini-3.8-flash-tts'),'Kore');
  const qwen=tts.TTS_PROVIDER_PRESETS.find(p=>p.id==='dashscope-cosyvoice');
  assert.equal(qwen.voices.filter(v=>tts.ttsVoiceSupportsModel(v,'qwen-audio-3.1-tts-flash')).length,84);
  assert.equal(qwen.voices.filter(v=>tts.ttsVoiceSupportsModel(v,'qwen-audio-3.1-tts-plus')).length,4);
  const audio4 = qwen.models.find(model => model.id === 'qwen-audio-4-tts');
  assert.deepEqual(audio4.descriptor.regions, ['cn-beijing', 'ap-southeast-1']);
  assert.equal(qwen.voices.filter(voice => tts.ttsVoiceSupportsModel(voice, audio4.id)).length, 33);
  for (const region of audio4.descriptor.regions) {
    const baseUrl = `wss://workspace.${region}.maas.aliyuncs.com/api-ws/v1/inference`;
    const voice = tts.ttsVoiceForModel(qwen, audio4.id, 'longanhuan_v3.1', baseUrl);
    assert.equal(voice, 'longanhuan_v4');
    assert.equal(tts.ttsVoiceForModel(qwen, 'qwen-audio-3.1-tts-flash', voice, baseUrl), 'longanhuan_v3.1');
    assert.equal(tts.ttsVoiceForModel(qwen, audio4.id, 'my-private-voice', baseUrl), 'my-private-voice');
    assert.ok(isTextToSpeechConfigured({...qwen, apiKey: 'fixture', baseUrl, model: audio4.id, voice, outputFormat: 'mp3'}));
  }
});

test('read-aloud keeps prose and link labels while dropping citation targets, footnotes and bare URLs', () => {
  const markdown = [
    'See the [release **notes**](https://example.test/v(2)) and [guide][docs].',
    '结论已确认[cite:chunk-a|细节][doc:notes.pdf][file:C:/data/a.txt][url:https://example.test|来源]。',
    'More at https://example.test/results?q=5。下一句。 [1](https://example.test)[^proof]',
    '',
    '[docs]: https://example.test/guide',
    '[^proof]: This source annotation has a URL and an identifier.',
  ].join('\n');
  assert.equal(finalAnswerToSpeechText(markdown), 'See the release notes and guide. 结论已确认。 More at。下一句。');
  assert.equal(finalAnswerToSpeechText('Use `items[1]` and snake_case.'), 'Use items[1] and snake_case.');
  assert.equal(finalAnswerToSpeechText('结论【1，2】已核实。[1][2]'), '结论已核实。');
  assert.equal(finalAnswerToSpeechText('Details [source note](source:chapter) are available.'), 'Details are available.');
  assert.equal(finalAnswerToSpeechText('[source: https://example.test] <https://example.test> www.example.test'), '');
  assert.equal(finalAnswerToSpeechText('## Sources\n- [Paper](https://example.test)\n\n## Result\nUse [0, 1].'), 'Result Use [0, 1].');
});

test('read-aloud excludes followup metadata while keeping answer text and recommendations intact', () => {
  const items = [{ label: 'Inspect', prompt: 'Inspect the result.' }, { label: 'Extend', prompt: 'Extend the example.' }];
  for (const json of [JSON.stringify(items), items.map(item => JSON.stringify(item)).join('\n')]) {
    const content = '检查已完成。\n\n```nexa-followups\n' + json + '\n```';
    assert.equal(finalAnswerToSpeechText(content), '检查已完成。');
    assert.ok(content.includes(json));
  }
});

test('explicit speech presets select documented usable models without claiming credential acceptance', () => {
  for (const [presets, select] of [
    [tts.TTS_PROVIDER_PRESETS, tts.defaultTtsItem],
    [stt.STT_PROVIDER_PRESETS, stt.defaultSttItem],
  ]) {
    for (const preset of presets) {
      if (preset.apiStyle === 'openai_speech' && preset.id === 'openai') {
        assert.equal(select(preset.models), null, 'the retired-next-January Speech route has no active automatic default');
        assert.ok(preset.models.every(model => model.descriptor.lifecycle === 'deprecated'));
        assert.ok(preset.models.every(model => model.descriptor.availableToCredential === null));
      } else if (['alibaba-qwen-asr', 'alibaba-qwen-realtime'].includes(preset.id)) {
        assert.equal(select(preset.models), null, 'retiring protocol presets require deliberate model selection');
        assert.ok(preset.models.every(model => ['deprecated', 'removed'].includes(model.descriptor.lifecycle)));
        assert.ok(preset.models.every(model => model.descriptor.availableToCredential === null));
      } else if (preset.id === 'custom-openai') {
        assert.equal(select(preset.models), null, 'the custom server provides the deployment ID');
      } else {
        assert.ok(select(preset.models)?.id, `${preset.id} should have a usable preset default`);
        assert.equal(select(preset.models).descriptor.availableToCredential, null);
      }
      assert.ok(preset.lastVerifiedAt && preset.documentationUrls.length);
    }
  }
  const openai = stt.STT_PROVIDER_PRESETS.find(p => p.id === 'openai');
  assert.equal(stt.defaultSttItem(openai.models).id, 'gpt-transcribe');
  const router = stt.findSttProviderPreset({ provider: 'openrouter', apiStyle: 'openai_transcription', baseUrl: 'https://openrouter.ai/api/v1' });
  assert.equal(stt.defaultSttItem(router.models).id, 'openai/whisper-large-v3-turbo');
  assert.ok(router.models.some(model => model.id === 'fish-audio/transcribe-2-pro:free'));
  assert.equal(router.transcription.transcriptDelivery, 'finalOnly');
  assert.equal(router.transcription.transport, 'httpMultipart');
  assert.equal(stt.defaultSttItem(router.models.filter(model => model.id === 'microsoft/mai-transcribe-1.5')), null);
  const withdrawnTranscription = { provider: router.provider, apiStyle: router.apiStyle, model: 'microsoft/mai-transcribe-1.5' };
  for (const baseUrl of [router.baseUrl, 'https://OPENROUTER.AI:443/api/v1/audio/transcriptions/']) {
    assert.equal(stt.retiredSttModel({ ...withdrawnTranscription, baseUrl }), true);
    assert.equal(stt.retiredSttModel({ ...withdrawnTranscription, baseUrl, model: 'fish-audio/transcribe-1' }), true);
    assert.equal(stt.retiredSttModel({ ...withdrawnTranscription, baseUrl, model: 'fish-audio/transcribe-1-pro' }), false);
    assert.equal(stt.retiredSttModel({ ...withdrawnTranscription, baseUrl, provider: 'custom' }), false);
  }
  for (const baseUrl of ['https://openrouter.ai/private/v1', 'https://private.example/api/v1', router.baseUrl + '?']) {
    assert.equal(stt.retiredSttModel({ ...withdrawnTranscription, baseUrl }), false);
  }
  const dashscope = tts.TTS_PROVIDER_PRESETS.find(p => p.id === 'dashscope-cosyvoice');
  assert.equal(tts.defaultTtsItem(dashscope.models).id, 'qwen-audio-3.1-tts-flash');
  assert.equal(tts.ttsVoiceForModel(dashscope, 'qwen-audio-3.1-tts-flash'), 'longanhuan_v3.1');
  for (const legacy of openai.models.filter(m => m.id !== 'gpt-transcribe')) {
    assert.equal(legacy.descriptor.lifecycle, 'deprecated');
    const replacement = legacy.id === 'gpt-4o-mini-transcribe-2025-03-20'
      ? 'gpt-4o-mini-transcribe-2025-12-15' : 'gpt-transcribe';
    assert.equal(legacy.descriptor.replacementModelId, replacement);
    assert.equal(stt.defaultSttItem([legacy]), null);
  }
  const retired = { ...openai.models[0], descriptor: { ...openai.models[0].descriptor, lifecycle: 'removed' } };
  assert.equal(stt.defaultSttItem([retired]), null);
  assert.equal(tts.defaultTtsItem([retired]), null);
});

test('TTS model changes replace incompatible system voices and preserve private voices', () => {
  const router = tts.TTS_PROVIDER_PRESETS.find(p => p.id === 'openrouter');
  const kokoro = tts.defaultTtsItem(router.models).id;
  assert.equal(tts.ttsVoiceForModel(router, kokoro), 'af_heart');
  const voicesFor = model => router.voices.filter(voice => tts.ttsVoiceSupportsModel(voice, model)).map(voice => voice.id);
  assert.ok(voicesFor('assemblyai/assemblyai-tts-1-1').includes('aai-hongbin'));
  assert.ok(!voicesFor('assemblyai/assemblyai-tts-1').includes('aai-hongbin'));
  assert.ok(voicesFor('deepgram/flux-tts').includes('flux-jiayi-en'));
  assert.ok(!voicesFor('canopylabs/orpheus-3b-0.1-ft').includes('zoe'));
  const withdrawn = { provider: 'openrouter', apiStyle: router.apiStyle, baseUrl: router.baseUrl,
    apiKey: 'test', model: 'canopylabs/orpheus-3b-0.1-ft', voice: 'zoe' };
  assert.equal(tts.ttsVoiceForModel(router, withdrawn.model, withdrawn.voice), 'zoe');
  assert.equal(isTextToSpeechConfigured(withdrawn), false);
  assert.equal(isTextToSpeechConfigured({ ...withdrawn, voice: 'tara' }), true);
  assert.equal(isTextToSpeechConfigured({ ...withdrawn, voice: 'private-voice' }), true);
  assert.equal(isTextToSpeechConfigured({ ...withdrawn, model: 'private/model' }), true);
  assert.equal(isTextToSpeechConfigured({ ...withdrawn, baseUrl: 'https://private.example/v1' }), true);
  const inworld = 'inworld/inworld-tts-2-flash';
  assert.equal(tts.ttsVoiceForModel(router, inworld), 'Dennis');
  assert.equal(voicesFor(inworld).length, 499);
  assert.deepEqual(voicesFor(inworld), voicesFor('inworld/inworld-tts-2'));
  assert.equal(tts.ttsVoiceForModel(router, inworld, 'Alex'), 'Alex');
  assert.equal(tts.ttsVoiceForModel(router, 'bytedance-seed/seed-audio-1-5', 'Alex'), 'Alex');
  assert.equal(tts.ttsVoiceForModel(router, 'resembleai/chatterbox-turbo'), 'default');
  assert.deepEqual(tts.ttsSpeedRange(router, router.baseUrl, 'resembleai/chatterbox-multilingual'), [1, 1]);
  assert.deepEqual(voicesFor('mistralai/voxtral-mini-tts-3-1'), voicesFor('mistralai/voxtral-mini-tts-3-0'));
  const heygen = 'heygen/heygen-voice-1-turbo:free';
  assert.equal(router.voices.filter(v => tts.ttsVoiceSupportsModel(v, heygen)).length, 10);
  assert.deepEqual(tts.ttsOutputFormats(router, heygen), ['wav']);
  assert.equal(tts.ttsOutputFormatForModel(router, heygen, 'mp3'), 'wav');
  assert.equal(tts.ttsOutputFormatForModel(router, 'fish-audio/s3-pro:free', 'wav'), 'mp3');
  assert.deepEqual(tts.ttsSpeedRange(router, router.baseUrl, heygen), [1, 1]);
  const fish = { provider: 'openrouter', apiStyle: router.apiStyle, baseUrl: router.baseUrl, apiKey: 'test', model: 'fish-audio/s3-pro:free', voice: '' };
  assert.equal(playback.speechPlaybackInputLimit({ ...fish, model: heygen }), 10_000);
  assert.equal(playback.speechPlaybackInputLimit({ ...fish, model: inworld }), 4_000);
  assert.equal(playback.speechPlaybackInputLimit({ ...fish, model: 'hexgrad/kokoro-82m' }), Infinity);
  assert.equal(isTextToSpeechConfigured(fish), true);
  for (const baseUrl of [router.baseUrl, 'https://OPENROUTER.AI:443/api/v1/']) {
    for (const model of ['fish-audio/s1','microsoft/mai-voice-2','microsoft/mai-voice-2-flash']) {
      assert.equal(isTextToSpeechConfigured({ ...fish, baseUrl, model }), false);
      assert.equal(isTextToSpeechConfigured({ ...fish, baseUrl, model, voice: 'private-voice' }), false);
    }
    assert.equal(isTextToSpeechConfigured({ ...fish, baseUrl, model: 'fish-audio/s2-pro', voice: 'private-voice' }), true);
  }
  for (const model of ['fish-audio/s1','microsoft/mai-voice-2','microsoft/mai-voice-2-flash']) {
    assert.equal(isTextToSpeechConfigured({ ...fish, baseUrl: 'https://private.example/v1', model, voice: 'private-voice' }), true);
  }
  assert.equal(isTextToSpeechConfigured({ ...fish, baseUrl: 'https://OPENROUTER.AI:443/api/v1/' }), true);
  for (const baseUrl of ['https://user@openrouter.ai/api/v1', 'https://openrouter.ai/api/v1?', 'https://openrouter.ai/other']) {
    assert.equal(isTextToSpeechConfigured({ ...fish, baseUrl }), false);
  }
  assert.equal(isTextToSpeechConfigured({ ...fish, model: heygen }), false);
  assert.equal(isTextToSpeechConfigured({ ...fish, baseUrl: 'https://private.example/v1' }), false);
  const mistral = tts.TTS_PROVIDER_PRESETS.find(p => p.id === 'mistral');
  assert.equal(tts.ttsVoiceForModel(mistral, 'voxtral-mini-tts-2603', 'voice_478'), 'gb_jane_neutral');
  const qwen = tts.TTS_PROVIDER_PRESETS.find(p => p.id === 'dashscope-cosyvoice');
  assert.equal(tts.ttsVoiceForModel(qwen, 'qwen-audio-3.0-tts-flash'), 'longanhuan_v3.6');
  assert.equal(tts.ttsVoiceForModel(qwen, 'qwen-audio-3.0-tts-plus', 'longanhuan_v3.6'), 'longanlingxin');
  assert.equal(tts.ttsVoiceForModel(qwen, 'qwen-audio-3.1-tts-plus', 'Emily_v3.1'), 'longanhuan_v3.1');
  assert.equal(tts.ttsVoiceForModel(qwen, 'qwen-audio-3.1-tts-plus', 'longanlingxin_v3.1'), 'longanlingxin_v3.1');
  assert.equal(tts.ttsVoiceForModel(qwen, 'cosyvoice-v3-flash', 'longanhuan_v3.6'), 'longanyang');
  assert.equal(tts.ttsVoiceForModel(qwen, 'cosyvoice-v3.5-flash', 'longanhuan_v3.6'), '');
  assert.equal(tts.ttsVoiceForModel(qwen, 'cosyvoice-v3.5-flash', 'my-cloned-voice'), 'my-cloned-voice');
  assert.equal(tts.ttsVoiceForModel(qwen, 'cosyvoice-v3.5-flash', 'longanhuan_v3.6', 'https://private.example/v1'), 'longanhuan_v3.6');
  assert.equal(tts.findTtsProviderPreset({ provider: 'qwen', apiStyle: 'dashscope_audio_generation' }).id, 'qwen-audio-generation');
  assert.equal(tts.findTtsProviderPreset({ provider: 'qwen', apiStyle: 'dashscope_speech' }).id, 'dashscope-cosyvoice');
  const openai = tts.TTS_PROVIDER_PRESETS.find(p => p.id === 'openai');
  assert.equal(tts.ttsVoiceForModel(openai, 'tts-1', 'marin'), 'coral');
  for (const base of [null, '', '  ', 'https://api.openai.com/v1/']) {
    assert.equal(tts.ttsPresetEndpointMatches(openai, base), true);
    assert.equal(tts.ttsVoiceForModel(openai, 'tts-1', 'marin', base), 'coral');
  }
  const groq = tts.TTS_PROVIDER_PRESETS.find(p => p.id === 'groq');
  assert.equal(tts.ttsVoiceForModel(groq, 'canopylabs/orpheus-arabic-saudi', 'hannah'), 'abdullah');
  assert.deepEqual(tts.ttsSpeedRange(groq), [0.5, 2]);
  assert.deepEqual(tts.ttsSpeedRange(groq, 'https://private.example/v1'), [0.5, 2]);
  assert.deepEqual(tts.ttsSpeedRange(tts.TTS_PROVIDER_PRESETS.find(p => p.id === 'elevenlabs')), [0.7, 1.2]);
});

test('new models are bound to implemented transports and unknown realtime models stay final-only', () => {
  const eleven = tts.TTS_PROVIDER_PRESETS.find(p => p.id === 'elevenlabs');
  assert.ok(eleven.models.some(m => m.id === 'eleven_v4'));
  for (const id of ['eleven_v4_turbo', 'eleven_v3_conversational']) {
    assert.ok(eleven.models.some(m => m.id === id));
    assert.deepEqual(tts.ttsSpeedRange(eleven, eleven.baseUrl, id), [1, 1]);
  }
  const config = { provider: 'alibaba_model_studio', apiStyle: 'dashscope_realtime_asr', model: 'qwen3-asr-flash-realtime-2026-02-10' };
  const streaming = stt.STT_PROVIDER_PRESETS.find(p => p.apiStyle === 'dashscope_streaming_asr');
  assert.ok(streaming.models.every(m => m.descriptor.capabilities.realtime));
  const available = base => stt.sttModelsForEndpoint(streaming, base);
  const qwen4 = 'qwen-audio-4-asr-streaming';
  for (const baseUrl of ['https://work.cn-beijing.maas.aliyuncs.com/api-ws/v1/inference', 'wss://work.ap-southeast-1.maas.aliyuncs.com/api-ws/v1']) {
    assert.ok(stt.isAsrWorkspaceEndpoint(baseUrl));
    assert.equal(stt.defaultSttItem(available(baseUrl)).id, 'qwen-audio-3.1-asr-flash-streaming');
    const settings = { ...streaming, model: qwen4, baseUrl };
    assert.equal(stt.sttRuntimeCapabilities(settings).transcriptDelivery, 'interimAndFinal');
    assert.equal(stt.sttHasNativeDiarization(settings), false);
  }
  for (const baseUrl of [streaming.baseUrl, 'https://dashscope-intl.aliyuncs.com/api-ws/v1/inference',
    'https://work.eu-central-1.maas.aliyuncs.com/api-ws/v1/inference', 'https://work.cn-beijing.maas.aliyuncs.com/compatible-mode/v1',
    'https://trial.cn-beijing.maas.aliyuncs.com/api-ws/v1/inference']) {
    assert.ok(!available(baseUrl).some(m => m.id === qwen4));
    assert.equal(stt.sttRuntimeCapabilities({ ...streaming, model: qwen4, baseUrl }).transcriptDelivery, 'finalOnly');
  }
  assert.ok(!stt.isAsrWorkspaceEndpoint('https://work.cn-beijing.maas.aliyuncs.com.evil.example/api-ws/v1/inference'));
  assert.ok(!stt.isAsrWorkspaceEndpoint('https://proxy.example/v1/inference'));
  assert.equal(stt.defaultSttItem(available('https://work.eu-central-1.maas.aliyuncs.com/api-ws/v1/inference')).id, 'qwen-audio-3.0-asr-flash-streaming');
  assert.equal(available('https://dashscope-intl.aliyuncs.com/api-ws/v1/inference').some(m => m.id === 'paraformer-realtime-v2'), false);
  assert.equal(available('https://proxy.example/v1/inference').length, streaming.models.length);
  assert.equal(stt.sttRuntimeCapabilities(config).transcriptDelivery, 'finalOnly');
  assert.equal(stt.sttRuntimeCapabilities({ ...config, baseUrl: 'https://proxy.example/v1' }).transcriptDelivery, 'interimAndFinal');
  assert.equal(stt.sttRuntimeCapabilities({ ...streaming, model: 'paraformer-realtime-v2', baseUrl: 'https://dashscope-intl.aliyuncs.com/api-ws/v1/inference' }).transcriptDelivery, 'finalOnly');
  assert.equal(stt.sttRuntimeCapabilities({ ...config, model: 'qwen3-asr-flash-realtime-2099-01-01' }).transcriptDelivery, 'finalOnly');
  const flux = stt.STT_PROVIDER_PRESETS.find(p => p.id === 'deepgram-flux');
  assert.equal(stt.sttRuntimeCapabilities({ ...flux, model: 'flux-general-en-v1.5' }).sampleRateHz, 16000);
  assert.equal(stt.sttRuntimeCapabilities({ ...flux, model: 'nova-3' }).transcriptDelivery, 'finalOnly');
  assert.equal(stt.sttLanguageForModel(stt.defaultSttItem(flux.models), 'zh-CN'), 'zh-CN');
  assert.equal(stt.sttLanguageForModel(flux.models.find(m => m.id === 'flux-general-multi-v1.0'), 'zh-CN'), 'multi');
  const mistral = { provider: 'mistral', apiStyle: 'mistral_realtime_asr' };
  const fileModels = stt.STT_PROVIDER_PRESETS.find(p => p.id === 'mistral').models;
  for (const alias of ['voxtral-mini-transcribe-3', 'voxtral-small-transcribe-3']) {
    assert.equal(fileModels.find(model => model.descriptor.aliases.includes(alias))?.id, `${alias}-0`);
  }
  for (const model of ['voxtral-mini-realtime-latest', 'voxtral-mini-transcribe-realtime-latest', 'voxtral-mini-transcribe-realtime-3']) {
    assert.equal(stt.sttRuntimeCapabilities({ ...mistral, model }).transcriptDelivery, 'interimAndFinal', model);
    assert.equal(stt.sttHasNativeDiarization({ ...mistral, model }), model.includes('transcribe'));
  }
  for (const provider of stt.STT_PROVIDER_PRESETS) {
    for (const { id: model } of provider.models) {
      const native = provider.id === 'deepgram-realtime' || ['16k_zh_en_speaker_2.0', '16k_zh_en_meeting_speaker'].includes(model)
        || ['voxtral-mini-transcribe-realtime-3-0', 'voxtral-mini-transcribe-realtime-3-1'].includes(model);
      assert.equal(stt.sttHasNativeDiarization({ ...provider, model }), native, model);
    }
  }
  assert.equal(stt.sttRuntimeCapabilities({ ...mistral, model: 'voxtral-mini-transcribe-latest' }).transcriptDelivery, 'finalOnly');
  const local = stt.STT_PROVIDER_PRESETS.find(p => p.id === 'local-whisper');
  assert.equal(stt.defaultSttItem(local.models).id, 'whisper-local');
  const rust = readFileSync(new URL('../../../crates/core/src/app_settings.rs', import.meta.url), 'utf8');
  assert.match(rust, /fn default_stt_model\(\) -> String \{\s*"whisper-local"\.to_string\(\)/);
});

test('every curated voice model binding resolves inside its own provider', () => {
  for (const apiStyle of ['openai_speech', 'openai_transcription']) {
    const lookup = apiStyle === 'openai_speech' ? tts.findTtsProviderPreset : stt.findSttProviderPreset;
    const config = { provider: 'siliconflow', apiStyle };
    assert.equal(lookup({ ...config, baseUrl: 'https://api.siliconflow.cn/v1' }).id, 'siliconflow');
    assert.equal(lookup({ ...config, baseUrl: 'https://api.siliconflow.com/v1' }).id, 'siliconflow-international');
    assert.equal(lookup({ ...config, baseUrl: 'https://relay.example/v1' }).id, 'siliconflow');
  }
  const china = stt.STT_PROVIDER_PRESETS.find(preset => preset.id === 'siliconflow');
  const international = stt.STT_PROVIDER_PRESETS.find(preset => preset.id === 'siliconflow-international');
  const retired = { provider: china.provider, apiStyle: china.apiStyle, model: 'XingChenAGI/XingChenGSR-V1.0' };
  assert.equal(stt.retiredSttModel({ ...retired, baseUrl: china.baseUrl }), true);
  assert.equal(stt.retiredSttModel({ ...retired, baseUrl: international.baseUrl }), false);
  assert.equal(stt.retiredSttModel({ ...retired, baseUrl: 'https://relay.example/v1' }), false);
  const preview = china.models.find(model => model.id === 'XingChenAGI/Xing-Audio4.0-ASR-Preview');
  assert.equal(preview.descriptor.lifecycle, 'preview');
  assert.equal(preview.descriptor.access, 'public');
  assert.equal(stt.defaultSttItem(china.models).id, 'FunAudioLLM/SenseVoiceSmall');
  assert.ok(!international.models.some(model => model.id === preview.id));
  const internationalSpeech = tts.TTS_PROVIDER_PRESETS.find(preset => preset.id === 'siliconflow-international');
  assert.equal(tts.ttsVoiceForModel(internationalSpeech, 'IndexTeam/IndexTTS-2', 'fishaudio/fish-speech-1.5:alex'), 'IndexTeam/IndexTTS-2:alex');
  for (const preset of tts.TTS_PROVIDER_PRESETS) {
    const models = new Set(preset.models.map(m => m.id));
    for (const voice of preset.voices) {
      for (const model of voice.modelIds ?? []) assert.ok(models.has(model), `${preset.id}: ${voice.id} -> ${model}`);
    }
  }
});

const groqConfig = {
  provider: 'groq', apiStyle: 'openai_speech', apiKey: 'test-only',
  baseUrl: 'https://api.groq.com/openai/v1', model: 'canopylabs/orpheus-v1-english',
  voice: 'hannah', outputFormat: 'wav', speed: 1,
};

test('read-aloud preserves text above 4000 characters and enforces Unicode model limits before synthesis', async () => {
  const longReply = '中'.repeat(4500) + '🎧完';
  assert.equal(finalAnswerToSpeechText(longReply), longReply);
  let calls = 0;
  const dependencies = {
    loadConfig: async () => groqConfig,
    synthesize: async text => { calls += 1; return text; },
    isCurrent: () => true,
  };
  assert.deepEqual(await playback.requestSpeechPlayback('🎧'.repeat(201), dependencies), {
    kind: 'input_limit', model: groqConfig.model, actual: 201, limit: 200,
  });
  assert.equal(calls, 0);
  assert.equal((await playback.requestSpeechPlayback('🎧'.repeat(200), dependencies)).kind, 'ready');
  assert.equal(calls, 1);
  const privateConfig = { ...groqConfig, baseUrl: 'https://private.example/v1' };
  const result = await playback.requestSpeechPlayback(longReply, { ...dependencies, loadConfig: async () => privateConfig });
  assert.equal(result.kind, 'ready');
  assert.equal(result.preview, longReply);
  assert.equal(calls, 2);
  const openaiConfig = { ...groqConfig, provider: 'open_ai', baseUrl: 'https://api.openai.com/v1', model: 'gpt-4o-mini-tts', voice: 'coral' };
  assert.equal(playback.speechPlaybackInputLimit(openaiConfig), 4096);
  assert.equal((await playback.requestSpeechPlayback(longReply, { ...dependencies, loadConfig: async () => openaiConfig })).kind, 'input_limit');
  assert.equal(calls, 2);
});

test('read-aloud cancellation during config lookup causes no synthesis and settings are snapshotted', async () => {
  let resolveConfig;
  let current = true;
  let calls = 0;
  const pending = playback.requestSpeechPlayback('Hello.', {
    loadConfig: () => new Promise(resolve => { resolveConfig = resolve; }),
    synthesize: async () => { calls += 1; return 'unexpected'; },
    isCurrent: () => current,
  });
  current = false;
  resolveConfig(groqConfig);
  assert.deepEqual(await pending, { kind: 'cancelled' });
  assert.equal(calls, 0);
  const source = { ...groqConfig };
  const result = await playback.requestSpeechPlayback('Hello.', {
    loadConfig: async () => source,
    synthesize: async (text, snapshot) => {
      calls += 1;
      source.model = 'another-model';
      assert.notEqual(snapshot, source);
      assert.equal(snapshot.model, groqConfig.model);
      return text;
    },
    isCurrent: () => true,
  });
  assert.equal(result.kind, 'ready');
  assert.equal(calls, 1);
});

test('speech input limits follow the selected model above the former generic ceiling', async () => {
  const config = { ...groqConfig, provider: 'elevenlabs', apiStyle: 'elevenlabs_speech', baseUrl: 'https://api.elevenlabs.io/v1', model: 'eleven_flash_v2_5', voice: 'George', outputFormat: 'mp3' };
  assert.equal(playback.speechPlaybackInputLimit(config), 40000);
  assert.equal(playback.speechPlaybackInputLimit({ ...config, model: 'eleven_flash_v2' }), 30000);
  const result = await playback.requestSpeechPlayback('中'.repeat(25000), {
    loadConfig: async () => config, synthesize: async text => text, isCurrent: () => true,
  });
  assert.equal(result.kind, 'ready');
  assert.equal(result.preview.length, 25000);
  for (const model of ['eleven_v4', 'eleven_v4_turbo']) {
    const options = {
      loadConfig: async () => ({ ...config, model }),
      synthesize: async text => text.length,
      isCurrent: () => true,
    };
    const atLimit = '🎙'.repeat(100_000);
    assert.deepEqual(await playback.requestSpeechPlayback(atLimit, options), { kind: 'ready', preview: atLimit.length });
    assert.deepEqual(await playback.requestSpeechPlayback(`${atLimit}中`, options), {
      kind: 'input_limit', model, actual: 100_001, limit: 100_000,
    });
  }
});

test('Qwen Audio 4 file ASR is scoped separately from the old and streaming routes', () => {
  const preset = stt.STT_PROVIDER_PRESETS.find(p => p.id === 'alibaba-qwen-audio');
  const id = 'qwen-audio-4-asr';
  const path = '/api/v1/services/aigc/multimodal-generation/generation';
  for (const region of ['cn-beijing','ap-southeast-1','eu-central-1']) {
    const baseUrl = `https://work.${region}.maas.aliyuncs.com${path}`;
    assert.ok(stt.sttModelsForEndpoint(preset, baseUrl).some(m => m.id === id));
    assert.equal(stt.defaultSttItem(stt.sttModelsForEndpoint(preset, baseUrl)).id, 'qwen-audio-3.1-asr-flash');
    assert.equal(stt.sttRuntimeCapabilities({...preset, model:id, baseUrl}).transcriptDelivery, 'finalOnly');
    assert.equal(stt.sttHasNativeDiarization({...preset, model:id, baseUrl}), false);
  }
  for (const baseUrl of [preset.baseUrl, `https://work.us-east-1.maas.aliyuncs.com${path}`, `https://trial.cn-beijing.maas.aliyuncs.com${path}`,
    `http://work.cn-beijing.maas.aliyuncs.com${path}`, `https://work.cn-beijing.maas.aliyuncs.com${path}?foo=bar`, 'https://work.cn-beijing.maas.aliyuncs.com/api-ws/v1/inference']) {
    assert.ok(!stt.sttModelsForEndpoint(preset, baseUrl).some(m => m.id === id));
  }
  assert.ok(stt.sttModelsForEndpoint(preset, 'https://private.example/generation').some(m => m.id === id));
});

test('Alibaba March shutdown notices retain explicit saved STT and synthesis routes without a silent fallback', () => {
  for (const [presetId, modelId] of [
    ['alibaba-qwen-asr', 'qwen3-asr-flash'],
    ['alibaba-qwen-realtime', 'qwen3-asr-flash-realtime'],
  ]) {
    const preset = stt.STT_PROVIDER_PRESETS.find(item => item.id === presetId);
    const model = stt.sttModelsForEndpoint(preset, preset.baseUrl).find(item => item.id === modelId);
    assert.equal(model.descriptor.lifecycle, 'deprecated');
    assert.equal(model.descriptor.deprecationDate, '2027-03-01');
    assert.equal(stt.defaultSttItem(preset.models), null);
    assert.equal(stt.retiredSttModel({...preset, model: modelId}), false);
    assert.deepEqual(stt.sttRuntimeCapabilities({...preset, model: modelId}), preset.transcription);
  }
  const cosy = tts.TTS_PROVIDER_PRESETS.find(item => item.id === 'dashscope-cosyvoice');
  const model = cosy.models.find(item => item.id === 'cosyvoice-v3-plus');
  assert.deepEqual([model.descriptor.lifecycle, model.descriptor.deprecationDate], ['deprecated', '2027-03-01']);
  assert.equal(tts.defaultTtsItem(cosy.models).id, 'qwen-audio-3.1-tts-flash');
  assert.ok(tts.ttsVoiceSupportsModel(cosy.voices.find(v => v.id === 'longanyang'), model.id));
});
