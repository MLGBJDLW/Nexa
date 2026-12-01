import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router';
import { packageSettingsSurface } from '../../features/settings/packageSettingsSurfaces';
import { useDeveloperMode } from '../../lib/developerMode';
import { NexaSelect } from '../ui/overlay';
import { AlertTriangle, CheckCircle2, PackageCheck, RefreshCw, ShieldAlert } from 'lucide-react';
import { toast } from 'sonner';
import { useTranslation, type TranslationKey } from '../../i18n';
import * as api from '../../lib/api';
import type {
  PackageHealthState,
  PackageDescription,
  PackageHostRecord,
  PackageHostSnapshot,
  PackageLifecycleState,
  PackageSurfaceKind,
} from '../../types/conversation';
import type { Project } from '../../types/project';
import { Badge, type BadgeVariant } from '../ui/Badge';
import { Button } from '../ui/Button';
import { Section } from './SettingsSection';

const healthOptions: PackageHealthState[] = ['healthy', 'warning', 'unhealthy'];

const lifecycleStateLabelKeys: Record<PackageLifecycleState, TranslationKey> = {
  discovered: 'settings.packageHost.state.discovered',
  validated: 'settings.packageHost.state.validated',
  enabled: 'settings.packageHost.state.enabled',
  disabled: 'settings.packageHost.state.disabled',
  unhealthy: 'settings.packageHost.state.unhealthy',
  blocked: 'settings.packageHost.state.blocked',
};

const healthLabelKeys: Record<PackageHealthState, TranslationKey> = {
  healthy: 'settings.packageHost.health.healthy',
  warning: 'settings.packageHost.health.warning',
  unhealthy: 'settings.packageHost.health.unhealthy',
};

const surfaceLabelKeys: Record<PackageSurfaceKind, TranslationKey> = {
  capability: 'settings.packageHost.surface.capability',
  connector: 'settings.packageHost.surface.connector',
  skill: 'settings.packageHost.surface.skill',
  workflow: 'settings.packageHost.surface.workflow',
  nativePlugin: 'settings.packageHost.surface.nativePlugin',
};

const permissionLabelKeys: Record<string, TranslationKey> = {
  read: 'settings.packageHost.permission.read',
  write: 'settings.packageHost.permission.write',
  execute: 'settings.packageHost.permission.execute',
  network: 'settings.packageHost.permission.network',
  native_code: 'settings.packageHost.permission.nativeCode',
};

function isRuntimeVisible(record: PackageHostRecord): boolean {
  return record.state === 'enabled' && record.health !== 'unhealthy';
}

function stateBadgeVariant(state: PackageLifecycleState): BadgeVariant {
  if (state === 'enabled') return 'success';
  if (state === 'unhealthy' || state === 'blocked') return 'danger';
  if (state === 'disabled') return 'muted';
  return 'info';
}

function healthBadgeVariant(health: PackageHealthState): BadgeVariant {
  if (health === 'healthy') return 'success';
  if (health === 'warning') return 'warning';
  return 'danger';
}

function formatLabel(value: string): string {
  return value
    .split(/[-_]/)
    .filter(Boolean)
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join(' ');
}

function packageSurfaceSummary(record: PackageHostRecord, t: (key: TranslationKey, params?: Record<string, string | number>) => string): string {
  const counts = record.components.reduce<Record<string, number>>((acc, component) => {
    acc[component.kind] = (acc[component.kind] ?? 0) + 1;
    return acc;
  }, {});
  return Object.entries(counts)
    .sort(([left], [right]) => left.localeCompare(right))
    .map(([kind, count]) => `${t(surfaceLabelKeys[kind as PackageSurfaceKind] ?? 'settings.packageHost.surface.unknown')} ${count}`)
    .join(' · ');
}

function permissionSummary(record: PackageHostRecord, t: (key: TranslationKey, params?: Record<string, string | number>) => string): string {
  if (record.permissions.length === 0) return t('settings.packageHost.noPermissions');
  return record.permissions
    .map((permission) => {
      const key = permissionLabelKeys[permission.key];
      return key ? t(key) : formatLabel(permission.key);
    })
    .join(' · ');
}

interface PackageRowProps {
  details?: PackageDescription;
  record: PackageHostRecord;
  busy: boolean;
  mutationPending: boolean;
  developerMode: boolean;
  onToggleEnabled: (record: PackageHostRecord) => void;
  onHealthChange: (record: PackageHostRecord, health: PackageHealthState) => void;
}

function PackageRow({ record, details, busy, mutationPending, developerMode, onToggleEnabled, onHealthChange }: PackageRowProps) {
  const { t } = useTranslation();
  const runtimeVisible = isRuntimeVisible(record);
  const enabled = record.state === 'enabled';

  return (
    <div data-testid="package-host-record" className="rounded-lg border border-border bg-surface-2 px-4 py-3">
      <div className="flex flex-col gap-3 lg:flex-row lg:items-start lg:justify-between">
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <p className="min-w-0 truncate text-sm font-semibold text-text-primary">{details?.name ?? formatLabel(record.id)}</p>
            <Badge variant={stateBadgeVariant(record.state)}>{t(lifecycleStateLabelKeys[record.state])}</Badge>
            <Badge variant={healthBadgeVariant(record.health)}>{t(healthLabelKeys[record.health])}</Badge>
            {runtimeVisible ? (
              <Badge variant="accent" icon={<CheckCircle2 size={11} />}>{t('settings.packageHost.runtimeVisible')}</Badge>
            ) : (
              <Badge variant="muted">{t('settings.packageHost.hiddenStatus')}</Badge>
            )}
          </div>
          <p className="mt-1 break-all text-xs text-text-tertiary">{details?.origin ?? record.id}</p>
          {details?.description && <p className="mt-1 text-sm">{details.description}</p>}
          {details?.diagnostics.map((message) => <p key={message} className="text-sm text-danger">{message}</p>)}
          {runtimeVisible && !busy && record.settingsSurfaces?.length ? <div className="flex flex-wrap gap-x-4 gap-y-1">
            {Array.from(new Set(record.settingsSurfaces)).map(id => {
              const surface = packageSettingsSurface(id, developerMode);
              return surface && <Link key={id} to={surface.href} className="text-sm text-accent underline">
                {t(surface.label)}
              </Link>;
            })}
          </div> : null}
          <div className="mt-3 grid gap-2 text-xs text-text-secondary sm:grid-cols-3">
            <div className="min-w-0">
              <p className="text-[11px] uppercase text-text-tertiary">{t('settings.packageHost.version')}</p>
              <p className="mt-0.5 truncate">{record.version ?? t(details ? 'settings.packageHost.none' : 'settings.packageHost.builtin')}</p>
            </div>
            <div className="min-w-0">
              <p className="text-[11px] uppercase text-text-tertiary">{t('settings.packageHost.components')}</p>
              <p className="mt-0.5 truncate">{packageSurfaceSummary(record, t) || t('settings.packageHost.none')}</p>
              {details && record.components.filter(c => c.kind === 'workflow').map(c => (
                <p key={c.id} className="mt-1 break-words">{c.id.split('/').pop()}{!c.enabled && ` · ${t('settings.packageHost.hiddenStatus')}`}</p>
              ))}
            </div>
            <div className="min-w-0">
              <p className="text-[11px] uppercase text-text-tertiary">{t('settings.packageHost.permissions')}</p>
              <p className="mt-0.5 truncate">{permissionSummary(record, t)}</p>
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2 lg:justify-end">
          {!details && <label className="flex items-center gap-2 rounded-md border border-border bg-surface-1 px-2.5 py-1.5 text-xs text-text-secondary">
            <span>{t('settings.packageHost.healthLabel')}</span>
            <NexaSelect
              value={record.health}
              disabled={mutationPending}
              onChange={(event) => onHealthChange(record, event.target.value as PackageHealthState)}
              className="rounded border border-border bg-surface-0 px-2 py-1 text-xs text-text-primary outline-none focus:border-accent"
            >
              {healthOptions.map((health) => (
                <option key={health} value={health}>{t(healthLabelKeys[health])}</option>
              ))}
            </NexaSelect>
          </label>}
          <Button
            variant={enabled ? 'secondary' : 'primary'}
            size="sm"
            loading={busy}
            onClick={() => onToggleEnabled(record)}
            disabled={mutationPending || record.state === 'blocked'}
          >
            {enabled ? t('settings.packageHost.disable') : t('settings.packageHost.enable')}
          </Button>
        </div>
      </div>
    </div>
  );
}

interface PackageHostSettingsPanelProps {
  onPackageStateChange?: () => void;
}

export function PackageHostSettingsPanel({ onPackageStateChange }: PackageHostSettingsPanelProps) {
  const { t } = useTranslation();
  const [developerMode] = useDeveloperMode();
  const [snapshot, setSnapshot] = useState<PackageHostSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [busyPackageId, setBusyPackageId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [projectId, setProjectId] = useState('');
  const [projects, setProjects] = useState<Project[]>([]);
  const request = useRef(0);

  const loadSnapshot = useCallback(async () => {
    const generation = ++request.current;
    setLoading(true);
    setError(null);
    try {
      const next = await api.getPackageHostSnapshot(projectId);
      if (request.current === generation) setSnapshot(next);
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      if (request.current === generation) setError(message);
    } finally {
      if (request.current === generation) setLoading(false);
    }
  }, [projectId]);

  useEffect(() => {
    void loadSnapshot();
    return () => { request.current++; };
  }, [loadSnapshot]);
  useEffect(() => {
    let active = true;
    void api.listProjects().then(items => { if (active) setProjects(items); }).catch(() => {});
    return () => { active = false; };
  }, []);

  const stats = useMemo(() => {
    const records = snapshot?.records ?? [];
    return {
      total: records.length,
      runtime: records.filter(isRuntimeVisible).length,
      hidden: records.filter((record) => !isRuntimeVisible(record)).length,
      unhealthy: records.filter((record) => record.health === 'unhealthy').length,
    };
  }, [snapshot]);

  const updateSnapshot = async (
    record: PackageHostRecord,
    action: () => Promise<PackageHostSnapshot>,
  ) => {
    const generation = ++request.current;
    setLoading(false);
    setBusyPackageId(record.id);
    setError(null);
    try {
      const next = await action();
      if (request.current !== generation) return;
      setSnapshot(next);
      onPackageStateChange?.();
    } catch (err) {
      if (request.current !== generation) return;
      const message = err instanceof Error ? err.message : String(err);
      setError(message);
      toast.error(message);
    } finally {
      if (request.current === generation) setBusyPackageId(null);
    }
  };

  const handleToggleEnabled = (record: PackageHostRecord) => {
    void updateSnapshot(record, () => api.setPackageHostPackageEnabled(record.id, record.state !== 'enabled', projectId));
  };

  const handleHealthChange = (record: PackageHostRecord, health: PackageHealthState) => {
    if (record.health === health) return;
    void updateSnapshot(record, () => api.setPackageHostPackageHealth(record.id, health, projectId));
  };

  return (
    <Section
      icon={<PackageCheck size={20} />}
      title={t('settings.packageHost.title')}
      description={t('settings.packageHost.description')}
      delay={0.005}
      collapsible
      defaultOpen={false}
      summary={
        <span className="rounded-full border border-border/60 bg-surface-2 px-2 py-1 text-[11px] text-text-secondary">
          {stats.runtime}/{stats.total}
        </span>
      }
    >
      <div className="min-w-0 space-y-3">
        {projects.length > 0 && <label className="flex items-center gap-2 text-sm">
          {t('workflows.project')}
          <NexaSelect value={projectId} disabled={!!busyPackageId} onChange={event => { request.current++; setSnapshot(null); setProjectId(event.target.value); }}>
            <option value="">{t('workflows.projectNone')}</option>
            {projects.map(project => <option key={project.id} value={project.id}>{project.name}</option>)}
          </NexaSelect>
        </label>}
        {snapshot?.errors?.map((message, i) => <p role="alert" key={i} className="break-words text-sm text-danger">{message}</p>)}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="grid flex-1 grid-cols-2 gap-2 sm:grid-cols-4">
            <div className="rounded-lg bg-surface-2 px-3 py-2">
              <p className="text-[11px] uppercase text-text-tertiary">{t('settings.packageHost.packages')}</p>
              <p className="mt-1 text-lg font-semibold text-text-primary">{stats.total}</p>
            </div>
            <div className="rounded-lg bg-surface-2 px-3 py-2">
              <p className="text-[11px] uppercase text-text-tertiary">{t('settings.packageHost.runtime')}</p>
              <p className="mt-1 text-lg font-semibold text-success">{stats.runtime}</p>
            </div>
            <div className="rounded-lg bg-surface-2 px-3 py-2">
              <p className="text-[11px] uppercase text-text-tertiary">{t('settings.packageHost.hidden')}</p>
              <p className="mt-1 text-lg font-semibold text-text-secondary">{stats.hidden}</p>
            </div>
            <div className="rounded-lg bg-surface-2 px-3 py-2">
              <p className="text-[11px] uppercase text-text-tertiary">{t('settings.packageHost.unhealthy')}</p>
              <p className="mt-1 text-lg font-semibold text-danger">{stats.unhealthy}</p>
            </div>
          </div>
          <Button
            variant="secondary"
            size="sm"
            icon={<RefreshCw size={14} />}
            loading={loading}
            disabled={!!busyPackageId}
            onClick={() => { void loadSnapshot(); }}
          >
            {t('settings.packageHost.refresh')}
          </Button>
        </div>

        {error && (
          <div className="flex items-start gap-2 rounded-lg border border-danger/30 bg-danger/10 px-3 py-2 text-sm text-danger">
            <ShieldAlert size={16} className="mt-0.5 shrink-0" />
            <span className="min-w-0 break-words">{error}</span>
          </div>
        )}

        {loading && !snapshot ? (
          <div className="flex items-center gap-2 rounded-lg border border-border bg-surface-2 px-4 py-6 text-sm text-text-secondary">
            <RefreshCw size={16} className="animate-spin" />
            {t('settings.packageHost.loading')}
          </div>
        ) : snapshot && snapshot.records.length > 0 ? (
          <div className="space-y-2">
            {snapshot.records.map((record) => (
              <PackageRow
                key={record.id}
                record={record}
                details={snapshot.descriptions?.[record.id]}
                busy={busyPackageId === record.id}
                mutationPending={!!busyPackageId}
                developerMode={developerMode}
                onToggleEnabled={handleToggleEnabled}
                onHealthChange={handleHealthChange}
              />
            ))}
          </div>
        ) : (
          <div className="flex items-center gap-2 rounded-lg border border-border bg-surface-2 px-4 py-6 text-sm text-text-secondary">
            <AlertTriangle size={16} />
            {t('settings.packageHost.noPackages')}
          </div>
        )}
      </div>
    </Section>
  );
}
