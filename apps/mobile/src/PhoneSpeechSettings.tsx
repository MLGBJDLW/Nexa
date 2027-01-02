import { NativeError, nativeErrorDetail } from '../../desktop/src/features/remote/nativeError';
import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { ChevronRight, Mic, Square, Volume2 } from 'lucide-react';
import { PhoneMeetingSpeech } from './PhoneMeetingSpeech';
import { useTranslation } from '../../desktop/src/i18n';
import { retiredSttModel } from '../../desktop/src/lib/sttProviderPresets';
import { removedTtsVoiceIds } from '../../desktop/src/lib/ttsProviderPresets';
import { PhoneCloudSpeechFields, bindSpeechConnection, inputDefaults, outputDefaults, phoneInputPresets, phoneOutputPresets,
  type PhoneSpeechConnection, type PhoneSpeechInput, type PhoneSpeechOutput } from './PhoneCloudSpeechFields';

interface SpeechState {
  mode: 'system' | 'on_device' | 'cloud'; outputMode: 'system' | 'cloud'; language: string;
  systemAvailable: boolean; onDeviceAvailable: boolean; microphoneGranted: boolean;
  speechToText: PhoneSpeechInput; textToSpeech: PhoneSpeechOutput;
  speechConnections: PhoneSpeechConnection[];
}
function editable(value: SpeechState): SpeechState {
  const connections = value.speechConnections ?? [];
  function prepare(config: PhoneSpeechInput | PhoneSpeechOutput, direction: 'input' | 'output', mode: string) {
    if (config.connectionId || config.apiKey) return config;
    const presets = direction === 'input' ? phoneInputPresets : phoneOutputPresets;
    const preset = presets.find(item => item.provider === config.provider && item.apiStyle === config.apiStyle);
    // A legacy cloud configuration may already inherit a credential. Only bind
    // it to an account offering its saved service and endpoint.
    const account = mode === 'cloud'
      ? connections.find(item => item[direction].some(route => route.presetId === preset?.id && route.baseUrl === config.baseUrl))
      : connections.find(item => item[direction].length > 0);
    return account ? bindSpeechConnection(config, account) : config;
  }
  const input = phoneInputPresets.some(preset => preset.apiStyle === value.speechToText?.apiStyle) ? value.speechToText : inputDefaults();
  const output = phoneOutputPresets.some(preset => preset.apiStyle === value.textToSpeech?.apiStyle) ? value.textToSpeech : outputDefaults();
  return { ...value, outputMode: value.outputMode ?? 'system', speechConnections: connections,
    speechToText: prepare(input, 'input', value.mode) as PhoneSpeechInput,
    textToSpeech: prepare(output, 'output', value.outputMode) as PhoneSpeechOutput };
}

export function PhoneSpeechSettings({ open }: { open: boolean }) {
  const { t, availableLocales } = useTranslation();
  const [state, setState] = useState<SpeechState | null>(null);
  const [error, setError] = useState('');
  const [listening, setListening] = useState(false);
  const [finishing, setFinishing] = useState(false);
  const [speaking, setSpeaking] = useState(false);
  const [sample, setSample] = useState('');
  const [saving, setSaving] = useState(false);
  const generation = useRef(0);
  const dirty = useRef(false);
  useEffect(() => {
    if (!open) return;
    setListening(false); setSpeaking(false); setFinishing(false);
    let active = true;
    let sequence = 0;
    const imported = new Set<string>();
    const refresh = (slots: string[] = []) => {
      for (const slot of slots) imported.add(slot);
      const request = ++sequence;
      void invoke<SpeechState>('mobile_speech', { action: 'status' }).then(value => {
        if (!active || request !== sequence) return;
        const received = editable(value);
        const input = imported.has('dictation'), output = imported.has('readAloud');
        imported.clear();
        setState(current => dirty.current && current ? { ...current, speechConnections: value.speechConnections ?? [],
          ...(input && {speechToText:received.speechToText}), ...(output && {textToSpeech:received.textToSpeech}),
          systemAvailable: value.systemAvailable, onDeviceAvailable: value.onDeviceAvailable, microphoneGranted: value.microphoneGranted } : received);
      }).catch(error => { if (active && request === sequence) setError(nativeErrorDetail(error)); });
    };
    let stop: (() => void) | undefined;
    void listen<{serviceAccounts?:string[]}>('mobile:connections', ({payload}) => refresh(payload.serviceAccounts)).then(off => { if (active) stop = off; else off(); }).catch(() => {});
    const focus = () => refresh();
    refresh(); window.addEventListener('focus', focus);
    return () => { active = false; generation.current++; stop?.(); window.removeEventListener('focus', focus); void invoke('mobile_speech', { action: 'cancel' }).catch(() => {}); void invoke('mobile_speech', { action: 'stop' }).catch(() => {}); };
  }, [open]);
  const change = (patch: Partial<SpeechState>) => { dirty.current = true; setState(current => current ? { ...current, ...patch } : current); };
  const inputRemoved = state?.mode === 'cloud' && retiredSttModel(state.speechToText);
  const inputMissing = state?.mode === 'cloud' && !state.speechToText.model.trim();
  const inputUnavailable = inputRemoved || inputMissing;
  const voiceRemoved = state?.outputMode === 'cloud'
    && Boolean(removedTtsVoiceIds(state.textToSpeech)?.includes(state.textToSpeech.voice.trim()));
  const save = async (testing?: 'input' | 'output') => {
    if (!state || saving || (inputUnavailable && testing !== 'output') || (voiceRemoved && testing !== 'input')) return false;
    setSaving(true); setError('');
    try {
      // Keep the other direction's unavailable selection in the form. The host
      // preserves omitted directions when testing a working speech service.
      const saved = await invoke<SpeechState>('mobile_speech', {
        action: 'configure', language: state.language,
        ...(!inputUnavailable && { mode: state.mode, speechToText: state.mode === 'cloud' ? state.speechToText : undefined }),
        ...(!voiceRemoved && { outputMode: state.outputMode, textToSpeech: state.outputMode === 'cloud' ? state.textToSpeech : undefined }),
      });
      dirty.current = inputUnavailable || voiceRemoved;
      setState({
        ...editable(saved),
        ...(inputUnavailable && { mode: state.mode, speechToText: state.speechToText }),
        ...(voiceRemoved && { outputMode: state.outputMode, textToSpeech: state.textToSpeech }),
      });
      return true;
    } catch (error) { setError(nativeErrorDetail(error)); return false; } finally { setSaving(false); }
  };
  const test = async () => {
    if (listening) {
      if (!finishing) { setFinishing(true); await invoke('mobile_speech', { action: 'finish' }).catch(error => setError(nativeErrorDetail(error))); }
      else { generation.current++; setListening(false); await invoke('mobile_speech', { action: 'cancel' }).catch(() => {}); }
      return;
    }
    if (!(await save('input'))) return;
    const request = ++generation.current;
    setError(''); setSample(''); setListening(true); setFinishing(false);
    try { const result = await invoke<{ text: string }>('mobile_speech', { action: 'listen', language: state?.language }); if (!result.text.trim()) throw new Error('speech_no_match'); if (generation.current === request) setSample(result.text); }
    catch (error) { if (generation.current === request && !nativeErrorDetail(error).includes('speech_cancelled')) setError(nativeErrorDetail(error)); }
    finally { if (generation.current === request) setListening(false); }
  };
  const readSample = async () => {
    if (speaking) { generation.current++; setSpeaking(false); await invoke('mobile_speech', { action: 'stop' }).catch(() => {}); return; }
    if (!(await save('output'))) return;
    const request = ++generation.current; setSpeaking(true);
    try { await invoke('mobile_speech', { action: 'speak', text: sample || t('remote.mobileSpeechSample'), language: state?.language }); }
    catch (error) { if (generation.current === request) setError(nativeErrorDetail(error)); }
    finally { if (generation.current === request) setSpeaking(false); }
  };
  const settings = (mode: string) => { void invoke('mobile_speech', { action: 'settings', mode }).catch(error => setError(nativeErrorDetail(error))); };
  const available = state?.mode === 'cloud' || (state?.mode === 'on_device' ? state.onDeviceAvailable : state?.systemAvailable || state?.onDeviceAvailable);
  const busy = saving || listening || speaking;
  return <section className="mobile-settings-section" data-testid="phone-speech-settings">
    <h3>{t('remote.mobileSpeechSettings')}</h3>
    {open && <PhoneMeetingSpeech/>}
    <p className="mobile-section-hint">{t('remote.mobileSpeechChoiceHint')}</p>
    {error && <div className="mobile-error" role="alert"><NativeError detail={error} fallback="remote.speechFailed"/></div>}
    {state && <div className="mobile-settings-form">
      <label>{t('remote.mobileSpeechEngine')}<select disabled={busy} value={state.mode} onChange={event => change({ mode: event.target.value as SpeechState['mode'] })}>
        <option value="system">{t('remote.mobileSpeechSystem')}</option><option value="on_device">{t('remote.mobileSpeechOnDevice')}</option><option value="cloud">{t('remote.mobileSpeechCloud')}</option>
      </select></label>
      {state.mode === 'cloud' && <><PhoneCloudSpeechFields config={state.speechToText} connections={state.speechConnections} disabled={busy} onChange={value => change({ speechToText: value as PhoneSpeechInput })}/><p className="mobile-section-hint">{t('remote.mobileSpeechRecordHint')}</p></>}
      <label>{t('remote.mobileSpeechOutput')}<select aria-label={t('remote.mobileSpeechOutput')} disabled={busy} value={state.outputMode} onChange={event => change({ outputMode: event.target.value as SpeechState['outputMode'] })}><option value="system">{t('remote.mobileSpeechSystem')}</option><option value="cloud">{t('remote.mobileSpeechCloud')}</option></select></label>
      {state.outputMode === 'cloud' && <PhoneCloudSpeechFields output config={state.textToSpeech} connections={state.speechConnections} disabled={busy} onChange={value => change({ textToSpeech: value as PhoneSpeechOutput })}/>}
      <label>{t('remote.language')}<select aria-label={t('remote.mobileSpeechLanguage')} disabled={busy} value={state.language} onChange={event => change({ language: event.target.value })}>
        <option value="">{t('settings.isDefault')}</option>{availableLocales.map(locale => <option key={locale.code} value={locale.code}>{locale.name}</option>)}
      </select></label>
      <button type="button" disabled={busy || inputUnavailable || voiceRemoved} onClick={() => void save()}>{t('common.save')}</button>
      {!available && <p role="status" className="mobile-section-hint">{t(state.mode === 'on_device' ? 'remote.speechOnDeviceUnavailable' : 'remote.speechUnavailable')}</p>}
      <button type="button" disabled={!available || saving || speaking || (!listening && inputUnavailable)} onClick={() => void test()}>{listening ? <Square size={16}/> : <Mic size={16}/>}{t(listening ? finishing ? 'common.cancel' : 'remote.stop' : 'remote.mobileSpeechTest')}</button>
      <button type="button" disabled={saving || listening || (!speaking && voiceRemoved)} onClick={() => void readSample()}>{speaking ? <Square size={16}/> : <Volume2 size={16}/>}{t(speaking ? 'remote.stopReading' : 'remote.readAloud')}</button>
      {sample && <p role="status" className="mobile-section-hint">{sample}</p>}
    </div>}
    <button onClick={() => settings('system')}>{t('remote.mobileSpeechSystemSettings')}<ChevronRight size={17}/></button>
    <button onClick={() => settings('tts')}>{t('remote.mobileSpeechOutputSettings')}<ChevronRight size={17}/></button>
  </section>;
}
