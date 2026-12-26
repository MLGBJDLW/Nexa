import { Check, TriangleAlert } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from '../../i18n';
import type { AppConfig } from '../../types/conversation';
import { ComputerUseGlyph } from '../ComputerUseGlyph';

type Mode = NonNullable<AppConfig['computerUseMode']>;

export function ComputerUseModePicker({ mode = 'standard', disabled, onChange, phone = false, onOpenFast }: {
  mode?: Mode; disabled: boolean; onChange: (mode: Mode) => void; phone?: boolean;
  onOpenFast?: () => void;
}) {
  const { t } = useTranslation();
  const id = useId();
  return <fieldset className="min-w-0" disabled={disabled} data-testid="computer-use-modes">
    <legend className="sr-only">{t('settings.computerUse')}</legend>
    <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
      {(['standard', 'fast'] as const).map(value => {
        const fast = value === 'fast';
        const selected = mode === value;
        return <label key={value} data-selected={selected}
          className={`relative flex min-w-0 cursor-pointer items-start gap-3 rounded-xl border p-3.5 transition-colors focus-within:ring-2 focus-within:ring-accent motion-reduce:transition-none ${disabled ? 'cursor-wait opacity-65' : ''} ${selected ? 'border-accent bg-accent/5' : 'border-border hover:bg-surface-2'}`}>
          <input type="radio" name={id} value={value} checked={selected} className="sr-only"
            onClick={fast && selected && !disabled ? onOpenFast : undefined}
            aria-labelledby={`${id}-${value}`} aria-describedby={`${id}-${value}-hint${fast ? ' ' + id + '-cost' : ''}`}
            onChange={() => onChange(value)} />
          <span className={`mt-0.5 shrink-0 ${selected ? 'text-accent' : 'text-text-secondary'}`}><ComputerUseGlyph size={21} fast={fast}/></span>
          <span className="min-w-0 flex-1">
            <span className="flex items-center justify-between gap-1 text-sm font-semibold text-text-primary">
              <span id={`${id}-${value}`}>{t(fast ? 'settings.computerUseFast' : 'settings.computerUseStandard')}</span>
              <span className={`grid size-4 shrink-0 place-items-center rounded-full border ${selected ? 'border-accent bg-accent text-white' : 'border-border'}`}>{selected && <Check size={12} strokeWidth={3} aria-hidden/>}</span>
            </span>
            <span className="mt-1 block text-xs leading-5 text-text-secondary" id={`${id}-${value}-hint`}>
              {fast ? t(phone ? 'settings.computerUseFastPhoneHint' : 'settings.computerUseFastHint') : t('settings.computerUseStandardHint')}
            </span>
          </span>
        </label>;
      })}
    </div>
    <p className="mt-3 flex items-start gap-2 text-xs leading-5 text-text-secondary" id={`${id}-cost`}>
      <TriangleAlert size={15} className="mt-0.5 shrink-0 text-warning" aria-hidden/>{t('settings.computerUseCost')}
    </p>
  </fieldset>;
}
