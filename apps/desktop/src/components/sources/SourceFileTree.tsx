import { memo, useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import {
  AlertTriangle, ChevronRight, ChevronsDownUp, FileText, Folder, FolderOpen,
  LocateFixed, RefreshCw, Search,
} from 'lucide-react';
import { toast } from 'sonner';
import * as api from '../../lib/api';
import { formatUserError } from '../../lib/userError';
import { canPreviewInApp, useFilePreview } from '../../features/preview';
import { Button } from '../ui/Button';
import { WindowedRows } from '../WindowedRows';
import { useTranslation } from '../../i18n';

type Directory = {
  nodes: api.SourceTreeNode[];
  offset: number;
  more: boolean;
  loading: boolean;
  error?: string;
};

type TreeRow = { parent: string; depth: number; key: string } & (
  | { kind: 'node'; node: api.SourceTreeNode }
  | { kind: 'more' | 'loading' | 'error' | 'empty'; directory: Directory }
);

const rowKey = (row: TreeRow) => row.key;
const isAction = (row: TreeRow) => ['node', 'more', 'error'].includes(row.kind);
const PAGE_SIZE = 300;

function treeRows(directories: Map<string, Directory>, expanded: Set<string>, query: string) {
  const rows: TreeRow[] = [];
  function append(parent: string, depth: number) {
    const directory = directories.get(parent);
    if (!directory) return;
    for (const node of directory.nodes) {
      const index = rows.length;
      const matches = !query || node.relativePath.toLowerCase().includes(query);
      const open = node.kind === 'directory' && expanded.has(node.relativePath);
      if (!matches && !open) continue;
      rows.push({ parent, depth, key: node.relativePath, kind: 'node', node });
      if (open) append(node.relativePath, depth + 1);
      if (!matches && rows.length === index + 1) rows.pop();
    }
    const kind = directory.loading ? 'loading' : directory.error ? 'error' : directory.more ? 'more'
      : directory.nodes.length === 0 && !query ? 'empty' : null;
    // Retain the paging action while filtering so later matches remain reachable.
    if (kind) rows.push({ parent, depth, key: parent + '/', kind, directory });
  }
  append('', 0);
  return rows;
}

function formatBytes(bytes?: number | null): string {
  if (bytes == null) return '';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 10 || unit === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[unit]}`;
}

export const SourceFileTree = memo(function SourceFileTree({ sourceId, revision }: { sourceId: string; revision: number }) {
  const { t } = useTranslation();
  const { openFilePreview } = useFilePreview();
  const [directories, setDirectories] = useState(new Map<string, Directory>());
  const [expanded, setExpanded] = useState(new Set<string>());
  const [loadedRevision, setLoadedRevision] = useState(revision);
  const pending = useRef(new Map<string, symbol>());
  const [filter, setFilter] = useState('');
  const query = useDeferredValue(filter.trim().toLowerCase());
  const rows = useMemo(() => treeRows(directories, expanded, query), [directories, expanded, query]);
  const list = useRef<HTMLDivElement>(null);
  const [focusIndex, setFocusIndex] = useState<number | undefined>();

  const load = useCallback(async (path: string, previous?: Directory) => {
    if (pending.current.has(path)) return;
    const request = Symbol();
    pending.current.set(path, request);
    const before = previous ?? { nodes: [], offset: 0, more: false, loading: false };
    const update = (next: Directory) => setDirectories(old => new Map(old).set(path, next));
    update({ ...before, loading: true, error: undefined });
    try {
      const result = await api.listSourceTree(sourceId, path, 1, PAGE_SIZE, before.offset);
      if (pending.current.get(path) !== request) return;
      // New entries can shift a page boundary between two directory reads.
      const merged = new Map(before.nodes.map(node => [node.relativePath, node]));
      for (const node of result.nodes) merged.set(node.relativePath, node);
      update({
        nodes: [...merged.values()], offset: before.offset + result.nodes.length,
        more: result.truncated && result.nodes.length > 0, loading: false,
      });
    } catch (error) {
      if (pending.current.get(path) === request) {
        update({ ...before, loading: false, error: formatUserError(t('sources.loadError'), error) });
      }
    } finally {
      if (pending.current.get(path) === request) pending.current.delete(path);
    }
  }, [sourceId, t]);

  const refresh = useCallback(() => {
    pending.current.clear();
    setDirectories(new Map());
    setExpanded(new Set());
    setLoadedRevision(revision);
    if (list.current) list.current.scrollTop = 0;
    void load('');
  }, [load, revision]);

  useEffect(() => {
    const requests = pending.current;
    let current = true;
    queueMicrotask(() => { if (current) void load(''); });
    return () => { current = false; requests.clear(); };
  }, [load]);
  useLayoutEffect(() => { if (list.current) list.current.scrollTop = 0; }, [query]);

  const root = directories.get('');
  const changed = loadedRevision !== revision;
  // Keep a reader's current location during watcher updates. A fresh first
  // page is cheap, but refetching every expanded folder can flood slow disks.
  useEffect(() => {
    if (changed && !expanded.size && !query && !root?.loading && (root?.offset ?? 0) <= PAGE_SIZE) refresh();
  }, [changed, expanded, query, root, refresh]);

  function toggle(path: string) {
    setExpanded(old => {
      const next = new Set(old);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
    if (!directories.has(path)) void load(path);
  }

  function activate(node: api.SourceTreeNode) {
    if (node.kind === 'directory') toggle(node.relativePath);
    else if (canPreviewInApp(node.path)) openFilePreview(node.path);
    else void api.openFileInDefaultApp(node.path).catch(error => toast.error(formatUserError(t('sources.previewOrOpen'), error)));
  }

  // Pin the requested row for one render so keyboard jumps also reach virtualized items.
  useLayoutEffect(() => {
    if (focusIndex == null) return;
    const target = list.current?.querySelector<HTMLButtonElement>(`[data-file-index="${focusIndex}"]`);
    target?.focus({ preventScroll: true });
    target?.scrollIntoView({ block: 'nearest' });
    setFocusIndex(undefined);
  }, [focusIndex]);

  function navigate(event: KeyboardEvent<HTMLDivElement>) {
    const index = Number((event.target as HTMLElement).closest<HTMLElement>('[data-file-index]')?.dataset.fileIndex);
    const row = rows[index];
    if (!row || event.altKey || event.metaKey || event.ctrlKey) return;
    const isFolder = row.kind === 'node' && row.node.kind === 'directory';
    let next: number;
    let step = 1;
    switch (event.key) {
      case 'ArrowRight':
        if (!isFolder) return;
        if (!expanded.has(row.node.relativePath)) { event.preventDefault(); toggle(row.node.relativePath); return; }
        next = index + 1;
        if (rows[next]?.parent !== row.node.relativePath) return;
        break;
      case 'ArrowLeft':
        if (isFolder && expanded.has(row.node.relativePath)) { event.preventDefault(); toggle(row.node.relativePath); return; }
        next = rows.findIndex(item => item.key === row.parent);
        break;
      case 'ArrowDown': next = index + 1; break;
      case 'ArrowUp': next = index - 1; step = -1; break;
      case 'Home': next = 0; break;
      case 'End': next = rows.length - 1; step = -1; break;
      default: return;
    }
    event.preventDefault();
    while (rows[next] && !isAction(rows[next])) next += step;
    if (rows[next]) setFocusIndex(next);
  }

  return (
    <section className="@container flex min-h-0 flex-col" aria-label={t('sources.fileBrowser')}>
      <div className="flex items-center gap-1 border-b border-border px-3 py-2">
        <label className="flex min-w-0 flex-1 items-center gap-2 text-text-tertiary focus-within:text-accent">
          <Search size={14} className="shrink-0" />
          <input type="search" value={filter} onChange={event => setFilter(event.target.value)}
            aria-label={t('sources.filterFiles')} placeholder={t('sources.filterFiles')}
            className="h-8 min-w-0 flex-1 bg-transparent text-xs text-text-primary outline-none placeholder:text-text-tertiary" />
        </label>
        {root && !root.error && <span className="hidden text-[11px] tabular-nums text-text-tertiary @md:inline">
          {t(root.more ? 'sources.topEntriesTruncated' : 'sources.topEntries', { count: root.nodes.length })}
        </span>}
        <Button variant="ghost" size="sm" iconOnly disabled={!expanded.size}
          title={t('common.collapse')} aria-label={t('common.collapse')} icon={<ChevronsDownUp size={15} />}
          onClick={() => setExpanded(new Set())} />
        <Button variant={changed ? 'secondary' : 'ghost'} size="sm" iconOnly={!changed} loading={root?.loading}
          title={t('sources.refreshFileTree')} aria-label={t('sources.refreshFileTree')} icon={<RefreshCw size={14} />}
          onClick={refresh}>{t('sources.refreshFileTree')}</Button>
      </div>
      <div ref={list} onKeyDown={navigate} className="h-[clamp(240px,45vh,640px)] overflow-auto overscroll-contain px-2 py-1.5">
        {query && !rows.some(row => row.kind === 'node') && !root?.loading && !root?.error && (
          <p className="p-4 text-center text-xs text-text-tertiary">{t('search.noResults')}</p>
        )}
        <WindowedRows rows={rows} rowKey={rowKey} estimate={36} pinnedIndex={focusIndex}>
          {(row, index) => {
            const style = { paddingLeft: `min(${6 + row.depth * 16}px, 32%)` };
            if (row.kind !== 'node') return (
              <div className="flex min-h-9 items-center gap-2 text-xs text-text-tertiary" style={style}>
                {row.kind === 'loading' ? <><RefreshCw size={13} className="animate-spin" />{t('sources.loadingFolder')}</>
                  : row.kind === 'empty' ? t(row.parent ? 'sources.emptyFolder' : 'sources.fileTreeNoMatches')
                  : <>
                    {row.kind === 'error' && <span role="alert" className="flex min-w-0 items-center gap-2 break-all text-warning">
                      <AlertTriangle size={14} className="shrink-0" />{row.directory.error}
                    </span>}
                    <button type="button" data-file-index={index} className="shrink-0 rounded px-2 py-2 text-accent hover:bg-accent/10"
                      onClick={() => void load(row.parent, row.directory)}>
                      {t(row.kind === 'error' ? 'common.retry' : 'sources.loadMore')}
                    </button>
                  </>}
              </div>
            );
            const node = row.node;
            const folder = node.kind === 'directory';
            const open = folder && expanded.has(node.relativePath);
            const Icon = folder ? (open ? FolderOpen : Folder) : FileText;
            return (
              <div className="group flex h-9 items-center gap-1 rounded-md text-xs text-text-secondary hover:bg-surface-2 focus-within:bg-surface-2" style={style}>
                <button type="button" data-file-index={index} className="flex h-full min-w-0 flex-1 items-center gap-1.5 rounded text-left"
                  aria-expanded={folder ? open : undefined} aria-label={node.name} title={node.path} onClick={() => activate(node)}>
                  {folder ? <ChevronRight size={12} className={`shrink-0 motion-safe:transition-transform ${open ? 'rotate-90' : ''}`} /> : <span className="w-3 shrink-0" />}
                  <Icon size={15} className={folder ? 'shrink-0 text-accent' : 'shrink-0 text-text-tertiary'} />
                  <span className="min-w-0 flex-1 truncate text-text-primary">{node.name}</span>
                  {!folder && <>
                    <span className="hidden tabular-nums text-text-tertiary @lg:block">{formatBytes(node.sizeBytes)}</span>
                    <span className="hidden w-24 truncate text-right tabular-nums text-text-tertiary @xl:block">
                      {node.indexed && t('sources.chunks', { count: node.chunkCount ?? 0 })}
                    </span>
                    <span className={`flex shrink-0 items-center justify-end gap-1.5 @sm:w-24 ${node.indexed ? 'text-success' : 'text-text-tertiary'}`}
                      title={t(node.indexed ? 'sources.indexed' : 'sources.notIndexed')}>
                      <span className={`size-1.5 rounded-full ${node.indexed ? 'bg-success' : 'border border-current'}`} />
                      <span className="hidden truncate @sm:inline">{t(node.indexed ? 'sources.indexed' : 'sources.notIndexed')}</span>
                    </span>
                  </>}
                </button>
                <Button size="sm" variant="ghost" iconOnly title={t('sources.showInFolder')}
                  aria-label={`${t('sources.showInFolder')} · ${node.name}`} icon={<LocateFixed size={14} />}
                  className="shrink-0 [@media(hover:hover)]:opacity-0 group-hover:opacity-100 group-focus-within:opacity-100"
                  onClick={() => void api.showInFileExplorer(node.path).catch(error => toast.error(formatUserError(t('sources.showInFolder'), error)))} />
              </div>
            );
          }}
        </WindowedRows>
      </div>
    </section>
  );
});
