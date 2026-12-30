import { useEffect, useRef, useState } from 'react';
import { DuplexVoicePicker } from './DuplexVoicePicker';
import { Headphones } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { NexaSelect } from '../../components/ui/overlay';
import { SpeechSettingsHeader } from '../../components/settings/SpeechSettingsHeader';
import type { LiveConnection, LiveProtocol } from './liveTransport';
import { acceptsDuplexSelection, liveModelInfo, duplexModels, duplexProviders, qwenVoiceAccountBase, routerAcceptsText, supportsDuplex, supportsLiveFrames, supportsLiveTools, type DuplexSelection } from './duplexPreference';
export { duplexProviders, type DuplexSelection } from './duplexPreference';

const field = 'min-h-10 w-full min-w-0 rounded-lg border border-border bg-surface-1 px-3 py-2 text-sm text-text-primary';

export function DuplexModelSetup({ connections, selection, onUse, onConfigure, disabled = false, embedded = false, initiallyExpanded = false, initialProtocol, error, onEdit, savedNotice, onTest, onSaveAccount, onRemoveAccount }: {
  connections: LiveConnection[];
  selection?: DuplexSelection;
  onUse: (selection: DuplexSelection) => void;
  onConfigure?: (protocol: LiveProtocol) => void;
  disabled?: boolean;
  initiallyExpanded?: boolean;
  embedded?: boolean;
  initialProtocol?: LiveProtocol;
  onEdit?: () => void;
  onTest?: (choice: DuplexSelection) => Promise<void>;
  onSaveAccount?: (protocol: LiveProtocol, baseUrl: string | null, key: string) => Promise<LiveConnection>;
  onRemoveAccount?: (id: string) => Promise<void>;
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
  const [adding, setAdding] = useState(false);
  const [secret, setSecret] = useState('');
  const [region, setRegion] = useState('beijing');
  const [workspaceId, setWorkspaceId] = useState('');
  const [pending, setPending] = useState(false);
  const [feedback, setFeedback] = useState('');
  const [issue, setIssue] = useState('');
  const clearFeedback = () => { setFeedback(''); setIssue(''); onEdit?.(); };
  async function check(action: () => Promise<void>) {
    clearFeedback(); setPending(true);
    try { await action(); } catch (failure) { setIssue(String(failure)); } finally { setPending(false); }
  }
  const [chosenId, setId] = useState('');
  const [chosenModel, setModel] = useState('');
  const [chosenVoice, setVoice] = useState('');
  const activeId = selection?.connectionId;
  const activeProtocol = selection?.protocol;
  const activeModel = selection?.model;
  const activeVoice = selection?.voice;
  useEffect(() => {
    if (activeProtocol && activeId && activeModel && (!initialProtocol || activeProtocol === initialProtocol)) {
      setProtocol(activeProtocol);
      setId(activeId);
      setModel(activeModel);
      setVoice(activeVoice ?? '');
    }
  }, [activeId, activeProtocol, activeModel, activeVoice, initialProtocol]);
  const protocols = Object.keys(duplexProviders) as LiveProtocol[];
  const protocol = chosenProtocol ?? protocols.find(p => connections.some(c => supportsDuplex(c, p))) ?? 'openAiRealtime';
  const eligible = connections.filter(c => supportsDuplex(c, protocol));
  const connection = eligible.find(c => c.id === chosenId) ?? eligible.find(c => c.isDefault) ?? eligible[0];
  const models = connection ? duplexModels(connection, protocol) : [duplexProviders[protocol].model];
  const model = models.includes(chosenModel) ? chosenModel : models[0];
  const modelInfo = liveModelInfo(protocol,model);
  const replacement = modelInfo?.replacement && models.includes(modelInfo.replacement) ? modelInfo.replacement : undefined;
  const bases=duplexProviders[protocol].accountBases;
  const [accountBase,setAccountBase]=useState('');
  const voices = connection?.duplexVoices?.[protocol]?.[model];
  const voice = voices && (voices.custom || voices.presets.includes(chosenVoice)) ? chosenVoice.trim() : '';
  const choice = { connectionId: connection?.id ?? '', protocol, model, ...(voice && { voice }) };
  const clearVoice = () => setVoice('');
  const qwen = protocol === 'qwenRealtime' || protocol === 'qwenAudioLive';
  const qwenBase = qwen ? qwenVoiceAccountBase(protocol, region, workspaceId) : null;
  const workspaceModel = duplexProviders[protocol].workspaceDefaultModel;
  const invalidWorkspace = qwen && !!workspaceId.trim() && !qwenBase;
  const activeSummary = selection && acceptsDuplexSelection(connections, selection)
    ? [duplexProviders[selection.protocol].name, selection.model, selection.voice].filter(Boolean).join(' · ')
    : t('live.duplexUnavailable');
  const form = <fieldset disabled={disabled || pending} data-testid="duplex-model-setup" className="min-w-0 space-y-3 border-t border-border p-4 text-text-primary">
    <legend className="sr-only">{t('live.duplexModels')}</legend>
    {error && <p role="alert" className="text-sm text-danger">{error}</p>}
    <div className="grid min-w-0 gap-3 sm:grid-cols-2">
      <label className="min-w-0 space-y-1 text-xs text-text-secondary"><span>{t('live.duplexProvider')}</span>
        <NexaSelect className={field} value={protocol} onChange={event => { clearFeedback(); clearVoice(); setSecret(''); setAccountBase(''); setRegion('beijing'); setWorkspaceId(''); setProtocol(event.target.value as LiveProtocol); setModel(''); setId(''); }}>
          {protocols.map(p => <option key={p} value={p}>{duplexProviders[p].name}</option>)}
        </NexaSelect>
      </label>
      {connection && <label className="min-w-0 space-y-1 text-xs text-text-secondary"><span>{t('live.savedConnection')}</span>
        <NexaSelect className={field} value={connection.id} onChange={event => { clearFeedback(); clearVoice(); setId(event.target.value); setModel(''); }}>
          {eligible.map(c => <option key={c.id} value={c.id}>{c.name}</option>)}
        </NexaSelect>
      </label>}
    </div>
    {connection && models.length > 1 ? <label className="block space-y-1 text-xs text-text-secondary"><span>{t('live.model')}</span>
      <NexaSelect className={field} value={model} onChange={event => { clearFeedback(); clearVoice(); setModel(event.target.value); }}>
        {models.map(id => <option key={id} value={id}>{id}</option>)}
      </NexaSelect></label> : (connection || !workspaceModel) && <p className="break-all text-sm text-text-secondary">{model}</p>}
    {replacement && <div className="flex flex-wrap items-center gap-2 rounded-lg border border-border p-2 text-xs" data-testid="duplex-upgrade">
      <span className="min-w-0 flex-1">{t('live.recommendedVoiceModel')}{modelInfo?.expiresAt && ' · '+t('live.voiceSunset',{date:modelInfo.expiresAt})}</span>
      <button type="button" className="min-h-9 break-all rounded-md px-2 font-medium text-accent hover:bg-surface-1"
        onClick={()=>{clearFeedback();clearVoice();setModel(replacement);}}>→ {replacement}</button>
    </div>}
    {modelInfo?.capabilities?.wire==='geminiInteractions' && <p className="text-xs text-text-secondary">{t('live.geminiDuplexHint')}</p>}
    {voices && <DuplexVoicePicker key={JSON.stringify([connection?.id, protocol, model])} className={field}
      choices={voices} value={chosenVoice} onChange={value => { clearFeedback(); setVoice(value); }}/>}
    {connection && <div className="flex flex-wrap gap-2 text-xs text-text-secondary">
      {supportsLiveTools(connection,protocol,model) && <span className="rounded bg-surface-1 px-2 py-1">{t('live.localTools')}</span>}
      <span className="rounded bg-surface-1 px-2 py-1">{t(supportsLiveFrames(connection,protocol,model) ? 'live.visualInput' : 'live.audioOnly')}</span>
      {protocol === 'openRouterRealtime' && !routerAcceptsText(model) && <span className="rounded bg-surface-1 px-2 py-1">{t('live.noTypedTurns')}</span>}
    </div>}
    {onSaveAccount && <div className="space-y-2">
      {workspaceModel && (adding || !models.includes(workspaceModel)) && <p className="text-xs leading-5 text-text-secondary" data-testid="duplex-workspace-hint">
        {t('live.workspaceModelHint', { model: workspaceModel })}
      </p>}
      <button type="button" aria-expanded={adding} className="min-h-10 rounded-lg border border-border px-3 text-sm" onClick={() => { clearFeedback(); setSecret(''); setAdding(value => !value); }}>{t('live.dedicatedKey')}</button>
      {adding && <div className="grid gap-2">
        <label className="grid gap-1 text-xs">{t('settings.apiKey')}<input className={field} type="password" autoComplete="new-password" value={secret} onChange={e => setSecret(e.target.value)}/></label>
        {bases && <label className="grid gap-1 text-xs">{t('settings.baseUrl')}
          <NexaSelect className={field} value={bases.includes(accountBase)?accountBase:bases[0]} onChange={event=>{setSecret('');setAccountBase(event.target.value);}}>
            {bases.map(base=><option key={base} value={base}>{base}</option>)}
          </NexaSelect></label>}
        {qwen && <div className="grid min-w-0 gap-2 sm:grid-cols-2">
          <label className="grid min-w-0 gap-1 text-xs">{t('live.endpoint')}<NexaSelect className={field} value={region} onChange={e => { clearFeedback(); setRegion(e.target.value); }}>
            <option value="beijing">cn-beijing</option><option value="singapore">ap-southeast-1</option>
          </NexaSelect></label>
          <label className="grid min-w-0 gap-1 text-xs">{t('live.workspaceId')}<input className={field} value={workspaceId}
            aria-invalid={invalidWorkspace} required={protocol === 'qwenAudioLive'} placeholder={`ws-… / ${t('live.workspaceEndpoint')}`}
            autoCapitalize="none" spellCheck={false} onChange={e => { clearFeedback(); setWorkspaceId(e.target.value); }}/></label>
          {invalidWorkspace && <span role="alert" className="text-xs text-danger sm:col-span-2">{t('live.workspaceInvalid')}</span>}
        </div>}
        <button type="button" className="min-h-10 justify-self-start rounded-lg border border-border px-3" disabled={!secret.trim() || (qwen && !qwenBase)}
          onClick={() => void check(async () => {
            const base = bases ? (bases.includes(accountBase)?accountBase:bases[0]) : qwenBase;
            const saved = await onSaveAccount(protocol, base, secret);
            setId(saved.id); setModel(''); clearVoice(); setSecret(''); setWorkspaceId(''); setAdding(false);
          })}>{t('common.add')}</button>
      </div>}
    </div>}
    {connection && onTest && <button type="button" className="mr-2 min-h-10 rounded-lg border border-border px-3 text-sm"
      onClick={() => void check(async () => { await onTest(choice); setFeedback(t('settings.connectionSuccess')); })}>{t('settings.testConnection')}</button>}
    {connection?.duplexOnly && onRemoveAccount && <button type="button" className="mr-2 min-h-10 px-3 text-sm" onClick={() => void check(async () => { await onRemoveAccount(connection.id); setId(''); })}>{t('common.remove')}</button>}
    {feedback && <p role="status" className="text-xs text-text-secondary">{feedback}</p>}
    {issue && <p role="alert" className="text-sm text-danger">{issue}</p>}
    {connection && model
      ? <button type="button" className="min-h-10 rounded-lg bg-accent px-3 py-2 text-sm font-medium text-white" onClick={() => onUse(choice)}>{t('common.save')}</button>
      : <div className="space-y-2">{!embedded && <p className="text-xs text-text-secondary">{t('live.duplexNeedsKey')}</p>}
        {onConfigure && duplexProviders[protocol].preset && <button type="button" className="min-h-10 rounded-lg border border-border px-3 py-2 text-sm font-medium" onClick={() => onConfigure(protocol)}>{t('live.configureKey')}</button>}</div>}
    {savedNotice && <p role="status" className="text-xs text-text-secondary">{savedNotice}</p>}
  </fieldset>;
  if (embedded) return form;
  return <div ref={panel} className="rounded-lg border border-border bg-surface-2" data-testid="duplex-settings-panel">
    <SpeechSettingsHeader icon={<Headphones size={18} />} title={t('live.duplexModels')}
      summary={activeSummary} expanded={expanded}
      onToggle={() => { setSecret(''); setAdding(false); setExpanded(value => !value); }} />
    {expanded && form}
  </div>;
}
