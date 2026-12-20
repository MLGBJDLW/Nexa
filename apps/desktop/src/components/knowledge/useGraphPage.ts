import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import * as api from '../../lib/api';
import { useDebounce } from '../../lib/useDebounce';
import { formatUserError } from '../../lib/userError';
import type { KnowledgeGraph } from '../../types/knowledge';
import { useTranslation } from '../../i18n';
import type { GraphMode } from './graphLayout';

const defaults = {
  sourceId: '', pathPrefix: '', layer: 'all' as 'all' | 'entities' | 'documents',
  type: '', subtype: '', relation: '', query: '', limit: 100, offset: 0,
  focusId: '', mode: 'overview' as GraphMode,
};
export type GraphOptions = typeof defaults;

/** A page contains matching nodes plus their neighbors. Never append unrelated
 * pages to a focus view or expose old evidence under a new source filter. */
export function useGraphPage(revision?: string) {
  const { t } = useTranslation();
  const [options, setOptions] = useState(defaults);
  const trail = useRef<GraphOptions[]>([]);
  const [snapshot, setSnapshot] = useState<{key:string; scope:string; graph:KnowledgeGraph} | null>(null);
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(true);
  const request = useRef(0);
  const { sourceId, pathPrefix, layer, type, subtype, relation, query, limit, offset, focusId } = options;
  const criteria = useMemo(() => ({
    sourceId: sourceId || null, pathPrefix: pathPrefix.trim() || null, limit,
    entityTypes: type ? [type] : [], relationTypes: relation ? [relation] : [],
    explore: { layer, query: query.trim(), offset, focusId: focusId || undefined, subtypes: subtype ? [subtype] : [] },
  }), [focusId, layer, limit, offset, pathPrefix, query, relation, sourceId, subtype, type]);
  const key = JSON.stringify(criteria);
  const scope = JSON.stringify([sourceId,pathPrefix,layer]);
  const delayedQuery = useDebounce(query.trim(), 190);
  const delayedPath = useDebounce(pathPrefix.trim(), 190);
  const waiting = (!!query.trim() && delayedQuery !== query.trim()) || (!!pathPrefix.trim() && delayedPath !== pathPrefix.trim());
  const reload = useCallback(async () => {
    const generation = ++request.current;
    setLoading(true); setError('');
    try {
      const graph = await api.getKnowledgeGraph(criteria);
      if (generation === request.current) setSnapshot({key,scope,graph});
    } catch (cause) {
      if (generation !== request.current) return;
      setSnapshot(null);
      setError(formatUserError(t('knowledge.relationshipGraph'), cause));
    } finally {
      if (generation === request.current) setLoading(false);
    }
  }, [criteria,key,scope,t]);
  useEffect(() => {
    if (!waiting) void reload();
    return () => { request.current++; };
  }, [reload, waiting, revision]);

  const refine = (patch: Partial<GraphOptions>) => {
    trail.current = [];
    setOptions(current => ({...current, mode: current.mode === 'focus' ? 'overview' : current.mode,
      offset: 0, focusId: '', ...patch}));
  };
  const focus = (id: string) => {
    if (!id || focusId === id) return;
    trail.current.push(options);
    setOptions({...defaults, layer, sourceId, pathPrefix, limit, mode:'focus', focusId:id});
  };
  const changeMode = (mode: GraphMode, id?: string) => {
    if (mode === 'focus') { if (id) focus(id); return; }
    const previous = trail.current[0] ?? options;
    trail.current = [];
    setOptions({...previous, mode, focusId:''});
  };
  const back = () => setOptions(trail.current.pop() ?? defaults);
  const page = (next: number, size = limit) => setOptions({...options, offset:Math.max(0,next), limit:size});
  return { options, key, graph: snapshot?.key === key ? snapshot.graph : null,
    catalog: snapshot?.scope === scope ? snapshot.graph : null, error, loading:waiting || loading, reload,
    refine, focus, page, changeMode, canGoBack:!!trail.current.length, back, reset: () => refine(defaults) };
}
