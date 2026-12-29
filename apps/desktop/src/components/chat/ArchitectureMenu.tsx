import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { ArrowLeft, Blocks, Check, ChevronDown, ChevronRight, GitFork, Search, ShieldCheck, SlidersHorizontal, Sparkles, Clock3, X } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { advisorTeams, removeAdvisorTeam, saveAdvisorTeam } from '../../lib/chatOrchestrationPolicy';
import type { CustomOrchestrationOptions } from '../../lib/agentChatRequest';
import { findProviderPreset } from '../../lib/providerPresets';
import type { AgentConfig } from '../../types/conversation';
import { advisorRoutes, MAX_ADVISORS, readMoaRoles, type CustomAdvisor, type OrchestrationProfile, type MoaPresetId, type MoaRole, type MoaRoleModel, type MoaRoleModels } from '../../lib/agentChatRequest';
import { desktopModelChoices } from '../../features/models/desktopModelChoices';
import type { ModelChoice } from '../../features/models/modelChoices';
import { NexaPopover, NexaPopoverContent, NexaPopoverTrigger, NexaSelect } from '../ui/overlay';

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
  onPreset: (preset: MoaPresetId | 'direct', roles?: MoaRoleModels) => void;
  customOptions: CustomOrchestrationOptions;
  onTeam: (preset: MoaPresetId, profile: OrchestrationProfile, roles?: MoaRoleModels, custom?:CustomOrchestrationOptions) => void;
  onProfile: (profile: OrchestrationProfile) => void;
  onNexus: () => void;
  onFleet?: () => void;
  onCloseAutoFocus: (event: Event) => void;
  picker: 'moa' | 'quality' | null;
  setPicker: (picker: 'moa' | 'quality' | null) => void;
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

function ModelList({choices, selected, mainId, onPick, allowOff = true}: {
  allowOff?: boolean;
  choices: AgentConfig[]; selected?: MoaRoleModel; mainId?:string;
  onPick: (selection?:MoaRoleModel)=>void;
}) {
  const {t} = useTranslation();
  const [id,setId] = useState(selected?.connectionId ?? mainId);
  const [query,setQuery] = useState('');
  const connection = choices.find(c=>c.id===id) ?? choices[0];
  const [loaded,setLoaded] = useState<{id:string;models:ModelChoice[]}>();
  useEffect(()=>{
    if (!connection) return;
    let current=true;
    void desktopModelChoices(connection.id).then(catalog=>{
      if (current) setLoaded({id:connection.id,models:catalog.models});
    }).catch(()=>{if(current) setLoaded({id:connection.id,models:[]});});
    return ()=>{current=false;};
  },[connection]);
  const models = useMemo(()=>{
    if (!connection) return [];
    const names=new Map<string,string>();
    if (connection.model) names.set(connection.model,connection.model);
    if (selected && sameConnection(connection,selected)) names.set(selected.model,selected.model);
    if (loaded?.id===connection.id) {
      for (const model of loaded.models) {
        if (model.available===false) names.delete(model.id);
        else names.set(model.id,model.name || model.id);
      }
    }
    const filter=query.trim().toLowerCase();
    return [...names].filter(([model,name])=>(name+' '+model).toLowerCase().includes(filter));
  },[connection,selected,loaded,query]);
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
    <div className="max-h-60 overflow-y-auto overscroll-contain" data-testid="architecture-models">
      {connection && models.map(([model,name])=>{
        const checked=selected?.model===model && sameConnection(connection,selected);
        return <button type="button" key={model} data-model={model} aria-pressed={checked}
          className="flex w-full items-center justify-between gap-2 rounded-md px-2.5 py-2 text-left text-sm hover:bg-surface-2 aria-pressed:bg-accent/10"
          onClick={()=>onPick({connectionId:connection.id,provider:connection.provider,
            providerEndpointId:connection.providerEndpointId ?? null,model})}>
          <span className="min-w-0 truncate">{name}{name!==model && <span className="block truncate text-xs text-text-tertiary">{model}</span>}</span>
          {checked && <Check size={15} className="shrink-0 text-accent"/>}
        </button>;
      })}
      {!models.length && <p className="p-3 text-xs text-text-tertiary">{loaded?.id===connection?.id ? t('settings.modelSearchNoResults') : t('common.loading')}</p>}
    </div>
    {allowOff && <button type="button" className="w-full rounded-md border border-border py-2 text-xs hover:bg-surface-2" onClick={()=>onPick()}>{t('chat.roleOff')}</button>}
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
  const connection = route && choices.find(c=>sameConnection(c,route));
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
      <span className="min-w-0 truncate">{connection ? connection.name+' · '+route?.model : t(route ? 'chat.roleUnavailable' : 'settings.selectModel')}</span>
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

// Recipes tune review cadence and the host execution policy together.
// Keep explicit assignments and never enable Nexus on the user's behalf.
const teams = [
  ['fastReview','balanced'],
  ['milestone','deep'],
  ['crossModelCodeReview','codeUltra'],
  ['deepResearch','researchUltra'],
] as const;

const presets = ['fastReview', 'milestone', 'deepResearch', 'crossModelCodeReview', 'custom'] as const;
const profiles = ['balanced', 'deep', 'codeUltra', 'researchUltra', 'custom'] as const;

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
  const [library,setLibrary] = useState(advisorTeams);
  const [name,setName] = useState('');
  const routes = advisorRoutes(draft);
  const count = routes.length;
  const [custom, setCustom] = useState<number>();
  const advisors = draft.advisors ?? [];
  const limited = count >= MAX_ADVISORS;
  const choices = useMemo(() => props.connections.filter(c => !findProviderPreset(c)?.runtime
    || c.provider === 'openai_codex' || c.provider === 'github_copilot'), [props.connections]);
  const invalid = routes.some(v => !choices.some(c => sameConnection(c, v)));
  const availablePresets = props.runtime === 'acp'
    ? presets.filter(id => id === 'custom' || (id === 'fastReview' && !!props.roles))
    : presets;
  const selectedRole = roles.find(role => role.id === editing);
  const select = (preset: MoaPresetId | 'direct') => {
    if (preset === 'custom' && !props.roles) {
      props.setCustomPreset(true);
      setPending(draft);
      return;
    }
    props.onPreset(preset, preset === 'direct' ? undefined : props.roles);
    if (pending && preset !== 'direct') setPending(pending);
  };
  const card = 'flex min-w-0 flex-col gap-1.5 text-xs text-text-secondary';
  const control = 'h-8 w-full min-w-0 rounded-lg border border-border bg-surface-1 px-2 text-xs text-text-primary';
  return <div className="min-w-0 text-text-primary" onKeyDown={event => {
    if (event.key === 'Escape' && (editing || custom !== undefined) && !event.defaultPrevented) {
      event.preventDefault();
      event.stopPropagation();
      setEditing(undefined); setCustom(undefined);
    }
  }}>
    <div className="flex items-center gap-2 border-b border-border/70 px-4 py-2.5">
      {editing || custom !== undefined
        ? <button type="button" aria-label={t('chat.architecture')} onClick={() => {setEditing(undefined);setCustom(undefined);}}><ArrowLeft size={16}/></button>
        : <GitFork size={16} className="text-accent"/>}
      <strong className="flex-1 text-sm font-semibold">{custom !== undefined ? t('chat.customAdvisor') : t(selectedRole?.title ?? (props.close ? 'workflows.orchestrator' : 'chat.roleAssignment'))}</strong>
      {props.close && <button type="button" onClick={props.close} aria-label={t('common.close')} className="rounded p-1 text-text-tertiary hover:bg-surface-2"><X size={15}/></button>}
    </div>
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
      <div className="mx-3 mt-3 rounded-xl bg-surface-2 px-3 py-2.5">
        <div className="flex items-center justify-between gap-3 text-xs"><span className="font-semibold">{t('chat.actorRole')}</span>
          <span className="max-w-[60%] truncate font-mono text-accent" title={props.mainModel}>{props.mainModel}</span>
        </div>
        <p className="mt-1 text-xs leading-5 text-text-secondary">{t(props.runtime === 'api' ? 'chat.actorDetail' : props.runtime === 'acp' ? 'chat.acpAdvisorDetail' : 'chat.architectureUnavailable')}</p>
      </div>
      <div className="space-y-2 px-4 pt-3">
        {props.runtime === 'api' && <div className="space-y-1.5">
          <div className="flex items-center justify-between text-xs font-medium text-text-secondary">
            {t('workflows.orchestrator')}
            <span className="text-text-tertiary">{count || (selected === 'direct' || selected === 'custom' ? 0 :
              selected === 'deepResearch' ? 4 : selected === 'crossModelCodeReview' ? 3 : 2)} / {MAX_ADVISORS}</span>
          </div>
          <div className="grid grid-cols-2 gap-1.5">
            {teams.map(([preset,profile])=><button type="button" key={preset} data-testid={'team-'+profile}
              disabled={props.disabled || invalid || !!pending} aria-pressed={selected===preset && props.profile===profile}
              onClick={()=>props.onTeam(preset,profile,props.roles)}
              className="rounded-lg border border-border px-2.5 py-2 text-left text-xs hover:bg-surface-2 aria-pressed:border-accent/40 aria-pressed:bg-accent/10 disabled:opacity-50">
              <span className="block truncate font-medium">{t(`chat.moaPreset.${preset}` as const)}</span>
              <span className="mt-1 block truncate text-text-secondary">{t(`chat.qualityProfile.${profile}` as const)}</span>
            </button>)}
          </div>
          {!count && <p className="text-xs leading-5 text-text-tertiary">{t('chat.advisorDefault')}</p>}
        </div>}
        <div className="grid grid-cols-2 items-end gap-2">
          {props.runtime !== 'subscription' && <label className={card} data-testid="chat-moa-control">
            {t('chat.moaMode')}
            <NexaSelect data-testid="chat-moa-preset" aria-label={t('chat.moaMode')} value={selected}
              open={props.picker === 'moa'} onOpenChange={open=>props.setPicker(open ? 'moa' : null)}
              onCloseAutoFocus={props.onCloseAutoFocus} disabled={props.disabled} className={control}
              onChange={e => select(e.target.value as MoaPresetId | 'direct')}>
              <option value="direct">{t('chat.moaOff')}</option>
              {availablePresets.map(id => <option value={id} key={id}>{t(`chat.moaPreset.${id}` as const)}</option>)}
            </NexaSelect>
          </label>}
          <label className={card} data-testid="chat-quality-control">
            {t('chat.qualityProfile')}
            <NexaSelect data-testid="chat-quality-profile" aria-label={t('chat.qualityProfile')} value={props.profile}
              open={props.picker === 'quality'} onOpenChange={open=>props.setPicker(open ? 'quality' : null)}
              onCloseAutoFocus={props.onCloseAutoFocus} disabled={props.disabled} className={control}
              onChange={e=>props.onProfile(e.target.value as OrchestrationProfile)}>
              {profiles.map(id => <option value={id} key={id}>{t(`chat.qualityProfile.${id}` as const)}</option>)}
            </NexaSelect>
          </label>
        </div>
        {selected !== 'direct' && <p className="text-xs leading-5 text-text-secondary" data-testid="architecture-cadence">
          {t(`chat.cadence.${selected}` as const)}
        </p>}
        {props.profile === 'custom' && props.customFields}
        <button type="button" data-testid="chat-nexus-mode" onClick={props.onNexus}
          disabled={props.disabled} aria-pressed={props.nexus} aria-label={t('chat.nexusMode')}
          className="flex w-full items-center gap-2 rounded-lg px-1 py-1.5 text-left text-xs font-medium text-text-secondary hover:bg-surface-2 aria-pressed:text-accent">
          <Sparkles size={14}/><span className="flex-1">{t('chat.nexusMode')}</span>
          <span className={`flex h-4 w-7 rounded-full p-0.5 ${props.nexus ? 'justify-end bg-accent' : 'bg-text-tertiary/50'}`}><span className="size-3 rounded-full bg-white shadow-sm"/></span>
        </button>
      </div>
      {props.runtime !== 'subscription' && <>
        <div className="mx-2 my-1 border-t border-border/70 py-1">
          {roles.map(({id,title,detail,icon:Icon})=>{
            const pick=draft[id];
            const account=pick && choices.find(c=>sameConnection(c,pick));
            return <button key={id} type="button" data-testid={`architecture-role-${id}`} disabled={props.disabled || !choices.length || (limited && !pick)}
              onClick={()=>setEditing(id)}
              className="flex w-full items-center gap-2.5 rounded-xl px-2.5 py-2.5 text-left hover:bg-surface-2 focus-visible:bg-surface-2">
              <Icon size={16} className={`shrink-0 ${pick ? 'text-accent' : 'text-text-tertiary'}`}/>
              <span className="min-w-0 flex-1"><span className="block text-[13px] font-medium">{t(title)}</span>
                <span className="mt-0.5 block text-xs leading-4 text-text-tertiary">{t(detail)}</span></span>
              <span className="min-w-0 max-w-[40%] text-right text-xs">
                <span className={`block truncate ${pick ? 'font-medium text-accent' : 'text-text-tertiary'}`} title={pick?.model}>{pick?.model || t('settings.selectModel')}</span>
                {pick && <span className="mt-0.5 block truncate text-[11px] text-text-tertiary">{account?.name || t('chat.roleUnavailable')}</span>}
              </span>
              <ChevronRight size={14} className="shrink-0 text-text-tertiary"/>
            </button>;
          })}
          {advisors.map(({name,brief,route},index)=><button type="button" key={index} data-testid={`advisor-${index}`}
            className="flex w-full items-center gap-2.5 rounded-xl px-2.5 py-2.5 text-left hover:bg-surface-2"
            onClick={()=>setCustom(index)} disabled={props.disabled}>
            <GitFork size={16} className="shrink-0 text-accent"/>
            <span className="min-w-0 flex-1"><span className="block truncate text-[13px] font-medium">{name}</span>
              <span className="block truncate text-xs text-text-tertiary">{brief}</span></span>
            <span className="max-w-[40%] truncate text-right text-xs text-accent">{route.model}
              <span className="block truncate text-text-tertiary">{choices.find(c=>sameConnection(c,route))?.name || t('chat.roleUnavailable')}</span></span>
            <ChevronRight size={14}/></button>)}
          <button type="button" data-testid="add-advisor" onClick={()=>setCustom(advisors.length)}
            className="flex w-full items-center justify-between rounded-lg border border-dashed border-border px-3 py-2 text-xs text-accent hover:bg-surface-2 disabled:opacity-50"
            disabled={limited || !choices.length || props.disabled}>
            <span>＋ {t('chat.customAdvisor')}</span><span>{count} / {MAX_ADVISORS}</span>
          </button>
        </div>
        <details className="mx-4 mb-2 text-xs text-text-secondary" data-testid="team-library">
          <summary className="cursor-pointer py-1.5 font-medium">{t('chat.savedTeams')} · {library.length}</summary>
          {library.map(team=>{
            const unavailable = advisorRoutes(team.roles).some(pick=>!choices.some(c=>sameConnection(c,pick)))
              || (props.runtime==='acp' && !['fastReview','custom'].includes(team.preset));
            return <div className="flex items-center gap-2 border-t border-border py-2" key={team.name}>
              <button type="button" data-testid="team-load" disabled={unavailable || props.disabled || !!pending}
                className="min-w-0 flex-1 text-left disabled:opacity-50"
                onClick={()=>props.onTeam(team.preset,team.profile,team.roles,team.custom)}>
                <span className="block truncate font-medium text-accent">{team.name}</span>
                <span className="block truncate">{unavailable ? t('chat.roleUnavailable') :
                  t(`chat.moaPreset.${team.preset}` as const)+' · '+t(`chat.qualityProfile.${team.profile}` as const)}</span>
                <span className="block break-words text-text-tertiary">{advisorRoutes(team.roles).map(r=>
                  (choices.find(c=>sameConnection(c,r))?.name || t('chat.roleUnavailable'))+' / '+r.model).join(' · ')}</span>
              </button>
              <button type="button" disabled={props.disabled} onClick={()=>setLibrary(removeAdvisorTeam(team.name))}
                aria-label={t('common.remove')+' '+team.name} className="px-1 py-2">{t('common.remove')}</button>
            </div>;
          })}
          <form className="flex gap-2 py-1" onSubmit={event=>{
            event.preventDefault();event.stopPropagation();
            if (props.disabled || !count || invalid || !name.trim() || library.some(team=>team.name===name.trim())) return;
            setLibrary(saveAdvisorTeam({name,roles:draft,preset:selected==='direct' ? 'custom' : selected,
              profile:props.profile,custom:props.customOptions}));
            setName('');
          }}>
            <input data-testid="team-name" className="h-8 min-w-0 flex-1 rounded-lg border border-border bg-surface-0 px-2"
              placeholder={t('chat.teamName')} aria-label={t('chat.teamName')} maxLength={60} value={name}
              onChange={event=>setName(event.target.value)} onKeyDown={e=>{if(e.key==='Enter') e.stopPropagation();}}/>
            <button type="submit" data-testid="team-save" disabled={props.disabled || invalid || !count || !name.trim() || library.some(team=>team.name===name.trim())}
              className="px-2 font-medium text-accent disabled:opacity-40">{t('common.save')}</button>
          </form>
          <p className="leading-5">{t('chat.teamHint')}</p>
        </details>
        <div className="space-y-2 border-t border-border/70 px-4 pt-2.5">
          <p className="text-xs leading-5 text-text-secondary">{!choices.length ? t('chat.acpAdvisorSetup') : invalid ? t('chat.roleUnavailable') : count ? t('chat.roleCost',{count}) : selected !== 'direct' && selected !== 'custom' ? t('chat.moaBannerSummary') : t('chat.roleHint')}</p>
          <div className="flex flex-wrap items-center justify-end gap-2">
            <button type="button" data-testid="architecture-direct" disabled={props.disabled} className="rounded-lg border border-border px-2.5 py-1.5 text-xs hover:bg-surface-2"
              onClick={()=>{select('direct');props.close?.();}}>{t('chat.singleModel')}</button>
            <button type="button" data-testid="architecture-apply" disabled={props.disabled || invalid || !count || !pending}
              className="rounded-lg bg-accent px-3 py-1.5 text-xs font-medium text-white hover:brightness-105 disabled:opacity-45"
              onClick={()=>{props.onPreset(selected === 'direct' ? 'custom' : selected,draft);setPending(undefined);props.close?.();}}>{t('chat.applyRoles')}</button>
          </div>
        </div>
      </>}
      <div className="flex flex-wrap justify-between gap-2 px-4 py-3 text-xs text-text-tertiary">
        {props.expand && <button type="button" className="flex items-center gap-1 hover:text-text-primary" onClick={props.expand}><SlidersHorizontal size={13}/>{t('workflows.orchestrator')}</button>}
        {props.onFleet && props.close && <button type="button" className="flex items-center gap-1 hover:text-text-primary" onClick={()=>{props.close?.();props.onFleet?.();}}>{t('taskCenter.fleet')}<ChevronRight size={13}/></button>}
      </div>
    </>}
  </div>;
}

export function ArchitectureMenu(props: Props) {
  const {t} = useTranslation();
  const close = () => props.onOpenChange(false);
  const activeCount = props.active && props.roles ? advisorRoutes(props.roles).length : 0;
  const enabled = props.active || props.nexus || props.profile !== 'balanced';
  return <NexaPopover open={props.open} onOpenChange={props.onOpenChange}>
    <NexaPopoverTrigger asChild>
      <button type="button" disabled={props.disabled} data-testid="chat-architecture" aria-label={t('chat.architecture')}
        title={props.streaming ? t('chat.architectureNextTurn') : t('workflows.orchestrator')}
        className={`inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border px-2 text-xs font-medium transition-colors disabled:opacity-50 ${enabled
          ? 'border-accent/35 bg-accent/10 text-accent' : 'border-border/60 bg-surface-1 text-text-secondary hover:bg-surface-2'}`}>
        <GitFork size={14} aria-hidden/>{t('chat.architecture')}{!!activeCount && <span>{activeCount}</span>}
        {props.streaming && <Clock3 size={12} aria-hidden/>}<ChevronDown size={12} aria-hidden/>
      </button>
    </NexaPopoverTrigger>
    <NexaPopoverContent side="top" align="start" data-testid="architecture-menu" aria-label={t('chat.architecture')}
      className="max-h-[min(86vh,var(--radix-popover-content-available-height))] w-[min(27rem,calc(100vw-1.5rem))] overflow-y-auto rounded-2xl border border-border bg-surface-1 text-text-primary shadow-xl">
      <ArchitectureEditor {...props} close={close} expand={props.onAdvanced}/>
    </NexaPopoverContent>
  </NexaPopover>;
}
