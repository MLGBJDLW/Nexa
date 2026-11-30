import { FieldPhotoCapture } from './FieldPhotoCapture';
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { NativeError, nativeErrorDetail } from './nativeError';
import { FileText, MessagesSquare } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { applyVoiceDictationEvent, type VoiceDraftSession } from '../voice/voiceDraftProjection';
import { MobileDialog } from './MobileChatShell';
import { NativeDictationInput } from './NativeDictationInput';
import type { NativeSpeech } from './remoteClient';

export function MobileMeeting({speech, open, onClose, onInsert, draftKey, saveCapture}: {
  draftKey: string; saveCapture?: (name:string, content:string, photo:boolean) => Promise<string>;
  speech: NativeSpeech; open: boolean; onClose: () => void; onInsert: (text: string) => void;
}) {
  const {t} = useTranslation();
  const key = 'nexa.meeting.' + draftKey;
  const [text, setText] = useState(() => { try { return localStorage.getItem(key) || ''; } catch { return ''; } });
  const [error, setError] = useState<ReactNode>(null);
  const [saving,setSaving] = useState(false);
  const [saved,setSaved] = useState('');
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const latest = useRef(text);
  latest.current = text;
  const persist = useCallback(() => {
    try {
      if (latest.current) localStorage.setItem(key, latest.current);
      else localStorage.removeItem(key);
    } catch (cause) { if (mounted.current) setError(<NativeError detail={nativeErrorDetail(cause)}/>); }
  }, [key]);
  useEffect(() => {
    const timer = setTimeout(persist, 250);
    return () => clearTimeout(timer);
  }, [text, persist]);
  useEffect(() => {
    const hide = () => { if (document.hidden) persist(); };
    window.addEventListener('pagehide', persist);
    document.addEventListener('visibilitychange', hide);
    return () => { window.removeEventListener('pagehide', persist); document.removeEventListener('visibilitychange', hide); persist(); };
  }, [persist]);
  const append = (value:string) => setText(current => [current,value].filter(Boolean).join('\n'));
  async function addPhoto(file?:File) {
    if (!file || !saveCapture || saving) return;
    setSaving(true); setError('');
    try {
      if (file.size > 8*1024*1024) { setError(t('remote.attachmentLimit')); return; }
      const ext = ({'image/jpeg':'jpg','image/png':'png','image/webp':'webp'} as Record<string,string>)[file.type];
      if (!ext) { setError(t('remote.attachmentUnsupported',{name:file.name})); return; }
      const data = await new Promise<string>((resolve,reject) => { const reader=new FileReader(); reader.onload=()=>resolve(String(reader.result).split(',')[1]); reader.onerror=()=>reject(reader.error); reader.readAsDataURL(file); });
      const timestamp = new Date();
      const path = await saveCapture('Photo-'+timestamp.getTime()+'.'+ext,data,true);
      const entry = '['+timestamp.toLocaleTimeString()+'] !['+t('live.camera')+']('+encodeURIComponent(path.split('/').pop()!)+')';
      if (mounted.current) append(entry);
      else localStorage.setItem(key,[localStorage.getItem(key),entry].filter(Boolean).join('\n'));
    } catch (cause) { if (mounted.current) setError(<NativeError detail={nativeErrorDetail(cause)}/>); } finally { if (mounted.current) setSaving(false); }
  }
  const [recording, setRecording] = useState(false);
  const session = useRef<VoiceDraftSession | null>(null);
  function insert(summary: boolean) {
    const transcript = latest.current.trim();
    if (!transcript || recording) return;
    onInsert(summary ? [t('live.handoff'), t('remote.meetingInstructions'), transcript].join('\n\n') : transcript);
    latest.current = ''; setText(''); onClose();
  }
  return <MobileDialog open={open} title={t('remote.meetingNotes')} onClose={onClose}>
    <div className="mobile-meeting">
      <div className="mobile-meeting-recorder"><span>{t(recording ? 'live.listening' : 'live.microphone')}</span>
        {open && <NativeDictationInput continuous speech={speech} disabled={false} onBusy={setRecording} onEvent={event => {
          const next = applyVoiceDictationEvent(latest.current, session.current, event);
          session.current = next.session; latest.current = next.draft; setText(next.draft);
        }}/>}
      </div>
      {saveCapture && <div className="mobile-meeting-recorder">
        <button type="button" onClick={()=>append('['+new Date().toLocaleTimeString()+'] ')}>{t('remote.addTimestamp')}</button>
        {open && <FieldPhotoCapture disabled={saving} onPhoto={addPhoto}/>}
      </div>}
      <label>{t('live.observations')}<textarea rows={7} value={text} onChange={event => { latest.current = event.target.value; setText(event.target.value); }}/></label>
      {saveCapture && <button type="button" disabled={saving || recording || !text.trim()} onClick={async()=>{
        setSaving(true); setError('');
        try { setSaved(await saveCapture('Meeting-'+Date.now()+'.md',text,false)); }
        catch(cause){setError(<NativeError detail={nativeErrorDetail(cause)}/>);} finally{setSaving(false);}
      }}>{t('common.save')}</button>}
      {saved && <p role="status">{saved}</p>}{error && <div role="alert">{error}</div>}
      <button className="mobile-primary" disabled={recording || !text.trim()} onClick={() => insert(true)}><FileText size={17}/>{t('live.summarize')}</button>
      <button className="mobile-drawer-new" disabled={recording || !text.trim()} onClick={() => insert(false)}><MessagesSquare size={17}/>{t('live.sendToChat')}</button>
    </div>
  </MobileDialog>;
}
