import { SettingsRow } from './SettingsRow';
import { AlertTriangle, Brain, CheckCircle, KeyRound, Loader2, RefreshCw, Save, XCircle, Zap } from 'lucide-react';
import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { NexaSelect } from '../ui/overlay';
import { useTranslation } from '../../i18n';
import {
  defaultEmbeddingModel,
  EMBEDDING_PROVIDER_PRESETS,
  findEmbeddingProviderPreset,
  embeddingApiKeyRequired,
  embeddingDimensionsValid,
} from '../../lib/embeddingProviderPresets';
import { ProviderIcon } from '../../lib/providerIcons';
import {
  featureCredential,
  providerCredentialScope,
} from '../../lib/providerCredentials';
import type { EmbedderConfig } from '../../types/embedder';
import type { AgentConfig } from '../../types/conversation';
import type { ScanProgress } from '../../types/ingest';
import { Badge } from '../ui/Badge';
import { Button } from '../ui/Button';
import { TabButton, TabStrip } from '../ui/TabStrip';
import { Input } from '../ui/Input';
import { Section } from './SettingsSection';
import { SharedCredentialNotice } from './SharedCredentialNotice';
import { ModelDescriptorBadges } from './ModelDescriptorBadges';
import { EmbeddingTiming } from '../sources/EmbeddingTiming';
import { CatalogModelPicker } from './CatalogModelPicker';

interface EmbeddingConfigSectionProps {
  embedConfig: EmbedderConfig | null;
  localModelReady: boolean | null;
  testLoading: boolean;
  embedSaveLoading: boolean;
  rebuildEmbedLoading: boolean;
  embedRebuildProgress: ScanProgress | null;
  agentConfigs: AgentConfig[];
  onConfigChange: (config: EmbedderConfig) => void;
  onMarkDirty: () => void;
  onTestConnection: (config?: EmbedderConfig) => void;
  onSave: (config?: EmbedderConfig) => void;
  onRebuild: () => void;
}

export function EmbeddingConfigSection({
  embedConfig,
  localModelReady,
  testLoading,
  embedSaveLoading,
  rebuildEmbedLoading,
  embedRebuildProgress,
  agentConfigs,
  onConfigChange,
  onMarkDirty,
  onTestConnection,
  onSave,
  onRebuild,
}: EmbeddingConfigSectionProps) {
  const { t } = useTranslation();
  const [manualModel, setManualModel] = useState<boolean | null>(null);
  const [indexStatus, setIndexStatus] = useState<{ totalChunks: number; indexedChunks: number; needsRebuild: boolean } | null>(null);
  const activeApiPreset = embedConfig?.provider === 'api'
    ? findEmbeddingProviderPreset(embedConfig.apiBaseUrl)
    : null;
  const modelId = embedConfig?.apiModel.trim() ?? '';
  const selectedModel = activeApiPreset?.models.find(
    (model) => model.id === modelId || model.descriptor.aliases.includes(modelId),
  );
  const selectedModelDescriptor = selectedModel?.descriptor;
  const retiredModel = selectedModelDescriptor?.lifecycle === 'removed';
  const wrongDimensions = embedConfig?.provider === 'api' &&
    !embeddingDimensionsValid(selectedModel,embedConfig.vectorDimensions);

  useEffect(() => {
    setIndexStatus(null);
    if (embedConfig?.provider !== 'api' || !modelId || !embedConfig.apiBaseUrl.trim()
      || retiredModel || wrongDimensions || embedSaveLoading || rebuildEmbedLoading) return;
    let disposed = false;
    const timer = setTimeout(() => {
      void invoke<typeof indexStatus>('get_embedding_index_status_cmd', { config: { ...embedConfig, apiKey: '' } })
        .then(status => { if (!disposed) setIndexStatus(status); })
        .catch(() => {});
    }, 150);
    return () => { disposed = true; clearTimeout(timer); };
  }, [embedConfig?.provider, embedConfig?.apiBaseUrl, modelId, embedConfig?.vectorDimensions, retiredModel, wrongDimensions, embedSaveLoading, rebuildEmbedLoading]);

  const updateConfig = (patch: Partial<EmbedderConfig>) => {
    if (!embedConfig) return;
    onConfigChange({ ...embedConfig, ...(('apiBaseUrl' in patch || 'apiKey' in patch || 'provider' in patch) && { connectionId: null }), ...patch });
    onMarkDirty();
  };

  const sharedKeySource = embedConfig && activeApiPreset
    ? featureCredential(
        agentConfigs, 'embedding', [activeApiPreset],
        activeApiPreset.provider,
        embedConfig.apiBaseUrl, embedConfig.connectionId,
      )
    : null;
  const resolvedApiKey = embedConfig?.apiKey.trim() || sharedKeySource?.apiKey.trim() || '';
  const materializedConfig = embedConfig
    ? { ...embedConfig, apiKey: resolvedApiKey }
    : null;

  const applyApiPreset = (presetId: string) => {
    const preset = EMBEDDING_PROVIDER_PRESETS.find((candidate) => candidate.id === presetId);
    if (!preset || !embedConfig) return;
    const model = defaultEmbeddingModel(preset);
    setManualModel(false);
    const preservesCredential = activeApiPreset &&
      providerCredentialScope(activeApiPreset.provider, embedConfig.apiBaseUrl) ===
        providerCredentialScope(preset.provider, preset.baseUrl);
    updateConfig({
      apiBaseUrl: preset.baseUrl,
      apiModel: model?.id ?? '',
      vectorDimensions: model?.dimensions ?? embedConfig.vectorDimensions,
      apiKey: preservesCredential ? embedConfig.apiKey : '',
    });
  };

  const applyApiModel = (modelId: string) => {
    const model = activeApiPreset?.models.find((candidate) => candidate.id === modelId);
    updateConfig({
      apiModel: modelId,
      ...(model ? { vectorDimensions: model.dimensions } : {}),
    });
  };

  return (
    <Section
      icon={<Brain size={20} />}
      title={t('settings.embeddingSection')}
      delay={0.06}
      collapsible
      defaultOpen
      summary={embedConfig ? (
        <span className="rounded-full border border-border/60 bg-surface-2 px-2 py-1 text-[11px] text-text-secondary">
          {t(embedConfig.provider === 'api' ? 'settings.embeddingApi' : embedConfig.provider === 'local' ? 'settings.embeddingLocal' : 'settings.embeddingTfidf')}
        </span>
      ) : undefined}
    >
      {embedConfig && (
        <div className="min-w-0 space-y-3">
          {/* Provider pills */}
          <div>
            <p className="mb-2 text-sm font-medium text-text-primary">{t('settings.embeddingProvider')}</p>
            <TabStrip className="inline-flex rounded-full border border-border bg-surface-1 p-0.5" indicator="inset-0 rounded-full bg-accent shadow-sm">
              {(['local', 'api', 'tfidf'] as const).map((provider) => (
                <TabButton
                  key={provider}
                  selected={embedConfig.provider === provider}
                  onClick={() => updateConfig({ provider })}
                  className="rounded-full px-4 py-1.5 text-xs font-medium text-text-tertiary hover:text-text-secondary aria-pressed:text-white"
                >
                  {provider === 'local'
                    ? t('settings.embeddingLocal')
                    : provider === 'api'
                      ? t('settings.embeddingApi')
                      : t('settings.embeddingTfidf')}
                </TabButton>
              ))}
            </TabStrip>
          </div>

          {/* Local model status */}
          {embedConfig.provider === 'local' && (
            <div className="nexa-tab-panel rounded-lg border border-border bg-surface-2 p-4 space-y-3">
              <div className="flex items-center justify-between">
                <p className="text-sm font-medium text-text-primary">{t('settings.embeddingLocalModel')}</p>
                <div className="flex items-center gap-2 text-sm">
                  {localModelReady === null ? (
                    <Loader2 size={14} className="animate-spin text-text-tertiary" />
                  ) : localModelReady ? (
                    <Badge variant="default" className="gap-1">
                      <CheckCircle size={12} className="text-success" />
                      {t('settings.embeddingDownloaded')}
                    </Badge>
                  ) : (
                    <Badge variant="default" className="gap-1">
                      <XCircle size={12} className="text-danger" />
                      {t('settings.embeddingNotDownloaded')}
                    </Badge>
                  )}
                </div>
              </div>
              <p className="text-xs text-text-tertiary">
                {embedConfig.localModel === 'Qwen3Embedding06B'
                  ? t('settings.embeddingModelBest')
                  : embedConfig.localModel === 'MultilingualE5Base'
                    ? t('settings.embeddingModelQuality')
                    : t('settings.embeddingModelLight')}
              </p>
            </div>
          )}

          {/* API panel */}
          {embedConfig.provider === 'api' && (
            <div className="nexa-tab-panel rounded-lg border border-border bg-surface-2 p-4 space-y-3">
              <div className="space-y-2">
                <SettingsRow label={t('settings.provider')}>
                  <NexaSelect
                    aria-label={t('settings.provider')}
                    value={activeApiPreset?.id ?? 'custom'}
                    onChange={(event) => applyApiPreset(event.target.value)}
                    className="h-10 w-full cursor-pointer rounded-md border border-border bg-surface-1 px-3.5 text-sm text-text-primary transition-colors hover:border-border-hover focus:border-accent focus:outline-none focus:ring-1 focus:ring-accent/30"
                  >
                    {EMBEDDING_PROVIDER_PRESETS.map((preset) => (
                      <option key={preset.id} value={preset.id}>{preset.name}</option>
                    ))}
                  </NexaSelect>
                </SettingsRow>
                {activeApiPreset && (
                  <div className="flex items-start gap-2 rounded-md border border-border/60 bg-surface-1/60 p-2.5">
                    <ProviderIcon
                      provider={activeApiPreset.provider}
                      providerId={activeApiPreset.id}
                      baseUrl={activeApiPreset.baseUrl}
                      size="sm"
                    />
                    <p className="text-xs leading-5 text-text-tertiary">{activeApiPreset.description}</p>
                  </div>
                )}
              </div>
              <div className="space-y-2">
                <label className="text-sm font-medium text-text-primary">{t('settings.embeddingApiKey')}</label>
                <div className="relative">
                  <KeyRound size={14} className="absolute left-3 top-1/2 -translate-y-1/2 text-text-tertiary" />
                  <Input
                    type="password"
                    aria-label={t('settings.embeddingApiKey')}
                    value={embedConfig.apiKey}
                    onChange={(e) => updateConfig({ apiKey: e.target.value })}
                    className="pl-9"
                    placeholder="sk-..."
                  />
                </div>
                <SharedCredentialNotice
                  source={sharedKeySource}
                  hasOwnKey={Boolean(embedConfig.apiKey.trim())}
                  onApply={() => updateConfig({ apiKey: sharedKeySource?.apiKey ?? '' })}
                  onReset={() => updateConfig({ apiKey: '' })}
                />
              </div>
              <div className="space-y-2">
                <SettingsRow label={t('settings.embeddingBaseUrl')}>
                  <Input
                    value={embedConfig.apiBaseUrl}
                    aria-label={t('settings.embeddingBaseUrl')}
                    onChange={(e) => updateConfig({ apiBaseUrl: e.target.value })}
                    placeholder="https://api.openai.com/v1"
                  />
                </SettingsRow>
              </div>
              <div className="space-y-2">
                <label className="text-sm font-medium text-text-primary">{t('settings.embeddingModel')}</label>
                {activeApiPreset && activeApiPreset.models.length > 0 && <label className="flex items-center gap-2 text-xs text-text-secondary">
                  <input type="checkbox" checked={manualModel ?? !selectedModel} onChange={event => setManualModel(event.target.checked)} />
                  {t('settings.embeddingCustomModel')}
                </label>}
                {activeApiPreset && activeApiPreset.models.length > 0 && !(manualModel ?? !selectedModel) ? (
                  <CatalogModelPicker
                    value={embedConfig.apiModel}
                    onValueChange={applyApiModel}
                    models={activeApiPreset.models.map((model) => ({ ...model, secondary: `${model.dimensions}d` }))}
                    surface="embedding"
                  />
                ) : (
                  <Input
                    aria-label={t('settings.embeddingModel')}
                    value={embedConfig.apiModel}
                    onChange={(e) => updateConfig({ apiModel: e.target.value })}
                    placeholder="text-embedding-3-small"
                  />
                )}
                <ModelDescriptorBadges descriptor={selectedModelDescriptor} surface="embedding" />
                {retiredModel && <p role="status" className="text-xs text-warning">{t('settings.retiredModelSelection', { model: modelId })}</p>}
              </div>
              <SettingsRow label={t('settings.embeddingDimensions')}>
                  {selectedModel?.allowedDimensions?.length ? <NexaSelect
                    value={String(embedConfig.vectorDimensions)}
                    onChange={event => updateConfig({ vectorDimensions: Number(event.target.value) })}
                    className="h-10 w-full rounded-md border border-border bg-surface-1 px-3 text-sm"
                    aria-label={t('settings.embeddingDimensions')}
                  >{wrongDimensions && <option disabled value={embedConfig.vectorDimensions}>{embedConfig.vectorDimensions}</option>}
                    {selectedModel.allowedDimensions.map(dimension => <option key={dimension} value={dimension}>{dimension}</option>)}</NexaSelect> : <Input
                    type="number"
                    aria-label={t('settings.embeddingDimensions')}
                    min={selectedModel?.minDimensions ?? 1}
                    aria-invalid={wrongDimensions}
                    value={embedConfig.vectorDimensions}
                    onChange={(event) => updateConfig({ vectorDimensions: Math.max(1, Number(event.target.value) || 1) })}
                    disabled={Boolean(selectedModel && !selectedModel.supportsDimensionOverride)}
                    max={selectedModel?.supportsDimensionOverride ? selectedModel.maxDimensions ?? selectedModel.dimensions : 65536}
                  />}
                </SettingsRow>
              {wrongDimensions && <div role="alert" className="flex items-center gap-2 text-xs text-warning">
                <AlertTriangle size={14} />
                <span>{t('settings.embeddingDimensions')} · {embedConfig.vectorDimensions}d</span>
                {selectedModel && <Button size="sm" variant="secondary" data-testid="embedding-restore-dimensions"
                  onClick={() => updateConfig({vectorDimensions:selectedModel.dimensions})}>
                  {t('settings.embeddingDimensions')} → {selectedModel.dimensions}d
                </Button>}
              </div>}
              <Button
                variant="secondary"
                size="sm"
                icon={testLoading ? <Loader2 size={14} className="animate-spin" /> : <Zap size={14} />}
                loading={testLoading}
                onClick={() => onTestConnection((embedConfig?.connectionId ? embedConfig : materializedConfig) ?? undefined)}
                disabled={retiredModel || wrongDimensions || (!resolvedApiKey && embeddingApiKeyRequired(embedConfig.apiBaseUrl)) || !embedConfig.apiBaseUrl.trim() || !modelId}
              >
                {t('settings.embeddingTestConnection')}
              </Button>
            </div>
          )}

          {/* TF-IDF warning */}
          {embedConfig.provider === 'tfidf' && (
            <div className="nexa-tab-panel flex items-start gap-2 rounded-lg border border-warning/30 bg-warning/5 p-3">
              <AlertTriangle size={16} className="mt-0.5 shrink-0 text-warning" />
              <p className="text-sm text-warning">{t('settings.embeddingTfidfWarning')}</p>
            </div>
          )}

          {/* Provider change warning + actions */}
          <div className="space-y-3 border-t border-border pt-4">
            <p className="text-xs leading-5 text-text-tertiary">{t('settings.embeddingStorageInfo')}</p>
            {indexStatus && <p role="status" data-testid="embedding-index-status" className={`text-xs ${indexStatus.needsRebuild ? 'text-warning' : 'text-text-secondary'}`}>
              {t('settings.embeddingIndexCoverage', { indexed: String(indexStatus.indexedChunks), total: String(indexStatus.totalChunks) })}
              {indexStatus.needsRebuild && <> {t('settings.embeddingIndexRebuildRequired')}</>}
            </p>}
            <div className="flex items-start gap-2 rounded-lg border border-warning/30 bg-warning/5 p-3">
              <AlertTriangle size={16} className="mt-0.5 shrink-0 text-warning" />
              <p className="text-sm text-warning">{t('settings.embeddingProviderChangeWarning')}</p>
            </div>
            <div data-settings-actions className="flex items-center gap-3">
              <Button
                variant="primary"
                size="sm"
                icon={<Save size={16} />}
                loading={embedSaveLoading}
                disabled={retiredModel || wrongDimensions}
                onClick={() => onSave((embedConfig?.connectionId ? embedConfig : materializedConfig) ?? undefined)}
              >
                {t('settings.embeddingSave')}
              </Button>
              <Button
                variant="secondary"
                size="sm"
                icon={rebuildEmbedLoading ? <Loader2 size={16} className="animate-spin" /> : <RefreshCw size={16} />}
                loading={rebuildEmbedLoading}
                disabled={retiredModel || wrongDimensions}
                onClick={onRebuild}
              >
                {rebuildEmbedLoading ? t('settings.embeddingRebuilding') : t('settings.embeddingRebuild')}
              </Button>
            </div>
            {embedRebuildProgress && (
              <div className="mt-2">
                <div className="flex items-center gap-2 text-xs text-muted">
                  <RefreshCw size={12} className="animate-spin" />
                  <span>{embedRebuildProgress.current}/{embedRebuildProgress.total}</span>
                </div>
                {embedRebuildProgress.total > 0 && (
                  <div className="w-full bg-surface-3 rounded h-1 mt-1">
                    <div
                      className="bg-accent h-1 rounded transition-all duration-300"
                      style={{ width: `${Math.min(100, (embedRebuildProgress.current / embedRebuildProgress.total) * 100)}%` }}
                    />
                  </div>
                )}
                <EmbeddingTiming estimate={embedRebuildProgress.embedding} />
              </div>
            )}
          </div>
        </div>
      )}
    </Section>
  );
}
