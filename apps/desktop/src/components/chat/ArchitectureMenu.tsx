import { useEffect, useMemo, useRef, useState } from 'react';
import { ArrowLeft, Blocks, Check, ChevronDown, ChevronRight, GitFork, Search, ShieldCheck, SlidersHorizontal, X } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { findProviderPreset } from '../../lib/providerPresets';
import type { AgentConfig } from '../../types/conversation';
import type { MoaPresetId, MoaRole, MoaRoleModel, MoaRoleModels } from '../../lib/agentChatRequest';
import { desktopModelChoices } from '../../features/models/desktopModelChoices';
import type { ModelChoice } from '../../features/models/modelChoices';
import { NexaPopover, NexaPopoverContent, NexaPopoverTrigger, NexaSelect } from '../ui/overlay';

const roles = [
  {id:'architect', icon:Blocks, title:'chat.architectRole', detail:'chat.architectDetail'},
  {id:'analyst', icon:Search, title:'chat.analystRole', detail:'chat.analystDetail'},
  {id:'reviewer', icon:ShieldCheck, title:'chat.reviewerRole', detail:'chat.reviewerDetail'},
] as const;

type Props = {
  connections: AgentConfig[];
  mainId?: string;
  mainModel?: string;
  open: boolean;
  supported: boolean;
  disabled: boolean;
  active: boolean;
  preset: MoaPresetId;
  roles?: MoaRoleModels;
  onOpenChange: (open:boolean)=>void;
  onApply: (selection?:MoaRoleModels)=>void;
  onAdvanced: ()=>void;
};

function sameConnection(current: AgentConfig, pick: MoaRoleModel) {
  return current.id === pick.connectionId && current.provider === pick.provider
    && (current.providerEndpointId ?? null) === pick.providerEndpointId;
}

function ModelList({choices, selected, mainId, onPick}: {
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
    <button type="button" className="w-full rounded-md border border-border py-2 text-xs hover:bg-surface-2" onClick={()=>onPick()}>{t('chat.roleOff')}</button>
  </div>;
}

export function ArchitectureMenu(props: Props) {
  const {t}=useTranslation();
  const [editing,setEditing]=useState<MoaRole>();
  const [draft,setDraft]=useState<MoaRoleModels>({});
  const [dirty,setDirty]=useState(false);
  const lastOpen=useRef(false);
  useEffect(()=>{
    if (props.open && !lastOpen.current) {
      setDraft(props.roles ?? {});
      setEditing(undefined);
      setDirty(false);
    }
    lastOpen.current=props.open;
  },[props.open,props.roles]);
  const choices=useMemo(()=>props.connections.filter(c=>!findProviderPreset(c)?.runtime
    || c.provider==='openai_codex'||c.provider==='github_copilot'),[props.connections]);
  const count=Object.keys(draft).length;
  const invalid=Object.values(draft).some(v=>!choices.some(c=>sameConnection(c,v)));
  const selectedRole=roles.find(r=>r.id===editing);
  const close=()=>props.onOpenChange(false);
  const apply=(value?:MoaRoleModels)=>{props.onApply(value);close();};
  const activeCount=props.active && props.preset==='custom' && props.roles ? Object.keys(props.roles).length : 0;
  return <NexaPopover open={props.open} onOpenChange={props.onOpenChange}>
    <NexaPopoverTrigger asChild>
      <button type="button" disabled={props.disabled} data-testid="chat-architecture" aria-label={t('chat.architecture')}
        className={`inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border px-2 text-xs font-medium transition-colors disabled:opacity-50 ${props.active
          ? 'border-accent/35 bg-accent/10 text-accent' : 'border-border/60 bg-surface-1 text-text-secondary hover:bg-surface-2'}`}>
        <GitFork size={14} aria-hidden/>{t('chat.architecture')}{!!activeCount && <span>{activeCount}</span>}<ChevronDown size={12} aria-hidden/>
      </button>
    </NexaPopoverTrigger>
    <NexaPopoverContent side="top" align="start" data-testid="architecture-menu" aria-label={t('chat.architecture')}
      onEscapeKeyDown={e=>{if(editing){e.preventDefault();setEditing(undefined);}}}
      className="max-h-[min(86vh,var(--radix-popover-content-available-height))] w-[min(26rem,calc(100vw-1.5rem))] overflow-y-auto rounded-2xl border border-border bg-surface-1 text-text-primary shadow-xl">
      <div className="flex items-center gap-2 border-b border-border/70 px-4 py-3">
        {editing ? <button type="button" aria-label={t('chat.architecture')} onClick={()=>setEditing(undefined)}><ArrowLeft size={16}/></button> : <GitFork size={16} className="text-accent"/>}
        <strong className="flex-1 text-sm font-semibold">{t(selectedRole?.title ?? 'chat.roleAssignment')}</strong>
        <button type="button" onClick={close} aria-label={t('common.close')} className="rounded p-1 text-text-tertiary hover:bg-surface-2"><X size={15}/></button>
      </div>
      {!props.supported ? <p className="p-4 text-sm leading-6 text-text-secondary">{t('chat.architectureUnavailable')}</p> :
        editing ? <ModelList key={editing} choices={choices} selected={draft[editing]} mainId={props.mainId} onPick={pick=>{
          const next={...draft};
          if (pick) next[editing]=pick; else delete next[editing];
          setDirty(true);setDraft(next);setEditing(undefined);
        }}/> : <>
        <div className="mx-3 mt-3 rounded-xl bg-surface-2 px-3 py-2.5">
          <div className="flex items-center justify-between gap-3 text-xs"><span className="font-semibold">{t('chat.actorRole')}</span>
            <span className="max-w-[60%] truncate font-mono text-accent" title={props.mainModel}>{props.mainModel}</span>
          </div>
          <p className="mt-1 text-xs leading-5 text-text-secondary">{t('chat.actorDetail')}</p>
        </div>
        {props.active && props.preset!=='custom' && <p className="px-4 pt-3 text-xs text-accent">{t('chat.moaMode')} · {t(`chat.moaPreset.${props.preset}` as const)}</p>}
        <div className="mx-2 my-2">
          {roles.map(({id,title,detail,icon:Icon})=>{
            const pick=draft[id];
            const account=pick && choices.find(c=>sameConnection(c,pick));
            return <button key={id} type="button" data-testid={`architecture-role-${id}`} onClick={()=>setEditing(id)}
              className="flex w-full items-center gap-2.5 rounded-xl px-2.5 py-3 text-left hover:bg-surface-2 focus-visible:bg-surface-2">
              <Icon size={16} className={`shrink-0 ${pick ? 'text-accent' : 'text-text-tertiary'}`}/>
              <span className="min-w-0 flex-1"><span className="block text-[13px] font-medium">{t(title)}</span>
                <span className="mt-0.5 block text-xs leading-4 text-text-tertiary">{t(detail)}</span></span>
              <span className="min-w-0 max-w-[42%] text-right text-xs">
                <span className={`block truncate ${pick ? 'font-medium text-accent' : 'text-text-tertiary'}`} title={pick?.model}>{pick?.model || t('settings.selectModel')}</span>
                {pick && <span className="mt-0.5 block truncate text-[11px] text-text-tertiary">{account?.name || t('chat.roleUnavailable')}</span>}
              </span>
              <ChevronRight size={14} className="shrink-0 text-text-tertiary"/>
            </button>;
          })}
        </div>
        <div className="space-y-3 border-t border-border/70 px-4 py-3">
          <p className="text-xs leading-5 text-text-secondary">{invalid ? t('chat.roleUnavailable') : count ? t('chat.roleCost',{count}) : t('chat.roleHint')}</p>
          <div className="flex items-center justify-between gap-2">
            <button type="button" className="flex items-center gap-1 text-xs text-text-tertiary hover:text-text-primary" onClick={()=>{close();props.onAdvanced();}}><SlidersHorizontal size={13}/>{t('workflows.orchestrator')}</button>
            <div className="flex gap-2">
              <button type="button" data-testid="architecture-direct" className="rounded-lg border border-border px-2.5 py-1.5 text-xs hover:bg-surface-2" onClick={()=>apply()}>{t('chat.singleModel')}</button>
              <button type="button" data-testid="architecture-apply" disabled={invalid || !count || (!dirty && !!activeCount)}
                className="rounded-lg bg-accent px-3 py-1.5 text-xs font-medium text-white hover:brightness-105 disabled:opacity-45" onClick={()=>apply(draft)}>{t('chat.applyRoles')}</button>
            </div>
          </div>
        </div>
      </>}
    </NexaPopoverContent>
  </NexaPopover>;
}
