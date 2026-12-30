import { useId } from 'react';
import { Wrench } from 'lucide-react';
import { NexaPopover, NexaPopoverContent, NexaPopoverTrigger } from '../../components/ui/overlay/Popover';
import { useTranslation } from '../../i18n';

/** Consent belongs to the next call. The caller owns the route and resets it. */
export function VoiceToolsSwitch({ checked, onChange, compact = false, disabled = false }: {
  checked: boolean;
  onChange: (value: boolean) => void;
  compact?: boolean;
  disabled?: boolean;
}) {
  const { t } = useTranslation();
  const hint = useId();
  const label = t('live.voiceTools');
  const control = <div className="space-y-1">
    <label className="flex min-h-10 cursor-pointer items-center gap-2 text-sm font-medium">
      <Wrench size={15} aria-hidden/>{label}
      <input type="checkbox" role="switch" className="ml-auto size-4 accent-accent" checked={checked}
        disabled={disabled} aria-describedby={hint} onChange={e => onChange(e.target.checked)}/>
    </label>
    <p id={hint} className="text-xs leading-5 text-text-secondary">{t('live.voiceToolsHint')}</p>
  </div>;
  if (!compact) return control;
  return <NexaPopover>
    <NexaPopoverTrigger asChild>
      <button type="button" aria-label={label} title={label} aria-pressed={checked} disabled={disabled}
        className={`inline-flex size-9 shrink-0 items-center justify-center rounded-full ${checked ? 'bg-accent/15 text-accent' : 'text-text-secondary hover:bg-surface-2'}`}>
        <Wrench size={16} aria-hidden/>
      </button>
    </NexaPopoverTrigger>
    <NexaPopoverContent side="top" align="end" aria-label={label}
      className="w-64 max-w-[calc(100vw-24px)] rounded-xl border border-border bg-surface-1 p-3 text-text-primary shadow-xl">
      {control}
    </NexaPopoverContent>
  </NexaPopover>;
}
