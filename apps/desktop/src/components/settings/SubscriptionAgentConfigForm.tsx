import { useCallback, useState, useSyncExternalStore } from 'react';
import { useTranslation } from '../../i18n';
import * as api from '../../lib/api';
import type { ProviderPreset } from '../../lib/providerPresets';
import type { AgentConfig, SaveAgentConfigInput } from '../../types/conversation';
import { SubscriptionAccountsPanel } from './SubscriptionAccountsPanel';
import { Button } from '../ui/Button';
import { runtimeAgentConfig } from '../../lib/runtimeAgentConfig';
import { getSubscriptionCatalogs, subscribeSubscriptionCatalogs } from '../../lib/subscriptionModelCatalog';

export function SubscriptionAgentConfigForm({ preset, config, onSave, onCancel, isSaving, onDirtyChange }: {
  preset: ProviderPreset; config?: AgentConfig; onSave: (input: SaveAgentConfigInput) => Promise<void>;
  onCancel: () => void; isSaving: boolean; onDirtyChange: (dirty: boolean) => void;
}) {
  const { t } = useTranslation();
  const [name, setName] = useState(config?.name ?? preset.name);
  const [signedIn, setSignedIn] = useState(false);
  const catalog = useSyncExternalStore(subscribeSubscriptionCatalogs, () => getSubscriptionCatalogs()[preset.provider]);
  const model = config?.model || catalog?.models?.[0]?.id || '';
  const [error, setError] = useState<string | null>(null);
  const refresh = useCallback((force = false) => {
    setError(null);
    // Model failures are reported by the shared catalog. Account transitions
    // invalidate that state, including probes still owned by an old login.
    void api.listSubscriptionModels(preset.provider, force).catch(() => {});
  }, [preset.provider]);
  const accountRead = useCallback((connected: boolean) => {
    setSignedIn(connected);
    if (connected) refresh();
  }, [refresh]);
  // Renaming an enrolled account does not select a model or start inference.
  // Retain its exact selection even if the catalog is unavailable or retired it.
  const preservesSavedSelection = config?.provider === preset.provider
    && config?.model === model && !!model.trim();
  const canSave = !!name.trim() && !isSaving
    && (preservesSavedSelection || (signedIn && !!model && !catalog?.loading && !catalog?.error));
  const catalogError = signedIn && (catalog?.error
    || (!catalog?.loading && !model && t('settings.modelCatalogEmpty')));
  const save = async () => {
    if (!canSave) return;
    setError(null);
    try { await onSave(runtimeAgentConfig(preset.provider, name, model, config)); } catch (error) { setError(String(error)); }
  };
  return <div className="space-y-4" data-testid="subscription-agent-form">
    <SubscriptionAccountsPanel runtime={preset.runtime === 'codex' ? 'codex' : 'copilot'} onAccountRead={accountRead} />
    <label className="block text-sm text-text-secondary">{t('settings.providerName')}
      <input className="mt-1 w-full rounded-md border border-border bg-surface-2 p-2 text-text-primary" value={name}
        onChange={event => { setName(event.target.value); onDirtyChange(true); }} />
    </label>
    <p className="text-sm text-text-secondary">{t('settings.subscriptionModelsInChat')}</p>
    {(error || catalogError) && <p role="alert" className="text-sm text-danger">{error || catalogError}</p>}
    <div data-settings-actions className="flex gap-2">
      <Button variant="secondary" disabled={!signedIn} loading={catalog?.loading} onClick={() => refresh(true)}>{t('settings.refreshModelCatalog')}</Button>
      <Button loading={isSaving} disabled={!canSave} onClick={() => void save()}>{t('common.save')}</Button>
      <Button variant="secondary" onClick={onCancel}>{t('common.cancel')}</Button>
    </div>
  </div>;
}
