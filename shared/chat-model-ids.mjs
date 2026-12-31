import dedicatedIds from './dedicated-model-ids.mjs';
import patterns from './dedicated-model-id-patterns.json' with { type: 'json' };

const dedicatedFamily = new RegExp(patterns.join('|'), 'i');

/** Providers with ID-only discovery need the operation catalogs to distinguish
 * speech, image and other dedicated models from conversational models. */
export function isChatModelId(value, presetId) {
  const id = value.trim().toLowerCase().replace(/^models\//, '');
  // Vercel publishes asynchronous submissions as language models. A private
  // server can use the same suffix for a synchronous deployment.
  if (presetId === 'vercel-ai-gateway' && id.endsWith('-batch')) return false;
  if (!id || dedicatedFamily.test(id)) return false;
  return !dedicatedIds.has(id);
}
