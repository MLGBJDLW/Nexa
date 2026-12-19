import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { NexaSelect } from '../ui/overlay';
import { Pencil, Plus, RefreshCw, Save, Search, Trash2 } from 'lucide-react';
import { toast } from 'sonner';
import * as api from '../../lib/api';
import { Badge } from '../ui/Badge';
import { Button } from '../ui/Button';
import { Input } from '../ui/Input';
import { Modal } from '../ui/Modal';
import { useTranslation, type TranslationKey } from '../../i18n';
import { RuleTrial } from '../../features/knowledge/RuleTrial';

interface ProjectMemoryPanelProps {
  projectId: string | null;
  open: boolean;
  onClose: () => void;
}

const KIND_OPTIONS: Array<{ value: string; labelKey: TranslationKey }> = [
  { value: 'note', labelKey: 'project.memoryKindNote' },
  { value: 'fact', labelKey: 'project.memoryKindFact' },
  { value: 'decision', labelKey: 'project.memoryKindDecision' },
  { value: 'style', labelKey: 'project.memoryKindStyle' },
  { value: 'constraint', labelKey: 'project.memoryKindConstraint' },
  { value: 'todo', labelKey: 'project.memoryKindTodo' },
  { value: 'preference', labelKey: 'project.memoryKindPreference' },
];

const emptyDraft = { kind: 'note', title: '', content: '', pinned: false, expiresAt: null as string | null, conflictStatus: 'clear' };

function localDateTime(value?: string | null) {
  if (!value) return '';
  const date = new Date(value.includes('T') ? value : value.replace(' ', 'T') + 'Z');
  if (!Number.isFinite(date.getTime())) return '';
  return new Date(date.getTime() - date.getTimezoneOffset() * 60000).toISOString().slice(0, 16);
}

export function ProjectMemoryPanel(props: ProjectMemoryPanelProps) {
  // Keep pending reads, edits and unsaved text scoped to the active project.
  return <ProjectMemoryEditor key={props.projectId} {...props} />;
}

function ProjectMemoryEditor({ projectId, open, onClose }: ProjectMemoryPanelProps) {
  const { t } = useTranslation();
  const [memories, setMemories] = useState<api.ProjectMemory[]>([]);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState<string | null>(null);
  const [draft, setDraft] = useState(emptyDraft);
  const [editing, setEditing] = useState<api.ProjectMemory | null>(null);
  const [query, setQuery] = useState('');
  const request = useRef(0);
  const editor = useRef<HTMLTextAreaElement>(null);
  const { kind, title, content, pinned, expiresAt, conflictStatus } = editing ?? draft;
  const change = (patch: Partial<typeof emptyDraft>) => {
    if (editing) setEditing({ ...editing, ...patch });
    else setDraft({ ...draft, ...patch });
  };
  const busy = loading || !!saving;
  const contentLength = Array.from(content.trim()).length;
  const titleLength = Array.from(title.trim()).length;
  const visible = useMemo(() => {
    const needle = query.trim().toLocaleLowerCase();
    return memories.map(memory => {
      const option = KIND_OPTIONS.find(value => value.value === memory.kind);
      return { memory, label: option ? t(option.labelKey) : memory.kind };
    }).filter(({memory, label}) => !needle || [memory.title, memory.content, label, memory.kind]
      .some(text => text.toLocaleLowerCase().includes(needle)));
  }, [query, memories, t]);

  const load = useCallback(async () => {
    if (!projectId) return;
    const ticket = ++request.current;
    setLoading(true);
    try {
      const list = await api.listProjectMemories(projectId);
      if (request.current === ticket) setMemories(list);
    } catch (e) {
      if (request.current === ticket) toast.error(String(e));
    } finally {
      if (request.current === ticket) setLoading(false);
    }
  }, [projectId]);

  useEffect(() => {
    if (open) void load();
    else { setEditing(null); setQuery(''); }
    return () => { request.current++; };
  }, [open, load]);

  useEffect(() => {
    if (editing?.id) editor.current?.focus();
  }, [editing?.id]);

  const save = async (action: 'form' | 'pin' | 'delete', item?: api.ProjectMemory) => {
    if (!projectId || busy) return;
    setSaving(item?.id ?? 'new');
    try {
      if (action === 'delete' && item) {
        await api.deleteProjectMemory(item.id);
        request.current++;
        setLoading(false);
        setMemories(previous => previous.filter(memory => memory.id !== item.id));
        return;
      }
      const input = { kind, title: title.trim(), content: content.trim(), pinned, ...(expiresAt && { expiresAt }) };
      const previous = memories.find(memory => memory.id === item?.id);
      const patch = previous ? {
        ...(kind !== previous.kind && {kind}),
        ...(input.title !== previous.title && {title: input.title}),
        ...(input.content !== previous.content && {content: input.content}),
        ...(pinned !== previous.pinned && {pinned}),
        ...(expiresAt !== previous.expiresAt && {expiresAt}),
        ...(conflictStatus !== previous.conflictStatus && {conflictStatus}),
      } : input;
      const result = item
        ? await api.updateProjectMemory(item.id, action === 'pin' ? {pinned: !item.pinned} : patch)
        : await api.createProjectMemory(projectId, input);
      // Keep server-assigned identity, timestamps and provenance. No second
      // round trip or list-wide loading state after a single record changes.
      request.current++;
      setLoading(false);
      setMemories(previous => [result, ...previous.filter(memory => memory.id !== result.id)]
        .sort((a, b) => Number(b.pinned) - Number(a.pinned) || b.updatedAt.localeCompare(a.updatedAt)));
      if (action === 'form') {
        if (item) setEditing(null);
        else setDraft(emptyDraft);
        setQuery('');
      }
    } catch (e) {
      toast.error(String(e));
    } finally {
      setSaving(null);
    }
  };

  return (
    <Modal
      open={open && !!projectId}
      onClose={onClose}
      title={t('project.memoryTitle')}
      footer={
        <Button variant="ghost" size="sm" onClick={onClose}>
          {t('common.close')}
        </Button>
      }
    >
      <div className="space-y-4">
        <div className={`rounded-md border bg-surface-1 p-3 ${editing ? 'border-accent' : 'border-border'}`}>
          <div className="mb-3 grid grid-cols-1 gap-2 sm:grid-cols-[120px_1fr]">
            <NexaSelect
              value={kind}
              disabled={!!saving}
              onChange={(e) => change({kind: e.target.value})}
              className="h-9 rounded-md border border-border bg-surface-0 px-2 text-xs text-text-primary outline-none focus:border-accent"
            >
              {KIND_OPTIONS.map((option) => (
                <option key={option.value} value={option.value}>{t(option.labelKey)}</option>
              ))}
            </NexaSelect>
            <Input
              value={title}
              disabled={!!saving}
              error={titleLength > 120 ? `${titleLength}/120` : undefined}
              onChange={(e) => change({title: e.target.value})}
              placeholder={t('project.memoryTitlePlaceholder')}
            />
          </div>
          <textarea
            ref={editor}
            value={content}
            disabled={!!saving}
            onChange={(e) => change({content: e.target.value})}
            placeholder={t('project.memoryContentPlaceholder')}
            className="min-h-24 w-full resize-y rounded-md border border-border bg-surface-0 px-3 py-2 text-sm text-text-primary outline-none placeholder:text-text-tertiary focus:border-accent"
          />
          <div className="mt-2 flex flex-wrap items-center gap-2 text-xs text-text-secondary">
            <label className="flex flex-wrap items-center gap-2">{t('project.memoryExpiry')}
              <input type="datetime-local" disabled={busy} className="rounded border border-border bg-surface-0 px-2 py-1"
                value={localDateTime(expiresAt)} onChange={e => {
                  const date = new Date(e.currentTarget.value);
                  change({expiresAt: Number.isFinite(date.getTime()) ? date.toISOString() : null});
                }}/>
            </label>
            {expiresAt && <Button variant="ghost" size="sm" disabled={busy} onClick={() => change({expiresAt: null})}>{t('project.memoryNoExpiry')}</Button>}
            {editing && ['conflicting', 'suspected'].includes(conflictStatus ?? '') &&
              <Button size="sm" variant="ghost" disabled={busy} onClick={() => change({conflictStatus: 'resolved'})}>{t('chat.reviewStatus_resolved')}</Button>}
          </div>
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <label className="mr-auto flex items-center gap-2 text-xs text-text-secondary">
              <input
                type="checkbox"
                checked={pinned}
                disabled={!!saving}
                onChange={(e) => change({pinned: e.target.checked})}
                className="h-4 w-4 rounded border-border text-accent focus:ring-accent/30"
              />
              {t('project.memoryPinToPrompt')}
            </label>
            {contentLength > 0 && <span className={`text-xs tabular-nums ${contentLength > 2000 ? 'text-danger' : 'text-text-tertiary'}`}>{contentLength}/2000</span>}
            {editing && <Button variant="ghost" size="sm" disabled={busy} onClick={() => setEditing(null)}>{t('common.cancel')}</Button>}
            <Button
              variant="primary"
              size="sm"
              icon={editing ? <Save size={14} /> : <Plus size={14} />}
              onClick={() => void save('form', editing ?? undefined)}
              loading={saving === (editing?.id ?? 'new')}
              disabled={busy || !contentLength || contentLength > 2000 || titleLength > 120}
            >
              {editing ? t('common.save') : t('project.memoryAdd')}
            </Button>
          </div>
          {open && projectId && content.trim() && <RuleTrial projectId={projectId} rule={content.trim()}/>}
        </div>

        <div className="flex items-center justify-between gap-2">
          <div aria-live="polite" className="text-xs font-medium text-text-secondary">{t('project.memoryCurrent')} · {visible.length}</div>
          {(memories.length > 0 || query) && <div className="ml-auto w-1/2">
            <Input type="search" value={query} icon={<Search size={14}/>} className="h-8 text-xs"
              aria-label={t('nav.search')} placeholder={t('search.placeholder')} onChange={event => setQuery(event.target.value)}/>
          </div>}
          <Button
            variant="ghost"
            size="sm"
            iconOnly
            aria-label={t('project.memoryRefresh')}
            title={t('project.memoryRefresh')}
            icon={<RefreshCw size={13} />}
            loading={loading}
            disabled={!!saving || !!editing}
            onClick={load}
          />
        </div>

        <div className="max-h-72 space-y-2 overflow-auto">
          {visible.length === 0 && !loading ? (
            <div className="rounded-md border border-dashed border-border px-3 py-8 text-center text-xs text-text-tertiary">
              {memories.length ? t('search.noResults') : t('project.memoryEmpty')}
            </div>
          ) : (
            visible.map(({memory, label}) => (
              <div key={memory.id} className="rounded-md border border-border bg-surface-1 p-3">
                <div className="mb-2 flex flex-wrap items-center gap-1">
                  <Badge variant={memory.pinned ? 'success' : 'default'}>{label}</Badge>
                  {(memory.conflictStatus === 'conflicting' || memory.conflictStatus === 'suspected') &&
                    <Badge variant="warning">{t('project.workspaceReviewNeeded')}</Badge>}
                  {memory.expiresAt && <Badge variant={!localDateTime(memory.expiresAt) || Date.parse(memory.expiresAt) <= Date.now() ? 'warning' : 'default'}>
                    {t('project.memoryExpiry')} · {localDateTime(memory.expiresAt).replace('T', ' ') || t('project.workspaceReviewNeeded')}
                  </Badge>}
                  {memory.title && (
                    <span className="min-w-0 flex-1 truncate text-xs font-medium text-text-primary">
                      {memory.title}
                    </span>
                  )}
                  <Button
                    variant="ghost"
                    size="sm"
                    className="ml-auto"
                    disabled={busy || !!editing}
                    onClick={() => void save('pin', memory)}
                  >
                    {memory.pinned ? t('project.memoryUnpin') : t('project.memoryPin')}
                  </Button>
                  <Button variant="ghost" size="sm" iconOnly disabled={busy || !!editing}
                    aria-label={t('common.edit')} title={t('common.edit')}
                    icon={<Pencil size={13}/>} onClick={() => setEditing(memory)}/>
                  <Button
                    variant="danger"
                    size="sm"
                    iconOnly
                    aria-label={t('project.memoryDelete')}
                    title={t('project.memoryDelete')}
                    icon={<Trash2 size={13} />}
                    disabled={busy || !!editing}
                    onClick={() => void save('delete', memory)}
                  />
                </div>
                <p className="whitespace-pre-wrap break-words text-xs leading-5 text-text-secondary">{memory.content}</p>
              </div>
            ))
          )}
        </div>
      </div>
    </Modal>
  );
}
