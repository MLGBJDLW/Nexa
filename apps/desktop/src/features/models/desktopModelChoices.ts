import { invoke } from '@tauri-apps/api/core';
import { cachedModelChoices } from './modelChoices';
import { onRuntimeCatalogInvalidated } from '../../lib/subscriptionModelCatalog';

export const desktopModelChoices = cachedModelChoices((connectionId, probe) =>
  invoke('model_choices_cmd', {connectionId, model: probe?.model}));

onRuntimeCatalogInvalidated(desktopModelChoices.invalidate);

export function isSubscriptionProvider(provider: string) {
  return provider === 'github_copilot' || provider === 'openai_codex';
}

/** Only an actual account inventory can revoke a saved native choice.
 * Checking a saved team must not start sessions for unrelated accounts. */
export function subscriptionModelUnavailable(route: { connectionId: string; provider: string; model: string }) {
  if (!isSubscriptionProvider(route.provider)) return false;
  const catalog = desktopModelChoices.peek(route.connectionId);
  return !!catalog?.discoverySucceeded && !catalog.models.some(row => row.id === route.model && row.available !== false);
}
