import { useEffect, useRef, useState } from 'react';
import { Headphones } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { NexaSelect } from '../../components/ui/overlay';
import { SpeechSettingsHeader } from '../../components/settings/SpeechSettingsHeader';
import type { LiveConnection, LiveProtocol } from './liveTransport';
import { acceptsDuplexSelection, duplexModels, duplexProviders, supportsDuplex, type DuplexSelection } from './duplexPreference';
export { duplexProviders, type DuplexSelection } from './duplexPreference';

const field = 'min-h-10 w-full min-w-0 rounded-lg border border-border bg-surface-1 px-3 py-2 text-sm text-text-primary';

export function DuplexModelSetup({ connections, selection, onUse, onConfigure, disabled = false, initiallyExpanded = false, initialProtocol, error, onEdit, savedNotice }: {
  connections: LiveConnection[];
  selection?: DuplexSelection;
  onUse: (selection: DuplexSelection) => void;
  onConfigure?: (protocol: LiveProtocol) => void;
  disabled?: boolean;
  initiallyExpanded?: boolean;
  initialProtocol?: LiveProtocol;
  onEdit?: () => void;
  savedNotice?: string;
  error?: string;
}) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(initiallyExpanded);
  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (initiallyExpanded) {
      setExpanded(true);
      panel.current?.scrollIntoView?.({ block: 'start' });
    }
  }, [initiallyExpanded]);
  const [chosenProtocol, setProtocol] = useState<LiveProtocol | undefined>(initialProtocol);
  const [chosenId, setId] = useState('');
  const [chosenModel, setModel] = useState('');
  const activeId = selection?.connectionId;
  const activeProtocol = selection?.protocol;
  const activeModel = selection?.model;
  useEffect(() => {
    if (activeProtocol && activeId && activeModel && (!initialProtocol || activeProtocol === initialProtocol)) {
      setProtocol(activeProtocol);
      setId(activeId);
      setModel(activeModel);
    }
  }, [activeId, activeProtocol, activeModel, initialProtocol]);
  const protocols = Object.keys(duplexProviders) as LiveProtocol[];
  const protocol = chosenProtocol ?? protocols.find(p => connections.some(c => supportsDuplex(c, p))) ?? 'openAiRealtime';
  const eligible = connections.filter(c => supportsDuplex(c, protocol));
  const connection = eligible.find(c => c.id === chosenId) ?? eligible.find(c => c.isDefault) ?? eligible[0];
  const models = connection ? duplexModels(connection, protocol) : [duplexProviders[protocol].model];
  const model = models.includes(chosenModel) ? chosenModel : models[0];
  const activeSummary = selection && acceptsDuplexSelection(connections, selection)
    ? `${duplexProviders[selection.protocol].name} · ${selection.model}`
    : t('live.duplexUnavailable');
  const form = <fieldset disabled={disabled} data-testid="duplex-model-setup" className="min-w-0 space-y-3 border-t border-border p-4 text-text-primary">
    <legend className="sr-only">{t('live.duplexModels')}</legend>
    {error && <p role="alert" className="text-sm text-danger">{error}</p>}
    <div className="grid min-w-0 gap-3 sm:grid-cols-2">
      <label className="min-w-0 space-y-1 text-xs text-text-secondary"><span>{t('live.duplexProvider')}</span>
        <NexaSelect className={field} value={protocol} onChange={event => { onEdit?.(); setProtocol(event.target.value as LiveProtocol); setModel(''); setId(''); }}>
          {protocols.map(p => <option key={p} value={p}>{duplexProviders[p].name}</option>)}
        </NexaSelect>
      </label>
      {connection && <label className="min-w-0 space-y-1 text-xs text-text-secondary"><span>{t('live.savedConnection')}</span>
        <NexaSelect className={field} value={connection.id} onChange={event => { onEdit?.(); setId(event.target.value); setModel(''); }}>
          {eligible.map(c => <option key={c.id} value={c.id}>{c.name}</option>)}
        </NexaSelect>
      </label>}
    </div>
    {connection && models.length > 1 ? <label className="block space-y-1 text-xs text-text-secondary"><span>{t('live.model')}</span>
      <NexaSelect className={field} value={model} onChange={event => { onEdit?.(); setModel(event.target.value); }}>
        {models.map(id => <option key={id} value={id}>{id}</option>)}
      </NexaSelect></label> : <p className="break-all text-sm text-text-secondary">{model}</p>}
    {connection && model
      ? <button type="button" className="min-h-10 rounded-lg bg-accent px-3 py-2 text-sm font-medium text-white" onClick={() => onUse({connectionId:connection.id, protocol, model})}>{t('common.save')}</button>
      : <div className="space-y-2"><p className="text-xs text-text-secondary">{t('live.duplexNeedsKey')}</p>
        {onConfigure && <button type="button" className="min-h-10 rounded-lg border border-border px-3 py-2 text-sm font-medium" onClick={() => onConfigure(protocol)}>{t('live.configureKey')}</button>}</div>}
    {savedNotice && <p role="status" className="text-xs text-text-secondary">{savedNotice}</p>}
  </fieldset>;
  return <div ref={panel} className="rounded-lg border border-border bg-surface-2" data-testid="duplex-settings-panel">
    <SpeechSettingsHeader icon={<Headphones size={18} />} title={t('live.duplexModels')}
      summary={activeSummary} expanded={expanded}
      onToggle={() => setExpanded(value => !value)} />
    {expanded && form}
  </div>;
}
