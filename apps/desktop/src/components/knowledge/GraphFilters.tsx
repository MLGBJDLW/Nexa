import { useMemo } from 'react';
import { Maximize2, Minimize2, PanelRight, RefreshCw, RotateCcw, Search, Filter } from 'lucide-react';
import type { Source } from '../../types';
import type { KnowledgeGraph } from '../../types/knowledge';
import { useTranslation } from '../../i18n';
import { NexaSelect } from '../ui/overlay';
import { NexaCombobox } from '../ui/overlay/Combobox';
import { Button } from '../ui/Button';
import { Input } from '../ui/Input';
import { entityTypeLabel, isIndexKind, nodeKind, relationLabel } from './graphCatalog';
import type { GraphOptions } from './useGraphPage';

export function GraphFilters({ options, refine, graph, sources, loading, refresh, reset, fullscreen,
  toggleFullscreen, inspector, toggleInspector }: {
  options: GraphOptions; refine: (patch: Partial<GraphOptions>) => void;
  graph: KnowledgeGraph | null; sources: Source[]; loading: boolean;
  refresh: () => void; reset: () => void; fullscreen: boolean; toggleFullscreen: () => void;
  inspector: boolean; toggleInspector: () => void;
}) {
  const { t, locale } = useTranslation();
  const { layer, type, subtype } = options;
  const kinds = useMemo(() => {
    const counts = new Map(Object.entries(graph?.typeCounts ?? {}));
    if (!counts.size) for (const node of graph?.nodes ?? []) counts.set(node.entityType, (counts.get(node.entityType) ?? 0) + 1);
    if (type && !counts.has(type)) counts.set(type, 0);
    return [...counts].filter(([kind]) => layer === 'all' || (layer === 'documents') === isIndexKind(kind))
      .sort(([a],[b]) => Number(isIndexKind(b)) - Number(isIndexKind(a)) || a.localeCompare(b));
  }, [graph, layer, type]);
  const subtypes = useMemo(() => kinds.flatMap(([kind]) => {
    if (type && type !== kind) return [];
    const entries = Object.entries(graph?.subtypeCounts?.[kind] ?? {});
    return entries.filter(([name]) => name).sort((a,b) => b[1] - a[1]).map(([name, count]) => ({
      value:JSON.stringify([kind,name]), label:name,
      description:entityTypeLabel(kind,t) + ' · ' + count.toLocaleString(locale),
    }));
  }), [kinds, graph, type, t, locale]);
  const relations = new Set(graph?.relationTypes ?? graph?.edges.map(edge => edge.relationType));
  if (options.relation) relations.add(options.relation);
  return <div className="kg-filters">
    <div className="kg-query">
      <Input icon={<Search size={15}/>} aria-label={t('knowledge.searchGraph')} placeholder={t('knowledge.searchGraph')}
        type="search" value={options.query} onChange={event => refine({query:event.target.value})}/>
      <NexaSelect aria-label={t('knowledge.sourceScope')} value={options.sourceId}
        onChange={event => refine({sourceId:event.target.value})}>
        <option value="">{t('knowledge.allSources')}</option>
        {sources.map(source => <option key={source.id} value={source.id}>{source.rootPath}</option>)}
      </NexaSelect>
      <Input value={options.pathPrefix} aria-label={t('knowledge.folderPrefix')}
        onChange={event => refine({pathPrefix:event.target.value})} placeholder={t('knowledge.folderPrefixPlaceholder')}/>
      <label className="relative flex items-center">
        <Filter size={13} className="pointer-events-none absolute left-2.5 text-text-tertiary"/>
        <NexaSelect aria-label={t('knowledge.allRelations')} value={options.relation} className="pl-8"
          onChange={event => refine({relation:event.target.value})}>
          <option value="">{t('knowledge.allRelations')}</option>
          {[...relations].sort().map(relation => <option key={relation} value={relation}>{relationLabel(relation,t)}</option>)}
        </NexaSelect>
      </label>
      <div className="kg-tools">
        <Button variant="ghost" iconOnly aria-label={t('knowledge.reset')} title={t('knowledge.reset')} icon={<RotateCcw size={15}/>} onClick={reset}/>
        <Button variant="ghost" iconOnly aria-label={t('knowledge.refreshGraph')} title={t('knowledge.refreshGraph')} loading={loading} icon={<RefreshCw size={15}/>} onClick={refresh}/>
        <Button variant="ghost" iconOnly aria-label={t('knowledge.details')} title={t('knowledge.details')} aria-pressed={inspector} icon={<PanelRight size={16}/>} onClick={toggleInspector}/>
        <Button variant="ghost" iconOnly aria-label={t(fullscreen ? 'knowledge.exitFullscreen' : 'knowledge.fullscreen')}
          title={t(fullscreen ? 'knowledge.exitFullscreen' : 'knowledge.fullscreen')}
          icon={fullscreen ? <Minimize2 size={16}/> : <Maximize2 size={16}/>} onClick={toggleFullscreen}/>
      </div>
    </div>
    <div className="kg-facets">
      <div className="kg-switch" role="group" aria-label={t('knowledge.focusType')}>
        {(['all','entities','documents'] as const).map(value => <button key={value} type="button" aria-pressed={layer === value}
          onClick={() => refine({layer:value, type:'', subtype:'', relation:''})}>
          {t(value === 'all' ? 'knowledge.entityFilter.all' : value === 'entities' ? 'knowledge.topics' : 'knowledge.documentLayer')}
        </button>)}
      </div>
      <div className="kg-types">
        {kinds.map(([kind,count]) => {
          const { color, shape } = nodeKind(kind);
          return <button key={kind} type="button" aria-pressed={type === kind}
            onClick={() => refine({type:type === kind ? '' : kind, subtype:''})}>
            <i data-shape={shape} style={{background: color}}/>{entityTypeLabel(kind, t)}<span>{count.toLocaleString(locale)}</span>
          </button>;
        })}
      </div>
      <NexaCombobox ariaLabel={t('knowledge.subtypes')} value={subtype ? JSON.stringify([type,subtype]) : '*'}
        placeholder={subtype || t('knowledge.subtypes')} searchPlaceholder={t('knowledge.subtypes')} emptyLabel={t('search.noResults')}
        disabled={!subtype && !subtypes.length}
        onValueChange={id => {
          if (id === '*') return refine({subtype:''});
          const [nextType, nextSubtype] = JSON.parse(id);
          refine({type:nextType,subtype:nextSubtype});
        }} options={[{value:'*',label:t('knowledge.subtypes')}, ...subtypes]}/>
    </div>
  </div>;
}
