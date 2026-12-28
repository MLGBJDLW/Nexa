import { NativeError, nativeErrorDetail } from '../../desktop/src/features/remote/nativeError';
import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { WebSearchSettingsPanel } from '../../desktop/src/components/settings/WebSearchSettingsPanel';
import type { AppConfig, WebSearchConfig, WebSearchProviderStatus } from '../../desktop/src/types/conversation';
import { useTranslation } from '../../desktop/src/i18n';
import type { PhoneConnection } from './MobileApp';
const status = (webSearch: WebSearchConfig) => invoke<WebSearchProviderStatus[]>('mobile_web_settings', { action: 'status', webSearch });
export function PhoneWebSettings({ connections = [] }: { connections?: PhoneConnection[] }) {
  const { t } = useTranslation();
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [busy, setBusy] = useState(false);
  const [accountId, setAccountId] = useState('');
  const [error, setError] = useState('');
  useEffect(() => {
    let active = true;
    let sequence = 0;
    const imported = new Set<string>();
    const refresh = async (slots?: string[]) => {
      for (const slot of slots ?? []) imported.add(slot);
      const request = ++sequence;
      try {
        const value = await invoke<AppConfig>('mobile_web_settings', {action:'read'});
        if (!active || request !== sequence) return;
        const changed = new Set(imported);
        imported.clear();
        setConfig(current => {
          if (!changed.size || !current?.webSearch || !value.webSearch) return value;
          const received = value.webSearch.customProviders.filter(row => changed.has(row.preset));
          const existing = current.webSearch.customProviders;
          const merged = existing.map(row => received.find(item => item.preset === row.preset) ?? row);
          merged.push(...received.filter(item => !existing.some(row => row.preset === item.preset)));
          return {...current, webSearch:{...current.webSearch, customProviders:merged}};
        });
      } catch (error) { if (active) setError(nativeErrorDetail(error)); }
    };
    void refresh();
    let stop: (()=>void) | undefined;
    void listen<{serviceAccounts?:string[]}>('mobile:connections', ({payload}) => {
      const slots = payload.serviceAccounts?.filter(slot=>slot!=='dictation' && slot!=='readAloud');
      if (slots?.length) void refresh(slots);
    }).then(off => { if (active) stop=off; else off(); }).catch(()=>{});
    return () => { active=false; stop?.(); };
  }, []);
  async function save() {
    if (!config || busy) return;
    const submitted = config;
    setBusy(true); setError('');
    try {
      const saved = await invoke<AppConfig>('mobile_web_settings', { action: 'save', webSearch: submitted.webSearch });
      setConfig(current => current === submitted ? saved : current);
    }
    catch (error) { setError(nativeErrorDetail(error)); }
    finally { setBusy(false); }
  }
  const deepseek = connections.filter(connection => connection.supportsDeepseekSearch);
  const web = config?.webSearch;
  const source = web?.customProviders.find(row => row.preset === 'deepseek');
  const account = deepseek.find(row => row.id === accountId)
    ?? deepseek.find(row => row.id === source?.connectionId) ?? deepseek[0];
  const linked = source?.enabled && source.connectionId === account?.id &&
    web?.executionMode === 'nexaRouter' && web.providerMode === 'custom_first';
  async function useConnection(connectionId: string) {
    if (!config || busy) return;
    const submitted = config;
    setBusy(true); setError('');
    try {
      const saved = await invoke<AppConfig>('mobile_web_settings', { action: 'use_deepseek', connectionId, webSearch: submitted.webSearch });
      setConfig(current => current === submitted ? saved : current);
    } catch (error) { setError(nativeErrorDetail(error)); } finally { setBusy(false); }
  }
  return <section className="mobile-settings-section mobile-web-settings">{error && <div role="alert" className="mobile-error"><NativeError detail={error}/></div>}
    {account && config && <div className="mobile-settings-form">
      <label>{t('settings.webSearchCustomProvider.deepseek')}
        {deepseek.length > 1 && <select value={account.id} disabled={busy}
          onChange={event => setAccountId(event.target.value)}>
          {deepseek.map(row => <option key={row.id} value={row.id}>
            {row.name} · {row.model}{deepseek.some(other => other !== row && other.name === row.name && other.model === row.model) && ' · ' + row.id.slice(-6)}
          </option>)}
        </select>}
      </label>
      <p className="mobile-section-hint">{t('remote.mobileDeepseekConnectionHint')}</p>
      {linked ? <p role="status">{account.name} · {t('providers.capabilityLinked')}</p>
        : <button type="button" disabled={busy} onClick={() => void useConnection(account.id)}>
            {t('remote.mobileDeepseekConnection', { name: account.name })}
          </button>}
    </div>}
    {config && <WebSearchSettingsPanel mobile accounts={connections} appConfig={config} loading={busy} onChange={setConfig} onMarkDirty={() => {}} onSave={() => void save()} getStatus={status}/>}</section>;
}
