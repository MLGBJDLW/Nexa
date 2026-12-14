import { memo, useEffect, useMemo, useRef, useState } from 'react';
import { Bookmark, Headphones, Mic, Pencil, Search, Undo2, Users } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { CopyTextButton } from '../../components/ui/CopyTextButton';
import { NexaSelect } from '../../components/ui/overlay';
import { observeScrollFollow } from '../../lib/scrollFollow';
import type { LiveEntry, MeetingNotes } from './liveTransport';

const panelButton = 'inline-flex min-h-9 items-center justify-center gap-1.5 rounded-lg px-2 text-xs text-text-secondary hover:bg-surface-2 focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-40';
const field = 'w-full min-w-0 rounded-lg border border-border bg-surface-0 px-3 py-2 text-sm text-text-primary';
export const stamp = (ms: number) => Math.floor(ms / 60000) + ':' + String(Math.floor(ms / 1000) % 60).padStart(2, '0');

function identity(entry: LiveEntry, notes: MeetingNotes) {
  const id = notes.edits[entry.id]?.speaker ?? entry.speakerId ?? '';
  return notes.aliases?.[id] ?? id;
}

export function projectedSpeech(entry: LiveEntry, notes: MeetingNotes, speaker: string) {
  const id = identity(entry, notes);
  const edit = notes.edits[entry.id];
  const name = id ? notes.people[id] || speaker + ' ' + id.replace(/^local-/, '') : '';
  return { id, name, marked: !!edit?.marked, text: edit?.text ?? entry.text };
}

export function meetingLine(entry: LiveEntry, notes: MeetingNotes, speaker: string, partial: string) {
  const row = projectedSpeech(entry, notes, speaker);
  return '[' + stamp(entry.atMs) + (entry.complete ? '' : ' · ' + partial) + '] ' +
    (row.marked ? '★ ' : '') + (row.name ? row.name + ' · ' : '') + row.text;
}

export interface MeetingEditor {
  notes: MeetingNotes;
  update(notes: MeetingNotes): Promise<boolean>;
  undo?: () => void;
  busy: boolean;
  seek?: (ms: number) => void;
}

function EditSpeech({ entry, entries, editor, people, close }: {
  entry: LiveEntry; entries: LiveEntry[]; editor: MeetingEditor; people: Map<string, string>; close: () => void;
}) {
  const { t } = useTranslation();
  const { notes } = editor;
  const original = projectedSpeech(entry, notes, t('live.speaker'));
  const [draft, setText] = useState<string>();
  const text = draft ?? original.text;
  const [base] = useState({revision: notes.revision, speaker: original.id});
  const [draftSource, setDraftSource] = useState<string>();
  const stale = notes.revision !== base.revision || base.speaker !== original.id
    || (draftSource !== undefined && draftSource !== entry.text);
  const [person, setPerson] = useState(original.id);
  const [name, setName] = useState(notes.people[original.id] ?? '');
  const [rename, setRename] = useState(!!original.id);
  const [merge, setMerge] = useState(false);
  const previous = notes.edits[entry.id];
  const isNew = person === '+';
  const canMerge = !!original.id && !!person && !isNew && person !== original.id;
  async function save() {
    const next = { ...notes, people: {...notes.people}, edits: {...notes.edits} };
    const id = isNew ? crypto.randomUUID() : person;
    if (isNew || (rename && name.trim())) next.people[id] = name.trim();
    if (canMerge && merge) {
      next.aliases = { ...notes.aliases, [original.id]: id };
      for (const [source, target] of Object.entries(next.aliases)) {
        if (target === original.id) next.aliases[source] = id;
      }
    }
    const change = { ...previous };
    if (id !== original.id && !merge) change.speaker = id;
    if (text !== original.text) {
      if (text === entry.text) delete change.text;
      else change.text = text;
    }
    if (Object.keys(change).length) next.edits[entry.id] = change;
    else delete next.edits[entry.id];
    if (await editor.update(next)) close();
  }
  return <div className="space-y-2 rounded-xl border border-accent/30 bg-surface-1 p-3" data-testid="meeting-edit">
    <label className="block space-y-1 text-xs text-text-secondary">
      <span>{t('live.speaker')}</span>
      <NexaSelect className={field} value={person} onChange={event => {
        const value = event.target.value;
        setPerson(value); setName(notes.people[value] ?? ''); setRename(!!value && value === original.id); setMerge(false);
      }}>
        <option value="">{t('live.unassigned')}</option>
        {[...people].map(([id, label]) => <option key={id} value={id}>{label}</option>)}
        <option value="+">{t('live.newSpeaker')}</option>
      </NexaSelect>
    </label>
    {person && !isNew && <label className="flex items-center gap-2 text-xs">
      <input type="checkbox" checked={rename} onChange={e => { setRename(e.target.checked); setName(notes.people[person] || ''); }}/>{t('live.renameAll')}
    </label>}
    {(isNew || rename) && <input className={field} aria-label={t('live.speakerName')} maxLength={80}
      placeholder={t('live.speakerName')} value={name} onChange={e => setName(e.target.value)}/>}
    {canMerge && <label className="flex items-start gap-2 text-xs text-text-secondary">
      <input type="checkbox" checked={merge} onChange={e => setMerge(e.target.checked)}/>
      {t('live.mergeAll')} · {original.name} → {people.get(person)}
    </label>}
    {canMerge && merge && <ul className="max-h-28 space-y-1 overflow-y-auto rounded-lg bg-surface-0 p-2 text-xs">
      {entries.filter(item => identity(item, notes) === original.id).map(item =>
        <li key={item.id} className="truncate">{stamp(item.atMs)} · {notes.edits[item.id]?.text ?? item.text}</li>)}
    </ul>}
    <textarea className={field} aria-label={t('live.transcriptTitle')} rows={3} maxLength={8000} value={text} onChange={e => {
      if (draftSource === undefined) setDraftSource(entry.text);
      setText(e.target.value);
    }} />
    {text !== entry.text && <details className="text-xs text-text-secondary"><summary>{t('live.original')}</summary><p className="mt-1 whitespace-pre-wrap">{entry.text}</p></details>}
    {stale && <p role="alert" className="text-xs text-danger">{t('live.editChanged')}</p>}
    <div className="flex justify-end gap-2">
      <button type="button" className={panelButton} disabled={editor.busy} onClick={close}>{t('common.cancel')}</button>
      <button type="button" className={panelButton + ' bg-accent/10 !text-accent'} disabled={editor.busy || stale || !text.trim() || (isNew && !name.trim())} onClick={() => void save()}>{t('common.save')}</button>
    </div>
  </div>;
}

export const MeetingTranscript = memo(function MeetingTranscript({entries, editor}: { entries: LiveEntry[]; editor: MeetingEditor }) {
  const {t} = useTranslation();
  const [query, setQuery] = useState('');
  const [markedOnly, setMarkedOnly] = useState(false);
  const [editing, setEditing] = useState<LiveEntry>();
  const [limit, setLimit] = useState(60);
  const { notes } = editor;
  const scroller = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  useEffect(() => {
    if (!scroller.current || !body.current || editing || markedOnly || query || limit > 60) return;
    return observeScrollFollow(scroller.current, body.current, following, () => {});
  }, [editing, query, markedOnly, limit]);
  const { people, filtered, marked, speakerLabels } = useMemo(() => {
    const people = new Map(Object.entries(notes.people).filter(([id]) => !notes.aliases?.[id]));
    let marked = 0;
    const search = query.trim().toLocaleLowerCase();
    const filtered = entries.flatMap(entry => {
      const row = projectedSpeech(entry, notes, t('live.speaker'));
      if (row.id) people.set(row.id, row.name);
      if (row.marked) marked++;
      if ((markedOnly && !row.marked) || (search && !(row.name + ' ' + row.text).toLocaleLowerCase().includes(search))) return [];
      return [{entry, row}];
    });
    return {people, filtered, marked, speakerLabels: entries.some(e => e.speakerId?.startsWith('local-')) ? 'live.localDiarization' as const : 'live.labelsBeta' as const};
  }, [entries, notes, query, markedOnly, t]);
  // Keep the focused editor mounted across search changes and rolling-window eviction.
  const visible = filtered.slice(-limit);
  if (editing && !visible.some(({entry}) => entry.id === editing.id)) {
    const entry = entries.find(item => item.id === editing.id) ?? editing;
    visible.unshift({entry, row:projectedSpeech(entry,notes,t('live.speaker'))});
  }
  const toggle = (id: string) => {
    const edit = notes.edits[id];
    void editor.update({...notes, edits: {...notes.edits, [id]: {...edit, marked: !edit?.marked}}});
  };
  return <section className="min-w-0 overflow-hidden rounded-xl border border-border bg-surface-1/60" data-testid="live-speech-panel">
    <header className="flex flex-wrap items-center gap-2 border-b border-border px-3 py-2 text-sm font-medium">
      <Mic size={16} className="text-accent"/><h2>{t('live.transcriptTitle')}</h2>
      <span className="mr-auto text-xs tabular-nums text-text-tertiary">{entries.length}</span>
      {editor.undo && <button type="button" className={panelButton} disabled={editor.busy || !!editing} onClick={editor.undo}><Undo2 size={15}/>{t('common.undo')}</button>}
      <CopyTextButton text={filtered.map(({entry}) => meetingLine(entry,notes,t('live.speaker'),t('live.partial'))).join('\n\n')} label={t('citation.copy') + ' · ' + t('live.transcriptTitle')}/>
    </header>
    <div className="flex items-center gap-2 px-3 pt-3">
      <label className="flex min-w-0 flex-1 items-center gap-2 rounded-lg border border-border bg-surface-0 px-2.5 text-text-tertiary">
        <Search size={15}/><input type="search" className="min-h-10 min-w-0 flex-1 bg-transparent text-sm text-text-primary outline-none"
          aria-label={t('live.findSpeech')} placeholder={t('live.findSpeech')} value={query} onChange={event => { setQuery(event.target.value); setLimit(60); }}/>
      </label>
      <button type="button" aria-pressed={markedOnly} aria-label={t('live.highlights')} className={panelButton + (markedOnly ? ' bg-accent/10 !text-accent' : '')} onClick={() => { setMarkedOnly(!markedOnly); setLimit(60); }}>
        <Bookmark size={15} fill={markedOnly ? 'currentColor' : 'none'}/>{marked}
      </button>
    </div>
    <p className="flex items-center gap-1.5 px-4 pt-2 text-xs text-text-tertiary"><Users size={14}/>{t(speakerLabels)} · {people.size}</p>
    <div ref={scroller} className="max-h-[55dvh] min-h-36 overflow-y-auto p-3 [scrollbar-width:thin]" aria-live="polite">
      <div ref={body} className="divide-y divide-border/60">
        {filtered.length > limit && <button type="button" className={panelButton + ' w-full'} onClick={() => setLimit(n => n + 60)}>{t('live.earlier')} · {filtered.length-limit}</button>}
        {!visible.length && <p className="p-3 text-sm text-text-tertiary">{t(entries.length ? 'live.noMatches' : 'live.speechEmpty')}</p>}
        {visible.map(({entry, row}) => <article key={entry.id} className="space-y-1 py-2" data-testid="meeting-line">
          <div className="flex items-center gap-1">
            {editor.seek ? <button type="button" className={panelButton + ' !px-1 tabular-nums'} title={t('live.audioPlay')} onClick={() => editor.seek?.(entry.atMs)}><Headphones size={14}/>{stamp(entry.atMs)}</button>
              : <time className="px-1 text-xs tabular-nums text-text-tertiary">{stamp(entry.atMs)}</time>}
            <button type="button" className={panelButton + ' min-w-0 flex-1 !justify-start'} aria-label={t('common.edit') + ' · ' + stamp(entry.atMs)}
              disabled={editor.busy || !!editing} onClick={() => setEditing(entry)}>
              <span className="truncate">{row.name || t('live.unassigned')}</span><Pencil size={13} className="shrink-0"/>
            </button>
            <button type="button" className={panelButton + (row.marked ? ' !text-accent' : '')}
              disabled={editor.busy || !!editing} aria-pressed={row.marked} aria-label={t('live.highlights') + ' · ' + stamp(entry.atMs)} onClick={() => toggle(entry.id)}>
              <Bookmark size={16} fill={row.marked ? 'currentColor' : 'none'}/>
            </button>
          </div>
          {editing?.id === entry.id ? <EditSpeech entry={entry} entries={entries} editor={editor} people={people} close={() => setEditing(undefined)}/> :
            <p className="whitespace-pre-wrap break-words px-1 text-sm leading-relaxed">{!entry.complete && <span className="mr-2 text-xs text-text-tertiary">{t('live.partial')}</span>}{row.text}</p>}
        </article>)}
      </div>
    </div>
  </section>;
});
