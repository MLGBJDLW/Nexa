import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Link } from 'react-router';
import { ArrowLeft, Check, ChevronRight, Search, ShieldCheck, Users, X } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { desktopModelChoices, subscriptionModelUnavailable } from '../../features/models/desktopModelChoices';
import { credentialFingerprint } from '../../lib/credentialFingerprint';
import { workerJobs, type WorkerJob, type WorkerRoute, type WorkerRoutes } from '../../lib/agentChatRequest';
import type { AgentConfig } from '../../types/conversation';
import { WindowedRows } from '../WindowedRows';

type Profile = {
  connectionId: string;
  provider: string;
  providerEndpointId?: string | null;
  runtime: 'api' | 'subscription' | 'acp';
  binding?: string;
  reason?: 'retired' | 'profile' | 'unchecked' | 'sandbox' | 'copilot';
  models?: string[];
};
type Entry = { connection: AgentConfig; profile?: Profile };

// Team library and worker roles read the same local bindings. No credentials,
// isolation grants or live agent sessions are stored here.
let workerCatalog: { key: string; until: number; rows?: Profile[]; pending?: Promise<Profile[]> } | undefined;
function readWorkerCatalog(key: string) {
  if (workerCatalog?.key === key) {
    if (workerCatalog.pending) return workerCatalog.pending;
    if (workerCatalog.rows && workerCatalog.until > Date.now()) return Promise.resolve(workerCatalog.rows);
  }
  const entry: NonNullable<typeof workerCatalog> = { key, until: 0 };
  workerCatalog = entry;
  const pending = invoke<Profile[]>('worker_route_catalog_cmd').then(rows => {
    if (!Array.isArray(rows)) throw new Error('Invalid worker catalog');
    entry.rows = rows;
    entry.until = Date.now() + 30_000;
    return rows;
  }).finally(() => { entry.pending = undefined; });
  entry.pending = pending;
  return pending;
}

const names = {
  general: 'chat.workerGeneral',
  research: 'chat.workerResearch',
  review: 'chat.workerReview',
} as const;
const icons = {general: Users, research: Search, review: ShieldCheck};
const row = 'flex min-h-9 w-full min-w-0 items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs hover:bg-surface-2 disabled:text-text-tertiary';
const action = 'rounded-md px-2 py-1 text-xs text-text-secondary hover:bg-surface-2 disabled:opacity-50';

function matches(profile: Profile, pick: WorkerRoute) {
  return !profile.reason && profile.binding === pick.binding && profile.connectionId === pick.connectionId
    && profile.provider === pick.provider && (profile.providerEndpointId ?? null) === pick.providerEndpointId
    && !subscriptionModelUnavailable(pick)
    && (profile.runtime !== 'acp' || !!profile.models?.includes(pick.model));
}

function WorkerModelList({entry, selected, onChoose}: {
  entry: Entry;
  selected?: WorkerRoute;
  onChoose: (route: WorkerRoute) => void;
}) {
  const {t} = useTranslation();
  const {connection, profile} = entry;
  const [filter, setFilter] = useState('');
  const [refresh, setRefresh] = useState(0);
  const lastRefresh = useRef(0);
  const [catalog, setCatalog] = useState<{id:string;name:string}[]>();
  const [failed, setFailed] = useState(false);
  const [unavailable, setUnavailable] = useState<'chat.workerProgram'|'chat.workerSandbox'|'chat.roleUnavailable'>();
  useEffect(() => {
    if (!profile || profile.reason) return;
    let current = true;
    setCatalog(undefined);
    setUnavailable(undefined);
    setFailed(false);
    if (profile.runtime === 'acp') {
      // Selecting a Windows worker checks its isolation environment in
      // an empty directory. It never launches the agent or sends a prompt.
      const checked = navigator.platform.startsWith('Win')
        ? invoke<string>('worker_isolation_check_cmd',{connectionId:connection.id,binding:profile.binding})
        : Promise.resolve('ok');
      void checked.then(status=>{
        if (!current) return;
        if (status !== 'ok') {
          setUnavailable(status === 'program' ? 'chat.workerProgram' : status === 'sandbox' ? 'chat.workerSandbox' : 'chat.roleUnavailable');
          setFailed(true);
        } else setCatalog((profile.models ?? []).map(id => ({id,name:id})));
      }).catch(()=>{if(current)setFailed(true);});
      return ()=>{current=false;};
    }
    const force = refresh !== lastRefresh.current;
    lastRefresh.current = refresh;
    const cached = !force && desktopModelChoices.peek(connection.id);
    if (cached) setCatalog(cached.models.filter(model => model.available !== false));
    void desktopModelChoices(connection.id, force).then(result => {
      if (!current) return;
      setCatalog(result.models.filter(model => model.available !== false));
      setFailed(!result.discoverySucceeded && result.models.length === 0);
    }).catch(() => { if (current) setFailed(true); });
    return () => { current = false; };
  }, [connection.id, profile, refresh]);
  const query = filter.trim().toLowerCase();
  const models = useMemo(() => query ? catalog?.filter(m => (m.id+' '+m.name).toLowerCase().includes(query)) : catalog, [catalog, query]);
  if (!profile?.binding || profile.reason) return <p className="p-2 text-xs">{t('chat.roleUnavailable')}</p>;
  const binding = profile.binding;
  return <>
    <label className="flex items-center gap-2 rounded-md border border-border bg-surface-0 px-2 text-text-tertiary">
      <Search size={13}/>
      <input autoFocus value={filter} onChange={e=>setFilter(e.target.value)}
        aria-label={t('settings.modelSearchPlaceholder')} placeholder={t('settings.modelSearchPlaceholder')}
        className="h-8 w-full min-w-0 bg-transparent text-xs text-text-primary outline-none"/>
    </label>
    <div className="max-h-48 overflow-y-auto overscroll-contain">
      {unavailable && <p role="status" className="px-2 py-1.5 leading-4 text-text-secondary">{t(unavailable)}</p>}
      {failed ? <button type="button" className={action} onClick={()=>setRefresh(value=>value+1)}>{t('common.retry')}</button>
        : !models?.length && <p className="px-2 py-3 text-xs text-text-tertiary">{t(models ? 'settings.modelSearchNoResults' : 'common.loading')}</p>}
      {models && <WindowedRows rows={models} rowKey={model => model.id} estimate={40}
        pinnedIndex={models.findIndex(model => model.id === selected?.model)}>{({id,name}) => {
        const checked = selected?.model === id && selected.binding === binding;
        return <button type="button" key={id} data-model={id} aria-pressed={checked}
          className={row+' aria-pressed:text-accent'} onClick={()=>onChoose({
            connectionId:connection.id,provider:connection.provider,providerEndpointId:connection.providerEndpointId ?? null,
            model:id,binding,
          })}>
          <span className="min-w-0 flex-1 truncate" title={id}>{name || id}{name && name !== id && <span className="block truncate text-[11px] text-text-tertiary">{id}</span>}</span>
          {checked && <Check size={14}/>}
        </button>;
      }}</WindowedRows>}
    </div>
  </>;
}

export function useWorkerCatalog(connections:AgentConfig[], enabled:boolean) {
  const generation = useSyncExternalStore(desktopModelChoices.subscribe, desktopModelChoices.generation);
  const key = useMemo(() => enabled ? JSON.stringify([generation, connections.map(c => [
    c.id, c.provider, c.providerEndpointId, c.baseUrl, credentialFingerprint(c.apiKey ?? ''), c.model, c.updatedAt,
  ])]) : '', [connections, enabled, generation]);
  const [loaded, setLoaded] = useState<{ key: string; rows: Profile[] | null }>();
  const profiles = loaded?.key === key ? loaded.rows : undefined;
  const [revision,refresh] = useState(0);
  useEffect(() => {
    if (!key) return;
    let current = true;
    void readWorkerCatalog(key).then(rows => {
      if (current) setLoaded({key, rows});
    }).catch(()=>{if (current) setLoaded({key, rows:null});});
    return ()=>{current = false;};
  }, [key, revision]);
  const entries = useMemo(() => connections.map(connection => ({
    connection, profile: profiles?.find(p => p.connectionId === connection.id && p.provider === connection.provider
      && (p.providerEndpointId ?? null) === (connection.providerEndpointId ?? null)),
  })), [connections, profiles]);
  const missing = (route:WorkerRoute) => !entries.some(({profile})=> profile && matches(profile,route));
  return {profiles, entries, missing, refresh};
}

export function WorkerAssignments({connections, applied, draft, setDraft, disabled, onApply}: {
  connections: AgentConfig[];
  applied?: WorkerRoutes;
  draft?: WorkerRoutes;
  setDraft: (routes?: WorkerRoutes) => void;
  disabled: boolean;
  onApply: (routes?: WorkerRoutes) => void;
}) {
  const {t} = useTranslation();
  const [job,setJob] = useState<WorkerJob>();
  const [connectionId,setConnectionId] = useState<string>();
  const [query,setQuery] = useState('');
  const routes = draft ?? applied ?? {};
  const {profiles, entries, missing, refresh} = useWorkerCatalog(connections,true);
  const active = entries.find(item=>item.connection.id===connectionId);
  const filters = query.toLowerCase().trim().split(/\s+/);
  const candidates = entries.filter(({connection:c,profile:p})=>{
    const haystack = [c.name,c.provider,c.model,p?.runtime,...(p?.models ?? [])].join(' ').toLowerCase();
    return filters.every(word=>haystack.includes(word));
  });
  const invalid = Object.values(routes).some(missing);
  const external = Object.values(routes).some(route => entries.some(({profile}) =>
    profile && matches(profile,route) && profile.runtime !== 'api'));
  function back() {
    if (connectionId) setConnectionId(undefined);
    else setJob(undefined);
    setQuery('');
  }
  function change(role:WorkerJob, pick?:WorkerRoute) {
    const next = {...routes};
    if (pick) next[role] = pick;
    else delete next[role];
    setDraft(next);
    setJob(undefined);
    setConnectionId(undefined);
    setQuery('');
  }
  return <div className="space-y-1 text-xs" data-testid="worker-routes" onKeyDown={e=>{
    if (e.key === 'Enter') e.stopPropagation();
    if (job && e.key === 'Escape') {e.preventDefault(); e.stopPropagation(); back();}
  }}>
    {profiles === null && <button type="button" className={action} onClick={()=>refresh(n=>n+1)}>{t('settings.connectionFailed')} · {t('common.retry')}</button>}
    {job ? <>
      <button type="button" className={row} onClick={back}><ArrowLeft size={14}/>
        <span className="truncate font-medium">{active?.connection.name ?? t(names[job])}</span>
      </button>
      {active ? <WorkerModelList key={JSON.stringify([active.connection.id, active.profile?.binding])} entry={active} selected={routes[job]} onChoose={pick=>change(job,pick)}/> : <>
        <label className="flex items-center gap-2 rounded-md border border-border bg-surface-0 px-2 text-text-tertiary">
          <Search size={13}/>
          <input autoFocus value={query} aria-label={t('chat.workerSearch')} placeholder={t('chat.workerSearch')}
            onChange={e=>setQuery(e.target.value)} className="h-8 w-full min-w-0 bg-transparent text-xs text-text-primary outline-none"/>
        </label>
        <div className="max-h-56 overflow-y-auto overscroll-contain">
          {profiles === undefined && <p className="p-2">{t('common.loading')}</p>}
          {profiles && !candidates.length && <p className="p-2">{t('settings.modelSearchNoResults')}</p>}
          {profiles && candidates.map(({connection:c,profile:p})=>{
            const reason = p?.reason === 'sandbox' ? t('chat.workerSandbox')
              : p?.reason === 'unchecked' ? t('chat.workerUnchecked')
              : p?.reason || !p?.binding ? t('chat.roleUnavailable') : '';
            return <button type="button" key={c.id} data-testid={'worker-connection-'+c.id} disabled={disabled || !!reason}
              className={row} onClick={()=>setConnectionId(c.id)}>
              <span className="min-w-0 flex-1">
                <span className="block truncate font-medium">{c.name}</span>
                <span className="block break-words text-[11px] text-text-tertiary">{reason || c.provider}</span>
              </span>
              <span className="text-[10px] font-medium text-text-tertiary">{p?.runtime === 'subscription' ? t('chat.workerSubscription') : p?.runtime.toUpperCase()}</span>
              {!reason && <ChevronRight size={13}/>}
            </button>;
          })}
        </div>
        <Link to="/settings?tab=providers" className="block px-2 py-1.5 text-xs text-accent hover:underline">
          {t('settings.aiProviders')} ↗
        </Link>
      </>}
    </> : <>
      <p className="px-2 py-1 text-[11px] leading-4 text-text-secondary">{t('chat.workerScope')}</p>
      {workerJobs.map(role=>{
        const pick = routes[role];
        const entry = pick && entries.find(item=>item.connection.id === pick.connectionId);
        const Icon = icons[role];
        const unavailable = pick && profiles && missing(pick);
        const inherit = role !== 'general' && routes.general ? routes.general.model : t('chat.workerInherit');
        return <div key={role} className="flex items-center">
          <button type="button" className={row+' flex-1'} disabled={disabled} data-testid={'worker-'+role} onClick={()=>setJob(role)}>
            <Icon size={14} className={pick ? 'text-accent' : 'text-text-tertiary'}/>
            <span className="min-w-0 flex-1 font-medium">{t(names[role])}</span>
            <span className={'min-w-0 max-w-[55%] truncate text-right '+(pick?'text-accent':'text-text-tertiary')} title={pick?.model ?? inherit}>
              {pick?.model ?? inherit}
              {pick && <span className="block truncate text-[11px] text-text-secondary">{unavailable ? t('chat.roleUnavailable') : entry?.connection.name}</span>}
            </span><ChevronRight size={13} className="shrink-0 text-text-tertiary"/>
          </button>
          {pick && <button type="button" aria-label={t('common.clear')+' '+t(names[role])} disabled={disabled} className="rounded p-1.5 text-text-tertiary hover:bg-surface-2"
            onClick={()=>change(role)}><X size={13}/></button>}
        </div>;
      })}
      {external && <p className="px-2 text-[11px] leading-4 text-text-secondary">{t('chat.workerLoginHint')}</p>}
      {draft && <div className="sticky bottom-0 z-10 flex items-center justify-end gap-2 border-t border-border bg-surface-1 py-1.5">
        <button type="button" className={action} onClick={()=>setDraft(undefined)}>{t('common.cancel')}</button>
        <button type="button" className="rounded-md bg-accent px-3 py-1.5 text-xs font-medium text-white disabled:opacity-50" disabled={disabled || invalid}
          data-testid="worker-apply" onClick={()=>onApply(Object.keys(draft).length ? draft : undefined)}>{t('chat.applyRoles')}</button>
      </div>}
    </>}
  </div>;
}
