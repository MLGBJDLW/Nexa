import { invoke } from '@tauri-apps/api/core';
import { ChevronDown, ShieldCheck, UsersRound } from 'lucide-react';
import { useEffect, useId, useState } from 'react';
import { NativeError, nativeErrorDetail } from '../../desktop/src/features/remote/nativeError';
import { useTranslation } from '../../desktop/src/i18n';
import { defaultSttItem, isAsrWorkspaceEndpoint, QWEN_ASR_WORKSPACE_EXAMPLE, sttLanguageForModel, sttModelsForEndpoint } from '../../desktop/src/lib/sttProviderPresets';
import { phoneMeetingPresets } from './PhoneCloudSpeechFields';

interface Status {
  configured: boolean;
  presetId: string | null;
  model?: string | null;
  baseUrl: string | null;
  language: string | null;
}

const europeanNova = 'wss://api.eu.deepgram.com/v1/listen';
const actionStyle = 'min-h-11 flex-1 rounded-xl border border-border px-3 text-xs font-medium disabled:opacity-50';

export function PhoneMeetingSpeech() {
  const { t, locale, availableLocales } = useTranslation();
  const id = useId();
  const [expanded, setExpanded] = useState(false);
  const [saved, setSaved] = useState<Status>();
  const [choice, setChoice] = useState('');
  const [selection, setSelection] = useState<string | null>(null);
  const [region, setRegion] = useState('');
  const [language, setLanguage] = useState('multi');
  const [credentials, setCredentials] = useState<string[]>([]);
  const [pending, setPending] = useState('');
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const [confirm, setConfirm] = useState(false);
  const preset = phoneMeetingPresets.find(item => item.id === choice)
    ?? phoneMeetingPresets.find(item => item.id === (locale.startsWith('zh') ? 'tencent-realtime' : 'deepgram-realtime'))
    ?? phoneMeetingPresets[0];
  const nova = preset.apiStyle === 'deepgram_realtime_asr';
  const deepgram = nova || preset.apiStyle === 'deepgram_flux_realtime_asr';
  const tencent = preset.apiStyle === 'tencent_realtime_asr';
  const dashScope = preset.apiStyle === 'dashscope_streaming_asr';
  const baseUrl = dashScope && region.trim() ? region.trim() : nova && region === europeanNova ? region : preset.baseUrl;
  const allowed = !dashScope || baseUrl === preset.baseUrl || isAsrWorkspaceEndpoint(baseUrl);
  const models = allowed ? sttModelsForEndpoint(preset, baseUrl).filter(model => model.descriptor.lifecycle !== 'removed') : [];
  const model = selection ?? defaultSttItem(models)?.id ?? '';
  const selectedModel = models.find(item => item.id === model);
  const selectedLanguage = sttLanguageForModel(selectedModel, language) ?? 'multi';
  const reuse = saved?.configured && saved.presetId === preset.id && saved.baseUrl === baseUrl;
  const fields = tencent ? ['AppID', 'SecretId', 'SecretKey'] : [t('settings.apiKey')];
  const savedPreset = phoneMeetingPresets.find(item => item.id === saved?.presetId);
  const savedModel = savedPreset?.models.find(item => item.id === saved?.model)
    ?? (savedPreset && !saved?.model ? defaultSttItem(savedPreset.models) : null);
  const empty = !credentials.some(value => value?.trim());
  const ready = !!selectedModel && (empty ? reuse : fields.every((_, index) => credentials[index]?.trim()));
  const reset = (state?: Status) => {
    setChoice(state?.presetId ?? ''); setRegion(state?.baseUrl ?? '');
    setSelection(state?.model ?? null);
    setLanguage(state?.language ?? 'multi'); setCredentials([]); setConfirm(false);
  };
  useEffect(() => {
    let active = true;
    void invoke<Status>('mobile_meeting_asr', { action: 'status' }).then(state => {
      if (active) { setSaved(state); reset(state); }
    }).catch(reason => { if (active) setError(nativeErrorDetail(reason)); });
    return () => { active = false; };
  }, []);

  async function submit(action: 'test' | 'configure' | 'clear') {
    setPending(action); setError(''); setNotice('');
    try {
      const input = action === 'clear' ? null : {
        presetId: preset.id, model, baseUrl, language: deepgram ? selectedLanguage.trim() || 'multi' : null,
        apiKey: empty ? '' : credentials.map(value => value.trim()).join(':'),
      };
      if (action === 'test') {
        await invoke('mobile_meeting_asr', { action, input });
        setNotice(t('settings.connectionSuccess'));
      } else {
        const status = await invoke<Status>('mobile_meeting_asr', { action, input });
        setSaved(status); reset(status);
        setNotice(t('common.success'));
      }
    } catch (reason) { setError(nativeErrorDetail(reason)); }
    finally { setPending(''); }
  }

  return <section className="mb-4 rounded-2xl border border-border bg-surface-1 px-3" data-testid="phone-meeting-speech">
    <button type="button" className="flex min-h-14 w-full items-center gap-2 text-start text-sm font-medium"
      aria-expanded={expanded} aria-controls={id} disabled={!!pending} onClick={() => {
        if (expanded) { reset(saved); setNotice(''); if (saved) setError(''); }
        setExpanded(!expanded);
      }}>
      <UsersRound size={17} className="text-accent"/>
      <span className="min-w-0 flex-1">{t('remote.meetingSpeech')}
        {saved?.configured && <span className="mt-1 flex items-center gap-1 text-xs font-normal text-text-secondary">
          <ShieldCheck size={14}/><span className="min-w-0 wrap-anywhere">{savedPreset?.name} · {savedModel?.name ?? saved.model}</span>
        </span>}
      </span>
      <ChevronDown size={16} className={expanded ? 'rotate-180' : ''}/>
    </button>
    {error && <div role="alert" className="mobile-error"><NativeError detail={error} fallback="remote.speechConfiguration"/></div>}
    {expanded && <fieldset id={id} disabled={!!pending || (!saved && !error)} className="flex min-w-0 flex-col gap-3 pb-3"
      onChange={() => { setNotice(''); setError(''); setConfirm(false); }}>
      <p className="text-xs leading-relaxed text-text-secondary">{t('remote.meetingSpeechHint')}</p>
      <label>{t('settings.provider')}
        <select value={preset.id} onChange={event => { setChoice(event.target.value); setSelection(null); setCredentials([]); setRegion(''); }}>
          {phoneMeetingPresets.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
        </select>
      </label>
      {dashScope && <label>{t('settings.baseUrl')}
        <input type="url" value={region} placeholder={preset.baseUrl} autoCapitalize="none" spellCheck={false}
          aria-invalid={!allowed} onChange={event => { setRegion(event.target.value); setCredentials([]); }}/>
        <span className="block break-all text-xs text-text-secondary">{QWEN_ASR_WORKSPACE_EXAMPLE}</span>
      </label>}
      <label>{t('remote.model')}
        <select value={model} onChange={event => setSelection(event.target.value)}>
          {!selectedModel && <option value={model} disabled>{model}</option>}
          {models.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
        </select>
      </label>
      {selectedModel && <p className="text-xs text-text-secondary">
        {t(selectedModel.nativeDiarization ? 'live.nativeDiarization' : 'live.localDiarization')}
      </p>}
      {deepgram && <>
        {nova && <label>{t('settings.modelMetaRegion')}
          <select value={baseUrl} onChange={event => { setRegion(event.target.value); setCredentials([]); }}>
            {[preset.baseUrl, europeanNova].map(url => <option key={url} value={url}>{new URL(url).hostname}</option>)}
          </select>
        </label>}
        <label>{t('remote.mobileSpeechLanguage')}
          {selectedModel?.languageOptions?.length ?
            <select value={selectedLanguage} onChange={event => setLanguage(event.target.value)}>
              {selectedModel.languageOptions.map(code => <option key={code} value={code}>{code}</option>)}
            </select> : <>
              <input list={id + '-languages'} value={language} autoCapitalize="none" spellCheck={false} placeholder="multi"
                onChange={event => setLanguage(event.target.value)}/>
              <datalist id={id + '-languages'}><option value="multi"/>
                {availableLocales.map(item => <option key={item.code} value={item.code}>{item.name}</option>)}
              </datalist>
            </>}
        </label>
      </>}
      {reuse && <p className="text-xs text-text-secondary">{t('remote.meetingSpeechKey')}</p>}
      {fields.map((field, index) => <label key={field}>{field}
        <input type={!tencent || index === 2 ? 'password' : 'text'} autoComplete="off" autoCapitalize="none"
          spellCheck={false} inputMode={field === 'AppID' ? 'numeric' : 'text'} value={credentials[index] ?? ''}
          placeholder={reuse && empty ? '••••••••' : field}
          onChange={event => { const next = [...credentials]; next[index] = event.target.value; setCredentials(next); }}/>
      </label>)}
      <div className="flex flex-wrap gap-2">
        <button type="button" className={actionStyle} disabled={!ready} onClick={() => void submit('test')}>
          {t(pending === 'test' ? 'settings.testing' : 'settings.testConnection')}
        </button>
        <button type="button" className={actionStyle + ' bg-accent text-white'} disabled={!ready}
          onClick={() => void submit('configure')}>{t('common.save')}</button>
      </div>
      {notice && <p role="status" className="text-xs text-text-secondary">{notice}</p>}
      {saved?.configured && (confirm ? <>
        <p className="text-xs">{t('remote.meetingSpeechRemove')}</p>
        <div className="flex gap-2">
          <button type="button" className={actionStyle} onClick={() => setConfirm(false)}>{t('common.cancel')}</button>
          <button type="button" className={actionStyle + ' text-error'} onClick={() => void submit('clear')}>{t('common.remove')}</button>
        </div>
      </> : <button type="button" className="min-h-11 self-start text-xs text-text-secondary" onClick={() => setConfirm(true)}>
        {t('common.remove')} · {phoneMeetingPresets.find(item => item.id === saved.presetId)?.name}
      </button>)}
    </fieldset>}
  </section>;
}
