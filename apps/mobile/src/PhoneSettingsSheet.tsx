import { NativeError, nativeErrorDetail } from '../../desktop/src/features/remote/nativeError';
import { ServiceAccountSharing } from '../../desktop/src/features/remote/ServiceAccountSharing';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { MotionPreferenceField } from '../../desktop/src/components/settings/MotionPreferenceField';
import { Activity, AudioLines, Bot, Check, ChevronRight, HardDrive, Languages, Loader2, Mic, Plug, Plus, RefreshCw, Search, ShieldCheck, X, Globe } from 'lucide-react';
import '../../desktop/src/features/remote/mobileTabs.css';
import { useTranslation } from '../../desktop/src/i18n';
import { findProviderPreset, PROVIDER_PRESETS, removedProviderModel, type ProviderPreset } from '../../desktop/src/lib/providerPresets';
import { ContextPolicyPopover } from '../../desktop/src/components/chat/ContextPolicyPopover';
import { usesDiscoveredReasoning } from '../../desktop/src/lib/reasoningControls';
import type { ModelContextPolicy, ModelContextPolicySnapshot } from '../../desktop/src/lib/api';
import { hasVisibleContributorDisclosure, selectImplicitDefault } from '../../desktop/src/lib/modelCatalog';
import { MobileDialog } from '../../desktop/src/features/remote/MobileChatShell';
import { ProviderIcon } from '../../desktop/src/lib/providerIcons';
import { NexaCombobox } from '../../desktop/src/components/ui/overlay/Combobox';
import type { ConnectionSyncSummary, MobileState, PhoneConnection, PhoneSettingsGroup } from './MobileApp';
import { hostLabel, local, setPhoneDefault, type NativeHost } from './nativeClient';
import { PhoneCapabilityLink } from './PhoneCapabilityLink';
import { PhoneWebSettings } from './PhoneWebSettings';
import { DuplexModelSetup } from '../../desktop/src/features/live/DuplexModelSetup';
import { defaultDuplexSelection, duplexProviders, legacyDuplexPreference, type DuplexSelection } from '../../desktop/src/features/live/duplexPreference';
import type { LiveConnection, LiveProtocol } from '../../desktop/src/features/live/liveTransport';
import { phoneDuplexScope } from './localLiveTransport';
import { PhoneSpeechSettings } from './PhoneSpeechSettings';
import { StorageUsageCard } from '../../desktop/src/components/settings/StorageUsageCard';
import { ComputerUseModePicker } from '../../desktop/src/components/settings/ComputerUseModePicker';
import { ComputerUseGlyph } from '../../desktop/src/components/ComputerUseGlyph';
import type { StorageService } from '../../desktop/src/lib/api';

const phoneStorage: StorageService = {
  protect: allowed => invoke('mobile_storage', {action:'protect',allowed}),
  optimize: () => invoke('mobile_storage', { action: 'optimize' }),
  setReportAccess: allowed => invoke('mobile_storage', { action: 'access', allowed }),
  usage: () => invoke('mobile_storage', { action: 'usage' }),
  page: (scope, cursor) => invoke('mobile_storage', { action: 'page', scope, cursor }),
  archive: ids => invoke('mobile_storage', { action: 'archive', ids }),
  remove: ids => invoke('mobile_storage', { action: 'remove', ids }),
};

function PhoneStorageSettings() {
  const { t } = useTranslation();
  const [locations, setLocations] = useState<{data: string; cache: string} | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    let active = true;
    void invoke<{data: string; cache: string}>('mobile_storage', { action: 'locations' })
      .then(value => { if (active) setLocations(value); })
      .catch(error => { if (active) setError(nativeErrorDetail(error)); });
    return () => { active = false; };
  }, []);
  return <><StorageUsageCard mobile service={phoneStorage}/>
    <section className="mobile-settings-section"><h3>{t('settings.storageSection')}</h3>
      {error && <div role="status" className="mobile-error"><NativeError detail={error}/></div>}
      {locations && <dl className="text-xs break-all"><dt>{t('settings.storageInternalState')}</dt><dd className="py-2 font-mono">{locations.data}</dd><dt>{t('settings.storageRuntime')}</dt><dd className="py-2 font-mono">{locations.cache}</dd></dl>}
    </section></>;
}

const defaultExpandedGroups = { connections: true, storage: true };
const groupIcons = {
  computer: ComputerUseGlyph,
  connections: Plug, sync: RefreshCw, permissions: ShieldCheck, duplex: AudioLines,
  speech: Mic, web: Globe, agent: Bot, storage: HardDrive, motion: Activity, language: Languages,
};
const presets = PROVIDER_PRESETS.filter(preset => !preset.runtime && (preset.requiresApiKey || usesDiscoveredReasoning(preset.provider)) && !['bedrock','vertex','github_copilot_api'].includes(preset.provider));
const phoneContextPolicy = {
  getModelContextPolicy: (connectionId: string, model: string) => local<ModelContextPolicySnapshot>('modelContextPolicy', { connectionId, model }),
  saveModelContextPolicy: (connectionId: string, model: string, policy: ModelContextPolicy) => local<ModelContextPolicySnapshot>('modelContextPolicy', { connectionId, model, policy }),
};
type PhonePreset = Pick<ProviderPreset, 'id' | 'name' | 'provider' | 'baseUrl' | 'models' | 'retired'>;
function presetFor(record?: PhoneConnection): PhonePreset {
  if (!record) return presets.find(preset => preset.id === 'openai')!;
  const matched = findProviderPreset(record);
  if (matched && matched.provider === record.provider && presets.includes(matched)) return matched;
  // Keep the account's actual adapter and endpoint when an older or synced
  // connection has no equivalent in this phone's new-provider picker.
  return { id: `saved:${record.id}`, name: record.provider, provider: record.provider, baseUrl: record.baseUrl ?? '', models: [] };
}

function SettingsSearch({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  const { t } = useTranslation();
  const field = useRef<HTMLInputElement>(null);
  const [scrolled, setScrolled] = useState(false);
  // Keep a live filter visible and editable even when matching settings
  // expand and the keyboard moves the sheet.
  const compact = scrolled && !value;
  const scrollWhileEditing = useRef(false);
  useEffect(() => {
    const sheet = field.current?.closest('dialog');
    if (!sheet) return;
    let anchor = sheet.scrollTop;
    const allowGesture = () => { scrollWhileEditing.current = true; };
    const outsideField = (event: PointerEvent) => {
      if (!(event.target as Element).closest('.mobile-settings-search')) allowGesture();
    };
    const keyScroll = (event: KeyboardEvent) => {
      if (event.key === 'PageDown' || event.key === 'PageUp') allowGesture();
    };
    const onScroll = () => {
      const top = sheet.scrollTop;
      // Focusing a sticky field, opening the keyboard, and filtering results
      // can all scroll the dialog. Only a new scroll gesture may end editing.
      if (sheet.ownerDocument.activeElement === field.current && !scrollWhileEditing.current) {
        anchor = top;
        return;
      }
      if (top <= 98) setScrolled(false);
      if (top > 128 && top - anchor >= 24) {
        field.current?.blur();
        setScrolled(true);
      }
      if (top < anchor || top - anchor >= 24) anchor = top;
    };
    sheet.addEventListener('scroll', onScroll, { passive: true });
    sheet.addEventListener('wheel', allowGesture, { passive: true });
    sheet.addEventListener('touchmove', allowGesture, { passive: true });
    sheet.addEventListener('pointerdown', outsideField);
    sheet.addEventListener('keydown', keyScroll);
    return () => {
      sheet.removeEventListener('scroll', onScroll);
      sheet.removeEventListener('wheel', allowGesture);
      sheet.removeEventListener('touchmove', allowGesture);
      sheet.removeEventListener('pointerdown', outsideField);
      sheet.removeEventListener('keydown', keyScroll);
    };
  }, []);
  const focus = () => { scrollWhileEditing.current = false; setScrolled(false); field.current?.focus({ preventScroll: true }); };
  const label = t('remote.mobileSettingsSearch');
  return <div className="mobile-settings-search" data-compact={compact}>
    <button type="button" className="mobile-icon-button" aria-label={label} aria-expanded={!compact}
      tabIndex={compact ? 0 : -1} onClick={focus}><Search size={18}/></button>
    <input ref={field} type="search" aria-label={label} placeholder={label} value={value}
      tabIndex={compact ? -1 : 0} aria-hidden={compact || undefined} onFocus={() => { scrollWhileEditing.current = false; setScrolled(false); }}
      onChange={event => { scrollWhileEditing.current = false; onChange(event.target.value); }} />
    {value && !compact && <button type="button" className="mobile-icon-button" aria-label={t('common.clear')}
      onClick={() => { onChange(''); focus(); }}><X size={16}/></button>}
  </div>;
}

function PhoneDuplexSettings({ activeId, onConfigure }: { activeId?: string | null; onConfigure: (protocol: LiveProtocol) => void }) {
  const { t } = useTranslation();
  const [accounts, setAccounts] = useState<LiveConnection[]>([]);
  const [selection, setSelection] = useState(() => legacyDuplexPreference(phoneDuplexScope));
  const [loadingAccounts, setLoadingAccounts] = useState(true);
  const [error, setError] = useState('');
  const [saved, setSaved] = useState(false);
  useEffect(() => {
    let current = true;
    setLoadingAccounts(true);
    void invoke<LiveConnection[]>('mobile_live', {action:'connections', input:{}}).then(items => {
      if (current) { setAccounts(items); setError(''); }
    }).catch(cause => { if (current) setError(String(cause)); })
      .finally(() => { if (current) setLoadingAccounts(false); });
    return () => { current = false; };
  }, [activeId]);
  const save = (choice: DuplexSelection) => {
    try {
      localStorage.setItem('nexa.chat.duplex:' + phoneDuplexScope, JSON.stringify(choice));
      setSelection(choice); setSaved(true); setError('');
      window.dispatchEvent(new Event('nexa:duplex-preference-changed'));
    } catch (cause) { setError(String(cause)); }
  };
  const saveAccount = async (protocol: LiveProtocol, baseUrl: string | null, key: string) => {
    const item = await invoke<LiveConnection>('mobile_live', {action:'saveVoiceAccount', input:{protocol, baseUrl, key}});
    setAccounts(current => [...current.filter(c => c.id !== item.id), item]);
    window.dispatchEvent(new Event('nexa:duplex-preference-changed'));
    return item;
  };
  const removeAccount = async (id: string) => {
    await invoke('mobile_live', {action:'removeVoiceAccount', input:{id}});
    setAccounts(current => current.filter(c => c.id !== id));
    // Keep a saved choice unresolved until the user explicitly picks a
    // replacement. Never silently redirect the microphone to another key.
    window.dispatchEvent(new Event('nexa:duplex-preference-changed'));
  };
  return <DuplexModelSetup embedded connections={accounts} selection={selection ?? defaultDuplexSelection(accounts, activeId) ?? undefined}
    disabled={loadingAccounts} onSaveAccount={saveAccount} onRemoveAccount={removeAccount}
    onTest={choice => invoke<void>('mobile_live', {action:'testHandshake', input:choice})}
    error={error} savedNotice={saved ? t('live.duplexSaved') : undefined} onEdit={() => setSaved(false)} onUse={save} onConfigure={onConfigure}/>;
}

export default function PhoneSettingsSheet({ open, initialGroup, onOpenControl, state, host, syncBusy, syncErrors, onSync, onClose, onChanged, onForgot }: {
  open: boolean; initialGroup?: PhoneSettingsGroup; onOpenControl?:(afterEnable?:boolean)=>void; state: MobileState; host?: NativeHost; syncBusy: Record<string, boolean>; syncErrors: Record<string, string>;
  onSync: (id: string) => Promise<ConnectionSyncSummary>; onClose: () => void; onChanged: () => Promise<void>; onForgot: () => void;
}) {
  const { t, locale, setLocale, availableLocales } = useTranslation();
  const initialRecord = state.connections?.find(record => record.id === state.activeConnectionId);
  const initial = presetFor(initialRecord);
  const [selectedId, setSelectedId] = useState(initialRecord?.id ?? '');
  const [name, setName] = useState(initialRecord?.name ?? '');
  const [provider, setProvider] = useState(initial.id);
  const [model, setModel] = useState(initialRecord?.model ?? selectImplicitDefault(initial.models)?.id ?? '');
  const [probeResult, setProbeResult] = useState('');
  const [customModel, setCustomModel] = useState(false);
  const [baseUrl, setBaseUrl] = useState(initialRecord ? initialRecord.baseUrl ?? '' : initial.baseUrl);
  const [apiKey, setApiKey] = useState('');
  const [error, setError] = useState('');
  const [search, setSearch] = useState('');
  const [tab, setTab] = useState<'general' | 'data_privacy'>('general');
  const [expanded, setExpanded] = useState<Record<string, boolean>>(defaultExpandedGroups);
  const sections = useRef(new Map<string, HTMLDetailsElement>());
  const [reveal, setReveal] = useState<string>();
  const [searchCollapsed, setSearchCollapsed] = useState<Record<string, boolean>>({});
  const [editingConnection, setEditingConnection] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [savedKey, setSavedKey] = useState<{id: string; name: string} | null>(null);
  const [removeTarget, setRemoveTarget] = useState<PhoneConnection | null>(null);
  const selectedRecord = state.connections?.find(record => record.id === selectedId);
  const savedPreset = presetFor(selectedRecord);
  const defaultModel = selectedRecord?.defaultSelection?.model ?? selectedRecord?.model;
  const choices: PhonePreset[] = presets.filter(item => !item.retired || item.id === savedPreset.id);
  if (!choices.some(item => item.id === savedPreset.id)) choices.push(savedPreset);
  const preset = choices.find(item => item.id === provider) ?? savedPreset;
  const endpointPreset = findProviderPreset({ provider: preset.provider, baseUrl });
  const catalogModels = endpointPreset?.models ?? [];
  const retired = endpointPreset && removedProviderModel(endpointPreset.id, model);
  const catalogSelection = catalogModels.find(item => item.id === model || item.descriptor.aliases.includes(model));
  const modelToSave = !retired && (customModel || !catalogModels.length || catalogSelection) ? model.trim() : '';
  const savedRoute = state.connections?.find(row => row.id === selectedId && row.provider === preset.provider
    && (row.baseUrl ?? '') === baseUrl && usesDiscoveredReasoning(row.provider));
  const loadRecord = (record?: PhoneConnection, preset = presetFor(record)) => {
    setProbeResult('');
    setSelectedId(record?.id ?? ''); setName(record?.name ?? ''); setProvider(preset.id);
    setCustomModel(Boolean(record && !preset.models.some(item => item.id === record.model || item.descriptor.aliases.includes(record.model))));
    setModel(record?.model ?? selectImplicitDefault(preset.models)?.id ?? ''); setBaseUrl(record ? record.baseUrl ?? '' : preset.baseUrl); setApiKey(''); setError('');
  };
  // Preserve an in-progress form while background sync updates the library.
  useEffect(() => {
    if (open) {
      setSavedKey(null);
      loadRecord(state.connections?.find(record => record.id === state.activeConnectionId));
      setEditingConnection(null); setExpanded(initialGroup ? {[initialGroup]:true} : defaultExpandedGroups); setSearchCollapsed({}); setSearch(''); setTab('general');
      setReveal(initialGroup);
    }
  }, [open, initialGroup]);
  useEffect(() => {
    if (!open || !reveal) return;
    const frame = requestAnimationFrame(() => {
      const section = sections.current.get(reveal);
      section?.querySelector('summary')?.focus({preventScroll:true});
      section?.scrollIntoView({block:'start', behavior:'instant'});
      setReveal(undefined);
    });
    return () => cancelAnimationFrame(frame);
  }, [open, reveal]);
  const action = async (run: () => Promise<void>) => { setError(''); setBusy(true); try { await run(); await onChanged(); } catch (error) { setError(nativeErrorDetail(error)); } finally { setBusy(false); } };
  // Older Android builds report only the application-wide permission.
  const taskNotifications = state.capabilities.notifications && state.capabilities.taskNotifications !== false;
  const groups = {
    connections: [t('remote.mobileConnections'), t('settings.provider'), t('remote.model'), t('settings.apiKey'), t('settings.baseUrl'), 'LLM', ...choices.map(item => item.name), ...(state.connections ?? []).map(item => `${item.name} ${item.model}`)],
    sync: [t('remote.mobileConnectionSync'), ...state.hosts.map(hostLabel)],
    permissions: [t('remote.mobilePermissions'), t('remote.mobileNotifications'), t('remote.mobileAccessibility'), t('remote.mobileFloatingAssistant'), t('remote.mobileBatterySettings')],
    duplex: [t('live.duplexModels'), t('live.voiceSettings'), 'duplex voice 双工'],
    computer: [t('settings.computerUse'), t('settings.computerUseFast'), t('settings.computerUseStandard'), t('remote.mobileAllowComputerControl'), ...state.hosts.map(hostLabel), 'Computer Use fast screen control 电脑操作 屏幕控制'],
    speech: [t('remote.mobileSpeechSettings'), t('settings.speechToText'), t('remote.mobileSpeechOutput'), t('settings.apiKey'), 'microphone voice audio 语音 麦克风'],
    web: [t('settings.webSearchTitle'), 'search fetch DeepSeek 搜索 联网'],
    agent: [t('settings.agentBehaviorGroup'), t('settings.codeMode'), t('settings.codeModeDesc')],
    storage: [t('settings.storageSection'), t('settings.tabDataPrivacy'), t('settings.storageManageChats'), 'storage cache space 存储 缓存 空间'],
    motion: [t('settings.displayMotion'), t('settings.displayMotion.reduce'), t('settings.displayMotion.full')],
    language: [t('remote.language'), ...availableLocales.map(item => item.name)],
  };
  type GroupId = keyof typeof groups;
  const query = search.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
  const matches = (id: GroupId) => (query.length > 0 || (id === 'storage') === (tab === 'data_privacy')) && (id !== 'sync' || state.hosts.length > 0) && query.every(word => groups[id].join(' ').toLocaleLowerCase().includes(word));
  const isExpanded = (id: GroupId) => query.length ? !searchCollapsed[id] : !!expanded[id];
  const editorOpen = !selectedId || (editingConnection ?? query.length > 0);
  const group = (id: GroupId, children: ReactNode) => {
    const Icon = groupIcons[id];
    return <details className="mobile-settings-group nexa-tab-panel" hidden={!matches(id)} open={isExpanded(id)}
      ref={node => { if (node) sections.current.set(id, node); else sections.current.delete(id); }}>
      <summary onClick={event => { event.preventDefault(); (query.length ? setSearchCollapsed : setExpanded)(current => ({ ...current, [id]: !current[id] })); }}>
        <Icon size={18} aria-hidden/>
        <span>{groups[id][0]}{id === 'connections' && initialRecord && !isExpanded(id) && <small>{initialRecord.defaultSelection?.model ?? initialRecord.model}</small>}</span>
        <ChevronRight size={17} aria-hidden/>
      </summary>
      <div className="mobile-settings-group-body">{children}</div>
    </details>;
  };
  if (open && savedKey) return <PhoneCapabilityLink key={savedKey.id} {...savedKey} connections={state.connections ?? []}
    onDismiss={() => { setSavedKey(null); onClose(); }}/>;
  return <>
    <MobileDialog open={open} title={t('remote.mobileSettings')} onClose={onClose}>
      <nav className="mobile-tabs mobile-settings-tabs" aria-label={t('remote.mobileSettings')}>
        <button type="button" aria-pressed={tab === 'general'} onClick={() => { setTab('general'); setSearch(''); }}>{t('companion.general')}</button>
        <button type="button" aria-pressed={tab === 'data_privacy'} onClick={() => { setTab('data_privacy'); setSearch(''); }}>{t('settings.tabDataPrivacy')}</button>
      </nav>
      <SettingsSearch value={search} onChange={value => { setSearch(value); setSearchCollapsed({}); }}/>
      {!(Object.keys(groups) as GroupId[]).some(matches) && <p role="status" className="mobile-section-hint">{t('remote.mobileSettingsNoResults')}</p>}
      {error && <div role="alert" className="mobile-error"><NativeError detail={error}/></div>}
      {group('connections', <>
      {!!state.connections?.length && <label className="mobile-connection-picker">{t('remote.mobilePhone')} · {t('remote.newChat')}<select aria-label={t('remote.mobileConnections')} value={selectedId} disabled={busy} onChange={event => {
        const record = state.connections?.find(record => record.id === event.target.value);
        if (record) void action(async () => { await invoke('mobile_connection', { action: 'select', id: record.id }); loadRecord(record); });
      }}><option value="" disabled>{t('remote.mobileAddConnection')}</option>{state.connections.map(record => <option key={record.id} value={record.id}>{record.name} · {record.defaultSelection?.model ?? record.model}</option>)}</select></label>}
      {!editorOpen && selectedRecord && !!savedPreset.models.length && <label className="mobile-connection-picker">
        {t('settings.defaultModel')}
        <NexaCombobox ariaLabel={t('settings.defaultModel')} disabled={busy} value={defaultModel}
          placeholder={defaultModel} searchPlaceholder={t('settings.modelSearchPlaceholder')} emptyLabel={t('settings.modelSearchNoResults')}
          options={savedPreset.models.map(item => ({ value: item.id, label: item.name, description: item.id,
            keywords: item.descriptor.aliases, wrapLabel: hasVisibleContributorDisclosure(item) }))}
          onValueChange={next => {
            if (next === defaultModel) return;
            void action(async () => {
              await setPhoneDefault(selectedRecord, { model: next, reasoningEnabled: null, reasoningEffort: null, thinkingBudget: null });
              setProbeResult('');
            });
          }}/>
      </label>}
      {selectedId && <div className="mobile-connection-actions">
        <small>{state.hosts.filter(computer => state.connections?.find(item => item.id === selectedId)?.syncedWith?.includes(computer.id)).map(hostLabel).join(', ') || t('remote.mobilePhone')}</small>
        <button disabled={busy} onClick={() => void action(async () => {
          setProbeResult('');
          await invoke('mobile_connection', {action: 'test', id: selectedId});
          setProbeResult(t('settings.connectionSuccess'));
        })}>{t('settings.testConnection')}</button>
        <button className="mobile-add-connection" disabled={busy} onClick={() => { loadRecord(); setEditingConnection(true); }}><Plus size={16}/>{t('remote.mobileAddConnection')}</button>
        {probeResult && <p role="status"><Check size={16}/>{probeResult}</p>}
      </div>}
      <details className="mobile-connection-editor" open={editorOpen}>
      <summary hidden={!selectedId} onClick={event => { event.preventDefault(); setEditingConnection(!editorOpen); }}>
        {t('common.edit')}<ChevronRight size={16}/>
      </summary>
      <form className="mobile-settings-form" onSubmit={event => { event.preventDefault(); if (!modelToSave) return; void action(async () => {
        const savedId = await invoke<string>('mobile_save_settings', { settings: { connectionId: selectedId || null, providerType: preset.provider, baseUrl: baseUrl.trim() || null, model: modelToSave }, apiKey, name: name.trim() || modelToSave, createNew: !selectedId });
        setApiKey('');
        if (apiKey) { setSelectedId(savedId); setSavedKey({ id: savedId, name: name.trim() || modelToSave }); }
        else onClose();
      }); }}>
        <label>{t('settings.providerName')}<input aria-label={t('settings.providerName')} value={name} onChange={event => setName(event.target.value)} placeholder={model}/></label>
        <label>{t('settings.provider')}<NexaCombobox ariaLabel={t('settings.provider')} value={provider} disabled={busy} options={choices.map(item => ({value:item.id,label:item.name,description:item.baseUrl,keywords:[item.provider],badge:<ProviderIcon provider={item.provider} providerId={item.id} baseUrl={item.baseUrl} size="sm"/>}))} searchPlaceholder={t('settings.modelSearchPlaceholder')} emptyLabel={t('settings.modelSearchNoResults')} onValueChange={value => { const next = choices.find(item => item.id === value)!; setProvider(next.id); setBaseUrl(next.baseUrl); setModel(selectImplicitDefault(next.models)?.id ?? ''); setCustomModel(false); setApiKey(''); }}/></label>
        <label>{t('remote.model')}
          {customModel || !catalogModels.length
            ? <input aria-label={t('remote.model')} value={model} required pattern=".*\S.*" onChange={event => setModel(event.target.value)} autoCapitalize="none" spellCheck={false}/>
            : <NexaCombobox ariaLabel={t('remote.model')} disabled={busy} onValueChange={setModel}
                value={catalogSelection?.id ?? ''}
                placeholder={t('settings.selectModel')} searchPlaceholder={t('settings.modelSearchPlaceholder')} emptyLabel={t('settings.modelSearchNoResults')}
                options={catalogModels.map(item => ({ value: item.id, label: item.name, description: item.id, keywords: item.descriptor.aliases, badge: <ProviderIcon provider={preset.provider} providerId={preset.id} model={item.id} size="xs"/>, wrapLabel: hasVisibleContributorDisclosure(item) }))}/>}
        </label>
        {retired && <p className="mobile-section-hint" role="status">
          {t('settings.retiredModelSelection', { model })}
          {retired.replacementModelId && ` ${t('settings.suggestedModelReplacement', { model: retired.replacementModelId })}`}
        </p>}
        {!!catalogModels.length && <button type="button" disabled={busy} onClick={() => setCustomModel(!customModel)}>{t(customModel ? 'settings.usePresetModels' : 'settings.useCustomModel')}</button>}
        <label>{t('settings.apiKey')}<input aria-label={t('settings.apiKey')} type="password" value={apiKey} onChange={event => setApiKey(event.target.value)} placeholder={selectedId ? '••••••••' : ''} autoComplete="off"/></label>
        <details className="mobile-advanced" open={baseUrl !== preset.baseUrl || undefined}><summary>{t('remote.advancedOptions')}</summary><label>{t('settings.baseUrl')}<input aria-label={t('settings.baseUrl')} type="url" value={baseUrl} onChange={event => setBaseUrl(event.target.value)} autoCapitalize="none" spellCheck={false}/></label></details>
        <p className="mobile-section-hint">{t('remote.mobileCredentials')}</p><button className="mobile-primary" disabled={busy || !modelToSave}>{busy && <Loader2 size={16} className="animate-spin"/>}{t('common.save')}</button>
      </form>
      {savedRoute && modelToSave && <ContextPolicyPopover config={{ ...savedRoute, model: modelToSave }}
        policyApi={phoneContextPolicy} isStreaming={false} isCompacting={false} onSaved={() => {}}>
        {open => <button type="button" onClick={open}>{t('chat.contextPolicyTitle')}</button>}
      </ContextPolicyPopover>}
      {selectedId && <button className="mobile-forget" disabled={busy} onClick={() => setRemoveTarget(state.connections?.find(record => record.id === selectedId) ?? null)}>{t('remote.mobileRemoveConnection')}</button>}
      </details>
      </>)}
      {!!state.hosts.length && group('sync', <section className="mobile-settings-section"><h3>{t('remote.mobileConnectionSync')}</h3><p className="mobile-section-hint">{t('remote.mobileSyncTrustedHint')}</p>
        {state.hosts.map(computer => {
          const summary = state.connectionSync?.[computer.id];
          return <div className="mobile-sync-host" key={computer.id}><strong>{hostLabel(computer)}</strong>
            {summary && <p className="mobile-section-hint">{summary.supported ? t('remote.mobileSyncSummary', { count: summary.connections }) : t('remote.mobileSyncUnsupported')}</p>}
            {!!summary?.conflicts && <p className="mobile-section-hint">{t('remote.mobileSyncConflicts', { count: summary.conflicts })}</p>}
            {!!summary?.deviceOnly && <p className="mobile-section-hint">{t('remote.mobileSyncDeviceOnly', { count: summary.deviceOnly })}</p>}
            {syncErrors[computer.id] && <div className="mobile-error" role="status"><NativeError detail={syncErrors[computer.id]}/></div>}
            <button disabled={!!syncBusy[computer.id]} onClick={() => void action(async () => { await onSync(computer.id); })}>{syncBusy[computer.id] ? t('remote.mobileSyncing') : t('remote.mobileSyncNow')}{syncBusy[computer.id] ? <Loader2 size={16} className="animate-spin"/> : <RefreshCw size={16}/>}</button>
            {computer.device.capabilities?.includes('model-connection-sync-v1') && <ServiceAccountSharing peer={computer.id} phone/>}
          </div>;
        })}
      </section>)}
      {group('permissions', <section className="mobile-settings-section"><h3>{t('remote.mobilePermissions')}</h3><p className="mobile-section-hint">{t('remote.mobileControlHint')}</p>
        <p role="status" className="mobile-permission-status">{t(state.capabilities.accessibility ? 'remote.mobileAccessConnected' : state.capabilities.accessibilityEnabled ? 'remote.mobileAccessDisconnected' : 'remote.mobileAccessDisabled')}</p>
        <button onClick={() => void action(async () => { await invoke('mobile_permission', { permission: 'notifications' }); })}>{t('remote.mobileNotifications')}{taskNotifications ? <Check size={17}/> : <ChevronRight size={17}/>}</button>
        <button onClick={() => void action(async () => { await invoke('mobile_permission', { permission: 'accessibility' }); })}>{t('remote.mobileAccessibility')}{state.capabilities.accessibility ? <Check size={17}/> : <ChevronRight size={17}/>}</button>
        <label className="mobile-overlay-toggle"><span>{t('remote.mobileFloatingAssistant')}</span><input type="checkbox" checked={state.capabilities.assistantOverlay ?? false} disabled={busy || (!state.capabilities.accessibility && !state.capabilities.assistantOverlay)} onChange={event => { const enabled = event.target.checked; void action(async () => { await invoke('mobile_overlay', { enabled }); }); }}/></label><p className="mobile-section-hint">{t('remote.mobileFloatingAssistantHint')}</p>
        {!state.capabilities.accessibility && <div className="mobile-permission-help"><p>{t(state.capabilities.accessibilityEnabled ? 'remote.mobileReconnectAccessHint' : 'remote.mobileEnableAccessHint')}</p>{state.capabilities.restrictedSettingsMayApply && <p>{t('remote.mobileRestrictedSettingsHint')}</p>}<button onClick={() => void action(async () => { await invoke('mobile_permission', { permission: 'app_info' }); })}>{t('remote.mobileAppInfo')}<ChevronRight size={17}/></button></div>}
        <details className="mobile-permission-help"><summary>{t('remote.mobileBackgroundHelp')}</summary><p>{t('remote.mobileBackgroundHint')}</p>{/samsung/i.test(state.capabilities.manufacturer ?? '') && <p>{t('remote.mobileSamsungBatteryHint')}</p>}{/xiaomi|redmi|poco|oppo|vivo|oneplus|huawei|honor/i.test(state.capabilities.manufacturer ?? '') && <p>{t('remote.mobileVendorBatteryHint')}</p>}{state.capabilities.backgroundRestricted && <p>{t('remote.mobileBackgroundRestricted')}</p>}<button onClick={() => void action(async () => { await invoke('mobile_permission', { permission: 'battery' }); })}>{t('remote.mobileBatterySettings')}<ChevronRight size={17}/></button></details>
        <button disabled={busy} onClick={() => void action(onChanged)}>{t('remote.mobileRefreshPermissions')}<RefreshCw size={17}/></button>
      </section>)}
      {group('computer', <div className="mobile-settings-section space-y-3 py-2" data-testid="mobile-computer-use">
        <p className="mobile-section-hint">{t('remote.mobileTarget')} · <strong>{host ? hostLabel(host) : t('remote.mobilePhone')}</strong></p>
        <button type="button" onClick={() => {
          setSearch(''); setTab('general'); setExpanded({permissions:true}); setReveal('permissions');
        }}>
          <span className="flex min-w-0 flex-col items-start gap-1 py-2 text-start">
            {t('remote.mobilePermissions')}
            <small className="mobile-section-hint">{t(state.capabilities.accessibility ? 'remote.mobileAccessConnected'
              : state.capabilities.accessibilityEnabled ? 'remote.mobileAccessDisconnected' : 'remote.mobileAccessDisabled')}</small>
            {!taskNotifications && <small className="mobile-section-hint">{t('remote.mobileNotifications')} · {t('remote.disabled')}</small>}
          </span>
          <ChevronRight size={17}/>
        </button>
        {!!state.hosts.length && <div className="mobile-control-hosts">
          {state.hosts.map(computer => {
            const granted = state.capabilities.remoteControlHost === computer.id;
            const supported = computer.manifest.capabilities?.includes('phone-control-v1');
            // Missing access, an older host, or another grant prevents a new
            // connection. The current owner must always remain revocable.
            const canGrant = supported && state.capabilities.accessibility && taskNotifications && !state.capabilities.remoteControlHost;
            return <label className="mobile-overlay-toggle" key={computer.id}>
              <span className="min-w-0">
                <strong className="block text-text-primary">{hostLabel(computer)}</strong>
                {t('remote.mobileAllowComputerControl')}
                {!supported && <small className="block text-warning">{t('settings.computerUsePhoneUpdate')}</small>}
              </span>
              <input type="checkbox" checked={granted} disabled={busy || (!granted && !canGrant)}
                onChange={event => { const enabled = event.target.checked; void action(async () => {
                  await invoke('mobile_phone_control', {hostId:computer.id, enabled});
                }); }}/>
            </label>;
          })}
          <p className="mobile-section-hint">{t('remote.mobileComputerControlHint')}</p>
        </div>}
        {host && <strong className="block text-sm">{t('remote.mobilePhone')}</strong>}
        <p className="mobile-section-hint">{t('settings.computerUsePhone')}</p>
        <ComputerUseModePicker phone mode={state.computerUseMode} disabled={busy}
          onOpenFast={()=>onOpenControl?.()}
          onChange={mode => void action(async () => {
            await invoke('mobile_set_computer_use_mode', { mode });
            window.dispatchEvent(new Event('nexa:computer-use-changed'));
            if(mode==='fast' && !host)onOpenControl?.(true);
          })}/>
        {onOpenControl && (host || state.computerUseMode==='fast') && <button className="mobile-primary" type="button" disabled={busy}
          data-testid="mobile-fast-settings-open" onClick={()=>onOpenControl?.()}><ComputerUseGlyph size={18}/>{t('settings.fastOpenPhone')}</button>}
      </div>)}
      {group('duplex', open && matches('duplex') && isExpanded('duplex') && <PhoneDuplexSettings activeId={state.activeConnectionId} onConfigure={protocol => {
        loadRecord(undefined, choices.find(item => item.id === duplexProviders[protocol].preset));
        setSavedKey(null); setSearch(''); setExpanded({connections:true}); setEditingConnection(true);
      }}/>)}
      {group('speech', <PhoneSpeechSettings open={open && matches('speech') && isExpanded('speech')}/>)}
      {group('web', open && <PhoneWebSettings connections={state.connections}/>)}
      {group('agent', <section className="mobile-settings-section">
        <label className="mobile-overlay-toggle"><span>{t('settings.codeMode')}</span>
          <input type="checkbox" aria-describedby="phone-code-mode-description" checked={state.experimentalCodeMode ?? false} disabled={busy} onChange={event => {
            const enabled = event.target.checked;
            void action(async () => { await invoke('mobile_set_code_mode', { enabled }); });
          }}/>
        </label><p id="phone-code-mode-description" className="mobile-section-hint">{t('settings.codeModeDesc')}</p>
      </section>)}
      {group('storage', open && matches('storage') && isExpanded('storage') && <PhoneStorageSettings/>)}
      {group('motion', open && isExpanded('motion') && <section className="mobile-settings-section"><MotionPreferenceField mobile/></section>)}
      {group('language', <label className="mobile-language">{t('remote.language')}<select aria-label={t('remote.language')} value={locale} onChange={event => setLocale(event.target.value as typeof locale)}>{availableLocales.map(item => <option key={item.code} value={item.code}>{item.name}</option>)}</select></label>)}
      {host && <button className="mobile-forget" onClick={() => void action(async () => { await invoke('mobile_remote', { hostId: host.id, action: 'forget' }); onForgot(); onClose(); })}>{t('remote.forget')}</button>}
      <p className="mobile-version">Nexa Mobile {state.version}</p>
    </MobileDialog>
    <MobileDialog open={!!removeTarget} title={t('remote.mobileRemoveConnection')} onClose={() => setRemoveTarget(null)}>
      <p>{removeTarget?.name}</p><p className="mobile-section-hint">{t('remote.mobileRemoveConnectionHint')}</p>
      <div className="mobile-confirm-actions"><button onClick={() => setRemoveTarget(null)}>{t('common.cancel')}</button><button className="mobile-primary" disabled={busy} onClick={() => void action(async () => { if (removeTarget) await invoke('mobile_connection', { action: 'remove', id: removeTarget.id }); setRemoveTarget(null); onClose(); })}>{t('common.delete')}</button></div>
    </MobileDialog>
  </>;
}
