import { NexaSelect } from '../../components/ui/overlay';
import { useTranslation } from '../../i18n';
import { STT_PROVIDER_PRESETS } from '../../lib/sttProviderPresets';
import type { MeetingAsrChoice, MeetingAsrSelection } from './liveTransport';

const field = 'min-h-11 w-full min-w-0 rounded-lg border border-border bg-surface-0 px-3 py-2 text-sm text-text-primary';
const service = ({ selection: { connectionId, presetId } }: MeetingAsrChoice) => JSON.stringify([connectionId, presetId]);

export function MeetingSpeechPicker({choices, current, onChange}: {
  choices: MeetingAsrChoice[];
  current?: MeetingAsrChoice;
  onChange: (value: MeetingAsrSelection) => void;
}) {
  const {t} = useTranslation();
  const services = new Map<string, MeetingAsrChoice>();
  for (const choice of choices) {
    if (!services.has(service(choice)) || choice.isDefault) services.set(service(choice), choice);
  }
  const selected = current ? service(current) : '';
  const models = choices.filter(c => service(c) === selected);
  return <div className="min-w-0 space-y-3 text-xs font-medium text-text-secondary">
    <label className="block space-y-1.5">
      <span>{t('live.asrProvider')}</span>
      <NexaSelect className={field} value={selected} onChange={e => {
        const option = services.get(e.target.value);
        if (option) onChange(option.selection);
      }}>
        <option disabled value="">{t('live.selectConnection')}</option>
        {[...services].map(([key, route]) => {
          const preset = STT_PROVIDER_PRESETS.find(p => p.id === route.selection.presetId);
          return <option key={key} value={key}>{[route.account, preset?.name ?? route.selection.presetId].filter(Boolean).join(' · ')}</option>;
        })}
      </NexaSelect>
    </label>
    {current && <label className="block space-y-1.5">
      <span>{t('live.asrModel')}</span>
      <NexaSelect className={field} value={current.selection.model} onChange={e => {
        const option = models.find(c => c.selection.model === e.target.value);
        if (option) onChange(option.selection);
      }}>
        {models.map(({selection, nativeDiarization}) => <option key={selection.model} value={selection.model}>
          {selection.model}{nativeDiarization ? ' · ' + t('live.nativeDiarization') : ''}
        </option>)}
      </NexaSelect>
    </label>}
    {current && <p className="text-xs leading-relaxed text-text-tertiary">{t(current.nativeDiarization ? 'live.nativeDiarization' : 'live.localDiarization')}</p>}
  </div>;
}
