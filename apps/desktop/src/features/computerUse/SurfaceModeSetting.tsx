import { useEffect, useId, useState } from 'react';
import { useTranslation } from '../../i18n';
import { listProjects } from '../../lib/api';
import type { Project } from '../../types/project';
import { NexaSelect } from '../../components/ui/overlay';
import { allowsRealtime, type ComputerPreferences } from './panel';

const modes = [
  { id: 'auto', label: 'settings.fastSurfaceAuto', hint: 'settings.fastSurfaceAutoHint' },
  { id: 'screen', label: 'settings.fastSurfaceScreen', hint: 'settings.fastSurfaceScreenHint' },
  { id: 'tools', label: 'settings.fastSurfaceTools', hint: 'settings.fastSurfaceToolsHint' },
] as const;

export function SurfaceModeSetting({ prefs, save }: {
  prefs: ComputerPreferences;
  save: (changes: Partial<ComputerPreferences>) => void;
}) {
  const { t } = useTranslation();
  const id = useId();
  const mode = modes.find(option => option.id === prefs.surfaceMode) ?? modes[0];
  const [projects, setProjects] = useState<Array<Pick<Project, 'id' | 'name'>>>();
  const [failed, setFailed] = useState(false);
  const projectEnabled = mode.id !== 'screen';
  useEffect(() => {
    if (!projectEnabled) return;
    let active = true;
    const load = () => {
      void listProjects().then(rows => {
        if (!active) return;
        const available = (Array.isArray(rows) ? rows : [])
          .filter(p => !p.archived && p.workspaceRoots?.some(root => root.trim()))
          .map(({ id, name }) => ({ id, name }));
        setProjects(available);
        setFailed(false);
      }).catch(() => {
        if (active) { setProjects([]); setFailed(true); }
      });
    };
    load();
    window.addEventListener('nexa:workspace-changed', load);
    return () => { active = false; window.removeEventListener('nexa:workspace-changed', load); };
  }, [projectEnabled]);

  const missing = !!prefs.surfaceProjectId && !projects?.some(p => p.id === prefs.surfaceProjectId);
  return <div data-testid="fast-surface-mode" className="space-y-3">
    <fieldset aria-describedby={id + '-hint'}>
      <legend className="text-sm font-medium">{t('settings.fastSurface')}</legend>
      <div className="mt-2 grid grid-cols-3 gap-1 rounded-xl border border-border bg-surface-1 p-1">
        {modes.map(option => (
          <button key={option.id} type="button" aria-pressed={option.id === mode.id}
            data-mode={option.id} onClick={() => save({surfaceMode:option.id})}
            className="min-w-0 rounded-lg px-1.5 py-2 text-xs font-medium text-text-secondary hover:bg-surface-2 aria-pressed:bg-accent/10 aria-pressed:text-accent">
            {t(option.label)}
          </button>
        ))}
      </div>
      <p id={id + '-hint'} className="mt-1.5 text-xs leading-5 text-text-secondary">{t(mode.hint)}</p>
      {!allowsRealtime(prefs) && <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.fastSurfaceDictation')}</p>}
    </fieldset>
    {projectEnabled && <div>
      <label htmlFor={id + '-project'} className="text-sm font-medium">{t('settings.fastSurfaceProject')}</label>
      <NexaSelect id={id + '-project'} data-testid="fast-surface-project"
        className="mt-1.5 w-full min-w-0 rounded-lg border border-border bg-surface-1 px-2.5 py-2 text-sm"
        aria-describedby={id + '-project-help'} disabled={!projects}
        value={prefs.surfaceProjectId ?? ''}
        onChange={event => save({surfaceProjectId: event.target.value || undefined})}>
        <option value="">{t('settings.fastSurfaceNoProject')}</option>
        {missing && <option disabled value={prefs.surfaceProjectId}>{t('settings.fastSurfaceMissingProject')}</option>}
        {projects?.map(project => <option key={project.id} value={project.id}>{project.name}</option>)}
      </NexaSelect>
      <p id={id + '-project-help'} className="mt-1 text-xs leading-5 text-text-secondary">
        {t('settings.fastSurfaceProjectHint')}
      </p>
      {failed && <p role="alert" className="text-xs text-danger">{t('settings.fastSurfaceMissingProject')}</p>}
    </div>}
  </div>;
}
