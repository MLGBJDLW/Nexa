import assert from 'node:assert/strict';
import test from 'node:test';
import images from '../../../shared/image-provider-presets.json' with {type:'json'};
import videos from '../../../shared/video-provider-presets.json' with {type:'json'};
import embeddings from '../../../shared/embedding-provider-presets.json' with {type:'json'};
import runway from '../../../crates/core/src/media_generation/adapters/fixtures/runway-video-contracts.json' with {type:'json'};

test('MiniMax 1080p duration and prices apply only to H3 Max variants',()=>{
  const family=videos.find(p=>p.id==='minimax-global').models;
  for(const model of family) {
    const max=model.modelId==='MiniMax-H3-Max';
    const turbo=model.modelId==='MiniMax-H3-Max-Turbo';
    for(const operation of model.operationCapabilities) {
      const hd=operation.durationOptions.filter(o=>o.resolution==='1080P');
      assert.equal(hd.length,Number(max||turbo),model.modelId);
      if(hd.length) assert.deepEqual([hd[0].minDurationSeconds,hd[0].maxDurationSeconds],[5,15]);
    }
    if(!max&&!turbo) continue;
    const rate=tiers=>tiers.filter(t=>t.resolution==='1080P').map(t=>t.microsPerSecond);
    assert.deepEqual(rate(model.pricing.tiers),[max?160000:80000]);
    assert.deepEqual(rate(model.pricing.inputVideoTiers),[max?143000:120000]);
  }
});

test('Runway Muse uses the published reference arrays and limits, with no audio toggle',()=>{
  const model=videos.find(p=>p.id==='runway-global').models.find(m=>m.modelId==='muse_video_2');
  const contract=runway.contracts.find(c=>c.model===model.modelId && c.path==='/v1/text_to_video');
  const [op]=model.operationCapabilities;
  const wire=op.wireContract;
  assert.equal(op.supportsAudio,false);
  assert.deepEqual(op.inputRoles,['reference_image','reference_video','reference_audio']);
  assert.equal(wire.maxReferenceVideos,contract.fields.referenceVideos.maxItems);
  assert.equal(wire.maxReferenceAudio,contract.fields.referenceAudio.maxItems);
  assert.deepEqual(wire.videoDurationRangeMs,[4000,30000]);
  assert.equal(wire.maxTotalVideoMs,30000);
  assert.ok(wire.audioMediaTypes.includes('audio/mpeg')&&!wire.audioMediaTypes.includes('audio/flac'));
  assert.equal(model.pricing.microsPerSecond,80000);
});

test('short-context embedding limits and model-specific image options are isolated',()=>{
  const cohere=embeddings.find(p=>p.id==='cohere').models;
  for(const model of cohere) {
    if(model.id.includes('v3.0')) assert.equal(model.effectiveInputTokens,512);
    else assert.equal(model.contextTokens,128000);
  }
  const meta=images.find(p=>p.id==='meta-model-api');
  assert.equal(meta.models.find(m=>m.recommended).id,'muse-image-1.0');
  assert.ok(!meta.sizeOptions.some(s=>s.value==='1920x1080'));
  assert.ok(meta.models.find(m=>m.id==='muse-image-2.0').sizeOptions.some(s=>s.value==='1920x1080'));
  const google=images.find(p=>p.id==='google-gemini').models;
  const legacy=google.find(m=>m.id==='gemini-2.5-flash-image');
  assert.equal(legacy.deprecationDate,'2027-03-15');
  assert.equal(legacy.replacementModelId,'gemini-3.1-flash-lite-image');
  assert.equal(google.find(m=>m.recommended).id,'gemini-nano-banana-2.1');
});

test('OpenRouter December preview removals leave native Gemini and non-preview IDs alone',()=>{
  const router=images.find(p=>p.id==='openrouter-images').models;
  const native=images.find(p=>p.id==='google-gemini').models;
  for(const id of ['gemini-3.1-flash-image','gemini-3-pro-image']) {
    const preview=router.find(m=>m.id==='google/'+id+'-preview');
    assert.equal(preview.status,'removed');
    assert.equal(preview.deprecationDate,'2026-12-28');
    assert.equal(preview.replacementModelId,undefined);
    assert.equal(preview.recommended,false);
    assert.notEqual(router.find(m=>m.id==='google/'+id).status,'removed');
    assert.notEqual(native.find(m=>m.id===id).status,'removed');
  }
});
