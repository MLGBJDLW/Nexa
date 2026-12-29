import { SettingsRow } from './SettingsRow';
import { SpeechSettingsHeader } from './SpeechSettingsHeader';
import { useSettingsSurface } from '../../features/settings/packageSettingsSurfaces';
import { convertFileSrc } from '@tauri-apps/api/core';
import { NexaSelect } from '../ui/overlay';
import { useEffect, useMemo, useRef, useState } from 'react';
import { Cloud, Eye, EyeOff, Laptop, Play, RefreshCw, Save, Search, Trash2, Volume2 } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { clearSpeechCache, refreshTtsVoiceCatalog, synthesizeSpeechPreview } from '../../lib/api';
import { ProviderIcon } from '../../lib/providerIcons';
import { isTextToSpeechConfigured } from '../../lib/autoSpeech';
import {
  featureCredential,
  providerCredentialScope,
} from '../../lib/providerCredentials';
import { defaultTtsItem, findTtsProviderPreset, removedTtsVoiceIds, TTS_PROVIDER_PRESETS, ttsModelSelectsVoice, ttsOutputFormatForModel, ttsOutputFormats, ttsPresetEndpointMatches, ttsSpeedRange, ttsVoiceForModel, ttsVoiceSupportsModel } from '../../lib/ttsProviderPresets';
import {
  bindTtsVoiceCatalogCredential,
  isTtsVoiceCatalogStale,
  loadTtsVoiceCatalog,
  saveTtsVoiceCatalog,
  ttsVoiceCatalogMatches,
  type TtsVoiceCatalogSnapshot,
} from '../../lib/ttsVoiceCatalog';
import type { AgentConfig, AppConfig, TextToSpeechConfig } from '../../types/conversation';
import { Badge } from '../ui/Badge';
import { Button } from '../ui/Button';
import { Input } from '../ui/Input';
import { SharedCredentialNotice } from './SharedCredentialNotice';
import { ModelDescriptorBadges } from './ModelDescriptorBadges';
import { CatalogModelPicker } from './CatalogModelPicker';

interface TextToSpeechSettingsPanelProps {
  appConfig: AppConfig;
  loading: boolean;
  onChange: (config: AppConfig) => void;
  onMarkDirty: () => void;
  onSave: (config?: AppConfig) => void | Promise<void>;
  agentConfigs?: AgentConfig[];
  providerScope?: 'all' | 'cloud' | 'local';
  defaultExpanded?: boolean;
}

export const DEFAULT_TTS_CONFIG: TextToSpeechConfig = {
  provider: 'open_ai',
  apiStyle: 'openai_speech',
  apiKey: '',
  baseUrl: 'https://api.openai.com/v1',
  model: '',
  voice: 'coral',
  outputFormat: 'wav',
  speed: 1,
  executablePath: null,
  modelPath: null,
  tokensPath: null,
  voicesPath: null,
  dataDir: null,
  lexiconPath: null,
  numThreads: 2,
  autoSpeakFinalAnswers: false,
};

export function TextToSpeechSettingsPanel({
  appConfig,
  loading,
  onChange,
  onMarkDirty,
  onSave,
  agentConfigs = [],
  providerScope = 'all',
  defaultExpanded = false,
}: TextToSpeechSettingsPanelProps) {
  const { t } = useTranslation();
  const config = appConfig.textToSpeech ?? DEFAULT_TTS_CONFIG;
  const [expanded, setExpanded] = useState(defaultExpanded);
  const { target, ref: surfaceRef } = useSettingsSurface<HTMLDivElement>('text-to-speech');
  useEffect(() => { if (target) setExpanded(true); }, [target]);
  const [showKey, setShowKey] = useState(false);
  const [clearingCache, setClearingCache] = useState(false);
  const [cacheStatus, setCacheStatus] = useState<string | null>(null);
  const [voiceSearch, setVoiceSearch] = useState('');
  const [voiceCatalogLoading, setVoiceCatalogLoading] = useState(false);
  const [voiceCatalogError, setVoiceCatalogError] = useState<string | null>(null);
  const voiceRequestSequence = useRef(0);
  const [previewText, setPreviewText] = useState('Hello from Nexa.');
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewPath, setPreviewPath] = useState<string | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const previewRequestSequence = useRef(0);
  const scopedPresets = useMemo(
    () => TTS_PROVIDER_PRESETS.filter((preset) => providerScope === 'all'
      || (providerScope === 'local' ? preset.local === true : preset.local !== true)),
    [providerScope],
  );
  const cloudPresets = useMemo(() => scopedPresets.filter((preset) => preset.local !== true), [scopedPresets]);
  const localPresets = useMemo(() => scopedPresets.filter((preset) => preset.local === true), [scopedPresets]);
  const groupedCatalog = cloudPresets.length > 0 && localPresets.length > 0;
  const matchedPreset = useMemo(
    () => findTtsProviderPreset(config),
    [config],
  );
  const scopeActive = Boolean(matchedPreset && scopedPresets.some((preset) => preset.id === matchedPreset.id));
  const activePreset = scopeActive ? matchedPreset! : scopedPresets[0];
  const selectedModel = activePreset.models.find(
    (model) => model.id === config.model,
  );
  const selectedModelDescriptor = selectedModel?.descriptor;
  const localProvider = Boolean(activePreset.local || config.apiStyle === 'sherpa_onnx');
  const [minSpeed, maxSpeed] = ttsSpeedRange(activePreset, config.baseUrl, config.model);
  const localFamilyNeedsVoices = config.model === 'kokoro' || config.model === 'kitten';
  const sharedKeySource = !localProvider
    ? featureCredential(agentConfigs, 'tts', TTS_PROVIDER_PRESETS.filter(p => p.provider === config.provider && p.apiStyle === config.apiStyle), config.provider, config.baseUrl, config.connectionId)
    : null;
  const resolvedApiKey = config.apiKey.trim() || sharedKeySource?.apiKey.trim() || '';
  const publicVoiceCatalog = matchedPreset?.id === 'openrouter' && ttsPresetEndpointMatches(matchedPreset, config.baseUrl);
  const materializedConfig = { ...config, apiKey: resolvedApiKey };
  const previewIdentity = JSON.stringify([previewText, materializedConfig]);
  const previewIdentityRef = useRef(previewIdentity);
  previewIdentityRef.current = previewIdentity;
  const [voiceCatalog, setVoiceCatalog] = useState<TtsVoiceCatalogSnapshot | null>(null);
  const configured = scopeActive && isTextToSpeechConfigured(materializedConfig);
  const matchingVoiceCatalog = voiceCatalog && ttsVoiceCatalogMatches(voiceCatalog, materializedConfig)
    ? voiceCatalog
    : null;
  const catalogVoices = matchingVoiceCatalog?.voices ?? activePreset.voices;
  const removedVoices = removedTtsVoiceIds(config);
  const voiceRemoved = removedVoices?.includes(config.voice.trim());
  const filteredVoices = useMemo(() => {
    const query = voiceSearch.trim().toLowerCase();
    return catalogVoices.filter((voice) => {
      if (!ttsVoiceSupportsModel(voice, config.model, removedVoices)) return false;
      if (!query) return true;
      return [voice.id, voice.name, voice.description, ...(voice.languages ?? [])]
        .filter(Boolean)
        .some((value) => String(value).toLowerCase().includes(query));
    });
  }, [catalogVoices, config.model, removedVoices, voiceSearch]);

  useEffect(() => {
    setVoiceCatalog(expanded && !localProvider ? loadTtsVoiceCatalog(materializedConfig) : null);
    setVoiceCatalogLoading(false);
    setVoiceSearch('');
    setVoiceCatalogError(null);
    return () => { voiceRequestSequence.current += 1; };
  }, [expanded, localProvider, config.apiStyle, config.baseUrl, config.model, config.provider, config.connectionId, resolvedApiKey]);

  useEffect(() => {
    previewRequestSequence.current += 1;
    setPreviewLoading(false);
    setPreviewPath(null);
    setPreviewError(null);
  }, [previewIdentity]);

  const update = (patch: Partial<TextToSpeechConfig>) => {
    onChange({ ...appConfig, textToSpeech: { ...config, ...(('baseUrl' in patch || 'apiKey' in patch || 'provider' in patch) && { connectionId: null }), ...patch } });
    onMarkDirty();
  };

  const applyPreset = (presetId: string) => {
    const preset = scopedPresets.find((candidate) => candidate.id === presetId);
    if (!preset) return;
    const preservesCredential = providerCredentialScope(config.provider, config.baseUrl) ===
      providerCredentialScope(preset.provider, preset.baseUrl);
    const model = defaultTtsItem(preset.models)?.id ?? '';
    const [min, max] = ttsSpeedRange(preset, preset.baseUrl, model);
    update({
      provider: preset.provider,
      apiStyle: preset.apiStyle,
      baseUrl: preset.baseUrl,
      model,
      voice: ttsVoiceForModel(preset, model),
      speed: Math.min(max, Math.max(min, config.speed)),
      apiKey: preservesCredential ? config.apiKey : '',
      outputFormat: ttsOutputFormatForModel(preset, model),
      executablePath: preset.local ? (config.executablePath || 'sherpa-onnx-offline-tts') : config.executablePath,
    });
  };

  const clearCache = async () => {
    setClearingCache(true);
    setCacheStatus(null);
    try {
      const result = await clearSpeechCache();
      setCacheStatus(`Removed ${result.removedFiles} cached audio file${result.removedFiles === 1 ? '' : 's'}.`);
    } catch (error) {
      setCacheStatus(error instanceof Error ? error.message : String(error));
    } finally {
      setClearingCache(false);
    }
  };

  const refreshVoiceCatalog = async () => {
    const requestId = ++voiceRequestSequence.current;
    setVoiceCatalogLoading(true);
    setVoiceCatalogError(null);
    try {
      const snapshot = bindTtsVoiceCatalogCredential(
        await refreshTtsVoiceCatalog(materializedConfig),
        materializedConfig,
      );
      if (requestId !== voiceRequestSequence.current || !ttsVoiceCatalogMatches(snapshot, materializedConfig)) return;
      saveTtsVoiceCatalog(snapshot, materializedConfig);
      setVoiceCatalog(snapshot);
    } catch (error) {
      if (requestId !== voiceRequestSequence.current) return;
      setVoiceCatalogError(error instanceof Error ? error.message : String(error));
    } finally {
      if (requestId === voiceRequestSequence.current) setVoiceCatalogLoading(false);
    }
  };

  const previewVoice = async () => {
    const requestId = ++previewRequestSequence.current;
    const requestIdentity = previewIdentity;
    setPreviewLoading(true);
    setPreviewError(null);
    setPreviewPath(null);
    try {
      const preview = await synthesizeSpeechPreview(previewText, materializedConfig);
      if (requestId !== previewRequestSequence.current
        || requestIdentity !== previewIdentityRef.current) return;
      setPreviewPath(convertFileSrc(preview.path));
    } catch (error) {
      if (requestId !== previewRequestSequence.current
        || requestIdentity !== previewIdentityRef.current) return;
      setPreviewError(error instanceof Error ? error.message : String(error));
    } finally {
      if (requestId === previewRequestSequence.current
        && requestIdentity === previewIdentityRef.current) {
        setPreviewLoading(false);
      }
    }
  };

  return (
    <div ref={surfaceRef} tabIndex={target ? -1 : undefined} className="rounded-lg border border-border bg-surface-2" data-testid="text-to-speech-settings-panel">
      <SpeechSettingsHeader icon={<Volume2 size={18} />} title={t('settings.textToSpeech')}
        summary={[activePreset.name, config.model, config.voice].filter(Boolean).join(' · ')}
        expanded={expanded} onToggle={() => setExpanded((value) => !value)}>
        <Badge
          variant="default"
          className={configured
            ? 'border-success/20 bg-success/10 text-success'
            : 'border-warning/25 bg-warning/10 text-warning'}
        >
          {!scopeActive
            ? t('settings.speechProviderNotActive')
            : configured
              ? t('settings.configured')
              : voiceRemoved
                ? `${t('settings.ttsVoice')} · ${t('settings.modelLifecycleRemoved')}`
                : localProvider
                  ? t('settings.ttsNeedsLocalFiles')
                  : t('settings.needsApiKey')}
        </Badge>
        <Badge variant="default" className="gap-1 text-[10px]">
          {localProvider ? <Laptop size={10} /> : <Cloud size={10} />}
          {localProvider ? t('settings.speechRuntimeLocal') : t('settings.speechRuntimeCloud')}
        </Badge>
      </SpeechSettingsHeader>

      {expanded && (
        <div className="border-t border-border px-4 py-4">
          <p className="mb-4 text-xs text-text-tertiary">{t('settings.textToSpeechDesc')}</p>
          {providerScope !== 'local' && <label className="mb-4 flex items-center justify-between gap-4 rounded-md border border-border/60 bg-surface-1/60 px-3 py-2.5">
            <span>
              <span className="block text-sm font-medium text-text-primary">{t('settings.ttsAutoSpeakFinal')}</span>
              <span className="block text-[11px] leading-5 text-text-tertiary">{t('settings.ttsAutoSpeakFinalDesc')}</span>
            </span>
            <input
              type="checkbox"
              checked={config.autoSpeakFinalAnswers === true}
              onChange={(event) => update({ autoSpeakFinalAnswers: event.target.checked })}
              className="h-4 w-4 accent-accent"
            />
          </label>}
          <div className="space-y-1">
            <div className="space-y-2">
              <SettingsRow label={t('settings.provider')}>
                <NexaSelect aria-label={t('settings.provider')}
                  data-testid="tts-provider-select"
                  value={scopeActive ? activePreset.id : ''}
                  onChange={(event) => applyPreset(event.target.value)}
                  className="h-10 w-full cursor-pointer rounded-md border border-border bg-surface-1 px-3.5 text-sm text-text-primary focus:border-accent focus:outline-none focus:ring-1 focus:ring-accent/30"
                >
                  {!scopeActive && <option value="" disabled>{t('settings.selectSpeechProvider')}</option>}
                  {groupedCatalog ? (
                    <>
                      <optgroup label={t('settings.speechProviderGroupCloud')}>
                        {cloudPresets.map((preset) => <option key={preset.id} value={preset.id}>{preset.name}</option>)}
                      </optgroup>
                      <optgroup label={t('settings.speechProviderGroupLocal')}>
                        {localPresets.map((preset) => <option key={preset.id} value={preset.id}>{preset.name}</option>)}
                      </optgroup>
                    </>
                  ) : (
                    scopedPresets.map((preset) => <option key={preset.id} value={preset.id}>{preset.name}</option>)
                  )}
                </NexaSelect>
              </SettingsRow>
              {groupedCatalog && (
                <p className="text-[11px] leading-5 text-text-tertiary">{t('settings.speechProviderCatalogHint')}</p>
              )}
              <div className="flex items-start gap-2 rounded-md border border-border/60 bg-surface-1/60 p-2.5">
                <ProviderIcon provider={activePreset.provider} providerId={activePreset.id} baseUrl={activePreset.baseUrl} size="sm" />
                <p className="text-xs leading-5 text-text-tertiary">{activePreset.description}</p>
              </div>
            </div>

            {!localProvider && (
              <div className="space-y-2">
                <SettingsRow label={t('settings.apiKey')}><div className="relative">
                    <Input aria-label={t('settings.apiKey')}
                      type={showKey ? 'text' : 'password'}
                      value={config.apiKey}
                      onChange={(event) => update({ apiKey: event.target.value })}
                      className="pr-10"
                    />
                    <button
                      type="button"
                      onClick={() => setShowKey((value) => !value)}
                      className="absolute right-3 top-1/2 -translate-y-1/2 text-text-tertiary hover:text-text-secondary"
                      aria-label={showKey ? t('settings.hideKey') : t('settings.showKey')}
                    >
                      {showKey ? <EyeOff size={14} /> : <Eye size={14} />}
                    </button>
                  </div></SettingsRow>
                {sharedKeySource && (
                  <SharedCredentialNotice
                    source={sharedKeySource}
                    hasOwnKey={Boolean(config.apiKey.trim())}
                    onApply={() => update({ apiKey: sharedKeySource.apiKey })}
                    onReset={() => update({ apiKey: '' })}
                  />
                )}
              </div>
            )}

            {!localProvider && (
              <div className="space-y-2">
                <SettingsRow label={t('settings.baseUrl')}>
                  <Input aria-label={t('settings.baseUrl')} value={config.baseUrl ?? ''} placeholder={config.apiStyle === 'dashscope_audio_generation' ? 'https://<WorkspaceId>.cn-beijing.maas.aliyuncs.com/api/v1/services/audio/tts/SpeechSynthesizer' : undefined} onChange={(event) => update({ baseUrl: event.target.value || null })} />
                </SettingsRow>
              </div>
            )}

            <div className="space-y-2">
              <label className="text-sm font-medium text-text-primary">{t('settings.model')}</label>
              <CatalogModelPicker
                value={config.model}
                onValueChange={(model) => {
                  const [minimum, maximum] = ttsSpeedRange(activePreset, config.baseUrl, model);
                  update({
                    model, voice: ttsVoiceForModel(activePreset, model, config.voice, config.baseUrl),
                    outputFormat: ttsOutputFormatForModel(activePreset, model, config.outputFormat, config.baseUrl),
                    speed: Math.min(maximum, Math.max(minimum, config.speed)),
                  });
                }}
                models={activePreset.models.flatMap((model) => model.descriptor ? [{ ...model, descriptor: model.descriptor }] : [])}
                surface="text_to_speech"
              />
              <ModelDescriptorBadges descriptor={selectedModelDescriptor} surface="text_to_speech" />
            </div>

            {config.apiStyle !== 'dashscope_audio_generation' && !ttsModelSelectsVoice(config.apiStyle) && <div className="space-y-2 md:col-span-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <label className="text-sm font-medium text-text-primary">
                  {localProvider ? t('settings.ttsSpeakerId') : t('settings.ttsVoice')}
                </label>
                {!localProvider && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    icon={<RefreshCw size={13} />}
                    loading={voiceCatalogLoading}
                    disabled={!resolvedApiKey && !publicVoiceCatalog}
                    onClick={() => void refreshVoiceCatalog()}
                  >
                    {t('settings.ttsRefreshVoices')}
                  </Button>
                )}
              </div>
              <div className="relative">
                <Search size={14} className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-text-tertiary" />
                <Input
                  data-testid="tts-voice-search"
                  value={voiceSearch}
                  onChange={(event) => setVoiceSearch(event.target.value)}
                  placeholder={t('settings.ttsVoiceSearchPlaceholder')}
                  className="pl-9"
                />
              </div>
              <div className="max-h-40 overflow-y-auto rounded-md border border-border bg-surface-1 p-1" data-testid="tts-voice-catalog">
                {filteredVoices.length === 0 ? (
                  <p className="px-2 py-3 text-center text-xs text-text-tertiary">{t('settings.ttsVoiceNoMatches')}</p>
                ) : filteredVoices.map((voice) => (
                  <button
                    key={voice.id}
                    type="button"
                    onClick={() => update({ voice: voice.id })}
                    className={`flex w-full items-start justify-between gap-3 rounded px-2 py-1.5 text-left text-xs transition-colors ${config.voice === voice.id ? 'bg-accent/12 text-accent' : 'text-text-secondary hover:bg-surface-2'}`}
                  >
                    <span className="min-w-0">
                      <span className="block truncate font-medium">{voice.name}</span>
                      {(voice.name !== voice.id || Boolean(voice.languages?.length)) && (
                        <span className="block truncate text-[10px] text-text-tertiary">{[voice.name !== voice.id ? voice.id : '', voice.languages?.join(', ')].filter(Boolean).join(' · ')}</span>
                      )}
                    </span>
                    {'source' in voice && voice.source === 'discovered' && (
                      <span className="shrink-0 rounded-full bg-success/10 px-1.5 py-0.5 text-[10px] text-success">{t('settings.ttsVoiceDiscovered')}</span>
                    )}
                  </button>
                ))}
              </div>
              <label className="block text-[11px] text-text-tertiary">{t('settings.ttsCustomVoiceId')}</label>
              <Input
                data-testid="tts-voice-input"
                value={config.voice}
                onChange={(event) => update({ voice: event.target.value })}
              />
              {voiceRemoved && <p role="status" className="text-xs text-warning">
                {t('settings.retiredVoiceSelection', { voice: config.voice.trim() })}
              </p>}
              {matchingVoiceCatalog && (
                <p className="text-[11px] text-text-tertiary" data-testid="tts-voice-catalog-status">
                  {matchingVoiceCatalog.liveDiscoverySucceeded
                    ? t('settings.ttsVoiceCatalogLive')
                    : t('settings.ttsVoiceCatalogCurated')}
                  {' · '}{new Date(matchingVoiceCatalog.refreshedAt).toLocaleString()}
                  {isTtsVoiceCatalogStale(matchingVoiceCatalog) ? ` · ${t('settings.ttsVoiceCatalogStale')}` : ''}
                </p>
              )}
              {voiceCatalogError && <p className="text-[11px] text-danger">{voiceCatalogError}</p>}
            </div>}

            <div className="space-y-2">
              <SettingsRow label={t('settings.ttsOutputFormat')}>
                <NexaSelect aria-label={t('settings.ttsOutputFormat')}
                  value={config.outputFormat}
                  onChange={(event) => update({ outputFormat: event.target.value })}
                  className="h-10 w-full cursor-pointer rounded-md border border-border bg-surface-1 px-3.5 text-sm text-text-primary focus:border-accent focus:outline-none focus:ring-1 focus:ring-accent/30"
                >
                  {ttsOutputFormats(activePreset, config.model, config.baseUrl).map((format) => (
                    <option key={format} value={format}>{format.toUpperCase()}</option>
                  ))}
                </NexaSelect>
              </SettingsRow>
            </div>

            <div className="space-y-2">
              <SettingsRow label={t('settings.ttsSpeed')}>
                <Input aria-label={t('settings.ttsSpeed')}
                  type="number"
                  min={minSpeed}
                  max={maxSpeed}
                  disabled={minSpeed === maxSpeed}
                  step={0.05}
                  value={config.speed}
                  onChange={(event) => update({ speed: Math.min(maxSpeed, Math.max(minSpeed, Number(event.target.value) || 1)) })}
                />
              </SettingsRow>
            </div>

            {localProvider && (
              <>
                <div className="space-y-2 md:col-span-2">
                  <SettingsRow label={t('settings.ttsLocalExecutable')}>
                    <Input aria-label={t('settings.ttsLocalExecutable')}
                      data-testid="tts-local-executable"
                      value={config.executablePath ?? ''}
                      onChange={(event) => update({ executablePath: event.target.value || null })}
                      placeholder="sherpa-onnx-offline-tts"
                    />
                  </SettingsRow>
                  <p className="text-[11px] leading-5 text-text-tertiary">{t('settings.ttsSherpaHint')}</p>
                </div>
                <div className="space-y-2">
                  <SettingsRow label={t('settings.ttsModelPath')}>
                    <Input aria-label={t('settings.ttsModelPath')} data-testid="tts-local-model" value={config.modelPath ?? ''} onChange={(event) => update({ modelPath: event.target.value || null })} />
                  </SettingsRow>
                </div>
                <div className="space-y-2">
                  <SettingsRow label={t('settings.ttsTokensPath')}>
                    <Input aria-label={t('settings.ttsTokensPath')} value={config.tokensPath ?? ''} onChange={(event) => update({ tokensPath: event.target.value || null })} />
                  </SettingsRow>
                </div>
                {localFamilyNeedsVoices && (
                  <div className="space-y-2">
                    <SettingsRow label={t('settings.ttsVoicesPath')}>
                      <Input aria-label={t('settings.ttsVoicesPath')} value={config.voicesPath ?? ''} onChange={(event) => update({ voicesPath: event.target.value || null })} />
                    </SettingsRow>
                  </div>
                )}
                <div className="space-y-2">
                  <SettingsRow label={t('settings.ttsDataDir')}>
                    <Input aria-label={t('settings.ttsDataDir')} value={config.dataDir ?? ''} onChange={(event) => update({ dataDir: event.target.value || null })} />
                  </SettingsRow>
                </div>
                <div className="space-y-2">
                  <SettingsRow label={t('settings.ttsLexiconPath')}>
                    <Input aria-label={t('settings.ttsLexiconPath')} value={config.lexiconPath ?? ''} onChange={(event) => update({ lexiconPath: event.target.value || null })} />
                  </SettingsRow>
                </div>
                <div className="space-y-2">
                  <SettingsRow label={t('settings.ttsThreads')}>
                    <Input aria-label={t('settings.ttsThreads')}
                      type="number"
                      min={1}
                      max={32}
                      value={config.numThreads ?? 2}
                      onChange={(event) => update({ numThreads: Math.min(32, Math.max(1, Number(event.target.value) || 2)) })}
                    />
                  </SettingsRow>
                </div>
              </>
            )}
            <div className="space-y-2 md:col-span-2">
              <label className="text-sm font-medium text-text-primary">{t('settings.ttsPreviewText')}</label>
              <div className="flex flex-col gap-2 sm:flex-row">
                <Input value={previewText} onChange={(event) => setPreviewText(event.target.value)} />
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  icon={<Play size={14} />}
                  loading={previewLoading}
                  disabled={!configured || !previewText.trim()}
                  onClick={() => void previewVoice()}
                >
                  {t('settings.ttsPreview')}
                </Button>
              </div>
              {previewPath && <audio controls preload="metadata" src={previewPath} className="h-9 w-full" />}
              {previewError && <p className="text-[11px] text-danger">{previewError}</p>}
            </div>
          </div>
          <div data-settings-actions className="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-border pt-3">
            <div className="flex items-center gap-3">
              <Button
                type="button"
                variant="ghost"
                size="sm"
                icon={<Trash2 size={14} />}
                loading={clearingCache}
                onClick={() => void clearCache()}
              >
                Clear speech cache
              </Button>
              {cacheStatus && <span className="text-[11px] text-text-tertiary">{cacheStatus}</span>}
            </div>
            <Button
              type="button"
              variant="primary"
              size="sm"
              icon={<Save size={14} />}
              loading={loading}
              onClick={() => void onSave({ ...appConfig, textToSpeech: config })}
              disabled={!configured}
            >
              {t('common.save')}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
