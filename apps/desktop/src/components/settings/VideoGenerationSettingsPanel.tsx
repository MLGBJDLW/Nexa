import { ProviderIcon } from '../../lib/providerIcons';
import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Film } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { Button } from '../ui/Button';
import { Input } from '../ui/Input';
import { NexaSelect } from '../ui/overlay';
import { settingsSelectClass } from './SettingsRow';

interface Preset {
  providerId: string;
  models: { modelId: string; displayName: string }[];
}

interface Settings {
  providerId: string;
  models: Record<string, string>;
  accounts: Record<string, { connectionId?: string | null; hasKey: boolean }>;
  connections: { id: string; name: string; providerId: string }[];
  presets: Preset[];
}

const providerNames: Record<string, string> = {
  openrouter: 'OpenRouter',
  bytedance: 'Volcengine Ark (Beijing)',
  minimax: 'MiniMax',
  runway: 'Runway',
};

export function VideoGenerationSettingsPanel() {
  const { t } = useTranslation();
  const [settings, setSettings] = useState<Settings>();
  const [provider, setProvider] = useState('');
  const [model, setModel] = useState('');
  const [connection, setConnection] = useState('');
  const [key, setKey] = useState('');
  const [clearKey, setClearKey] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [saved, setSaved] = useState(false);

  useEffect(() => {
    let active = true;
    invoke<Settings>('get_video_generation_settings_cmd')
      .then(value => {
        if (!active) return;
        setSettings(value);
        setProvider(value.providerId);
        setModel(value.models[value.providerId] ?? '');
        setConnection(value.accounts[value.providerId]?.connectionId ?? '');
      })
      .catch(reason => { if (active) setError(String(reason)); });
    return () => { active = false; };
  }, []);

  const presets = settings?.presets ?? [];
  const providers = [...new Set(presets.map(p => p.providerId))];
  const models = presets.filter(p => p.providerId === provider).flatMap(p => p.models);
  const connections = settings?.connections.filter(c => c.providerId === provider) ?? [];
  // Only a new route has no selection. A missing saved ID must stay visible
  // until the user explicitly changes it, including a revoked account.
  const chosen = model || models[0]?.modelId || '';
  const missingProvider = !providers.includes(provider);
  const missingModel = !models.some(m => m.modelId === chosen);
  const missingConnection = Boolean(connection && !connections.some(c => c.id === connection));
  const unavailable = missingProvider || missingModel || missingConnection;
  const hasKey = settings?.accounts[provider]?.hasKey;

  function chooseProvider(id: string) {
    setProvider(id);
    setModel(settings?.models[id] ?? '');
    setConnection(settings?.accounts[id]?.connectionId ?? '');
    setKey('');
    setClearKey(false);
    setSaved(false);
    setError('');
  }

  async function save() {
    if (unavailable || saving) return;
    setSaving(true);
    setSaved(false);
    setError('');
    try {
      const apiKey = clearKey ? '' : key.trim() || null;
      const value = await invoke<Settings>('save_video_generation_settings_cmd', {
        input: {
          providerId: provider,
          modelId: chosen,
          connectionId: connection || null,
          apiKey: connection ? null : apiKey,
        },
      });
      setSettings(value);
      setKey('');
      setClearKey(false);
      setSaved(true);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setSaving(false);
    }
  }

  return (
    <fieldset disabled={saving} className="space-y-3 rounded-xl border border-border p-4" data-provider-category="video-generation">
      <legend className="px-1 text-sm font-semibold">
        <Film size={15} className="mr-2 inline text-accent" />{t('settings.videoGeneration')}
      </legend>
      {settings && (
        <>
          <div className="grid min-w-0 gap-3 sm:grid-cols-2">
            <label className="min-w-0 space-y-1 text-xs">
              <span className="inline-flex items-center gap-1.5"><ProviderIcon provider={provider} size="xs"/>{t('settings.provider')}</span>
              <NexaSelect className={settingsSelectClass} value={provider} onChange={e => chooseProvider(e.target.value)}>
                {missingProvider && <option disabled value={provider}>{provider}</option>}
                {providers.map(id => <option key={id} value={id}>{providerNames[id] ?? id}</option>)}
              </NexaSelect>
            </label>
            <label className="min-w-0 space-y-1 text-xs">
              {t('settings.model')}
              <NexaSelect className={settingsSelectClass} value={chosen} onChange={e => {
                setModel(e.target.value);
                setSaved(false);
              }}>
                {missingModel && <option disabled value={chosen}>{chosen || t('settings.selectModel')}</option>}
                {models.map(m => <option key={m.modelId} value={m.modelId}>{m.displayName}</option>)}
              </NexaSelect>
            </label>
          </div>
          <label className="block space-y-1 text-xs">
            {t('settings.videoAccount')}
            <NexaSelect className={settingsSelectClass} value={connection} onChange={e => {
              setConnection(e.target.value);
              setKey('');
              setClearKey(false);
              setSaved(false);
            }}>
              <option value="">{t('settings.videoIndependentKey')}</option>
              {missingConnection && <option disabled value={connection}>{t('settings.modelCredentialUnavailable')}</option>}
              {connections.map(c => (
                <option key={c.id} value={c.id}>{c.name}</option>
              ))}
            </NexaSelect>
          </label>
          {!connection && (
            <label className="block space-y-1 text-xs">
              {t('settings.apiKey')}
              <Input type="password" autoComplete="new-password" value={key} placeholder={hasKey && !clearKey ? '••••••••' : ''} onChange={e => {
                setKey(e.target.value);
                setClearKey(false);
                setSaved(false);
              }} />
            </label>
          )}
          {unavailable && <p role="status" className="text-xs text-warning">{t('settings.videoRouteUnavailable')}</p>}
          <div className="flex flex-wrap items-center gap-2">
            <Button type="button" size="sm" disabled={unavailable} onClick={save}>{t('common.save')}</Button>
            {!connection && hasKey && !clearKey && (
              <Button type="button" size="sm" variant="ghost" onClick={() => {
                setKey('');
                setClearKey(true);
                setSaved(false);
              }}>
                {t('settings.videoRemoveKey')}
              </Button>
            )}
            {saved && <span role="status" className="text-xs text-text-secondary">{t('settings.videoSettingsSaved')}</span>}
          </div>
        </>
      )}
      {error && <p role="alert" className="break-words text-xs text-danger">{error}</p>}
    </fieldset>
  );
}
