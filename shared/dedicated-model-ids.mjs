import duplex from './duplex-provider-presets.json' with { type: 'json' };
import text from './provider-presets.json' with { type: 'json' };
import image from './image-provider-presets.json' with { type: 'json' };
import embedding from './embedding-provider-presets.json' with { type: 'json' };
import stt from './stt-provider-presets.json' with { type: 'json' };
import tts from './tts-provider-presets.json' with { type: 'json' };
import decisions from './system-one-provider-presets.json' with { type: 'json' };
import video from './video-provider-presets.json' with { type: 'json' };

const dedicatedIds = new Set();
for (const preset of [...image, ...embedding, ...stt, ...tts, ...decisions, ...video]) {
  for (const model of preset.models) {
    for (const key of [model.id ?? model.modelId, ...(model.aliases ?? [])]) dedicatedIds.add(key.toLowerCase());
  }
}
for (const route of duplex.protocols) {
  for (const key of [...route.models.map(model=>model.id),route.translator,route.serviceModel]) {
    if (key) dedicatedIds.add(key.toLowerCase());
  }
}
// A model can independently implement both chat and a specialized API.
for (const preset of text) {
  for (const model of preset.models) {
    for (const key of [model.id, ...(model.aliases ?? [])]) dedicatedIds.delete(key.toLowerCase());
  }
}

export default dedicatedIds;
