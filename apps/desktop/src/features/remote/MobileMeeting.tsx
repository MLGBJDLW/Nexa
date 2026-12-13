import { FieldPhotoCapture } from './FieldPhotoCapture';
import { fieldNotePhotos, type ReadCapturePhoto } from './fieldNotePhotos';
import { getAllowedAttachmentMediaType, REMOTE_ATTACHMENT_COUNT, remoteAttachmentsFit } from '../../lib/chatAttachments';
import { prepareRemoteImage, RemoteAttachmentError } from '../../lib/remoteAttachments';
import type { ImageAttachment } from '../../types/conversation';
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { NativeError, nativeErrorDetail } from './nativeError';
import { Bookmark, Clock3, FileText, ListTodo, MessagesSquare, Save } from 'lucide-react';
import { useTranslation, type Locale } from '../../i18n';
import { locales } from '../../i18n/types';
import { MeetingSkills, meetingSkillInstructions } from '../live/MeetingSkills';
import type { MeetingSkill } from '../live/liveTransport';
import { applyVoiceDictationEvent, type VoiceDraftSession } from '../voice/voiceDraftProjection';
import { MobileDialog } from './MobileChatShell';
import { NativeDictationInput } from './NativeDictationInput';
import type { NativeSpeech } from './remoteClient';

interface NoteOptions { title: string; skill: MeetingSkill; language: Locale }
function readOptions(key: string, locale: Locale): NoteOptions {
  const defaults: NoteOptions = { title: '', skill: 'minutes', language: locale };
  try {
    const data = JSON.parse(localStorage.getItem(key + '.options') || '{}');
    return {
      title: typeof data.title === 'string' ? data.title : '',
      skill: ['minutes', 'translate', 'actions', 'questions'].includes(data.skill) ? data.skill : defaults.skill,
      language: locales.includes(data.language) ? data.language : locale,
    };
  } catch { return defaults; }
}

function titled(title: string, notes: string) {
  return title.trim() ? '# ' + title.trim() + '\n\n' + notes : notes;
}

export function MobileMeeting({speech, open, onClose, onInsert, draftKey, saveCapture, readCapturePhoto, canInsert}: {
  draftKey: string; saveCapture?: (name:string, content:string, photo:boolean) => Promise<string>;
  speech?: NativeSpeech; open: boolean; onClose: () => void; canInsert: boolean;
  readCapturePhoto?: ReadCapturePhoto; onInsert: (text: string, photos: ImageAttachment[]) => string | void;
}) {
  const {t, locale} = useTranslation();
  const key = 'nexa.meeting.' + draftKey;
  const [options, setOptions] = useState(() => readOptions(key, locale));
  const { title, skill, language } = options;
  const editor = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState(() => { try { return localStorage.getItem(key) || ''; } catch { return ''; } });
  const [instructions, setInstructions] = useState(() => { try { return localStorage.getItem(key + '.instructions') || ''; } catch { return ''; } });
  const [error, setError] = useState<ReactNode>(null);
  const [saving,setSaving] = useState(false);
  const photoPending = useRef(false);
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
  const latestOptions = useRef(options);
  latest.current = text;
  latestInstructions.current = instructions;
  latestOptions.current = options;
  const persist = useCallback(() => {
    try {
      if (latest.current) localStorage.setItem(key, latest.current);
      else localStorage.removeItem(key);
      if (latestInstructions.current) localStorage.setItem(key + '.instructions', latestInstructions.current);
      else localStorage.removeItem(key + '.instructions');
      if (latest.current || latestOptions.current.title) localStorage.setItem(key + '.options', JSON.stringify(latestOptions.current));
      else localStorage.removeItem(key + '.options');
    } catch (cause) { if (mounted.current) setError(<NativeError detail={nativeErrorDetail(cause)}/>); }
  }, [key]);
  useEffect(() => {
    const timer = setTimeout(persist, 250);
    return () => clearTimeout(timer);
  }, [text, instructions, options, persist]);
  useEffect(() => {
    const hide = () => { if (document.hidden) persist(); };
    window.addEventListener('pagehide', persist);
    document.addEventListener('visibilitychange', hide);
    return () => { window.removeEventListener('pagehide', persist); document.removeEventListener('visibilitychange', hide); persist(); };
  }, [persist]);
  const append = (value: string) => {
    latest.current = [latest.current, value].filter(Boolean).join('\n');
    setText(latest.current);
  };
  function mark(label?: string) {
    const time = new Date().toLocaleTimeString(locale);
    append('[' + time + '] ' + (label ? '[' + label + '] ' : ''));
    editor.current?.focus({ preventScroll: true });
    requestAnimationFrame(() => {
      const field = editor.current;
      if (field && field === document.activeElement) {
        field.setSelectionRange(field.value.length, field.value.length);
        field.scrollTop = field.scrollHeight;
      }
    });
  }
  async function addPhoto(file?:File) {
    if (!file || !saveCapture || saving || inserting || photoPending.current) return;
    photoPending.current = true;
    setSaving(true); setError(''); setSaved(t('remote.attachmentPreparing'));
    try {
      const photo = await prepareRemoteImage(file);
      const type = getAllowedAttachmentMediaType(photo.type, photo.name);
      const ext = type === 'image/jpeg' ? 'jpg' : type === 'image/png' ? 'png' : 'webp';
      const data = await new Promise<string>((resolve,reject) => { const reader=new FileReader(); reader.onload=()=>resolve(String(reader.result).split(',')[1]); reader.onerror=()=>reject(reader.error); reader.readAsDataURL(photo); });
      const timestamp = new Date();
      const path = await saveCapture('Photo-'+timestamp.getTime()+'.'+ext,data,true);
      const entry = '['+timestamp.toLocaleTimeString()+'] !['+t('live.camera')+']('+path.split('/').map(encodeURIComponent).join('/')+')';
      if (mounted.current) {
        append(entry);
        setSaved(photo === file ? '' : t('remote.attachmentOptimized'));
      } else localStorage.setItem(key,[localStorage.getItem(key),entry].filter(Boolean).join('\n'));
    } catch (cause) {
      if (mounted.current) {
        setSaved('');
        setError(cause instanceof RemoteAttachmentError ? t(cause.key, {name: cause.fileName}) : <NativeError detail={nativeErrorDetail(cause)}/>);
      }
    } finally {
      photoPending.current = false;
      if (mounted.current) setSaving(false);
    }
  }
  const [recording, setRecording] = useState(false);
  const [seconds, setSeconds] = useState(0);
  const elapsed = useRef(0);
  const count = useMemo(() => Array.from(text.replace(/\s/gu, '')).length, [text]);
  // Native recognition may restart after a pause. Measure active dictation
  // across those segments without counting time spent editing the draft.
  useEffect(() => {
    if (!recording) return;
    const start = performance.now();
    const timer = setInterval(() => setSeconds(Math.floor((elapsed.current + performance.now() - start) / 1000)), 250);
    return () => { clearInterval(timer); elapsed.current += performance.now() - start; };
  }, [recording]);
  const session = useRef<VoiceDraftSession | null>(null);
  async function insert(summary: boolean) {
    const source = latest.current;
    const transcript = source.trim();
    if (!transcript || recording || saving || inserting || !canInsert) return;
    const generation = ++handoff.current;
    const active = () => mounted.current && allowed.current && handoff.current === generation
      && latest.current === source && latestOptions.current === options && latestInstructions.current === instructions;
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
      const material = titled(title, note.text);
      const prompt = summary
        ? [instructions.trim(), meetingSkillInstructions(t, skill, language), material].filter(Boolean).join('\n\n')
        : material;
      const issue = onInsert(prompt, files);
      if (issue) { setError(issue); return; }
      latest.current = ''; setText(''); setSaved('');
      latestOptions.current = { title: '', skill: 'minutes', language: locale };
      setOptions(latestOptions.current);
      elapsed.current = 0; setSeconds(0);
      persist();
      onClose();
    } catch (cause) { if (active()) setError(<NativeError detail={nativeErrorDetail(cause)}/>); }
    finally { if (mounted.current && generation === handoff.current) setInserting(false); }
  }
  return <MobileDialog open={open} title={t('remote.meetingNotes')} onClose={() => {handoff.current++;onClose();}}>
    <div className="mobile-meeting">
      <input className="mobile-meeting-title" type="text" aria-label={t('remote.meetingTitle')} placeholder={t('remote.meetingTitle')}
        value={title} disabled={inserting} onChange={event => setOptions({ ...options, title: event.target.value })} />
      <div className="mobile-meeting-recorder" data-recording={recording}>
        <div>
          <strong>{t(speech ? (recording ? 'live.listening' : 'remote.voiceInput') : 'live.observations')}</strong>
          <div className="mobile-meeting-stats">
            {speech && <time aria-label={t('remote.meetingDictationTime')}>{Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, '0')}</time>}
            <span>{t('remote.meetingChars', { count: count.toLocaleString(locale) })}</span>
          </div>
        </div>
        {speech && open && <NativeDictationInput continuous speech={speech} disabled={inserting} onBusy={setRecording} onEvent={event => {
          const next = applyVoiceDictationEvent(latest.current, session.current, event);
          session.current = next.session; latest.current = next.draft; setText(next.draft);
        }}/>}
      </div>
      <div className="mobile-meeting-marks">
        <button type="button" disabled={inserting} onClick={() => mark()}><Clock3 size={15}/>{t('remote.addTimestamp')}</button>
        <button type="button" disabled={inserting} onClick={() => mark(t('remote.meetingKeyPoint'))}><Bookmark size={15}/>{t('remote.meetingKeyPoint')}</button>
        <button type="button" disabled={inserting} onClick={() => mark(t('remote.meetingActionItem'))}><ListTodo size={15}/>{t('remote.meetingActionItem')}</button>
      </div>
      <textarea ref={editor} rows={6} aria-label={t('live.observations')} value={text} disabled={inserting}
        placeholder={speech ? t('remote.meetingTextHint') : t('live.observations')}
        onChange={event => { latest.current = event.target.value; setText(event.target.value); }}/>
      {saveCapture && <div className="mobile-meeting-files">
        {open && <FieldPhotoCapture disabled={saving || inserting} onPhoto={addPhoto}/>}
        <button type="button" disabled={saving || inserting || recording || !text.trim()} onClick={async()=>{
          setSaving(true); setError('');
          try { setSaved(await saveCapture('Meeting-'+Date.now()+'.md',titled(title, fieldNotePhotos(text,'note').text),false)); }
          catch(cause){setError(<NativeError detail={nativeErrorDetail(cause)}/>);} finally{setSaving(false);}
        }}><Save size={15}/>{t('common.save')}</button>
      </div>}
      {saved && <p role="status">{saved}</p>}{error && <div role="alert">{error}</div>}
      <div className="mobile-meeting-task">
        <MeetingSkills skill={skill} language={language} disabled={inserting}
          onChange={(next, output) => setOptions({ ...options, skill: next, language: output })} />
        <label>{t(skill === 'minutes' ? 'remote.meetingPrompt' : 'remote.meetingExtraPrompt')}<textarea rows={skill === 'minutes' ? 3 : 2} value={instructions} disabled={inserting}
          placeholder={t(skill === 'minutes' ? 'remote.meetingInstructions' : 'remote.meetingExtraPrompt')} onChange={event => setInstructions(event.target.value)} /></label>
      </div>
      <p className="mobile-meeting-hint">{t('remote.meetingDraftHint')}</p>
      <button className="mobile-primary" disabled={!canInsert || inserting || saving || recording || !text.trim()} onClick={() => void insert(true)}><FileText size={17}/>{t(skill === 'minutes' ? 'live.summarize' : 'remote.meetingDraftApply')}</button>
      <button className="mobile-drawer-new" disabled={!canInsert || inserting || saving || recording || !text.trim()} onClick={() => void insert(false)}><MessagesSquare size={17}/>{t('live.sendToChat')}</button>
    </div>
  </MobileDialog>;
}
