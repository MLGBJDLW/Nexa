import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type CSSProperties,
} from 'react';
import { createPortal } from 'react-dom';
import { AnimatePresence, motion } from 'framer-motion';
import { Check, ChevronDown, ChevronLeft, Loader2, RefreshCw, Search, SlidersHorizontal, Zap } from 'lucide-react';
import { useTranslation } from '../../i18n';
import {
  PROVIDER_PRESETS,
  resolveProviderModelCatalog,
  findProviderPreset,
  modelServiceTiers,
  isRemovedProviderModel,
  isChatModelId,
  type ProviderModelPreset,
  type ProviderPreset,
  type ReasoningCapability,
} from '../../lib/providerPresets';
import { ProviderIcon } from '../../lib/providerIcons';
import {
  defaultReasoningEffort,
  isReasoningEffort,
  reasoningEffortLabel,
  usesDiscoveredReasoning,
  defaultThinkingBudget,
  normalizeThinkingBudget,
  selectedThinkingBudget,
  thinkingBudgetOptions,
} from '../../lib/reasoningControls';
import {
  canonicalModelProviderId,
  hasVisibleContributorDisclosure,
  modelEndpointId,
  projectModelDescriptor,
} from '../../lib/modelCatalog';
import type { AgentConfig } from '../../types/conversation';
import { useOverlayRoot } from '../ui/overlay';
import { getSubscriptionCatalogs, loadSubscriptionModels, runtimeCatalogKey, subscribeSubscriptionCatalogs } from '../../lib/subscriptionModelCatalog';
import { loadProviderModelCatalog, providerModelCatalogCacheKey, readPickerCatalog, type ProviderModelCatalogSnapshot } from '../../lib/providerModelCatalog';
import { refreshProviderModelCatalog } from '../../lib/api';
import { compactModelSearch } from '../../lib/modelSearch';
import { useAppCommand } from '../../lib/appCommands';
import { ReasoningIntensity } from './ReasoningIntensity';
import { WindowedRows } from '../WindowedRows';
import type { ServiceTier } from '../../features/models/modelChoices';
import { ServiceTierButtons } from '../../features/models/ServiceTierButtons';
import { SubscriptionUsagePopover } from './SubscriptionUsagePopover';

export interface AgentModelSelection {
  config: AgentConfig;
  model: string;
  reasoningEnabled: boolean | null;
  thinkingBudget: number | null;
  reasoningEffort: string | null;
  serviceTier?: ServiceTier | null;
}

interface AgentModelPickerProps {
  conversationId?: string | null;
  projectId?: string | null;
  agentConfigs: AgentConfig[];
  selectedConfig: AgentConfig | null;
  onSelect: (selection: AgentModelSelection) => void | boolean | Promise<void | boolean>;
}

interface ProviderRow {
  config: AgentConfig;
  preset: ProviderPreset | null;
  label: string;
  detail: string;
  savedModelRetired: boolean;
  canSuggestSavedModel: boolean;
}

interface ModelRow {
  key: string;
  providerRow: ProviderRow;
  model: ProviderModelPreset;
  reasoning: ReasoningCapability | null;
  searchText: string;
  compactNames: string[];
}

type PickerStep = 'providers' | 'models' | 'reasoning';

function normalizeSearch(value: string): string {
  return value.trim().toLowerCase().replace(/\s+/g, ' ');
}

function findPresetForConfig(config: AgentConfig): ProviderPreset | null {
  return findProviderPreset(config) ?? (!config.baseUrl?.trim() && config.provider === 'open_ai'
    ? PROVIDER_PRESETS.find(preset => preset.id === 'openai') ?? null : null);
}

function hasOwnReasoning(model: ProviderModelPreset): boolean {
  return Object.prototype.hasOwnProperty.call(model.capabilities ?? {}, 'reasoning');
}

function reasoningForModel(
  preset: ProviderPreset | null,
  model: ProviderModelPreset,
): ReasoningCapability | null {
  if (hasOwnReasoning(model)) {
    return model.capabilities?.reasoning ?? null;
  }
  return preset?.capabilities?.reasoning ?? null;
}

function makeProviderLabel(config: AgentConfig, preset: ProviderPreset | null): string {
  return config.name?.trim() || preset?.name || `${config.provider}/${config.model}`;
}

function chatCatalogModels(snapshot: ProviderModelCatalogSnapshot, models: ProviderModelPreset[], savedId: string) {
  if (snapshot.provider !== 'ollama' || !snapshot.liveDiscoverySucceeded) return models;
  // Settings also shows suggestions for models that can be installed later.
  // Older snapshots identify installed entries by discovery source or timestamp.
  return models.filter(model => model.id === savedId || (model.descriptor.availableToCredential
    ?? (model.source === 'discovered' || model.lastVerifiedAt === snapshot.refreshedAt)));
}

// Catalogs are immutable snapshots. Connecting another account or editing a
// chat's effort must not project hundreds of unchanged descriptors again.
const projections = new WeakMap<ProviderModelCatalogSnapshot, {
  day: string; value: ReturnType<typeof resolveProviderModelCatalog>;
}>();
function pickerProjection(snapshot: ProviderModelCatalogSnapshot) {
  const day = new Date().toISOString().slice(0, 10);
  const cached = projections.get(snapshot);
  if (cached?.day === day) return cached.value;
  const value = resolveProviderModelCatalog(snapshot);
  projections.set(snapshot, {day, value});
  return value;
}

function savedModelRow(rows: ModelRow[], config: AgentConfig | null) {
  if (!config) return null;
  return rows.find(row => row.providerRow.config.id === config.id && row.model.id === config.model) ?? null;
}

function makeModelRows(
  providerRow: ProviderRow,
  savedOnly = false,
): ModelRow[] {
  const models = providerRow.preset?.models ?? [];
  const modelMap = new Map<string, ProviderModelPreset>();
  for (const model of models) {
    if (savedOnly && model.id !== providerRow.config.model) continue;
    modelMap.set(model.id, model);
  }
  if (!providerRow.preset?.runtime && providerRow.canSuggestSavedModel && !modelMap.has(providerRow.config.model)
      && !providerRow.savedModelRetired) {
    const presetId = providerRow.preset?.id ?? `custom-${providerRow.config.id}`;
    const fallbackModel = {
      id: providerRow.config.model,
      name: providerRow.config.model,
      status: 'legacy' as const,
      productReadiness: 'known' as const,
    };
    modelMap.set(providerRow.config.model, {
      ...fallbackModel,
      descriptor: projectModelDescriptor(fallbackModel, {
        surface: 'text',
        providerId: canonicalModelProviderId(presetId, providerRow.config.provider),
        endpointId: modelEndpointId('text', presetId),
      }),
    });
  }

  return Array.from(modelMap.values()).map((model) => {
    // Provider names, endpoints and descriptive tags are context, not model
    // identity. A provider named GLM must not match every model it offers.
    const names = [model.id, model.name, ...model.descriptor.aliases];
    const searchText = normalizeSearch(names.join(' '));
    return {
      key: `${providerRow.config.id}:${model.id}`,
      providerRow,
      model,
      reasoning: reasoningForModel(providerRow.preset, model),
      searchText,
      compactNames: names.map(compactModelSearch),
    };
  });
}

function scoreModelRow(row: ModelRow, query: string, compactQuery: string): number {
  if (!query) {
    return row.model.recommended ? 30 : 10;
  }
  const modelId = row.model.id.toLowerCase();
  const modelName = row.model.name.toLowerCase();
  if (modelId === query || modelName === query) return 100;
  if (modelName.startsWith(query)) return 88;
  if (modelId.startsWith(query)) return 84;
  if (compactQuery && row.compactNames.includes(compactQuery)) return 82;
  if (compactQuery && row.compactNames.some(name => name.startsWith(compactQuery))) return 76;
  if (row.searchText.includes(query)) return 62;
  if (compactQuery && row.compactNames.some(name => name.includes(compactQuery))) return 58;
  const parts = query.split(/[-_:./\s]+/).filter(Boolean);
  return parts.length > 1 && parts.every((part) => row.searchText.includes(part)) ? 52 : 0;
}

function formatBudget(value: number): string {
  return value >= 1000 ? `${Math.round(value / 1000)}k` : String(value);
}

export function AgentModelPicker({
  conversationId,
  projectId,
  agentConfigs,
  selectedConfig,
  onSelect,
}: AgentModelPickerProps) {
  const { t } = useTranslation();
  const overlayRoot = useOverlayRoot();
  const [open, setOpen] = useState(false);
  const [panelStyle, setPanelStyle] = useState<CSSProperties>({});
  const [activeConfigId, setActiveConfigId] = useState(selectedConfig?.id ?? agentConfigs[0]?.id ?? '');
  const [activeModelId, setActiveModelId] = useState(selectedConfig?.model ?? '');
  const [pickerStep, setPickerStep] = useState<PickerStep>('providers');
  const [pendingControls, setPendingControls] = useState<{
    conversationId: typeof conversationId;
    selection: AgentModelSelection;
  } | null>(null);
  const [query, setQuery] = useState('');
  const [pendingProvider, setPendingProvider] = useState<{
    configId: string;
    model: string;
    conversationId: typeof conversationId;
  } | null>(null);
  useAppCommand({ id: 'chat.model', label: 'settings.defaultModel', keywords: '/model llm provider 模型 供应商', enabled: agentConfigs.length > 0, run: () => { setPendingProvider(null); setPickerStep('models'); setQuery(''); setOpen(true); } });
  const [budgetDraft, setBudgetDraft] = useState('');
  const subscriptionCatalogs = useSyncExternalStore(subscribeSubscriptionCatalogs, getSubscriptionCatalogs);
  const catalogConfigId = open && pickerStep !== 'providers' ? activeConfigId : undefined;
  const searchProviders = open && pickerStep === 'providers' && !!query.trim();
  useEffect(() => {
    if (!catalogConfigId && !searchProviders) return;
    // Runtime discovery launches a process. Only global model searches need
    // unselected subscriptions, and ACP always needs an explicit profile.
    for (const config of agentConfigs) {
      if (config.id !== catalogConfigId && !searchProviders) continue;
      const runtime = findPresetForConfig(config)?.runtime;
      if (!runtime || (runtime === 'acp' && searchProviders)) continue;
      const model = config.id === selectedConfig?.id ? selectedConfig.model : config.model;
      void loadSubscriptionModels(config.provider, false, runtime === 'acp' ? config.id : undefined, model).catch(() => {});
    }
  }, [agentConfigs, catalogConfigId, searchProviders, selectedConfig?.id, selectedConfig?.model]);
  const subscriptionModels = useMemo(() => Object.fromEntries(Object.entries(subscriptionCatalogs)
    .filter(([, state]) => state.models !== null)
    .map(([catalogKey, state]) => [catalogKey, state.models!.map(model => {
          const provider = state.provider;
          const nativeEfforts = model.supportsReasoningEffort === false ? [] : model.reasoningEfforts;
          const effortLevels = nativeEfforts.filter(isReasoningEffort);
          const acp = findProviderPreset({ provider })?.runtime === 'acp';
          const nativeModel = {
            id: model.id, name: model.name, source: 'discovered' as const, status: 'active' as const, productReadiness: 'known' as const,
            contextTokens: model.contextWindow,
            capabilities: { serviceTiers: model.serviceTiers, reasoning: nativeEfforts.length ? {
              mode: nativeEfforts.includes('none') ? 'optional' as const : 'always' as const,
              disabledMode: acp && nativeEfforts.includes('none') ? 'effort' as const : undefined,
              effortLevels, nativeEffortLevels: nativeEfforts,
            } : null },
          };
          return { ...nativeModel, descriptor: projectModelDescriptor(nativeModel, {
            surface: 'text', providerId: provider, endpointId: modelEndpointId('text', provider), region: 'global',
            apiStyle: acp ? 'external_agent_acp' : 'subscription_runtime',
          }) };
        })])), [subscriptionCatalogs]);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const providerTriggerRef = useRef<HTMLButtonElement>(null);
  const reasoningTriggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  const [discovered, setDiscovered] = useState<{ key: string; snapshot: ProviderModelCatalogSnapshot } | null>(null);
  const [catalogStatus, setCatalogStatus] = useState<{ key: string; failed: boolean } | null>(null);
  const [refresh, setRefresh] = useState(0);
  const requestedRefresh = useRef(0);
  const activeAccount = open && pickerStep !== 'providers' ? agentConfigs.find(config => config.id === activeConfigId) : undefined;
  const probeModel = activeAccount?.provider === 'ollama'
    ? (selectedConfig?.id === activeAccount.id ? selectedConfig.model : activeAccount.model) : '';
  useEffect(() => {
    if (!activeAccount || findPresetForConfig(activeAccount)?.runtime) return;
    const account = { ...activeAccount, apiKey: activeAccount.apiKey ?? '', model: probeModel || activeAccount.model };
    const key = providerModelCatalogCacheKey(account.provider, account.baseUrl, account.apiKey);
    const force = refresh !== requestedRefresh.current;
    requestedRefresh.current = refresh;
    let cancelled = false;
    void readPickerCatalog(account, () => {
      setCatalogStatus({ key, failed: false });
      return refreshProviderModelCatalog(account, force);
    }, force).then(snapshot => {
      if (cancelled) return;
      setDiscovered(previous => previous?.snapshot === snapshot ? previous : { key, snapshot });
      setCatalogStatus(null);
    }).catch(() => { if (!cancelled) setCatalogStatus({ key, failed: true }); });
    return () => { cancelled = true; };
  }, [activeAccount, probeModel, refresh]);
  const providerRows = useMemo<ProviderRow[]>(
    () =>
      agentConfigs.filter(config => open || config.id === selectedConfig?.id).map((savedConfig) => {
        const config = savedConfig.id === selectedConfig?.id ? selectedConfig : savedConfig;
        const originalPreset = findPresetForConfig(config);
        const catalogKey = runtimeCatalogKey(config.provider, originalPreset?.runtime === 'acp' ? config.id : undefined);
        let preset = originalPreset?.runtime && subscriptionModels[catalogKey]
          ? { ...originalPreset, models: subscriptionModels[catalogKey] }
          : originalPreset;
        let savedModelRetired = Boolean(originalPreset && isRemovedProviderModel(originalPreset.id, config.model));
        let canSuggestSavedModel = isChatModelId(config.model, originalPreset?.id);
        if (!originalPreset?.runtime) {
          const key = providerModelCatalogCacheKey(config.provider, config.baseUrl, config.apiKey ?? '');
          const cached = discovered?.key === key ? discovered.snapshot : loadProviderModelCatalog(config.provider, config.baseUrl, config.apiKey ?? '');
          if (cached) {
            const catalog = pickerProjection(cached);
            savedModelRetired = catalog.isRemoved(config.model);
            canSuggestSavedModel = catalog.canSuggest(config.model);
            preset = { ...(preset ?? {
              id: `custom-${config.id}`, name: config.name || config.provider, provider: config.provider,
              baseUrl: config.baseUrl ?? '', requiresApiKey: Boolean(config.apiKey), icon: '', description: '',
            }), models: chatCatalogModels(cached, catalog.models, config.model) };
          }
        }
        return {
          config,
          preset,
          savedModelRetired,
          canSuggestSavedModel,
          label: makeProviderLabel(config, preset),
          detail: preset?.name
            ? `${preset.name} / ${config.model}`
            : `${config.provider} / ${config.model}`,
        };
      }),
    [agentConfigs, selectedConfig, subscriptionModels, discovered, open],
  );

  const allModelRows = useMemo(
    // Keep one saved row per provider for direct selection. Build the full
    // search index only for the open account or a cross-provider search.
    () => providerRows.flatMap(row => makeModelRows(row,
      !searchProviders && (pickerStep !== 'models' || row.config.id !== catalogConfigId))),
    [providerRows, searchProviders, catalogConfigId, pickerStep],
  );

  const normalizedQuery = normalizeSearch(query);
  const compactQuery = compactModelSearch(normalizedQuery);
  const activeProviderModelRows = useMemo(
    () => {
      const rows = allModelRows.filter((row) => row.providerRow.config.id === activeConfigId);
      const savedIndex = rows.findIndex(row => row.model.id === row.providerRow.config.model);
      if (savedIndex > 0) {
        const [saved] = rows.splice(savedIndex, 1);
        rows.unshift(saved);
      }
      return rows;
    },
    [activeConfigId, allModelRows],
  );
  const searchModelRows = useMemo(
    () =>
      normalizedQuery
        ? (pickerStep === 'providers' ? allModelRows : activeProviderModelRows)
            .map((row) => ({ row, score: scoreModelRow(row, normalizedQuery, compactQuery) }))
            .filter((entry) => entry.score > 0)
            .sort((a, b) => {
              if (b.score !== a.score) return b.score - a.score;
              if (a.row.providerRow.label !== b.row.providerRow.label) {
                return a.row.providerRow.label.localeCompare(b.row.providerRow.label);
              }
              return a.row.model.name.localeCompare(b.row.model.name);
            })
            .map((entry) => entry.row)
        : [],
    [allModelRows, activeProviderModelRows, normalizedQuery, compactQuery, pickerStep],
  );
  const visibleModelRows = normalizedQuery ? searchModelRows : activeProviderModelRows;

  const activeProviderRow =
    providerRows.find((row) => row.config.id === activeConfigId) ??
    providerRows[0] ??
    null;
  const selectedModelRow = savedModelRow(allModelRows, selectedConfig);
  // A control edit always belongs to the current conversation selection.
  // Highlighting a replacement in a model list never selects it for editing.
  const activeModelRow = pickerStep === 'reasoning' ? selectedModelRow : null;
  const activeCatalogKey = activeProviderRow?.preset?.runtime
    ? runtimeCatalogKey(activeProviderRow.config.provider, activeProviderRow.preset.runtime === 'acp' ? activeProviderRow.config.id : undefined)
    : null;
  const activeCatalog = activeCatalogKey ? subscriptionCatalogs[activeCatalogKey] : null;
  const remembered = activeCatalog && savedModelRow(activeProviderModelRows, activeProviderRow?.config ?? null);
  const unavailableModel = activeCatalog?.models && !activeCatalog.loading && !activeCatalog.error && !remembered
    ? activeProviderRow?.config.model : undefined;
  const discovery = activeAccount && catalogStatus?.key === providerModelCatalogCacheKey(activeAccount.provider, activeAccount.baseUrl, activeAccount.apiKey ?? '')
    ? catalogStatus : null;
  const reasoningStatus = usesDiscoveredReasoning(activeAccount?.provider)
    ? discovery?.failed ? 'settings.modelCatalogLoadFailed' : discovery ? 'settings.modelCatalogLoading' : 'settings.reasoningServerDefault'
    : 'settings.reasoningUnsupported';

  const selectedRetired = providerRows.find(row => row.config.id === selectedConfig?.id)?.savedModelRetired;
  const selectedTitle = selectedRetired && selectedConfig
    ? t('settings.retiredModelSelection', { model: selectedConfig.model })
    : selectedConfig
    ? `${selectedConfig.name || selectedConfig.provider} · ${selectedConfig.provider} / ${selectedConfig.model}`
    : t('settings.defaultModel');
  const selectedTiers = modelServiceTiers(selectedModelRow?.model);
  const selectedTier = selectedConfig?.serviceTier && selectedTiers?.includes(selectedConfig.serviceTier) ? selectedConfig.serviceTier : null;
  const selectedRuntime = selectedConfig && findPresetForConfig(selectedConfig)?.runtime;
  // A restored ACP conversation can open its controls on demand without first
  // navigating through the model list. Keep the anchor while discovery runs.
  const discoverControls = (open && pickerStep === 'reasoning')
    || (selectedConfig && selectedRuntime === 'acp'
      && !subscriptionCatalogs[runtimeCatalogKey(selectedConfig.provider, selectedConfig.id)]?.models);
  const canChangeReasoning = Boolean(selectedConfig && !selectedRetired &&
    (!selectedRuntime || discoverControls || selectedModelRow?.reasoning || selectedTiers?.length));
  useAppCommand({ id: 'chat.reasoning', label: 'settings.reasoningEffort', keywords: 'reasoning thinking 推理 思考', enabled: canChangeReasoning, run: () => {
    if (!selectedConfig) return;
    setPendingProvider(null);
    setActiveConfigId(selectedConfig.id); setActiveModelId(selectedConfig.model);
    setQuery(''); setPickerStep('reasoning'); setOpen(true);
  } });
  const selectedLabel = selectedModelRow?.model.name || selectedConfig?.model || t('settings.defaultModel');
  const selectedEffort = selectedConfig?.reasoningEffort ?? (
    !selectedConfig?.thinkingBudget && selectedConfig?.reasoningEnabled !== false
    && selectedModelRow?.reasoning?.effortBudgetExclusive
    && !usesDiscoveredReasoning(selectedConfig?.provider)
    && !selectedModelRow.reasoning.nativeEffortLevels
    && selectedModelRow.reasoning.disabledMode !== 'effort'
    && selectedModelRow.reasoning.effortLevels?.includes(selectedModelRow.reasoning.defaultEffort ?? '')
      ? selectedModelRow.reasoning.defaultEffort : null
  );
  const selectedReasoningLabel = selectedEffort && (selectedEffort !== 'none' || selectedModelRow?.reasoning?.disabledMode === 'effort')
    ? reasoningEffortLabel(t, selectedEffort)
    : selectedConfig?.thinkingBudget
      ? formatBudget(selectedConfig.thinkingBudget)
      : selectedConfig?.reasoningEnabled === true && !usesDiscoveredReasoning(selectedConfig.provider) && !selectedModelRow?.reasoning?.nativeEffortLevels && selectedModelRow?.reasoning?.disabledMode !== 'effort'
        ? t('chat.reasoningOn')
        : t('settings.isDefault');
  const selectedReasoningTitle = `${t('settings.reasoningEffort')}: ${selectedReasoningLabel}`;

  const panelStepRef = useRef<PickerStep>('providers');
  const panelQueryRef = useRef('');
  panelStepRef.current = pickerStep;
  panelQueryRef.current = normalizedQuery;

  const updatePanelPosition = useCallback(() => {
    const rect = (panelStepRef.current === 'reasoning' ? reasoningTriggerRef.current : panelStepRef.current === 'providers' ? providerTriggerRef.current : triggerRef.current)
      ?.getBoundingClientRect();
    if (!rect) return;
    const availableWidth = Math.max(280, window.innerWidth - 16);
    const currentStep = panelStepRef.current;
    const targetWidth = currentStep === 'reasoning'
      ? 344
      : panelQueryRef.current || currentStep === 'models'
        ? 520
        : 340;
    const width = Math.min(targetWidth, availableWidth);
    const left = Math.max(8, Math.min(rect.left, window.innerWidth - width - 8));
    const below = currentStep === 'reasoning' && rect.top < 360 && window.innerHeight - rect.bottom > rect.top;
    setPanelStyle({
      ...(below ? { top: rect.bottom + 8 } : { bottom: window.innerHeight - rect.top + 8 }),
      maxHeight: currentStep === 'reasoning' ? Math.max(0, (below ? window.innerHeight - rect.bottom : rect.top) - 18) : undefined,
      left,
      width,
    });
  }, []);

  const closeMenu = useCallback(() => { setPendingProvider(null); setOpen(false); }, []);

  useEffect(() => { setPendingProvider(null); }, [conversationId]);

  useEffect(() => {
    if (!open) return;
    updatePanelPosition();
  }, [normalizedQuery, open, pickerStep, updatePanelPosition]);

  useEffect(() => {
    if (!open) return;
    setActiveConfigId(selectedConfig?.id ?? agentConfigs[0]?.id ?? '');
    setActiveModelId(selectedConfig?.model ?? agentConfigs[0]?.model ?? '');
    setQuery('');
    updatePanelPosition();
    requestAnimationFrame(() => searchRef.current?.focus());
  }, [agentConfigs, open, selectedConfig, updatePanelPosition]);

  useEffect(() => {
    if (!open) return;
    const handlePointerDown = (event: MouseEvent) => {
      if (triggerRef.current?.contains(event.target as Node)) return;
      if (providerTriggerRef.current?.contains(event.target as Node)) return;
      if (reasoningTriggerRef.current?.contains(event.target as Node)) return;
      if (panelRef.current?.contains(event.target as Node)) return;
      closeMenu();
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        closeMenu();
        (panelStepRef.current === 'reasoning' ? reasoningTriggerRef.current : panelStepRef.current === 'providers' ? providerTriggerRef.current : triggerRef.current)?.focus();
      }
    };
    window.addEventListener('resize', updatePanelPosition);
    window.addEventListener('scroll', updatePanelPosition, true);
    document.addEventListener('mousedown', handlePointerDown);
    document.addEventListener('keydown', handleKeyDown);
    return () => {
      window.removeEventListener('resize', updatePanelPosition);
      window.removeEventListener('scroll', updatePanelPosition, true);
      document.removeEventListener('mousedown', handlePointerDown);
      document.removeEventListener('keydown', handleKeyDown);
    };
  }, [closeMenu, open, updatePanelPosition]);

  useEffect(() => {
    if (!open || pickerStep === 'reasoning' || visibleModelRows.length === 0 || (pickerStep === 'providers' && !normalizedQuery)) return;
    const hasActive = visibleModelRows.some(
      (row) => row.providerRow.config.id === activeConfigId && row.model.id === activeModelId,
    );
    if (!hasActive) {
      const first = visibleModelRows[0];
      setActiveConfigId(first.providerRow.config.id);
      setActiveModelId(first.model.id);
    }
  }, [activeConfigId, activeModelId, normalizedQuery, open, pickerStep, visibleModelRows]);

  const applyModelSelection = useCallback(
    (row: ModelRow) => {
      setPendingProvider(null);
      const isCurrent = selectedConfig?.id === row.providerRow.config.id && selectedConfig.model === row.model.id;
      const savedConfig = isCurrent ? selectedConfig : row.providerRow.config;
      const hasSavedReasoning = savedConfig.reasoningEnabled != null || savedConfig.reasoningEffort != null || savedConfig.thinkingBudget != null;
      const preserveReasoning = savedConfig.model === row.model.id
        && (isCurrent || hasSavedReasoning || Boolean(row.providerRow.preset?.runtime))
        && (!row.providerRow.preset?.runtime || Boolean(row.reasoning));
      const defaultEffort = usesDiscoveredReasoning(row.providerRow.config.provider) || row.reasoning?.nativeEffortLevels || row.reasoning?.disabledMode === 'effort' ? null : defaultReasoningEffort(row.reasoning);
      const defaultBudget = defaultThinkingBudget(row.reasoning);
      const effort = preserveReasoning && (savedConfig.reasoningEffort !== 'none' || row.reasoning?.disabledMode === 'effort')
        ? savedConfig.reasoningEffort : defaultEffort;
      setOpen(false);
      void Promise.resolve(onSelect({
        config: row.providerRow.config,
        model: row.model.id,
        reasoningEnabled: row.reasoning ? effort !== 'none' : null,
        thinkingBudget: preserveReasoning
          ? selectedThinkingBudget(row.reasoning, effort, savedConfig.thinkingBudget)
          : defaultEffort
            ? null
            : defaultBudget,
        reasoningEffort: effort,
        serviceTier: savedConfig.model === row.model.id && savedConfig.serviceTier && modelServiceTiers(row.model)?.includes(savedConfig.serviceTier)
          ? savedConfig.serviceTier : null,
      })).then((saved) => {
        if (saved === false) return;
        if (!isCurrent && row.providerRow.preset?.runtime === 'acp') {
          void loadSubscriptionModels(row.providerRow.config.provider, false, row.providerRow.config.id, row.model.id).catch(() => {});
        }
      });
      requestAnimationFrame(() => triggerRef.current?.focus());
    },
    [onSelect, selectedConfig],
  );

  useEffect(() => {
    if (!pendingProvider || !open || pickerStep !== 'models'
      || pendingProvider.conversationId !== conversationId || pendingProvider.configId !== activeConfigId
      || !activeCatalogKey || !activeCatalog?.models || activeCatalog.loading || activeCatalog.error) return;
    // Discovery may have started a refresh since this render. Only restore
    // the exact model shown on the clicked profile from the current catalog.
    if (getSubscriptionCatalogs()[activeCatalogKey] !== activeCatalog) return;
    if (remembered && remembered.model.id === pendingProvider.model) applyModelSelection(remembered);
    else setPendingProvider(null);
  }, [activeCatalog, activeCatalogKey, activeConfigId, remembered, applyModelSelection, conversationId, open, pendingProvider, pickerStep]);

  useEffect(() => {
    if (!activeModelRow) return;
    const currentConfig = activeModelRow.providerRow.config;
    const capability = activeModelRow.reasoning;
    const active = selectedThinkingBudget(capability, currentConfig.reasoningEffort, currentConfig.thinkingBudget);
    setBudgetDraft(String(active ?? (capability?.effortBudgetExclusive ? '' : defaultThinkingBudget(capability) ?? '')));
  }, [activeModelRow?.key, activeModelRow?.providerRow.config.reasoningEffort, activeModelRow?.providerRow.config.thinkingBudget]);

  // A tier click edits only speed and a slider action edits only reasoning. Both
  // extend the latest choice for this route while the shared save queue drains.
  const pendingSelection = pendingControls && pendingControls.conversationId === conversationId
    && pendingControls.selection.config.id === activeModelRow?.providerRow.config.id
    && pendingControls.selection.model === activeModelRow?.model.id ? pendingControls.selection : null;
  const activeControls = pendingSelection ?? activeModelRow?.providerRow.config;
  const activeTiers = modelServiceTiers(activeModelRow?.model);
  const activeTier = activeControls?.serviceTier && activeTiers?.includes(activeControls.serviceTier) ? activeControls.serviceTier : null;
  const applyReasoningSelection = useCallback(
    async (patch: Partial<Pick<AgentModelSelection, 'reasoningEnabled' | 'thinkingBudget' | 'reasoningEffort' | 'serviceTier'>>, keepOpen = false) => {
      if (!activeModelRow || !activeControls) return;
      const selection: AgentModelSelection = {
        config: activeModelRow.providerRow.config,
        model: activeModelRow.model.id,
        reasoningEnabled: activeControls.reasoningEnabled,
        reasoningEffort: activeControls.reasoningEffort,
        thinkingBudget: selectedThinkingBudget(activeModelRow.reasoning, activeControls.reasoningEffort, activeControls.thinkingBudget),
        serviceTier: activeTier,
        ...patch,
      };
      const request = { conversationId, selection };
      setPendingControls(request);
      if (!keepOpen) {
        setOpen(false);
        requestAnimationFrame(() => reasoningTriggerRef.current?.focus());
      }
      try {
        return await onSelect(selection);
      } finally {
        setPendingControls(current => current === request ? null : current);
      }
    },
    [activeModelRow, activeControls, activeTier, conversationId, onSelect],
  );

  const applyBudget = useCallback(() => {
    const parsed = Number.parseInt(budgetDraft, 10);
    const budget = normalizeThinkingBudget(
      Number.isFinite(parsed) ? parsed : null,
      activeModelRow?.reasoning ?? null,
    );
    applyReasoningSelection({
      reasoningEnabled: budget !== null ? true : null,
      thinkingBudget: budget,
      reasoningEffort: null,
    });
  }, [activeModelRow?.reasoning, applyReasoningSelection, budgetDraft]);

  // A missing/deleted saved connection must still leave a way to choose a
  // replacement. This preview never changes the active connection by itself.
  const selected = selectedConfig ?? agentConfigs[0] ?? null;
  const intensityCapability = activeModelRow?.reasoning;
  const providerControlsDefault = usesDiscoveredReasoning(activeModelRow?.providerRow.config.provider) || intensityCapability?.nativeEffortLevels || intensityCapability?.disabledMode === 'effort';
  const hasEffortLevels = Boolean((intensityCapability?.nativeEffortLevels ?? intensityCapability?.effortLevels)?.length);
  const budget = intensityCapability?.thinkingBudget;
  const currentBudget = selectedThinkingBudget(intensityCapability, selected?.reasoningEffort, selected?.thinkingBudget);
  const budgetEditor = budget?.enabled && <form className="flex items-center gap-2 py-1"
    onSubmit={event => { event.preventDefault(); applyBudget(); }}>
    <input type="number" aria-label={t('settings.thinkingBudget')} value={budgetDraft}
      min={Math.max(1, budget.minTokens ?? 1)} max={budget.maxTokens} step={budget.step ?? 1} required
      onChange={event => setBudgetDraft(event.target.value)}
      className="h-7 min-w-0 flex-1 rounded-md border border-border/60 bg-surface-1 px-2 text-xs text-text-primary focus:border-accent/60" />
    <button type="submit" data-testid="agent-model-apply" disabled={!budgetDraft.trim()}
      className="h-7 rounded-md bg-accent px-2 text-xs font-medium text-on-accent disabled:opacity-50">{t('common.save')}</button>
  </form>;
  const intensityOptions: Array<{ key: string; label: string; selection: Pick<AgentModelSelection, 'reasoningEnabled' | 'reasoningEffort' | 'thinkingBudget'> }> = [];
  if (intensityCapability) {
    const levels = (intensityCapability.nativeEffortLevels ?? intensityCapability.effortLevels ?? []).filter(level => level !== 'none' || intensityCapability.disabledMode === 'effort');
    if (providerControlsDefault) {
      intensityOptions.push({ key: 'native-default', label: t('settings.isDefault'), selection: { reasoningEnabled: null, thinkingBudget: null, reasoningEffort: null } });
    }
    if (levels.length) {
      intensityOptions.push(...levels.map(level => ({ key: `effort:${level}`, label: reasoningEffortLabel(t, level), selection: { reasoningEnabled: level !== 'none', thinkingBudget: null, reasoningEffort: level } })));
      if (budget?.enabled && currentBudget) {
        const tokens = currentBudget;
        intensityOptions.push({ key: `budget:${tokens}`, label: formatBudget(tokens), selection: { reasoningEnabled: true, thinkingBudget: tokens, reasoningEffort: null } });
      }
    } else if (intensityCapability.thinkingBudget?.enabled) {
      const budgets = thinkingBudgetOptions(intensityCapability);
      const custom = normalizeThinkingBudget(selected?.thinkingBudget ?? null, intensityCapability);
      if (custom != null && !budgets.includes(custom)) budgets.push(custom);
      intensityOptions.push(...budgets.sort((a, b) => a - b).map(budget => ({ key: `budget:${budget}`, label: formatBudget(budget), selection: { reasoningEnabled: true, thinkingBudget: budget, reasoningEffort: null } })));
    }
  }
  const intensityKey = budget?.enabled && currentBudget ? `budget:${currentBudget}`
    : providerControlsDefault && selected?.reasoningEffort == null ? 'native-default'
    : (intensityCapability?.nativeEffortLevels ?? intensityCapability?.effortLevels)?.length ? `effort:${selected?.reasoningEffort ?? defaultReasoningEffort(intensityCapability ?? null)}`
      : intensityCapability?.thinkingBudget?.enabled ? `budget:${selected?.thinkingBudget ?? defaultThinkingBudget(intensityCapability ?? null)}` : 'native-default';
  // Remember one prior fixed level across menu closes, without accumulating
  // conversation IDs or changing the model selection sent to the provider.
  const effortScope = JSON.stringify([conversationId, selected?.id, selected?.model]);
  const previousLevel = useRef<{ scope: string; key: string } | null>(null);
  useEffect(() => {
    if (pickerStep === 'reasoning' && intensityKey !== 'effort:persistent') {
      previousLevel.current = { scope: effortScope, key: intensityKey };
    }
  }, [effortScope, intensityKey, pickerStep]);
  const isSearching = normalizedQuery.length > 0;
  const visibleCount = isSearching
    ? searchModelRows.length
    : pickerStep === 'providers'
      ? providerRows.length
      : activeProviderModelRows.length;

  if (agentConfigs.length === 0 || !selected) {
    return null;
  }

  return (
    <div className="relative inline-flex shrink-0 overflow-hidden rounded-md border border-border/60 bg-surface-1/70">
      <button
        ref={providerTriggerRef}
        type="button"
        data-testid="agent-provider-picker-trigger"
        className={`flex h-7 w-7 shrink-0 items-center justify-center border-r border-border/60 transition-colors hover:bg-surface-2 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent/20 ${open && pickerStep === 'providers' ? 'bg-surface-2' : ''}`}
        aria-haspopup="dialog"
        aria-expanded={open && pickerStep === 'providers'}
        aria-label={t('settings.provider')}
        title={selected.name || selected.provider}
        onClick={() => { setPendingProvider(null); setQuery(''); setPickerStep('providers'); setOpen(!(open && pickerStep === 'providers')); }}
        onKeyDown={(event) => {
          if (event.key === 'ArrowDown') { event.preventDefault(); setPendingProvider(null); setQuery(''); setPickerStep('providers'); setOpen(true); }
        }}
      >
        <ProviderIcon provider={selected.provider} baseUrl={selected.baseUrl} providerId={findPresetForConfig(selected)?.id} size="sm" />
      </button>
      <button
        ref={triggerRef}
        type="button"
        data-testid="agent-model-picker-trigger"
        className={`group flex h-7 max-w-[6rem] shrink-0 cursor-pointer items-center gap-1 overflow-hidden border-r border-border/60 px-1.5 text-xs font-medium transition-colors duration-fast ease-out hover:bg-surface-2 focus-visible:bg-surface-2 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent/20 sm:max-w-[10rem] sm:gap-1.5 ${
          open && pickerStep === 'models' ? 'bg-surface-2 text-text-primary' : 'text-text-secondary hover:text-text-primary'
        }`}
        aria-haspopup="dialog"
        aria-expanded={open && pickerStep === 'models'}
        aria-label={t('settings.defaultModel')}
        title={selectedTitle}
        onClick={() => {
          setPendingProvider(null);
          if (open && pickerStep === 'models') {
            setOpen(false);
            return;
          }
          setActiveConfigId(selected.id);
          setActiveModelId(selected.model);
          setQuery('');
          setPickerStep('models');
          setOpen(true);
        }}
        onKeyDown={(event) => {
          if (event.key === 'ArrowDown' || event.key === 'Enter' || event.key === ' ') {
            event.preventDefault();
            setPendingProvider(null);
            setActiveConfigId(selected.id);
            setActiveModelId(selected.model);
            setQuery('');
            setPickerStep('models');
            setOpen(true);
          }
        }}
      >
        <span className="flex min-w-0 items-center">
          <span className="max-w-[9rem] truncate text-xs font-medium leading-4 text-text-secondary group-hover:text-text-primary">
            {selectedLabel}
          </span>
        </span>
        <ChevronDown className={`h-3 w-3 shrink-0 text-text-tertiary transition-transform group-hover:text-text-secondary ${open && pickerStep === 'models' ? 'rotate-180' : ''}`} />
      </button>

      {!canChangeReasoning && selectedModelRow?.providerRow.preset?.runtime && <span data-testid="native-reasoning-managed" title={t('chat.reasoningProviderManagedHint')} className="flex items-center gap-1 px-2 text-[10px] text-text-tertiary">
        <SlidersHorizontal className="h-3 w-3" aria-hidden="true" />{t('chat.reasoningProviderManaged')}
        {(selectedConfig?.reasoningEffort != null || selectedConfig?.thinkingBudget != null || selectedConfig?.reasoningEnabled != null) && <button
          type="button" data-testid="native-reasoning-reset" className="underline underline-offset-2 hover:text-text-primary"
          onClick={() => { setPendingProvider(null); if (selectedConfig) void onSelect({ config: selectedConfig, model: selectedConfig.model, reasoningEnabled: null, thinkingBudget: null, reasoningEffort: null }); }}
        >{t('settings.isDefault')}</button>}
      </span>}
      {canChangeReasoning && <button
        ref={reasoningTriggerRef}
        type="button"
        data-testid="agent-reasoning-picker-trigger"
        className={`group flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center gap-0 px-1.5 text-xs font-medium transition-colors duration-fast ease-out hover:bg-surface-2 focus-visible:bg-surface-2 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent/20 sm:w-auto sm:max-w-[6rem] sm:justify-start sm:gap-1.5 ${
          open && pickerStep === 'reasoning' ? 'bg-surface-2 text-text-primary' : 'text-text-secondary hover:text-text-primary'
        }`}
        aria-haspopup="dialog"
        aria-expanded={open && pickerStep === 'reasoning'}
        aria-label={t('settings.reasoningEffort')}
        title={selectedReasoningTitle}
        onClick={() => {
          setPendingProvider(null);
          if (open && pickerStep === 'reasoning') {
            setOpen(false);
            return;
          }
          setActiveConfigId(selected.id);
          setActiveModelId(selected.model);
          setQuery('');
          setPickerStep('reasoning');
          setOpen(true);
        }}
        onKeyDown={(event) => {
          if (event.key === 'ArrowDown' || event.key === 'Enter' || event.key === ' ') {
            event.preventDefault();
            setPendingProvider(null);
            setActiveConfigId(selected.id);
            setActiveModelId(selected.model);
            setQuery('');
            setPickerStep('reasoning');
            setOpen(true);
          }
        }}
      >
        {selectedTier ? <Zap className="h-3.5 w-3.5 shrink-0 fill-current text-accent" /> : <SlidersHorizontal className="h-3.5 w-3.5 shrink-0 text-accent" />}
        <span className="hidden min-w-0 sm:flex sm:items-center">
          <span className="max-w-[6rem] truncate text-xs font-medium leading-4 text-text-secondary group-hover:text-text-primary">
            {selectedReasoningLabel}
          </span>
        </span>
        <ChevronDown className={`hidden h-3 w-3 shrink-0 text-text-tertiary transition-transform group-hover:text-text-secondary sm:block ${open && pickerStep === 'reasoning' ? 'rotate-180' : ''}`} />
      </button>}

      {findPresetForConfig(selected)?.runtime && <SubscriptionUsagePopover key={`${conversationId}:${projectId}:${selected.id}:${selected.provider}:${selected.model}`}
        config={selected} conversationId={conversationId} projectId={projectId} />}

      {createPortal(
        <AnimatePresence>
          {open && (
            <motion.div
              ref={panelRef}
              data-testid="agent-model-picker-menu"
              initial={{ opacity: 0, y: 4, scale: 0.98 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: 4, scale: 0.98 }}
              transition={{ duration: 0.14, ease: [0.16, 1, 0.3, 1] }}
              className="fixed z-50 overflow-hidden rounded-lg border border-border/70 bg-surface-0 shadow-2xl shadow-black/25 ring-1 ring-white/[0.04]"
              style={panelStyle}
              role="dialog"
              aria-label={t('settings.defaultModel')}
            >
              {pickerStep !== 'reasoning' && (
                <>
                  <div className="flex items-center gap-2 border-b border-border/60 px-2.5 py-2">
                <div className="relative min-w-0 flex-1">
                  <Search className="pointer-events-none absolute left-2 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-text-tertiary" />
                  <input
                    ref={searchRef}
                    type="search"
                    value={query}
                    onChange={(event) => {
                      setPendingProvider(null);
                      setQuery(event.target.value);
                    }}
                    placeholder={t('settings.modelSearchPlaceholder')}
                    className="h-7 w-full rounded-md border border-border/60 bg-surface-1 pl-7 pr-2 text-xs text-text-primary outline-none transition-colors placeholder:text-text-tertiary focus:border-accent/60 focus:ring-1 focus:ring-accent/25"
                  />
                </div>
                {activeAccount && !activeProviderRow?.preset?.runtime &&
                  <button type="button" data-testid="agent-model-catalog-refresh" disabled={discovery?.failed === false}
                    title={t('settings.refreshModelCatalog')} aria-label={t('settings.refreshModelCatalog')}
                    className="rounded p-1 text-text-tertiary hover:bg-surface-2 disabled:opacity-40"
                    onClick={() => setRefresh(value => value + 1)}>
                    <RefreshCw className={discovery?.failed === false ? 'h-3.5 w-3.5 animate-spin' : 'h-3.5 w-3.5'}/>
                  </button>}
                <span className="shrink-0 rounded-md border border-border/50 bg-surface-1 px-1.5 py-0.5 text-[10px] tabular-nums text-text-tertiary">
                  {activeCatalog?.loading && !activeCatalog.models ? '…' : visibleCount}
                </span>
                  </div>

                  <div className="border-b border-border/50 px-2.5 py-1.5">
                    <div className="flex min-w-0 items-center gap-1 text-[10px] text-text-tertiary">
                  {(pickerStep !== 'providers' || isSearching) && (
                    <button
                      type="button"
                      onClick={() => {
                        setPendingProvider(null);
                        if (isSearching) {
                          setQuery('');
                          setPickerStep('providers');
                          return;
                        }
                        setPickerStep('providers');
                      }}
                      className="flex h-5 w-5 shrink-0 items-center justify-center rounded text-text-tertiary transition-colors hover:bg-surface-1 hover:text-text-primary"
                      aria-label="Back"
                    >
                      <ChevronLeft className="h-3.5 w-3.5" />
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => {
                      setPendingProvider(null);
                      setQuery('');
                      setPickerStep('providers');
                    }}
                    className={`rounded px-1.5 py-0.5 transition-colors ${
                      pickerStep === 'providers' && !isSearching
                        ? 'bg-accent-subtle text-accent'
                        : 'hover:bg-surface-1 hover:text-text-secondary'
                    }`}
                  >
                    {t('settings.provider')}
                  </button>
                  <span>/</span>
                  <button
                    type="button"
                    disabled={!activeProviderRow}
                    onClick={() => {
                      setPendingProvider(null);
                      setQuery('');
                      setPickerStep('models');
                    }}
                    className={`rounded px-1.5 py-0.5 transition-colors disabled:opacity-45 ${
                      (pickerStep === 'models' || isSearching)
                        ? 'bg-accent-subtle text-accent'
                        : 'hover:bg-surface-1 hover:text-text-secondary'
                    }`}
                  >
                    {t('settings.model')}
                  </button>
                    </div>
                  </div>
                </>
              )}

              {activeProviderRow?.preset?.runtime && pickerStep !== 'providers' && (
                <div data-testid="agent-model-catalog-status" role={activeCatalog?.error ? 'alert' : 'status'}
                  className="flex items-center gap-2 border-b border-border/60 px-3 py-2 text-xs text-text-tertiary">
                  {activeCatalog?.loading && <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin" />}
                  <span className="min-w-0 flex-1 break-words">{activeCatalog?.loading
                    ? t(activeCatalog.models ? 'settings.modelCatalogRefreshing' : 'settings.modelCatalogLoading')
                    : activeCatalog?.error ? `${t('settings.modelCatalogLoadFailed')}${activeCatalog.models ? ` ${t('settings.modelCatalogCached')}` : ''}`
                      : activeCatalog?.models?.length ? t('settings.modelCatalogReady') : t('settings.modelCatalogEmpty')}
                    {unavailableModel && <span className="block text-warning">{unavailableModel} · {t('settings.modelCredentialUnavailable')}</span>}
                  </span>
                  <button type="button" data-testid="agent-model-catalog-refresh" disabled={activeCatalog?.loading}
                    title={t('settings.refreshModelCatalog')} aria-label={t('settings.refreshModelCatalog')}
                    className="rounded p-1 hover:bg-surface-2 disabled:opacity-40"
                    onClick={() => void loadSubscriptionModels(activeProviderRow.config.provider, true, activeProviderRow.preset?.runtime === 'acp' ? activeProviderRow.config.id : undefined, activeProviderRow.config.model).catch(() => {})}>
                    <RefreshCw className="h-3.5 w-3.5" />
                  </button>
                </div>
              )}
              <div className={`${pickerStep === 'reasoning' ? 'max-h-[inherit]' : 'h-[19rem]'} min-w-0 overflow-hidden`}>
                {!isSearching && pickerStep === 'providers' && (
                  <div className="h-full overflow-y-auto p-1.5">
                    {(['api', 'agents'] as const).map(kind => <div key={kind}>
                    {providerRows.some(row => Boolean(row.preset?.runtime) === (kind === 'agents')) && <div className="px-2 pb-1 pt-2 text-[10px] font-medium text-text-tertiary">
                      {t(kind === 'api' ? 'settings.apiConnections' : 'settings.externalAgents')}
                    </div>}
                    {providerRows.filter(row => Boolean(row.preset?.runtime) === (kind === 'agents')).map((row) => {
                      const active = row.config.id === activeConfigId;
                      return (
                        <button
                          key={row.config.id}
                          type="button"
                          data-testid={`agent-model-provider-${row.config.id}`}
                          onMouseEnter={() => {
                            setActiveConfigId(row.config.id);
                            setActiveModelId(row.config.model);
                          }}
                          onClick={() => {
                            setPendingProvider(null);
                            setActiveConfigId(row.config.id);
                            setActiveModelId(row.config.model);
                            if (row.preset?.runtime) {
                              setPendingProvider({ configId: row.config.id, model: row.config.model, conversationId });
                            } else {
                              const saved = savedModelRow(allModelRows, row.config);
                              if (saved && !row.savedModelRetired) {
                                applyModelSelection(saved);
                                return;
                              }
                            }
                            setQuery('');
                            setPickerStep('models');
                          }}
                          className={`grid w-full grid-cols-[1.75rem_minmax(0,1fr)_auto] items-center gap-2 rounded-md px-2 py-1.5 text-left transition-colors ${
                            active
                              ? 'bg-accent-subtle text-text-primary ring-1 ring-accent/25'
                              : 'text-text-secondary hover:bg-surface-1 hover:text-text-primary'
                          }`}
                        >
                          <ProviderIcon
                            provider={row.config.provider}
                            providerId={row.preset?.id}
                            baseUrl={row.config.baseUrl}
                            size="sm"
                          />
                          <span className="min-w-0">
                            <span className="block truncate text-xs font-medium text-text-primary">
                              {row.label}
                            </span>
                            <span className="block truncate text-[10px] leading-3 text-text-tertiary">
                              {row.config.model}
                            </span>
                          </span>
                          <ChevronDown className="-rotate-90 h-3.5 w-3.5 text-text-tertiary" />
                        </button>
                      );
                    })}
                    </div>)}
                  </div>
                )}

                {(isSearching || pickerStep === 'models') && (
                  <div className="h-full overflow-y-auto p-1.5">
                    {visibleModelRows.length > 0 ? (
                      <WindowedRows rows={visibleModelRows} rowKey={row => row.key} estimate={44}>{row => {
                        const active = row.providerRow.config.id === activeConfigId && row.model.id === activeModelId;
                        const current =
                          selectedConfig?.id === row.providerRow.config.id &&
                          selectedConfig.model === row.model.id;
                        const reasoningAvailable = row.reasoning !== null;
                        return (
                          <button
                            type="button"
                            data-testid={`agent-model-option-${row.providerRow.config.id}-${row.model.id}`}
                            disabled={activeCatalog?.loading && pendingProvider?.configId === row.providerRow.config.id}
                            onMouseEnter={() => {
                              setActiveConfigId(row.providerRow.config.id);
                              setActiveModelId(row.model.id);
                            }}
                            onClick={() => {
                              setActiveConfigId(row.providerRow.config.id);
                              setActiveModelId(row.model.id);
                              applyModelSelection(row);
                            }}
                            className={`grid w-full grid-cols-[1.75rem_minmax(0,1fr)_auto] items-center gap-2 rounded-md px-2 py-1.5 text-left transition-colors ${
                              active
                                ? 'bg-surface-2 text-text-primary ring-1 ring-border/70'
                                : 'text-text-secondary hover:bg-surface-1 hover:text-text-primary'
                            }`}
                          >
                            <ProviderIcon
                              provider={row.providerRow.config.provider}
                              model={row.model.id}
                              providerId={row.providerRow.preset?.id}
                              baseUrl={row.providerRow.config.baseUrl}
                              size="sm"
                            />
                            <span className="min-w-0">
                              <span className={`block text-xs font-medium text-text-primary ${hasVisibleContributorDisclosure(row.model) ? "whitespace-normal break-words" : "truncate"}`}>
                                {row.model.name}
                              </span>
                              <span className="mt-0.5 block truncate text-[10px] leading-3 text-text-tertiary">
                                {isSearching ? `${row.providerRow.label} / ${row.model.id}` : row.model.id}
                              </span>
                            </span>
                            <span className="flex items-center gap-1">
                              {reasoningAvailable && <SlidersHorizontal className="h-3 w-3 text-accent" />}
                              {current && <Check className="h-3.5 w-3.5 text-accent" />}
                            </span>
                          </button>
                        );
                      }}</WindowedRows>
                    ) : (
                      activeCatalog?.loading ? (
                        <div aria-hidden="true" className="space-y-3 px-3 py-4">
                          {[0, 1, 2, 3].map(index => <div key={index} className="h-7 animate-pulse rounded bg-surface-2" />)}
                        </div>
                      ) : <div className="px-3 py-8 text-center text-xs text-text-tertiary">{t('settings.modelSearchNoResults')}</div>
                    )}
                  </div>
                )}

                {!isSearching && pickerStep === 'reasoning' && (
                  <div className="flex max-h-[inherit] min-w-0 flex-col p-2">
                    {activeModelRow ? (
                      <>
                        <div className="grid grid-cols-[1.75rem_minmax(0,1fr)] items-center gap-2 border-b border-border/50 pb-2">
                          <ProviderIcon
                            provider={activeModelRow.providerRow.config.provider}
                            model={activeModelRow.model.id}
                            providerId={activeModelRow.providerRow.preset?.id}
                            baseUrl={activeModelRow.providerRow.config.baseUrl}
                            size="sm"
                          />
                          <div className="min-w-0">
                            <div className="truncate text-xs font-medium text-text-primary">
                              {activeModelRow.model.name}
                            </div>
                            <div className="mt-0.5 truncate text-[10px] text-text-tertiary">
                              {activeModelRow.providerRow.label} / {activeModelRow.model.id}
                            </div>
                          </div>
                        </div>

                        <div aria-busy={Boolean(pendingSelection)} className="min-h-0 min-w-0 flex-1 overflow-y-auto py-2">
                          <ServiceTierButtons tiers={activeTiers} value={activeTier}
                            onChange={serviceTier => void applyReasoningSelection({ serviceTier }, true)} />
                          <ReasoningIntensity key={effortScope} options={intensityOptions} selectedKey={intensityKey} serviceTier={activeTier}
                            previousLevel={previousLevel.current?.scope === effortScope ? previousLevel.current.key : undefined}
                            onSelect={key => { const option = intensityOptions.find(option => option.key === key); return option ? applyReasoningSelection(option.selection, true) : false; }}>
                          {!activeModelRow.reasoning ? (
                            <p className="text-[11px] leading-4 text-text-tertiary">
                              {t(reasoningStatus)}
                            </p>
                          ) : (activeModelRow.reasoning.nativeEffortLevels ?? activeModelRow.reasoning.effortLevels)?.length || (!activeModelRow.reasoning.thinkingBudget?.enabled && intensityOptions.length > 0) ? (
                            <div className="grid gap-1">
                              {intensityOptions.map(option => <button type="button" key={option.key}
                                data-testid={`agent-model-reasoning-${option.selection.reasoningEffort ?? option.key}`}
                                onClick={() => applyReasoningSelection(option.selection)}
                                className={`flex h-7 items-center justify-between rounded-md px-2 text-xs transition-colors ${intensityKey === option.key ? 'bg-accent-subtle text-text-primary ring-1 ring-accent/25' : 'text-text-secondary hover:bg-surface-1 hover:text-text-primary'}`}>
                                <span className="truncate">{option.label}</span>
                                {intensityKey === option.key && <Check className="h-3.5 w-3.5 text-accent" />}
                              </button>)}
                            </div>
                          ) : activeModelRow.reasoning.thinkingBudget?.enabled ? (
                            <div className="space-y-2">
                              {activeModelRow.reasoning.mode === 'always' ? (
                                <p className="text-[11px] leading-4 text-text-tertiary">
                                  {t('settings.reasoningAlwaysOn')}
                                </p>
                              ) : null}
                              <div className="grid grid-cols-2 gap-1">
                                {thinkingBudgetOptions(activeModelRow.reasoning).map((budget) => {
                                  const current =
                                    selectedConfig?.id === activeModelRow.providerRow.config.id &&
                                    selectedConfig.model === activeModelRow.model.id &&
                                    selectedConfig.thinkingBudget === budget;
                                  return (
                                    <button
                                      key={budget}
                                      type="button"
                                      onClick={() => {
                                        applyReasoningSelection({
                                          reasoningEnabled: true,
                                          thinkingBudget: budget,
                                          reasoningEffort: null,
                                        });
                                      }}
                                      className={`h-7 rounded-md px-2 text-xs transition-colors ${
                                        current
                                          ? 'bg-accent-subtle text-text-primary ring-1 ring-accent/25'
                                          : 'text-text-secondary hover:bg-surface-1 hover:text-text-primary'
                                      }`}
                                    >
                                      {formatBudget(budget)}
                                    </button>
                                  );
                                })}
                              </div>
                            </div>
                          ) : activeModelRow.reasoning ? (
                            <p className="text-[11px] leading-4 text-text-tertiary">
                              {t('settings.reasoningAlwaysOn')}
                            </p>
                          ) : (
                            <p className="text-[11px] leading-4 text-text-tertiary">
                              {t('settings.reasoningUnsupported')}
                            </p>
                          )}
                          </ReasoningIntensity>
                        </div>

                        {budgetEditor && (hasEffortLevels
                          ? <details key={activeModelRow.key} className="border-t border-border/50 pt-2 text-xs">
                              <summary className="cursor-pointer text-text-secondary">{t('settings.thinkingBudget')}</summary>
                              {budgetEditor}
                            </details>
                          : budgetEditor)}
                      </>
                    ) : unavailableModel ? (
                      <button type="button" className="rounded-md px-2 py-2 text-xs text-accent hover:bg-surface-2"
                        onClick={() => setPickerStep('models')}>{t('settings.selectModel')}</button>
                    ) : !activeCatalog?.loading && !activeCatalog?.error && (
                      <div className="px-2 py-8 text-center text-xs text-text-tertiary">
                        {t('settings.modelSearchNoResults')}
                      </div>
                    )}
                  </div>
                )}
              </div>
            </motion.div>
          )}
        </AnimatePresence>,
        overlayRoot ?? document.body,
      )}
    </div>
  );
}
