import type { ProviderPreset } from './providerPresets';

// The native directory can arrive either side of the first lazy route that
// needs model metadata. Keep only its latest snapshot, including an empty one.
let latest: ProviderPreset[] | undefined;
let apply: ((presets: ProviderPreset[]) => void) | undefined;

export function publishExternalAgentPresets(presets: ProviderPreset[]) {
  latest = presets;
  apply?.(presets);
}

export function bindExternalAgentPresets(consumer: (presets: ProviderPreset[]) => void) {
  apply = consumer;
  if (latest) apply(latest);
}
