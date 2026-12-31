import { NexaSelect } from '../../components/ui/overlay';
import { NexaCombobox } from '../../components/ui/overlay/Combobox';
import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { Loader2, RefreshCw } from 'lucide-react';
import { useTranslation } from '../../i18n';
import type { ModelChoices, ModelChoicesLoader, TurnModelSelection } from './modelChoices';
import { ServiceTierButtons } from './ServiceTierButtons';
import { ReasoningIntensity } from '../../components/chat/ReasoningIntensity';
import { reasoningEffortLabel, selectedThinkingBudget, usesDiscoveredReasoning } from '../../lib/reasoningControls';
import { ProviderIcon } from '../../lib/providerIcons';
import { hasVisibleContributorDisclosure } from '../../lib/modelCatalog';

const field = 'w-full min-w-0 rounded-xl border border-border bg-surface-1 px-3 py-2.5 text-sm text-text-primary outline-none focus:ring-2 focus:ring-accent/40 disabled:opacity-50';
const noSubscription = () => () => {};
const noGeneration = () => 0;
export function ConnectionModelPicker({ connectionId, provider, providerId, defaultModel, value, onChange, load, label, disabled = false, allowServiceTiers = false, externalAgent = false, forLive = false }: {
  connectionId: string;
  provider?: string;
  providerId?: string | null;
  defaultModel: string;
  value: TurnModelSelection | null;
  onChange: (value: TurnModelSelection | null) => void;
  load: ModelChoicesLoader;
  label: string;
  disabled?: boolean;
  allowServiceTiers?: boolean;
  externalAgent?: boolean;
  forLive?: boolean;
}) {
  const { t } = useTranslation();
  const generation = useSyncExternalStore(load.subscribe ?? noSubscription, load.generation ?? noGeneration);
  const [loaded, setLoaded] = useState<{ load: ModelChoicesLoader; generation: number; value: ModelChoices; target?: string }>();
  const [loading, setLoading] = useState(false);
  const [failed, setFailed] = useState(false);
  const [revision, setRevision] = useState(0);
  const lastRefresh = useRef(0);
  const [custom, setCustom] = useState(false);
  const [typing, setTyping] = useState<string | null>(null);
  const model = value?.model ?? defaultModel;
  const current = loaded?.load === load && loaded.generation === generation && loaded.value.connectionId === connectionId
    ? loaded : undefined;
  // Only hosts advertising model-scoped options need another discovery.
  // Free-form typing must never spawn an external agent per keystroke.
  const scoped = externalAgent || current?.value.modelScopedOptions;
  const probeModel = scoped && !custom && model !== defaultModel ? model : undefined;
  const catalog = current?.target === probeModel && current ? current.value
    : load.peek?.(connectionId, { model: probeModel, externalAgent: externalAgent || undefined });
  const choices = catalog?.models ?? [];
  const selected = choices.find(item => item.id === model);
  const nativeCatalog = (scoped || provider === 'openai_codex' || provider === 'github_copilot')
    && catalog?.connectionId === connectionId && catalog.discoverySucceeded;
  // Preserve the current label, but only the native runtime can offer a model.
  // Cursor can still negotiate older saved variant IDs during a turn.
  const unavailable = nativeCatalog && !selected && !!model && !custom && !loading && !failed && provider !== 'acp_cursor';
  useEffect(() => {
    if (!connectionId) return;
    let cancelled = false;
    const force = revision !== lastRefresh.current;
    lastRefresh.current = revision;
    const probe = { model: probeModel, externalAgent: externalAgent ? true as const : undefined };
    setLoading(force || !load.peek?.(connectionId, probe)); setFailed(false);
    void load(connectionId, force, probe).then(next => {
      if (!cancelled) { setLoaded({ load, generation, value: next, target: probeModel }); setFailed(Boolean(next.error)); }
    }).catch(() => { if (!cancelled) setFailed(true); }).finally(() => { if (!cancelled) setLoading(false); });
    return () => { cancelled = true; };
  }, [connectionId, load, revision, probeModel, externalAgent, generation]);
  const changeModel = (id: string) => {
    const capability = choices.find(item => item.id === id)?.reasoning;
    onChange({ model: id, reasoningEnabled: capability ? true : null,
      reasoningEffort: usesDiscoveredReasoning(provider) || capability?.disabledMode === 'effort' ? null : capability?.defaultEffort === 'none' ? capability.effortLevels.find(level => level !== 'none') ?? null : capability?.defaultEffort ?? null, thinkingBudget: null });
  };
  const activeBudget = selectedThinkingBudget(selected?.reasoning, value?.reasoningEffort, value?.thinkingBudget);
  const changeReasoning = (patch: Partial<TurnModelSelection>) => onChange({
    model, reasoningEnabled: selected?.reasoning ? true : null,
    reasoningEffort: value?.reasoningEffort ?? null, thinkingBudget: activeBudget,
    ...(value?.serviceTier ? { serviceTier: value.serviceTier } : {}), ...patch,
  });
  const explicitOff = selected?.reasoning?.disabledMode === 'effort';
  const liveAstra = forLive && model === 'gpt-6.3-astra';
  const levels = selected?.reasoning?.effortLevels.filter(level =>
    (level !== 'none' || explicitOff) && !(liveAstra && level === 'persistent')) ?? [];
  const effort = (value?.reasoningEffort === 'none' && !explicitOff)
    || (liveAstra && value?.reasoningEffort === 'persistent') ? '' : value?.reasoningEffort ?? '';
  const chooseEffort = (level: string) => changeReasoning({ reasoningEnabled: level === 'none' ? false : level ? true : null, reasoningEffort: level || null, thinkingBudget: null });
  const effortField = !!selected?.reasoning?.effortLevels.length && <label className="block space-y-1.5 text-xs text-text-secondary">
    <span>{t('settings.reasoningEffort')}</span>
    <NexaSelect className={field} disabled={disabled} aria-label={`${label} · ${t('settings.reasoningEffort')}`} value={effort}
      onChange={event => chooseEffort(event.target.value)}>
      <option value="">{t('settings.isDefault')}</option>
      {levels.map(level => <option key={level} value={level}>{reasoningEffortLabel(t, level)}</option>)}
    </NexaSelect>
  </label>;
  return <div className="min-w-0 space-y-2" data-testid="connection-model-picker">
    <div className="flex items-end gap-2">
      <label className="min-w-0 flex-1 space-y-1.5 text-xs font-medium text-text-secondary">
        <span>{label}</span>
        {custom ? <input className={field} aria-label={label} value={typing ?? model} maxLength={512} disabled={disabled}
          autoCapitalize="none" autoCorrect="off" spellCheck={false} onBlur={() => setTyping(null)}
          onChange={event => {
            const input = event.target.value;
            setTyping(input);
            if (input.trim()) changeModel(input.trim());
          }} /> :
          <NexaCombobox className={field} ariaLabel={label} value={model} disabled={disabled || !connectionId} onValueChange={changeModel}
            searchPlaceholder={t('settings.modelSearchPlaceholder')} emptyLabel={t('settings.modelSearchNoResults')}
            placeholder={model || t('settings.defaultModel')}
            options={[...(!selected && !nativeCatalog ? [{value:model,label:model || t('settings.defaultModel')}] : []), ...choices.map(item => ({value:item.id,label:item.name,description:item.available === false ? t('settings.modelLifecycleRemoved') : item.id,disabled:item.available === false,
              badge:provider && <ProviderIcon provider={provider} providerId={providerId} model={item.id} size="xs"/>,wrapLabel:hasVisibleContributorDisclosure(item)}))]}/>}
      </label>
      <button type="button" className="rounded-xl border border-border p-3 text-text-secondary disabled:opacity-40" aria-label={t('remote.refreshModels')} disabled={loading || disabled || !connectionId} onClick={() => setRevision(current => current + 1)}>
        {loading ? <Loader2 size={16} className="animate-spin" /> : <RefreshCw size={16} />}
      </button>
    </div>
    {unavailable && <p role="status" className="break-words text-xs text-warning">{model} · {t('settings.modelCredentialUnavailable')}</p>}
    {selected?.available === false && <p role="status" className="text-xs text-warning">
      {t('settings.retiredModelSelection', { model })}
      {selected.replacementModelId && ` ${t('settings.suggestedModelReplacement', { model: selected.replacementModelId })}`}
    </p>}
    <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-text-tertiary">
      <span role="status">{loading ? t('remote.modelsLoading') : failed ? t('remote.modelsUnavailable') : ''}</span>
      <button type="button" disabled={disabled} className="text-accent" onClick={() => setCustom(current => !current)}>{custom ? t('remote.chooseModel') : t('remote.customModel')}</button>
    </div>
    {allowServiceTiers && selected?.available !== false && <ServiceTierButtons tiers={selected?.serviceTiers}
      value={value?.serviceTier} onChange={serviceTier => changeReasoning({ serviceTier, reasoningEnabled: value?.reasoningEnabled ?? null })} disabled={disabled} />}
    {(allowServiceTiers || usesDiscoveredReasoning(provider)) && selected && !loading && !selected.reasoning && !failed && <p className="text-xs text-text-tertiary">{t(usesDiscoveredReasoning(provider) ? 'settings.reasoningServerDefault' : 'settings.reasoningUnsupported')}</p>}
    {allowServiceTiers && effortField ? <fieldset disabled={disabled} className="min-w-0">
      <ReasoningIntensity options={[{ key: 'native-default', label: t('settings.isDefault') },
        ...levels.map(level => ({ key: `effort:${level}`, label: reasoningEffortLabel(t, level) }))]}
        selectedKey={effort ? `effort:${effort}` : 'native-default'}
        serviceTier={value?.serviceTier && selected?.serviceTiers?.includes(value.serviceTier) ? value.serviceTier : null}
        onSelect={key => chooseEffort(key === 'native-default' ? '' : key.slice('effort:'.length))}>
        {effortField}
      </ReasoningIntensity>
    </fieldset> : effortField}
    {liveAstra && !effort && <p className="text-xs text-text-secondary">{t('settings.reasoningPersistentLiveHint')}</p>}
    {selected?.reasoning?.thinkingBudget && selected.reasoning.thinkingBudget.enabled !== false && <label className="block space-y-1.5 text-xs text-text-secondary">
      <span>{t('settings.thinkingBudget')}</span>
      <input className={field} type="number" disabled={disabled} min={Math.max(1, selected.reasoning.thinkingBudget.minTokens ?? 1)} max={selected.reasoning.thinkingBudget.maxTokens} value={activeBudget ?? ''}
        onChange={event => changeReasoning({ thinkingBudget:event.target.value ? Number(event.target.value) : null, reasoningEffort:null })} />
    </label>}
  </div>;
}
