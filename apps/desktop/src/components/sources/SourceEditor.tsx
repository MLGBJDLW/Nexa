import { useState } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import { FolderOpen, FolderSearch } from 'lucide-react';
import { toast } from 'sonner';
import { useTranslation } from '../../i18n';
import * as api from '../../lib/api';
import { formatUserError } from '../../lib/userError';
import type { Source } from '../../types';
import { Button } from '../ui/Button';
import { Input } from '../ui/Input';
import { Modal } from '../ui/Modal';
import { parseTags } from '../ui/TagInput';

const INCLUDE_PRESET_KEYS = [
  { labelKey: 'sources.presetMarkdown', value: '**/*.md' },
  { labelKey: 'sources.presetText', value: '**/*.txt' },
  { labelKey: 'sources.presetHtml', value: '**/*.html' },
  { labelKey: 'sources.presetWord', value: '**/*.docx' },
  { labelKey: 'sources.presetExcel', value: '**/*.{xlsx,xls}' },
  { labelKey: 'sources.presetPowerpoint', value: '**/*.pptx' },
  { labelKey: 'sources.presetPdf', value: '**/*.pdf' },
  { labelKey: 'sources.presetImage', value: '**/*.{jpg,jpeg,png,gif,webp}' },
  { labelKey: 'sources.presetVideo', value: '**/*.{mp4,mkv,webm,avi,mov,flv,mpeg,mpg,wmv,m4v}' },
  { labelKey: 'sources.presetAudio', value: '**/*.{mp3,wav,flac,ogg,aac,m4a,wma,opus}' },
  { labelKey: 'sources.presetJson', value: '**/*.json' },
  { labelKey: 'sources.presetYaml', value: '**/*.{yml,yaml}' },
  { labelKey: 'sources.presetLog', value: '**/*.log' },
] as const;

const EXCLUDE_PRESETS = [
  { label: 'node_modules', value: '**/node_modules/**' },
  { label: '.git', value: '**/.git/**' },
  { label: '.obsidian', value: '**/.obsidian/**' },
  { label: 'dist', value: '**/dist/**' },
  { label: 'build', value: '**/build/**' },
  { label: 'target', value: '**/target/**' },
];

function Patterns({ includes = false, raw, change }: {
  includes?: boolean;
  raw: string;
  change: (value: string) => void;
}) {
  const { t } = useTranslation();
  const values = parseTags(raw);
  const presets = includes
    ? INCLUDE_PRESET_KEYS.map(({ labelKey, value }) => ({ label: t(labelKey), value }))
    : EXCLUDE_PRESETS;
  const allActive = presets.every(item => values.includes(item.value));
  function toggleAll() {
    const next = new Set(values);
    if (includes) next.delete('**/*');
    for (const { value } of presets) {
      if (allActive) next.delete(value);
      else next.add(value);
    }
    change([...next].join(', '));
  }
  function toggle(pattern: string) {
    const next = new Set(values);
    if (includes) next.delete('**/*');
    if (next.has(pattern)) next.delete(pattern);
    else next.add(pattern);
    change([...next].join(', '));
  }
  const id = includes ? 'source-include' : 'source-exclude';
  return (
    <div className="space-y-1.5">
      <label htmlFor={id} className="text-xs font-medium text-text-secondary">
        {t(includes ? 'sources.addModal.includeGlobs' : 'sources.addModal.excludeGlobs')}
      </label>
      <Input id={id} value={raw} onChange={event => change(event.target.value)}
        placeholder={includes ? '**/*' : t('sources.addExcludePattern')} spellCheck={false} />
      <div className="flex flex-wrap gap-1.5">
        <button type="button" className="rounded-md px-2 py-1 text-[11px] text-accent hover:bg-accent/10" onClick={toggleAll}>
          {t(allActive ? 'common.clearAll' : 'common.selectAll')}
        </button>
        {presets.map(({ label, value }) => (
          <button key={value} type="button" aria-pressed={values.includes(value)} title={value}
            className="rounded-md border border-border px-2 py-1 text-[11px] text-text-secondary hover:bg-surface-3 aria-pressed:border-accent/40 aria-pressed:bg-accent/10 aria-pressed:text-accent"
            onClick={() => toggle(value)}>{label}</button>
        ))}
      </div>
    </div>
  );
}

export function SourceEditor({ source, onClose, onSaved }: {
  source: Source | null;
  onClose: () => void;
  onSaved: (source: Source, indexNow: boolean) => void;
}) {
  const { t } = useTranslation();
  const [root, setRoot] = useState(source?.rootPath ?? '');
  const [include, setInclude] = useState(source?.includeGlobs.join(', ') ?? '**/*');
  const [exclude, setExclude] = useState(source?.excludeGlobs.join(', ') ?? '');
  const [watch, setWatch] = useState(source?.watchEnabled ?? true);
  const [indexNow, setIndexNow] = useState(!source);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  async function browse() {
    try {
      const path = await open({ directory: true, multiple: false, title: t('sources.addModal.rootPath') });
      if (path) setRoot(path);
    } catch (reason) {
      setError(formatUserError(t('sources.browse'), reason));
    }
  }

  async function save() {
    if (saving || !root.trim()) return;
    setSaving(true);
    setError('');
    try {
      const includes = parseTags(include);
      const excludes = parseTags(exclude);
      const result = source
        ? await api.updateSource(source.id, includes, excludes, watch, root.trim())
        : await api.addSource(root.trim(), includes, excludes);
      if (!source && watch) {
        try {
          await api.startWatching(result.id);
        } catch (reason) {
          // The folder already exists. Keep it visible and let the user retry the watcher.
          toast.error(formatUserError(t('sources.watchFailed'), reason));
        }
      }
      toast.success(t(source ? 'sources.updated' : indexNow ? 'sources.autoIndexing' : 'sources.added'));
      onSaved(result, indexNow);
    } catch (reason) {
      setError(formatUserError(t(source ? 'sources.updateError' : 'sources.addError'), reason));
      setSaving(false);
    }
  }

  return (
    <Modal open onClose={() => { if (!saving) onClose(); }}
      title={t(source ? 'sources.editModal.title' : 'sources.addModal.title')}
      footer={<>
        <Button variant="ghost" size="sm" onClick={onClose} disabled={saving}>{t('common.cancel')}</Button>
        <Button size="sm" onClick={save} loading={saving} disabled={!root.trim()}>
          {t(source ? 'common.save' : 'common.add')}
        </Button>
      </>}>
      <fieldset className="min-w-0 space-y-4" disabled={saving}>
        <div className="space-y-1.5">
          <label htmlFor="source-root" className="text-xs font-medium text-text-secondary">{t('sources.addModal.rootPath')}</label>
          <div className="flex items-center gap-2">
            <div className="min-w-0 flex-1">
              <Input id="source-root" value={root} onChange={event => setRoot(event.target.value)}
                placeholder={t('sources.pathPlaceholder')} icon={<FolderOpen size={15} />} spellCheck={false} />
            </div>
            <Button variant="secondary" size="sm" className="shrink-0" icon={<FolderSearch size={14} />} onClick={browse}>{t('sources.browse')}</Button>
          </div>
        </div>
        <Patterns includes raw={include} change={setInclude} />
        <Patterns raw={exclude} change={setExclude} />
        <div className="space-y-2 border-t border-border pt-3 text-xs text-text-secondary">
          <label className="flex items-center gap-2">
            <input type="checkbox" id={source ? 'edit-watch' : 'add-watch'} checked={watch}
              onChange={event => setWatch(event.target.checked)} className="size-4 accent-accent" />
            {t('sources.editModal.watch')}
          </label>
          {!source && <label className="flex items-center gap-2">
            <input type="checkbox" id="add-index-now" checked={indexNow}
              onChange={event => setIndexNow(event.target.checked)} className="size-4 accent-accent" />
            {t('sources.addIndexNow')}
          </label>}
        </div>
        {error && <p className="break-all text-xs text-danger" role="alert">{error}</p>}
      </fieldset>
    </Modal>
  );
}
