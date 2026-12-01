import { useEffect, useState, type ReactNode } from 'react';
import { Headphones } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { NexaSelect } from '../../components/ui/overlay';
import { SpeechSettingsHeader } from '../../components/settings/SpeechSettingsHeader';
import type { LiveConnection, LiveProtocol } from './liveTransport';

export const duplexProviders = {
  openAiRealtime: { name: 'OpenAI Realtime', preset: 'openai', model: 'gpt-realtime-2.1' },
  geminiLive: { name: 'Gemini Live', preset: 'google', model: 'gemini-3.8-live' },
  qwenRealtime: { name: 'Qwen Omni Realtime', preset: 'alibaba-model-studio', model: 'qwen3.5-omni-flash-realtime' },
} satisfies Record<LiveProtocol, { name: string; preset: string; model: string }>;

export interface DuplexSelection {
  connectionId: string;
  protocol: LiveProtocol;
  model: string;
}

function supports(connection: LiveConnection, protocol: LiveProtocol) {
  return connection.voiceConversation && connection.nativeProtocols.includes(protocol);
}

export function acceptsDuplexSelection(connections: LiveConnection[], selection: DuplexSelection) {
  const connection = connections.find(item => item.id === selection.connectionId);
  return Boolean(connection && supports(connection, selection.protocol) &&
    (connection.duplexModels?.[selection.protocol] ?? [duplexProviders[selection.protocol].model]).includes(selection.model));
}

const field = 'min-h-10 w-full min-w-0 rounded-lg border border-border bg-surface-1 px-3 py-2 text-sm text-text-primary';

export function DuplexModelSetup({ connections, selection, onUse, onConfigure, disabled = false, collapsible = false, error, actionLabel, renderInputs }: {
  connections: LiveConnection[];
  selection?: DuplexSelection;
  onUse: (selection: DuplexSelection) => void;
  onConfigure?: (protocol: LiveProtocol) => void;
  disabled?: boolean;
  actionLabel?: string;
  renderInputs?: (selection: DuplexSelection, connection: LiveConnection) => ReactNode;
  collapsible?: boolean;
  error?: string;
}) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(false);
  const [chosenProtocol, setProtocol] = useState<LiveProtocol>();
  const [chosenId, setId] = useState('');
  const [chosenModel, setModel] = useState('');
  const activeId = selection?.connectionId;
  const activeProtocol = selection?.protocol;
  const activeModel = selection?.model;
  useEffect(() => {
    if (activeProtocol && activeId && activeModel) {
      setProtocol(activeProtocol);
      setId(activeId);
      setModel(activeModel);
    }
  }, [activeId, activeProtocol, activeModel]);
  const protocols = Object.keys(duplexProviders) as LiveProtocol[];
  const protocol = chosenProtocol ?? protocols.find(p => connections.some(c => supports(c, p))) ?? 'openAiRealtime';
  const eligible = connections.filter(c => supports(c, protocol));
  const connection = eligible.find(c => c.id === chosenId) ?? eligible.find(c => c.isDefault) ?? eligible[0];
  const models = connection?.duplexModels?.[protocol] ?? [duplexProviders[protocol].model];
  const model = models.includes(chosenModel) ? chosenModel : models[0];
  const form = <fieldset disabled={disabled} data-testid="duplex-model-setup" className={collapsible
    ? 'min-w-0 space-y-3 border-t border-border p-4 text-text-primary'
    : 'min-w-0 space-y-3 rounded-xl border border-border bg-surface-1 p-4 text-text-primary'}>
    <legend className={collapsible ? 'sr-only' : 'px-1 text-sm font-semibold'}>{!collapsible && <Headphones size={16} className="mr-2 inline text-accent" />}{t('live.duplexModels')}</legend>
    {error && <p role="alert" className="text-sm text-danger">{error}</p>}
    <div className="grid min-w-0 gap-3 sm:grid-cols-2">
      <label className="min-w-0 space-y-1 text-xs text-text-secondary"><span>{t('live.duplexProvider')}</span>
        <NexaSelect className={field} value={protocol} onChange={event => { setProtocol(event.target.value as LiveProtocol); setModel(''); setId(''); }}>
          {protocols.map(p => <option key={p} value={p}>{duplexProviders[p].name}</option>)}
        </NexaSelect>
      </label>
      {connection && <label className="min-w-0 space-y-1 text-xs text-text-secondary"><span>{t('live.savedConnection')}</span>
        <NexaSelect className={field} value={connection.id} onChange={event => { setId(event.target.value); setModel(''); }}>
          {eligible.map(c => <option key={c.id} value={c.id}>{c.name}</option>)}
        </NexaSelect>
      </label>}
    </div>
    {connection && models.length > 1 ? <label className="block space-y-1 text-xs text-text-secondary"><span>{t('live.model')}</span>
      <NexaSelect className={field} value={model} onChange={event => setModel(event.target.value)}>
        {models.map(id => <option key={id} value={id}>{id}</option>)}
      </NexaSelect></label> : <p className="break-all text-sm text-text-secondary">{model}</p>}
    {connection && model && renderInputs?.({connectionId:connection.id, protocol, model}, connection)}
    {connection && model
      ? <button type="button" className="min-h-10 rounded-lg bg-accent px-3 py-2 text-sm font-medium text-white" onClick={() => onUse({connectionId:connection.id, protocol, model})}>{actionLabel ?? t('live.useSavedKey')}</button>
      : <div className="space-y-2"><p className="text-xs text-text-secondary">{t('live.duplexNeedsKey')}</p>
        {onConfigure && <button type="button" className="min-h-10 rounded-lg border border-border px-3 py-2 text-sm font-medium" onClick={() => onConfigure(protocol)}>{t('live.configureKey')}</button>}</div>}
  </fieldset>;
  if (!collapsible) return form;
  return <div className="rounded-lg border border-border bg-surface-2" data-testid="duplex-settings-panel">
    <SpeechSettingsHeader icon={<Headphones size={18} />} title={t('live.duplexModels')}
      summary={`${duplexProviders[protocol].name} · ${model}`} expanded={expanded}
      onToggle={() => setExpanded(value => !value)} />
    {expanded && form}
  </div>;
}
