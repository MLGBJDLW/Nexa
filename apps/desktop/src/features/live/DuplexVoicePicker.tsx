import { useState } from 'react';
import { NexaSelect } from '../../components/ui/overlay';
import { useTranslation } from '../../i18n';

interface DuplexVoicePickerProps {
  choices: { presets: string[]; custom: boolean };
  value: string;
  onChange: (voice: string) => void;
  className: string;
}

export function DuplexVoicePicker({ choices, value, onChange, className }: DuplexVoicePickerProps) {
  const { t } = useTranslation();
  const [custom, setCustom] = useState(false);
  const editing = choices.custom && (custom || (!!value && !choices.presets.includes(value)));
  return (
    <>
      <label className="block space-y-1 text-xs text-text-secondary">
        <span>{t('settings.ttsVoice')}</span>
        <NexaSelect
          className={className}
          value={editing ? '__custom' : value}
          onChange={event => {
            const id = event.target.value;
            setCustom(id === '__custom');
            onChange(id === '__custom' ? '' : id);
          }}
        >
          <option value="">{t('workflows.providerDefault')}</option>
          {choices.presets.map(id => <option key={id} value={id}>{id}</option>)}
          {choices.custom && <option value="__custom">{t('settings.ttsCustomVoiceId')}</option>}
        </NexaSelect>
      </label>
      {editing && (
        <input
          className={className}
          aria-label={t('settings.ttsCustomVoiceId')}
          maxLength={256}
          autoCapitalize="none"
          spellCheck={false}
          value={value}
          onChange={event => onChange(event.target.value)}
        />
      )}
    </>
  );
}
