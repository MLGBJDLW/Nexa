import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import { ArrowLeft, Blocks, Check, ChevronDown, ChevronRight, GitFork, Search, ShieldCheck, SlidersHorizontal, Sparkles, Clock3, X, Maximize2, UserRound, Users, Zap, Milestone, CodeXml, BookOpen } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { advisorTeams, presetProfiles, removeAdvisorTeam, saveAdvisorTeam, type OrchestrationSelection } from '../../lib/chatOrchestrationPolicy';
import type { CustomOrchestrationOptions, WorkerRoutes } from '../../lib/agentChatRequest';
import { findProviderPreset } from '../../lib/providerPresets';
import type { AgentConfig } from '../../types/conversation';
import { advisorRoutes, MAX_ADVISORS, readMoaRoles, type CustomAdvisor, type OrchestrationProfile, type MoaPresetId, type MoaRole, type MoaRoleModel, type MoaRoleModels } from '../../lib/agentChatRequest';
import { desktopModelChoices, isSubscriptionProvider, subscriptionModelUnavailable } from '../../features/models/desktopModelChoices';
import type { ModelChoices } from '../../features/models/modelChoices';
import { NexaPopover, NexaPopoverContent, NexaPopoverTrigger, NexaSelect } from '../ui/overlay';
import { WorkerAssignments, useWorkerCatalog } from './WorkerAssignments';
import { WindowedRows } from '../WindowedRows';

const roles = [
  {id:'architect', icon:Blocks, title:'chat.architectRole', detail:'chat.architectDetail'},
  {id:'analyst', icon:Search, title:'chat.analystRole', detail:'chat.analystDetail'},
  {id:'reviewer', icon:ShieldCheck, title:'chat.reviewerRole', detail:'chat.reviewerDetail'},
] as const;

export type ArchitectureSettings = {
  connections: AgentConfig[];
  mainId?: string;
  mainModel?: string;
  runtime: 'api' | 'subscription' | 'acp';
  disabled: boolean;
  streaming: boolean;
  active: boolean;
  preset: MoaPresetId;
  roles?: MoaRoleModels;
  pending?: MoaRoleModels;
  setPending: (value?: MoaRoleModels) => void;
  customPreset: boolean;
  setCustomPreset: (value:boolean) => void;
  profile: OrchestrationProfile;
  nexus: boolean;
  customFields?: ReactNode;
  onSelect: (selection: OrchestrationSelection) => void;
  workerRoutes?: WorkerRoutes;
  pendingWorkers?: WorkerRoutes;
  setPendingWorkers: (routes?: WorkerRoutes) => void;
  onWorkers: (routes?: WorkerRoutes) => void;
  customOptions: CustomOrchestrationOptions;
  onProfile: (profile: OrchestrationProfile) => void;
  onNexus: () => void;
  onFleet?: () => void;
  onCloseAutoFocus: (event: Event) => void;
  qualityOpen: boolean;
  setQualityOpen: (open: boolean) => void;
};

type Props = ArchitectureSettings & {
  open: boolean;
  onOpenChange: (open:boolean)=>void;
  onAdvanced: ()=>void;
};

function sameConnection(current: AgentConfig, pick: MoaRoleModel) {
  return current.id === pick.connectionId && current.provider === pick.provider
    && (current.providerEndpointId ?? null) === pick.providerEndpointId;
}

function advisorConnection(choices: AgentConfig[], pick: MoaRoleModel) {
  return subscriptionModelUnavailable(pick) ? undefined : choices.find(c => sameConnection(c, pick));
}

function ModelList({choices, selected, mainId, onPick, allowOff = true}: {
  allowOff?: boolean;
  choices: AgentConfig[]; selected?: MoaRoleModel; mainId?:string;
  onPick: (selection?:MoaRoleModel)=>void;
}) {
  const {t} = useTranslation();
  const [id,setId] = useState(selected?.connectionId ?? mainId);
  const [query,setQuery] = useState('');
  const connection = choices.find(c=>c.id===id) ?? choices[0];
  const generation = useSyncExternalStore(desktopModelChoices.subscribe, desktopModelChoices.generation);
  const [loaded,setLoaded] = useState<{id:string;generation:number;revision:number;catalog:ModelChoices | null}>();
  const [revision, setRevision] = useState(0);
  const lastRevision = useRef(0);
  const connectionId = connection?.id;
  useEffect(()=>{
    if (!connectionId) return;
    let current=true;
    const force = revision !== lastRevision.current;
    lastRevision.current = revision;
    const settle = (catalog: ModelChoices | null) => {
      if (current) setLoaded({id:connectionId,generation,revision,catalog});
    };
    void desktopModelChoices(connectionId, force).then(settle, () => settle(null));
    return ()=>{current=false;};
  },[connectionId,generation,revision]);
  const catalog = loaded?.id === connectionId && loaded?.generation === generation && loaded.revision === revision
    ? loaded.catalog : connectionId && !revision ? desktopModelChoices.peek(connectionId) : undefined;
  const subscription = !!connection && isSubscriptionProvider(connection.provider);
  const savedModel = connection && selected && sameConnection(connection,selected) ? selected.model : connection?.model;
  const {models, unavailable} = useMemo(()=>{
    const names=new Map<string,string>();
    // A subscription's saved ID is not an entitlement. Wait for the account
    // check, retaining offline fallbacks but honoring even a successful empty list.
    if (!subscription || (catalog !== undefined && !catalog?.discoverySucceeded)) {
      if (connection?.model) names.set(connection.model,connection.model);
      if (savedModel) names.set(savedModel,savedModel);
    }
    for (const model of catalog?.models ?? []) {
      if (model.available===false) names.delete(model.id);
      else names.set(model.id,model.name || model.id);
    }
    return {models: [...names], unavailable: subscription && catalog?.discoverySucceeded && savedModel && !names.has(savedModel)};
  },[connection?.model,savedModel,subscription,catalog]);
  const failed = subscription && catalog !== undefined && !catalog?.discoverySucceeded;
  const filtered = useMemo(() => {
    const filter = query.trim().toLowerCase();
    return filter ? models.filter(([model,name])=>(name+' '+model).toLowerCase().includes(filter)) : models;
  }, [models, query]);
  return <div className="space-y-2 p-3">
    <NexaSelect value={connection?.id ?? ''} data-testid="architecture-connection"
      aria-label={t('chat.architectureConnection')}
      onChange={e=>{setId(e.target.value);setQuery('');}}
      className="h-9 w-full rounded-lg border border-border bg-surface-2 px-2 text-sm">
      {choices.map(c=><option key={c.id} value={c.id}>{c.name} · {c.provider}</option>)}
    </NexaSelect>
    <label className="flex items-center gap-2 rounded-lg border border-border bg-surface-0 px-2.5 text-text-tertiary focus-within:border-accent">
      <Search size={14}/><input value={query} onChange={e=>setQuery(e.target.value)}
        onKeyDown={event=>{if(event.key==='Enter'){event.preventDefault();event.stopPropagation();}}}
        placeholder={t('settings.modelSearchPlaceholder')} aria-label={t('settings.modelSearchPlaceholder')}
        className="h-9 min-w-0 flex-1 bg-transparent text-sm text-text-primary outline-none"/>
    </label>
    {(unavailable || failed) && <p role="status" className="break-words text-xs text-warning">
      {unavailable ? `${savedModel} · ${t('settings.modelCredentialUnavailable')} · ${t('settings.selectModel')}` : t('settings.modelCatalogLoadFailed')}
      <button type="button" className="ml-2 text-accent" onClick={()=>setRevision(n=>n+1)}>{t('remote.refreshModels')}</button>
    </p>}
    <div className="max-h-60 overflow-y-auto overscroll-contain" data-testid="architecture-models">
      {connection && <WindowedRows rows={filtered} rowKey={([model]) => model} estimate={40}
        pinnedIndex={filtered.findIndex(([model]) => model === selected?.model)}>{([model,name])=>{
        const checked=selected?.model===model && sameConnection(connection,selected);
        return <button type="button" key={model} data-model={model} aria-pressed={checked}
          className="flex w-full items-center justify-between gap-2 rounded-md px-2.5 py-2 text-left text-sm hover:bg-surface-2 aria-pressed:bg-accent/10"
          onClick={()=>onPick({connectionId:connection.id,provider:connection.provider,
            providerEndpointId:connection.providerEndpointId ?? null,model})}>
          <span className="min-w-0 truncate">{name}{name!==model && <span className="block truncate text-xs text-text-tertiary">{model}</span>}</span>
          {checked && <Check size={15} className="shrink-0 text-accent"/>}
        </button>;
      }}</WindowedRows>}
      {!filtered.length && (models.length > 0 || !(unavailable || failed)) && <p className="p-3 text-xs text-text-tertiary">
        {catalog === undefined && connection ? t('common.loading') : t('settings.modelSearchNoResults')}
      </p>}
    </div>
    {allowOff && selected && <button type="button" className="w-full rounded-md border border-border py-2 text-xs hover:bg-surface-2" onClick={()=>onPick()}>{t('chat.roleOff')}</button>}
  </div>;
}


function AdvisorEditor({existing, others, choices, mainId, disabled, onSave}: {
  existing?: CustomAdvisor;
  others: CustomAdvisor[];
  choices: AgentConfig[];
  mainId?: string;
  disabled: boolean;
  onSave: (entry?:CustomAdvisor)=>void;
}) {
  const {t} = useTranslation();
  const [name,setName] = useState(existing?.name ?? '');
  const [brief,setBrief] = useState(existing?.brief ?? '');
  const [route,setRoute] = useState(existing?.route);
  const [picking,setPicking] = useState(false);
  const connection = route && advisorConnection(choices, route);
  const valid = route && connection && readMoaRoles({advisors:[...others,{name,brief,route}]});
  const field = 'mt-1 w-full rounded-lg border border-border bg-surface-0 px-2.5 py-2 text-sm text-text-primary focus:border-accent';
  if (picking) return <>
    <button type="button" className="mx-3 mt-2 text-xs text-accent" onClick={()=>setPicking(false)}>{t('common.cancel')}</button>
    <ModelList choices={choices} mainId={mainId} selected={route} allowOff={false}
      onPick={pick=>{setRoute(pick);setPicking(false);}}/>
  </>;
  return <div className="space-y-3 p-4 text-xs text-text-secondary" onKeyDown={e=>{if (e.key==='Enter') e.stopPropagation();}}>
    <label className="block">{t('chat.advisorName')}
      <input data-testid="advisor-name" value={name} maxLength={48} className={field} onChange={e=>setName(e.target.value)}/>
    </label>
    <label className="block">{t('chat.advisorBrief')}
      <textarea data-testid="advisor-brief" value={brief} maxLength={1200} rows={4} className={field} onChange={e=>setBrief(e.target.value)}/>
    </label>
    <button type="button" data-testid="advisor-route" className="flex w-full items-center justify-between gap-2 rounded-lg bg-surface-2 p-3 text-left"
      onClick={()=>setPicking(true)} disabled={!choices.length}>
      <span className="min-w-0 truncate">{route ? (connection?.name || t('chat.roleUnavailable'))+' · '+route.model : t('settings.selectModel')}</span>
      <ChevronRight size={14}/>
    </button>
    <p className="leading-5 text-text-tertiary">{t('chat.roleHint')}</p>
    <div className="flex items-center justify-end gap-3">
      {existing && <button type="button" data-testid="advisor-remove" className="mr-auto" disabled={disabled}
        onClick={()=>onSave()}>{t('common.remove')}</button>}
      <button type="button" className="rounded-lg bg-accent px-3 py-2 font-medium text-white disabled:opacity-40" disabled={disabled || !valid}
        data-testid="advisor-save" onClick={()=>route && onSave({name:name.trim(),brief:brief.trim(),route})}>{t('common.save')}</button>
    </div>
  </div>;
}

const presets = [
  ['direct', UserRound],
  ['fastReview', Zap],
  ['milestone', Milestone],
  ['crossModelCodeReview', CodeXml],
  ['deepResearch', BookOpen],
  ['custom', SlidersHorizontal],
] as const;
const profiles = ['balanced', 'deep', 'codeUltra', 'researchUltra', 'custom'] as const;

function TeamLibrary({ choices, connections, draft, selected, pending, runtime, profile, customOptions, disabled, onSelect, workerRoutes }:
  Pick<ArchitectureSettings, 'runtime' | 'profile' | 'customOptions' | 'disabled' | 'onSelect' | 'connections' | 'workerRoutes'> & {
    choices: AgentConfig[];
    draft: MoaRoleModels;
    selected: MoaPresetId | 'direct';
    pending: boolean;
  }) {
  const {t} = useTranslation();
  const [library, setLibrary] = useState(advisorTeams);
  const [name, setName] = useState('');
  const [open, setOpen] = useState(false);
  const {missing} = useWorkerCatalog(connections, open && (!!workerRoutes || library.some(team=>!!team.workerRoutes)));
  const routes = advisorRoutes(draft);
  const count = routes.length;
  const hasTeam = count > 0 || !!workerRoutes;
  const canSave = !disabled && !pending && hasTeam && (selected !== 'custom' || count > 0)
    && !!name.trim() && !library.some(team => team.name === name.trim())
    && routes.every(pick => advisorConnection(choices, pick))
    && !Object.values(workerRoutes ?? {}).some(missing);
  if (!hasTeam && !library.length) return null;
  return <details className="px-2 text-xs text-text-secondary" data-testid="team-library"
    onToggle={event=>setOpen(event.currentTarget.open)}>
    <summary className="cursor-pointer py-1.5 font-medium">{t('chat.savedTeams')} · {library.length}</summary>
    {library.map(team=>{
      const members = [...advisorRoutes(team.roles ?? {}), ...Object.values(team.workerRoutes ?? {})];
      const unavailable = members.some(pick=>!advisorConnection(connections,pick))
        || Object.values(team.workerRoutes ?? {}).some(missing)
        || (runtime==='subscription' && team.preset !== 'direct')
        || (runtime==='acp' && team.preset !== 'direct' && (!team.roles || !['fastReview','custom'].includes(team.preset)));
      return <div className="flex items-center gap-2 border-t border-border py-2" key={team.name}>
        <button type="button" data-testid="team-load" disabled={unavailable || disabled || pending}
          className="min-w-0 flex-1 text-left disabled:opacity-50"
          onClick={()=>onSelect(team)}>
          <span className="block truncate font-medium text-accent">{team.name}</span>
          <span className="block truncate">{unavailable ? t('chat.roleUnavailable') :
            (team.preset === 'direct' ? t('chat.workerTab') : t(`chat.moaPreset.${team.preset}` as const))+' · '+t(`chat.qualityProfile.${team.profile}` as const)}</span>
          <span className="block break-words text-text-tertiary">{members.map(r=>
            (connections.find(c=>sameConnection(c,r))?.name || t('chat.roleUnavailable'))+' / '+r.model).join(' · ')}</span>
        </button>
        <button type="button" disabled={disabled} onClick={()=>setLibrary(removeAdvisorTeam(team.name))}
          aria-label={t('common.remove')+' '+team.name} className="px-1 py-2">{t('common.remove')}</button>
      </div>;
    })}
    {hasTeam && <form className="flex gap-2 py-1" onSubmit={event=>{
      event.preventDefault();event.stopPropagation();
      if (!canSave) return;
      setLibrary(saveAdvisorTeam({name,roles:count ? draft : undefined,workerRoutes,preset:selected==='direct' && count ? 'custom' : selected,
        profile,custom:customOptions}));
      setName('');
    }}>
      <input data-testid="team-name" className="h-8 min-w-0 flex-1 rounded-lg border border-border bg-surface-0 px-2"
        placeholder={t('chat.teamName')} aria-label={t('chat.teamName')} maxLength={60} value={name}
        onChange={event=>setName(event.target.value)} onKeyDown={e=>{if(e.key==='Enter') e.stopPropagation();}}/>
      <button type="submit" data-testid="team-save" disabled={!canSave}
        className="px-2 font-medium text-accent disabled:opacity-40">{t('common.save')}</button>
    </form>}
    {hasTeam && <p className="leading-5">{t('chat.teamHint')}</p>}
  </details>;
}

// Both the compact toolbar and the workspace dock edit the same next-turn
// policy. Only the role picker has a draft, so incomplete assignments never
// select an arbitrary connection when the next request starts.
export function ArchitectureEditor(props: ArchitectureSettings & {
  close?: () => void;
  expand?: () => void;
}) {
  const { t } = useTranslation();
  const [editing, setEditing] = useState<MoaRole>();
  const {pending, setPending} = props;
  const activePreset = props.active ? props.preset : 'direct';
  const selected = props.customPreset || (pending && !props.active) ? 'custom' : activePreset;
  const draft = pending ?? props.roles ?? {};
  const routes = advisorRoutes(draft);
  const count = routes.length;
  const [custom, setCustom] = useState<number>();
  const advisors = draft.advisors ?? [];
  const limited = count >= MAX_ADVISORS;
  const choices = useMemo(() => props.connections.filter(c => !findProviderPreset(c)?.runtime
    || isSubscriptionProvider(c.provider)), [props.connections]);
  const invalid = routes.some(v => !advisorConnection(choices, v));
  const appliedInvalid = pending && props.roles ? advisorRoutes(props.roles).some(v => !advisorConnection(choices, v)) : invalid;
  const selectedRole = roles.find(role => role.id === editing);
  const [showRoles, setShowRoles] = useState(!!pending || props.customPreset || props.runtime !== 'api');
  const [workerTab, setWorkerTab] = useState(!!props.pendingWorkers);
  const workers = workerTab || props.runtime === 'subscription';
  const workerCount = Object.keys(props.pendingWorkers ?? props.workerRoutes ?? {}).length;
  const roleHintShown = !count && (props.runtime === 'acp' || selected === 'custom');
  const [advanced, setAdvanced] = useState(props.qualityOpen);
  useEffect(() => { if (props.qualityOpen) setAdvanced(true); }, [props.qualityOpen]);
  useEffect(() => { if (props.customPreset || pending) setShowRoles(true); }, [props.customPreset, pending]);

  function select(preset: MoaPresetId | 'direct') {
    if (preset === 'custom') {
      setWorkerTab(false);
      props.setCustomPreset(true);
      // Opening the role list alone must not lock the other presets.
      if (props.roles && !pending && activePreset !== 'custom') setPending(props.roles);
      setShowRoles(true);
      return;
    }
    // Switching cadence should never send an unapplied advisor draft.
    props.onSelect({preset, roles: props.roles});
    if (preset === 'direct' && !props.pendingWorkers) props.close?.();
    else if (pending) setPending(pending);
  }
  const disclosure = 'flex w-full items-center gap-2 rounded-md px-2 py-2 text-left text-xs text-text-secondary hover:bg-surface-2';
  const back = () => { setEditing(undefined); setCustom(undefined); };
  return <div className="min-w-0 text-text-primary" onKeyDown={event => {
    if (event.key === 'Escape' && (editing || custom !== undefined) && !event.defaultPrevented) {
      event.preventDefault();
      event.stopPropagation();
      back();
    }
  }}>
    {(props.close || editing || custom !== undefined) && <div className="flex items-center gap-2 border-b border-border/70 px-3 py-2">
      {editing || custom !== undefined
        ? <button type="button" aria-label={t('workflows.orchestrator')} onClick={back}><ArrowLeft size={15}/></button>
        : <GitFork size={15} className="text-accent"/>}
      <strong className="min-w-0 flex-1 truncate text-[13px] font-semibold">{custom !== undefined ? t('chat.customAdvisor') : t(selectedRole?.title ?? 'workflows.orchestrator')}</strong>
      {props.expand && !editing && custom === undefined && <button type="button" data-testid="architecture-expand" onClick={props.expand}
        className="rounded p-1 text-text-tertiary hover:bg-surface-2" aria-label={t('common.expand')} title={t('common.expand')}><Maximize2 size={14}/></button>}
      {props.close && <button type="button" onClick={props.close} aria-label={t('common.close')} className="rounded p-1 text-text-tertiary hover:bg-surface-2"><X size={15}/></button>}
    </div>}
    {props.streaming && <div role="status" data-testid="architecture-next-turn" className="flex items-start gap-2 bg-accent/5 px-4 py-2 text-xs leading-5 text-accent">
      <Clock3 size={14} className="mt-0.5 shrink-0"/>{t('chat.architectureNextTurn')}
    </div>}
    {custom !== undefined ? <AdvisorEditor existing={advisors[custom]} choices={choices} mainId={props.mainId}
      disabled={props.disabled} others={advisors.filter((_,i)=>i!==custom)} onSave={advisor=>{
        const next = [...advisors];
        next.splice(custom,1,...(advisor ? [advisor] : []));
        setPending({...draft,advisors:next});
        setCustom(undefined);
      }}/> : editing ? <ModelList key={editing} choices={choices} selected={draft[editing]} mainId={props.mainId} onPick={pick=>{
      const next={...draft};
      if (pick) next[editing]=pick; else delete next[editing];
      setPending(next);setEditing(undefined);
    }}/> : <>
      <div className="space-y-1 px-2 pb-2 pt-1">
        <div className="flex items-center justify-between gap-3 px-2 py-1.5 text-xs text-text-secondary" title={t('chat.actorDetail')}>
          <span className="shrink-0">{t('chat.actorRole')}</span>
          <span className="truncate font-mono text-text-primary" title={props.mainModel}>{props.mainModel}</span>
        </div>
        {props.runtime !== 'api' && <p className="px-2 text-xs leading-4 text-text-tertiary">
          {t(props.runtime === 'acp' ? 'chat.acpAdvisorDetail' : 'chat.architectureUnavailable')}
        </p>}
        {props.runtime !== 'subscription' && <>
          <div className="grid grid-cols-2 gap-1.5 px-1" role="group" aria-label={t('workflows.orchestrator')}>
            {presets.map(([preset, Icon]) => {
              if (props.runtime === 'acp' && preset !== 'direct' && preset !== 'custom') return null;
              const label = preset === 'direct' ? t(props.nexus || workerCount ? 'chat.reviewOff' : 'chat.singleModel') : t(`chat.moaPreset.${preset}` as const);
              const checked = selected === preset || (props.runtime === 'acp' && preset === 'custom' && props.active);
              const builtin = preset !== 'direct' && preset !== 'custom';
              return <button type="button" key={preset}
                data-testid={builtin ? 'team-' + presetProfiles[preset] : 'architecture-' + preset}
                aria-label={label} aria-pressed={checked}
                title={builtin ? t(`chat.cadence.${preset}` as const) + ' · ' + t(`chat.qualityProfile.${presetProfiles[preset]}` as const) : label}
                disabled={props.disabled || (builtin && (invalid || appliedInvalid)) || (preset === 'custom' && !choices.length)}
                onClick={() => select(preset)}
                className="flex min-h-8 min-w-0 items-center gap-1.5 rounded-lg border border-border/70 px-2 py-1 text-left text-xs text-text-secondary hover:bg-surface-2 aria-pressed:border-accent/40 aria-pressed:bg-accent/10 aria-pressed:text-accent disabled:opacity-50">
                <Icon size={14} className="shrink-0" aria-hidden/>
                <span className="min-w-0 flex-1 truncate font-medium">{label}</span>
                {checked && <Check size={13} className="shrink-0" aria-hidden/>}
              </button>;
            })}
          </div>
          {!(showRoles && workers) && selected !== 'direct' && <p data-testid="architecture-cadence" className="px-2 pt-1 text-xs leading-4 text-text-secondary">
            {t(`chat.cadence.${selected}` as const)}
            {(selected === 'deepResearch' || selected === 'crossModelCodeReview') && <> {t('chat.advisorTiming')}</>}
          </p>}
          {!(showRoles && workers) && <p className="px-2 py-1 text-[11px] leading-4 text-text-tertiary">{!choices.length ? t('chat.acpAdvisorSetup') : invalid ? t('chat.roleUnavailable')
            : count ? t('chat.roleCost',{count}) : roleHintShown ? t('chat.roleHint') : t('chat.advisorDefault')}</p>}
        </>}
          <div className="border-t border-border/70 pt-1">
            <button type="button" data-testid="architecture-roles" className={disclosure} aria-expanded={showRoles}
              onClick={() => setShowRoles(!showRoles)}>
              <Users size={14}/><span className="flex-1 font-medium">{t('chat.roleAssignment')}</span>
              {!showRoles && <span className="truncate text-text-tertiary">{workerCount ? t('chat.workerTab')+' · '+workerCount : count ? count+' / '+MAX_ADVISORS : t('chat.contextPolicyAutomatic')}</span>}
              <ChevronRight size={14} className={showRoles ? 'rotate-90' : ''}/>
            </button>
            {showRoles && <>
              {props.runtime !== 'subscription' && <div className="my-1 grid grid-cols-2 gap-1 rounded-lg bg-surface-2 p-0.5 text-xs text-text-secondary">
                {([false, true] as const).map(value=><button type="button" key={String(value)}
                  className="min-h-7 truncate rounded-md px-2 aria-pressed:bg-surface-0 aria-pressed:text-text-primary aria-pressed:shadow-sm"
                  aria-pressed={workers===value} onClick={()=>setWorkerTab(value)} data-testid={value?'chat-worker-tab':'chat-advisor-tab'}>
                  {t(value ? 'chat.workerTab' : 'chat.advisorTab')}{value ? workerCount ? ' · '+workerCount : '' : count ? ' · '+count : ''}
                </button>)}
              </div>}
              {workers ? <WorkerAssignments connections={props.connections} applied={props.workerRoutes}
                draft={props.pendingWorkers} setDraft={props.setPendingWorkers} disabled={props.disabled}
                onApply={routes=>{props.onWorkers(routes);if(!pending)props.close?.();else setWorkerTab(false);}}/> : <>
              {!roleHintShown && <p className="px-2 py-1 text-[11px] leading-4 text-text-secondary">{t('chat.roleHint')}</p>}
              {roles.map(({id,title,detail,icon:Icon})=>{
                const pick=draft[id];
                const account=pick && advisorConnection(choices,pick);
                return <button key={id} type="button" data-testid={`architecture-role-${id}`} disabled={props.disabled || !choices.length || (limited && !pick)}
                  title={t(detail)} onClick={()=>setEditing(id)}
                  className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left hover:bg-surface-2 focus-visible:bg-surface-2">
                  <Icon size={16} className={`shrink-0 ${pick ? 'text-accent' : 'text-text-tertiary'}`}/>
                  <span className="min-w-0 flex-1"><span className="block text-xs font-medium">{t(title)}</span>
                    {!pick && <span className="mt-0.5 block truncate text-[11px] leading-4 text-text-tertiary">{t(detail)}</span>}</span>
                  <span className="min-w-0 max-w-[40%] text-right text-xs">
                    <span className={`block truncate ${pick ? 'font-medium text-accent' : 'text-text-tertiary'}`} title={pick?.model}>{pick?.model || t('settings.selectModel')}</span>
                    {pick && <span className="mt-0.5 block truncate text-[11px] text-text-tertiary">{account?.name || t('chat.roleUnavailable')}</span>}
                  </span>
                  <ChevronRight size={14} className="shrink-0 text-text-tertiary"/>
                </button>;
              })}
              {advisors.map(({name,brief,route},index)=><button type="button" key={index} data-testid={`advisor-${index}`}
                className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left hover:bg-surface-2"
                onClick={()=>setCustom(index)} disabled={props.disabled}>
                <GitFork size={16} className="shrink-0 text-accent"/>
                <span className="min-w-0 flex-1"><span className="block truncate text-xs font-medium">{name}</span>
                  <span className="block truncate text-xs text-text-tertiary">{brief}</span></span>
                <span className="max-w-[40%] truncate text-right text-xs text-accent">{route.model}
                  <span className="block truncate text-text-tertiary">{advisorConnection(choices,route)?.name || t('chat.roleUnavailable')}</span></span>
                <ChevronRight size={14}/></button>)}
              <button type="button" data-testid="add-advisor" onClick={()=>setCustom(advisors.length)}
                className="flex w-full items-center justify-between rounded-lg border border-dashed border-border px-3 py-2 text-xs text-accent hover:bg-surface-2 disabled:opacity-50"
                disabled={limited || !choices.length || props.disabled}>
                <span>＋ {t('chat.customAdvisor')}</span><span>{count} / {MAX_ADVISORS}</span>
              </button>
              </>}
            </>}
          </div>
          <TeamLibrary choices={choices} connections={props.connections} draft={props.roles ?? {}} selected={activePreset}
            workerRoutes={props.workerRoutes} pending={!!pending || !!props.pendingWorkers}
            runtime={props.runtime} profile={props.profile} customOptions={props.customOptions} disabled={props.disabled}
            onSelect={props.onSelect}/>
        {!workers && pending && <div className="sticky bottom-0 z-10 flex items-center justify-end gap-2 border-t border-border/70 bg-surface-1 px-2 py-2">
          <button type="button" className="px-2 py-1 text-xs text-text-secondary" onClick={() => {
            setPending(undefined);
            props.setCustomPreset(false);
          }}>{t('common.cancel')}</button>
          <button type="button" data-testid="architecture-apply" disabled={props.disabled || invalid || (!count && !props.roles)}
            className="rounded-lg bg-accent px-3 py-1.5 text-xs font-medium text-white disabled:opacity-45"
            onClick={() => {
              const preset = selected === 'direct' ? 'custom' : selected;
              props.onSelect(!count && preset === 'custom' ? {preset:'direct'} :
                {preset, roles: count ? draft : undefined, profile:props.profile});
              if (props.pendingWorkers) setWorkerTab(true);
              else props.close?.();
            }}>{!count && props.roles && selected === 'custom' ? t('chat.singleModel') : t('chat.applyRoles')}</button>
        </div>}
        <div className="border-t border-border/70 pt-1">
          <button type="button" data-testid="architecture-advanced" className={disclosure} aria-expanded={advanced}
            onClick={() => setAdvanced(!advanced)}>
            <SlidersHorizontal size={14}/><span className="flex-1 font-medium">{t('settings.advancedSettings')}</span>
            <span className="text-text-tertiary">{t(`chat.qualityProfile.${props.profile}` as const)}</span>
            <ChevronRight size={14} className={advanced ? 'rotate-90' : ''}/>
          </button>
          {advanced && <div className="px-2 pb-2">
            <label className="flex items-center justify-between gap-2 text-xs text-text-secondary" data-testid="chat-quality-control" title={t('chat.qualityProfileSummary')}>
              {t('chat.qualityProfile')}
              <NexaSelect data-testid="chat-quality-profile" aria-label={t('chat.qualityProfile')} value={props.profile}
                open={props.qualityOpen} onOpenChange={props.setQualityOpen}
                onCloseAutoFocus={props.onCloseAutoFocus} disabled={props.disabled}
                className="h-8 min-w-0 max-w-[58%] rounded-lg border border-border bg-surface-1 px-2 text-xs text-text-primary"
                onChange={e=>props.onProfile(e.target.value as OrchestrationProfile)}>
                {profiles.map(id => <option value={id} key={id}>{t(`chat.qualityProfile.${id}` as const)}</option>)}
              </NexaSelect>
            </label>
            {props.profile === 'custom' && props.customFields}
          </div>}
          <button type="button" data-testid="chat-nexus-mode" onClick={props.onNexus}
            disabled={props.disabled} aria-pressed={props.nexus} aria-label={t('chat.nexusMode')}
            className={disclosure + ' aria-pressed:text-accent'}>
            <Sparkles size={14}/><span className="flex-1 font-medium">{t('chat.nexusMode')}</span>
            <span className={`flex h-4 w-7 rounded-full p-0.5 ${props.nexus ? 'justify-end bg-accent' : 'bg-text-tertiary/50'}`}><span className="size-3 rounded-full bg-white shadow-sm"/></span>
          </button>
        </div>
        {props.onFleet && props.close && <button type="button" className={disclosure} onClick={() => {props.close?.();props.onFleet?.();}}>
          <GitFork size={14}/><span className="flex-1">{t('taskCenter.fleet')}</span><ChevronRight size={14}/>
        </button>}
      </div>
    </>}
  </div>;
}

export function ArchitectureMenu(props: Props) {
  const {t} = useTranslation();
  const close = () => props.onOpenChange(false);
  const activeCount = props.active && props.roles ? advisorRoutes(props.roles).length : Object.keys(props.workerRoutes ?? {}).length;
  const profileLabel = t(`chat.qualityProfile.${props.profile}` as const);
  const label = props.active ? t(`chat.moaPreset.${props.preset}` as const)
    : props.workerRoutes ? t('chat.workerTab') : props.profile !== 'balanced' ? profileLabel : t('chat.architecture');
  const enabled = props.active || !!props.workerRoutes || props.nexus || props.profile !== 'balanced';
  return <NexaPopover open={props.open} onOpenChange={props.onOpenChange}>
    <NexaPopoverTrigger asChild>
      <button type="button" disabled={props.disabled} data-testid="chat-architecture" aria-label={t('workflows.orchestrator')}
        title={props.streaming ? t('chat.architectureNextTurn') : [t('workflows.orchestrator'), ...(props.active ? [label] : []), profileLabel].join(' · ')}
        className={`inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border px-2 text-xs font-medium transition-colors disabled:opacity-50 ${enabled
          ? 'border-accent/35 bg-accent/10 text-accent' : 'border-border/60 bg-surface-1 text-text-secondary hover:bg-surface-2'}`}>
        <GitFork size={14} aria-hidden/><span className="max-w-36 truncate" data-testid={props.active ? 'architecture-active-preset' : undefined}>{label}</span>{!!activeCount && <span>{activeCount}</span>}
        {props.streaming && <Clock3 size={12} aria-hidden/>}<ChevronDown size={12} aria-hidden/>
      </button>
    </NexaPopoverTrigger>
    {props.open && <NexaPopoverContent side="top" align="start" data-testid="architecture-menu" aria-label={t('workflows.orchestrator')}
      className="max-h-[min(86vh,var(--radix-popover-content-available-height))] w-[min(22rem,calc(100vw-1.5rem))] overflow-y-auto rounded-2xl border border-border bg-surface-1 text-text-primary shadow-xl">
      <ArchitectureEditor {...props} close={close} expand={props.onAdvanced}/>
    </NexaPopoverContent>}
  </NexaPopover>;
}
