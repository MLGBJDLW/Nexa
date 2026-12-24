import { invoke, isTauri } from '@tauri-apps/api/core';
import { useId, useState } from 'react';
import { useTranslation } from '../../i18n';
import { SettingsToggle } from '../../components/settings/SettingsToggle';
import { COMPUTER_USE_SHORTCUT_KEY, formatPaletteShortcut, readComputerShortcut, shortcutFromEvent, usePaletteShortcut, validComputerShortcut } from '../../lib/shortcuts';
import { PANEL_PREFERENCES, readComputerPreferences, type ComputerPreferences } from './panel';

export function ComputerShortcutSetting() {
  const {t} = useTranslation();
  const id = useId();
  const palette = usePaletteShortcut();
  const [shortcut, setShortcut] = useState(readComputerShortcut);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  async function save(next: string) {
    if (saving || next === shortcut) return;
    if (next && !validComputerShortcut(next, palette)) {
      setError(t('shortcuts.invalid')); return;
    }
    setSaving(true); setError('');
    try {
      await invoke('set_computer_use_shortcut_cmd', {shortcut:next || null});
      try {
        if (next) localStorage.setItem(COMPUTER_USE_SHORTCUT_KEY, next);
        else localStorage.removeItem(COMPUTER_USE_SHORTCUT_KEY);
      } catch (error) {
        await invoke('set_computer_use_shortcut_cmd', {shortcut:shortcut || null});
        throw error;
      }
      setShortcut(next);
    } catch (cause) { setError(String(cause)); }
    finally { setSaving(false); }
  }
  if (!isTauri()) return null;
  return <div className="space-y-1.5" data-testid="computer-use-shortcut">
    <label htmlFor={id} className="block text-sm font-medium">{t('settings.computerUseOpen')}</label>
    <div className="flex flex-wrap items-center gap-2">
      <input id={id} readOnly aria-invalid={!!error} aria-describedby={id+'-hint'} disabled={saving}
        value={formatPaletteShortcut(shortcut)} placeholder={formatPaletteShortcut('Mod+Shift+Space')}
        onKeyDown={event => {
          if (['Tab','Escape','Meta','Control','Alt','Shift'].includes(event.key) || event.nativeEvent.isComposing) return;
          event.preventDefault(); event.stopPropagation();
          if (event.repeat) return;
          const next = shortcutFromEvent({...event, key:event.code === 'Space' ? 'Space' : event.key}).replace(/SPACE$/, 'Space');
          if (!next) { setError(t('shortcuts.invalid')); return; }
          void save(next);
        }} className="min-w-0 flex-1 rounded-lg border border-border bg-surface-2 px-3 py-2 text-sm outline-accent"/>
      <button type="button" disabled={!shortcut || saving} className="rounded-lg px-3 py-2 text-xs text-text-secondary hover:bg-surface-2 disabled:opacity-50" onClick={() => void save('')}>{t('common.clear')}</button>
    </div>
    <p id={id+'-hint'} className="text-xs leading-5 text-text-secondary">{t('settings.computerUseShortcut')}</p>
    {error && <p role="alert" className="text-xs text-danger">{error}</p>}
  </div>;
}

export function ComputerUsePreferences({petEnabled}: {petEnabled: boolean}) {
  const {t} = useTranslation();
  const [prefs, setPrefs] = useState(readComputerPreferences);
  const [error, setError] = useState('');
  const id = useId();
  function save(patch: Partial<ComputerPreferences>) {
    const value = { ...prefs, ...patch };
    try {
      localStorage.setItem(PANEL_PREFERENCES, JSON.stringify(value));
      setPrefs(value); setError('');
    } catch { setError(t('common.error')); }
  }
  return <div className="mt-4 space-y-4 border-t border-border pt-4">
    <ComputerShortcutSetting/>
    <div className="flex items-start justify-between gap-4">
      <div>
        <label htmlFor={id+'-pet'} className="text-sm font-medium">{t('settings.computerUsePet')}</label>
        <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.computerUsePetHint')}</p>
      </div>
      <SettingsToggle id={id+'-pet'} label={t('settings.computerUsePet')}
        checked={prefs.pet ?? petEnabled} onChange={pet => save({pet})}/>
    </div>
    <div className="flex items-start justify-between gap-4">
      <div>
        <label htmlFor={id+'-mic'} className="text-sm font-medium">{t('settings.computerUseSpeech')}</label>
        <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.computerUseSpeechHint')}</p>
      </div>
      <SettingsToggle id={id+'-mic'} label={t('settings.computerUseSpeech')} checked={prefs.autoSend}
        onChange={autoSend => save({autoSend, continuous:false})}/>
    </div>
    {prefs.autoSend && <div className="ml-3 flex items-start justify-between gap-4 border-l border-border pl-3">
      <div>
        <label htmlFor={id+'-continue'} className="text-sm font-medium">{t('settings.computerUseContinuous')}</label>
        <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.computerUseContinuousHint')}</p>
      </div>
      <SettingsToggle id={id+'-continue'} label={t('settings.computerUseContinuous')}
        checked={!!prefs.continuous} onChange={continuous => save({continuous})}/>
    </div>}
    <label className="block space-y-1.5">
      <span className="text-sm font-medium">{t('settings.computerUseInstructions')}</span>
      <span className="block text-xs leading-5 text-text-secondary">{t('settings.computerUseInstructionsHint')}</span>
      <textarea rows={2} value={prefs.instructions} onChange={event => save({instructions:event.target.value})}
        className="w-full resize-y rounded-lg border border-border bg-surface-0 px-3 py-2 text-sm outline-accent"/>
    </label>
    {error && <p role="alert" className="text-xs text-danger">{error}</p>}
  </div>;
}
