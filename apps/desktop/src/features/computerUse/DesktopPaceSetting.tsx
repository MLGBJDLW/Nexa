import { invoke } from '@tauri-apps/api/core';
import { useEffect, useId, useState } from 'react';
import { useDesktopMonitors } from '../../lib/screenCapture';
import { SettingsToggle } from '../../components/settings/SettingsToggle';
import { useTranslation } from '../../i18n';

const options = [
  { id: 'fast', label: 'settings.fastPaceFast', ms: 0 },
  { id: 'standard', label: 'settings.fastPaceStandard', ms: 180 },
  { id: 'follow', label: 'settings.fastPaceFollow', ms: 600 },
] as const;
type Pace = (typeof options)[number]['id'];

// The native dispatcher owns this preference. A renderer reload or a live
// voice handoff must not replace it with a browser-side default.
export function DesktopPaceSetting() {
  const { t } = useTranslation();
  const hint = useId();
  const monitors = useDesktopMonitors();
  const [current, setCurrent] = useState<Pace>();
  const [clickReview, setClickReview] = useState<boolean>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  useEffect(() => {
    let mounted = true;
    void invoke<boolean>('computer_use_click_review_cmd', { enabled:null }).then(value => {
      if (mounted && typeof value === 'boolean') setClickReview(value);
    }).catch(() => {if (mounted) setError(true);});
    void invoke<Pace>('computer_use_action_pace_cmd', { pace: null }).then(value => {
      if (mounted && options.some(option => option.id === value)) setCurrent(value);
    }).catch(() => { if (mounted) setError(true); });
    return () => { mounted = false; };
  }, []);

  async function save(pace: Pace) {
    if (busy || pace === current) return;
    setBusy(true);
    try {
      const value = await invoke<Pace>('computer_use_action_pace_cmd', { pace });
      if (value !== pace) throw new Error();
      setCurrent(value);
      setError(false);
    } catch { setError(true); }
    finally { setBusy(false); }
  }

  async function review(enabled:boolean) {
    if (busy) return;
    setBusy(true);
    try {
      const saved=await invoke<boolean>('computer_use_click_review_cmd',{enabled});
      if (saved!==enabled) throw new Error();
      setClickReview(saved);
      setError(false);
    } catch {setError(true);}
    finally {setBusy(false);}
  }

  if (!current && !error) return null;
  return <fieldset data-testid="desktop-action-pace" aria-describedby={hint} disabled={busy || !current}>
    <legend className="text-sm font-medium">{t('settings.fastPace')}</legend>
    <p id={hint} className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.fastPaceHint')}</p>
    <div className="mt-2 grid grid-cols-3 gap-1 rounded-xl border border-border bg-surface-1 p-1">
      {options.map(({id, label, ms}) => (
        <button key={id} type="button" aria-pressed={id === current} data-pace={id}
          className="min-w-0 rounded-lg px-1.5 py-1.5 text-xs text-text-secondary hover:bg-surface-2 aria-pressed:bg-accent/10 aria-pressed:text-accent disabled:opacity-70"
          onClick={() => void save(id)}>
          <span className="block font-medium">{t(label)}</span>
          <span className="mt-0.5 block font-mono text-[11px] tabular-nums">{ms} ms</span>
        </button>
      ))}
    </div>
    {monitors.length > 1 && <p data-testid="control-display-help" className="mt-2 text-xs leading-5 text-text-secondary">
      {t('settings.controlDisplayHelp', {count:String(monitors.length)})}
    </p>}
    {clickReview !== undefined && <div className="mt-3 flex items-start justify-between gap-4">
      <div>
        <label htmlFor={hint+'-review'} className="text-sm font-medium">{t('settings.controlEveryClick')}</label>
        <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.controlEveryClickHint')}</p>
      </div>
      <SettingsToggle id={hint+'-review'} label={t('settings.controlEveryClick')}
        checked={clickReview} onChange={value=>void review(value)}/>
    </div>}
    {error && <p role="alert" className="mt-1 text-xs text-danger">{t('settings.fastPaceError')}</p>}
  </fieldset>;
}
