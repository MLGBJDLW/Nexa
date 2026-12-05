import { useState, useCallback } from 'react';
import { motion } from 'framer-motion';
import { Brain, CheckCircle, Eye, EyeOff, Loader2 } from 'lucide-react';
import { toast } from 'sonner';
import { Button } from '../ui/Button';
import { Input } from '../ui/Input';
import { WizardFooter } from './WizardFooter';
import { useTranslation } from '../../i18n';
import { catalogModelsForSnapshot, PROVIDER_PRESETS, type ProviderPreset } from '../../lib/providerPresets';
import { ProviderIcon } from '../../lib/providerIcons';
import * as api from '../../lib/api';
import { ProviderCapabilityPrompt } from '../settings/ProviderCapabilityPrompt';
import type { AgentConfig, SaveAgentConfigInput } from '../../types/conversation';
import type { ConnectionTestResult } from './useWizardState';
import { saveProviderModelCatalog } from '../../lib/providerModelCatalog';
import { resolveExplicitModelSelection } from '../../lib/modelCatalog';
import { CatalogModelPicker } from '../settings/CatalogModelPicker';

interface Step3ProviderProps {
  savedAccount: AgentConfig | null;
  onSavedAccount: (account: AgentConfig) => void;
  onNext: () => void;
  onPrev: () => void;
  onSkip: () => void;
  selectedPreset: ProviderPreset | null;
  apiKey: string;
  providerSaved: boolean;
  connectionTest: ConnectionTestResult;
  onPresetChange: (preset: ProviderPreset | null) => void;
  onApiKeyChange: (value: string) => void;
  onTestResult: (result: ConnectionTestResult, saved: boolean) => void;
}

const WIZARD_PROVIDER_IDS = ['openai', 'anthropic', 'google', 'ollama', 'strata'] as const;

function wizardConnectionInput(
  preset: ProviderPreset, apiKey: string, savedAccount: AgentConfig | null, model?: ProviderPreset['models'][number],
): SaveAgentConfigInput {
  return {
    id: savedAccount?.id ?? null,
    name: preset.name,
    provider: preset.provider,
    apiKey: apiKey.trim(),
    baseUrl: preset.baseUrl,
    model: model?.id ?? '',
    providerEndpointId: model?.descriptor.endpointIds[0] ?? null,
    modelId: model?.descriptor.id ?? null,
    temperature: null,
    maxTokens: null,
    contextWindow: null,
    isDefault: true,
    reasoningEnabled: null,
    thinkingBudget: null,
    reasoningEffort: null,
    maxIterations: null,
    summarizationModel: null,
    summarizationProvider: null,
    imageGenerationModel: null,
    subagentAllowedTools: null,
  };
}

/**
 * Step 3 — LLM provider configuration.
 *
 * Reuses {@link api.testAgentConnection} + {@link api.saveAgentConfig} so
 * the config persisted here is immediately available on the Settings page.
 */
export function Step3Provider({
  savedAccount,
  onSavedAccount,
  onNext,
  onPrev,
  onSkip,
  selectedPreset,
  apiKey,
  providerSaved,
  connectionTest,
  onPresetChange,
  onApiKeyChange,
  onTestResult,
}: Step3ProviderProps) {
  const { t } = useTranslation();
  const [showApiKey, setShowApiKey] = useState(false);
  const [linkSource, setLinkSource] = useState<AgentConfig | null>(null);
  const [testing, setTesting] = useState(false);
  const [selectedModelId, setSelectedModelId] = useState('');
  const [discovering, setDiscovering] = useState(false);
  const [discoveredModels, setDiscoveredModels] = useState<ProviderPreset['models']>([]);
  const discoverLocal = selectedPreset?.id === 'strata' || selectedPreset?.id === 'ollama';
  const models = discoverLocal ? discoveredModels : selectedPreset?.models;

  const refreshLocalModels = async () => {
    if (!discoverLocal || !selectedPreset) return;
    setDiscovering(true);
    setDiscoveredModels([]);
    setSelectedModelId('');
    onTestResult(null, false);
    try {
      const snapshot = await api.refreshProviderModelCatalog(wizardConnectionInput(selectedPreset, apiKey, null));
      if (snapshot.liveDiscoverySucceeded) {
        setDiscoveredModels(catalogModelsForSnapshot(snapshot));
        toast.success(t('settings.modelCatalogRefreshed', { count: snapshot.models.length }));
      } else {
        toast.error(t('settings.modelCatalogRefreshFailed'));
      }
    } catch {
      toast.error(t('settings.modelCatalogRefreshFailed'));
    } finally {
      setDiscovering(false);
    }
  };

  const presets = WIZARD_PROVIDER_IDS
    .map(id => PROVIDER_PRESETS.find(p => p.id === id))
    .filter((p): p is ProviderPreset => Boolean(p));

  const handleTest = useCallback(async () => {
    if (!selectedPreset) return;
    // Ollama / local providers may not require a key – guard separately.
    if (selectedPreset.requiresApiKey && !apiKey.trim()) return;

    setTesting(true);
    onTestResult(null, false);
    try {
      const selectedModel = resolveExplicitModelSelection(models ?? [], selectedModelId);
      if (!selectedModel) return;
      const previous = savedAccount?.provider === selectedPreset.provider && savedAccount.baseUrl === selectedPreset.baseUrl
        ? savedAccount : null;
      const config = wizardConnectionInput(selectedPreset, apiKey, previous, selectedModel);
      const catalog = await api.testAgentConnection(config);
      if (catalog.models.length > 0) {
        const saved = await api.saveAgentConfig(config);
        saveProviderModelCatalog(catalog, config.apiKey);
        if (saved?.id) {
          onSavedAccount(saved);
          if (config.apiKey.trim() && previous?.apiKey !== config.apiKey) setLinkSource(saved);
        }
        onTestResult('success', true);
        toast.success(t('wizard.connectionSuccess'));
      } else {
        onTestResult('failed', false);
        toast.error(t('wizard.connectionFailed'));
      }
    } catch {
      onTestResult('failed', false);
      toast.error(t('wizard.connectionFailed'));
    } finally {
      setTesting(false);
    }
  }, [selectedPreset, selectedModelId, models, apiKey, savedAccount, onSavedAccount, onTestResult, t]);

  const needsKey = selectedPreset?.requiresApiKey ?? false;
  const canTest = Boolean(selectedPreset && selectedModelId)
    && (!needsKey || apiKey.trim().length > 0);

  return (
    <motion.div
      key="step3"
      initial={{ opacity: 0, y: 8 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, y: -8 }}
      transition={{ duration: 0.2 }}
      className="flex flex-col items-center text-center"
    >
      {linkSource && <ProviderCapabilityPrompt source={linkSource} onDismiss={() => setLinkSource(null)} />}
      <div className="w-14 h-14 rounded-2xl bg-accent/10 flex items-center justify-center mb-6">
        <Brain size={28} className="text-accent" />
      </div>
      <h2 className="text-2xl font-semibold text-text-primary mb-2">
        {t('wizard.providerTitle')}
      </h2>
      <p className="text-sm text-text-tertiary mb-6 max-w-md">
        {t('wizard.providerDescription')}
      </p>

      <div className="w-full grid grid-cols-2 sm:grid-cols-4 gap-2 mb-4">
        {presets.map(p => (
          <button
            key={p.id}
            type="button"
            disabled={testing || discovering}
            onClick={() => {
              if (selectedPreset?.id !== p.id) onApiKeyChange('');
              onPresetChange(p);
              setDiscoveredModels([]);
              setSelectedModelId('');
              onTestResult(null, false);
            }}
            className={`rounded-lg border px-3 py-2.5 text-sm font-medium text-left transition-all ${
              selectedPreset?.id === p.id
                ? 'border-accent bg-accent/10 text-accent'
                : 'border-border bg-surface-1 text-text-secondary hover:border-border-hover'
            }`}
          >
            <span className="inline-flex items-center gap-2">
              <ProviderIcon provider={p.provider} providerId={p.id} baseUrl={p.baseUrl} size="sm" />
              {p.name}
            </span>
          </button>
        ))}
      </div>

      {selectedPreset && (
        <div className="mb-4 w-full space-y-2 text-left text-sm font-medium text-text-primary">
          {discoverLocal && <label className="block space-y-1">
            <span>{t('settings.baseUrl')}</span>
            <Input value={selectedPreset.baseUrl} disabled={testing || discovering}
              onChange={event => {
                onPresetChange({ ...selectedPreset, baseUrl: event.target.value });
                setSelectedModelId('');
                setDiscoveredModels([]);
                onTestResult(null, false);
              }} />
          </label>}
          <div className="flex items-center justify-between">
            <span>{t('settings.defaultModel')}</span>
            {discoverLocal && (
              <Button variant="secondary" size="sm" onClick={refreshLocalModels}
                disabled={testing || discovering || !selectedPreset.baseUrl.trim()} loading={discovering}>
                {t('settings.refreshModelCatalog')}
              </Button>
            )}
          </div>
          <CatalogModelPicker
            value={selectedModelId}
            onValueChange={(model) => {
              setSelectedModelId(model);
              onTestResult(null, false);
            }}
            models={models ?? []}
            surface="text"
          />
        </div>
      )}

      {selectedPreset && (needsKey || discoverLocal) && (
        <div className="w-full space-y-3 mb-4">
          <div className="relative">
            <Input
              type={showApiKey ? 'text' : 'password'}
              placeholder={needsKey ? t('wizard.apiKey') : `${t('wizard.apiKey')} (${t('search.optional')})`}
              disabled={testing || discovering}
              value={apiKey}
              onChange={e => {
                onApiKeyChange(e.target.value);
                if (discoverLocal) {
                  setDiscoveredModels([]);
                  setSelectedModelId('');
                }
                onTestResult(null, false);
              }}
              className="pr-10"
            />
            <button
              type="button"
              onClick={() => setShowApiKey(v => !v)}
              className="absolute right-3 top-1/2 -translate-y-1/2 text-text-tertiary hover:text-text-secondary"
              aria-label={showApiKey ? 'Hide API key' : 'Show API key'}
            >
              {showApiKey ? <EyeOff size={14} /> : <Eye size={14} />}
            </button>
          </div>
        </div>
      )}

      {selectedPreset && (
        <div className="w-full mb-4">
          <Button
            variant="secondary"
            size="md"
            onClick={handleTest}
            loading={testing}
            disabled={!canTest}
            className="w-full"
          >
            {testing ? (
              <Loader2 size={14} className="animate-spin" />
            ) : connectionTest === 'success' ? (
              <CheckCircle size={14} className="text-success" />
            ) : null}
            {connectionTest === 'success'
              ? t('wizard.connectionSuccess')
              : t('wizard.testConnection')}
          </Button>
        </div>
      )}

      <WizardFooter
        onPrev={onPrev}
        onSkip={onSkip}
        onNext={onNext}
        primaryDisabled={!providerSaved}
      />
    </motion.div>
  );
}
