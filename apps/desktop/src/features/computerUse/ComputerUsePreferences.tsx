import { SurfaceModeSetting } from './SurfaceModeSetting';
import { DesktopPaceSetting } from './DesktopPaceSetting';
import { FastDiagnostics } from './FastDiagnostics';
import { automaticVoice, fastVoiceModels } from './voiceRoute';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { AudioLines } from 'lucide-react';
import { useEffect, useId, useState } from 'react';
import { useTranslation } from '../../i18n';
import { NexaSelect } from '../../components/ui/overlay';
import { findProviderPreset } from '../../lib/providerPresets';
import type { AgentConfig } from '../../types/conversation';
import { desktopLiveTransport } from '../live/desktopLiveTransport';
import type { ModelChoice } from '../models/modelChoices';
import { SettingsToggle } from '../../components/settings/SettingsToggle';
import { COMPUTER_USE_SHORTCUT_KEY, formatPaletteShortcut, readComputerShortcut, shortcutFromEvent, usePaletteShortcut, validComputerShortcut } from '../../lib/shortcuts';
import { PANEL_PREFERENCES, allowsRealtime, supportsRapidReply, readComputerPreferences, type ComputerPreferences, type FastVoiceChoice } from './panel';

export function ComputerShortcutSetting() {
  const {t} = useTranslation();
  const id = useId();
  const palette = usePaletteShortcut();
  const [shortcut, setShortcut] = useState(readComputerShortcut);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const windows = isTauri() && navigator.platform.startsWith('Win');
  const [standby, setStandby] = useState<boolean>();
  useEffect(() => {
    if (!windows) return;
    let active = true;
    void invoke<boolean>('control_standby_cmd', {}).then(value => {
      if (active && typeof value === 'boolean') setStandby(value);
    }).catch(() => { if (active) setError(t('common.error')); });
    return () => { active = false; };
  }, [windows, t]);
  async function saveStandby(enabled: boolean) {
    if (saving || standby == null) return;
    setSaving(true);
    setError('');
    try {
      const value = await invoke<boolean>('control_standby_cmd', { enabled });
      if (value !== enabled) throw new Error();
      setStandby(value);
    } catch { setError(t('common.error')); }
    finally { setSaving(false); }
  }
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
    {windows && <div data-testid="control-standby" className="flex items-start justify-between gap-4 pt-2">
      <div>
        <label htmlFor={id+'-standby'} className="text-sm font-medium">{t('settings.controlStandby')}</label>
        <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.controlStandbyHint')}</p>
      </div>
      <SettingsToggle id={id+'-standby'} label={t('settings.controlStandby')} checked={standby === true}
        disabled={saving || standby == null} onChange={value => void saveStandby(value)}/>
    </div>}
    {error && <p role="alert" className="text-xs text-danger">{error}</p>}
  </div>;
}

export function ComputerUsePreferences({connections}: {connections: AgentConfig[]}) {
  const {t} = useTranslation();
  const [prefs, setPrefs] = useState(readComputerPreferences);
  const [error, setError] = useState('');
  const id = useId();
  const [voices,setVoices] = useState<(FastVoiceChoice & {name:string})[]>([]);
  const [inherited,setInherited]=useState<FastVoiceChoice>();
  useEffect(() => {
    let current=true;
    void Promise.all([desktopLiveTransport.connections(),desktopLiveTransport.duplexPreference?.()]).then(([list,saved])=>{
      if (!current) return;
      setVoices(fastVoiceModels(list));
      setInherited(automaticVoice(list,saved,connections.find(c=>c.isDefault)?.id));
    }).catch(()=>{if(current) setVoices([]);});
    return () => { current=false; };
  },[connections]);
  const realtimeAllowed = allowsRealtime(prefs);
  const useDictation=!realtimeAllowed || (!prefs.realtime && (prefs.voiceMode==='dictate' || !inherited));
  const voiceIndex=voices.findIndex(v=>v.connectionId===prefs.realtime?.connectionId &&
    v.protocol===prefs.realtime.protocol && v.model===prefs.realtime.model);
  const direct = connections.filter(connection => !findProviderPreset(connection)?.runtime);
  const chosen = direct.find(connection => connection.id === prefs.fastModel?.connectionId
    && connection.provider === prefs.fastModel.provider
    && (connection.providerEndpointId ?? null) === prefs.fastModel.providerEndpointId);
  const [catalog, setCatalog] = useState<{id:string; models:ModelChoice[]}>();
  useEffect(() => {
    const id = chosen?.id;
    if (!id || !desktopLiveTransport.models) { setCatalog(undefined); return; }
    let current = true;
    void desktopLiveTransport.models(id).then(result => {
      if (current) setCatalog({id,models:result.models.filter(model => model.available !== false)});
    }).catch(() => { if (current) setCatalog({id,models:[]}); });
    return () => { current = false; };
  }, [chosen?.id, chosen?.providerEndpointId]);
  const choices = chosen && catalog?.id === chosen.id ? catalog.models : [];
  const picker = 'mt-1.5 w-full min-w-0 rounded-lg border border-border bg-surface-1 px-2.5 py-2 text-sm';
  function save(patch: Partial<ComputerPreferences>) {
    const value = { ...prefs, ...patch };
    try {
      localStorage.setItem(PANEL_PREFERENCES, JSON.stringify(value));
      setPrefs(value); setError('');
      window.dispatchEvent(new Event('nexa:fast-preferences'));
    } catch { setError(t('common.error')); }
  }
  return <div className="mt-4 space-y-4 border-t border-border pt-4">
    <SurfaceModeSetting prefs={prefs} save={save}/>
    {navigator.platform.startsWith('Win') && prefs.surfaceMode !== 'tools' && <DesktopPaceSetting/>}
    <div data-testid="fast-model-picker">
      <label htmlFor={id+'-provider'} className="text-sm font-medium">{t('settings.computerUseModel')}</label>
      <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.computerUseModelHint')}</p>
      <div className="mt-1 grid grid-cols-1 gap-x-3 sm:grid-cols-2">
        <NexaSelect id={id+'-provider'} className={picker} value={prefs.fastModel?.connectionId ?? ''}
          onChange={event => {
            const connection = direct.find(item => item.id === event.target.value);
            save({fastModel:connection ? {connectionId:connection.id,provider:connection.provider,
              providerEndpointId:connection.providerEndpointId ?? null,model:connection.model} : undefined});
          }}>
          <option value="">{t('settings.computerUseFollowModel')}</option>
          {!chosen && prefs.fastModel && <option disabled value={prefs.fastModel.connectionId}>{t('common.error')} · {prefs.fastModel.model}</option>}
          {direct.map(c => <option value={c.id} key={c.id}>{c.name} · {c.model}</option>)}
        </NexaSelect>
        {chosen && prefs.fastModel && <NexaSelect className={picker} aria-label={t('settings.model')}
          value={prefs.fastModel.model}
          onChange={event => { if (prefs.fastModel) save({fastModel:{...prefs.fastModel,model:event.target.value}}); }}>
          {!choices.some(item => item.id === prefs.fastModel?.model) &&
            <option value={prefs.fastModel.model}>{prefs.fastModel.model}</option>}
          {choices.map(item => <option key={item.id} value={item.id}>{item.id}</option>)}
        </NexaSelect>}
      </div>
    </div>
    {supportsRapidReply(connections.find(c=>c.isDefault),prefs) && (
      <div className="flex items-start justify-between gap-4" data-testid="fast-rapid-reply">
        <div>
          <label htmlFor={id+'-rapid'} className="text-sm font-medium">{t('settings.fastRapidReply')}</label>
          <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.fastRapidReplyHint')}</p>
        </div>
        <SettingsToggle id={id+'-rapid'} label={t('settings.fastRapidReply')}
          checked={prefs.rapidReply!==false} onChange={rapidReply=>save({rapidReply})}/>
      </div>
    )}
    {realtimeAllowed && (!!voices.length || prefs.realtime) && <div data-testid="fast-voice-picker">
      <label htmlFor={id+'-realtime'} className="text-sm font-medium">{t('settings.computerUseRealtime')}</label>
      <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.computerUseRealtimeHint')}</p>
      <NexaSelect id={id+'-realtime'} className={picker} value={prefs.realtime ? voiceIndex : prefs.voiceMode==='dictate' ? 'dictate' : ''}
        onChange={event=>{
          const selected=event.target.value && voices[Number(event.target.value)];
          save({voiceMode:event.target.value==='dictate'?'dictate':'auto',realtime:selected ? {connectionId:selected.connectionId,protocol:selected.protocol,model:selected.model} : undefined});
        }}>
        <option value="">{t('settings.computerUseAutoVoice')}{inherited ? ' · '+inherited.model : ''}</option>
        <option value="dictate">{t('settings.computerUseDictation')}</option>
        {prefs.realtime && voiceIndex<0 && <option disabled value="-1">{t('common.error')} · {prefs.realtime.model}</option>}
        {voices.map((choice,index)=><option key={index} value={index}>{choice.name} · {choice.model}</option>)}
      </NexaSelect>
      {!useDictation && <p className="mt-2 text-xs leading-5 text-text-secondary" data-testid="fast-voice-intent">
        {t('settings.computerUseIntentHint')}
        <span className="mt-1 block">{t('settings.fastSurfaceRealtime')}</span>
        <span className="mt-1 block">{t('settings.fastLiveHow')}</span>
      </p>}
    </div>}
    <div className="flex items-start gap-2 text-text-secondary" data-testid="fast-noise-protection">
      <AudioLines size={16} className="mt-0.5 shrink-0 text-accent" aria-hidden/>
      <div><p className="text-sm font-medium">{t('settings.noiseProtection')}</p>
        <p className="mt-1 text-xs leading-5 text-text-tertiary">{t('settings.noiseProtectionHint')}</p>
      </div>
    </div>
    <ComputerShortcutSetting/>
    <FastDiagnostics/>
    <div className="flex items-start justify-between gap-4">
      <div>
        <label htmlFor={id+'-reasoning'} className="text-sm font-medium">{t('settings.computerUseMinReasoning')}</label>
        <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.computerUseMinReasoningHint')}</p>
      </div>
      <SettingsToggle id={id+'-reasoning'} label={t('settings.computerUseMinReasoning')}
        checked={!prefs.useModelReasoning && !prefs.adaptive} onChange={minimum => save({useModelReasoning:!minimum,adaptive:false})}/>
    </div>
    <div className="flex items-start justify-between gap-4">
      <div>
        <label htmlFor={id+'-adaptive'} className="text-sm font-medium">{t('settings.fastAdaptive')}</label>
        <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.fastAdaptiveHint')}</p>
      </div>
      <SettingsToggle id={id+'-adaptive'} label={t('settings.fastAdaptive')} checked={!!prefs.adaptive}
        onChange={adaptive=>save({adaptive,useModelReasoning:false})}/>
    </div>
    <div className="flex items-start justify-between gap-4">
      <div>
        <label htmlFor={id+'-pet'} className="text-sm font-medium">{t('settings.computerUsePet')}</label>
        <p className="mt-1 text-xs leading-5 text-text-secondary">{t('settings.computerUsePetHint')}</p>
      </div>
      <SettingsToggle id={id+'-pet'} label={t('settings.computerUsePet')}
        checked={prefs.pet !== false} onChange={pet => save({pet})}/>
    </div>
    {useDictation && <><div className="flex items-start justify-between gap-4">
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
    </div>}</>}
    <label className="block space-y-1.5">
      <span className="text-sm font-medium">{t('settings.computerUseInstructions')}</span>
      <span className="block text-xs leading-5 text-text-secondary">{t('settings.computerUseInstructionsHint')}</span>
      <textarea rows={2} maxLength={4000} value={prefs.instructions} onChange={event => save({instructions:event.target.value})}
        className="w-full resize-y rounded-lg border border-border bg-surface-0 px-3 py-2 text-sm outline-accent"/>
    </label>
    {error && <p role="alert" className="text-xs text-danger">{error}</p>}
  </div>;
}
