import { SettingsRow, settingsSelectClass } from './SettingsRow';
import { useSettingsSurface } from '../../features/settings/packageSettingsSurfaces';
import type { RuntimeImageProviderPreset } from "../../lib/imageProviderCatalogHydration";
import { useCallback, useEffect, useMemo, useState } from "react";
import { NexaSelect } from "../ui/overlay";
import { ChevronDown, Eye, EyeOff, Image as ImageIcon, Save } from "lucide-react";
import { useTranslation } from "../../i18n";
import type {
  AgentConfig,
  AppConfig,
  ImageGenerationConfig,
  CapabilityPackageView,
  CapabilityRuntimeCheck,
} from "../../types/conversation";
import * as api from "../../lib/api";
import {
  findImageProviderPreset,
  getDefaultImageModel,
  imageConfigFromPreset,
  getImageQualityOptions,
  getImageSizeOptions,
  getImageOutputFormats,
  IMAGE_PROVIDER_PRESETS,
  type ImageProviderPreset,
} from "../../lib/imageProviderPresets";
import { extractImageProviderPresets, mergeOpenRouterImageDiscovery } from "../../lib/imageProviderCapabilityCatalog";
import { ProviderIcon } from "../../lib/providerIcons";
import {
  featureCredential,
  providerCredentialScope,
} from "../../lib/providerCredentials";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";
import { SharedCredentialNotice } from "./SharedCredentialNotice";
import { ModelDescriptorBadges } from "./ModelDescriptorBadges";
import { shouldUseCatalogModelSelect } from "../../lib/modelCatalog";
import { CatalogModelPicker } from "./CatalogModelPicker";

interface ImageGenerationSettingsPanelProps {
  appConfig: AppConfig;
  agentConfigs: AgentConfig[];
  loading: boolean;
  onChange: (config: AppConfig) => void;
  onMarkDirty: () => void;
  onSave: (config?: AppConfig) => void | Promise<void>;
}

const DEFAULT_IMAGE_CONFIG: ImageGenerationConfig = {
  provider: "open_ai",
  apiStyle: "openai_images",
  apiKey: "",
  baseUrl: "https://api.openai.com/v1",
  model: getDefaultImageModel(IMAGE_PROVIDER_PRESETS.find(preset => preset.id === "openai") ?? null),
  size: "1024x1024",
  quality: null,
  outputFormat: "png",
};

function firstOption(options: string[]): string | null {
  return options.length > 0 ? options[0] : null;
}

function normalizeUrl(value: string | null | undefined): string {
  return (value ?? "").trim().replace(/\/+$/, "").toLowerCase();
}

function isDefaultImageConfig(config: ImageGenerationConfig): boolean {
  return (
    !config.connectionId && !config.apiKey.trim() &&
    (config.source ?? 'auto') === 'auto' &&
    config.size === DEFAULT_IMAGE_CONFIG.size &&
    (config.quality ?? null) === DEFAULT_IMAGE_CONFIG.quality &&
    config.outputFormat === DEFAULT_IMAGE_CONFIG.outputFormat &&
    config.provider === DEFAULT_IMAGE_CONFIG.provider &&
    config.apiStyle === DEFAULT_IMAGE_CONFIG.apiStyle &&
    normalizeUrl(config.baseUrl) === normalizeUrl(DEFAULT_IMAGE_CONFIG.baseUrl) &&
    [DEFAULT_IMAGE_CONFIG.model, 'gpt-image-2.5-flare', 'gpt-image-2'].includes(config.model)
  );
}

function fallbackPresetForConfig(
  config: ImageGenerationConfig,
  providerPresets: ImageProviderPreset[],
): ImageProviderPreset {
  return (
    providerPresets.find(
      (preset) =>
        preset.provider === config.provider &&
        preset.apiStyle === config.apiStyle,
    ) ??
    providerPresets.find((preset) => preset.provider === config.provider) ??
    providerPresets[0] ??
    IMAGE_PROVIDER_PRESETS[0]
  );
}

function presetForAgentConfig(
  config: AgentConfig,
  providerPresets: ImageProviderPreset[],
): ImageProviderPreset | null {
  if (config.provider === "custom") return null;

  const credentialScope = providerCredentialScope(config.provider, config.baseUrl);
  const candidates = providerPresets.filter(
    (preset) => providerCredentialScope(preset.provider, preset.baseUrl) === credentialScope,
  );
  if (candidates.length === 0) return null;

  const baseUrl = normalizeUrl(config.baseUrl);
  if (config.provider === "qwen") {
    // Token Plan text credentials use a dedicated endpoint and cannot be
    // reused with the DashScope image-generation API.
    if (baseUrl.includes("token-plan.")) return null;
    const regionPreset = baseUrl.includes("dashscope-intl")
      ? candidates.find((preset) => preset.id.includes("intl"))
      : candidates.find((preset) => preset.id.includes("cn"));
    if (regionPreset) return regionPreset;
  }

  return candidates.find((preset) => preset.id !== "custom-openai-images") ?? candidates[0] ?? null;
}

function runtimeCheckVariant(check: CapabilityRuntimeCheck) {
  if (check.status === "error" || check.severity === "error") return "danger" as const;
  if (check.status === "warning" || check.severity === "warning") return "warning" as const;
  if (check.status === "pass") return "success" as const;
  return "default" as const;
}

export function ImageGenerationSettingsPanel({
  appConfig,
  agentConfigs,
  loading,
  onChange,
  onMarkDirty,
  onSave,
}: ImageGenerationSettingsPanelProps) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(false);
  const { target, ref: surfaceRef } = useSettingsSurface<HTMLDivElement>('image-generation');
  useEffect(() => { if (target) setExpanded(true); }, [target]);
  const [showKey, setShowKey] = useState(false);
  const [preferAgentDefaults, setPreferAgentDefaults] = useState(true);
  const [capabilityPackage, setCapabilityPackage] = useState<CapabilityPackageView | null>(null);
  const [discoveredModels, setDiscoveredModels] = useState<RuntimeImageProviderPreset["models"] | null>(null);
  const storedImageConfig = appConfig.imageGeneration ?? DEFAULT_IMAGE_CONFIG;
  const loadPlugin = useCallback(async () => {
    try {
      const packages = await api.listCapabilityPackages();
      setCapabilityPackage(packages.find((candidate) => candidate.id === "image-generation") ?? null);
    } catch (error) {
      console.error("[image-capability] failed to load capability package", error);
      setCapabilityPackage(null);
    }
  }, []);

  useEffect(() => {
    void loadPlugin();
  }, [loadPlugin]);

  const providerPresets = useMemo(
    () => extractImageProviderPresets(capabilityPackage, IMAGE_PROVIDER_PRESETS).map(preset =>
      preset.apiStyle === 'openrouter_images' && discoveredModels
        ? mergeOpenRouterImageDiscovery(preset, discoveredModels, IMAGE_PROVIDER_PRESETS) : preset),
    [capabilityPackage, discoveredModels],
  );
  const preferredAgentPreset = useMemo(() => {
    const imageCapableConfigs = agentConfigs.filter(
      (config) => config.apiKey.trim() && presetForAgentConfig(config, providerPresets),
    );
    const preferredConfig =
      imageCapableConfigs.find((config) => config.isDefault) ?? imageCapableConfigs[0] ?? null;

    return preferredConfig ? presetForAgentConfig(preferredConfig, providerPresets) : null;
  }, [agentConfigs, providerPresets]);
  const imageConfig = useMemo(() => {
    if (!preferAgentDefaults || !isDefaultImageConfig(storedImageConfig)) return storedImageConfig;
    if (preferredAgentPreset) return imageConfigFromPreset(storedImageConfig, preferredAgentPreset);
    return { ...storedImageConfig, model: DEFAULT_IMAGE_CONFIG.model };
  }, [preferAgentDefaults, preferredAgentPreset, storedImageConfig]);
  const activePreset = useMemo(
    () =>
      findImageProviderPreset({
        provider: imageConfig.provider,
        apiStyle: imageConfig.apiStyle,
        baseUrl: imageConfig.baseUrl,
      }, providerPresets) ?? fallbackPresetForConfig(imageConfig, providerPresets),
    [imageConfig.apiStyle, imageConfig.baseUrl, imageConfig.provider, providerPresets],
  );
  useEffect(() => {
    if (!expanded || activePreset.apiStyle !== 'openrouter_images' || discoveredModels) return;
    let cancelled = false;
    void api.discoverOpenRouterImageModels().then(models => {
      if (!cancelled && Array.isArray(models) && models.length > 0) setDiscoveredModels(models);
    }).catch(error => console.warn('[image-catalog] using bundled OpenRouter catalog', error));
    return () => { cancelled = true; };
  }, [expanded, activePreset.apiStyle, discoveredModels]);
  const selectedModelDescriptor = activePreset.models.find(
    (model) => model.id === imageConfig.model,
  )?.descriptor;
  const qualityOptions = getImageQualityOptions(activePreset, imageConfig.model);
  const sizeOptions = getImageSizeOptions(activePreset, imageConfig.model);
  const outputFormats = getImageOutputFormats(activePreset, imageConfig.model);
  const quality = imageConfig.quality && !qualityOptions.includes(imageConfig.quality)
    && selectedModelDescriptor ? firstOption(qualityOptions) : imageConfig.quality;
  const sharedKeySource = useMemo(
    () => featureCredential(agentConfigs, 'image', providerPresets.filter(p => p.provider === imageConfig.provider && p.apiStyle === imageConfig.apiStyle), imageConfig.provider, imageConfig.baseUrl, imageConfig.connectionId),
    [agentConfigs, providerPresets, imageConfig.baseUrl, imageConfig.provider, imageConfig.apiStyle, imageConfig.connectionId],
  );
  const resolvedApiKey = imageConfig.apiKey.trim() || sharedKeySource?.apiKey.trim() || "";
  const usesSharedProviderKey = !imageConfig.apiKey.trim() && Boolean(sharedKeySource);
  const configured = Boolean(resolvedApiKey && imageConfig.model.trim());
  const imageSource = imageConfig.source ?? 'auto';
  const subscriptionOnly = imageSource === 'subscription';
  const materializedImageConfig = useMemo(
    () => ({
      ...imageConfig,
      apiKey: resolvedApiKey,
      quality,
      outputFormat: outputFormats.includes(imageConfig.outputFormat ?? '') ? imageConfig.outputFormat : firstOption(outputFormats),
    }),
    [imageConfig, quality, resolvedApiKey, outputFormats],
  );
  const materializedAppConfig = useMemo(
    () => ({
      ...appConfig,
      imageGeneration: imageConfig.connectionId ? { ...materializedImageConfig, apiKey: imageConfig.apiKey } : materializedImageConfig,
    }),
    [appConfig, materializedImageConfig, imageConfig],
  );

  const updateImageConfig = (next: ImageGenerationConfig) => {
    setPreferAgentDefaults(false);
    onChange({ ...appConfig, imageGeneration: next });
    onMarkDirty();
  };

  const applyPreset = (presetId: string) => {
    const preset =
      providerPresets.find((candidate) => candidate.id === presetId) ??
      providerPresets[0] ??
      IMAGE_PROVIDER_PRESETS[0];
    updateImageConfig(imageConfigFromPreset(imageConfig, preset));
  };

  const changeModel = (model: string) => {
    const qualityOptions = getImageQualityOptions(activePreset, model);
    const sizeOptions = getImageSizeOptions(activePreset, model);
    const formats = getImageOutputFormats(activePreset, model);
    updateImageConfig({
      ...imageConfig,
      model,
      outputFormat: formats.includes(imageConfig.outputFormat ?? '') ? imageConfig.outputFormat : firstOption(formats),
      quality: qualityOptions.includes(imageConfig.quality ?? '') ? imageConfig.quality : firstOption(qualityOptions),
      size: sizeOptions.some(option => option.value === imageConfig.size) ? imageConfig.size : sizeOptions[0]?.value ?? null,
    });
  };

  const currentPresetId = activePreset.id;
  const runtimeChecks = (capabilityPackage?.runtimeChecks ?? []).filter(
    (check) => check.status !== "unknown",
  );
  const runtimeCheckLabels: Record<string, string> = {
    "provider-preset": t('settings.provider'),
    "api-key": t('settings.apiKey'),
    "base-url": t('settings.baseUrl'),
    model: t('settings.model'),
  };

  const handleSave = async () => {
    await onSave(materializedAppConfig);
    void loadPlugin();
  };

  return (
    <div
      className="rounded-lg border border-border bg-surface-2"
      data-testid="image-generation-settings-panel"
      ref={surfaceRef} tabIndex={target ? -1 : undefined}
    >
      <button
        type="button"
        aria-expanded={expanded}
        aria-label={expanded ? t('settings.collapseImageGeneration') : t('settings.expandImageGeneration')}
        onClick={() => setExpanded((value) => !value)}
        className="flex w-full items-center gap-3 p-3 text-left transition-colors hover:bg-surface-3/40"
      >
        <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-accent/10 text-accent">
          <ImageIcon size={18} />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="text-sm font-semibold text-text-primary">{t('settings.imageGeneration')}</h3>
            <Badge
              variant="default"
              className={
                imageSource !== 'apiKey'
                  ? "border-accent/20 bg-accent/10 text-accent"
                  : configured
                  ? "border-success/20 bg-success/10 text-success"
                  : "border-warning/25 bg-warning/10 text-warning"
              }
            >
              {subscriptionOnly ? t('settings.imageSourceSubscription') : imageSource === 'auto' ? t('settings.imageSourceAuto') : configured ? t('settings.configured') : t('settings.needsApiKey')}
            </Badge>
            {!subscriptionOnly && <Badge variant="default" className="border-border bg-surface-1 text-text-secondary">
              {usesSharedProviderKey && sharedKeySource
                ? t('settings.providerApiKeySource', { provider: sharedKeySource.name })
                : imageConfig.apiKey.trim()
                  ? t('settings.dedicatedApiKeySource')
                  : t('settings.noApiKeySource')}
            </Badge>}
          </div>
          <p className="mt-0.5 truncate text-xs text-text-tertiary">
            {subscriptionOnly ? t('settings.imageSourceSubscriptionHint') : `${activePreset.name} · ${imageConfig.model || t('settings.model')}`}
          </p>
          {!subscriptionOnly && runtimeChecks.length > 0 && (
            <div className="mt-2 flex flex-wrap gap-1.5">
              {runtimeChecks.map((check) => (
                <Badge
                  key={check.id}
                  variant={runtimeCheckVariant(check)}
                  className="text-[10px]"
                >
                  {runtimeCheckLabels[check.id] ?? check.label}
                </Badge>
              ))}
            </div>
          )}
        </div>
        <ChevronDown
          size={16}
          className={`shrink-0 text-text-tertiary transition-transform ${expanded ? "rotate-180" : ""}`}
        />
      </button>

      {expanded && (
        <div className="border-t border-border px-4 py-4">
          <p className="mb-4 text-xs text-text-tertiary">
            {subscriptionOnly ? t('settings.imageSourceSubscriptionHint') : imageSource === 'auto' ? t('settings.imageSourceAutoHint') : t('settings.imageGenerationDesc')}
          </p>
          <div className="mb-3" data-testid="image-source-selector">
            <SettingsRow label={t('settings.imageGenerationSource')} description={imageSource === 'auto' ? t('settings.imageSourceAutoHint') : subscriptionOnly ? t('settings.imageSourceSubscriptionNote') : t('settings.imageSourceApiKeyHint')} htmlFor="image-generation-source">
                <NexaSelect id="image-generation-source" value={imageSource} onChange={event => updateImageConfig({ ...imageConfig, source: event.target.value as typeof imageSource })} className={settingsSelectClass}>
                  <option value="auto">{t('settings.imageSourceAuto')}</option>
                  <option value="subscription">{t('settings.imageSourceSubscription')}</option>
                  <option value="apiKey">{t('settings.imageSourceApiKey')}</option>
                </NexaSelect>
              </SettingsRow>
            </div>
            {!subscriptionOnly && <div className="space-y-1">
          <div className="space-y-2">
            <SettingsRow label={t('settings.provider')}>
              <NexaSelect aria-label={t('settings.provider')}
                value={currentPresetId}
                onChange={(event) => applyPreset(event.target.value)}
                className="h-10 w-full cursor-pointer rounded-md border border-border bg-surface-1 px-3.5 text-sm text-text-primary transition-colors hover:border-border-hover focus:border-accent focus:outline-none focus:ring-1 focus:ring-accent/30"
              >
                {providerPresets.map((preset) => (
                  <option key={preset.id} value={preset.id}>
                    {preset.name}
                  </option>
                ))}
              </NexaSelect>
            </SettingsRow>
            <div className="flex items-center gap-2 text-xs text-text-tertiary">
              <ProviderIcon
                provider={activePreset.provider}
                providerId={activePreset.id}
                baseUrl={activePreset.baseUrl}
                size="sm"
              />
              <span className="truncate">{activePreset.name}</span>
            </div>
          </div>

          <div className="space-y-2">
            <SettingsRow label={t('settings.apiKey')}><div className="relative">
                <Input aria-label={t('settings.apiKey')}
                  type={showKey ? "text" : "password"}
                  value={imageConfig.apiKey}
                  onChange={(event) =>
                    updateImageConfig({ ...imageConfig, connectionId: null, apiKey: event.target.value })
                  }
                  placeholder="sk-..."
                  className="pr-10"
                />
                <button
                  type="button"
                  onClick={() => setShowKey((value) => !value)}
                  className="absolute right-3 top-1/2 -translate-y-1/2 text-text-tertiary transition-colors hover:text-text-secondary"
                  aria-label={showKey ? t('settings.hideKey') : t('settings.showKey')}
                >
                  {showKey ? <EyeOff size={14} /> : <Eye size={14} />}
                </button>
              </div></SettingsRow>
            <p className="text-xs text-text-tertiary">
              {usesSharedProviderKey && sharedKeySource
                ? t('settings.providerApiKeySource', { provider: sharedKeySource.name })
                : imageConfig.apiKey.trim()
                  ? t('settings.dedicatedApiKeySource')
                  : t('settings.noApiKeySource')}
            </p>
            <SharedCredentialNotice
              source={sharedKeySource}
              hasOwnKey={Boolean(imageConfig.apiKey.trim())}
              onApply={() =>
                updateImageConfig({ ...imageConfig, connectionId: null, apiKey: sharedKeySource?.apiKey ?? "" })
              }
              onReset={() => updateImageConfig({ ...imageConfig, connectionId: null, apiKey: "" })}
            />
          </div>

          <div className="space-y-2">
            <SettingsRow label={t('settings.baseUrl')}>
              <Input aria-label={t('settings.baseUrl')}
                value={imageConfig.baseUrl ?? ""}
                onChange={(event) =>
                  updateImageConfig({ ...imageConfig, connectionId: null, baseUrl: event.target.value || null })
                }
                placeholder={activePreset.baseUrl}
              />
            </SettingsRow>
          </div>

          <div className="space-y-2">
            <label className="text-sm font-medium text-text-primary">{t('settings.model')}</label>
            {shouldUseCatalogModelSelect(imageConfig.model, activePreset.models) ? (
              <CatalogModelPicker
                value={imageConfig.model}
                onValueChange={changeModel}
                models={activePreset.models}
                surface="image"
              />
            ) : (
              <Input
                value={imageConfig.model}
                onChange={(event) =>
                  changeModel(event.target.value)
                }
                placeholder={getDefaultImageModel(activePreset) || "model-name"}
              />
            )}
            <ModelDescriptorBadges descriptor={selectedModelDescriptor} surface="image" />
          </div>

          {sizeOptions.length > 0 && (
            <div className="space-y-2">
              <SettingsRow label={t('settings.defaultSize')}>
                <NexaSelect aria-label={t('settings.defaultSize')}
                  value={imageConfig.size ?? ""}
                  onChange={(event) =>
                    updateImageConfig({ ...imageConfig, size: event.target.value || null })
                  }
                  className="h-10 w-full cursor-pointer rounded-md border border-border bg-surface-1 px-3.5 text-sm text-text-primary transition-colors hover:border-border-hover focus:border-accent focus:outline-none focus:ring-1 focus:ring-accent/30"
                >
                  {sizeOptions.map((size) => (
                    <option key={size.value} value={size.value}>
                      {size.label}
                    </option>
                  ))}
                </NexaSelect>
              </SettingsRow>
            </div>
          )}

          {qualityOptions.length > 0 && (
            <div className="space-y-2">
              <SettingsRow label={t('settings.quality')}>
                <NexaSelect
                  value={quality ?? ""}
                  aria-label={t('settings.quality')}
                  onChange={(event) =>
                    updateImageConfig({ ...imageConfig, quality: event.target.value || null })
                  }
                  className="h-10 w-full cursor-pointer rounded-md border border-border bg-surface-1 px-3.5 text-sm text-text-primary transition-colors hover:border-border-hover focus:border-accent focus:outline-none focus:ring-1 focus:ring-accent/30"
                >
                  {qualityOptions.map((quality) => (
                    <option key={quality} value={quality}>
                      {quality}
                    </option>
                  ))}
                </NexaSelect>
              </SettingsRow>
            </div>
          )}

          {outputFormats.length > 1 && (
            <div className="space-y-2">
              <SettingsRow label={t('settings.outputFormat')}>
                <NexaSelect aria-label={t('settings.outputFormat')}
                  value={materializedImageConfig.outputFormat ?? ""}
                  onChange={(event) =>
                    updateImageConfig({ ...imageConfig, outputFormat: event.target.value || null })
                  }
                  className="h-10 w-full cursor-pointer rounded-md border border-border bg-surface-1 px-3.5 text-sm text-text-primary transition-colors hover:border-border-hover focus:border-accent focus:outline-none focus:ring-1 focus:ring-accent/30"
                >
                  {outputFormats.map((format) => (
                    <option key={format} value={format}>
                      {format}
                    </option>
                  ))}
                </NexaSelect>
              </SettingsRow>
            </div>
          )}
          </div>}
          <div data-settings-actions className="mt-4 flex justify-end border-t border-border pt-3">
            <Button
              type="button"
              variant="primary"
              size="sm"
              icon={<Save size={14} />}
              loading={loading}
              onClick={() => void handleSave()}
              disabled={imageSource === 'apiKey' && (!imageConfig.model.trim() || !resolvedApiKey)}
            >
              {t('common.save')}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
