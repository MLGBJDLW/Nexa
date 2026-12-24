import { useEffect, useState } from 'react';
import { useTranslation } from '../../i18n';
import { getCapabilityRegistryProjection } from '../../lib/api';
import type { VisionTurnOverride } from '../../types/conversation';
import { NexaSelect } from '../ui/overlay';

/** A choice belongs to one set of images and one agent. */
export function useVisionDecision(agentId?: string) {
  const [policy, setPolicy] = useState<{agentId: string; ask: boolean}>();
  useEffect(() => {
    if (!agentId) return;
    let cancelled = false;
    void getCapabilityRegistryProjection({agentId}).then(projection => {
      const mode = projection.capabilities.find(route => route.capabilityId === 'vision')?.options.mode;
      if (!cancelled) setPolicy({agentId, ask:mode === 'ask'});
    }).catch(() => {
      if (!cancelled) setPolicy({agentId, ask:false});
    });
    return () => { cancelled = true; };
  }, [agentId]);
  return !!agentId && (policy?.agentId !== agentId || policy.ask);
}

export function VisionTurnSelector({ask, value, onChange}: {
  ask: boolean;
  value: VisionTurnOverride | null;
  onChange: (next: VisionTurnOverride | null) => void;
}) {
  const {t} = useTranslation();
  return <div className="flex flex-wrap items-center justify-between gap-3 px-3 pt-2" data-testid="vision-turn-selector">
    <div className="min-w-0">
      <p className="text-[11px] font-medium text-text-secondary">{t('chat.visionTurnTitle')}</p>
      {ask && value === null && <p className="text-[10px] text-warning">{t('chat.visionTurnRequired')}</p>}
    </div>
    <NexaSelect className="max-w-full rounded-md border border-border bg-surface-0 px-2 py-1 text-[11px] text-text-primary"
      value={value ?? ''} onChange={event => onChange((event.target.value || null) as VisionTurnOverride | null)}
      aria-label={t('chat.visionTurnTitle')}>
      <option value="" disabled={ask}>{t('chat.visionTurnUseSettings')}</option>
      <option value="auto">{t('chat.visionTurnAuto')}</option>
      <option value="ocr_only">{t('chat.visionTurnOcr')}</option>
      <option value="vision_only">{t('chat.visionTurnVision')}</option>
    </NexaSelect>
  </div>;
}
