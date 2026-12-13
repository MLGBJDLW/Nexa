import { open } from '@tauri-apps/plugin-dialog';
import { emitTo, listen } from '@tauri-apps/api/event';
import { Check, Download, Monitor, PawPrint, RefreshCw, Trash2, ListChecks, Eye, EyeOff } from 'lucide-react';
import { useEffect, useId, useState } from 'react';
import { toast } from 'sonner';
import { useTranslation } from '../../i18n';
import * as api from '../../lib/api';
import { connectEventSubscriptions } from '../../lib/eventSubscriptions';
import type { CompanionSettings } from '../../types/conversation';
import type { Project } from '../../types/project';
import { Button } from '../../components/ui/Button';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { TabButton, TabStrip } from '../../components/ui/TabStrip';
import { SettingsToggle } from '../../components/settings/SettingsToggle';
import { DEFAULT_COMPANION_SETTINGS } from './defaults';
import { builtinPets } from './builtins';
import { scanCompanionPacks, isBuiltinPet } from './catalog';
import { DesktopControls, TaskControls } from './CompanionControls';
import { CompanionPreview, PetThumbnail } from './CompanionPreview';

const tabs = [
  ['companion.packs', PawPrint],
  ['companion.behavior', Monitor],
  ['nav.tasks', ListChecks],
] as const;

function packSource(pack: api.NormalizedCompanionPack) {
  return isBuiltinPet(pack.id) ? 'companion.builtin' : pack.managed ? 'companion.managed' : 'companion.codex';
}

export function CompanionSettingsCard({
  settings: saved, loading, projects,
}: { settings?: CompanionSettings; loading: boolean; projects: Project[] }) {
  const { t } = useTranslation();
  const settings = { ...DEFAULT_COMPANION_SETTINGS, ...saved };
  const [tab, setTab] = useState<number>(0);
  const [catalog, setCatalog] = useState<api.CompanionPackCatalog>({ packs: builtinPets, errors: [] });
  const [scanning, setScanning] = useState(true);
  const [revision, setRevision] = useState(0);
  const [saving, setSaving] = useState(false);
  const [visible, setVisible] = useState(false);
  const [deleting, setDeleting] = useState<api.NormalizedCompanionPack>();
  const [home, setHome] = useState<string>();
  const id = useId();
  const busy = loading || saving;
  const refresh = () => setRevision(n => n + 1);

  useEffect(() => {
    if (!settings.enabled) return;
    let observed = false;
    return connectEventSubscriptions([
      active => listen<boolean>('companion://visibility', ({ payload }) => {
        if (!active()) return;
        observed = true;
        setVisible(payload);
      }),
    ], state => {
      if (state.status === 'ready') {
        void api.getCompanionWindowDiagnostics().then(info => {
          if (!observed) setVisible(!!info?.visible);
        }).catch(() => {});
      }
      if (state.status === 'connecting') observed = false;
    }).stop;
  }, [settings.enabled]);

  useEffect(() => {
    let current = true;
    setScanning(true);
    void scanCompanionPacks().then(next => {
      if (current) setCatalog(next);
    }).catch(() => {
      if (current) toast.error(t('companion.loadFailed'));
    }).finally(() => { if (current) setScanning(false); });
    return () => { current = false; };
  }, [revision, settings.codexImportPath, t]);

  const selected = catalog.packs.find(pack => pack.id === settings.selectedPetId) ?? catalog.packs[0];
  const perform = async (action: () => Promise<unknown>) => {
    setSaving(true);
    try { await action(); }
    catch { toast.error(t('companion.actionFailed')); }
    finally { setSaving(false); }
  };
  const update = (patch: Partial<CompanionSettings>) => {
    void perform(() => api.updateCompanionSettings(patch));
  };
  const controls = { settings, busy, update };
  const importPack = async () => {
    const path = await open({ multiple: false, filters: [{ name: t('companion.packs'), extensions: ['json'] }] });
    if (typeof path !== 'string') return;
    const pack = await api.importCompanionPack(path).catch(() => null);
    if (!pack) {
      toast.error(t('companion.importFailed'));
      return;
    }
    refresh();
    await api.updateCompanionSettings({ selectedPetId: pack.id });
    toast.success(t('companion.imported'));
  };
  const removePack = async () => {
    if (!deleting?.managed) return;
    await api.deleteManagedCompanionPack(deleting.id, deleting.contentHash);
    setDeleting(undefined);
    refresh();
    if (settings.selectedPetId === deleting.id) await api.updateCompanionSettings({ selectedPetId: null });
    toast.success(t('companion.deleted'));
  };
  const saveHome = () => {
    if (home === undefined) return;
    const path = home.trim() || null;
    if (path !== settings.codexImportPath) update({ codexImportPath: path });
    setHome(undefined);
  };
  return <div data-testid="companion-settings-card" className="@container min-w-0 text-sm text-text-primary">
    <div className="grid items-start gap-4 @2xl:grid-cols-[16rem_minmax(0,1fr)]">
      <div className="flex flex-wrap items-center justify-center gap-x-5 gap-y-3 rounded-xl border border-border bg-gradient-to-br from-accent/10 to-surface-2 p-4">
        <CompanionPreview key={selected.contentHash} pack={selected} settings={settings} />
        <div className="min-w-0 flex-1 basis-52 space-y-2 @2xl:border-t @2xl:border-border @2xl:pt-3">
          <div className="flex items-center justify-between gap-2">
            <h3 className="truncate text-base font-semibold" title={selected.displayName}>{selected.displayName}</h3>
            <span className="shrink-0 rounded-full bg-surface-1/80 px-2 py-0.5 text-[11px] text-text-secondary">
              {t(packSource(selected))}
            </span>
          </div>
          <p className="text-xs leading-relaxed text-text-secondary">{t('companion.playHint')}</p>
          <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
            <label className="flex cursor-pointer items-center gap-2 text-xs" htmlFor={id}>
              <SettingsToggle id={id} checked={settings.enabled} disabled={busy || scanning} label={t('companion.enabled')}
                onChange={enabled => update(enabled ? { enabled, selectedPetId: selected.id } : { enabled })} />
              {t('companion.enabled')}
            </label>
            {settings.enabled && <Button size="sm" variant="secondary" iconOnly
              title={t(visible ? 'tray.hideCompanion' : 'tray.showCompanion')}
              aria-label={t(visible ? 'tray.hideCompanion' : 'tray.showCompanion')}
              icon={visible ? <EyeOff size={15} /> : <Eye size={15} />} disabled={busy}
              onClick={() => void perform(visible ? api.hideCompanion : api.showCompanion)} />}
          </div>
        </div>
      </div>
      <div className="min-w-0 space-y-3">
        <TabStrip role="tablist" aria-label={t('companion.title')} indicator="inset-0 rounded-md bg-surface-1 shadow-sm"
          className="flex gap-1 overflow-x-auto rounded-lg bg-surface-2 p-1">
          {tabs.map(([title, Icon], index) => <TabButton key={title} role="tab" selected={tab === index}
            id={`${id}-tab-${index}`} aria-controls={`${id}-panel`} onClick={() => setTab(index)}
            className="flex min-h-8 min-w-0 flex-auto items-center justify-center gap-1.5 px-1 py-1 text-xs font-medium text-text-secondary [overflow-wrap:anywhere] hover:text-text-primary aria-selected:text-accent @lg:px-2">
            <Icon size={14} className="hidden shrink-0 @lg:block" />{t(title)}
          </TabButton>)}
        </TabStrip>
        <fieldset key={tab} id={`${id}-panel`} role="tabpanel" aria-labelledby={`${id}-tab-${tab}`}
          className="nexa-tab-panel min-w-0" disabled={busy}>
          {tab === 0 && <div className="space-y-3">
            <div role="group" aria-label={t('companion.selectedPet')}
              className="grid max-h-64 grid-cols-[repeat(auto-fit,minmax(min(100%,10rem),1fr))] gap-2 overflow-y-auto p-0.5">
              {catalog.packs.map(pack => <button key={pack.id} type="button" aria-pressed={selected.id === pack.id}
                className="flex items-center gap-2 rounded-lg border border-border p-2 text-left transition-colors hover:bg-surface-2 aria-pressed:border-accent/60 aria-pressed:bg-accent/5 motion-reduce:transition-none"
                title={pack.description ?? pack.displayName} onClick={() => update({ selectedPetId: pack.id })}>
                <PetThumbnail pack={pack} builtin={isBuiltinPet(pack.id)} />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-sm font-medium">{pack.displayName}</span>
                  <span className="block truncate text-[11px] text-text-secondary">{t(packSource(pack))}</span>
                </span>
                {selected.id === pack.id && <Check className="shrink-0 text-accent" size={15} />}
              </button>)}
            </div>
            {selected.compatibility === 'experimental' && <p className="text-xs text-warning">{t('companion.experimental')}</p>}
            <div className="flex flex-wrap gap-2">
              <Button size="sm" variant="secondary" icon={<Download size={13} />} disabled={scanning}
                onClick={() => void perform(importPack)}>{t('companion.import')}</Button>
              <Button size="sm" variant="ghost" icon={<RefreshCw size={13} />} loading={scanning}
                onClick={() => {
                  refresh();
                  void emitTo('companion', 'companion://catalog-changed').catch(() => toast.error(t('companion.loadFailed')));
                }}>{t('companion.refresh')}</Button>
              {selected.managed && <Button size="sm" variant="danger" icon={<Trash2 size={13} />}
                onClick={() => setDeleting(selected)}>{t('companion.delete')}</Button>}
            </div>
            <details className="text-xs text-text-secondary">
              <summary className="cursor-pointer py-1">{t('companion.codexPath')}</summary>
              <input className="my-1 w-full rounded-md border border-border bg-surface-0 px-2 py-1.5 text-sm text-text-primary"
                aria-label={t('companion.codexPath')} value={home ?? settings.codexImportPath ?? ''}
                onChange={e => setHome(e.target.value)} onBlur={saveHome} placeholder="~/.codex"
                onKeyDown={event => {
                  if (event.key === 'Enter' && !event.nativeEvent.isComposing) event.currentTarget.blur();
                  if (event.key === 'Escape') setHome(undefined);
                }} />
              <p>{t('companion.codexPathHint')}</p>
            </details>
            {catalog.errors.length > 0 && <details className="rounded-md border border-warning/30 p-2 text-xs text-warning">
              <summary>{t('companion.validationErrors', { count: catalog.errors.length })}</summary>
              <ul className="mt-2 max-h-40 space-y-1 overflow-y-auto break-words">
                {catalog.errors.map(error => <li key={error.manifestPath} title={error.manifestPath}>{error.message}</li>)}
              </ul>
            </details>}
          </div>}
          {tab === 1 && <DesktopControls {...controls} perform={perform} />}
          {tab === 2 && <TaskControls {...controls} projects={projects} />}
        </fieldset>
      </div>
    </div>
    <ConfirmDialog open={!!deleting} title={t('companion.delete')} loading={saving}
      message={t('companion.deleteConfirm', { name: deleting?.displayName ?? '' })} confirmText={t('common.delete')}
      onClose={() => { if (!saving) setDeleting(undefined); }} onConfirm={() => void perform(removePack)} />
  </div>;
}
