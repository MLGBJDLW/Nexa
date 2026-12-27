import { ProviderIcon } from '../../lib/providerIcons';
import { SettingsRow } from './SettingsRow';
import { useId, useState } from 'react';
import { Eye, EyeOff, Save } from 'lucide-react';
import { useTranslation } from '../../i18n';
import type { AgentConfig, AppConfig, SystemOneConfig } from '../../types/conversation';
import { changeSystemOneProvider, DEFAULT_SYSTEM_ONE_CONFIG, SYSTEM_ONE_PROVIDERS, systemOneBaseUrl, systemOneConfigured, systemOneCredential, systemOneModelRemoved } from '../../lib/systemOneProviders';
import { SharedCredentialNotice } from './SharedCredentialNotice';
import { Button } from '../ui/Button';
import { Input } from '../ui/Input';
import { CollapsiblePanel } from './SettingsSection';
import { NexaSelect } from '../ui/overlay';

interface Props {
  appConfig: AppConfig;
  agentConfigs: AgentConfig[];
  loading: boolean;
  onChange: (config: AppConfig) => void;
  onMarkDirty: () => void;
  onSave: (config?: AppConfig) => void | Promise<void>;
}

export function SystemOneSettingsPanel({ appConfig, agentConfigs, loading, onChange, onMarkDirty, onSave }: Props) {
  const { t } = useTranslation();
  const id = useId();
  const [showKey, setShowKey] = useState(false);
  const config = appConfig.systemOne ?? DEFAULT_SYSTEM_ONE_CONFIG;
  const preset = SYSTEM_ONE_PROVIDERS.find(item => item.id === config.provider);
  const models = preset?.models.filter(model => model.status !== 'removed') ?? [];
  const selected = models.find(model => model.id === config.model.trim());
  const credential = systemOneCredential(config, agentConfigs);
  const update = (patch: Partial<SystemOneConfig>) => {
    onChange({ ...appConfig, systemOne: { ...config, ...(('baseUrl' in patch || 'apiKey' in patch || 'provider' in patch) && { connectionId: null }), ...patch } });
    onMarkDirty();
  };
  return <div data-provider-category="structured-decisions" data-testid="system-one-settings">
    <CollapsiblePanel surface="structured-decisions" title={t('settings.systemOneTitle')} description={t('settings.systemOneDescription')} defaultOpen={false} testId="system-one-settings">
      <div className="space-y-3">
        <SettingsRow label={t('settings.systemOneEnable')} htmlFor={`${id}-enabled`}>
          <input id={`${id}-enabled`} className="self-end" type="checkbox" checked={config.enabled} disabled={loading} onChange={event => update({ enabled: event.target.checked })} />
        </SettingsRow>
        <p className="text-xs leading-5 text-text-tertiary">{t('settings.systemOnePrivacy')}</p>
        <div className="space-y-1">
          <div className="space-y-1.5">
            <SettingsRow label={t('settings.systemOneProvider')} htmlFor={`${id}-provider`}>
              <div className="flex min-w-0 items-center gap-1.5">
                <ProviderIcon provider={config.provider} providerId={preset?.id} baseUrl={preset?.baseUrl} size="xs"/>
                <NexaSelect aria-label={t('settings.systemOneProvider')} id={`${id}-provider`} value={config.provider} disabled={loading} className="w-full rounded-md border border-border bg-surface-1 px-3 py-2 text-sm text-text-primary" onChange={event => {
                  const next = changeSystemOneProvider(config, event.target.value, agentConfigs);
                  setShowKey(false);
                  onChange({ ...appConfig, systemOne: next }); onMarkDirty();
                }}>
                  {!preset && <option value={config.provider}>{config.provider}</option>}
                  {SYSTEM_ONE_PROVIDERS.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
                </NexaSelect>
              </div>
            </SettingsRow>
          </div>
          <div className="space-y-1.5">
            <SettingsRow label={t('settings.model')} htmlFor={`${id}-model`}>
              {preset?.requiresListedModel ? (
                <NexaSelect aria-label={t('settings.model')} id={`${id}-model`} value={config.model.trim()} disabled={loading}
                  className="w-full rounded-md border border-border bg-surface-1 px-3 py-2 text-sm text-text-primary"
                  onChange={event => update({ model: event.target.value })}>
                  {!models.some(model => model.id === config.model.trim()) &&
                    <option disabled value={config.model.trim()}>{config.model.trim() || t('settings.selectModel')}</option>}
                  {models.map(model => <option key={model.id} value={model.id}>{model.name}</option>)}
                </NexaSelect>
              ) : (
                <Input aria-label={t('settings.model')} id={`${id}-model`} placeholder={t('settings.selectModel')} value={config.model} list={`${id}-models`} disabled={loading} onChange={event => update({ model: event.target.value })} />
              )}
            </SettingsRow>
            {!preset?.requiresListedModel && <datalist id={`${id}-models`}>{models.map(model => <option key={model.id} value={model.id}>{model.name}</option>)}</datalist>}
            {systemOneModelRemoved(config.provider, config.model) && <p role="status" className="text-xs text-warning">{t('settings.retiredModelSelection', { model: config.model })}</p>}
            {selected?.status === 'deprecated' && <p role="status" className="text-xs text-warning">
              {t('settings.modelStatus.deprecated')}{'deprecationDate' in selected && selected.deprecationDate && ` · ${selected.deprecationDate}`}
            </p>}
          </div>
        </div>
        <div className="space-y-1.5">
          <SettingsRow label={t('settings.apiKey')}><div className="flex gap-2">
              <Input aria-label={t('settings.apiKey')} id={`${id}-key`} type={showKey ? 'text' : 'password'} value={config.apiKey} disabled={loading} autoComplete="off" onChange={event => update({ apiKey: event.target.value })} />
              <Button variant="ghost" iconOnly aria-label={t(showKey ? 'settings.systemOneHideKey' : 'settings.systemOneShowKey')} onClick={() => setShowKey(!showKey)} icon={showKey ? <EyeOff size={16} /> : <Eye size={16} />} />
            </div></SettingsRow>
          <SharedCredentialNotice source={credential} hasOwnKey={Boolean(config.apiKey.trim())}
            onApply={() => update({ apiKey: credential?.apiKey ?? '' })} onReset={() => update({ apiKey: '' })} />
        </div>
        {preset && <div className="space-y-1.5">
          <SettingsRow label={t('settings.systemOneEndpoint')} htmlFor={`${id}-url`}>
            <Input aria-label={t('settings.systemOneEndpoint')} id={`${id}-url`} value={config.baseUrl ?? preset.baseUrl} placeholder={preset.baseUrlPlaceholder ?? preset.baseUrl} disabled={loading}
              onChange={event => {
                const baseUrl = event.target.value || null;
                const previous = systemOneBaseUrl(config);
                update({ baseUrl, apiKey: previous && previous !== systemOneBaseUrl({ ...config, baseUrl }) ? '' : config.apiKey });
              }} />
          </SettingsRow>
        </div>}
        <p className="text-xs leading-5 text-text-tertiary">{t('settings.systemOneAccess')}</p>
        <div data-settings-actions className="flex flex-wrap items-center justify-between gap-3">
          {preset && <a className="text-xs text-accent underline" href={preset.documentationRef} target="_blank" rel="noreferrer">{t('settings.systemOneDocs')}</a>}
          <Button icon={<Save size={14} />} disabled={loading || (config.enabled && !systemOneConfigured(config, Boolean(credential)))} onClick={() => void onSave({ ...appConfig, systemOne: config })}>{t('common.save')}</Button>
        </div>
      </div>
    </CollapsiblePanel>
  </div>;
}
