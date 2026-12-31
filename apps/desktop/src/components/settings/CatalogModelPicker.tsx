import { useMemo } from 'react';
import type { TranslationKey } from '../../i18n';

import { useTranslation } from '../../i18n';
import { hasVisibleContributorDisclosure, type ModelCatalogSurface, type ModelDescriptor } from '../../lib/modelCatalog';
import { NexaCombobox } from '../ui/overlay/Combobox';
import { ProviderIcon } from '../../lib/providerIcons';

export interface CatalogModelPickerItem {
  id: string;
  name: string;
  recommended?: boolean;
  descriptor: ModelDescriptor;
  secondary?: string | null;
}

interface CatalogModelPickerProps {
  models: readonly CatalogModelPickerItem[];
  value: string;
  onValueChange: (value: string) => void;
  surface: ModelCatalogSurface;
  className?: string;
  dataTestId?: string;
  placeholder?: string;
}

const modalityKeys: Record<string, TranslationKey> = {
  text: 'settings.modelModalityText',
  image: 'settings.modelModalityImage',
  audio: 'settings.modelModalityAudio',
  video: 'settings.modelModalityVideo',
  file: 'settings.modelModalityFile',
  embedding: 'settings.modelModalityEmbedding',
};

function modalityLabel(modality: string, t: ReturnType<typeof useTranslation>['t']): string {
  const key = modalityKeys[modality];
  return key ? t(key) : modality;
}

export function catalogModelOptionDescription(
  model: CatalogModelPickerItem,
  t: ReturnType<typeof useTranslation>['t'],
): string {
  const descriptor = model.descriptor;
  const io = `${descriptor.inputModalities.map((item) => modalityLabel(item, t)).join('+')}→${descriptor.outputModalities.map((item) => modalityLabel(item, t)).join('+')}`;
  const region = descriptor.regions.length > 0 ? descriptor.regions.join(', ') : null;
  const source = descriptor.source === 'discovered' ? t('settings.modelSourceDiscovered') : null;
  const credential = descriptor.availableToCredential === false
    ? t('settings.modelCredentialUnavailable')
    : null;
  return [model.id, model.secondary, credential, source, region, io].filter(Boolean).join(' · ');
}

function isRecommendedChoice(model: CatalogModelPickerItem): boolean {
  const descriptor = model.descriptor;
  return Boolean(model.recommended && descriptor.access === 'public'
    && (descriptor.lifecycle === 'active' || descriptor.lifecycle === 'preview')
    && descriptor.availableToCredential !== false);
}

/** Searchable model picker with a compact selected label and two-line catalog rows. */
export function CatalogModelPicker({
  models,
  value,
  onValueChange,
  surface,
  className = '',
  dataTestId,
  placeholder,
}: CatalogModelPickerProps) {
  const { t } = useTranslation();
  const selected = models.find(model => model.id === value || model.descriptor.aliases.includes(value));
  const savedRetirement = selected?.descriptor.lifecycle === 'removed' ? selected.id : undefined;
  const options = useMemo(() => models
    .filter(model => model.descriptor.lifecycle !== 'removed' || model.id === savedRetirement)
    .sort((a, b) => Number(isRecommendedChoice(b)) - Number(isRecommendedChoice(a)))
    .map((model) => ({
      value: model.id,
      label: `${model.name}${model.recommended ? ' ★' : ''}`,
      description: catalogModelOptionDescription(model, t),
      wrapLabel: hasVisibleContributorDisclosure(model),
      badge: <ProviderIcon provider={model.descriptor.providerId} model={model.id} size="xs" />,
      keywords: [model.id, model.descriptor.family, model.descriptor.providerId, ...(model.descriptor.aliases ?? [])],
      disabled: model.descriptor.lifecycle === 'removed' || model.descriptor.availableToCredential === false,
    })), [models, savedRetirement, t]);

  return (
    <div data-catalog-surface={surface}>
      <NexaCombobox
        ariaLabel={t('settings.modelPickerAria')}
        className={`h-10 w-full cursor-pointer rounded-md border border-border bg-surface-1 px-3.5 text-sm text-text-primary transition-colors hover:border-border-hover focus:border-accent ${className}`}
        dataTestId={dataTestId}
        emptyLabel={t('settings.modelSearchNoResults')}
        onValueChange={onValueChange}
        options={options}
        placeholder={value || placeholder || t('settings.selectModel')}
        searchPlaceholder={t('settings.modelSearchPlaceholder')}
        value={selected?.id ?? value}
      />
    </div>
  );
}
