import { SettingsRow } from './SettingsRow';
import { SpeechSettingsHeader } from './SpeechSettingsHeader';
import { useEffect, useMemo, useState } from 'react';
import { useSettingsSurface } from '../../features/settings/packageSettingsSurfaces';
import { NexaSelect } from '../ui/overlay';
import { Cloud, Eye, EyeOff, Laptop, Mic2, RefreshCw, Save } from 'lucide-react';

import { useTranslation } from '../../i18n';
import { ProviderIcon } from '../../lib/providerIcons';
import {
  featureCredential,
  providerCredentialScope,
} from '../../lib/providerCredentials';
import {
  defaultSttItem,
  validTencentAsrCredentials,
  findSttProviderPreset,
  retiredSttModel,
  STT_PROVIDER_PRESETS,
  sttHasNativeDiarization,
  sttModelsForEndpoint,
  QWEN_ASR_WORKSPACE_EXAMPLE,
  QWEN_FILE_ASR_WORKSPACE_EXAMPLE,
  sttLanguageForModel,
  sttRuntimeCapabilities,
} from '../../lib/sttProviderPresets';
import type { AgentConfig, AppConfig, SpeechToTextConfig } from '../../types/conversation';
import { Badge } from '../ui/Badge';
import { Button } from '../ui/Button';
import { Input } from '../ui/Input';
import { SharedCredentialNotice } from './SharedCredentialNotice';
import { ModelDescriptorBadges } from './ModelDescriptorBadges';
import { CatalogModelPicker } from './CatalogModelPicker';
import { MicrophoneTestPanel } from './MicrophoneTestPanel';

interface SpeechToTextSettingsPanelProps {
  appConfig: AppConfig;
  loading: boolean;
  onChange: (config: AppConfig) => void;
  onMarkDirty: () => void;
  onSave: (config?: AppConfig) => void | Promise<void>;
  agentConfigs?: AgentConfig[];
  providerScope?: 'all' | 'cloud' | 'local';
  defaultExpanded?: boolean;
  micDevices?: MediaDeviceInfo[];
  micDeviceId?: string | null;
  onMicDeviceChange?: (deviceId: string | null) => void;
  onRefreshMics?: () => void;
  localRuntimeReady?: boolean | null;
}

export const DEFAULT_STT_CONFIG: SpeechToTextConfig = {
  provider: 'local_whisper',
  apiStyle: 'local_whisper',
  apiKey: '',
  baseUrl: null,
  model: 'whisper-local',
  language: null,
  executablePath: null,
  sherpaModelFamily: 'sense_voice',
  modelPath: null,
  tokensPath: null,
  encoderPath: null,
  decoderPath: null,
  joinerPath: null,
  numThreads: 2,
};

export function SpeechToTextSettingsPanel({
  appConfig,
  loading,
  onChange,
  onMarkDirty,
  onSave,
  agentConfigs = [],
  providerScope = 'all',
  defaultExpanded = false,
  micDevices = [],
  micDeviceId = null,
  onMicDeviceChange,
  onRefreshMics,
  localRuntimeReady = null,
}: SpeechToTextSettingsPanelProps) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(defaultExpanded);
  const {target, ref:surfaceRef} = useSettingsSurface<HTMLDivElement>('speech-to-text');
  useEffect(() => { if (target) setExpanded(true); }, [target]);
  const [showKey, setShowKey] = useState(false);
  const config = appConfig.speechToText ?? DEFAULT_STT_CONFIG;
  const scopedPresets = useMemo(
    () => STT_PROVIDER_PRESETS.filter((preset) => providerScope === 'all'
      || (providerScope === 'local' ? preset.local === true : preset.local !== true)),
    [providerScope],
  );
  const cloudPresets = useMemo(() => scopedPresets.filter((preset) => preset.local !== true), [scopedPresets]);
  const localPresets = useMemo(() => scopedPresets.filter((preset) => preset.local === true), [scopedPresets]);
  const groupedCatalog = cloudPresets.length > 0 && localPresets.length > 0;
  const matchedPreset = useMemo(
    () => findSttProviderPreset(config),
    [config],
  );
  const scopeActive = Boolean(matchedPreset && scopedPresets.some((preset) => preset.id === matchedPreset.id));
  const activePreset = scopeActive ? matchedPreset! : scopedPresets[0];
  const availableModels = useMemo(() => sttModelsForEndpoint(activePreset, config.baseUrl), [activePreset, config.baseUrl]);
  const modelId = config.model.trim();
  const selectedModel = availableModels.find(model => model.id === modelId || model.descriptor.aliases.includes(modelId));
  const selectedModelDescriptor = selectedModel?.descriptor;
  const deliversLiveInterim = sttRuntimeCapabilities(config).transcriptDelivery === 'interimAndFinal';
  const isWhisper = config.apiStyle === 'local_whisper';
  const isSherpa = config.apiStyle === 'sherpa_onnx';
  const isZipformer = isSherpa && config.sherpaModelFamily === 'zipformer';
  const runsOnDevice = isWhisper || isSherpa;
  const isTencent = config.apiStyle === 'tencent_realtime_asr';
  const sharedKeySource = !runsOnDevice && !isTencent
    ? featureCredential(agentConfigs, 'stt', STT_PROVIDER_PRESETS.filter(p => p.provider === config.provider && p.apiStyle === config.apiStyle), config.provider, config.baseUrl, config.connectionId)
    : null;
  const resolvedApiKey = config.apiKey.trim() || sharedKeySource?.apiKey.trim() || '';
  const retiredModel = retiredSttModel(config);
  const requiresScopedSelection = activePreset.transcription.audioInput === 'chunkStream'
    || (config.apiStyle === 'dashscope_audio_asr' && modelId === 'qwen-audio-4-asr');
  const validModel = !retiredModel && (!requiresScopedSelection || !!selectedModel);
  const configured = scopeActive && validModel
    && (!isTencent || validTencentAsrCredentials(resolvedApiKey)) && (isWhisper || (isSherpa
    ? Boolean(
        config.executablePath?.trim()
        && config.tokensPath?.trim()
        && (isZipformer
          ? config.encoderPath?.trim() && config.decoderPath?.trim() && config.joinerPath?.trim()
          : config.modelPath?.trim()),
      )
    : Boolean(resolvedApiKey && config.baseUrl?.trim() && config.model.trim())));

  const update = (patch: Partial<SpeechToTextConfig>) => {
    onChange({ ...appConfig, speechToText: { ...config, ...(('baseUrl' in patch || 'apiKey' in patch || 'provider' in patch) && { connectionId: null }), ...patch } });
    onMarkDirty();
  };
  const applyPreset = (id: string) => {
    const preset = scopedPresets.find((candidate) => candidate.id === id);
    if (!preset) return;
    setShowKey(false);
    const preservesCredential = providerCredentialScope(config.provider, config.baseUrl) ===
      providerCredentialScope(preset.provider, preset.baseUrl);
    update({
      provider: preset.provider,
      apiStyle: preset.apiStyle,
      baseUrl: preset.baseUrl || null,
      model: defaultSttItem(preset.models)?.id ?? '',
      apiKey: preservesCredential ? config.apiKey : '',
      sherpaModelFamily: preset.sherpaModelFamily ?? 'sense_voice',
      executablePath: preset.apiStyle === 'sherpa_onnx'
        ? (config.executablePath || (preset.sherpaModelFamily === 'zipformer' ? 'sherpa-onnx' : 'sherpa-onnx-offline'))
        : config.executablePath,
    });
  };

  return (
    <div ref={surfaceRef} tabIndex={target ? -1 : undefined} className="rounded-lg border border-border bg-surface-2" data-testid="speech-to-text-settings-panel">
      <SpeechSettingsHeader icon={<Mic2 size={18} />} title={t('settings.speechToText')}
        summary={`${activePreset.name} · ${config.model}`}
        expanded={expanded} onToggle={() => setExpanded((value) => !value)}>
        <Badge variant="default" className={configured
          ? 'border-success/20 bg-success/10 text-success'
          : 'border-warning/25 bg-warning/10 text-warning'}>
          {!scopeActive
            ? t('settings.speechProviderNotActive')
            : configured
              ? t('settings.configured')
              : !validModel ? t('settings.selectModel')
              : (isSherpa ? t('settings.sttNeedsLocalFiles') : t('settings.needsApiKey'))}
        </Badge>
        <Badge variant="default" className="gap-1 text-[10px]">
          {runsOnDevice ? <Laptop size={10} /> : <Cloud size={10} />}
          {runsOnDevice ? t('settings.speechRuntimeLocal') : t('settings.speechRuntimeCloud')}
        </Badge>
        <Badge variant="default" className={isWhisper && localRuntimeReady === true
          ? 'border-success/20 bg-success/10 text-success'
          : isWhisper && localRuntimeReady === false
            ? 'border-danger/20 bg-danger/10 text-danger'
            : 'border-border/70 bg-surface-1 text-text-tertiary'}>
          {isWhisper
            ? localRuntimeReady === true
              ? t('settings.runtimeReady')
              : localRuntimeReady === false
                ? t('settings.runtimeNotReady')
                : t('settings.runtimeChecking')
            : t('settings.runtimeUnverified')}
        </Badge>
        <Badge variant="default" className={deliversLiveInterim
          ? 'border-accent/25 bg-accent/10 text-accent'
          : 'border-border/70 bg-surface-1 text-text-tertiary'}>
          {deliversLiveInterim
            ? t('settings.sttDeliveryLive')
            : t('settings.sttDeliveryFinalOnly')}
        </Badge>
      </SpeechSettingsHeader>

      {expanded && (
        <div className="border-t border-border px-4 py-4">
          <p className="mb-4 text-xs text-text-tertiary">{t('settings.speechToTextDesc')}</p>
          <div className="space-y-1">
            <div className="space-y-2 md:col-span-2">
              <SettingsRow label={t('settings.provider')}>
                <NexaSelect aria-label={t('settings.provider')}
                  data-testid="stt-provider-select"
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

            {isTencent && (['AppID', 'SecretId', 'SecretKey'] as const).map((field,index) => (
              <SettingsRow key={field} label={field}>
                <Input aria-label={field} autoComplete="off" type={index === 2 ? 'password' : 'text'}
                  value={config.apiKey.split(':')[index] ?? ''}
                  onChange={event => {
                    const [app = '', id = '', secret = ''] = config.apiKey.split(':');
                    const next = [app, id, secret];
                    next[index] = event.target.value.trim().replace(/:/g, '');
                    update({apiKey:next.some(Boolean) ? next.join(':') : ''});
                  }} />
              </SettingsRow>
            ))}
            {!runsOnDevice && !isTencent && (
              <>
                <div className="space-y-2">
                  <SettingsRow label={t('settings.apiKey')}><div className="relative">
                      <Input aria-label={t('settings.apiKey')} type={showKey ? 'text' : 'password'} value={config.apiKey} onChange={(event) => update({ apiKey: event.target.value })} className="pr-10" />
                      <button type="button" onClick={() => setShowKey((value) => !value)} className="absolute right-3 top-1/2 -translate-y-1/2 text-text-tertiary hover:text-text-secondary" aria-label={showKey ? t('settings.hideKey') : t('settings.showKey')}>
                        {showKey ? <EyeOff size={14} /> : <Eye size={14} />}
                      </button>
                    </div></SettingsRow>
                  <SharedCredentialNotice
                    source={sharedKeySource}
                    hasOwnKey={Boolean(config.apiKey.trim())}
                    onApply={() => update({ apiKey: sharedKeySource?.apiKey ?? '' })}
                    onReset={() => update({ apiKey: '' })}
                  />
                </div>
                <div className="space-y-2">
                  <SettingsRow label={t('settings.baseUrl')}>
                    <Input aria-label={t('settings.baseUrl')} value={config.baseUrl ?? ''}
                      placeholder={config.apiStyle === 'dashscope_streaming_asr' ? QWEN_ASR_WORKSPACE_EXAMPLE
                        : config.apiStyle === 'dashscope_audio_asr' ? QWEN_FILE_ASR_WORKSPACE_EXAMPLE : undefined}
                      onChange={(event) => update({ baseUrl: event.target.value || null })} />
                  </SettingsRow>
                </div>
              </>
            )}

            {!isWhisper && (
              <div className="space-y-2">
                <label className="text-sm font-medium text-text-primary">{t('settings.model')}</label>
                {activePreset.id === 'custom-openai' ? (
                  <Input
                    aria-label={t('settings.model')}
                    value={config.model}
                    onChange={event => update({ model: event.target.value })}
                    placeholder="whisper-1"
                  />
                ) : (
                  <CatalogModelPicker
                    value={config.model}
                    onValueChange={model => update({ model, language: sttLanguageForModel(
                      availableModels.find(item => item.id === model), config.language,
                    ) ?? null })}
                    models={availableModels}
                    surface="speech_to_text"
                  />
                )}
                <ModelDescriptorBadges descriptor={selectedModelDescriptor} surface="speech_to_text" />
                {retiredModel && <p role="status" className="text-xs text-warning">{t('settings.retiredModelSelection', { model: modelId })}</p>}
                {scopeActive && deliversLiveInterim && validModel && <p className="text-xs text-text-secondary">
                  {t(sttHasNativeDiarization(config) ? 'live.nativeDiarization' : 'live.localDiarization')}
                </p>}
              </div>
            )}
            {!isWhisper && !isTencent && (
              <div className="space-y-2">
                <SettingsRow label={t('settings.sttLanguage')}>
                  {selectedModel?.languageOptions?.length ? (
                    <NexaSelect aria-label={t('settings.sttLanguage')}
                      value={sttLanguageForModel(selectedModel, config.language) ?? ''}
                      onChange={event => update({ language: event.target.value })}>
                      {selectedModel.languageOptions.map(code => <option key={code} value={code}>{code}</option>)}
                    </NexaSelect>
                  ) : (
                    <Input aria-label={t('settings.sttLanguage')} value={config.language ?? ''} onChange={(event) => update({ language: event.target.value || null })} placeholder={isSherpa ? 'auto' : 'zh / en'} />
                  )}
                </SettingsRow>
              </div>
            )}

            {isWhisper && (
              <p className="rounded-md border border-border/60 bg-surface-1/60 p-3 text-xs leading-5 text-text-tertiary md:col-span-2">
                {t('settings.sttLocalWhisperHint')}
              </p>
            )}

            {isSherpa && (
              <>
                <div className="space-y-2 md:col-span-2">
                  <SettingsRow label={t('settings.sttSherpaExecutable')}>
                    <Input aria-label={t('settings.sttSherpaExecutable')} data-testid="stt-sherpa-executable" value={config.executablePath ?? ''} onChange={(event) => update({ executablePath: event.target.value || null })} />
                  </SettingsRow>
                </div>
                <div className="space-y-2 md:col-span-2">
                  <SettingsRow label={t('settings.sttTokensPath')}>
                    <Input aria-label={t('settings.sttTokensPath')} value={config.tokensPath ?? ''} onChange={(event) => update({ tokensPath: event.target.value || null })} />
                  </SettingsRow>
                </div>
                {isZipformer ? (
                  <>
                    {(['encoderPath', 'decoderPath', 'joinerPath'] as const).map((field) => (
                      <div key={field} className="space-y-2">
                        <SettingsRow label={field.replace('Path', '')}>
                          <Input aria-label={field.replace('Path', '')} value={config[field] ?? ''} onChange={(event) => update({ [field]: event.target.value || null })} />
                        </SettingsRow>
                      </div>
                    ))}
                  </>
                ) : (
                  <div className="space-y-2 md:col-span-2">
                    <SettingsRow label={t('settings.sttModelPath')}>
                      <Input aria-label={t('settings.sttModelPath')} value={config.modelPath ?? ''} onChange={(event) => update({ modelPath: event.target.value || null })} />
                    </SettingsRow>
                  </div>
                )}
                <div className="space-y-2">
                  <SettingsRow label={t('settings.ttsThreads')}>
                    <Input aria-label={t('settings.ttsThreads')} type="number" min={1} max={32} value={config.numThreads ?? 2} onChange={(event) => update({ numThreads: Math.min(32, Math.max(1, Number(event.target.value) || 2)) })} />
                  </SettingsRow>
                </div>
              </>
            )}
          </div>
          <div className="mt-4 space-y-3 border-t border-border pt-4">
            <div className="flex items-center gap-2">
              <Mic2 size={15} className="text-text-secondary" />
              <p className="text-sm font-medium text-text-primary">{t('voice.microphoneSection')}</p>
            </div>
            <p className="text-xs text-text-tertiary">{t('voice.microphoneDeviceDesc')}</p>
            <div className="flex items-center gap-2">
              <NexaSelect
                value={micDeviceId ?? ''}
                onChange={(event) => onMicDeviceChange?.(event.target.value || null)}
                className="flex-1 rounded-lg border border-border bg-surface-0 px-3 py-2 text-sm text-text-primary"
              >
                <option value="">{t('voice.microphoneDefault')}</option>
                {micDevices.map((device, index) => (
                  <option key={device.deviceId} value={device.deviceId}>
                    {device.label || `${t('voice.microphoneDeviceN')} ${index + 1}`}
                  </option>
                ))}
              </NexaSelect>
              <button
                type="button"
                onClick={onRefreshMics}
                className="rounded-lg border border-border bg-surface-0 p-2 text-text-tertiary transition-colors hover:text-text-secondary"
                title={t('voice.microphoneRefresh')}
              >
                <RefreshCw size={14} />
              </button>
            </div>
            <MicrophoneTestPanel deviceId={micDeviceId} />
          </div>
          <div data-settings-actions className="mt-4 flex justify-end border-t border-border pt-3">
            <Button type="button" variant="primary" size="sm" icon={<Save size={14} />} loading={loading} onClick={() => void onSave({ ...appConfig, speechToText: config })} disabled={!configured}>
              {t('common.save')}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
