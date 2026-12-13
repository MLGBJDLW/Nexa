import { useId, useState } from 'react';
import { RotateCcw } from 'lucide-react';
import { SettingsRow, settingsSelectClass } from '../../components/settings/SettingsRow';
import { SettingsToggle } from '../../components/settings/SettingsToggle';
import { Button } from '../../components/ui/Button';
import { NexaSelect } from '../../components/ui/overlay/NexaSelect';
import { useTranslation, type TranslationKey } from '../../i18n';
import * as api from '../../lib/api';
import type { CompanionSettings } from '../../types/conversation';
import type { Project } from '../../types/project';
import { useReducedMotionPreference } from '../../lib/uiMotion';

type ControlsProps = {
  settings: CompanionSettings;
  update: (patch: Partial<CompanionSettings>) => void;
  busy: boolean;
};

function SwitchRow({ label, ...props }: Omit<Parameters<typeof SettingsToggle>[0], 'id'>) {
  const id = useId();
  return <SettingsRow label={label} htmlFor={id}>
    <SettingsToggle id={id} label={label} {...props} />
  </SettingsRow>;
}

function Slider({ label, value, min, max, step, format, onCommit }: {
  label: string; value: number; min: number; max: number; step: number;
  format: (value: number) => string; onCommit: (value: number) => void;
}) {
  const id = useId();
  const [draft, setDraft] = useState<number>();
  const shown = draft ?? value;
  const commit = () => {
    if (draft !== undefined && draft !== value) onCommit(draft);
    setDraft(undefined);
  };
  return <SettingsRow label={label} htmlFor={id}>
    <div className="flex items-center gap-2">
      <input type="range" id={id} min={min} max={max} step={step} value={shown} aria-valuetext={format(shown)}
        className="h-7 w-full min-w-0 accent-accent" onChange={event => setDraft(event.target.valueAsNumber)}
        onPointerUp={commit} onPointerCancel={() => setDraft(undefined)} onKeyUp={commit} onBlur={commit} />
      <span className="min-w-10 text-right text-xs tabular-nums">{format(shown)}</span>
    </div>
  </SettingsRow>;
}

export function DesktopControls({ settings: s, update, busy, perform }: ControlsProps & {
  perform: (action: () => Promise<void>) => void;
}) {
  const { t } = useTranslation();
  const systemReduced = useReducedMotionPreference();
  const quiet = systemReduced || s.reducedMotion;
  const choices = <K extends 'interactionMode' | 'displayMode' | 'anchor'>(field: K, title: TranslationKey,
    options: [CompanionSettings[K], TranslationKey][], onChange: (value: CompanionSettings[K]) => void,
    description?: string) => (
    <SettingsRow label={t(title)} htmlFor={`pet-${field}`} description={description}>
      <NexaSelect id={`pet-${field}`} className={settingsSelectClass} value={s[field]} disabled={busy}
        onChange={event => onChange(event.target.value as CompanionSettings[K])}>
        {options.map(([value, key]) => <option key={value} value={value}>{t(key)}</option>)}
      </NexaSelect>
    </SettingsRow>
  );
  return <>
    {choices('displayMode', 'companion.displayMode', [['always', 'companion.displayAlways'],
      ['during_tasks', 'companion.displayTasks'], ['manual', 'companion.displayManual']],
    displayMode => update({ displayMode }))}
    {choices('interactionMode', 'companion.interactionMode', [['smart', 'companion.interactionSmart'],
      ['locked', 'companion.interactionLocked'], ['click_through', 'companion.interactionClickThrough']],
    interactionMode => update({ interactionMode, lockPosition: interactionMode === 'locked' }),
    s.interactionMode === 'click_through' ? t('companion.unlockHint') : undefined)}
    {choices('anchor', 'companion.anchor', [['bottom_left', 'companion.bottomLeft'],
      ['bottom_right', 'companion.bottomRight'], ['free', 'companion.free']],
    anchor => update(anchor === 'free' ? { anchor } : { anchor, position: null }))}
    <div className="flex justify-end py-1">
      <Button variant="ghost" size="sm" icon={<RotateCcw size={13} />} disabled={busy || !s.enabled}
        onClick={() => perform(api.resetCompanionPosition)}>{t('tray.resetCompanion')}</Button>
    </div>
    {s.displayMode === 'always' && <SwitchRow label={t('companion.autoShow')} checked={s.autoShowOnStart}
      onChange={autoShowOnStart => update({ autoShowOnStart })} />}
    <SwitchRow label={t('companion.continueHidden')} checked={s.continueWhenMainHidden}
      onChange={continueWhenMainHidden => update({ continueWhenMainHidden })} />
    <SwitchRow label={t('companion.alwaysOnTop')} checked={s.alwaysOnTop}
      onChange={alwaysOnTop => update({ alwaysOnTop })} />
    <h4 className="pt-3 text-xs font-semibold text-text-secondary">{t('companion.appearance')}</h4>
    <Slider label={t('companion.scale')} value={s.scale} min={0.5} max={2} step={0.05}
      format={v => `${Math.round(v * 100)}%`} onCommit={scale => update({ scale })} />
    <SwitchRow label={t('companion.reducedMotion')} checked={quiet} disabled={systemReduced}
      onChange={reducedMotion => update({ reducedMotion })} />
    <SwitchRow label={t('companion.idleActions')} checked={!quiet && s.idleActions} disabled={quiet}
      onChange={idleActions => update({ idleActions })} />
    <SwitchRow label={t('companion.autoWalk')} checked={!quiet && s.interactionMode === 'smart' && s.autoWalk}
      disabled={quiet || s.interactionMode !== 'smart'} onChange={autoWalk => update({ autoWalk })} />
    <SettingsRow label={t('companion.fps')} htmlFor="pet-fps">
      <NexaSelect className={settingsSelectClass} id="pet-fps" disabled={busy || quiet} value={s.animationFpsCap}
        onChange={event => update({ animationFpsCap: Number(event.target.value) as 24 | 30 | 60 })}>
        {[24, 30, 60].map(fps => <option key={fps} value={fps}>{fps}</option>)}
      </NexaSelect>
    </SettingsRow>
  </>;
}

export function TaskControls({ settings: s, projects, update, busy }: ControlsProps & { projects: Project[] }) {
  const { t, locale } = useTranslation();
  const seconds = new Intl.NumberFormat(locale, { style: 'unit', unit: 'second', unitDisplay: 'narrow' });
  const projectId = s.activeRunPolicy === 'pinned_project' ? s.pinnedProjectId : null;
  const pinnedRun = s.activeRunPolicy === 'pinned_run' ? s.pinnedRunId : null;
  return <>
    <SettingsRow label={t('companion.follow')} htmlFor="pet-project">
      <NexaSelect className={settingsSelectClass} id="pet-project" disabled={busy} value={pinnedRun ? 'current-run' : projectId ?? ''}
        onChange={event => update({ activeRunPolicy: event.target.value ? 'pinned_project' : 'highest_priority',
          pinnedRunId: null, pinnedProjectId: event.target.value || null })}>
        <option value="">{t('companion.allProjects')}</option>
        {pinnedRun && <option value="current-run" disabled>{t('nav.tasks')} · {pinnedRun}</option>}
        {projectId && !projects.some(p => p.id === projectId) && <option value={projectId}>{projectId}</option>}
        {projects.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
      </NexaSelect>
    </SettingsRow>
    <SwitchRow label={t('companion.showBubbles')} checked={s.showBubbles}
      onChange={showBubbles => update({ showBubbles })} />
    <SwitchRow label={t('companion.privacy')} checked={s.privacyMode} disabled={!s.showBubbles}
      onChange={privacyMode => update({ privacyMode, bubbleTaskTitles: !privacyMode })} />
    {(['successHoldMs', 'failureHoldMs'] as const).map(key =>
      <Slider key={key} label={t(key === 'successHoldMs' ? 'companion.successDuration' : 'companion.failureDuration')}
        value={s[key]} min={1000} max={30000} step={1000} format={v => seconds.format(v / 1000)}
        onCommit={v => update({ [key]: v })} />)}
  </>;
}
