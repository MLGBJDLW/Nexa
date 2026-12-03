import { FieldPhotoCapture } from './FieldPhotoCapture';
import { fieldNotePhotos, type ReadCapturePhoto } from './fieldNotePhotos';
import { REMOTE_ATTACHMENT_COUNT, remoteAttachmentsFit } from '../../lib/chatAttachments';
import type { ImageAttachment } from '../../types/conversation';
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { NativeError, nativeErrorDetail } from './nativeError';
import { FileText, MessagesSquare } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { applyVoiceDictationEvent, type VoiceDraftSession } from '../voice/voiceDraftProjection';
import { MobileDialog } from './MobileChatShell';
import { NativeDictationInput } from './NativeDictationInput';
import type { NativeSpeech } from './remoteClient';

export function MobileMeeting({speech, open, onClose, onInsert, draftKey, saveCapture, readCapturePhoto, canInsert}: {
  draftKey: string; saveCapture?: (name:string, content:string, photo:boolean) => Promise<string>;
  speech?: NativeSpeech; open: boolean; onClose: () => void; canInsert: boolean;
  readCapturePhoto?: ReadCapturePhoto; onInsert: (text: string, photos: ImageAttachment[]) => string | void;
}) {
  const {t} = useTranslation();
  const key = 'nexa.meeting.' + draftKey;
  const [text, setText] = useState(() => { try { return localStorage.getItem(key) || ''; } catch { return ''; } });
  const [instructions, setInstructions] = useState(() => { try { return localStorage.getItem(key + '.instructions') || ''; } catch { return ''; } });
  const [error, setError] = useState<ReactNode>(null);
  const [saving,setSaving] = useState(false);
  const [inserting,setInserting] = useState(false);
  const [saved,setSaved] = useState('');
  const mounted = useRef(true);
  const handoff = useRef(0);
  const allowed = useRef(canInsert);
  allowed.current = canInsert;
  useEffect(() => { setInserting(false); return () => { handoff.current++; }; }, [open, draftKey]);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const latest = useRef(text);
  const latestInstructions = useRef(instructions);
  latest.current = text;
  latestInstructions.current = instructions;
  const persist = useCallback(() => {
    try {
      if (latest.current) localStorage.setItem(key, latest.current);
      else localStorage.removeItem(key);
      if (latestInstructions.current) localStorage.setItem(key + '.instructions', latestInstructions.current);
      else localStorage.removeItem(key + '.instructions');
    } catch (cause) { if (mounted.current) setError(<NativeError detail={nativeErrorDetail(cause)}/>); }
  }, [key]);
  useEffect(() => {
    const timer = setTimeout(persist, 250);
    return () => clearTimeout(timer);
  }, [text, instructions, persist]);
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
      const entry = '['+timestamp.toLocaleTimeString()+'] !['+t('live.camera')+']('+path.split('/').map(encodeURIComponent).join('/')+')';
      if (mounted.current) append(entry);
      else localStorage.setItem(key,[localStorage.getItem(key),entry].filter(Boolean).join('\n'));
    } catch (cause) { if (mounted.current) setError(<NativeError detail={nativeErrorDetail(cause)}/>); } finally { if (mounted.current) setSaving(false); }
  }
  const [recording, setRecording] = useState(false);
  const session = useRef<VoiceDraftSession | null>(null);
  async function insert(summary: boolean) {
    const source = latest.current;
    const transcript = source.trim();
    if (!transcript || recording || saving || inserting || !canInsert) return;
    const generation = ++handoff.current;
    const active = () => mounted.current && allowed.current && handoff.current === generation && latest.current === source;
    setInserting(true); setError(null);
    try {
      const note = fieldNotePhotos(transcript, readCapturePhoto ? 'computer' : 'phone');
      const files: ImageAttachment[] = [];
      if (readCapturePhoto) {
        if (note.photos.length > REMOTE_ATTACHMENT_COUNT) { setError(t('remote.attachmentLimit')); return; }
        for (const photo of note.photos) {
          const data = await readCapturePhoto(photo.path, photo.hash);
          if (!active()) return;
          const prefix = 'data:' + photo.mime + ';base64,';
          if (!data.startsWith(prefix) || data.length === prefix.length) {
            setError(t('remote.attachmentUnsupported', {name: photo.name})); return;
          }
          files.push({originalName: photo.name, mediaType: photo.mime, base64Data: data.slice(prefix.length)});
          if (!remoteAttachmentsFit(files)) { setError(t('remote.attachmentLimit')); return; }
        }
      }
      if (!active()) return;
      const prompt = summary ? [t('live.handoff'), instructions.trim() || t('remote.meetingInstructions'), note.text].join('\n\n') : note.text;
      const issue = onInsert(prompt, files);
      if (issue) { setError(issue); return; }
      latest.current = ''; setText(''); onClose();
    } catch (cause) { if (active()) setError(<NativeError detail={nativeErrorDetail(cause)}/>); }
    finally { if (mounted.current && generation === handoff.current) setInserting(false); }
  }
  return <MobileDialog open={open} title={t('remote.meetingNotes')} onClose={() => {handoff.current++;onClose();}}>
    <div className="mobile-meeting">
      {speech && <div className="mobile-meeting-recorder"><span>{t(recording ? 'live.listening' : 'live.microphone')}</span>
        {open && <NativeDictationInput continuous speech={speech} disabled={inserting} onBusy={setRecording} onEvent={event => {
          const next = applyVoiceDictationEvent(latest.current, session.current, event);
          session.current = next.session; latest.current = next.draft; setText(next.draft);
        }}/>}
      </div>}
      <div className="mobile-meeting-recorder">
        <button type="button" disabled={inserting} onClick={()=>append('['+new Date().toLocaleTimeString()+'] ')}>{t('remote.addTimestamp')}</button>
        {saveCapture && open && <FieldPhotoCapture disabled={saving || inserting} onPhoto={addPhoto}/>}
      </div>
      <label>{t('live.observations')}<textarea rows={7} value={text} onChange={event => { latest.current = event.target.value; setText(event.target.value); }}/></label>
      {saveCapture && <button type="button" disabled={saving || inserting || recording || !text.trim()} onClick={async()=>{
        setSaving(true); setError('');
        try { setSaved(await saveCapture('Meeting-'+Date.now()+'.md',fieldNotePhotos(text,'note').text,false)); }
        catch(cause){setError(<NativeError detail={nativeErrorDetail(cause)}/>);} finally{setSaving(false);}
      }}>{t('common.save')}</button>}
      {saved && <p role="status">{saved}</p>}{error && <div role="alert">{error}</div>}
      <label>{t('remote.meetingPrompt')}<textarea rows={3} value={instructions} disabled={inserting}
        placeholder={t('remote.meetingInstructions')} onChange={event => setInstructions(event.target.value)} /></label>
      <button className="mobile-primary" disabled={!canInsert || inserting || saving || recording || !text.trim()} onClick={() => void insert(true)}><FileText size={17}/>{t('live.summarize')}</button>
      <button className="mobile-drawer-new" disabled={!canInsert || inserting || saving || recording || !text.trim()} onClick={() => void insert(false)}><MessagesSquare size={17}/>{t('live.sendToChat')}</button>
    </div>
  </MobileDialog>;
}
